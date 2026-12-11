// SPDX-License-Identifier: GPL-2.0

//! Object glue: the C unit of an object with `glue = true`, from the glue lunar derived from
//! the feature's Rust sources and C headers, and the bindgen input that declares the glue
//! helpers.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};
use std::fmt::Write as _;

use crate::error::{
    Context,
    Result, //
};
use crate::exports::ident;
use crate::generate_protocol::{
    GenerateObject,
    GlueArg,
    GlueEntry,
    Helper,
    HelperHeader,
    ObjectGlue, //
};

/// The bindgen input of a feature whose glue defines helpers.
pub const HELPER_BINDGEN_HEADER: &str = "lunar_bindgen.gen.h";
const RWLOCK_LAYOUT: &str = ".discard.lunar_rwlock_layout";
/// `sizeof` and `__alignof__` of each `data` list item of a glue unit, in
/// entry order, read by the ELF gate and discarded at link time.
const DATA_LAYOUT: &str = ".discard.lunar_data_layout";

/// The source path without its extension, for `.c`, `.S` and `.rs` sources.
fn stem(path: &str) -> Option<&str> {
    path.strip_suffix(".c")
        .or_else(|| path.strip_suffix(".S"))
        .or_else(|| path.strip_suffix(".rs"))
}

/// Whether `len`, the text between the brackets of an array extent, is a
/// length: a number, a macro or a constant expression of them (identifiers,
/// digits, spaces, `+ - * / ( )`, with balanced parentheses).
pub(crate) fn array_extent(len: &str) -> bool {
    let mut depth = 0usize;
    !len.trim().is_empty()
        && len.chars().all(|c| {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => return false,
                ')' => depth -= 1,
                _ => {}
            }
            c.is_ascii_alphanumeric() || " _+-*/()".contains(c)
        })
        && depth == 0
}

/// The feature headers that the unit includes: those that declare an
/// entry and those that define a helper, in path order, each once.
pub(crate) fn includes(glue: &ObjectGlue) -> Vec<&str> {
    let headers: BTreeSet<&str> = glue
        .entries
        .iter()
        .flat_map(|derived| [derived.header.as_deref(), derived.target_header.as_deref()])
        .flatten()
        .chain(glue.helpers.iter().map(|helper| helper.header.as_str()))
        .collect();
    headers.into_iter().collect()
}

/// The object's only Rust source among its own sources: the root of its
/// crate, which the glue unit goes next to; `None` without one or with
/// several.
fn rust_leaf(object: &GenerateObject) -> Option<&str> {
    let mut rust = object.sources.iter().filter(|s| s.ends_with(".rs"));
    match (rust.next(), rust.next()) {
        (Some(leaf), None) => Some(leaf),
        _ => None,
    }
}

pub(crate) struct CPrototype<'a> {
    pub(crate) name: &'a str,
    pub(crate) ret: &'a str,
    params: &'a str,
    pub(crate) args: Vec<&'a str>,
}

/// A C type: identifiers separated by single spaces, then pointer stars
/// that may be qualified, as in `char *const`.
pub(crate) fn c_type_syntax(ty: &str) -> bool {
    let (base, pointers) = ty.split_at(ty.find('*').unwrap_or(ty.len()));
    let base = base.trim_end();
    !base.is_empty()
        && base.split(' ').all(ident)
        && pointers
            .split(['*', ' '])
            .all(|word| matches!(word, "" | "const" | "volatile"))
}

fn typed_name(declaration: &str) -> Result<(&str, &str)> {
    let declaration = declaration.trim();
    let split = declaration
        .rfind([' ', '*'])
        .context("C declaration requires a type and name")?
        + 1;
    let (ty, name) = declaration.split_at(split);
    let ty = ty.trim();
    ensure!(
        ident(name) && c_type_syntax(ty),
        "invalid C declaration {declaration:?}"
    );
    Ok((ty, name))
}

impl<'a> CPrototype<'a> {
    pub(crate) fn parse(text: &'a str) -> Result<Self> {
        let (head, params) = text
            .strip_suffix(')')
            .and_then(|text| text.split_once('('))
            .context("expected a named C function prototype")?;
        let (ret, name) = typed_name(head)?;
        let mut args = Vec::new();
        if params != "void" {
            for param in params.split(',') {
                let (_, arg) = typed_name(param.trim())?;
                ensure!(!args.contains(&arg), "duplicate C parameter {arg}");
                args.push(arg);
            }
        }
        Ok(Self {
            name,
            ret,
            params,
            args,
        })
    }

