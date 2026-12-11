// SPDX-License-Identifier: GPL-2.0

//! Fail-closed kCFI checks for native Rust hook and parameter trampolines.
//! The checks read copies of one unit's objects by their paths within the unit.
//! A kCFI mismatch reports [`KCFI_MISMATCH`] and identifies the object.
//! Any other error also fails the gate.
//!
//! The checks omit the feature's `lunar_kcfi_types.o`. A registered
//! route resolves the object's own definitions, then the kernel's, and an external indirect
//! target comes from the kernel's definitions alone.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use object::{
    Object,
    ObjectSection,
    ObjectSymbol,
    RelocationKind,
    RelocationTarget,
    SectionIndex,
    SymbolKind, //
};

use super::exports::object_of;
use super::kcfi::{
    self as kocompare,
    KcfiFunction, //
};
use super::Objects;
use crate::error::{
    Context,
    Error,
    Result, //
};
use crate::inspect_protocol::InspectBuild;
use crate::render::{
    glue::glue_leaf,
    native::leaf_of as native_leaf, //
};

/// The code of a kCFI hash that differs from the C side's.
pub const KCFI_MISMATCH: &str = "kmi.kcfi_mismatch";

/// How messages name the image.
const VMLINUX: &str = "vmlinux";

fn candidate(name: &str) -> bool {
    name.starts_with("lunar_hook.")
        || name.starts_with("lunar_param.")
        || name.starts_with("lunar_callback.")
}

