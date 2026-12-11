// SPDX-License-Identifier: GPL-2.0

//! The arm64 kCFI decoder: the type hash in front of a function and the checked indirect calls
//! in its body. [`read_kcfi`] reads the hashes and [`checked_indirect_branches`] finds the calls.
//!
//! lunar uses a separate decoder for module comparison and the manifest kCFI pins.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use object::{
    Architecture,
    Object,
    ObjectSection,
    ObjectSymbol,
    SymbolKind, //
};

use crate::error::{
    Context,
    Result, //
};

#[derive(Debug, Clone)]
pub struct FunctionRef {
    pub object: String,
    pub name: String,
    pub section: String,
    /// Section offset, including for linked ET_EXEC/ET_DYN files.
    pub offset: u64,
    pub address: u64,
    pub size: u64,
    pub prefix_hash: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSite {
    pub hash: u32,
    /// Offset of BLR/BR from the containing function's entry.
    pub offset: u64,
    pub check_offset: u64,
}

fn words(code: &[u8]) -> Vec<u32> {
    code.as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect()
}

/// A function's entry identity and checked indirect calls, without layout heuristics.
#[derive(Debug, Clone)]
pub struct KcfiFunction {
    pub reference: FunctionRef,
    pub calls: Vec<CallSite>,
}

/// Read the selected native arm64 functions of the object `path` with the bytes `data`, using
/// the same decoder as lunar's module comparison.
pub fn read_kcfi(
    path: &str,
    data: &[u8],
    select: impl Fn(&str) -> bool,
) -> Result<Vec<KcfiFunction>> {
    let file = object::File::parse(data).context("kCFI requires a native ELF object")?;
    if file.architecture() != Architecture::Aarch64 || !file.is_little_endian() {
        bail!("{path}: kCFI requires little-endian arm64");
    }
    let mut mappings: BTreeMap<usize, BTreeMap<u64, bool>> = BTreeMap::new();
    let mut ends: BTreeMap<usize, BTreeSet<u64>> = BTreeMap::new();
    for symbol in file.symbols().filter(|s| !s.is_undefined()) {
        let (Ok(name), Some(index)) = (symbol.name(), symbol.section_index()) else {
            continue;
        };
        let section = file.section_by_index(index)?;
        let offset = symbol.address().saturating_sub(section.address());
        if matches!(name.split('.').next(), Some("$d" | "$x")) {
            mappings
                .entry(index.0)
                .or_default()
                .insert(offset, name.starts_with("$d"));
        }
        if symbol.kind() == SymbolKind::Text {
            ends.entry(index.0).or_default().insert(offset);
        }
    }
    let mut functions = Vec::new();
    for symbol in file.symbols().filter(|s| !s.is_undefined()) {
        let name = symbol.name()?;
        if !select(name) {
            continue;
        }
        if symbol.kind() != SymbolKind::Text {
            bail!("{path}: kCFI candidate {name} is not a function");
        }
        let index = symbol
            .section_index()
            .context("kCFI function has no section")?;
        let section = file.section_by_index(index)?;
        let offset = symbol
            .address()
            .checked_sub(section.address())
            .context("invalid function address")?;
        let bytes = section.data()?;
        let start = usize::try_from(offset)?;
        let size = if symbol.size() != 0 {
            symbol.size()
        } else {
            ends.get(&index.0)
                .and_then(|ends| {
                    ends.range((
                        std::ops::Bound::Excluded(offset),
                        std::ops::Bound::Unbounded,
                    ))
                    .next()
                })
                .copied()
                .unwrap_or(bytes.len() as u64)
                .checked_sub(offset)
                .context("invalid function end")?
        };
        let end = usize::try_from(offset.checked_add(size).context("function size overflow")?)?;
        let code = bytes
            .get(start..end)
            .context("function exceeds its section")?;
        let prefix_hash = start
            .checked_sub(4)
            .filter(|p| {
                mappings
                    .get(&index.0)
                    .and_then(|m| m.range(..=(*p as u64)).next_back())
                    .is_some_and(|(_, is_data)| *is_data)
            })
            .and_then(|p| bytes.get(p..start))
            .map(|b| u32::from_le_bytes(b.try_into().expect("four-byte prefix")));
        functions.push(KcfiFunction {
            reference: FunctionRef {
                object: path.to_string(),
                name: name.to_string(),
                section: section.name()?.to_string(),
                offset,
                address: symbol.address(),
                size,
                prefix_hash,
            },
            calls: call_sites(code),
        });
    }
    Ok(functions)
}

/// Independently enumerate native checked branches in every executable section of a Rust root.
/// Arm64 kCFI's BRK marker identifies a check even when its instruction sequence is unfamiliar;
/// no such check may disappear because call_sites failed to decode it or a record was deleted.
pub fn checked_indirect_branches(path: &str, data: &[u8]) -> Result<BTreeSet<(String, u64)>> {
    let file = object::File::parse(data)?;
    if file.architecture() != Architecture::Aarch64 || !file.is_little_endian() {
        bail!("indirect branch inventory requires little-endian arm64");
    }
    let mut branches = BTreeSet::new();
    for section in file
        .sections()
        .filter(|s| s.kind() == object::SectionKind::Text)
    {
        let code = section.data()?;
        let instructions = words(code);
        let decoded = call_sites(code);
        let mut markers = BTreeSet::new();
        for (at, word) in instructions.iter().enumerate() {
            // BRK #0x82xx is LLVM's arm64 kCFI failure trap. It is independent of the
            // expected hash registers, function symbols and catalogue metadata.
            if word & 0xffe0_001f == 0xd420_0000 && (word >> 5) & 0xff00 == 0x8200 {
                let offset = (at * 4) as u64;
                let sites = decoded
                    .iter()
                    .filter(|s| s.check_offset < offset && offset < s.offset)
                    .collect::<Vec<_>>();
                if sites.len() != 1 {
                    bail!(
                        "{path}: {}+0x{offset:x}: undecodable indirect kCFI check",
                        section.name()?
                    );
                }
                markers.insert(sites[0].offset);
            }
            // BLR is always an indirect call (unlike BR, which can implement a jump table).
            if indirect_branch(*word).is_some_and(|(_, link)| link)
                && !decoded.iter().any(|s| s.offset == (at * 4) as u64)
            {
                bail!(
                    "{path}: {}+0x{:x}: undecodable or unchecked indirect call",
                    section.name()?,
                    at * 4
                );
            }
        }
        for site in decoded {
            if !markers.contains(&site.offset) {
                bail!("decoded indirect call has no independent kCFI marker");
            }
            branches.insert((section.name()?.to_owned(), site.offset));
        }
    }
    Ok(branches)
}

fn kcfi_load(word: u32) -> Option<(u8, u8)> {
    if word & 0xffff_fc00 != 0xb85f_c000 {
        return None;
    }
    let target = ((word >> 5) & 31) as u8;
    let loaded = (word & 31) as u8;
    // LLVM 22 uses W9 with a tail-call target in X16. Earlier compilers use W16.
    // Neither the loaded hash nor the branch target may be overwritten by W17's
    // expected hash, and loading the hash must not destroy the target address.
    (target != 17 && target != 31 && loaded != 17 && loaded != 31 && target != loaded)
        .then_some((target, loaded))
}

fn kcfi_movz(word: u32) -> Option<u16> {
    (word & 0xffe0_001f == 0x5280_0011).then_some(((word >> 5) & 0xffff) as u16)
}

fn kcfi_movk_low(word: u32) -> Option<u16> {
    (word & 0xffe0_001f == 0x7280_0011).then_some(((word >> 5) & 0xffff) as u16)
}

fn kcfi_movk(word: u32) -> Option<u16> {
    (word & 0xffe0_001f == 0x72a0_0011).then_some(((word >> 5) & 0xffff) as u16)
}

fn indirect_branch(word: u32) -> Option<(u8, bool)> {
    match word & 0xffff_fc1f {
        0xd61f_0000 => Some((((word >> 5) & 31) as u8, false)),
        0xd63f_0000 => Some((((word >> 5) & 31) as u8, true)),
        _ => None,
    }
}

fn call_sites(code: &[u8]) -> Vec<CallSite> {
    let instructions = words(code);
    let mut sites = Vec::new();
    for (index, word) in instructions.iter().enumerate() {
        let Some((register, loaded)) = kcfi_load(*word) else {
            continue;
        };
        let mut lo = None;
        let mut hi = None;
        let mut last_move = index;
        for (next, word) in instructions.iter().enumerate().skip(index + 1).take(4) {
            if let Some(imm) = kcfi_movz(*word).or_else(|| kcfi_movk_low(*word)) {
                lo = Some(imm);
                // Vendor clang also emits MOVK for both halves. Both writes
                // together define all 32 bits regardless of W17's old value.
                hi = None;
                last_move = next;
            } else if let Some(imm) = kcfi_movk(*word).filter(|_| lo.is_some()) {
                hi = Some(imm);
                last_move = next;
            }
        }
        let (Some(lo), Some(hi)) = (lo, hi) else {
            continue;
        };
        let mut compared = false;
        let mut conditional = false;
        let mut trapped = false;
        for (next, word) in instructions.iter().enumerate().skip(last_move + 1).take(8) {
            if *word == (0x6b11_001f | (u32::from(loaded) << 5)) {
                // CMP the actual loaded hash register with W17.
                compared = true;
            } else if compared && word & 0xff00_001f == 0x5400_0000 {
                // B.EQ
                conditional = true;
            } else if conditional
                && word & 0xffe0_001f == 0xd420_0000
                && (word >> 5) & 0xff00 == 0x8200
            {
                trapped = true;
            } else if let Some((target, _)) = indirect_branch(*word) {
                if trapped && target == register {
                    sites.push(CallSite {
                        hash: u32::from(lo) | (u32::from(hi) << 16),
                        offset: (next * 4) as u64,
                        check_offset: (index * 4) as u64,
                    });
                }
                break;
            }
        }
    }
    sites
}

#[cfg(test)]
mod tests {
    use object::write::{
        Object as WriteObject,
        Symbol,
        SymbolSection, //
    };
    use object::{
        BinaryFormat,
        SectionKind,
        SymbolFlags,
        SymbolScope, //
    };