    pub(crate) fn call_args(&self, params: &[&str], args: Option<&[GlueArg]>) -> Result<String> {
        let Some(args) = args else {
            return Ok(params.join(", "));
        };
        args.iter()
            .map(|arg| match arg {
                GlueArg::Parameter(name) if params.contains(&name.as_str()) => Ok(name.clone()),
                GlueArg::Integer(value) => Ok(value.to_string()),
                GlueArg::Parameter(name) => {
                    bail!("{}: unknown forwarded parameter {name}", self.name)
                }
            })
            .collect::<Result<Vec<_>>>()
            .map(|args| args.join(", "))
    }
}

/// The names of a glue unit that its checks hold against each other: the Rust bridges, the
/// functions the unit defines and the exports with their namespaces.
#[derive(Default)]
struct GlueNames {
    bridges: BTreeSet<String>,
    functions: BTreeSet<String>,
    exports: BTreeMap<String, (bool, String)>,
}

/// The kernel and lunar headers that the entries of a glue unit need, by
/// kind: the macros the unit uses and the `u64` of its layout tables.
fn kind_headers<'a>(entries: impl Iterator<Item = &'a GlueEntry>) -> BTreeSet<&'static str> {
    let mut headers = BTreeSet::new();
    for entry in entries {
        headers.extend(match entry {
            GlueEntry::Export { .. } => &["lunar/rust/export.h"][..],
            GlueEntry::Hook { .. } => &["lunar/rust/vh.h"],
            GlueEntry::Declared {
                export: Some(_), ..
            } => &["linux/export.h", "linux/types.h"],
            GlueEntry::Declared { export: None, .. } => &["linux/types.h"],
            GlueEntry::Srcu { .. } => &["linux/srcu.h"],
            GlueEntry::AtomicNotifierHead { .. } => &["linux/notifier.h"],
            GlueEntry::PercpuSpinlock { .. } => &["linux/percpu.h", "linux/spinlock.h"],
            GlueEntry::PercpuRwlock { .. } => {
                &["linux/percpu.h", "linux/spinlock.h", "linux/types.h"]
            }
            GlueEntry::Trace { .. } => &["linux/version.h"],
            GlueEntry::Callback { .. } | GlueEntry::Native { .. } | GlueEntry::Indirect { .. } => {
                &[]
            }
        });
    }
    headers
}

/// The generated glue unit of the object `owner`.
pub fn glue_leaf(owner: &str) -> String {
    format!("{owner}_glue.gen.c")
}

fn export_kind(gpl: bool) -> &'static str {
    if gpl {
        "EXPORT_SYMBOL_GPL"
    } else {
        "EXPORT_SYMBOL"
    }
}

