// SPDX-License-Identifier: GPL-2.0

//! [`read_list`] reads the legacy export list of the image.
//! lunar compares the list with the
//! declarations of the enabled built-in features and checks the lookup's export.
//!
//! `lunar_symbol_get_legacy()` returns a module's `EXPORT_SYMBOL` export to built-in code only
//! when the link-time list in vmlinux names it with that module. The list is the bounded
//! section `.lunar_symbol_get_allow` inside `.rodata`, between
//! `__start___lunar_symbol_get_allow` and `__stop___lunar_symbol_get_allow`; each entry is two
//! pointers, to the symbol name and to the module name. [`read_list`] reads the entries from
//! the section contents (not from symbol names, which ThinLTO may suffix). arm64 links a
//! relocatable vmlinux with `--no-apply-dynamic-relocs`, so a pointer slot in the file may be 0
//! and its value is the addend of the `R_AARCH64_RELATIVE` relocation in `.rela.dyn`.

use std::collections::BTreeMap;

use object::{
    Object,
    ObjectSection,
    ObjectSymbol,
    SectionKind, //
};

use crate::error::{
    Context,
    Result, //
};
use crate::inspect_protocol::LegacyEntry;

/// The output section name the list must not get (it belongs in `.rodata`).
pub const SECTION: &str = ".lunar_symbol_get_allow";
pub const START: &str = "__start___lunar_symbol_get_allow";
pub const STOP: &str = "__stop___lunar_symbol_get_allow";
/// Two pointers.
const ENTRY_SIZE: u64 = 16;
const POINTER_SIZE: u64 = 8;
const RELA_SIZE: usize = 24;
/// Longest name read from the list.
const NAME_MAX: usize = 256;

/// The allocated sections of a linked image, by address.
struct Image<'a> {
    sections: Vec<(u64, &'a [u8])>,
    /// `R_AARCH64_RELATIVE` addends by the address they patch.
    relative: BTreeMap<u64, u64>,
}

impl<'a> Image<'a> {
    fn bytes(&self, address: u64, len: u64) -> Option<&'a [u8]> {
        self.sections.iter().find_map(|&(start, data)| {
            let offset = address.checked_sub(start)?;
            let end = offset.checked_add(len)?;
            if end > data.len() as u64 {
                return None;
            }
            data.get(usize::try_from(offset).ok()?..usize::try_from(end).ok()?)
        })
    }

    fn pointer(&self, address: u64) -> Result<u64> {
        let bytes = self
            .bytes(address, POINTER_SIZE)
            .with_context(|| format!("list slot {address:#x} is outside the image's sections"))?;
        let stored = u64::from_le_bytes(bytes.try_into().expect("eight bytes"));
        let value = match (stored, self.relative.get(&address)) {
            (0, Some(&addend)) => addend,
            (stored, Some(&addend)) if stored != addend => bail!(
                "list slot {address:#x} holds {stored:#x}, but its relocation says {addend:#x}"
            ),
            (stored, _) => stored,
        };
        ensure!(value != 0, "list slot {address:#x} is a null pointer");
        Ok(value)
    }

    fn string(&self, address: u64) -> Result<String> {
        let data = self.sections.iter().find_map(|&(start, data)| {
            let offset = usize::try_from(address.checked_sub(start)?).ok()?;
            data.get(offset..)
        });
        let data = data.with_context(|| format!("string {address:#x} is outside the image"))?;
        let end = data
            .iter()
            .take(NAME_MAX)
            .position(|&b| b == 0)
            .with_context(|| format!("string {address:#x} has no NUL in {NAME_MAX} bytes"))?;
        String::from_utf8(data[..end].to_vec())
            .with_context(|| format!("string {address:#x} is not UTF-8"))
    }
}