    use super::*;

    fn bytes(instructions: &[u32]) -> Vec<u8> {
        instructions.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn check_sequence() -> Vec<u32> {
        vec![
            0xb85f_c110,
            0xd503_201f,
            0x5282_4691,
            0x72b5_79b1,
            0x6b11_021f,
            0x5400_0040,
            0xd430_4400,
            0xd63f_0100,
        ]
    }

    #[test]
    fn known_kcfi_encodings() {
        assert_eq!(kcfi_load(0xb85f_c110), Some((8, 16))); // LDUR W16, [X8, #-4]
        assert_eq!(kcfi_load(0xb85f_c209), Some((16, 9))); // LDUR W9, [X16, #-4]
        assert_eq!(kcfi_movz(0x5282_4691), Some(0x1234));
        assert_eq!(kcfi_movk(0x72b5_79b1), Some(0xabcd));
        assert_eq!(kcfi_movk_low(0x7296_86d1), Some(0xb436));
        assert_eq!(kcfi_movz(0x5282_4690), None); // wrong destination
        assert_eq!(kcfi_movk(0x7295_79b1), None); // wrong halfword
    }

    #[test]
    fn extracts_checked_calls_with_nonadjacent_moves_and_tail_calls() {
        let mut sequence = check_sequence();
        assert_eq!(
            call_sites(&bytes(&sequence)),
            vec![CallSite {
                hash: 0xabcd_1234,
                offset: 28,
                check_offset: 0
            }]
        );
        sequence[7] = 0xd61f_0100; // BR X8
        assert_eq!(call_sites(&bytes(&sequence))[0].hash, 0xabcd_1234);
        sequence[2] = 0x7282_4691; // MOVK W17, #0x1234 (vendor clang)
        assert_eq!(call_sites(&bytes(&sequence))[0].hash, 0xabcd_1234);
        sequence[7] = 0xd63f_0120; // BLR X9
        assert!(call_sites(&bytes(&sequence)).is_empty());
        sequence[7] = 0xd63f_0100;
        sequence[6] = 0xd420_0000; // unrelated BRK
        assert!(call_sites(&bytes(&sequence)).is_empty());
        assert!(call_sites(&bytes(&sequence[..4])).is_empty());
    }

    #[test]
    fn llvm22_tail_call_tracks_the_loaded_hash_register() {
        let mut sequence = vec![
            0xb85f_c209, // LDUR W9, [X16, #-4]
            0x729c_8c91, // MOVK W17, #0xe464
            0x72b8_0d31, // MOVK W17, #0xc069, LSL #16
            0x6b11_013f, // CMP W9, W17
            0x5400_0040, // B.EQ past the trap
            0xd430_4600, // BRK #0x8230
            0xd61f_0200, // BR X16
        ];
        assert_eq!(call_sites(&bytes(&sequence))[0].hash, 0xc069_e464);
        sequence[3] = 0x6b11_021f; // Comparing W16 does not check the loaded W9 hash.
        assert!(call_sites(&bytes(&sequence)).is_empty());
        sequence[3] = 0x6b11_013f;
        sequence[6] = 0xd61f_0120; // BR X9 does not call the checked target X16.
        assert!(call_sites(&bytes(&sequence)).is_empty());
        for invalid in [
            0xb85f_c211,
            0xb85f_c210,
            0xb85f_c230,
            0xb85f_c3f0,
            0xb85f_c21f,
        ] {
            assert!(kcfi_load(invalid).is_none());
        }
    }

    /// An arm64 object with `code` in `.text` behind a data mapping symbol, and `symbols`.
    fn text_object(code: &[u32], symbols: &[(&str, u64, SymbolKind, u64)]) -> Vec<u8> {
        let mut object = WriteObject::new(
            BinaryFormat::Elf,
            Architecture::Aarch64,
            object::Endianness::Little,
        );
        let text = object.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        object.append_section_data(text, &bytes(code), 4);
        for &(name, value, kind, size) in symbols {
            object.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value,
                size,
                kind,
                scope: SymbolScope::Compilation,
                weak: false,
                section: SymbolSection::Section(text),
                flags: SymbolFlags::None,
            });
        }
        object.write().unwrap()
    }

