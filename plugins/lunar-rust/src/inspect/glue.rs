// SPDX-License-Identifier: GPL-2.0

//! The object checks of the glue objects of a built unit: the run-time parameter descriptors,
//! the data items, per-CPU locks, SRCU domains and atomic notifier heads, the C bridges and the
//! native Rust functions, read from the glue unit's object and the Rust object of each glue
//! object. [`check_owner`] checks the declarations against the compiled objects.
//!
//! lunar checks the glue exports, export markers and kCFI baseline. It also checks the
//! definitions of C data exports.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use object::{
    Endian,
    Object,
    ObjectSection,
    ObjectSymbol, //
};

use crate::error::{
    Context,
    Result, //
};
use crate::exports::ident;
use crate::facts::{
    ParamDefault,
    RustParam, //
};
use crate::generate_protocol::{
    DataPlacement,
    GlueEntry,
    ObjectGlue, //
};
use crate::inspect_protocol::{
    InspectMode,
    InspectObject, //
};
use crate::render::glue::CPrototype;
use crate::render::glue::{
    array_extent,
    c_type_syntax,
    includes,
    native_name, //
};

/// The section with the `sizeof` and `__alignof__` of `rwlock_t` of a glue unit with a per-CPU
/// rwlock.
pub const RWLOCK_LAYOUT: &str = ".discard.lunar_rwlock_layout";
/// `sizeof` and `__alignof__` of each `data` list item of a glue unit, in
/// entry order, read by the ELF gate and discarded at link time.
pub const DATA_LAYOUT: &str = ".discard.lunar_data_layout";

/// The sections a data item may be required to be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DataSection {
    ReadMostly,
    Rodata,
    Percpu,
}

/// The names of the glue of one object that its checks and its kCFI readings need.
#[derive(Debug, Default)]
pub struct GlueNames {
    /// The functions the glue unit defines.
    pub functions: BTreeSet<String>,
    /// Each C bridge of the unit with the Rust function it calls.
    pub direct: BTreeMap<String, String>,
    /// The targets of each indirect call, by caller.
    pub indirect: BTreeMap<String, Vec<String>>,
    /// The native functions that a feature header declares and Rust defines.
    pub native: BTreeSet<String>,
}

/// The names that the glue of the object `owner` defines and bridges, with each entry, helper
/// and included feature header checked as lunar checked them before it asked for the unit.
pub fn glue_names(owner: &str, glue: &ObjectGlue) -> Result<GlueNames> {
    let all: Vec<&GlueEntry> = glue.entries.iter().map(|derived| &derived.entry).collect();
    ensure!(
        !all.is_empty() || !glue.helpers.is_empty(),
        "{owner}: the object has glue = true, but its Rust sources define or name no glue; remove glue = true"
    );
    for header in includes(glue) {
        ensure!(
            header.ends_with(".h")
                && header
                    .split('/')
                    .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
                && header
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte)),
            "the feature header {header:?} cannot be included: a header path holds only letters, digits and /._-"
        );
    }
    let mut names = GlueNames::default();
    let mut bridges = BTreeSet::new();
    let mut namespaces = Vec::new();
    let mut entries = BTreeSet::new();
    // The helpers are functions of the unit, which the kCFI gate covers.
    for helper in &glue.helpers {
        let name = helper.name.as_str();
        ensure!(
            ident(name) && entries.insert(name) && names.functions.insert(name.to_string()),
            "invalid or duplicate helper {name}"
        );
    }
    for &entry in &all {
        let (name, functions) = match entry {
            GlueEntry::Export {
                prototype,
                namespace,
                ..
            } => {
                let proto = CPrototype::parse(prototype)?;
                let paired = format!("lunar_rust_export_{}", proto.name);
                ensure!(
                    bridges.insert(paired.clone()),
                    "duplicate Rust bridge {paired}"
                );
                namespaces.push(namespace.as_str());
                names.direct.insert(proto.name.into(), paired);
                (proto.name, vec![proto.name.to_string()])
            }
            GlueEntry::Hook { hook, prototype } => {
                let proto = CPrototype::parse(prototype)?;
                ensure!(
                    ident(hook)
                        && hook.starts_with("android_vh_")
                        && proto.ret == "void"
                        && !proto.args.is_empty(),
                    "invalid normal vendor hook declaration {hook}"
                );
                let bridge = format!("lunar_rust_vh_{}", proto.name);
                ensure!(
                    bridges.insert(bridge.clone()),
                    "duplicate Rust bridge {bridge}"
                );
                let probe = format!("lunar_rust_vh_probe_{}", proto.name);
                names.direct.insert(probe.clone(), bridge.clone());
                (
                    proto.name,
                    vec![
                        probe,
                        format!("{bridge}_register"),
                        format!("{bridge}_unregister"),
                    ],
                )
            }
            GlueEntry::Callback {
                prototype,
                target,
                args,
            } => {
                let proto = CPrototype::parse(prototype)?;
                ensure!(
                    ident(target) && target != proto.name,
                    "invalid callback target {target}"
                );
                proto.call_args(&proto.args, args.as_deref())?;
                names.direct.insert(proto.name.into(), target.clone());
                (proto.name, vec![proto.name.to_string()])
            }
            GlueEntry::Native { prototype } => {
                // A prototype, or `<function typedef> <name>`.
                let name = if prototype.contains('(') {
                    CPrototype::parse(prototype)?.name
                } else {
                    native_name(prototype)?
                };
                names.native.insert(name.into());
                (name, Vec::new())
            }
            GlueEntry::Trace { event, prototype } => {
                let proto = CPrototype::parse(prototype)?;
                ensure!(
                    ident(event)
                        && proto.name == format!("rust_do_trace_{event}")
                        && proto.ret == "void"
                        && !proto.args.is_empty(),
                    "invalid C trace bridge for {event}"
                );
                (proto.name, vec![proto.name.to_string()])
            }
            GlueEntry::Indirect {
                prototype,
                args,
                targets,
            } => {
                let proto = CPrototype::parse(prototype)?;
                let (_, params) = proto
                    .args
                    .split_first()
                    .context("indirect call requires a callback parameter")?;
                proto.call_args(params, args.as_deref())?;
                ensure!(
                    targets.iter().all(|target| ident(target))
                        && targets.iter().collect::<BTreeSet<_>>().len() == targets.len(),
                    "{}: invalid or duplicate indirect targets",
                    proto.name
                );
                names
                    .indirect
                    .insert(proto.name.to_string(), targets.clone());
                (proto.name, vec![proto.name.to_string()])
            }
            GlueEntry::Declared { data, .. } => {
                let name = &data.name;
                let mut array = data.c_type.split('[');
                let base = array.next().unwrap_or_default();
                ensure!(
                    ident(name)
                        && c_type_syntax(base.trim())
                        && array.all(|extent| extent.strip_suffix(']').is_some_and(array_extent)),
                    "{name}: invalid data type"
                );
                (name.as_str(), Vec::new())
            }
            GlueEntry::Srcu { name } => {
                ensure!(ident(name), "invalid SRCU domain {name:?}");
                (name.as_str(), Vec::new())
            }
            GlueEntry::AtomicNotifierHead { name } => {
                ensure!(ident(name), "invalid atomic notifier head {name:?}");
                (name.as_str(), Vec::new())
            }
            GlueEntry::PercpuSpinlock { name } => {
                ensure!(ident(name), "invalid per-CPU spinlock {name:?}");
                (name.as_str(), Vec::new())
            }
            GlueEntry::PercpuRwlock { name } => {
                ensure!(ident(name), "invalid per-CPU rwlock {name:?}");
                (name.as_str(), Vec::new())
            }
        };
        ensure!(entries.insert(name), "duplicate glue declaration {name}");
        for function in functions {
            ensure!(
                names.functions.insert(function.clone()),
                "duplicate glue function {function}"
            );
        }
    }
    for namespace in namespaces {
        ensure!(
            namespace.is_empty() || ident(namespace),
            "invalid export namespace {namespace:?}"
        );
    }
    Ok(names)
}