/// The `R_AARCH64_RELATIVE` relocations of a `.rela.dyn` section.
fn relative_relocations(data: &[u8]) -> BTreeMap<u64, u64> {
    data.as_chunks::<RELA_SIZE>()
        .0
        .iter()
        .filter_map(|rela| {
            let word = |i: usize| u64::from_le_bytes(rela[i..i + 8].try_into().expect("8 bytes"));
            (word(8) & 0xffff_ffff == u64::from(object::elf::R_AARCH64_RELATIVE))
                .then(|| (word(0), word(16)))
        })
        .collect()
}

/// The entries of the list in an arm64 vmlinux, in link order; `None` when
/// the image has no list (a kernel without the `rust/lunar` patch).
pub fn read_list(data: &[u8]) -> Result<Option<Vec<LegacyEntry>>> {
    let file = object::File::parse(data).context("cannot parse vmlinux")?;
    ensure!(
        file.is_little_endian() && file.is_64(),
        "the list gate reads little-endian 64-bit images"
    );
    let mut sections = Vec::new();
    let mut relative = BTreeMap::new();
    for section in file.sections() {
        let name = section.name().unwrap_or_default();
        ensure!(
            name != SECTION,
            "vmlinux has an output section {SECTION}; the list must be inside .rodata (an orphan section)"
        );
        if name == ".rela.dyn" {
            relative = relative_relocations(section.data()?);
        }
        if section.address() != 0
            && !matches!(
                section.kind(),
                SectionKind::UninitializedData | SectionKind::UninitializedTls
            )
        {
            sections.push((section.address(), section.data()?));
        }
    }
    let address = |name: &str| {
        file.symbols()
            .find(|s| s.name() == Ok(name))
            .map(|s| s.address())
    };
    let (start, stop) = match (address(START), address(STOP)) {
        (None, None) => return Ok(None),
        (Some(start), Some(stop)) => (start, stop),
        _ => bail!("vmlinux defines only one of {START} and {STOP}"),
    };
    ensure!(
        stop >= start && (stop - start) % ENTRY_SIZE == 0 && start % POINTER_SIZE == 0,
        "the list from {start:#x} to {stop:#x} is not a whole number of aligned {ENTRY_SIZE}-byte entries"
    );
    let image = Image { sections, relative };
    let mut entries = Vec::new();
    let mut slot = start;
    while slot < stop {
        let symbol = image.string(image.pointer(slot)?)?;
        let module = image.string(image.pointer(slot + POINTER_SIZE)?)?;
        entries.push(LegacyEntry { symbol, module });
        slot += ENTRY_SIZE;
    }
    Ok(Some(entries))
}

#[cfg(test)]
pub(crate) mod tests {
    use object::elf;
    use object::write::elf::{
        FileHeader,
        SectionHeader,
        Sym,
        Writer, //
    };

    use super::*;

    const RODATA: u64 = 0xffff_ffc0_8100_0000;

    pub(crate) struct Rodata {
        pub(crate) data: Vec<u8>,
        /// Slot address to the value its relocation supplies.
        pub(crate) relocs: Vec<(u64, u64)>,
        /// Name to offset in `.rodata`.
        pub(crate) symbols: Vec<(&'static str, u64)>,
        pub(crate) extra_section: Option<&'static str>,
    }

    /// A `.rodata` of `strings` followed by `entries` (indexes into
    /// `strings`); `applied` stores the pointers in the slots instead of 0.
    pub(crate) fn rodata(strings: &[&str], entries: &[(usize, usize)], applied: bool) -> Rodata {
        let mut data = Vec::new();
        let mut at = Vec::new();
        for s in strings {
            at.push(RODATA + data.len() as u64);
            data.extend_from_slice(s.as_bytes());
            data.push(0);
        }
        while data.len() % 8 != 0 {
            data.push(0);
        }
        let start = data.len() as u64;
        let mut relocs = Vec::new();
        for &(symbol, module) in entries {
            for target in [at[symbol], at[module]] {
                relocs.push((RODATA + data.len() as u64, target));
                let stored = if applied { target } else { 0 };
                data.extend_from_slice(&stored.to_le_bytes());
            }
        }
        let stop = data.len() as u64;
        Rodata {
            data,
            relocs,
            symbols: vec![(START, start), (STOP, stop)],
            extra_section: None,
        }
    }

