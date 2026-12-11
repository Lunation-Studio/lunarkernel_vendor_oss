// SPDX-License-Identifier: GPL-2.0

//! Checks direct C/Rust shim ABI pairs against pinned `llvm-dwarfdump` output. lunar runs the
//! tool on copies of a feature's objects before stripping.
//!
//! If a pair passes an aggregate by value, the check records a [`ByValueUse`] and continues. Only
//! lunar may approve one (its built-in kernel structs and a vendor's `by-value-aggregate`
//! entries), so the plugin never sees an approval.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use object::{
    Object,
    ObjectSymbol, //
};

use crate::error::{
    Context,
    Error,
    Result, //
};
use crate::inspect_protocol::{
    ByValueUse,
    CallKind as Call,
    ValueKind,
    ValueType, //
};

pub(super) const HOOK: &str = "lunar_rust_vh_";
const PROBE: &str = "lunar_rust_vh_probe_";
pub(super) const EXPORT: &str = "lunar_rust_export_";
pub(super) const NATIVE_EXPORT: &str = "__lunar_rs_";
const PAIR: &str = "lunar_rust_export_pair_";
const WRAPPER_TYPE: &str = "lunar_rust_export_type_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AggregateKind {
    Struct,
    Union,
    Array,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Type {
    Void,
    /// Rust's core::ffi::c_void, only accepted behind a pointer.
    Wildcard,
    Int {
        bytes: u64,
        signed: bool,
    },
    Bool(u64),
    Enum {
        name: String,
        bytes: u64,
        signed: bool,
    },
    Named {
        kind: AggregateKind,
        name: String,
        bytes: Option<u64>,
    },
    Pointer(u64, Box<Type>),
    Function(Box<Signature>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Signature {
    result: Type,
    params: Vec<Type>,
    variadic: bool,
}

#[derive(Debug, Default)]
struct Die {
    tag: String,
    attrs: BTreeMap<String, String>,
    children: Vec<u64>,
    address_size: u64,
    rust: bool,
    c: bool,
}

#[derive(Debug, Default)]
struct Dwarf {
    dies: BTreeMap<u64, Die>,
}

fn hex(text: &str) -> Option<u64> {
    let (_, rest) = text.split_once("0x")?;
    let digits: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
    u64::from_str_radix(&digits, 16).ok()
}

fn quoted(text: &str) -> Option<String> {
    let (_, rest) = text.split_once('"')?;
    let mut result = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            result.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(result);
        } else {
            result.push(ch);
        }
    }
    None
}

impl Dwarf {
    fn parse(text: &str) -> Result<Self> {
        let mut dwarf = Self::default();
        let mut stack: Vec<(usize, u64)> = Vec::new();
        let mut current = None;
        let mut address_size = None;
        let mut rust = false;
        let mut c = false;
        for line in text.lines() {
            if let Some((_, rest)) = line.split_once("addr_size = ") {
                address_size = hex(rest);
                stack.clear();
                current = None;
                rust = false;
                c = false;
            }
            if let Some((offset, rest)) = line.split_once(':').filter(|(offset, _)| {
                offset.starts_with("0x") && offset[2..].chars().all(|c| c.is_ascii_hexdigit())
            }) {
                let tag = rest.trim();
                if tag.starts_with("DW_TAG_") || tag == "NULL" {
                    let depth = rest.len() - rest.trim_start().len();
                    while stack.last().is_some_and(|(d, _)| *d >= depth) {
                        stack.pop();
                    }
                    current = None;
                    if tag == "NULL" {
                        continue;
                    }
                    let id = hex(offset).context("invalid DIE offset")?;
                    let die = Die {
                        tag: tag.to_string(),
                        address_size: address_size
                            .context("DWARF compile unit has no address size")?,
                        rust,
                        c,
                        ..Die::default()
                    };
                    if dwarf.dies.insert(id, die).is_some() {
                        bail!("duplicate DWARF offset {id:#x}");
                    }
                    if let Some((_, parent)) = stack.last() {
                        dwarf
                            .dies
                            .get_mut(parent)
                            .expect("parent DIE exists")
                            .children
                            .push(id);
                    }
                    stack.push((depth, id));
                    current = Some(id);
                    continue;
                }
            }
            let line = line.trim_start();
            if let Some(id) = current.filter(|_| line.starts_with("DW_AT_")) {
                let split = line
                    .find(char::is_whitespace)
                    .context("invalid DWARF attribute")?;
                let (key, value) = line.split_at(split);
                if key == "DW_AT_language" {
                    rust = value.contains("DW_LANG_Rust");
                    c = matches!(
                        value.trim().trim_matches(['(', ')']),
                        "DW_LANG_C" | "DW_LANG_C89" | "DW_LANG_C99" | "DW_LANG_C11" | "DW_LANG_C17"
                    );
                    let die = dwarf.dies.get_mut(&id).expect("current DIE exists");
                    die.rust = rust;
                    die.c = c;
                }
                dwarf
                    .dies
                    .get_mut(&id)
                    .expect("current DIE exists")
                    .attrs
                    .insert(key.to_string(), value.trim().to_string());
            }
        }
        Ok(dwarf)
    }

    fn die(&self, id: u64) -> Result<&Die> {
        self.dies
            .get(&id)
            .ok_or_else(|| Error::msg(format!("DWARF refers to missing DIE {id:#x}")))
    }