fn check_caller(probe: &str, caller: &str) -> Result<()> {
    let expected = if let Some(hook) = probe.strip_prefix("lunar_hook.").and_then(|rest| {
        rest.split_once('.')
            .filter(|(hook, callback)| {
                !hook.is_empty()
                    && hook.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && !callback.is_empty()
            })
            .map(|(hook, _)| hook)
    }) {
        format!("__traceiter_{hook}")
    } else if probe
        .strip_prefix("lunar_param.set.")
        .is_some_and(|callback| !callback.is_empty())
    {
        "param_attr_store".to_string()
    } else if probe
        .strip_prefix("lunar_param.get.")
        .is_some_and(|callback| !callback.is_empty())
    {
        "param_attr_show".to_string()
    } else if probe.strip_prefix("lunar_callback.").is_some_and(|s| {
        s.split_once('.')
            .is_some_and(|(kind, name)| !kind.is_empty() && !name.is_empty())
    }) && !caller.is_empty()
    {
        // Callback records declare their concrete C reference; expected() checks its hash.
        caller.to_string()
    } else {
        bail!(
            "{probe}: invalid .rodata..lunar_kcfi function name; expected lunar_hook.<hook>.*, lunar_param.{{set,get}}.*, or lunar_callback.<kind>.*"
        );
    };
    if caller != expected {
        bail!(
            "{probe}: .rodata..lunar_kcfi caller {caller:?} does not match symbol-implied C caller {expected}"
        );
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Identity {
    object: String,
    name: String,
    section: usize,
    section_name: String,
    address: u64,
}

pub(super) const INVENTORY_SECTION: &str = ".rodata..lunar_kcfi";
pub(super) const EXTERNAL_SECTION: &str = ".rodata..lunar_external_indirect";
pub(super) const LOCAL_SECTION: &str = ".rodata..lunar_local_indirect";
const RECORD_SIZE: usize = 16;
const NAMED_RECORD_SIZE: usize = 24;
pub(super) const CALL_ROUTES_SECTION: &str = ".rodata..lunar_call_routes";
pub(super) const CALL_ROUTE_PREFIX: &str = "lunar_call_route.";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CallRoute {
    pub caller: String,
    pub reference: String,
    pub logical: String,
}

/// Read declarations from the artifact, including after the kernel merges rodata sections.
fn call_routes(data: &[u8]) -> Result<Vec<CallRoute>> {
    let file = object::File::parse(data)?;
    if file.architecture() != object::Architecture::Aarch64 || !file.is_little_endian() {
        bail!("indirect-call routes require little-endian arm64");
    }
    let mut ranges = Vec::new();
    for section in file
        .sections()
        .filter(|s| s.name() == Ok(CALL_ROUTES_SECTION))
    {
        ranges.push((section.index(), 0, section.size()));
    }
    if ranges.is_empty() && file.kind() != object::ObjectKind::Relocatable {
        for symbol in file.symbols() {
            if !symbol.name()?.starts_with(CALL_ROUTE_PREFIX) {
                continue;
            }
            let index = symbol
                .section_index()
                .context("call route has no section")?;
            let offset = symbol
                .address()
                .checked_sub(file.section_by_index(index)?.address())
                .context("invalid call route address")?;
            if symbol.size() != NAMED_RECORD_SIZE as u64 {
                bail!("invalid named call route size");
            }
            ranges.push((index, offset, symbol.size()));
        }
    }
    let mut routes = BTreeSet::new();
    for (index, start, size) in ranges {
        let section = file.section_by_index(index)?;
        let end = start.checked_add(size).context("call route overflow")?;
        if size % NAMED_RECORD_SIZE as u64 != 0 || end > section.size() {
            bail!("truncated indirect-call routes");
        }
        for at in (start..end).step_by(NAMED_RECORD_SIZE) {
            let route = CallRoute {
                caller: record_string(&file, &section, at)?,
                reference: record_string(&file, &section, at + 8)?,
                logical: record_string(&file, &section, at + 16)?,
            };
            if [&route.caller, &route.reference, &route.logical]
                .iter()
                .any(|s| {
                    s.is_empty()
                        || s.bytes()
                            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
                })
            {
                bail!("invalid indirect-call route identity");
            }
            if !routes.insert(route) {
                bail!("duplicate indirect-call route");
            }
        }
    }
    Ok(routes.into_iter().collect())
}

/// Resolve a native pointer through ELF relocations, including section-symbol addends.
/// Linked images instead contain absolute addresses. Never interpret an unresolved zero
/// in an ET_REL object as an address: that would turn missing relocations into coverage.
fn pointer(
    file: &object::File<'_>,
    section: &object::Section<'_, '_>,
    offset: u64,
) -> Result<(SectionIndex, u64)> {
    let mut relocations = section.relocations().filter(|(at, _)| *at == offset);
    if let Some((_, relocation)) = relocations.next() {
        if relocations.next().is_some()
            || relocation.kind() != RelocationKind::Absolute
            || relocation.size() != 64
            || relocation.has_implicit_addend()
        {
            bail!("unsupported .rodata..lunar_kcfi pointer relocation at {offset}");
        }
        let (index, base) = match relocation.target() {
            RelocationTarget::Symbol(index) => {
                let symbol = file.symbol_by_index(index)?;
                (
                    symbol
                        .section_index()
                        .context("undefined .rodata..lunar_kcfi target")?,
                    symbol.address(),
                )
            }
            RelocationTarget::Section(index) => (index, file.section_by_index(index)?.address()),
            _ => bail!("unsupported .rodata..lunar_kcfi pointer target"),
        };
        let address = base
            .checked_add_signed(relocation.addend())
            .context(".rodata..lunar_kcfi pointer overflow")?;
        let relative = address
            .checked_sub(file.section_by_index(index)?.address())
            .context(".rodata..lunar_kcfi pointer precedes target section")?;
        return Ok((index, relative));
    }
    if file.kind() == object::ObjectKind::Relocatable {
        bail!("missing .rodata..lunar_kcfi pointer relocation at {offset}");
    }
    let start = usize::try_from(offset)?;
    let bytes = section
        .data()?
        .get(start..start + 8)
        .context("truncated .rodata..lunar_kcfi pointer")?;
    let address = u64::from_le_bytes(bytes.try_into()?);
    for target in file.sections() {
        if let Some(relative) = address
            .checked_sub(target.address())
            .filter(|relative| *relative < target.size())
        {
            return Ok((target.index(), relative));
        }
    }
    bail!(".rodata..lunar_kcfi pointer 0x{address:x} is outside the object")
}

fn record_string(
    file: &object::File<'_>,
    section: &object::Section<'_, '_>,
    at: u64,
) -> Result<String> {
    let (index, offset) = pointer(file, section, at)?;
    let target = file.section_by_index(index)?;
    let tail = target
        .data()?
        .get(usize::try_from(offset)?..)
        .context("kCFI record string exceeds its section")?;
    let end = tail
        .iter()
        .position(|b| *b == 0)
        .context("unterminated kCFI record string")?;
    Ok(std::str::from_utf8(&tail[..end])?.to_owned())
}

/// Local Rust callback types are checked against concrete emitted targets, not C identities.
fn local_indirect(path: &str, data: &[u8]) -> Result<Vec<(Identity, Identity)>> {
    let file = object::File::parse(data)?;
    let mut records = Vec::new();
    for section in file.sections().filter(|s| s.name() == Ok(LOCAL_SECTION)) {
        if section.size() % RECORD_SIZE as u64 != 0 {
            bail!("truncated local indirect-call records");
        }
        let identity = |at| -> Result<Identity> {
            let (index, offset) = pointer(&file, &section, at)?;
            let target = file.section_by_index(index)?;
            let address = target.address() + offset;
            // Aliases at one address share a physical body and entry hash. Incoming ABI
            // identities use named records; here only the physical branch is covered.
            let symbol = file
                .symbols()
                .find(|s| {
                    s.kind() == SymbolKind::Text
                        && s.section_index() == Some(index)
                        && s.address() == address
                })
                .context("local indirect-call pointer has no function target")?;
            Ok(Identity {
                object: path.to_string(),
                name: symbol.name()?.to_owned(),
                section: index.0,
                section_name: target.name()?.to_owned(),
                address,
            })
        };
        for at in (0..section.size()).step_by(RECORD_SIZE) {
            records.push((identity(at)?, identity(at + 8)?));
        }
    }
    Ok(records)
}

fn inventory(path: &str, data: &[u8]) -> Result<BTreeMap<Identity, String>> {
    inventory_in(path, data, INVENTORY_SECTION, false)
}

fn inventory_in(
    path: &str,
    data: &[u8],
    record_section: &str,
    indirect: bool,
) -> Result<BTreeMap<Identity, String>> {
    let file = object::File::parse(data).context("kCFI inventory requires native ELF")?;
    if file.architecture() != object::Architecture::Aarch64 || !file.is_little_endian() {
        bail!("kCFI inventory requires little-endian arm64");
    }
    let mut records = BTreeMap::new();
    let mut ranges = Vec::new();
    for section in file.sections().filter(|s| s.name() == Ok(record_section)) {
        ranges.push((section.index(), 0, section.size(), None));
    }
    // The kernel linker merges .rodata.*. Named record symbols retain exact boundaries
    // in vmlinux without changing linker scripts, kernel crates or compile flags.
    if indirect
        && record_section != EXTERNAL_SECTION
        && ranges.is_empty()
        && file.kind() != object::ObjectKind::Relocatable
    {
        for symbol in file.symbols() {
            let Some(target) = symbol.name()?.strip_prefix("lunar_indirect_record.") else {
                continue;
            };
            let index = symbol
                .section_index()
                .context("indirect record has no section")?;
            let offset = symbol
                .address()
                .checked_sub(file.section_by_index(index)?.address())
                .context("invalid indirect record address")?;
            if symbol.size() != RECORD_SIZE as u64 {
                bail!("invalid named indirect record size");
            }
            ranges.push((index, offset, symbol.size(), Some(target.to_string())));
        }
    }
    let record_size = if indirect {
        RECORD_SIZE
    } else {
        NAMED_RECORD_SIZE
    };
    for (index, start, size, named_target) in ranges {
        let section = file.section_by_index(index)?;
        if size % record_size as u64 != 0 {
            bail!("truncated .rodata..lunar_kcfi records");
        }
        let end = start
            .checked_add(size)
            .context("indirect record range overflow")?;
        if end > section.size() {
            bail!("indirect record exceeds its section");
        }
        for at in (start..end).step_by(record_size) {
            let caller = record_string(&file, &section, at + 8)?;
            if named_target
                .as_deref()
                .is_some_and(|target| target != caller)
            {
                bail!("named indirect record target differs from its payload");
            }
            let expected_name = if record_section == EXTERNAL_SECTION {
                // A generic library adapter has a compiler-mangled symbol. Its explicit
                // pointer record must identify one body; C identity comes from vmlinux.
                None
            } else if indirect {
                Some(format!("lunar_indirect.{caller}"))
            } else {
                Some(record_string(&file, &section, at + 16)?)
            };
            let (index, offset) = pointer(&file, &section, at)?;
            let address = file.section_by_index(index)?.address() + offset;
            // A record names its own alias. LLVM may merge any number of handlers at one
            // address; each named alias must still have that address and be checked separately.
            let mut symbols = file.symbols().filter(|s| {
                s.section_index() == Some(index)
                    && s.address() == address
                    && matches!(
                        s.kind(),
                        SymbolKind::Text | SymbolKind::Data | SymbolKind::Unknown
                    )
                    && match expected_name.as_deref() {
                        Some(name) => s.name() == Ok(name),
                        None => s.kind() == SymbolKind::Text,
                    }
            });
            let symbol = symbols
                .next()
                .context(".rodata..lunar_kcfi named target has no matching function symbol")?;
            if symbols.next().is_some() {
                bail!("ambiguous .rodata..lunar_kcfi named function target");
            }
            let identity = Identity {
                object: path.to_string(),
                name: symbol.name()?.to_string(),
                section: index.0,
                section_name: file.section_by_index(index)?.name()?.to_string(),
                address,
            };
            if !indirect {
                check_caller(&identity.name, &caller)?;
            }
            if records.insert(identity, caller).is_some() {
                bail!("duplicate .rodata..lunar_kcfi function record");
            }
        }
    }
    // The symbol prefix is an additional invariant, never the inventory's source.
    for symbol in file.symbols().filter(|s| !s.is_undefined()) {
        let name = symbol.name()?;
        if if record_section == EXTERNAL_SECTION {
            false
        } else if indirect {
            name.starts_with("lunar_indirect.")
        } else {
            candidate(name)
        } {
            let identity = Identity {
                object: path.to_string(),
                name: name.to_string(),
                section: symbol.section_index().context("probe has no section")?.0,
                section_name: file
                    .section_by_index(symbol.section_index().context("probe has no section")?)?
                    .name()?
                    .to_string(),
                address: symbol.address(),
            };
            if !records.contains_key(&identity) {
                bail!("{name}: missing .rodata..lunar_kcfi inventory record");
            }
        }
    }
    Ok(records)
}

fn coverage(expected: &BTreeSet<Identity>, checked: &BTreeSet<Identity>) -> Result<()> {
    if expected != checked {
        bail!(
            "kCFI probe coverage differs: missing {:?}, unexpected {:?}",
            expected.difference(checked).collect::<Vec<_>>(),
            checked.difference(expected).collect::<Vec<_>>()
        );
    }
    Ok(())
}

/// Expected identities come from the actual C iterator/parameter indirect call sites.
#[derive(Default)]
pub struct HookGate<'a> {
    callers: BTreeMap<String, Vec<KcfiFunction>>,
    /// The bytes of the image.
    vmlinux: Option<&'a [u8]>,
}

impl<'a> HookGate<'a> {
    /// Include emitted C member definitions when a Rust leaf names a feature-local type anchor.
    /// Only C sources declared by the build description `build` (and native export generation)
    /// are admitted; composite/Rust objects must not duplicate definitions or define their own
    /// expected ABI. The objects are those of `objects` that the unit has.
    pub fn with_feature(&self, objects: &Objects, build: &InspectBuild) -> Result<Self> {
        let mut gate = Self {
            callers: self.callers.clone(),
            vmlinux: self.vmlinux,
        };
        let mut paths: BTreeSet<_> = build
            .objects
            .iter()
            .flat_map(|o| o.sources.iter())
            .filter(|name| name.ends_with(".c"))
            .map(|name| object_of(name))
            .collect();
        paths.insert("lunar_exports.gen.o".to_string());
        paths.extend(
            build
                .objects
                .iter()
                .map(|object| object_of(&native_leaf(build.objects.len(), &object.name))),
        );
        paths.extend(
            build
                .objects
                .iter()
                .filter(|object| object.glue)
                .map(|object| object_of(&glue_leaf(&object.name))),
        );
        for path in paths.into_iter().filter(|p| objects.contains(p)) {
            let data = objects.read(&path)?;
            let object = object::File::parse(data.as_slice())?;
            let names: BTreeSet<_> = object
                .symbols()
                .filter(|s| !s.is_undefined() && s.kind() == SymbolKind::Text)
                .filter_map(|s| s.name().ok().map(str::to_string))
                .collect();
            for function in kocompare::read_kcfi(&path, &data, |name| names.contains(name))? {
                gate.callers
                    .entry(function.reference.name.clone())
                    .or_default()
                    .push(function);
            }
        }
        Ok(gate)
    }

    /// The gate with the C callers of the image with the bytes `vmlinux`.
    pub fn new(vmlinux: &'a [u8]) -> Result<Self> {
        let mut callers: BTreeMap<String, Vec<KcfiFunction>> = BTreeMap::new();
        for function in kocompare::read_kcfi(VMLINUX, vmlinux, |name| {
            (name.starts_with("__traceiter_")
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
                || matches!(name, "param_attr_show" | "param_attr_store")
        })? {
            callers
                .entry(function.reference.name.clone())
                .or_default()
                .push(function);
        }
        Ok(Self {
            callers,
            vmlinux: Some(vmlinux),
        })
    }

    /// Also verifies inventoried generic library calls against their actual kernel C callee.
    /// Returns each note with the object it is about.
    pub fn check_indirect(
        &self,
        objects: &Objects,
        build: &InspectBuild,
    ) -> Result<Vec<(String, String)>> {
        check_indirect_with_kernel(objects, build, &self.callers, self.vmlinux)
    }

    fn expected(&self, probe: &str, caller: &str) -> Result<(&str, u32)> {
        let functions = self
            .callers
            .get(caller)
            .with_context(|| format!("{probe}: missing C caller {caller}"))?;
        if probe.starts_with("lunar_callback.") {
            if functions.len() != 1 {
                bail!("{probe}: ambiguous C callback reference");
            }
            return Ok((
                &functions[0].reference.name,
                functions[0]
                    .reference
                    .prefix_hash
                    .context("missing C callback reference hash")?,
            ));
        }
        if functions.len() != 1 || functions[0].calls.len() != 1 {
            bail!(
                "{probe}: {caller} must have one definition and one checked indirect call; found {} definitions and {:?} call counts",
                functions.len(),
                functions.iter().map(|f| f.calls.len()).collect::<Vec<_>>()
            );
        }
        Ok((&functions[0].reference.name, functions[0].calls[0].hash))
    }

    fn kernel_functions(
        &self,
        names: BTreeSet<&str>,
    ) -> Result<BTreeMap<String, Vec<KcfiFunction>>> {
        let mut callers = self.callers.clone();
        if let Some(vmlinux) = self.vmlinux {
            let missing: BTreeSet<_> = names
                .into_iter()
                .filter(|name| !callers.contains_key(*name))
                .collect();
            if !missing.is_empty() {
                for function in
                    kocompare::read_kcfi(VMLINUX, vmlinux, |name| missing.contains(name))?
                {
                    callers
                        .entry(function.reference.name.clone())
                        .or_default()
                        .push(function);
                }
            }
        }
        Ok(callers)
    }

    /// Checks the probe and parameter definitions of the object `path` with the bytes `data`.
    /// Returns the name of each definition checked, with its note.
    pub fn check_object(&self, path: &str, data: &[u8]) -> Result<Vec<(String, String)>> {
        let records = inventory(path, data)?;
        let callers = self.kernel_functions(records.values().map(String::as_str).collect())?;
        let names: BTreeSet<_> = records
            .keys()
            .map(|identity| identity.name.as_str())
            .collect();
        let functions = kocompare::read_kcfi(path, data, |name| names.contains(name))?;
        HookGate {
            callers,
            vmlinux: None,
        }
        .check_functions(path, &records, functions)
    }

    /// Verify vendor-declared shared callers without counting them as incoming probes.
    pub fn check_call_routes(&self, path: &str, data: &[u8]) -> Result<Vec<String>> {
        let routes = call_routes(data)?;
        if routes.is_empty() {
            return Ok(Vec::new());
        }
        let kernel = self.kernel_functions(
            routes
                .iter()
                .flat_map(|r| [r.caller.as_str(), r.reference.as_str()])
                .collect(),
        )?;
        let local = kocompare::read_kcfi(path, data, |name| {
            routes
                .iter()
                .any(|r| name == r.caller || name == r.reference)
        })?;
        let resolve = |name: &str| {
            let found: Vec<_> = local
                .iter()
                .filter(|f| f.reference.name == name)
                .cloned()
                .collect();
            if found.is_empty() {
                kernel.get(name).cloned().unwrap_or_default()
            } else {
                found
            }
        };
        let mut notes = Vec::new();
        for route in routes {
            ensure_indirect(
                &route.caller,
                &resolve(&route.caller),
                &resolve(&route.reference),
            )?;
            notes.push(format!(
                "{}: registered indirect kCFI = C {} (logical {}) PASS",
                route.caller, route.reference, route.logical
            ));
        }
        Ok(notes)
    }

    fn check_functions(
        &self,
        path: &str,
        records: &BTreeMap<Identity, String>,
        functions: Vec<KcfiFunction>,
    ) -> Result<Vec<(String, String)>> {
        let mut checked = BTreeSet::new();
        let mut notes = Vec::new();
        for function in functions {
            let name = &function.reference.name;
            let (identity, caller) = records
                .iter()
                .find(|(identity, _)| {
                    &identity.name == name
                        && identity.address == function.reference.address
                        && identity.section_name == function.reference.section
                })
                .context("decoded kCFI function missing from inventory")?;
            let (caller, expected) = self.expected(name, caller)?;
            let actual = function
                .reference
                .prefix_hash
                .with_context(|| format!("{name}: missing kCFI entry hash"))?;
            if actual != expected {
                return Err(Error::msg(format!(
                    "{name}: kCFI mismatch: Rust 0x{actual:08x}, C {caller} 0x{expected:08x}"
                ))
                .coded(KCFI_MISMATCH, Some(path.to_string())));
            }
            checked.insert(identity.clone());
            notes.push((
                name.clone(),
                format!("{name}: kCFI 0x{actual:08x} = {caller} PASS"),
            ));
        }
        coverage(&records.keys().cloned().collect(), &checked)?;
        Ok(notes)
    }
}

/// Checks a Rust indirect caller against a concrete emitted callee identity.
/// A mismatch is about the object of the caller.
fn ensure_indirect(
    name: &str,
    callers: &[KcfiFunction],
    references: &[KcfiFunction],
) -> Result<()> {
    if callers.len() != 1 || callers[0].calls.len() != 1 || references.len() != 1 {
        bail!("{name}: missing or ambiguous indirect-call coverage");
    }
    let expected = references[0]
        .reference
        .prefix_hash
        .context("missing reference kCFI hash")?;
    let actual = callers[0].calls[0].hash;
    if actual != expected {
        return Err(Error::msg(format!(
            "{name}: indirect kCFI mismatch: Rust 0x{actual:08x}, reference 0x{expected:08x}"
        ))
        .coded(KCFI_MISMATCH, Some(callers[0].reference.object.clone())));
    }
    Ok(())
}

/// Checks every checked indirect branch in feature Rust roots, independently of records.
/// `build` supplies the object roots, by their staged names; composite objects and .ko files
/// duplicate leaf code. Shared callers are checked from the owning feature's artifact
/// declarations.
fn check_indirect_with_kernel(
    objects: &Objects,
    build: &InspectBuild,
    kernel: &BTreeMap<String, Vec<KcfiFunction>>,
    vmlinux: Option<&[u8]>,
) -> Result<Vec<(String, String)>> {
    let mut notes = Vec::new();
    // The object files of Rust roots carry their staged names.
    for root in build
        .objects
        .iter()
        .flat_map(|o| o.sources.iter())
        .filter(|s| s.ends_with(".rs"))
    {
        let path = object_of(root);
        let path = path.as_str();
        let data = objects.read(path)?;
        let data = data.as_slice();
        // No record or symbol-name filter is allowed to define the expected set.
        let branches = kocompare::checked_indirect_branches(path, data)?;
        let records = inventory_in(path, data, ".rodata..lunar_indirect", true)?;
        let external = inventory_in(path, data, EXTERNAL_SECTION, true)?;
        let local = local_indirect(path, data)?;
        if branches.is_empty() && records.is_empty() && external.is_empty() && local.is_empty() {
            continue;
        }
        let functions = kocompare::read_kcfi(path, data, |name| {
            records
                .keys()
                .chain(external.keys())
                .any(|i| i.name == name)
                || local
                    .iter()
                    .any(|(caller, reference)| caller.name == name || reference.name == name)
        })?;
        let mut covered = BTreeSet::new();
        for (caller, reference) in &local {
            let matching = |identity: &Identity| {
                functions
                    .iter()
                    .filter(|f| {
                        f.reference.name == identity.name
                            && f.reference.address == identity.address
                            && f.reference.section == identity.section_name
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            };
            let callers = matching(caller);
            ensure_indirect(&caller.name, &callers, &matching(reference))?;
            let call = &callers[0];
            covered.insert((
                call.reference.section.clone(),
                call.reference.offset + call.calls[0].offset,
            ));
            notes.push((
                path.to_string(),
                format!(
                    "{}: indirect kCFI = local {} PASS",
                    caller.name, reference.name
                ),
            ));
        }
        for (inventory, from_kernel) in [(&records, false), (&external, true)] {
            if inventory.is_empty() {
                continue;
            }
            let targets: BTreeSet<_> = inventory.values().map(String::as_str).collect();
            let references = if from_kernel {
                let mut references: Vec<_> = targets
                    .iter()
                    .filter_map(|n| kernel.get(*n))
                    .flatten()
                    .cloned()
                    .collect();
                if let Some(vmlinux) = vmlinux {
                    references.extend(kocompare::read_kcfi(VMLINUX, vmlinux, |name| {
                        targets.contains(name) && !kernel.contains_key(name)
                    })?);
                }
                references
            } else {
                // The native export leaves of the feature: one, or one per exporting object.
                let mut references = Vec::new();
                let leaves: BTreeSet<_> = build
                    .objects
                    .iter()
                    .map(|object| object_of(&native_leaf(build.objects.len(), &object.name)))
                    .collect();
                for leaf in leaves {
                    if build.objects.len() == 1 || objects.contains(&leaf) {
                        let data = objects.read(&leaf)?;
                        references.extend(kocompare::read_kcfi(&leaf, &data, |name| {
                            targets.contains(name)
                        })?);
                    }
                }
                references
            };
            for (identity, target) in inventory {
                let callers = functions
                    .iter()
                    .filter(|f| {
                        f.reference.name == identity.name
                            && f.reference.address == identity.address
                            && f.reference.section == identity.section_name
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let refs = references
                    .iter()
                    .filter(|f| &f.reference.name == target)
                    .cloned()
                    .collect::<Vec<_>>();
                ensure_indirect(&identity.name, &callers, &refs)?;
                let call = &callers[0];
                covered.insert((
                    call.reference.section.clone(),
                    call.reference.offset + call.calls[0].offset,
                ));
                notes.push((
                    path.to_string(),
                    format!("{}: indirect kCFI = C {target} PASS", identity.name),
                ));
            }
        }
        check_branch_coverage(&branches, &covered)
            .map_err(|e| Error::msg(format!("{path}: {e}")))?;
        notes.push((
            path.to_string(),
            format!(
                "independent indirect coverage PASS ({} branches, {} named routes)",
                branches.len(),
                records.len() + external.len() + local.len()
            ),
        ));
    }
    Ok(notes)
}

fn check_branch_coverage(
    expected: &BTreeSet<(String, u64)>,
    covered: &BTreeSet<(String, u64)>,
) -> Result<()> {
    if expected != covered {
        bail!(
            "indirect branch coverage differs: uncovered {:?}, unexpected {:?}",
            expected.difference(covered).collect::<Vec<_>>(),
            covered.difference(expected).collect::<Vec<_>>()
        );
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::path::{
        Path,
        PathBuf, //
    };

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
        RelocationEncoding,
        RelocationFlags,
        SectionKind,
        SymbolFlags,
        SymbolKind,
        SymbolScope, //
    };

    use super::*;
    use crate::error::Coded;
    use crate::inspect::kcfi::{
        CallSite,
        FunctionRef, //
    };
    use crate::inspect_protocol::InspectObject;

    /// An object with one function `name` behind the kCFI hash `hash`, and with a record of it
    /// when `caller` names its C caller (an indirect record for a `lunar_indirect.` name).
    pub(crate) fn probe_object(
        name: &str,
        hash: Option<u32>,
        kind: SymbolKind,
        caller: Option<&str>,
    ) -> Vec<u8> {
        let mut object =
            WriteObject::new(BinaryFormat::Elf, Architecture::Aarch64, Endianness::Little);
        let section = object.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        let start = if let Some(hash) = hash {
            object.append_section_data(section, &hash.to_le_bytes(), 4);
            4
        } else {
            0
        };
        object.append_section_data(section, &0xd65f_03c0u32.to_le_bytes(), 4);
        for (name, offset, kind, size) in [
            ("$d.0", 0, SymbolKind::Label, 0),
            ("$x.1", start, SymbolKind::Label, 0),
            (name, start, kind, 4),
        ] {
            object.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: offset,
                size,
                kind,
                scope: SymbolScope::Compilation,
                weak: false,
                section: SymbolSection::Section(section),
                flags: SymbolFlags::None,
            });
        }
        if name.starts_with("lunar_indirect.") {
            object.add_symbol(Symbol {
                name: b"ordinary_folded_alias".to_vec(),
                value: start,
                size: 4,
                kind: SymbolKind::Text,
                scope: SymbolScope::Compilation,
                weak: false,
                section: SymbolSection::Section(section),
                flags: SymbolFlags::None,
            });
        }
        if let Some(caller) = caller {
            let strings =
                object.add_section(Vec::new(), b".rodata".to_vec(), SectionKind::ReadOnlyData);
            object.append_section_data(strings, b"pad\0", 1);
            object.append_section_data(strings, caller.as_bytes(), 1);
            object.append_section_data(strings, &[0], 1);
            let name_offset = object.append_section_data(strings, name.as_bytes(), 1);
            object.append_section_data(strings, &[0], 1);
            let inventory = object.add_section(
                Vec::new(),
                if name.starts_with("lunar_indirect.") {
                    b".rodata..lunar_indirect".to_vec()
                } else {
                    INVENTORY_SECTION.as_bytes().to_vec()
                },
                SectionKind::ReadOnlyData,
            );
            let mut relocations =
                vec![(0, section, i64::try_from(start).unwrap()), (8, strings, 4)];
            let record_size = if name.starts_with("lunar_indirect.") {
                RECORD_SIZE
            } else {
                relocations.push((16, strings, i64::try_from(name_offset).unwrap()));
                NAMED_RECORD_SIZE
            };
            object.append_section_data(inventory, &vec![0; record_size], 8);
            // Exercise section-symbol relocations with nonzero addends, as LLVM emits.
            for (offset, target, addend) in relocations {
                let symbol = object.section_symbol(target);
                object
                    .add_relocation(inventory, absolute(offset, symbol, addend))
                    .unwrap();
            }
        }
        object.write().unwrap()
    }

    fn absolute(offset: u64, symbol: object::write::SymbolId, addend: i64) -> Relocation {
        Relocation {
            offset,
            symbol,
            addend,
            flags: RelocationFlags::Generic {
                kind: RelocationKind::Absolute,
                encoding: RelocationEncoding::Generic,
                size: 64,
            },
        }
    }

    // A physical body with any number of logical aliases, as emitted by LLVM MergeFunctions.
    pub(crate) fn body_object(
        names: &[&str],
        code: &[u32],
        records: &[(&str, &str)],
        outgoing: bool,
    ) -> Vec<u8> {
        body_object_in(
            names,
            code,
            records,
            if outgoing {
                ".rodata..lunar_indirect"
            } else {
                INVENTORY_SECTION
            },
        )
    }

    pub(crate) fn body_object_in(
        names: &[&str],
        code: &[u32],
        records: &[(&str, &str)],
        record_section: &str,
    ) -> Vec<u8> {
        let outgoing = record_section != INVENTORY_SECTION;
        let mut object =
            WriteObject::new(BinaryFormat::Elf, Architecture::Aarch64, Endianness::Little);
        let text = object.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        object.append_section_data(text, &7u32.to_le_bytes(), 4);
        object.append_section_data(
            text,
            &code
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect::<Vec<_>>(),
            4,
        );
        let size = u64::try_from(code.len() * 4).unwrap();
        for (name, offset, size, kind) in [
            ("$d.0", 0, 0, SymbolKind::Label),
            ("$x.0", 4, 0, SymbolKind::Label),
        ]
        .into_iter()
        .chain(names.iter().map(|&name| (name, 4, size, SymbolKind::Text)))
        {
            object.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: offset,
                size,
                kind,
                scope: SymbolScope::Compilation,
                weak: false,
                section: SymbolSection::Section(text),
                flags: SymbolFlags::None,
            });
        }
        let strings =
            object.add_section(Vec::new(), b".rodata".to_vec(), SectionKind::ReadOnlyData);
        let inventory = object.add_section(
            Vec::new(),
            record_section.as_bytes().to_vec(),
            SectionKind::ReadOnlyData,
        );
        for &(name, caller) in records {
            let caller_at =
                object.append_section_data(strings, format!("{caller}\0").as_bytes(), 1);
            let name_at = object.append_section_data(strings, format!("{name}\0").as_bytes(), 1);
            let at = object.append_section_data(
                inventory,
                &vec![
                    0;
                    if outgoing {
                        RECORD_SIZE
                    } else {
                        NAMED_RECORD_SIZE
                    }
                ],
                8,
            );
            let mut pointers = vec![
                (at, text, 4),
                (at + 8, strings, i64::try_from(caller_at).unwrap()),
            ];
            if record_section == LOCAL_SECTION {
                pointers[1] = (at + 8, text, 4);
            }
            if !outgoing {
                pointers.push((at + 16, strings, i64::try_from(name_at).unwrap()));
            }
            for (offset, target, addend) in pointers {
                let symbol = object.section_symbol(target);
                object
                    .add_relocation(inventory, absolute(offset, symbol, addend))
                    .unwrap();
            }
        }
        object.write().unwrap()
    }

    pub(crate) fn route_object(routes: &[(&str, &str, &str)]) -> Vec<u8> {
        let mut object =
            WriteObject::new(BinaryFormat::Elf, Architecture::Aarch64, Endianness::Little);
        let strings =
            object.add_section(Vec::new(), b".rodata".to_vec(), SectionKind::ReadOnlyData);
        let records = object.add_section(
            Vec::new(),
            CALL_ROUTES_SECTION.as_bytes().to_vec(),
            SectionKind::ReadOnlyData,
        );
        for &(caller, reference, logical) in routes {
            let at = object.append_section_data(records, &[0; NAMED_RECORD_SIZE], 8);
            for (field, text) in [caller, reference, logical].into_iter().enumerate() {
                let addend = object.append_section_data(strings, format!("{text}\0").as_bytes(), 1);
                let symbol = object.section_symbol(strings);
                object
                    .add_relocation(
                        records,
                        absolute(
                            at + u64::try_from(field * 8).unwrap(),
                            symbol,
                            i64::try_from(addend).unwrap(),
                        ),
                    )
                    .unwrap();
            }
        }
        object.write().unwrap()
    }

    /// A checked indirect call (hash 7) through X8 behind its trap.
    pub(crate) const CHECKED_CALL: [u32; 7] = [
        0xb85f_c110,
        0x5280_00f1,
        0x72a0_0011,
        0x6b11_021f,
        0x5400_0040,
        0xd430_4400,
        0xd61f_0100,
    ];

    /// A new empty scratch directory.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lunar-rust-{name}-{}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The objects `files` of a unit, written below `dir`.
    fn unit(dir: &Path, files: &[(&str, &[u8])]) -> Objects {
        for (name, data) in files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        let names: Vec<String> = files.iter().map(|(name, _)| name.to_string()).collect();
        Objects::new(dir.to_path_buf(), &names)
    }

    /// A build description of `objects`: name, sources and glue.
    fn build(objects: &[(&str, &[&str], bool)]) -> InspectBuild {
        InspectBuild {
            objects: objects
                .iter()
                .map(|&(name, sources, glue)| InspectObject {
                    name: name.to_string(),
                    sources: sources.iter().map(ToString::to_string).collect(),
                    glue,
                    ..InspectObject::default()
                })
                .collect(),
        }
    }

    /// A feature with one object `demo` and its staged Rust root.
    fn demo() -> InspectBuild {
        build(&[("demo", &["demo_main.rs"], false)])
    }

    #[test]
    fn declared_shared_routes_resolve_arbitrary_names_and_fail_on_missing_or_wrong_types() {
        let code = CHECKED_CALL;
        let kernel = body_object(
            &["shared_dispatch", "c_callback_reference"],
            &code,
            &[],
            true,
        );
        let gate = HookGate::new(&kernel).unwrap();
        let path = route_object(&[
            ("shared_dispatch", "c_callback_reference", "first_ioctl"),
            ("shared_dispatch", "c_callback_reference", "second_ioctl"),
        ]);
        assert_eq!(call_routes(&path).unwrap().len(), 2);
        assert_eq!(gate.check_call_routes("r.o", &path).unwrap().len(), 2);
        // The artifact alone is insufficient when its builtin implementation is absent.
        assert!(HookGate::default().check_call_routes("r.o", &path).is_err());
        for route in [
            ("missing_dispatch", "c_callback_reference", "first_ioctl"),
            ("shared_dispatch", "missing_reference", "first_ioctl"),
        ] {
            let path = route_object(&[route]);
            assert!(gate.check_call_routes("r.o", &path).is_err());
        }
        let path = route_object(&[("shared_dispatch", "c_callback_reference", "first_ioctl")]);
        let mut bad = code;
        bad[1] = 0x5280_0111; // Checked hash 8, while the reference entry still declares 7.
        let changed = body_object(
            &["shared_dispatch", "c_callback_reference"],
            &bad,
            &[],
            true,
        );
        let gate = HookGate::new(&changed).unwrap();
        let error = gate.check_call_routes("r.o", &path).unwrap_err();
        assert!(error.to_string().contains("kCFI mismatch"), "{error}");
        // The caller is the kernel's: lunar names the routed object.
        assert_eq!(error.code().map(|coded| coded.code), Some(KCFI_MISMATCH));
        let path = route_object(&[
            ("shared_dispatch", "c_callback_reference", "same"),
            ("shared_dispatch", "c_callback_reference", "same"),
        ]);
        assert!(call_routes(&path)
            .unwrap_err()
            .to_string()
            .contains("duplicate"));
    }

    #[test]
    fn a_logical_function_can_retain_two_distinct_query_routes() {
        let path = route_object(&[
            ("cpu_query", "cpu_reference", "decision"),
            ("task_query", "task_reference", "decision"),
        ]);
        assert_eq!(call_routes(&path).unwrap().len(), 2);
        // Parsing the grouping never substitutes for validating both physical calls.
        assert!(HookGate::default().check_call_routes("r.o", &path).is_err());
    }

    // The gate excludes the feature's `lunar_kcfi_types.o` from C reference lookup.
    #[test]
    fn routes_and_external_targets_never_read_the_kcfi_type_peer() {
        let dir = scratch("kcfi-peer");
        let kernel = body_object(&["shared_dispatch"], &CHECKED_CALL, &[], true);
        let gate = HookGate::new(&kernel).unwrap();
        let peer = probe_object("c_callback_reference", Some(7), SymbolKind::Text, None);
        let routes = route_object(&[("shared_dispatch", "c_callback_reference", "ioctl")]);
        let objects = unit(
            &dir,
            &[("lunar_kcfi_types.o", &peer), ("demo_main.o", &routes)],
        );
        let gate = gate.with_feature(&objects, &demo()).unwrap();
        let error = gate.check_call_routes("demo_main.o", &routes).unwrap_err();
        assert!(
            error.to_string().contains("missing or ambiguous"),
            "{error}"
        );
        let rust = body_object_in(
            &["generic_adapter"],
            &CHECKED_CALL,
            &[("generic_adapter", "c_callback_reference")],
            EXTERNAL_SECTION,
        );
        let objects = unit(
            &dir,
            &[("lunar_kcfi_types.o", &peer), ("demo_main.o", &rust)],
        );
        let error = HookGate::default()
            .check_indirect(&objects, &demo())
            .unwrap_err();
        assert!(
            error.to_string().contains("missing or ambiguous"),
            "{error}"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn identical_ioctl_handler_aliases_each_keep_their_abi_and_record_coverage() {
        let names = [
            "lunar_callback.demo.sample::first",
            "lunar_callback.demo.sample::second",
        ];
        let caller = "c_callback_reference";
        let mut gate = HookGate {
            callers: BTreeMap::from([(caller.into(), vec![function(caller, &[])])]),
            ..Default::default()
        };
        gate.callers.get_mut(caller).unwrap()[0]
            .reference
            .prefix_hash = Some(7);
        let path = body_object(
            &names,
            &[0x5280_0000, 0xd65f_03c0],
            &[(names[0], caller), (names[1], caller)],
            false,
        );
        let checked = gate.check_object("x.o", &path).unwrap();
        assert_eq!(checked.len(), 2);
        assert!(
            checked.iter().any(|(name, _)| name == names[0])
                && checked.iter().any(|(name, _)| name == names[1])
        );
        assert!(checked
            .iter()
            .all(|(name, note)| note.starts_with(&format!("{name}: kCFI "))));
        gate.callers.get_mut(caller).unwrap()[0]
            .reference
            .prefix_hash = Some(8);
        let err = gate.check_object("x.o", &path).unwrap_err();
        assert!(err.to_string().contains("kCFI mismatch"));
        assert_eq!(
            err.code(),
            Some(&Coded {
                code: KCFI_MISMATCH,
                object: Some("x.o".to_string()),
            })
        );
        let path = body_object(
            &names,
            &[0x5280_0000, 0xd65f_03c0],
            &[(names[0], caller)],
            false,
        );
        let err = gate.check_object("x.o", &path).unwrap_err();
        assert!(err
            .to_string()
            .contains("missing .rodata..lunar_kcfi inventory record"));
        assert_eq!(err.code(), None);
        // A stale record name must never pick another alias merely because its address matches.
        let path = body_object(
            &names[..1],
            &[0x5280_0000, 0xd65f_03c0],
            &[(names[1], caller)],
            false,
        );
        assert!(gate.check_object("x.o", &path).is_err());
    }

    #[test]
    fn renamed_indirect_thunk_without_record_and_undecodable_checks_fail() {
        let dir = scratch("independent-indirect");
        let reference = body_object(&["demo"], &[0xd65f_03c0], &[], true);
        let code = CHECKED_CALL;
        let path = body_object(
            &["lunar_indirect.demo"],
            &code,
            &[("lunar_indirect.demo", "demo")],
            true,
        );
        let check = |rust: &[u8]| {
            let objects = unit(
                &dir,
                &[("lunar_exports.gen.o", &reference), ("demo_main.o", rust)],
            );
            HookGate::default().check_indirect(&objects, &demo())
        };
        let notes = check(&path).unwrap();
        assert_eq!(
            notes,
            [
                (
                    "demo_main.o".to_string(),
                    "lunar_indirect.demo: indirect kCFI = C demo PASS".to_string()
                ),
                (
                    "demo_main.o".to_string(),
                    "independent indirect coverage PASS (1 branches, 1 named routes)".to_string()
                ),
            ]
        );
        let path = body_object(&["ordinary_thunk"], &code, &[], true);
        let error = format!("{:#}", check(&path).unwrap_err());
        assert!(
            error.contains("indirect branch coverage differs") && error.contains("uncovered"),
            "{error}"
        );
        assert!(error.starts_with("demo_main.o: "), "{error}");
        let mut undecodable = code;
        undecodable[1] = 0xd503_201f;
        let path = body_object(&["ordinary_thunk"], &undecodable, &[], true);
        let error = check(&path).unwrap_err().to_string();
        assert!(error.contains("undecodable indirect kCFI check"), "{error}");
        let path = body_object(&["ordinary_thunk"], &[0xd63f_0100], &[], true);
        assert!(check(&path)
            .unwrap_err()
            .to_string()
            .contains("unchecked indirect call"));
        // A Rust root that lunar did not copy cannot be read.
        let objects = unit(&dir, &[("lunar_exports.gen.o", &reference)]);
        let error = HookGate::default()
            .check_indirect(&objects, &demo())
            .unwrap_err();
        assert!(error.is_unreadable());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_indirect_records_require_matching_emitted_target_abi_and_branch_coverage() {
        let dir = scratch("local-indirect");
        for (hash, record, diagnostic) in [
            (7, true, None),
            (8, true, Some("kCFI mismatch")),
            (7, false, Some("uncovered")),
        ] {
            let mut code = CHECKED_CALL;
            code[1] = 0x5280_0011 | hash << 5;
            // A recursive Rust call is a concrete local ABI reference. Folded aliases share
            // the same physical branch without inheriting incoming named-record semantics.
            let records = if record {
                vec![("rust_dispatch", "rust_dispatch")]
            } else {
                vec![]
            };
            let path = body_object_in(
                &["rust_dispatch", "folded_dispatch"],
                &code,
                &records,
                LOCAL_SECTION,
            );
            let objects = unit(&dir, &[("demo_main.o", &path)]);
            let result = HookGate::default().check_indirect(&objects, &demo());
            if let Some(diagnostic) = diagnostic {
                let error = result.unwrap_err();
                assert!(error.to_string().contains(diagnostic), "{error}");
                if hash == 8 {
                    assert_eq!(
                        error.code().and_then(|coded| coded.object.as_deref()),
                        Some("demo_main.o")
                    );
                }
            } else {
                assert_eq!(result.unwrap().len(), 2);
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn generic_external_indirect_requires_a_record_and_matching_kernel_c_type() {
        let dir = scratch("external-indirect");
        let code = CHECKED_CALL;
        let path = body_object_in(
            &["generic_adapter"],
            &code,
            &[("generic_adapter", "pwmchip_release")],
            EXTERNAL_SECTION,
        );
        let objects = unit(&dir, &[("demo_main.o", &path)]);
        let mut reference = function("pwmchip_release", &[]);
        reference.reference.prefix_hash = Some(7);
        let mut gate = HookGate {
            callers: BTreeMap::from([("pwmchip_release".into(), vec![reference])]),
            ..Default::default()
        };
        // No generated export object is needed: the record names a real kernel C callee.
        assert_eq!(gate.check_indirect(&objects, &demo()).unwrap().len(), 2);
        assert!(HookGate::default()
            .check_indirect(&objects, &demo())
            .is_err());
        gate.callers.get_mut("pwmchip_release").unwrap()[0]
            .reference
            .prefix_hash = Some(8);
        assert!(gate
            .check_indirect(&objects, &demo())
            .unwrap_err()
            .to_string()
            .contains("kCFI mismatch"));
        let path = body_object_in(&["generic_adapter"], &code, &[], EXTERNAL_SECTION);
        let objects = unit(&dir, &[("demo_main.o", &path)]);
        assert!(gate
            .check_indirect(&objects, &demo())
            .unwrap_err()
            .to_string()
            .contains("uncovered"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_external_target_in_the_image_is_read_from_it() {
        let dir = scratch("external-image");
        let kernel = probe_object("pwmchip_release", Some(7), SymbolKind::Text, None);
        let path = body_object_in(
            &["generic_adapter"],
            &CHECKED_CALL,
            &[("generic_adapter", "pwmchip_release")],
            EXTERNAL_SECTION,
        );
        let objects = unit(&dir, &[("demo_main.o", &path)]);
        let gate = HookGate::new(&kernel).unwrap();
        assert_eq!(gate.check_indirect(&objects, &demo()).unwrap().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn feature_c_anchors_require_emitted_unique_matching_types() {
        let dir = scratch("feature-c-anchor");
        let build = build(&[("demo", &["demo_main.rs", "anchor.c", "second.c"], false)]);
        let rust = body_object_in(
            &["dispatch"],
            &CHECKED_CALL,
            &[("dispatch", "c_type")],
            EXTERNAL_SECTION,
        );
        for (hash, count, passes) in [(7, 1, true), (8, 1, false), (7, 0, false), (7, 2, false)] {
            let _ = fs::remove_dir_all(&dir);
            let c = probe_object("c_type", Some(hash), SymbolKind::Text, None);
            let mut files: Vec<(&str, &[u8])> = vec![("demo_main.o", &rust)];
            for file in ["anchor.o", "second.o"].into_iter().take(count) {
                files.push((file, &c));
            }
            let objects = unit(&dir, &files);
            let gate = HookGate::default().with_feature(&objects, &build).unwrap();
            assert_eq!(
                gate.check_indirect(&objects, &build).is_ok(),
                passes,
                "hash={hash}, C definitions={count}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn feature_kcfi_reads_the_glue_leaf_of_each_glue_object() {
        let dir = scratch("feature-glue-leaf");
        let build = build(&[
            ("demo", &["demo/demo_main.rs"], true),
            ("plain", &["plain/plain_main.rs"], false),
        ]);
        let demo = probe_object("demo_cb", Some(7), SymbolKind::Text, None);
        let plain = probe_object("plain_cb", Some(7), SymbolKind::Text, None);
        let objects = unit(
            &dir,
            &[("demo_glue.gen.o", &demo), ("plain_glue.gen.o", &plain)],
        );
        let gate = HookGate::default().with_feature(&objects, &build).unwrap();
        let callers: Vec<&String> = gate.callers.keys().collect();
        assert_eq!(callers, ["demo_cb"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn feature_kcfi_reads_the_export_leaves() {
        let dir = scratch("feature-export-leaves");
        let one = probe_object("one_cb", Some(7), SymbolKind::Text, None);
        let two = probe_object("two_cb", Some(7), SymbolKind::Text, None);
        // One object: the historical name; several: one leaf per object.
        let objects = unit(&dir, &[("lunar_exports.gen.o", &one)]);
        let gate = HookGate::default()
            .with_feature(&objects, &build(&[("a", &["a.rs"], false)]))
            .unwrap();
        assert_eq!(gate.callers.keys().collect::<Vec<_>>(), ["one_cb"]);
        let objects = unit(&dir, &[("b_exports.gen.o", &two)]);
        let gate = HookGate::default()
            .with_feature(
                &objects,
                &build(&[
                    ("a", &["a/a_main.rs"], false),
                    ("b", &["b/b_main.rs"], false),
                ]),
            )
            .unwrap();
        assert_eq!(gate.callers.keys().collect::<Vec<_>>(), ["two_cb"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn elf_probe_inventory_requires_type_prefix_and_matching_c_hash() {
        let name = "lunar_hook.android_vh_test.sample";
        let caller = "__traceiter_android_vh_test";
        let gate = HookGate {
            callers: BTreeMap::from([(caller.into(), vec![function(caller, &[7])])]),
            ..Default::default()
        };
        for (hash, kind, diagnostic) in [
            (Some(7), SymbolKind::Text, None),
            (Some(8), SymbolKind::Text, Some("kCFI mismatch")),
            (None, SymbolKind::Text, Some("missing kCFI entry hash")),
            (Some(7), SymbolKind::Data, Some("is not a function")),
        ] {
            let path = probe_object(name, hash, kind, Some(caller));
            let result = gate.check_object("p.o", &path);
            if let Some(diagnostic) = diagnostic {
                let error = result.unwrap_err().to_string();
                assert!(error.contains(diagnostic), "{error}");
            } else {
                assert_eq!(
                    result.unwrap(),
                    [(
                        name.to_string(),
                        format!("{name}: kCFI 0x00000007 = {caller} PASS")
                    )]
                );
            }
        }
    }

    #[test]
    fn recorded_functions_require_hook_or_parameter_symbol_names() {
        for (probe, caller) in [
            (
                "other_hook.android_vh_test.sample",
                "__traceiter_android_vh_test",
            ),
            ("other_param.set.sample", "param_attr_store"),
            ("other_param.get.sample", "param_attr_show"),
        ] {
            let gate = HookGate {
                callers: BTreeMap::from([(caller.into(), vec![function(caller, &[7])])]),
                ..Default::default()
            };
            let path = probe_object(probe, Some(7), SymbolKind::Text, Some(caller));
            let error = gate.check_object("p.o", &path).unwrap_err().to_string();
            assert!(
                error.contains("invalid .rodata..lunar_kcfi function name"),
                "{error}"
            );
        }
    }

    #[test]
    fn recorded_callers_must_match_the_callback_symbol() {
        let callers = [
            ("__traceiter_android_vh_test", 7),
            ("__traceiter_android_vh_other", 8),
            ("param_attr_store", 9),
            ("param_attr_show", 10),
        ];
        let gate = HookGate {
            callers: callers
                .iter()
                .map(|&(caller, hash)| (caller.into(), vec![function(caller, &[hash])]))
                .collect(),
            ..Default::default()
        };
        for (probe, caller, hash, valid) in [
            ("lunar_hook.android_vh_test.sample", callers[0].0, 7, true),
            ("lunar_hook.android_vh_test.sample", callers[1].0, 8, false),
            ("lunar_hook.android_vh_test.sample", callers[2].0, 9, false),
            ("lunar_param.set.sample", callers[2].0, 9, true),
            ("lunar_param.get.sample", callers[3].0, 10, true),
            ("lunar_param.set.sample", callers[3].0, 10, false),
            ("lunar_param.get.sample", callers[2].0, 9, false),
            ("lunar_param.set.sample", callers[0].0, 7, false),
        ] {
            // The hash matches the recorded caller, so only name binding can reject it.
            let path = probe_object(probe, Some(hash), SymbolKind::Text, Some(caller));
            let result = gate.check_object("p.o", &path);
            if valid {
                assert_eq!(result.unwrap().len(), 1);
            } else {
                let error = result.unwrap_err().to_string();
                assert!(
                    error.contains("does not match symbol-implied C caller"),
                    "{error}"
                );
            }
        }
    }

    #[test]
    fn prefixed_probe_without_inventory_fails_and_feature_without_hooks_passes() {
        let gate = HookGate::default();
        let path = probe_object(
            "lunar_hook.android_vh_test.sample",
            Some(7),
            SymbolKind::Text,
            None,
        );
        let error = gate.check_object("p.o", &path).unwrap_err().to_string();
        assert!(
            error.contains("missing .rodata..lunar_kcfi inventory record"),
            "{error}"
        );
        let path = probe_object("ordinary_function", None, SymbolKind::Text, None);
        assert!(gate.check_object("p.o", &path).unwrap().is_empty());
        assert!(gate.check_call_routes("p.o", &path).unwrap().is_empty());
    }

    pub(crate) fn function(name: &str, hashes: &[u32]) -> KcfiFunction {
        KcfiFunction {
            reference: FunctionRef {
                object: "vmlinux".into(),
                name: name.into(),
                section: ".text".into(),
                offset: 4,
                address: 4,
                size: 16,
                prefix_hash: Some(1),
            },
            calls: hashes
                .iter()
                .map(|&hash| CallSite {
                    hash,
                    offset: 4,
                    check_offset: 0,
                })
                .collect(),
        }
    }

    #[test]
    fn deleting_a_probe_from_elf_decoding_fails_the_real_inventory() {
        let path = probe_object(
            "lunar_hook.android_vh_test.sample",
            Some(7),
            SymbolKind::Text,
            Some("__traceiter_android_vh_test"),
        );
        let decoded = kocompare::read_kcfi("p.o", &path, |_| false).unwrap();
        let gate = HookGate::default();
        let error = gate
            .check_functions("p.o", &inventory("p.o", &path).unwrap(), decoded)
            .unwrap_err()
            .to_string();
        assert!(error.contains("kCFI probe coverage differs"), "{error}");
    }

    #[test]
    fn deleting_one_probe_from_the_gate_fails_coverage() {
        let one = Identity {
            object: "sample.o".into(),
            name: "lunar_hook.test.one".into(),
            section: 1,
            section_name: ".text".into(),
            address: 4,
        };
        let two = Identity {
            name: "lunar_hook.test.two".into(),
            address: 16,
            ..one.clone()
        };
        assert!(coverage(&BTreeSet::from([one.clone(), two]), &BTreeSet::from([one])).is_err());
    }

    #[test]
    fn indirect_inventory_resolves_the_named_alias_and_rejects_wrong_targets() {
        let path = probe_object(
            "lunar_indirect.demo",
            Some(7),
            SymbolKind::Text,
            Some("demo"),
        );
        let records = inventory_in("p.o", &path, ".rodata..lunar_indirect", true).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records.keys().next().unwrap().name, "lunar_indirect.demo");
        let path = probe_object(
            "lunar_indirect.demo",
            Some(7),
            SymbolKind::Text,
            Some("wrong"),
        );
        assert!(inventory_in("p.o", &path, ".rodata..lunar_indirect", true).is_err());
    }

    #[test]
    fn outgoing_callback_hash_and_coverage_fail_closed() {
        let caller = function("lunar_indirect.demo", &[7]);
        let mut reference = function("demo", &[]);
        reference.reference.prefix_hash = Some(7);
        assert!(ensure_indirect(
            "demo",
            std::slice::from_ref(&caller),
            std::slice::from_ref(&reference),
        )
        .is_ok());
        reference.reference.prefix_hash = Some(8);
        let err = ensure_indirect(
            "demo",
            std::slice::from_ref(&caller),
            std::slice::from_ref(&reference),
        )
        .unwrap_err();
        assert!(err.to_string().contains("indirect kCFI mismatch"));
        assert_eq!(
            err.code(),
            Some(&Coded {
                code: KCFI_MISMATCH,
                object: Some("vmlinux".to_string()),
            })
        );
        let err = ensure_indirect("demo", &[], std::slice::from_ref(&reference)).unwrap_err();
        assert_eq!(err.code(), None);
        assert!(ensure_indirect("demo", std::slice::from_ref(&caller), &[]).is_err());
        assert!(ensure_indirect("demo", &[caller.clone(), caller], &[reference]).is_err());
    }

    #[test]
    fn missing_ambiguous_and_unchecked_c_callers_fail() {
        let mut gate = HookGate::default();
        let probe = "lunar_hook.android_vh_test.sample";
        let name = "__traceiter_android_vh_test";
        assert!(gate.expected(probe, name).is_err());
        for hashes in [&[][..], &[7, 7][..], &[7, 8][..]] {
            gate.callers
                .insert(name.into(), vec![function(name, hashes)]);
            assert!(gate.expected(probe, name).is_err());
        }
        gate.callers.insert(name.into(), vec![function(name, &[7])]);
        assert_eq!(gate.expected(probe, name).unwrap().1, 7);
        gate.callers
            .get_mut(name)
            .unwrap()
            .push(function(name, &[7]));
        assert!(gate.expected(probe, name).is_err());
    }
}