/// The glue unit of the object `owner`: a marker, the includes (the
/// headers of [`kind_headers`], then the feature headers that declare an
/// entry or define a helper, as paths relative to the feature), then the
/// entries. With helpers, `LUNAR_RUST_HELPER_DEFINE` before the includes
/// makes the headers define them with external linkage, without the
/// warning for a definition with no prior prototype.
pub fn render_glue(marker: &str, owner: &str, glue: &ObjectGlue) -> Result<String> {
    let all: Vec<&GlueEntry> = glue.entries.iter().map(|derived| &derived.entry).collect();
    ensure!(
        !all.is_empty() || !glue.helpers.is_empty(),
        "{owner}: the object has glue = true, but its Rust sources define or name no glue; remove glue = true"
    );
    let mut c = format!("/* {marker} */\n");
    let helpers = !glue.helpers.is_empty();
    if helpers {
        c.push_str(
            "#define LUNAR_RUST_HELPER_DEFINE\n#pragma clang diagnostic push\n#pragma clang diagnostic ignored \"-Wmissing-prototypes\"\n",
        );
    }
    for header in kind_headers(all.iter().copied()) {
        writeln!(c, "#include <{header}>")?;
    }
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
        writeln!(c, "#include \"{header}\"")?;
    }
    if helpers {
        c.push_str("#pragma clang diagnostic pop\n");
    }
    let mut names = GlueNames::default();
    let mut entries = BTreeSet::new();
    let mut layouts = Vec::new();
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
                gpl,
                namespace,
            } => {
                let proto = CPrototype::parse(prototype)?;
                let paired = format!("lunar_rust_export_{}", proto.name);
                ensure!(
                    names.bridges.insert(paired.clone()),
                    "duplicate Rust bridge {paired}"
                );
                let kind = format!(
                    "LUNAR_RUST_EXPORT{}{}",
                    if *gpl { "_GPL" } else { "" },
                    if namespace.is_empty() { "" } else { "_NS" },
                );
                let ns = if namespace.is_empty() {
                    String::new()
                } else {
                    format!(", {namespace}")
                };
                writeln!(
                    c,
                    "{kind}({}, {}, LUNAR_RUST_PROTO({}), LUNAR_RUST_ARGS({}){ns});",
                    proto.ret,
                    proto.name,
                    proto.params,
                    proto.args.join(", ")
                )?;
                names
                    .exports
                    .insert(proto.name.into(), (*gpl, namespace.clone()));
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
                    names.bridges.insert(bridge.clone()),
                    "duplicate Rust bridge {bridge}"
                );
                writeln!(
                    c,
                    "LUNAR_RUST_VH_AS({}, {hook}, TP_PROTO({}), TP_ARGS({}));",
                    proto.name,
                    proto.params,
                    proto.args.join(", ")
                )?;
                let probe = format!("lunar_rust_vh_probe_{}", proto.name);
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
                let args = proto.call_args(&proto.args, args.as_deref())?;
                let ret = if proto.ret == "void" { "" } else { "return " };
                writeln!(
                    c,
                    "{prototype};\n{prototype}\n{{\n\t{ret}{target}({args});\n}}"
                )?;
                (proto.name, vec![proto.name.to_string()])
            }
            GlueEntry::Native { prototype } => {
                // A prototype, or `<function typedef> <name>`.
                let name = if prototype.contains('(') {
                    CPrototype::parse(prototype)?.name
                } else {
                    native_name(prototype)?
                };
                writeln!(c, "{prototype};")?;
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
                writeln!(
                    c,
                    "{prototype};\nnotrace {prototype}\n{{\n#if defined(TRACEPOINTS_ENABLED) && !defined(CONFIG_LOCKDEP)\n#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)\n\t__do_trace_{event}({0});\n#else\n\t__rust_do_trace_{event}({0});\n#endif\n#else\n\ttrace_{event}({0});\n#endif\n}}",
                    proto.args.join(", ")
                )?;
                (proto.name, vec![proto.name.to_string()])
            }
            GlueEntry::Indirect {
                prototype,
                args,
                targets,
            } => {
                let proto = CPrototype::parse(prototype)?;
                let (callback, params) = proto
                    .args
                    .split_first()
                    .context("indirect call requires a callback parameter")?;
                let args = proto.call_args(params, args.as_deref())?;
                let ret = if proto.ret == "void" { "" } else { "return " };
                writeln!(
                    c,
                    "{prototype};\n{prototype}\n{{\n\t{ret}{callback}({args});\n}}"
                )?;
                ensure!(
                    targets.iter().all(|target| ident(target))
                        && targets.iter().collect::<BTreeSet<_>>().len() == targets.len(),
                    "{}: invalid or duplicate indirect targets",
                    proto.name
                );
                (proto.name, vec![proto.name.to_string()])
            }
            GlueEntry::Declared { data, export } => {
                let name = &data.name;
                let mut array = data.c_type.split('[');
                let base = array.next().unwrap_or_default();
                ensure!(
                    ident(name)
                        && c_type_syntax(base.trim())
                        && array.all(|extent| extent.strip_suffix(']').is_some_and(array_extent)),
                    "{name}: invalid data type"
                );
                writeln!(
                    c,
                    "_Static_assert(__builtin_types_compatible_p(typeof({name}), {}), \"{name}: data export C type\");",
                    data.c_type
                )?;
                if let Some(gpl) = export {
                    writeln!(c, "{}({name});", export_kind(*gpl))?;
                    names.exports.insert(name.clone(), (*gpl, String::new()));
                }
                layouts.push(name.as_str());
                (name.as_str(), Vec::new())
            }
            GlueEntry::Srcu { name } => {
                ensure!(ident(name), "invalid SRCU domain {name:?}");
                writeln!(c, "DEFINE_SRCU({name});")?;
                (name.as_str(), Vec::new())
            }
            GlueEntry::AtomicNotifierHead { name } => {
                ensure!(ident(name), "invalid atomic notifier head {name:?}");
                writeln!(c, "ATOMIC_NOTIFIER_HEAD({name});")?;
                (name.as_str(), Vec::new())
            }
            GlueEntry::PercpuSpinlock { name } => {
                ensure!(ident(name), "invalid per-CPU spinlock {name:?}");
                writeln!(
                    c,
                    "DEFINE_PER_CPU(spinlock_t, {name}) = __SPIN_LOCK_UNLOCKED({name});"
                )?;
                (name.as_str(), Vec::new())
            }
            GlueEntry::PercpuRwlock { name } => {
                ensure!(ident(name), "invalid per-CPU rwlock {name:?}");
                writeln!(c, "DEFINE_PER_CPU(rwlock_t, {name});")?;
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
    for (_, namespace) in names.exports.values() {
        ensure!(
            namespace.is_empty() || ident(namespace),
            "invalid export namespace {namespace:?}"
        );
    }
    if !layouts.is_empty() {
        writeln!(
            c,
            "static const u64 lunar_data_layout[] __used __section(\"{DATA_LAYOUT}\") = {{"
        )?;
        for name in &layouts {
            writeln!(c, "\tsizeof({name}), __alignof__({name}),")?;
        }
        writeln!(c, "}};")?;
    }
    if all
        .iter()
        .any(|entry| matches!(entry, GlueEntry::PercpuRwlock { .. }))
    {
        writeln!(
            c,
            "static const u64 lunar_rwlock_layout[] __used __section(\"{RWLOCK_LAYOUT}\") = {{\n\tsizeof(rwlock_t), __alignof__(rwlock_t),\n}};"
        )?;
    }
    Ok(c)
}