    /// An ELF64 arm64 shared image with `.rodata` at [`RODATA`], its
    /// `.rela.dyn` and a symbol table.
    pub(crate) fn image(rodata: &Rodata) -> Vec<u8> {
        let mut out = Vec::new();
        let mut w = Writer::new(object::Endianness::Little, true, &mut out);
        w.reserve_file_header();
        let rodata_name = w.add_section_name(b".rodata");
        let rela_name = w.add_section_name(b".rela.dyn");
        let extra_name = rodata
            .extra_section
            .map(|n| w.add_section_name(n.as_bytes()));
        let rodata_index = w.reserve_section_index();
        let rodata_offset = w.reserve(rodata.data.len(), 8);
        let _rela_index = w.reserve_section_index();
        let rela_offset = w.reserve(rodata.relocs.len() * RELA_SIZE, 8);
        let extra_index = extra_name.map(|_| w.reserve_section_index());
        let names: Vec<_> = rodata
            .symbols
            .iter()
            .map(|(n, _)| w.add_string(n.as_bytes()))
            .collect();
        w.reserve_null_symbol_index();
        for _ in &rodata.symbols {
            w.reserve_symbol_index(Some(rodata_index));
        }
        w.reserve_symtab_section_index();
        w.reserve_symtab();
        w.reserve_strtab_section_index();
        w.reserve_strtab();
        w.reserve_shstrtab_section_index();
        w.reserve_shstrtab();
        w.reserve_section_headers();
        w.write_file_header(&FileHeader {
            os_abi: 0,
            abi_version: 0,
            e_type: elf::ET_DYN,
            e_machine: elf::EM_AARCH64,
            e_entry: 0,
            e_flags: 0,
        })
        .unwrap();
        w.write_align(8);
        w.write(&rodata.data);
        w.write_align(8);
        for &(offset, addend) in &rodata.relocs {
            w.write(&offset.to_le_bytes());
            w.write(&u64::from(elf::R_AARCH64_RELATIVE).to_le_bytes());
            w.write(&addend.to_le_bytes());
        }
        w.write_null_symbol();
        for (name, (_, offset)) in names.iter().zip(&rodata.symbols) {
            w.write_symbol(&Sym {
                name: Some(*name),
                section: Some(rodata_index),
                st_info: (elf::STB_GLOBAL << 4) | elf::STT_NOTYPE,
                st_other: 0,
                st_shndx: 0,
                st_value: RODATA + offset,
                st_size: 0,
            });
        }
        w.write_strtab();
        w.write_shstrtab();
        w.write_null_section_header();
        w.write_section_header(&SectionHeader {
            name: Some(rodata_name),
            sh_type: elf::SHT_PROGBITS,
            sh_flags: u64::from(elf::SHF_ALLOC),
            sh_addr: RODATA,
            sh_offset: rodata_offset as u64,
            sh_size: rodata.data.len() as u64,
            sh_link: 0,
            sh_info: 0,
            sh_addralign: 8,
            sh_entsize: 0,
        });
        w.write_section_header(&SectionHeader {
            name: Some(rela_name),
            sh_type: elf::SHT_RELA,
            sh_flags: u64::from(elf::SHF_ALLOC),
            sh_addr: 0,
            sh_offset: rela_offset as u64,
            sh_size: (rodata.relocs.len() * RELA_SIZE) as u64,
            sh_link: 0,
            sh_info: 0,
            sh_addralign: 8,
            sh_entsize: RELA_SIZE as u64,
        });
        if let (Some(name), Some(_)) = (extra_name, extra_index) {
            w.write_section_header(&SectionHeader {
                name: Some(name),
                sh_type: elf::SHT_PROGBITS,
                sh_flags: u64::from(elf::SHF_ALLOC),
                sh_addr: RODATA + 0x10_0000,
                sh_offset: rodata_offset as u64,
                sh_size: 0,
                sh_link: 0,
                sh_info: 0,
                sh_addralign: 8,
                sh_entsize: 0,
            });
        }
        w.write_symtab_section_header(1);
        w.write_strtab_section_header();
        w.write_shstrtab_section_header();
        out
    }