/// The Rust source of the glue object `owner`, its only one.
pub fn rust_leaf(owner: &InspectObject) -> Result<&str> {
    let mut rust = owner.sources.iter().filter(|s| s.ends_with(".rs"));
    match (rust.next(), rust.next()) {
        (Some(leaf), None) => Ok(leaf),
        _ => bail!(
            "{}: object glue requires a distinct Rust leaf and no conditional parts",
            owner.name
        ),
    }
}

/// The checks of the glue object `owner`, whose glue has the names `names`, against its glue
/// unit's object `c` and its Rust object `rust`, in a build pass of `mode`: the parameters,
/// the data items, the locks, SRCU domains and notifier heads, the bridges and the native
/// functions, in that order.
pub fn check_owner(
    owner: &InspectObject,
    names: &GlueNames,
    c: &object::File<'_>,
    rust: &object::File<'_>,
    mode: InspectMode,
) -> Result<()> {
    for param in &owner.params {
        check_rust_parameter(rust, param, mode)?;
    }
    let entries: Vec<GlueEntry> = owner
        .derived_glue
        .iter()
        .flat_map(|glue| glue.entries.iter().map(|derived| derived.entry.clone()))
        .collect();
    check_declared_data(&owner.name, &entries, c, rust)?;
    for entry in &entries {
        match entry {
            GlueEntry::PercpuSpinlock { name } => {
                check_percpu_lock(c, name, None)?;
            }
            GlueEntry::PercpuRwlock { name } => {
                check_percpu_lock(c, name, Some(percpu_rwlock_layout(c)?))?;
            }
            GlueEntry::Srcu { name } => ensure!(
                c.symbol_by_name(name)
                    .is_some_and(|symbol| !symbol.is_undefined()
                        && symbol.is_global()
                        && symbol.kind() == object::SymbolKind::Data),
                "missing generated SRCU domain {name}"
            ),
            GlueEntry::AtomicNotifierHead { name } => check_atomic_notifier_head(c, name)?,
            _ => {}
        }
    }
    for (name, target) in &names.direct {
        check_direct_bridge(c, rust, name, target)?;
    }
    for name in &names.native {
        check_rust_function(rust, name)?;
    }
    Ok(())
}

fn check_data_definition(
    object: &object::File<'_>,
    name: &str,
    size: u64,
    align: Option<u64>,
) -> Result<()> {
    let symbol = object
        .symbol_by_name(name)
        .with_context(|| format!("missing C data {name}"))?;
    ensure!(
        !symbol.is_undefined()
            && symbol.is_global()
            && symbol.kind() == object::SymbolKind::Data
            && symbol.size() == size,
        "{name}: C data definition must have the approved size and ELF kind"
    );
    if let Some(align) = align {
        let section =
            object.section_by_index(symbol.section_index().context("data without section")?)?;
        let offset = symbol
            .address()
            .checked_sub(section.address())
            .context("invalid data address")?;
        ensure!(
            align.is_power_of_two() && section.align() >= align && offset & (align - 1) == 0,
            "{name}: C data definition requires {align}-byte alignment"
        );
    }
    Ok(())
}