/// The name of a native declaration `<function typedef> <name>`.
pub(crate) fn native_name(text: &str) -> Result<&str> {
    let (ty, name) = text
        .trim()
        .rsplit_once(' ')
        .context("expected \"<function typedef> <name>\"")?;
    ensure!(
        ident(ty.trim()) && ident(name),
        "expected \"<function typedef> <name>\""
    );
    Ok(name)
}

/// The Rust leaf of the glue object `object`, its only Rust source, and
/// whether the object is mixed: a Rust object has no other source, a mixed
/// one only C sources beside it. lunar checks that it has no parts and no
/// branches.
fn glue_rust_leaf(object: &GenerateObject) -> Result<(&str, bool)> {
    let leaf = rust_leaf(object).filter(|leaf| {
        stem(leaf) != Some(&object.name)
            && object
                .sources
                .iter()
                .all(|source| source == *leaf || source.ends_with(".c"))
    });
    ensure!(
        ident(&object.name) && leaf.is_some(),
        "{}: object glue requires a distinct Rust leaf and no conditional parts",
        object.name
    );
    Ok((leaf.expect("validated Rust leaf"), object.sources.len() > 1))
}

/// Where the glue unit goes among the sources of the glue object `object`:
/// right before the Rust leaf of a mixed object, after the leaf of a Rust
/// object (its only source).
pub fn glue_position(object: &GenerateObject) -> Result<usize> {
    let (leaf, mixed) = glue_rust_leaf(object)?;
    Ok(match mixed {
        true => object
            .sources
            .iter()
            .position(|source| source == leaf)
            .expect("the leaf is a source"),
        false => object.sources.len(),
    })
}