    fn attr(&self, id: u64, name: &str, depth: usize) -> Result<Option<&str>> {
        if depth > 64 {
            bail!("cyclic DWARF specification/origin at {id:#x}");
        }
        let die = self.die(id)?;
        if let Some(value) = die.attrs.get(name) {
            return Ok(Some(value));
        }
        for link in ["DW_AT_specification", "DW_AT_abstract_origin"] {
            let value = match die.attrs.get(link).and_then(|v| hex(v)) {
                Some(origin) => self.attr(origin, name, depth + 1)?,
                None => None,
            };
            if let Some(value) = value {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    fn name(&self, id: u64) -> Result<Option<String>> {
        Ok(self
            .attr(id, "DW_AT_linkage_name", 0)?
            .or(self.attr(id, "DW_AT_name", 0)?)
            .and_then(quoted))
    }

    fn size(&self, id: u64) -> Result<Option<u64>> {
        Ok(self
            .attr(id, "DW_AT_byte_size", 0)?
            .and_then(|v| hex(v).or_else(|| v.trim_matches(['(', ')']).parse().ok())))
    }

    fn export_wrapper(&self, id: u64) -> Result<String> {
        let mut id = id;
        for _ in 0..64 {
            let die = self.die(id)?;
            let wrapper = if die.tag == "DW_TAG_typedef" {
                self.attr(id, "DW_AT_name", 0)?
                    .and_then(quoted)
                    .and_then(|name| name.strip_prefix(WRAPPER_TYPE).map(str::to_string))
            } else {
                None
            };
            if let Some(wrapper) = wrapper {
                return Ok(wrapper);
            }
            id = self
                .attr(id, "DW_AT_type", 0)?
                .and_then(hex)
                .context("C export pairing marker has no wrapper typedef")?;
        }
        bail!("cyclic C export pairing marker type")
    }

    fn referenced_type(&self, id: u64, depth: usize) -> Result<Type> {
        match self.attr(id, "DW_AT_type", 0)? {
            None => Ok(Type::Void),
            Some(value) => self.ty(
                hex(value).context("type reference has no offset")?,
                depth + 1,
            ),
        }
    }

    fn signed(&self, id: u64, depth: usize) -> Result<bool> {
        if let Some(encoding) = self.attr(id, "DW_AT_encoding", 0)? {
            if encoding.contains("DW_ATE_unsigned") {
                return Ok(false);
            }
            if encoding.contains("DW_ATE_signed") {
                return Ok(true);
            }
        }
        if let Some(value) = self.attr(id, "DW_AT_type", 0)? {
            return match self.ty(hex(value).context("enum type has no offset")?, depth + 1)? {
                Type::Int { signed, .. } => Ok(signed),
                _ => bail!("non-integral enum underlying type at {id:#x}"),
            };
        }
        bail!("missing integer signedness at {id:#x}")
    }

    fn ty(&self, id: u64, depth: usize) -> Result<Type> {
        if depth > 128 {
            bail!("recursive or excessively nested DWARF type at {id:#x}");
        }
        let die = self.die(id)?;
        let name = self
            .attr(id, "DW_AT_name", 0)?
            .and_then(quoted)
            .unwrap_or_default();
        let size = self.size(id)?;
        Ok(match die.tag.as_str() {
            "DW_TAG_typedef"
            | "DW_TAG_const_type"
            | "DW_TAG_volatile_type"
            | "DW_TAG_restrict_type"
            | "DW_TAG_atomic_type" => self.referenced_type(id, depth)?,
            "DW_TAG_unspecified_type" if name == "void" || name == "()" => Type::Void,
            "DW_TAG_base_type" => {
                let bytes = size.context("base type has no width")?;
                if self
                    .attr(id, "DW_AT_encoding", 0)?
                    .is_some_and(|s| s.contains("DW_ATE_boolean"))
                {
                    Type::Bool(bytes)
                } else {
                    Type::Int {
                        bytes,
                        signed: self.signed(id, depth)?,
                    }
                }
            }
            "DW_TAG_pointer_type" | "DW_TAG_reference_type" => Type::Pointer(
                size.unwrap_or(die.address_size),
                Box::new(self.referenced_type(id, depth)?),
            ),
            "DW_TAG_subroutine_type" => Type::Function(Box::new(self.signature(id, depth + 1)?)),
            "DW_TAG_enumeration_type" if die.rust && name == "c_void" => Type::Wildcard,
            "DW_TAG_enumeration_type" => Type::Enum {
                name,
                bytes: size.context("enum has no width")?,
                signed: self.signed(id, depth)?,
            },
            "DW_TAG_structure_type" | "DW_TAG_union_type" => {
                // Rust emits niche-optimized Option<extern fn> as a structure with a variant
                // tree. Follow the actual Some payload; never infer its ABI from the name.
                if die.rust && name.starts_with("Option<") && name.contains("fn(") {
                    let payload = self
                        .function_payload(id, depth + 1)?
                        .context("Option<fn> has no mappable function payload")?;
                    let pointer = match payload {
                        Type::Function(_) => Type::Pointer(die.address_size, Box::new(payload)),
                        Type::Pointer(_, _) => payload,
                        _ => bail!("Option<fn> payload is not a function pointer"),
                    };
                    if size != Some(die.address_size) {
                        bail!("Option<fn> is not pointer-sized");
                    }
                    pointer
                } else {
                    Type::Named {
                        kind: if die.tag == "DW_TAG_structure_type" {
                            AggregateKind::Struct
                        } else {
                            AggregateKind::Union
                        },
                        name,
                        bytes: size,
                    }
                }
            }
            "DW_TAG_array_type" => Type::Named {
                kind: AggregateKind::Array,
                name,
                bytes: size,
            },
            other => bail!("unsupported ABI type {other} {name:?} at {id:#x}"),
        })
    }

    fn function_payload(&self, id: u64, depth: usize) -> Result<Option<Type>> {
        if depth > 128 {
            bail!("recursive function-pointer payload");
        }
        for child in &self.die(id)?.children {
            let die = self.die(*child)?;
            if die.tag == "DW_TAG_member" && die.attrs.contains_key("DW_AT_type") {
                let ty = self.referenced_type(*child, depth + 1)?;
                if matches!(&ty, Type::Function(_))
                    || matches!(&ty, Type::Pointer(_, inner) if matches!(**inner, Type::Function(_)))
                {
                    return Ok(Some(ty));
                }
            }
            let nested = if matches!(
                die.tag.as_str(),
                "DW_TAG_variant_part" | "DW_TAG_variant" | "DW_TAG_structure_type"
            ) {
                self.function_payload(*child, depth + 1)?
            } else {
                None
            };
            if let Some(ty) = nested {
                return Ok(Some(ty));
            }
        }
        Ok(None)
    }

    fn signature(&self, id: u64, depth: usize) -> Result<Signature> {
        let die = self.die(id)?;
        let mut children = die.children.as_slice();
        if !children
            .iter()
            .any(|id| self.dies[id].tag == "DW_TAG_formal_parameter")
        {
            for attr in ["DW_AT_specification", "DW_AT_abstract_origin"] {
                if let Some(origin) = die.attrs.get(attr).and_then(|v| hex(v)) {
                    children = &self.die(origin)?.children;
                    break;
                }
            }
        }
        let params = children
            .iter()
            .filter(|id| self.dies[id].tag == "DW_TAG_formal_parameter")
            .map(|id| self.referenced_type(*id, depth + 1))
            .collect::<Result<_>>()?;
        Ok(Signature {
            result: self.referenced_type(id, depth + 1)?,
            params,
            variadic: children
                .iter()
                .any(|id| self.dies[id].tag == "DW_TAG_unspecified_parameters"),
        })
    }
}

fn short_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// One side of a by-value use as the result reports it.
fn value_type(ty: &Type) -> ValueType {
    match ty {
        Type::Named { kind, name, bytes } => ValueType {
            kind: match kind {
                AggregateKind::Struct => ValueKind::Struct,
                AggregateKind::Union => ValueKind::Union,
                AggregateKind::Array => ValueKind::Array,
            },
            name: name.clone(),
            bytes: *bytes,
        },
        _ => ValueType {
            kind: ValueKind::Other,
            name: String::new(),
            bytes: None,
        },
    }
}

fn compare_pointee(
    c: &Type,
    rust: &Type,
    at: &str,
    call: Call,
    uses: &mut Vec<ByValueUse>,
    notes: &mut Vec<String>,
) -> Result<()> {
    match (c, rust) {
        (_, Type::Wildcard) if call == Call::Direct => {
            notes.push(format!("{at}: Rust c_void pointer is an ABI wildcard"));
            Ok(())
        }
        // c_void encodes C void in an indirect prototype; it cannot stand for a struct.
        (Type::Void, Type::Wildcard) => Ok(()),
        (
            Type::Named {
                kind: a, name: c, ..
            },
            Type::Named {
                kind: b,
                name: rust,
                ..
            },
        ) if a == b
            && *a != AggregateKind::Array
            && !c.is_empty()
            && short_name(c) == short_name(rust) =>
        {
            Ok(())
        }
        (Type::Named { .. }, _) | (_, Type::Named { .. }) => {
            bail!("{at}: C {c:?} does not match Rust {rust:?}")
        }
        _ => compare_type(c, rust, at, call, uses, notes),
    }
}

fn compare_type(
    c: &Type,
    rust: &Type,
    at: &str,
    call: Call,
    uses: &mut Vec<ByValueUse>,
    notes: &mut Vec<String>,
) -> Result<()> {
    match (c, rust) {
        // DWARF names and sizes do not establish an enum's kCFI encoding, even
        // for a same-named Rust wrapper or enum. Reject before the direct-call exception.
        (Type::Enum { .. }, _) if call == Call::Indirect => {
            bail!(
                "{at}: enum in a callback signature cannot be verified; use a C wrapper or a pointer"
            )
        }
        // Preserve the named-wrapper allowance for direct calls only.
        (
            Type::Enum {
                name: a, bytes: x, ..
            },
            Type::Named {
                kind: AggregateKind::Struct,
                name: b,
                bytes: Some(y),
            },
        ) if !a.is_empty() && short_name(a) == short_name(b) && x == y => Ok(()),
        // A struct passed by value in a direct call needs its size approved on both sides:
        // built in for kernel structs, by the feature's vendor for its own (whose header and
        // Rust FFI assert size, alignment and fields). All other aggregates stay rejected.
        // lunar judges that from the use: it approves the use or reports
        // "{at}: unsupported by-value aggregate: C {c:?}, Rust {rust:?}".
        (Type::Named { .. }, _) | (_, Type::Named { .. }) => {
            uses.push(ByValueUse {
                call,
                at: at.to_string(),
                c: value_type(c),
                rust: value_type(rust),
                c_text: format!("{c:?}"),
                rust_text: format!("{rust:?}"),
            });
            Ok(())
        }
        (Type::Pointer(a, c), Type::Pointer(b, rust)) if a == b => {
            compare_pointee(c, rust, &format!("{at} pointee"), call, uses, notes)
        }
        (Type::Function(c), Type::Function(rust)) => compare(
            c,
            rust,
            &format!("{at} callback"),
            Call::Indirect,
            uses,
            notes,
        ),
        (
            Type::Enum {
                bytes: a,
                signed: x,
                ..
            },
            Type::Int {
                bytes: b,
                signed: y,
            },
        ) if call == Call::Direct && a == b && x == y => Ok(()),
        (
            Type::Enum {
                name: a,
                bytes: x,
                signed: u,
            },
            Type::Enum {
                name: b,
                bytes: y,
                signed: v,
            },
        ) if !a.is_empty() && short_name(a) == short_name(b) && x == y && u == v => Ok(()),
        _ if c == rust && matches!(c, Type::Void | Type::Int { .. } | Type::Bool(_)) => Ok(()),
        _ => bail!("{at}: C {c:?} does not match Rust {rust:?}"),
    }
}

fn compare(
    c: &Signature,
    rust: &Signature,
    name: &str,
    call: Call,
    uses: &mut Vec<ByValueUse>,
    notes: &mut Vec<String>,
) -> Result<()> {
    if c.params.len() != rust.params.len() || c.variadic != rust.variadic {
        bail!(
            "{name}: parameter count/variadic mismatch: C {}{} vs Rust {}{}",
            c.params.len(),
            if c.variadic { "+..." } else { "" },
            rust.params.len(),
            if rust.variadic { "+..." } else { "" }
        );
    }
    compare_type(
        &c.result,
        &rust.result,
        &format!("{name} return type"),
        call,
        uses,
        notes,
    )?;
    for (index, (c, rust)) in c.params.iter().zip(&rust.params).enumerate() {
        compare_type(
            c,
            rust,
            &format!("{name} parameter {}", index + 1),
            call,
            uses,
            notes,
        )?;
    }
    Ok(())
}

/// The ABI pairs and notes collected for one feature's unstripped objects.
#[derive(Debug, Default)]
pub struct Check {
    c: BTreeMap<String, Signature>,
    rust: BTreeMap<String, Signature>,
    exports: BTreeMap<String, String>,
}

impl Check {
    /// Adds llvm-dwarfdump output for an object. Only defined bridge symbols are required.
    pub fn add(&mut self, text: &str, symbols: &BTreeSet<String>) -> Result<()> {
        let dwarf = Dwarf::parse(text)?;
        let mut mapped = BTreeSet::new();
        for (&id, die) in &dwarf.dies {
            let Some(name) = dwarf.name(id)? else {
                continue;
            };
            if die.c
                && die.tag == "DW_TAG_variable"
                && name.starts_with(PAIR)
                && symbols.contains(&name)
            {
                let bridge = name.strip_prefix(PAIR).expect("prefix checked");
                let wrapper = dwarf.export_wrapper(id)?;
                let old = self.exports.insert(bridge.to_string(), wrapper.clone());
                if old.is_some_and(|old| old != wrapper) {
                    bail!("export {bridge}: conflicting C wrapper pairing markers");
                }
            }
        }
        for (&id, die) in &dwarf.dies {
            let Some(name) = dwarf.name(id)? else {
                continue;
            };
            // C variable aliases are imported declarations pointing to the storage DIE.
            // Classify by kind and compile-unit language, never by an overlapping id prefix.
            let variable = die.tag == "DW_TAG_variable"
                || (die.tag == "DW_TAG_imported_declaration"
                    && dwarf
                        .attr(id, "DW_AT_import", 0)?
                        .and_then(hex)
                        .map(|target| dwarf.die(target).map(|die| die.tag == "DW_TAG_variable"))
                        .transpose()?
                        .unwrap_or(false));
            if die.c && variable && name.starts_with(EXPORT) && symbols.contains(&name) {
                mapped.insert(name);
                continue;
            }
            if die.tag != "DW_TAG_subprogram" || !symbols.contains(&name) {
                continue;
            }
            // A relocatable aggregate contains both the C declaration of a Rust bridge and
            // its Rust definition. Only definitions describe the implementation ABI.
            if die
                .attrs
                .get("DW_AT_declaration")
                .is_some_and(|v| v.contains("true"))
            {
                continue;
            }
            // Registration functions are C definitions, unlike the Rust hook body. Language
            // distinguishes them even when the chosen hook id itself ends in `_register`.
            if die.c
                && name.starts_with(HOOK)
                && dwarf
                    .attr(id, "DW_AT_external", 0)?
                    .is_some_and(|v| v.contains("true"))
                && (name.ends_with("_register") || name.ends_with("_unregister"))
            {
                mapped.insert(name);
                continue;
            }
            let (target, key) = if let Some(hook) = name.strip_prefix(PROBE).filter(|_| die.c) {
                (&mut self.c, format!("hook {hook}"))
            } else if let Some(hook) = name.strip_prefix(HOOK).filter(|_| die.rust) {
                (&mut self.rust, format!("hook {hook}"))
            } else if let Some(export) = name
                .strip_prefix(EXPORT)
                .or_else(|| name.strip_prefix(NATIVE_EXPORT))
                .filter(|_| die.rust)
            {
                (&mut self.rust, format!("export {export}"))
            } else if die.c && self.exports.values().any(|wrapper| wrapper == &name) {
                (&mut self.c, format!("wrapper {name}"))
            } else {
                continue;
            };
            let signature = dwarf
                .signature(id, 0)
                .with_context(|| format!("cannot map {name}"))?;
            // Abstract and concrete DIEs, and member/aggregate objects, can repeat a function.
            // A disagreement fails closed instead of selecting an arbitrary declaration.
            let old = target.insert(key.clone(), signature.clone());
            if old.is_some_and(|old| old != signature) {
                bail!("conflicting DWARF definitions for {key}");
            }
            mapped.insert(name);
        }
        for name in symbols {
            let required = name.starts_with(PROBE)
                || name.starts_with(PAIR)
                || name.starts_with(HOOK)
                || name.starts_with(EXPORT)
                || name.starts_with(NATIVE_EXPORT);
            if required && !mapped.contains(name) {
                bail!(
                    "{name}: defined bridge has no mappable DWARF signature; enable full DWARF debug information"
                );
            }
        }
        Ok(())
    }

    /// Validates every pair and adds each by-value use to `uses`, those before an error
    /// included; missing halves and mismatches fail the build (lunar reports them as
    /// `kmi.signature_mismatch`).
    pub fn finish(&self, uses: &mut Vec<ByValueUse>) -> Result<Vec<String>> {
        let mut notes = Vec::new();
        let hooks: BTreeSet<&String> = self
            .c
            .keys()
            .chain(self.rust.keys())
            .filter(|s| s.starts_with("hook "))
            .collect();
        for hook in hooks {
            let c = self
                .c
                .get(hook)
                .with_context(|| format!("{hook}: missing C probe DWARF"))?;
            let rust = self
                .rust
                .get(hook)
                .with_context(|| format!("{hook}: missing Rust trampoline DWARF"))?;
            compare(c, rust, hook, Call::Direct, uses, &mut notes)?;
        }
        for (id, name) in &self.exports {
            let key = format!("export {id}");
            let c = self
                .c
                .get(&format!("wrapper {name}"))
                .with_context(|| format!("export {name} ({id}): missing C wrapper DWARF"))?;
            let rust = self
                .rust
                .get(&key)
                .with_context(|| format!("export {name} ({id}): missing Rust bridge DWARF"))?;
            compare(
                c,
                rust,
                &format!("export {name} ({id})"),
                Call::Direct,
                uses,
                &mut notes,
            )?;
        }
        for key in self.rust.keys().filter_map(|s| s.strip_prefix("export ")) {
            if !self.exports.contains_key(key) {
                bail!("export {key}: missing C wrapper pairing marker");
            }
        }
        notes.sort();
        notes.dedup();
        Ok(notes)
    }
}

/// The symbols that the object `path` with the bytes `data` defines, which lunar selected for
/// the check because it defines a bridge (as `signature::objects` of the build repository
/// selects them; linked `.ko` files are excluded).
pub fn defined_symbols(path: &str, data: &[u8]) -> Result<BTreeSet<String>> {
    let file = match object::File::parse(data) {
        Ok(file) => file,
        Err(error) => bail!(
            "{path}: bridge object is not readable ELF ({error}); signature checks require native unstripped objects"
        ),
    };
    Ok(file
        .symbols()
        .filter(|s| s.is_definition())
        .filter_map(|s| s.name().ok().map(str::to_string))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: &str = include_str!("../../tests/fixtures/signatures/bridge-c.txt");
    const RUST: &str = include_str!("../../tests/fixtures/signatures/bridge-rust.txt");

    fn pair(rust: &str) -> Result<Vec<String>> {
        pair_text(C, rust)
    }

    fn pair_text(c: &str, rust: &str) -> Result<Vec<String>> {
        pair_uses(c, rust).map(|(notes, _)| notes)
    }

    /// The notes and the by-value uses of a pair.
    fn pair_uses(c: &str, rust: &str) -> Result<(Vec<String>, Vec<ByValueUse>)> {
        let mut check = Check::default();
        check.add(c, &BTreeSet::from(["lunar_rust_vh_probe_test".to_string()]))?;
        check.add(rust, &BTreeSet::from(["lunar_rust_vh_test".to_string()]))?;
        let mut uses = Vec::new();
        let notes = check.finish(&mut uses)?;
        Ok((notes, uses))
    }

    fn finish(check: &Check) -> Result<Vec<String>> {
        check.finish(&mut Vec::new())
    }

    #[test]
    fn matches_void_struct_pointer_enum_integer_and_recursive_callback() {
        let notes = pair(RUST).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("parameter 1"));
        assert!(notes[0].contains("wildcard"));
    }

    #[test]
    fn wrong_hook_parameter_names_the_index() {
        let bad = RUST.replace("DW_ATE_signed", "DW_ATE_unsigned");
        let error = pair(&bad).unwrap_err().to_string();
        assert!(error.contains("hook test parameter 3"), "{error}");
    }

    #[test]
    fn hook_ids_may_end_in_register_or_start_in_probe() {
        for id in ["test_register", "test_unregister", "probe_test"] {
            let mut check = Check::default();
            let c_name = format!("{PROBE}{id}");
            let rust_name = format!("{HOOK}{id}");
            let register_name = format!("{rust_name}_register");
            let c = C.replace("lunar_rust_vh_probe_test", &c_name)
                + &format!(
                    "\n0x100:   DW_TAG_subprogram\n              DW_AT_name (\"{register_name}\")\n              DW_AT_external (true)\n"
                );
            check
                .add(&c, &BTreeSet::from([c_name, register_name]))
                .unwrap();
            check
                .add(
                    &RUST.replace("lunar_rust_vh_test", &rust_name),
                    &BTreeSet::from([rust_name]),
                )
                .unwrap();
            finish(&check).unwrap();
        }
    }

    #[test]
    fn wrong_return_names_the_hook() {
        let bad = RUST.replace("DW_AT_linkage_name (\"lunar_rust_vh_test\")", "DW_AT_linkage_name (\"lunar_rust_vh_test\")\n                DW_AT_type (0x50 \"i32\")");
        let error = pair(&bad).unwrap_err();
        assert!(
            error.to_string().contains("hook test return type"),
            "{error}"
        );
    }

    #[test]
    fn wrong_function_pointer_parameter_names_both_indices() {
        let bad = RUST.replace(
            "DW_AT_type (0x50 \"i32 callback parameter\")",
            "DW_AT_type (0x60 \"u64\")",
        );
        let error = pair(&bad).unwrap_err().to_string();
        assert!(
            error.contains("parameter 4 pointee callback parameter 1"),
            "{error}"
        );
    }

    #[test]
    fn struct_names_and_bool_kinds_are_checked() {
        let bad = RUST.replace("\"seq_file\"", "\"file\"");
        assert!(pair(&bad).unwrap_err().to_string().contains("parameter 2"));
        let mut notes = Vec::new();
        assert!(compare_type(
            &Type::Bool(1),
            &Type::Int {
                bytes: 1,
                signed: false
            },
            "bool",
            Call::Direct,
            &mut Vec::new(),
            &mut notes
        )
        .is_err());
        assert!(compare_type(
            &Type::Pointer(8, Box::new(Type::Void)),
            &Type::Pointer(4, Box::new(Type::Wildcard)),
            "width",
            Call::Direct,
            &mut Vec::new(),
            &mut notes
        )
        .is_err());
    }

    #[test]
    fn rejects_missing_dwarf_and_missing_halves() {
        let mut check = Check::default();
        let parse_error = check
            .add("", &BTreeSet::from(["lunar_rust_vh_test".to_string()]))
            .unwrap_err();
        assert!(
            parse_error
                .to_string()
                .contains("no mappable DWARF signature"),
            "{parse_error}"
        );
        check
            .add(C, &BTreeSet::from(["lunar_rust_vh_probe_test".to_string()]))
            .unwrap();
        let pairing_error = finish(&check).unwrap_err();
        assert!(pairing_error.to_string().contains("missing Rust"));
    }

    #[test]
    fn aggregate_c_declaration_does_not_override_rust_definition() {
        let declaration = C
            .replace("lunar_rust_vh_probe_test", "lunar_rust_vh_test")
            .replace(
                "DW_TAG_subprogram\n",
                "DW_TAG_subprogram\n                DW_AT_declaration (true)\n",
            );
        let mut check = Check::default();
        check
            .add(C, &BTreeSet::from(["lunar_rust_vh_probe_test".to_string()]))
            .unwrap();
        check
            .add(RUST, &BTreeSet::from(["lunar_rust_vh_test".to_string()]))
            .unwrap();
        check
            .add(
                &declaration,
                &BTreeSet::from(["lunar_rust_vh_test".to_string()]),
            )
            .unwrap_err();
        // A declaration-only object with a claimed definition is rejected, while an aggregate
        // with both compile units maps the definition. Rebase fixture offsets for that CU.
        let mut rust = RUST.to_string();
        for offset in [
            "82", "81", "80", "70", "60", "50", "45", "40", "35", "30", "15", "14", "13", "12",
            "11", "10", "0c", "00",
        ] {
            rust = rust.replace(&format!("0x000000{offset}:"), &format!("0x000001{offset}:"));
            rust = rust.replace(&format!("(0x{offset} "), &format!("(0x1{offset} "));
        }
        check
            .add(
                &(declaration + &rust),
                &BTreeSet::from(["lunar_rust_vh_test".to_string()]),
            )
            .unwrap();
        finish(&check).unwrap();
    }

    fn named(kind: AggregateKind, name: &str, bytes: Option<u64>) -> Type {
        Type::Named {
            kind,
            name: name.to_string(),
            bytes,
        }
    }

    #[test]
    fn by_value_aggregates_are_reported_but_opaque_pointees_match() {
        let full = named(AggregateKind::Struct, "folio", Some(64));
        let opaque = named(AggregateKind::Struct, "folio", Some(0));
        let mut notes = Vec::new();
        for (kind, value) in [
            (AggregateKind::Struct, ValueKind::Struct),
            (AggregateKind::Union, ValueKind::Union),
            (AggregateKind::Array, ValueKind::Array),
        ] {
            let aggregate = named(kind, "pair", Some(16));
            for call in [Call::Direct, Call::Indirect] {
                let mut uses = Vec::new();
                compare_type(&aggregate, &aggregate, "value", call, &mut uses, &mut notes).unwrap();
                let side = ValueType {
                    kind: value,
                    name: "pair".to_string(),
                    bytes: Some(16),
                };
                assert_eq!(
                    uses,
                    [ByValueUse {
                        call,
                        at: "value".to_string(),
                        c: side.clone(),
                        rust: side,
                        c_text: format!("{aggregate:?}"),
                        rust_text: format!("{aggregate:?}"),
                    }]
                );
            }
        }
        let mut uses = Vec::new();
        compare_type(
            &Type::Pointer(8, Box::new(full)),
            &Type::Pointer(8, Box::new(opaque)),
            "pointer",
            Call::Direct,
            &mut uses,
            &mut notes,
        )
        .unwrap();
        assert!(uses.is_empty());
    }

    #[test]
    fn a_by_value_use_reports_both_sides_whatever_they_are() {
        // lunar approves only a direct call of two same-named structs of one size; the plugin
        // reports every other pairing too, so that lunar can reject it.
        let mut notes = Vec::new();
        let demo = named(AggregateKind::Struct, "demo_load", Some(32));
        let rust = named(AggregateKind::Struct, "demo::ffi::demo_load", Some(32));
        for (c, rust, call) in [
            (&demo, &rust, Call::Direct),
            (&demo, &rust, Call::Indirect),
            (
                &demo,
                &named(AggregateKind::Struct, "demo_load", None),
                Call::Direct,
            ),
            (
                &demo,
                &named(AggregateKind::Union, "demo_load", Some(32)),
                Call::Direct,
            ),
            (
                &demo,
                &Type::Int {
                    bytes: 8,
                    signed: false,
                },
                Call::Direct,
            ),
            (
                &Type::Int {
                    bytes: 8,
                    signed: true,
                },
                &rust,
                Call::Direct,
            ),
        ] {
            let mut uses = Vec::new();
            compare_type(c, rust, "value", call, &mut uses, &mut notes).unwrap();
            assert_eq!(uses.len(), 1);
            assert_eq!(uses[0].call, call);
            assert_eq!(uses[0].c, value_type(c));
            assert_eq!(uses[0].rust, value_type(rust));
            assert_eq!(uses[0].rust_text, format!("{rust:?}"));
        }
        assert_eq!(
            value_type(&Type::Int {
                bytes: 8,
                signed: false
            }),
            ValueType {
                kind: ValueKind::Other,
                name: String::new(),
                bytes: None,
            }
        );
        // A named C enum and a same-named Rust wrapper struct stay a direct-call match, without
        // a use; an enum in a callback is rejected before any use.
        let mode = Type::Enum {
            name: "mode".to_string(),
            bytes: 4,
            signed: false,
        };
        let wrapper = named(AggregateKind::Struct, "mode", Some(4));
        let mut uses = Vec::new();
        compare_type(
            &mode,
            &wrapper,
            "value",
            Call::Direct,
            &mut uses,
            &mut notes,
        )
        .unwrap();
        assert!(compare_type(
            &mode,
            &wrapper,
            "value",
            Call::Indirect,
            &mut uses,
            &mut notes
        )
        .is_err());
        assert!(uses.is_empty());
    }

    #[test]
    fn callback_enum_cannot_be_verified_from_names_and_sizes() {
        let c = include_str!("../../tests/fixtures/signatures/callback-enum-c.txt");
        let rust = include_str!("../../tests/fixtures/signatures/callback-enum-rust.txt");
        let wrapper = rust
            .replace("DW_TAG_base_type", "DW_TAG_structure_type")
            .replace("\"u32\"", "\"mode\"");
        let rust_enum = rust
            .replace("DW_TAG_base_type", "DW_TAG_enumeration_type")
            .replace("\"u32\"", "\"mode\"");
        let anonymous = c.replace("\"mode\"", "\"\"");
        for (c, rust) in [
            (c, rust),
            (c, wrapper.as_str()),
            (c, rust_enum.as_str()),
            (anonymous.as_str(), rust),
        ] {
            // Check both callback parameters and callback return types.
            let callback_return = |text: &str, offset: &str| {
                let start = text.find("0x00000041:").unwrap();
                let end = text.find("0x00000042:").unwrap();
                let text = format!("{}{}", &text[..start], &text[end..]);
                text.replace(
                    "DW_TAG_subroutine_type\n",
                    &format!("DW_TAG_subroutine_type\n                  DW_AT_type ({offset})\n"),
                )
            };
            for (c, rust, position) in [
                (c.to_string(), rust.to_string(), "parameter 1"),
                (
                    callback_return(c, "0x60"),
                    callback_return(rust, "0x50"),
                    "return type",
                ),
            ] {
                let error = pair_text(&c, &rust).unwrap_err().to_string();
                assert!(
                    error.contains(&format!("parameter 1 pointee callback {position}")),
                    "{error}"
                );
                assert!(
                    error.contains("enum in a callback signature cannot be verified; use a C wrapper or a pointer"),
                    "{error}"
                );
            }
        }
    }

    #[test]
    fn callback_c_void_must_represent_c_void() {
        let c = include_str!("../../tests/fixtures/signatures/callback-pointee-c.txt");
        let rust = include_str!("../../tests/fixtures/signatures/callback-pointee-rust.txt");
        let error = pair_text(c, rust).unwrap_err().to_string();
        assert!(
            error.contains("parameter 1 pointee callback parameter 1 pointee"),
            "{error}"
        );
        let void = c.replace("                DW_AT_type (0x70 \"seq_file\")\n", "");
        assert!(pair_text(&void, rust).unwrap().is_empty());
    }

    #[test]
    fn equal_size_different_alignment_aggregates_are_reported_for_params_and_returns() {
        let c = include_str!("../../tests/fixtures/signatures/by-value-aggregate-c.txt");
        let rust = include_str!("../../tests/fixtures/signatures/by-value-aggregate-rust.txt");
        let at = |text: &str, rust_text: &str| {
            let (_, uses) = pair_uses(text, rust_text).unwrap();
            uses.iter()
                .map(|u| (u.call, u.at.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            at(c, rust),
            [(Call::Direct, "hook test parameter 2".to_string())]
        );
        let (_, uses) = pair_uses(c, rust).unwrap();
        assert_eq!(
            uses[0].c_text,
            "Named { kind: Struct, name: \"pair\", bytes: Some(16) }"
        );
        let result = |text: &str| {
            text.replace(
                "DW_TAG_subprogram\n",
                "DW_TAG_subprogram\n                DW_AT_type (0x40 \"pair\")\n",
            )
        };
        assert_eq!(
            at(&result(c), &result(rust)),
            [
                (Call::Direct, "hook test return type".to_string()),
                (Call::Direct, "hook test parameter 2".to_string()),
            ]
        );
        let callback = |text: &str| {
            text.replace(
                "DW_AT_type (0x40 \"pair\")",
                "DW_AT_type (0x60 \"callback\")",
            ) + "0x00000060:   DW_TAG_pointer_type\n                DW_AT_type (0x70)\n0x00000070:   DW_TAG_subroutine_type\n0x00000071:     DW_TAG_formal_parameter\n                  DW_AT_type (0x40 \"pair\")\n0x00000072:     NULL\n"
        };
        assert_eq!(
            at(&callback(c), &callback(rust)),
            [(
                Call::Indirect,
                "hook test parameter 2 pointee callback parameter 1".to_string()
            )]
        );
        for (tag, kind) in [
            ("DW_TAG_union_type", ValueKind::Union),
            ("DW_TAG_array_type", ValueKind::Array),
        ] {
            let (_, uses) = pair_uses(
                &c.replace("DW_TAG_structure_type", tag),
                &rust.replace("DW_TAG_structure_type", tag),
            )
            .unwrap();
            assert_eq!(uses.len(), 1);
            assert_eq!((uses[0].c.kind, uses[0].rust.kind), (kind, kind));
        }
    }

    #[test]
    fn uses_before_a_mismatch_are_kept() {
        let c = include_str!("../../tests/fixtures/signatures/by-value-aggregate-c.txt");
        let rust = include_str!("../../tests/fixtures/signatures/by-value-aggregate-rust.txt");
        // The return type passes a struct by value, then the first parameter differs.
        let result = |text: &str| {
            text.replace(
                "DW_TAG_subprogram\n",
                "DW_TAG_subprogram\n                DW_AT_type (0x40 \"pair\")\n",
            )
        };
        let mut check = Check::default();
        check
            .add(
                &result(c),
                &BTreeSet::from(["lunar_rust_vh_probe_test".to_string()]),
            )
            .unwrap();
        check
            .add(
                &result(rust).replace("DW_ATE_unsigned", "DW_ATE_signed"),
                &BTreeSet::from(["lunar_rust_vh_test".to_string()]),
            )
            .unwrap();
        let mut uses = Vec::new();
        let error = check.finish(&mut uses).unwrap_err();
        assert!(
            error.to_string().contains("hook test parameter 1"),
            "{error}"
        );
        assert_eq!(uses.len(), 1);
        assert_eq!(uses[0].at, "hook test return type");
    }

    #[test]
    fn the_defined_symbols_of_a_bridge_object_are_read() {
        let error = defined_symbols("x.o", b"lunar_rust_vh_ in no ELF").unwrap_err();
        assert!(
            format!("{error:#}").starts_with("x.o: bridge object is not readable ELF ("),
            "{error:#}"
        );
    }

    #[test]
    fn export_ids_may_start_with_var_or_pair_and_c_aliases_are_variables() {
        let mut check = Check::default();
        check
            .add(
                include_str!("../../tests/fixtures/signatures/export-prefix-c.txt"),
                &BTreeSet::from([
                    "public_var_export".into(),
                    "public_pair_export".into(),
                    "lunar_rust_export_pair_var_feature".into(),
                    "lunar_rust_export_pair_pair_feature".into(),
                    "lunar_rust_export_var_storage".into(),
                    "lunar_rust_export_var_storage__int".into(),
                ]),
            )
            .unwrap();
        check
            .add(
                include_str!("../../tests/fixtures/signatures/export-prefix-rust.txt"),
                &BTreeSet::from([
                    "lunar_rust_export_var_feature".into(),
                    "lunar_rust_export_pair_feature".into(),
                ]),
            )
            .unwrap();
        finish(&check).unwrap();
        for name in [
            "lunar_rust_export_var_feature",
            "lunar_rust_export_pair_feature",
        ] {
            assert!(Check::default()
                .add("", &BTreeSet::from([name.into()]))
                .is_err());
        }
    }

    #[test]
    fn export_alias_pair_and_count_are_checked() {
        let c = C.replace("lunar_rust_vh_probe_test", "public_export")
            + "\n0x100:   DW_TAG_variable\n              DW_AT_name (\"lunar_rust_export_pair_private__id\")\n              DW_AT_type (0x110)\n0x110:   DW_TAG_const_type\n              DW_AT_type (0x120)\n0x120:   DW_TAG_typedef\n              DW_AT_name (\"lunar_rust_export_type_public_export\")\n";
        let rust = RUST.replace("lunar_rust_vh_test", "lunar_rust_export_private__id");
        let mut check = Check::default();
        check
            .add(
                &c,
                &BTreeSet::from([
                    "public_export".to_string(),
                    "lunar_rust_export_pair_private__id".to_string(),
                ]),
            )
            .unwrap();
        check
            .add(
                &rust,
                &BTreeSet::from(["lunar_rust_export_private__id".to_string()]),
            )
            .unwrap();
        finish(&check).unwrap();
        check
            .rust
            .get_mut("export private__id")
            .unwrap()
            .params
            .pop();
        assert!(finish(&check)
            .unwrap_err()
            .to_string()
            .contains("export public_export (private__id): parameter count"));
    }
}