fn check_atomic_notifier_head(object: &object::File<'_>, name: &str) -> Result<()> {
    let symbol = object
        .symbol_by_name(name)
        .with_context(|| format!("missing generated atomic notifier head {name}"))?;
    let section = object.section_by_index(
        symbol
            .section_index()
            .with_context(|| format!("{name}: atomic notifier head without a section"))?,
    )?;
    ensure!(
        symbol.is_global()
            && symbol.kind() == object::SymbolKind::Data
            && symbol.size() > 0
            && matches!(
                section.kind(),
                object::SectionKind::Data | object::SectionKind::UninitializedData
            ),
        "{name}: expected a generated writable atomic notifier head"
    );
    Ok(())
}

fn check_data_section(object: &object::File<'_>, name: &str, kind: DataSection) -> Result<()> {
    let symbol = object.symbol_by_name(name).context("missing data symbol")?;
    let section =
        object.section_by_index(symbol.section_index().context("data without section")?)?;
    let (expected, expected_kind) = match kind {
        DataSection::Percpu => (".data..percpu", object::SectionKind::Data),
        DataSection::ReadMostly => (".data..read_mostly", object::SectionKind::Data),
        DataSection::Rodata => (".rodata", object::SectionKind::ReadOnlyData),
    };
    ensure!(
        section.name() == Ok(expected) && section.kind() == expected_kind,
        "{name}: C data definition must be in {expected}"
    );
    Ok(())
}

fn check_direct_bridge(
    c: &object::File<'_>,
    rust: &object::File<'_>,
    name: &str,
    target: &str,
) -> Result<()> {
    check_rust_function(rust, target).with_context(|| format!("C bridge {name}"))?;
    let symbol = c
        .symbol_by_name(name)
        .with_context(|| format!("missing C bridge {name}"))?;
    let section =
        c.section_by_index(symbol.section_index().context("C bridge without section")?)?;
    let start = symbol.address() - section.address();
    let targets: Vec<_> = section
        .relocations()
        .filter_map(|(at, relocation)| {
            if !(start..start + symbol.size()).contains(&at)
                || !matches!(
                    relocation.flags(),
                    object::RelocationFlags::Elf {
                        r_type: object::elf::R_AARCH64_CALL26 | object::elf::R_AARCH64_JUMP26,
                    }
                )
            {
                return None;
            }
            let object::RelocationTarget::Symbol(index) = relocation.target() else {
                return None;
            };
            c.symbol_by_index(index).ok()?.name().ok()
        })
        .collect();
    ensure!(
        targets == [target],
        "{name}: compiled C bridge calls {targets:?}, expected {target}"
    );
    Ok(())
}

fn check_rust_function(rust: &object::File<'_>, name: &str) -> Result<()> {
    ensure!(
        rust.symbol_by_name(name)
            .is_some_and(|symbol| !symbol.is_undefined()
                && symbol.is_global()
                && symbol.kind() == object::SymbolKind::Text),
        "missing Rust function {name} in owning leaf"
    );
    Ok(())
}

/// The `(size, alignment)` pairs of the generated data layout, none when
/// the unit has no `data` list item.
fn data_layouts(c: &object::File<'_>) -> Result<Vec<(u64, u64)>> {
    let Some(section) = c.section_by_name(DATA_LAYOUT) else {
        return Ok(Vec::new());
    };
    let data = section.data()?;
    ensure!(
        data.len() % 16 == 0,
        "invalid generated data layout size {}",
        data.len()
    );
    let endian = c.endianness();
    data.as_chunks::<16>()
        .0
        .iter()
        .map(|pair| {
            let size = endian.read_u64_bytes(pair[..8].try_into()?);
            let align = endian.read_u64_bytes(pair[8..].try_into()?);
            ensure!(
                size > 0 && align.is_power_of_two(),
                "invalid generated data size {size} or alignment {align}"
            );
            Ok((size, align))
        })
        .collect()
}

/// Pairs each `data` list item, in order, with the size and alignment the
/// generated C reports for it, and checks the Rust definition against both
/// and against the item's section rule.
fn check_declared_data(
    unit: &str,
    entries: &[GlueEntry],
    c: &object::File<'_>,
    rust: &object::File<'_>,
) -> Result<()> {
    let mut layouts = data_layouts(c)?.into_iter();
    for entry in entries {
        if let GlueEntry::Declared { data, .. } = entry {
            let (size, align) = layouts
                .next()
                .with_context(|| format!("{unit}: generated data layout misses {}", data.name))?;
            check_data_definition(rust, &data.name, size, Some(align))?;
            check_data_placement(rust, &data.name, data.placement)?;
        }
    }
    ensure!(
        layouts.next().is_none(),
        "{unit}: generated data layout has more items than the glue declares"
    );
    Ok(())
}