    #[test]
    fn aarch64_mapping_symbols_reject_instruction_prefixes() {
        let data = text_object(
            &[0x1122_3344, 0x1400_0001, 0xd65f_03c0],
            &[
                ("$d.0", 0, SymbolKind::Label, 0),
                ("$x.1", 4, SymbolKind::Label, 0),
                ("typed", 4, SymbolKind::Text, 4),
                ("direct_only", 8, SymbolKind::Text, 4),
            ],
        );
        let functions = read_kcfi("mapping.ko", &data, |name| !name.starts_with('$')).unwrap();
        let hash = |name| {
            functions
                .iter()
                .find(|f| f.reference.name == name)
                .unwrap()
                .reference
                .prefix_hash
        };
        assert_eq!(hash("typed"), Some(0x1122_3344));
        assert_eq!(hash("direct_only"), None);
        assert!(functions.iter().all(|f| f.reference.object == "mapping.ko"));
    }

    #[test]
    fn a_selected_data_symbol_and_a_foreign_object_fail() {
        let data = text_object(&[0xd65f_03c0], &[("datum", 0, SymbolKind::Data, 4)]);
        let error = read_kcfi("a.o", &data, |name| name == "datum").unwrap_err();
        assert_eq!(
            format!("{error:#}"),
            "a.o: kCFI candidate datum is not a function"
        );
        let mut object = WriteObject::new(
            BinaryFormat::Elf,
            Architecture::X86_64,
            object::Endianness::Little,
        );
        object.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        let error = read_kcfi("x.o", &object.write().unwrap(), |_| true).unwrap_err();
        assert_eq!(
            format!("{error:#}"),
            "x.o: kCFI requires little-endian arm64"
        );
        assert!(read_kcfi("bad.o", b"not elf", |_| true).is_err());
    }

    #[test]
    fn every_checked_branch_needs_its_marker_and_every_call_its_check() {
        let mut code = check_sequence();
        let data = text_object(&code, &[("caller", 0, SymbolKind::Text, 32)]);
        assert_eq!(
            checked_indirect_branches("a.o", &data).unwrap(),
            BTreeSet::from([(".text".to_string(), 28)])
        );
        code[4] = 0xd503_201f; // The comparison is gone: the BLR is unchecked.
        let data = text_object(&code, &[("caller", 0, SymbolKind::Text, 32)]);
        let error = checked_indirect_branches("a.o", &data).unwrap_err();
        assert!(format!("{error:#}").contains("undecodable"), "{error:#}");
    }
}