/// The bindgen input of a feature whose glue defines helpers
/// ([`HELPER_BINDGEN_HEADER`]): the `[rust.bindgen]` header, then the
/// prototype of each helper in name order, so that bindgen declares every
/// helper wherever its header is and whatever guards its definition.
pub fn helper_bindgen_header(marker: &str, request: &HelperHeader) -> String {
    let mut helpers: Vec<&Helper> = request.helpers.iter().collect();
    helpers.sort_by(|a, b| a.name.cmp(&b.name));
    let mut text = format!("/* {marker} */\n#include \"{}\"\n", request.bindgen_header);
    for helper in helpers {
        text.push_str(&helper.prototype);
        text.push_str(";\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate_protocol::{
        DataDeclaration,
        DataPlacement,
        DerivedEntry, //
    };

    const MARKER: &str = "@generated by lunar. Do not edit; run \"lunar build\" to regenerate.";

    fn bare(entry: GlueEntry) -> DerivedEntry {
        DerivedEntry {
            entry,
            header: None,
            target_header: None,
        }
    }

    fn declared(entry: GlueEntry) -> DerivedEntry {
        DerivedEntry {
            header: Some("ffi/abi.h".to_string()),
            ..bare(entry)
        }
    }

    fn data(name: &str, c_type: &str, placement: DataPlacement, export: Option<bool>) -> GlueEntry {
        GlueEntry::Declared {
            data: DataDeclaration {
                name: name.to_string(),
                c_type: c_type.to_string(),
                placement,
            },
            export,
        }
    }

    /// The glue that lunar derives for a mixed object whose Rust leaf defines data, storage,
    /// a callback, an export, a native function and a trace bridge, declared in `ffi/abi.h`.
    fn kinds() -> ObjectGlue {
        let name = |name: &str| name.to_string();
        ObjectGlue {
            entries: vec![
                bare(GlueEntry::Srcu {
                    name: name("readers"),
                }),
                bare(GlueEntry::AtomicNotifierHead {
                    name: name("chain"),
                }),
                bare(GlueEntry::PercpuSpinlock {
                    name: name("locks"),
                }),
                bare(GlueEntry::PercpuRwlock {
                    name: name("rwlocks"),
                }),
                declared(GlueEntry::Callback {
                    prototype: name("void entry(void)"),
                    target: name("rust_entry"),
                    args: None,
                }),
                declared(data(
                    "cpu_state",
                    "struct cpu_state",
                    DataPlacement::Percpu,
                    None,
                )),
                declared(data("floor", "const int", DataPlacement::Rodata, None)),
                declared(data("names", "char *[4]", DataPlacement::Writable, None)),
                declared(data(
                    "shared",
                    "unsigned int",
                    DataPlacement::Writable,
                    Some(true),
                )),
                declared(data(
                    "window",
                    "unsigned int",
                    DataPlacement::ReadMostly,
                    None,
                )),
                declared(GlueEntry::Export {
                    prototype: name("int set_boost(bool boost)"),
                    gpl: true,
                    namespace: String::new(),
                }),
                declared(GlueEntry::Native {
                    prototype: name("void tick(int cpu)"),
                }),
                declared(GlueEntry::Trace {
                    event: name("boost_changed"),
                    prototype: name("void rust_do_trace_boost_changed(int cpu, bool on)"),
                }),
            ],
            helpers: Vec::new(),
        }
    }

    #[test]
    fn derived_glue_renders_by_kind_with_a_data_layout() {
        let c = render_glue(MARKER, "mixed", &kinds()).unwrap();
        assert!(
            c.starts_with(&format!(
                "/* {MARKER} */\n#include <linux/export.h>\n#include <linux/notifier.h>\n#include <linux/percpu.h>\n#include <linux/spinlock.h>\n#include <linux/srcu.h>\n#include <linux/types.h>\n#include <linux/version.h>\n#include <lunar/rust/export.h>\n#include \"ffi/abi.h\"\n"
            )),
            "{c}"
        );
        assert_eq!(c.matches("#include").count(), 9, "{c}");
        let order = [
            "DEFINE_SRCU(readers);",
            "ATOMIC_NOTIFIER_HEAD(chain);",
            "DEFINE_PER_CPU(spinlock_t, locks) = __SPIN_LOCK_UNLOCKED(locks);",
            "DEFINE_PER_CPU(rwlock_t, rwlocks);",
            "void entry(void);\nvoid entry(void)\n{\n\trust_entry();\n}",
            "typeof(cpu_state), struct cpu_state",
            "typeof(floor), const int",
            "typeof(names), char *[4]",
            "EXPORT_SYMBOL_GPL(shared);",
            "typeof(window), unsigned int",
            "LUNAR_RUST_EXPORT_GPL(int, set_boost, LUNAR_RUST_PROTO(bool boost), LUNAR_RUST_ARGS(boost));",
            "void tick(int cpu);",
            "void rust_do_trace_boost_changed(int cpu, bool on);",
            "__do_trace_boost_changed(cpu, on);",
            concat!(
                "static const u64 lunar_data_layout[] __used __section(\".discard.lunar_data_layout\") = {\n",
                "\tsizeof(cpu_state), __alignof__(cpu_state),\n",
                "\tsizeof(floor), __alignof__(floor),\n",
                "\tsizeof(names), __alignof__(names),\n",
                "\tsizeof(shared), __alignof__(shared),\n",
                "\tsizeof(window), __alignof__(window),\n",
                "};\n"
            ),
            "static const u64 lunar_rwlock_layout[] __used __section(\".discard.lunar_rwlock_layout\") = {\n\tsizeof(rwlock_t), __alignof__(rwlock_t),\n};\n",
        ];
        let positions: Vec<usize> = order
            .iter()
            .map(|needle| c.find(needle).unwrap_or_else(|| panic!("{needle} in {c}")))
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{c}");
        assert!(
            c.ends_with("\tsizeof(rwlock_t), __alignof__(rwlock_t),\n};\n"),
            "{c}"
        );
    }

    #[test]
    fn native_glue_takes_a_function_typedef_declaration() {
        let glue = ObjectGlue {
            entries: vec![
                bare(GlueEntry::Native {
                    prototype: "proc_handler sched_handler".to_string(),
                }),
                bare(data(
                    "levels",
                    "u8[NR_LEVELS * 2]",
                    DataPlacement::Writable,
                    None,
                )),
            ],
            helpers: Vec::new(),
        };
        let c = render_glue(MARKER, "one", &glue).unwrap();
        assert!(c.contains("proc_handler sched_handler;\n"), "{c}");
        assert!(c.contains("typeof(levels), u8[NR_LEVELS * 2]"), "{c}");
    }

    #[test]
    fn generated_data_export_rejects_another_c_type() {
        let glue = ObjectGlue {
            entries: vec![declared(data(
                "state",
                "int",
                DataPlacement::Writable,
                Some(true),
            ))],
            helpers: Vec::new(),
        };
        let c = render_glue(MARKER, "first", &glue).unwrap();
        assert!(
            c.contains(
                "_Static_assert(__builtin_types_compatible_p(typeof(state), int), \"state: data export C type\");\nEXPORT_SYMBOL_GPL(state);\n"
            ),
            "{c}"
        );
    }

    #[test]
    fn helpers_are_defined_by_the_unit_and_declared_to_bindgen() {
        let helper = |name: &str, prototype: &str| Helper {
            name: name.to_string(),
            prototype: prototype.to_string(),
            header: "ffi/z.h".to_string(),
        };
        let helpers = vec![
            helper("zeta", "int zeta(int a)"),
            helper("alpha", "void alpha(void)"),
        ];
        let glue = ObjectGlue {
            entries: vec![
                bare(GlueEntry::Srcu {
                    name: "readers".to_string(),
                }),
                DerivedEntry {
                    header: Some("ffi/a.h".to_string()),
                    ..bare(GlueEntry::Native {
                        prototype: "void tick(int cpu)".to_string(),
                    })
                },
            ],
            helpers: helpers.clone(),
        };
        let c = render_glue(MARKER, "one", &glue).unwrap();
        assert_eq!(
            c,
            format!(
                "/* {MARKER} */\n#define LUNAR_RUST_HELPER_DEFINE\n#pragma clang diagnostic push\n#pragma clang diagnostic ignored \"-Wmissing-prototypes\"\n#include <linux/srcu.h>\n#include \"ffi/a.h\"\n#include \"ffi/z.h\"\n#pragma clang diagnostic pop\nDEFINE_SRCU(readers);\nvoid tick(int cpu);\n"
            )
        );
        let header = HelperHeader {
            bindgen_header: "ffi/a.h".to_string(),
            helpers,
        };
        assert_eq!(
            helper_bindgen_header(MARKER, &header),
            format!("/* {MARKER} */\n#include \"ffi/a.h\"\nvoid alpha(void);\nint zeta(int a);\n")
        );
        // A helper with the name of an entry is refused.
        let mut twice = glue.clone();
        twice.helpers[0].name = "tick".to_string();
        let error = render_glue(MARKER, "one", &twice).unwrap_err();
        assert!(
            format!("{error:#}").contains("duplicate glue declaration tick"),
            "{error:#}"
        );
        // Without helpers there is no helper define.
        let mut bare_glue = glue;
        bare_glue.helpers.clear();
        let c = render_glue(MARKER, "one", &bare_glue).unwrap();
        assert!(!c.contains("LUNAR_RUST_HELPER_DEFINE"), "{c}");
    }

    #[test]
    fn the_unit_goes_before_the_leaf_of_a_mixed_object_and_after_a_rust_one() {
        let object = |sources: &[&str]| GenerateObject {
            name: "unit".to_string(),
            sources: sources.iter().map(ToString::to_string).collect(),
        };
        assert_eq!(
            glue_position(&object(&["before.c", "leaf.rs", "after.c"])).unwrap(),
            1
        );
        assert_eq!(glue_position(&object(&["leaf.rs"])).unwrap(), 1);
        assert!(glue_position(&object(&["unit.rs"])).is_err());
        assert!(glue_position(&object(&["a.rs", "b.rs"])).is_err());
        assert_eq!(glue_leaf("unit"), "unit_glue.gen.c");
    }
}