/// The section rule of a `data` list item: the qualifier written in the
/// declaration, or any writable storage when there is none.
fn check_data_placement(
    object: &object::File<'_>,
    name: &str,
    placement: DataPlacement,
) -> Result<()> {
    let section = match placement {
        DataPlacement::ReadMostly => DataSection::ReadMostly,
        DataPlacement::Rodata => DataSection::Rodata,
        DataPlacement::Percpu => DataSection::Percpu,
        DataPlacement::Writable => {
            let symbol = object.symbol_by_name(name).context("missing data symbol")?;
            let section =
                object.section_by_index(symbol.section_index().context("data without section")?)?;
            ensure!(
                section.kind() == object::SectionKind::UninitializedData
                    || (section.name() == Ok(".data")
                        && section.kind() == object::SectionKind::Data),
                "{name}: C data definition must be in .bss or .data"
            );
            return Ok(());
        }
    };
    check_data_section(object, name, section)
}

fn percpu_rwlock_layout(c: &object::File<'_>) -> Result<(u64, u64)> {
    let data = c
        .section_by_name(RWLOCK_LAYOUT)
        .context("missing generated rwlock_t layout")?
        .data()?;
    ensure!(data.len() == 16, "invalid generated rwlock_t layout size");
    let endian = c.endianness();
    let size = endian.read_u64_bytes(data[..8].try_into()?);
    let align = endian.read_u64_bytes(data[8..].try_into()?);
    ensure!(
        size > 0 && align.is_power_of_two(),
        "invalid generated rwlock_t size or alignment"
    );
    Ok((size, align))
}

fn check_percpu_lock(c: &object::File<'_>, name: &str, layout: Option<(u64, u64)>) -> Result<()> {
    let symbol = c
        .symbol_by_name(name)
        .context("missing generated per-CPU lock")?;
    let section = c.section_by_index(
        symbol
            .section_index()
            .context("per-CPU lock without section")?,
    )?;
    ensure!(
        symbol.is_global()
            && symbol.kind() == object::SymbolKind::Data
            && symbol.size() > 0
            && section.name() == Ok(".data..percpu"),
        "{name}: expected a generated per-CPU lock definition"
    );
    if let Some((size, align)) = layout {
        ensure!(
            symbol.size() == size,
            "{name}: per-CPU rwlock size {}, expected sizeof(rwlock_t) {size}",
            symbol.size()
        );
        ensure!(
            section.align() >= align && symbol.address() % align == 0,
            "{name}: per-CPU rwlock requires rwlock_t alignment {align}"
        );
    }
    Ok(())
}

fn parameter_target(
    rust: &object::File<'_>,
    relocation: &object::Relocation,
) -> Option<(object::SectionIndex, u64)> {
    let (index, address) = match relocation.target() {
        object::RelocationTarget::Symbol(index) => {
            let symbol = rust.symbol_by_index(index).ok()?;
            (symbol.section_index()?, symbol.address())
        }
        object::RelocationTarget::Section(index) => {
            (index, rust.section_by_index(index).ok()?.address())
        }
        _ => return None,
    };
    Some((index, address.checked_add_signed(relocation.addend())?))
}

/// The build pass as messages name it.
fn mode_name(mode: InspectMode) -> &'static str {
    match mode {
        InspectMode::Builtin => "builtin",
        InspectMode::Module => "module",
    }
}