    /// An image without a legacy export list, for the tests of the
    /// gate's callers.
    pub(crate) fn image_without_a_list() -> Vec<u8> {
        let mut list = rodata(&STRINGS, &[], false);
        list.symbols.clear();
        image(&list)
    }

    pub(crate) const STRINGS: [&str; 4] = [
        "panel_event_notifier_register",
        "panel_event_notifier",
        "panel_event_notifier_unregister",
        "lunar_test_no_such_module",
    ];

    fn entries(data: &[u8]) -> Vec<String> {
        read_list(data)
            .unwrap()
            .unwrap()
            .iter()
            .map(|entry| format!("{}:{}", entry.module, entry.symbol))
            .collect()
    }

    #[test]
    fn entries_are_read_through_relative_relocations() {
        let list = rodata(&STRINGS, &[(0, 1), (2, 1)], false);
        let data = image(&list);
        let want = [
            "panel_event_notifier:panel_event_notifier_register",
            "panel_event_notifier:panel_event_notifier_unregister",
        ];
        assert_eq!(entries(&data), want);
        // The same with the relocations applied in the file.
        let applied = image(&rodata(&STRINGS, &[(0, 1), (2, 1)], true));
        assert_eq!(entries(&applied), want);
    }

    #[test]
    fn repeated_entries_are_kept_in_link_order() {
        let data = image(&rodata(&STRINGS, &[(2, 1), (0, 1), (2, 1)], false));
        assert_eq!(
            entries(&data),
            [
                "panel_event_notifier:panel_event_notifier_unregister",
                "panel_event_notifier:panel_event_notifier_register",
                "panel_event_notifier:panel_event_notifier_unregister",
            ]
        );
    }

    #[test]
    fn a_slot_without_a_value_is_rejected() {
        let mut list = rodata(&STRINGS, &[(0, 1)], false);
        list.relocs.clear();
        let err = read_list(&image(&list)).unwrap_err().to_string();
        assert!(err.contains("null pointer"), "{err}");
        let mut list = rodata(&STRINGS, &[(0, 1)], true);
        list.relocs[0].1 += 1;
        let err = read_list(&image(&list)).unwrap_err().to_string();
        assert!(err.contains("its relocation says"), "{err}");
    }

    #[test]
    fn images_without_a_list_and_orphan_sections() {
        let mut list = rodata(&STRINGS, &[], false);
        list.symbols.clear();
        let data = image(&list);
        assert_eq!(read_list(&data).unwrap(), None);
        list.symbols = vec![(START, 0)];
        let err = read_list(&image(&list)).unwrap_err().to_string();
        assert!(err.contains("only one of"), "{err}");
        list.symbols = vec![(STOP, 0)];
        let err = read_list(&image(&list)).unwrap_err().to_string();
        assert!(err.contains("only one of"), "{err}");
        let mut list = rodata(&STRINGS, &[(0, 1)], false);
        list.extra_section = Some(SECTION);
        let err = read_list(&image(&list)).unwrap_err().to_string();
        assert!(err.contains("orphan"), "{err}");
        let mut list = rodata(&STRINGS, &[(0, 1)], false);
        list.symbols[1].1 -= 8;
        let err = read_list(&image(&list)).unwrap_err().to_string();
        assert!(err.contains("whole number"), "{err}");
        let err = format!("{:#}", read_list(b"not an image").unwrap_err());
        assert!(err.starts_with("cannot parse vmlinux: "), "{err}");
    }
}