fn check_rust_parameter(
    rust: &object::File<'_>,
    param: &RustParam,
    mode: InspectMode,
) -> Result<()> {
    let modular = mode == InspectMode::Module;
    let mode = mode_name(mode);
    let name = &param.name;
    let label = if modular {
        format!("{name}\0")
    } else {
        let prefix = param.prefix.as_ref().context("missing parameter prefix")?;
        format!("{prefix}.{name}\0")
    };
    let (ops, size) = match param.written.as_str() {
        "bool" => ("param_ops_bool", 1),
        "int" => ("param_ops_int", 4),
        "uint" => ("param_ops_uint", 4),
        "long" => ("param_ops_long", 8),
        "ulong" => ("param_ops_ulong", 8),
        other => bail!("{name}: unexpected prefixed parameter type {other}"),
    };
    let perm = u16::try_from(param.perm.context("missing parameter permissions")?)?;
    let perm = perm.to_le_bytes();
    // The initial value the source gives, as the storage holds it.
    let initial = match &param.default {
        Some(ParamDefault::Integer(value)) => {
            let bytes = value.to_le_bytes();
            let width = usize::try_from(size)?;
            ensure!(
                bytes[width..]
                    .iter()
                    .all(|byte| *byte == if *value < 0 { 0xff } else { 0 }),
                "{name}: the default {value} does not fit a {} parameter",
                param.written
            );
            Some(bytes[..width].to_vec())
        }
        Some(ParamDefault::Bool(value)) => Some(vec![u8::from(*value)]),
        Some(ParamDefault::String(other)) => {
            bail!("{name}: unexpected default {other:?} of a scalar parameter")
        }
        None => None,
    };
    let mut matched = 0;
    for section in rust
        .sections()
        .filter(|section| section.name() == Ok("__param"))
    {
        let relocations: BTreeMap<_, _> = section.relocations().collect();
        for (&start, relocation) in &relocations {
            let Some((index, address)) = parameter_target(rust, relocation) else {
                continue;
            };
            if rust
                .section_by_index(index)?
                .data_range(address, label.len() as u64)?
                != Some(label.as_bytes())
            {
                continue;
            }
            let bytes = section
                .data_range(section.address() + start, 40)?
                .context("parameter outside section")?;
            let pointers: BTreeMap<_, _> = relocations
                .range(start..start + 40)
                .map(|(offset, relocation)| (offset - start, relocation))
                .collect();
            ensure!(
                rust.is_64()
                    && rust.is_little_endian()
                    && bytes[24..28] == [perm[0], perm[1], 0xff, 0]
                    && pointers.len() == if modular { 4 } else { 3 }
                    && pointers.values().all(|relocation| relocation.flags()
                        == object::RelocationFlags::Elf {
                            r_type: object::elf::R_AARCH64_ABS64
                        }),
                "{name}: invalid Rust parameter layout, permissions, level or flags"
            );
            let points_to = |offset, expected| {
                pointers.get(&offset).is_some_and(|relocation| {
                    let object::RelocationTarget::Symbol(index) = relocation.target() else {
                        return false;
                    };
                    relocation.addend() == 0
                        && rust
                            .symbol_by_index(index)
                            .is_ok_and(|symbol| symbol.name() == Ok(expected))
                })
            };
            ensure!(
                if modular {
                    points_to(8, "__this_module")
                } else {
                    !pointers.contains_key(&8) && bytes[8..16] == [0; 8]
                },
                "{name}: invalid {mode} parameter module pointer"
            );
            let (index, address) = pointers
                .get(&32)
                .and_then(|relocation| parameter_target(rust, relocation))
                .context("parameter without Rust-owned storage")?;
            let storage = rust.section_by_index(index)?;
            ensure!(
                points_to(16, ops)
                    && matches!(
                        storage.kind(),
                        object::SectionKind::Data | object::SectionKind::UninitializedData
                    )
                    && address
                        .checked_sub(storage.address())
                        .is_some_and(
                            |offset| offset <= storage.size() && size <= storage.size() - offset
                        ),
                "{name}: invalid parameter operations or Rust-owned storage"
            );
            if let Some(initial) = &initial {
                let held = if storage.kind() == object::SectionKind::UninitializedData {
                    vec![0; initial.len()]
                } else {
                    storage
                        .data_range(address, size)?
                        .context("parameter storage outside its section")?
                        .to_vec()
                };
                ensure!(
                    held == *initial,
                    "{name}: the parameter storage starts as {held:02x?}, not the source's default"
                );
            }
            if let Some(symbol) = &param.symbol {
                check_data_definition(rust, symbol, size, None)?;
                let storage = rust
                    .symbol_by_name(symbol)
                    .context("missing parameter storage")?;
                ensure!(
                    storage.address() == address && storage.section_index() == Some(index),
                    "{name}: wrong parameter storage symbol"
                );
            }
            matched += 1;
        }
    }
    let label = label.trim_end_matches('\0');
    match matched {
        1 => Ok(()),
        0 => bail!("{name}: missing Rust parameter descriptor for {label}"),
        _ => bail!("{name}: {matched} Rust parameter descriptors for {label}"),
    }
}

#[cfg(test)]
mod tests {
    use object::write::{
        Object as WriteObject,
        Relocation,
        Symbol,
        SymbolSection, //
    };
    use object::{
        Architecture,
        BinaryFormat,
        Endianness,
        SectionKind,
        SymbolFlags,
        SymbolKind,
        SymbolScope, //
    };

    use super::*;
    use crate::generate_protocol::{
        DataDeclaration,
        DerivedEntry,
        Helper, //
    };
    use crate::params::{
        rust_declarations,
        rust_param, //
    };

    fn new() -> WriteObject<'static> {
        WriteObject::new(BinaryFormat::Elf, Architecture::Aarch64, Endianness::Little)
    }

    fn declared(
        name: &str,
        c_type: &str,
        placement: DataPlacement,
        export: Option<bool>,
    ) -> GlueEntry {
        GlueEntry::Declared {
            data: DataDeclaration {
                name: name.to_string(),
                c_type: c_type.to_string(),
                placement,
            },
            export,
        }
    }

    fn glue(entries: Vec<GlueEntry>) -> ObjectGlue {
        ObjectGlue {
            entries: entries
                .into_iter()
                .map(|entry| DerivedEntry {
                    entry,
                    header: Some("include/x.h".to_string()),
                    target_header: None,
                })
                .collect(),
            helpers: Vec::new(),
        }
    }

    #[test]
    fn glue_names_are_those_lunar_derived_for_the_unit() {
        let mut derived = glue(vec![
            GlueEntry::Export {
                prototype: "int get(int level)".to_string(),
                gpl: true,
                namespace: String::new(),
            },
            GlueEntry::Hook {
                hook: "android_vh_tick".to_string(),
                prototype: "void tick(void *data, int cpu)".to_string(),
            },
            GlueEntry::Callback {
                prototype: "int on_event(int value)".to_string(),
                target: "rust_on_event".to_string(),
                args: None,
            },
            GlueEntry::Native {
                prototype: "notifier_fn_t rust_notify".to_string(),
            },
            GlueEntry::Indirect {
                prototype: "int call(handler_t fn, int value)".to_string(),
                args: None,
                targets: vec!["rust_target".to_string()],
            },
            GlueEntry::Srcu {
                name: "readers".to_string(),
            },
            declared("count", "unsigned long", DataPlacement::Writable, None),
        ]);
        derived.helpers.push(Helper {
            name: "zeta".to_string(),
            prototype: "int zeta(int a)".to_string(),
            header: "include/z.h".to_string(),
        });
        let names = glue_names("owner", &derived).unwrap();
        assert_eq!(
            names.functions.iter().collect::<Vec<_>>(),
            [
                "call",
                "get",
                "lunar_rust_vh_probe_tick",
                "lunar_rust_vh_tick_register",
                "lunar_rust_vh_tick_unregister",
                "on_event",
                "zeta",
            ]
        );
        assert_eq!(
            names.direct.into_iter().collect::<Vec<_>>(),
            [
                ("get".to_string(), "lunar_rust_export_get".to_string()),
                (
                    "lunar_rust_vh_probe_tick".to_string(),
                    "lunar_rust_vh_tick".to_string()
                ),
                ("on_event".to_string(), "rust_on_event".to_string()),
            ]
        );
        assert_eq!(names.native.iter().collect::<Vec<_>>(), ["rust_notify"]);
        assert_eq!(
            names.indirect.into_iter().collect::<Vec<_>>(),
            [("call".to_string(), vec!["rust_target".to_string()])]
        );
        // The checks lunar ran before it asked for the unit hold here too.
        let error = glue_names("owner", &glue(Vec::new())).unwrap_err();
        assert!(format!("{error}").contains("remove glue = true"), "{error}");
        let twice = glue(vec![
            GlueEntry::Srcu {
                name: "readers".to_string(),
            },
            GlueEntry::Srcu {
                name: "readers".to_string(),
            },
        ]);
        let error = glue_names("owner", &twice).unwrap_err();
        assert_eq!(format!("{error}"), "duplicate glue declaration readers");
    }

    #[test]
    fn rust_parameter_gate_checks_integer_descriptor_and_relocations() {
        use InspectMode::{
            Builtin,
            Module, //
        };

        let data_symbol = |name: &str, value: u64, size: u64, section: SymbolSection| Symbol {
            name: name.as_bytes().to_vec(),
            value,
            size,
            kind: SymbolKind::Data,
            scope: SymbolScope::Dynamic,
            weak: false,
            section,
            flags: SymbolFlags::None,
        };
        let parameters: Vec<RustParam> = rust_declarations(
            "lunar::params! { LIMIT: i32 { prefix: mixed, perm: root_read, symbol: true }, }",
        )
        .into_iter()
        .map(rust_param)
        .collect();

        // `LIMIT` defaults to 0: storage starting at 1 or a second descriptor fails.
        for (prefix, perm, ops, arg, modular, initial, copies, passed) in [
            (
                "mixed",
                0o400u16,
                "param_ops_int",
                "limit",
                false,
                0u8,
                1,
                true,
            ),
            ("mixed", 0o400, "param_ops_int", "limit", true, 0, 1, true),
            ("other", 0o400, "param_ops_int", "limit", false, 0, 1, false),
            ("mixed", 0o600, "param_ops_int", "limit", false, 0, 1, false),
            (
                "mixed",
                0o400,
                "param_ops_uint",
                "limit",
                false,
                0,
                1,
                false,
            ),
            (
                "mixed",
                0o400,
                "param_ops_int",
                "unrelated",
                false,
                0,
                1,
                false,
            ),
            ("mixed", 0o400, "param_ops_int", "limit", false, 1, 1, false),
            ("mixed", 0o400, "param_ops_int", "limit", true, 1, 1, false),
            ("mixed", 0o400, "param_ops_int", "limit", false, 0, 2, false),
        ] {
            let mut c = new();
            let storage = c.add_section(vec![], b".data".to_vec(), SectionKind::Data);
            c.append_section_data(storage, &[initial, 0, 0, 0], 4);
            let params = c.add_section(vec![], b"__param".to_vec(), SectionKind::Data);
            let strs = c.add_section(vec![], b".rodata".to_vec(), SectionKind::ReadOnlyData);
            let name = if modular {
                "limit\0".to_string()
            } else {
                format!("{prefix}.limit\0")
            };
            let label_off = c.append_section_data(strs, b"pad\0", 1) + 4;
            c.append_section_data(strs, name.as_bytes(), 1);
            let label = c.section_symbol(strs);
            let mut descriptor = [0; 40];
            descriptor[24..26].copy_from_slice(&perm.to_le_bytes());
            descriptor[26] = 0xff;
            let bases: Vec<u64> = (0..copies)
                .map(|_| c.append_section_data(params, &descriptor, 8))
                .collect();
            c.add_symbol(data_symbol(
                "descriptor",
                0,
                40,
                SymbolSection::Section(params),
            ));
            let operation = c.add_symbol(data_symbol(ops, 0, 0, SymbolSection::Undefined));
            let argument = if arg == "limit" {
                c.add_symbol(data_symbol(arg, 0, 4, SymbolSection::Section(storage)))
            } else {
                c.add_symbol(data_symbol(arg, 0, 0, SymbolSection::Undefined))
            };
            let mut relocations = vec![
                (0, label, i64::try_from(label_off).unwrap()),
                (16, operation, 0),
                (32, argument, 0),
            ];
            if modular {
                let this_module =
                    c.add_symbol(data_symbol("__this_module", 0, 0, SymbolSection::Undefined));
                relocations.push((8, this_module, 0));
            }
            for base in &bases {
                for &(offset, symbol, addend) in &relocations {
                    c.add_relocation(
                        params,
                        Relocation {
                            offset: base + offset,
                            symbol,
                            addend,
                            flags: object::RelocationFlags::Elf {
                                r_type: object::elf::R_AARCH64_ABS64,
                            },
                        },
                    )
                    .unwrap();
                }
            }
            let c = c.write().unwrap();
            let c = object::File::parse(c.as_slice()).unwrap();
            for (mode, expected) in [(Builtin, passed && !modular), (Module, passed && modular)] {
                assert_eq!(
                    check_rust_parameter(&c, &parameters[0], mode).is_ok(),
                    expected,
                    "prefix={prefix}, perm={perm:o}, ops={ops}, arg={arg}, modular={modular}, initial={initial}, copies={copies}, mode={mode:?}"
                );
            }
        }
    }

    #[test]
    fn glue_atomic_notifier_head_requires_generated_writable_storage() {
        for (kind, scope, size, expected) in [
            (
                SectionKind::UninitializedData,
                SymbolScope::Linkage,
                16,
                true,
            ),
            (SectionKind::Data, SymbolScope::Linkage, 32, true),
            (SectionKind::ReadOnlyData, SymbolScope::Linkage, 16, false),
            (SectionKind::Data, SymbolScope::Compilation, 16, false),
            (SectionKind::Data, SymbolScope::Linkage, 0, false),
        ] {
            let mut object = new();
            let section = object.add_section(Vec::new(), b".notifiers".to_vec(), kind);
            if kind == SectionKind::UninitializedData {
                object.append_section_bss(section, size, 8);
            } else {
                object.append_section_data(section, &[0; 32], 8);
            }
            object.add_symbol(Symbol {
                name: b"notifiers".to_vec(),
                value: 0,
                size,
                kind: SymbolKind::Data,
                scope,
                weak: false,
                section: SymbolSection::Section(section),
                flags: SymbolFlags::None,
            });
            let bytes = object.write().unwrap();
            let object = object::File::parse(bytes.as_slice()).unwrap();
            assert_eq!(
                check_atomic_notifier_head(&object, "notifiers").is_ok(),
                expected
            );
            assert!(check_atomic_notifier_head(&object, "missing").is_err());
        }
    }

    #[test]
    fn glue_data_layout_and_placement_come_from_the_objects() {
        let mut c = new();
        let layout = c.add_section(
            Vec::new(),
            DATA_LAYOUT.as_bytes().to_vec(),
            SectionKind::Data,
        );
        let pairs: Vec<u8> = [8u64, 8, 4, 4]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        c.append_section_data(layout, &pairs, 8);
        let c_bytes = c.write().unwrap();
        let c = object::File::parse(c_bytes.as_slice()).unwrap();
        assert_eq!(data_layouts(&c).unwrap(), [(8, 8), (4, 4)]);
        let empty = new().write().unwrap();
        assert!(
            data_layouts(&object::File::parse(empty.as_slice()).unwrap())
                .unwrap()
                .is_empty()
        );

        for (section, kind, placement, expected) in [
            (
                ".bss",
                SectionKind::UninitializedData,
                DataPlacement::Writable,
                true,
            ),
            (".data", SectionKind::Data, DataPlacement::Writable, true),
            (
                ".rodata",
                SectionKind::ReadOnlyData,
                DataPlacement::Writable,
                false,
            ),
            (
                ".rodata",
                SectionKind::ReadOnlyData,
                DataPlacement::Rodata,
                true,
            ),
            (".data", SectionKind::Data, DataPlacement::ReadMostly, false),
            (
                ".data..read_mostly",
                SectionKind::Data,
                DataPlacement::ReadMostly,
                true,
            ),
            (
                ".data..percpu",
                SectionKind::Data,
                DataPlacement::Percpu,
                true,
            ),
        ] {
            let mut rust = new();
            let id = rust.add_section(Vec::new(), section.as_bytes().to_vec(), kind);
            if kind == SectionKind::UninitializedData {
                rust.append_section_bss(id, 8, 8);
            } else {
                rust.append_section_data(id, &[0; 8], 8);
            }
            rust.add_symbol(Symbol {
                name: b"value".to_vec(),
                value: 0,
                size: 8,
                kind: SymbolKind::Data,
                scope: SymbolScope::Linkage,
                weak: false,
                section: SymbolSection::Section(id),
                flags: SymbolFlags::None,
            });
            let bytes = rust.write().unwrap();
            let rust = object::File::parse(bytes.as_slice()).unwrap();
            assert_eq!(
                check_data_placement(&rust, "value", placement).is_ok(),
                expected,
                "{section} {placement:?}"
            );
            assert!(check_data_definition(&rust, "value", 8, Some(8)).is_ok());
            assert!(check_data_definition(&rust, "value", 4, Some(4)).is_err());
        }
    }

    #[test]
    fn glue_data_items_are_paired_with_the_layout_table_in_order() {
        let c_object = |pairs: Option<&[u64]>| {
            let mut c = new();
            if let Some(pairs) = pairs {
                let id = c.add_section(
                    Vec::new(),
                    DATA_LAYOUT.as_bytes().to_vec(),
                    SectionKind::Data,
                );
                let bytes: Vec<u8> = pairs.iter().flat_map(|v| v.to_le_bytes()).collect();
                c.append_section_data(id, &bytes, 8);
            }
            c.write().unwrap()
        };
        let mut rust = new();
        let bss = rust.add_section(Vec::new(), b".bss".to_vec(), SectionKind::UninitializedData);
        rust.append_section_bss(bss, 8, 8);
        let rodata = rust.add_section(Vec::new(), b".rodata".to_vec(), SectionKind::ReadOnlyData);
        rust.append_section_data(rodata, &[0; 4], 4);
        for (name, size, section) in [("a", 8, bss), ("b", 4, rodata)] {
            rust.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: 0,
                size,
                kind: SymbolKind::Data,
                scope: SymbolScope::Linkage,
                weak: false,
                section: SymbolSection::Section(section),
                flags: SymbolFlags::None,
            });
        }
        let rust = rust.write().unwrap();
        let rust = object::File::parse(rust.as_slice()).unwrap();
        let entries = [
            declared("a", "unsigned long", DataPlacement::Writable, None),
            declared("b", "int", DataPlacement::Rodata, Some(false)),
        ];
        let check = |pairs: Option<&[u64]>, entries: &[GlueEntry]| {
            let c = c_object(pairs);
            let c = object::File::parse(c.as_slice()).unwrap();
            check_declared_data("unit", entries, &c, &rust).map_err(|err| format!("{err:#}"))
        };

        check(Some(&[8, 8, 4, 4]), &entries).unwrap();
        let err = check(Some(&[8, 8, 8, 4]), &entries).unwrap_err();
        assert!(err.contains("b: C data definition must have"), "{err}");
        let err = check(Some(&[4, 4, 8, 8]), &entries).unwrap_err();
        assert!(err.contains("a: C data definition must have"), "{err}");
        let err = check(
            Some(&[8, 8, 4, 4]),
            &[
                declared("a", "unsigned long", DataPlacement::Writable, None),
                declared("b", "int", DataPlacement::Writable, None),
            ],
        )
        .unwrap_err();
        assert!(
            err.contains("b: C data definition must be in .bss or .data"),
            "{err}"
        );
        let err = check(None, &entries).unwrap_err();
        assert!(
            err.contains("unit: generated data layout misses a"),
            "{err}"
        );
        let err = check(Some(&[8, 8, 4, 4, 4, 4]), &entries).unwrap_err();
        assert!(err.contains("more items than the glue declares"), "{err}");
        check(None, &[]).unwrap();
    }

    #[test]
    fn glue_data_checks_sections_and_alignment() {
        for (name, kind, expected) in [
            (".bss.counts", SectionKind::UninitializedData, None),
            (".data", SectionKind::Data, None),
            (
                ".data..read_mostly",
                SectionKind::Data,
                Some(DataSection::ReadMostly),
            ),
            (
                ".rodata",
                SectionKind::ReadOnlyData,
                Some(DataSection::Rodata),
            ),
            (
                ".data..percpu",
                SectionKind::Data,
                Some(DataSection::Percpu),
            ),
            (".data.unrelated", SectionKind::Data, None),
        ] {
            let mut elf = new();
            let section = elf.add_section(vec![], name.as_bytes().to_vec(), kind);
            if kind == SectionKind::UninitializedData {
                elf.append_section_bss(section, 8, 8);
            } else {
                elf.append_section_data(section, &[0; 8], 8);
            }
            elf.add_symbol(Symbol {
                name: b"storage".to_vec(),
                value: 0,
                size: 8,
                kind: SymbolKind::Data,
                scope: SymbolScope::Dynamic,
                weak: false,
                section: SymbolSection::Section(section),
                flags: SymbolFlags::None,
            });
            let bytes = elf.write().unwrap();
            let parsed = object::File::parse(bytes.as_slice()).unwrap();
            assert!(check_data_definition(&parsed, "storage", 8, Some(8)).is_ok());
            assert!(check_data_definition(&parsed, "storage", 8, Some(16)).is_err());
            assert!(check_data_definition(&parsed, "storage", 8, Some(0)).is_err());
            for section in [
                DataSection::ReadMostly,
                DataSection::Rodata,
                DataSection::Percpu,
            ] {
                assert_eq!(
                    check_data_section(&parsed, "storage", section).is_ok(),
                    Some(section) == expected
                );
            }
            assert_eq!(
                check_percpu_lock(&parsed, "storage", None).is_ok(),
                expected == Some(DataSection::Percpu)
            );
        }
    }

    #[test]
    fn glue_percpu_rwlock_gate_checks_size_and_alignment() {
        for (size, align, offset, expected_error) in [
            (8, 8, 0, None),
            (1, 8, 0, Some("sizeof(rwlock_t)")),
            (8, 4, 0, Some("alignment")),
            (8, 8, 4, Some("alignment")),
        ] {
            let mut elf = new();
            let layout = elf.add_section(
                vec![],
                RWLOCK_LAYOUT.as_bytes().to_vec(),
                SectionKind::ReadOnlyData,
            );
            elf.append_section_data(layout, &8u64.to_le_bytes(), 8);
            elf.append_section_data(layout, &8u64.to_le_bytes(), 8);
            let percpu = elf.add_section(vec![], b".data..percpu".to_vec(), SectionKind::Data);
            elf.append_section_data(percpu, &[0; 16], align);
            elf.add_symbol(Symbol {
                name: b"lock".to_vec(),
                value: offset,
                size,
                kind: SymbolKind::Data,
                scope: SymbolScope::Dynamic,
                weak: false,
                section: SymbolSection::Section(percpu),
                flags: SymbolFlags::None,
            });
            let bytes = elf.write().unwrap();
            let parsed = object::File::parse(bytes.as_slice()).unwrap();
            let layout = percpu_rwlock_layout(&parsed).unwrap();
            let result = check_percpu_lock(&parsed, "lock", Some(layout));
            if let Some(expected) = expected_error {
                assert!(format!("{}", result.unwrap_err()).contains(expected));
            } else {
                result.unwrap();
            }
        }
    }
}
