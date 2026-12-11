// SPDX-License-Identifier: GPL-2.0

//! `W-RUST-ORDER`: the order of the top-level items of a feature's Rust sources, read from the
//! tokens before macro expansion.
//!
//! Every top-level item has a rank. An item whose rank is lower than that of an earlier item is
//! reported once, at its own line, with the first earlier item it has to move in front of:
//!
//! 1. inner attributes (`#![..]`; rustc keeps them first, so they are not checked);
//! 2. `use` and `extern crate`: `core`, `alloc` and `std`, then `lunar` and any other crate,
//!    then `crate`, `super`, `self` and the items of the file (including `use ffi::x`);
//!    a path that starts at a name another `use` imports is in that `use`'s group, and one
//!    that starts at an unknown name other than `lunar` and `kernel` is local when the file
//!    has a glob import of local items (`use super::*;`);
//! 3. a `macro_rules!` that a module of the file invokes, because a macro is visible only
//!    after its definition (an inline module that invokes it, or another source of the feature
//!    that invokes it without defining it, when the file declares a module);
//! 4. `mod`, declared or inline, `mod ffi` before the others; `mod trace` can be anywhere
//!    among the remaining modules;
//! 5. the lunar module macros ([`MODULES`]);
//! 6. `const`, `type`, other `macro_rules!`, `extern` blocks and the type-defining lunar macros
//!    ([`DEFINITIONS`]);
//! 7. `struct`, `enum`, `union`, `trait` and `impl`, with the impl-generating lunar macros
//!    ([`IMPLS`]); an `impl` of a type of the file comes after that type and before the next
//!    type;
//! 8. `static` and the lunar macros that define globals and parameters ([`GLOBALS`]);
//! 9. `fn`, including functions under an attribute front end (`#[lunar::hook]`,
//!    `#[lunar::export]`, `#[lunar::c_fn]`, `#[lunar::ioctl_handler]`,
//!    `#[lunar::trace_event]`);
//! 10. the lunar entry macros ([`ENTRIES`]), after every top-level `fn` of the file;
//! 11. the module type, the `type:` of a module macro of the feature: its definition, then its
//!     `impl`s;
//! 12. `#[cfg(test)] mod`.
//!
//! Any other macro invocation has no rank: it is never reported, and the items after it are
//! compared with the items before it. A macro is a lunar macro by the last segment of a path that
//! starts at `lunar` or `lunar_core`, or by its own name when the file imports it (or the module
//! its path starts at) from either, or names it bare under a glob import from `lunar` without a
//! `macro_rules!` of the same name. The runtime provider is not checked.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use crate::blocks;
use crate::lexer::Token;
use crate::lexer::{
    is_ident,
    joined,
    matching, //
};

/// The lunar macros that define a type, with rank 6.
pub const DEFINITIONS: &[&str] = &["__lunar_hook_enum", "import", "trace_system"];
/// The lunar macros that write an `impl`, with rank 7.
pub const IMPLS: &[&str] = &["impl_has_hr_timer"];

/// The lunar macros that define globals and parameters, with rank 8.
pub const GLOBALS: &[&str] = &[
    "params",
    "export_var",
    "global_lock",
    "oem_slot",
    "task_ext",
    "rq_ext",
    "signal_ext",
    "counters",
    "static_srcu",
    "percpu_spinlock",
    "percpu_rwlock",
    "atomic_notifier_head",
    "per_cpu",
    "static_key",
    "cpuhp",
    "sysctl",
];

/// The lunar entry macros, with rank 10.
pub const ENTRIES: &[&str] = &[
    "indirect_call",
    "miscdevice",
    "sysfs",
    "proc",
    "debugfs",
    "netlink",
    "chrdev_ops",
    "elevator_attrs",
    "of_device_table",
    "i2c_device_table",
    "input_handler",
];

/// The lunar module macros, with rank 5; `module` and `module_platform_driver` name the
/// module type.
pub const MODULES: &[&str] = &["module", "module_platform_driver", "module_version"];

/// The crates of the first `use` group.
const STANDARD: &[&str] = &["core", "alloc", "std"];
/// The path roots of the last `use` group, besides the items of the file.
const LOCAL: &[&str] = &["crate", "super", "self", "Self"];
/// The crates of the middle `use` group that a glob import of local items cannot shadow.
const CRATES: &[&str] = &["lunar", "lunar_core", "kernel"];

type Tokens = [Token];

/// What a top-level item is, as far as its rank goes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    /// `mod`; `test` with `#[cfg(test)]`; the macros an inline module invokes.
    Mod {
        name: String,
        test: bool,
        invokes: BTreeSet<String>,
    },
    /// `use` and `extern crate`, with the first segment of the path.
    Use {
        root: String,
    },
    /// Rank 6.
    Definition,
    /// `macro_rules!`, rank 6 unless a module needs it.
    MacroRules {
        name: String,
    },
    /// `struct`, `enum`, `union` and `trait`.
    Type {
        name: String,
    },
    /// `impl`, with the last segment of the type it is for.
    Impl {
        ty: Option<String>,
    },
    /// Rank 8.
    Static,
    Fn,
    /// A lunar entry macro.
    Entry,
    /// A lunar module macro, with the last segment of its `type:`.
    Module {
        ty: Option<String>,
    },
    /// A macro invocation before it is resolved: its path and the tokens of its group.
    Macro {
        path: Vec<String>,
        body: Vec<Token>,
    },
}

/// One top-level item.
#[derive(Debug, Clone)]
struct Item {
    line: usize,
    /// What a message calls it: `const SLOTS`, `impl Drop for Foo`, `lunar::module!`.
    label: String,
    /// The name it declares, for `use` paths into the items of the file.
    name: Option<String>,
    what: What,
}

/// The names that the `use` declarations of a file import from `lunar`, and the macros it
/// defines.
#[derive(Debug, Default)]
struct Imports {
    /// A name imported from `lunar` (or its alias) and the name it stands for.
    names: BTreeMap<String, String>,
    /// A glob import from `lunar`.
    glob: bool,
    /// The names of the file's own `macro_rules!`.
    local_macros: BTreeSet<String>,
    /// Every name a `use` imports (or its alias), with the first segment of its path.
    roots: BTreeMap<String, String>,
    /// The first segments of the paths of glob imports.
    globs: BTreeSet<String>,
}

fn token(tokens: &Tokens, i: usize) -> &str {
    tokens.get(i).map_or("", |t| t.0.as_str())
}

/// Whether the tokens of an attribute (inside `#[` and `]`) are a `cfg` whose condition cannot
/// hold outside test builds: `test`, `all(test, …)`, `not(any(not(test), …))` and the like.
pub(crate) fn is_cfg_test(attribute: &Tokens) -> bool {
    token(attribute, 0) == "cfg"
        && token(attribute, 1) == "("
        && cfg_outside_test(attribute, 2, 0).0 == Some(false)
}

/// The value of the cfg predicate that starts at `at` in a build that is not a test build, and
/// the index after the predicate. Names other than `test` and `key = "value"` pairs are unknown
/// (`None`), and `all`, `any` and `not` combine unknowns as three-valued logic does. A
/// predicate nested more than 32 deep is unknown.
fn cfg_outside_test(tokens: &Tokens, at: usize, depth: usize) -> (Option<bool>, usize) {
    let name = token(tokens, at);
    if token(tokens, at + 1) == "(" && matches!(name, "all" | "any" | "not") {
        if depth >= 32 {
            return (None, matching(tokens, at + 1) + 1);
        }
        let mut parts = Vec::new();
        let mut next = at + 2;
        while next < tokens.len() && token(tokens, next) != ")" {
            let (value, end) = cfg_outside_test(tokens, next, depth + 1);
            parts.push(value);
            next = if token(tokens, end) == "," {
                end + 1
            } else {
                end
            };
        }
        let value = match name {
            "all" if parts.contains(&Some(false)) => Some(false),
            "all" => parts.iter().all(|p| *p == Some(true)).then_some(true),
            "any" if parts.contains(&Some(true)) => Some(true),
            "any" => parts.iter().all(|p| *p == Some(false)).then_some(false),
            _ => match parts.as_slice() {
                [value] => value.map(|v| !v),
                _ => None,
            },
        };
        return (value, next + 1);
    }
    // `test`, another name, or `key = "value"`.
    let end = if token(tokens, at + 1) == "=" {
        at + 3
    } else {
        at + 1
    };
    ((name == "test" && end == at + 1).then_some(false), end)
}

/// The index after the item that starts at `from` and ends at a `;` or, when `block` is set, at
/// a brace group outside brackets: the body of a function, the fields of a struct. A brace
/// group that starts a const generic argument (`Foo<{ N }>`) is not the body. Returns the
/// index of the body's `{` too.
fn item_end(tokens: &Tokens, from: usize, block: bool) -> (Option<usize>, usize) {
    let (mut depth, mut angle) = (0usize, 0usize);
    let mut at = from;
    while at < tokens.len() {
        let previous = at.checked_sub(1).map_or("", |i| token(tokens, i));
        match token(tokens, at) {
            ";" if depth == 0 => return (None, at + 1),
            "<" if depth == 0 => angle += 1,
            ">" if depth == 0 && !matches!(previous, "-" | "=") => {
                angle = angle.saturating_sub(1);
            }
            "{" if depth == 0 && block && !(angle > 0 && matches!(previous, "<" | "," | "=")) => {
                return (Some(at), matching(tokens, at) + 1);
            }
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    (None, tokens.len())
}

/// The index after the macro group that opens at `open`, and its `;`.
fn group_end(tokens: &Tokens, open: usize) -> usize {
    let close = matching(tokens, open) + 1;
    if token(tokens, close) == ";" {
        close + 1
    } else {
        close
    }
}

/// The last identifier of the type at the start of `tokens`, skipping references, pointers,
/// lifetimes and `dyn`, before its generic arguments: `Foo` for `&'a mut path::Foo<T>`.
fn type_name(tokens: &Tokens) -> Option<String> {
    let mut at = 0;
    loop {
        match token(tokens, at) {
            "&" | "mut" | "dyn" | "*" | "const" => at += 1,
            "'" => at += 2,
            "::" => at += 1,
            _ => break,
        }
    }
    let mut name = None;
    while is_ident(token(tokens, at)) {
        name = Some(token(tokens, at).to_string());
        if token(tokens, at + 1) != "::" {
            break;
        }
        at += 2;
    }
    name
}

/// The trait and the type of the `impl` whose header (between `impl` and its body) is `header`.
fn impl_header(header: &Tokens) -> (Option<String>, Option<String>) {
    let mut at = 0;
    if token(header, 0) == "<" {
        let mut angle = 0usize;
        while at < header.len() {
            match token(header, at) {
                "<" => angle += 1,
                ">" if !matches!(token(header, at.wrapping_sub(1)), "-" | "=") => {
                    angle -= 1;
                    if angle == 0 {
                        at += 1;
                        break;
                    }
                }
                _ => {}
            }
            at += 1;
        }
    }
    if matches!(token(header, at), "!" | "const") {
        at += 1;
    }
    let rest = &header[at.min(header.len())..];
    let (mut depth, mut angle) = (0usize, 0usize);
    let mut split = None;
    let mut end = rest.len();
    for (i, (t, _)) in rest.iter().enumerate() {
        match t.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            "<" => angle += 1,
            ">" if !matches!(token(rest, i.wrapping_sub(1)), "-" | "=") => {
                angle = angle.saturating_sub(1);
            }
            "for" if depth == 0 && angle == 0 && token(rest, i + 1) != "<" && split.is_none() => {
                split = Some(i);
            }
            "where" if depth == 0 && angle == 0 => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    match split {
        Some(i) if i < end => (type_name(&rest[..i]), type_name(&rest[i + 1..end])),
        _ => (None, type_name(&rest[..end])),
    }
}

/// The path of a `use` declaration for messages, its groups shortened: `use lunar::sync::{…}`.
fn use_label(tokens: &Tokens) -> String {
    let mut label = String::from("use ");
    for (t, _) in tokens {
        match t.as_str() {
            "{" => {
                label.push_str("{…}");
                break;
            }
            ";" | "as" => break,
            _ => label.push_str(t),
        }
    }
    label
}

/// The first segment of the path of a `use` declaration (the tokens after `use`).
fn use_root(tokens: &Tokens) -> String {
    tokens
        .iter()
        .map(|t| t.0.as_str())
        .find(|t| is_ident(t))
        .unwrap_or_default()
        .to_string()
}

/// Adds what the `use` declaration `tokens` (after `use`, up to its `;`) imports.
fn add_imports(tokens: &Tokens, imports: &mut Imports) {
    let mut prefix: Vec<&str> = Vec::new();
    let mut groups: Vec<usize> = Vec::new();
    let mut leaf: Option<String> = None;
    let mut at = 0;
    while at < tokens.len() {
        let t = token(tokens, at);
        let root = prefix.first().copied();
        let lunar = matches!(root, Some("lunar" | "lunar_core"));
        match t {
            "{" => groups.push(prefix.len()),
            "}" => prefix.truncate(groups.pop().unwrap_or(0)),
            "," => prefix.truncate(groups.last().copied().unwrap_or(0)),
            "*" => {
                imports.glob |= lunar;
                imports.globs.extend(root.map(str::to_string));
            }
            "as" => {
                let alias = token(tokens, at + 1);
                if let Some(original) = leaf.take() {
                    let root = imports.roots.remove(&original);
                    let from_lunar = imports.names.remove(&original);
                    if alias != "_" {
                        imports
                            .roots
                            .extend(root.map(|root| (alias.to_string(), root)));
                        imports
                            .names
                            .extend(from_lunar.map(|name| (alias.to_string(), name)));
                    }
                }
                at += 1;
            }
            _ if is_ident(t) => {
                if token(tokens, at + 1) == "::" {
                    prefix.push(t);
                } else {
                    let name = if t == "self" {
                        prefix.last().copied().unwrap_or(t)
                    } else {
                        t
                    };
                    imports
                        .roots
                        .insert(name.to_string(), root.unwrap_or(t).to_string());
                    if lunar || t == "lunar" || t == "lunar_core" {
                        imports.names.insert(name.to_string(), name.to_string());
                    }
                    leaf = Some(name.to_string());
                }
            }
            _ => {}
        }
        at += 1;
    }
}

/// The last segment of the `type:` of a module macro's `body`.
fn module_type(body: &Tokens) -> Option<String> {
    let at = (0..body.len()).find(|&i| token(body, i) == "type" && token(body, i + 1) == ":")?;
    type_name(&body[at + 2..])
}

/// The names of the macros that `tokens` invoke by a bare name (`name!(…)`).
fn invoked(tokens: &Tokens) -> BTreeSet<String> {
    (0..tokens.len())
        .filter(|&i| {
            is_ident(token(tokens, i))
                && token(tokens, i) != "macro_rules"
                && token(tokens, i + 1) == "!"
                && matches!(token(tokens, i + 2), "(" | "[" | "{")
                && i.checked_sub(1).map(|p| token(tokens, p)) != Some("::")
        })
        .map(|i| tokens[i].0.clone())
        .collect()
}

/// The names of the macros that `tokens` define (`macro_rules! name`), at any depth.
fn defined(tokens: &Tokens) -> BTreeSet<String> {
    (0..tokens.len())
        .filter(|&i| token(tokens, i) == "macro_rules" && token(tokens, i + 1) == "!")
        .map(|i| token(tokens, i + 2).to_string())
        .collect()
}

/// The top-level items of the tokens of one source (`::` joined), and what it imports from
/// `lunar`. Inner attributes and stray semicolons are skipped.
fn parse(tokens: &Tokens) -> (Vec<Item>, Imports) {
    let mut items = Vec::new();
    let mut imports = Imports::default();
    let mut i = 0;
    while i < tokens.len() {
        if token(tokens, i) == "#" && token(tokens, i + 1) == "!" && token(tokens, i + 2) == "[" {
            i = matching(tokens, i + 2) + 1;
            continue;
        }
        if token(tokens, i) == ";" {
            i += 1;
            continue;
        }
        let mut test = false;
        while token(tokens, i) == "#" && token(tokens, i + 1) == "[" {
            let close = matching(tokens, i + 1);
            test |= is_cfg_test(&tokens[i + 2..close.min(tokens.len())]);
            i = close + 1;
        }
        let Some(&(_, line)) = tokens.get(i) else {
            break;
        };
        let start = i;
        if token(tokens, i) == "pub" {
            i += 1;
            if token(tokens, i) == "(" {
                i = matching(tokens, i) + 1;
            }
        }
        let mut k = i;
        loop {
            match token(tokens, k) {
                "unsafe" | "async" | "default" | "safe" | "auto" => k += 1,
                "const" if matches!(token(tokens, k + 1), "fn" | "unsafe" | "async" | "extern") => {
                    k += 1;
                }
                "extern" if token(tokens, k + 1) != "crate" => {
                    let after = if token(tokens, k + 1).starts_with('"') {
                        k + 2
                    } else {
                        k + 1
                    };
                    if token(tokens, after) == "{" {
                        break;
                    }
                    k = after;
                }
                _ => break,
            }
        }
        let keyword = token(tokens, k);
        let next = token(tokens, k + 1).to_string();
        let mut name = Some(next.clone());
        let (what, label, end) = match keyword {
            "use" => {
                let (_, end) = item_end(tokens, k + 1, false);
                let tree = &tokens[k + 1..end.min(tokens.len())];
                add_imports(tree, &mut imports);
                name = None;
                (
                    What::Use {
                        root: use_root(tree),
                    },
                    use_label(tree),
                    end,
                )
            }
            "extern" if next == "crate" => {
                let crate_name = token(tokens, k + 2).to_string();
                let (_, end) = item_end(tokens, k, false);
                name = None;
                (
                    What::Use {
                        root: crate_name.clone(),
                    },
                    format!("extern crate {crate_name}"),
                    end,
                )
            }
            "extern" => {
                let (_, end) = item_end(tokens, k, true);
                name = None;
                (What::Definition, "extern block".to_string(), end)
            }
            "mod" => {
                let (body, end) = item_end(tokens, k + 1, true);
                let label = if test {
                    format!("#[cfg(test)] mod {next}")
                } else {
                    format!("mod {next}")
                };
                let invokes = body.map_or_else(BTreeSet::new, |open| {
                    invoked(&tokens[open..end.min(tokens.len())])
                });
                (
                    What::Mod {
                        name: next,
                        test,
                        invokes,
                    },
                    label,
                    end,
                )
            }
            "const" | "type" => {
                let (_, end) = item_end(tokens, k + 1, false);
                (What::Definition, format!("{keyword} {next}"), end)
            }
            "static" => {
                let ident = if next == "mut" {
                    token(tokens, k + 2).to_string()
                } else {
                    next
                };
                let (_, end) = item_end(tokens, k + 1, false);
                name = Some(ident.clone());
                (What::Static, format!("static {ident}"), end)
            }
            "struct" | "enum" | "union" | "trait" => {
                let (_, end) = item_end(tokens, k + 1, true);
                (
                    What::Type { name: next.clone() },
                    format!("{keyword} {next}"),
                    end,
                )
            }
            "impl" => {
                let (body, end) = item_end(tokens, k + 1, true);
                let header = &tokens[k + 1..body.unwrap_or(end).min(tokens.len())];
                let (trait_name, ty) = impl_header(header);
                let shown = ty.clone().unwrap_or_else(|| "…".to_string());
                let label = match trait_name {
                    Some(trait_name) => format!("impl {trait_name} for {shown}"),
                    None => format!("impl {shown}"),
                };
                name = None;
                (What::Impl { ty }, label, end)
            }
            "fn" => {
                let (_, end) = item_end(tokens, k + 1, true);
                (What::Fn, format!("fn {next}"), end)
            }
            "macro_rules" if next == "!" => {
                let macro_name = token(tokens, k + 2).to_string();
                let end = if matches!(token(tokens, k + 3), "{" | "(" | "[") {
                    group_end(tokens, k + 3)
                } else {
                    item_end(tokens, k + 2, true).1
                };
                imports.local_macros.insert(macro_name.clone());
                name = Some(macro_name.clone());
                let label = format!("macro_rules! {macro_name}");
                (What::MacroRules { name: macro_name }, label, end)
            }
            _ => {
                // A macro invocation: a path, `!` and a group.
                let mut at = start;
                if token(tokens, at) == "::" {
                    at += 1;
                }
                let mut path = Vec::new();
                while is_ident(token(tokens, at)) {
                    path.push(token(tokens, at).to_string());
                    at += 1;
                    if token(tokens, at) != "::" {
                        break;
                    }
                    at += 1;
                }
                name = None;
                if !path.is_empty()
                    && token(tokens, at) == "!"
                    && matches!(token(tokens, at + 1), "{" | "(" | "[")
                {
                    let open = at + 1;
                    let close = matching(tokens, open).min(tokens.len());
                    let body = tokens[open + 1..close].to_vec();
                    let label = format!("{}!", path.join("::"));
                    (What::Macro { path, body }, label, group_end(tokens, open))
                } else {
                    // Not an item this check knows: skip it without a rank.
                    i = item_end(tokens, start, true).1.max(start + 1);
                    continue;
                }
            }
        };
        items.push(Item {
            line,
            label,
            name,
            what,
        });
        i = end.max(start + 1);
    }
    (items, imports)
}

/// The rank of a lunar macro named `name`, by what it is; `None` for a neutral macro.
fn macro_what(name: &str, body: &Tokens) -> Option<What> {
    if DEFINITIONS.contains(&name) {
        Some(What::Definition)
    } else if IMPLS.contains(&name) {
        let mut types = blocks::items(body)
            .filter(|item| item.body.is_some())
            .map(|item| {
                item.value
                    .and_then(type_name)
                    .unwrap_or_else(|| item.name.to_string())
            });
        let ty = types.next().filter(|first| types.all(|ty| ty == *first));
        Some(What::Impl { ty })
    } else if GLOBALS.contains(&name) {
        Some(What::Static)
    } else if ENTRIES.contains(&name) {
        Some(What::Entry)
    } else if name == "module_version" {
        blocks::items(body)
            .filter_map(|item| blocks::field(item.body?, "version"))
            .find_map(blocks::string)
            .map(|_| What::Module { ty: None })
    } else if MODULES.contains(&name) {
        Some(What::Module {
            ty: module_type(body),
        })
    } else {
        None
    }
}

/// Every lunar macro this check ranks.
fn known(name: &str) -> bool {
    [DEFINITIONS, IMPLS, GLOBALS, ENTRIES, MODULES]
        .iter()
        .any(|list| list.contains(&name))
}

/// The items of one source with their macros resolved: a lunar macro gets its rank, any other
/// macro is dropped.
fn resolve(items: Vec<Item>, imports: &Imports) -> Vec<Item> {
    items
        .into_iter()
        .filter_map(|mut item| {
            let What::Macro { path, body } = &item.what else {
                return Some(item);
            };
            let first = path.first()?;
            let last = path.last()?;
            let name = if (first == "lunar" || first == "lunar_core") && path.len() > 1 {
                last.as_str()
            } else if let Some(original) = imports.names.get(first) {
                if path.len() == 1 {
                    original.as_str()
                } else {
                    last.as_str()
                }
            } else if path.len() == 1
                && imports.glob
                && known(first)
                && !imports.local_macros.contains(first)
            {
                first.as_str()
            } else {
                return None;
            };
            item.what = macro_what(name, body)?;
            Some(item)
        })
        .collect()
}

/// The out-of-order items of `texts`, the Rust sources of one feature (path relative to the
/// feature, text): the path, the line of the item and what to move.
pub fn findings(texts: &[(String, String)]) -> Vec<(String, usize, String)> {
    let tokens: Vec<Vec<Token>> = texts.iter().map(|(_, text)| joined(text)).collect();
    let files: Vec<(&String, Vec<Item>, Imports)> = texts
        .iter()
        .zip(&tokens)
        .map(|((relative, _), tokens)| {
            let (items, imports) = parse(tokens);
            (relative, resolve(items, &imports), imports)
        })
        .collect();
    // The macros that a source invokes without defining them: a module of the feature gets
    // them from a file that declares it after their definition.
    let borrowed: Vec<BTreeSet<String>> = tokens
        .iter()
        .map(|tokens| {
            let own = defined(tokens);
            invoked(tokens)
                .into_iter()
                .filter(|m| !own.contains(m))
                .collect()
        })
        .collect();
    // The module type of each module macro, with the source that defines it when that is the
    // source of the macro: then a type of that name in another source is an ordinary type.
    // `None`: a module macro names the type without defining it, so any source may.
    let mut module_types: BTreeMap<String, Option<BTreeSet<usize>>> = BTreeMap::new();
    for (index, (_, items, _)) in files.iter().enumerate() {
        for item in items {
            if let What::Module { ty: Some(ty) } = &item.what {
                let here = items
                    .iter()
                    .any(|i| matches!(&i.what, What::Type { name } if name == ty));
                let sources = module_types
                    .entry(ty.clone())
                    .or_insert_with(|| Some(BTreeSet::new()));
                match sources {
                    Some(set) if here => {
                        set.insert(index);
                    }
                    _ => *sources = None,
                }
            }
        }
    }
    let all_module_types: BTreeSet<String> = module_types.keys().cloned().collect();
    let mut found = Vec::new();
    for (index, (relative, items, imports)) in files.iter().enumerate() {
        let module_types: BTreeSet<String> = module_types
            .iter()
            .filter(|(_, sources)| sources.as_ref().is_none_or(|set| set.contains(&index)))
            .map(|(name, _)| name.clone())
            .collect();
        let shared: BTreeSet<&str> = borrowed
            .iter()
            .enumerate()
            .filter(|&(other, _)| other != index)
            .flat_map(|(_, names)| names.iter().map(String::as_str))
            .collect();
        for (line, message) in order(items, imports, &module_types, &all_module_types, &shared) {
            found.push(((*relative).clone(), line, message));
        }
    }
    found
}

/// The group of a `use` whose path starts at `root` within rank 2: 0 for `core`, `alloc` and
/// `std`, 2 for `crate`, `super`, `self` and the items of the file (`names`), 1 for `lunar` and
/// the other crates. A name that another `use` of the file imports takes the group of that
/// `use` (`use super::env; use env::Stats;`); any other name that is not `lunar` or `kernel`
/// comes from a glob import of the file's own items when there is one (`use super::*;`).
fn use_group(root: &str, names: &BTreeSet<&str>, imports: &Imports) -> usize {
    let mut root = root;
    for _ in 0..8 {
        if STANDARD.contains(&root) {
            return 0;
        }
        if LOCAL.contains(&root) || names.contains(root) {
            return 2;
        }
        match imports.roots.get(root) {
            Some(next) if next != root => root = next,
            _ => break,
        }
    }
    let local_glob = imports
        .globs
        .iter()
        .any(|g| LOCAL.contains(&g.as_str()) || names.contains(g.as_str()));
    if local_glob && !CRATES.contains(&root) {
        2
    } else {
        1
    }
}

/// The sort key of an item: rank, then the order within the rank.
type Key = (u8, usize, u8);

/// The findings of the items of one source, with the module types of the feature.
fn order(
    items: &[Item],
    imports: &Imports,
    module_types: &BTreeSet<String>,
    all_module_types: &BTreeSet<String>,
    shared: &BTreeSet<&str>,
) -> Vec<(usize, String)> {
    let names: BTreeSet<&str> = items.iter().filter_map(|i| i.name.as_deref()).collect();
    let defined: BTreeSet<&str> = items
        .iter()
        .filter_map(|i| match &i.what {
            What::Type { name } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    // The type definitions of rank 7, numbered from 1 in file order: by name, each definition
    // (one per `cfg`) with its number and index.
    let mut types: BTreeMap<&str, Vec<(usize, usize)>> = BTreeMap::new();
    let mut numbers: Vec<usize> = vec![0; items.len()];
    let mut count = 0;
    for (index, item) in items.iter().enumerate() {
        let name = match &item.what {
            What::Type { name } if !module_types.contains(name) => Some(name),
            _ => None,
        };
        if let Some(name) = name {
            count += 1;
            numbers[index] = count;
            types.entry(name).or_default().push((count, index));
        }
    }
    let has_mods = items
        .iter()
        .any(|item| matches!(item.what, What::Mod { .. }));
    let needed_by_mods = |name: &str| {
        has_mods
            && (shared.contains(name)
                || items.iter().any(|item| {
                    matches!(&item.what, What::Mod { invokes, .. } if invokes.contains(name))
                }))
    };
    let mut keys: Vec<Key> = Vec::new();
    // `follows[i]`: the items that item `i` has to come after, besides its rank.
    let mut follows: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    let mut current = 0;
    for (index, item) in items.iter().enumerate() {
        // An impl of the module type: of this source's module type, or of a module type
        // defined elsewhere when this source defines no type of that name (`impl super::M`).
        let module_type = |ty: &Option<String>| {
            ty.as_ref().is_some_and(|t| {
                module_types.contains(t)
                    || (all_module_types.contains(t) && !defined.contains(t.as_str()))
            })
        };
        let key = match &item.what {
            What::Use { root } => (2, use_group(root, &names, imports), 0),
            // A macro is visible only after its definition: one that a module of the file
            // invokes comes before the modules.
            What::MacroRules { name } if needed_by_mods(name) => (3, 0, 0),
            What::Mod { test: true, .. } => (12, 0, 0),
            What::Mod { name, .. } => (4, usize::from(name != "ffi"), 0),
            What::Module { .. } => (5, 0, 0),
            What::MacroRules { .. } | What::Definition => (6, 0, 0),
            What::Type { name } if module_types.contains(name) => (11, 0, 0),
            What::Type { .. } => {
                current = numbers[index];
                (7, current, 0)
            }
            What::Impl { ty } if module_type(ty) => (11, 1, 0),
            What::Impl { ty } => {
                let definitions = ty.as_deref().and_then(|t| types.get(t));
                let last_before =
                    definitions.and_then(|defs| defs.iter().rev().find(|&&(_, at)| at < index));
                match (last_before, definitions) {
                    (Some(&(number, _)), _) => (7, number, 1),
                    (None, Some(defs)) => {
                        // The type comes later: it must move in front of this impl.
                        follows[index].push(defs[0].1);
                        (7, current, 1)
                    }
                    (None, None) => (7, current, 1),
                }
            }
            What::Static => (8, 0, 0),
            What::Fn => (9, 0, 0),
            What::Entry => (10, 0, 0),
            What::Macro { .. } => unreachable!("resolved"),
        };
        keys.push(key);
    }
    let mut found = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let before = (0..index)
            .find(|&earlier| keys[earlier] > keys[index] || follows[earlier].contains(&index));
        if let Some(earlier) = before {
            found.push((
                item.line,
                format!(
                    "{} must come before {} (line {})",
                    item.label, items[earlier].label, items[earlier].line
                ),
            ));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The messages for one source, `main.rs`, each with its line.
    fn found(source: &str) -> Vec<String> {
        found_in(&[("main.rs", source)])
    }

    fn found_in(files: &[(&str, &str)]) -> Vec<String> {
        let texts: Vec<(String, String)> = files
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect();
        findings(&texts)
            .into_iter()
            .map(|(file, line, message)| format!("{file}:{line}: {message}"))
            .collect()
    }

    /// Every rank in order, with neutral macros between them.
    const ORDERED: &str = r#"
#![deny(unsafe_code)]
use core::sync::atomic::AtomicU32;
extern crate alloc;
use kernel::x;
use lunar::prelude::*;
use lunar_core::stats;
use crate::a::A;
use super::y;
use ffi::Raw;
macro_rules! shared { () => {} }
mod ffi;
mod a;
mod trace;
mod b { fn x() { shared!(); } }
lunar::module! { type: M, name: "m", authors: ["a"], description: "d", license: "GPL" }
lunar::module_version! { m { version: c"1.0" } }
local!();
const C: u32 = 1;
type T = u32;
macro_rules! local { () => {} }
extern "C" { fn ext(); }
lunar::__lunar_hook_enum! { unsafe; pub struct Mode: u32, c_name: "m", encoding: "1m"; }
lunar::import! { fn imported(); }
lunar::trace_system! { name: example }
struct A;
impl A {}
impl Drop for A { fn drop(&mut self) {} }
impl Foreign for u32 {}
enum B { X }
impl B { const N: u32 = 0; }
lunar::impl_has_hr_timer! { B {} }
trait Tr {}
static S: AtomicU32 = AtomicU32::new(0);
lunar::params! { P: u32 {} }
lunar_core::counters! { COUNTERS { a } }
lunar_core::task_ext! { struct Ext { x: u32 } }
lunar::branch!(any);
fn handler() {}
pub(crate) unsafe extern "C" fn g() {}
#[trace_event]
fn event() {}
#[lunar::hook(android_vh_x)]
fn on_x(data: &D) {}
#[lunar::export(gpl)]
fn x_level() -> i32 { 0 }
lunar::indirect_call! { R { glue: true } }
struct M;
impl lunar::Module for M {}
impl Drop for M { fn drop(&mut self) {} }
#[cfg(test)]
mod tests {}
"#;

    #[test]
    fn items_in_order_pass_with_neutral_macros_anywhere() {
        assert_eq!(found(ORDERED), Vec::<String>::new());
    }

    #[test]
    fn an_item_names_the_first_earlier_item_it_must_precede() {
        assert_eq!(
            found("fn f() {}\nlunar::module! { type: M }\nstatic S: u32 = 0;\nconst C: u32 = 0;\n"),
            [
                "main.rs:2: lunar::module! must come before fn f (line 1)",
                "main.rs:3: static S must come before fn f (line 1)",
                "main.rs:4: const C must come before fn f (line 1)",
            ]
        );
    }

    #[test]
    fn uses_come_before_modules_and_ffi_is_the_first_module() {
        assert_eq!(
            found("mod a;\nuse core::ptr;\n"),
            ["main.rs:2: use core::ptr must come before mod a (line 1)"]
        );
        assert_eq!(
            found("mod a;\npub(crate) mod ffi;\n"),
            ["main.rs:2: mod ffi must come before mod a (line 1)"]
        );
        assert!(found("mod ffi;\nmod trace;\nmod a;\n").is_empty());
        assert!(found("mod ffi;\nmod a;\nmod trace;\n").is_empty());
    }

    #[test]
    fn uses_go_from_the_standard_crates_to_other_crates_to_local_paths() {
        assert_eq!(
            found("use crate::a;\nuse lunar::b::{c, d};\nuse ::core::e;\n"),
            [
                "main.rs:2: use lunar::b::{…} must come before use crate::a (line 1)",
                "main.rs:3: use ::core::e must come before use crate::a (line 1)",
            ]
        );
        assert_eq!(
            found("use lunar::a;\nextern crate alloc;\n"),
            ["main.rs:2: extern crate alloc must come before use lunar::a (line 1)"]
        );
        // A module of the file is local, and so is a name that a local `use` imports.
        assert_eq!(
            found("use ffi::x;\nuse kernel::y;\nmod ffi;\n"),
            ["main.rs:2: use kernel::y must come before use ffi::x (line 1)"]
        );
        assert_eq!(
            found("use super::{env, generated as c};\nuse env::Stats;\nuse c::X;\nuse crate::z;\n"),
            Vec::<String>::new()
        );
        // Under a glob import of local items an unknown root is local; lunar is not.
        assert_eq!(
            found("use super::*;\nuse governor::x;\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            found("use super::*;\nuse lunar::x;\n"),
            ["main.rs:2: use lunar::x must come before use super::* (line 1)"]
        );
        assert_eq!(
            found("use governor::x;\nuse lunar::y;\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn definitions_come_before_types() {
        assert_eq!(
            found(
                "struct S;\nconst C: u8 = 0;\ntype T = u8;\nmacro_rules! m { () => {} }\nunsafe extern \"C\" { fn g(); }\nlunar::__lunar_hook_enum! { unsafe; struct E: u32, c_name: \"e\", encoding: \"1e\"; }\n"
            ),
            [
                "main.rs:2: const C must come before struct S (line 1)",
                "main.rs:3: type T must come before struct S (line 1)",
                "main.rs:4: macro_rules! m must come before struct S (line 1)",
                "main.rs:5: extern block must come before struct S (line 1)",
                "main.rs:6: lunar::__lunar_hook_enum! must come before struct S (line 1)",
            ]
        );
    }

    #[test]
    fn imports_and_trace_systems_rank_with_definitions() {
        assert!(found("const C: u8 = 0;\nlunar::import! { fn imported(); }\nlunar::trace_system! { name: example }\nconst D: u8 = 0;\nstruct S;\n").is_empty());
        assert_eq!(
            found(
                "struct S;\nlunar::import! { fn imported(); }\nlunar::trace_system! { name: example }\n"
            ),
            [
                "main.rs:2: lunar::import! must come before struct S (line 1)",
                "main.rs:3: lunar::trace_system! must come before struct S (line 1)",
            ]
        );
    }

    #[test]
    fn an_impl_follows_its_type_before_the_next_type() {
        assert_eq!(
            found("struct A;\nstruct B;\nimpl Clone for A {}\n"),
            ["main.rs:3: impl Clone for A must come before struct B (line 2)"]
        );
        assert_eq!(
            found("impl<T> A<T> {}\nstruct B;\nstruct A<T>(T);\n"),
            ["main.rs:3: struct A must come before impl A (line 1)"]
        );
        // An impl of a type of another file or crate may stand anywhere among the types, and so
        // may the impl a lunar macro writes.
        assert_eq!(
            found(
                "impl Foreign for u32 {}\nstruct A;\nimpl Other for &'static str {}\nstruct B<T>(T);\nimpl<T> B<T> {}\nlunar::impl_has_hr_timer! { B: B<T> { generics: [T], field: t } }\n"
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            found("struct A;\nstruct B;\nlunar::impl_has_hr_timer! { A { field: t } }\n"),
            ["main.rs:3: lunar::impl_has_hr_timer! must come before struct B (line 2)"]
        );
    }

    #[test]
    fn types_come_before_statics_and_globals() {
        assert_eq!(
            found(
                "use lunar_core::stats;\nstatic S: u8 = 0;\nenum E { A }\ntrait T {}\nfn f() {}\nlunar::params! { P: u32 {} }\nlunar_core::counters! { C { a } }\nlunar::sync::global_lock!(L);\n"
            ),
            [
                "main.rs:3: enum E must come before static S (line 2)",
                "main.rs:4: trait T must come before static S (line 2)",
                "main.rs:6: lunar::params! must come before fn f (line 5)",
                "main.rs:7: lunar_core::counters! must come before fn f (line 5)",
                "main.rs:8: lunar::sync::global_lock! must come before fn f (line 5)",
            ]
        );
    }

    #[test]
    fn glue_storage_macros_are_globals_and_c_fn_an_entry() {
        assert_eq!(
            found(
                "fn f() {}\nlunar::static_srcu!(r);\nlunar::percpu_spinlock!(l);\nlunar::percpu_rwlock!(w);\nlunar::atomic_notifier_head!(n: u32);\nlunar::params! { P: i32 { prefix: m, perm: root_read } }\n"
            ),
            [
                "main.rs:2: lunar::static_srcu! must come before fn f (line 1)",
                "main.rs:3: lunar::percpu_spinlock! must come before fn f (line 1)",
                "main.rs:4: lunar::percpu_rwlock! must come before fn f (line 1)",
                "main.rs:5: lunar::atomic_notifier_head! must come before fn f (line 1)",
                "main.rs:6: lunar::params! must come before fn f (line 1)",
            ]
        );
        assert_eq!(
            found("lunar::indirect_call! { R { glue: true } }\nfn timer_rust() {}\n"),
            ["main.rs:2: fn timer_rust must come before lunar::indirect_call! (line 1)"]
        );
    }

    #[test]
    fn statics_come_before_functions_and_entry_macros() {
        assert_eq!(
            found("fn f() {}\nstatic S: u8 = 0;\n"),
            ["main.rs:2: static S must come before fn f (line 1)"]
        );
        assert_eq!(
            found("lunar::sysfs! { Attrs { status { show: show_x } } }\nstatic mut S: u8 = 0;\n"),
            ["main.rs:2: static S must come before lunar::sysfs! (line 1)"]
        );
    }

    #[test]
    fn per_cpu_and_static_key_are_globals() {
        assert_eq!(
            found(
                "struct S;\nlunar::per_cpu! { HITS { type: u64 } }\nlunar::static_key! { FAST { default: true } }\nstatic X: u8 = 0;\nfn f() {}\n"
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            found(
                "fn f() {}\nlunar::per_cpu! { HITS { type: u64 } }\nlunar::static_key! { FAST { default: false } }\n"
            ),
            [
                "main.rs:2: lunar::per_cpu! must come before fn f (line 1)",
                "main.rs:3: lunar::static_key! must come before fn f (line 1)",
            ]
        );
        assert_eq!(
            found("lunar::per_cpu! { HITS { type: u64 } }\nstruct S;\n"),
            ["main.rs:2: struct S must come before lunar::per_cpu! (line 1)"]
        );
    }

    #[test]
    fn entry_macros_follow_all_functions() {
        assert_eq!(
            found("lunar::miscdevice! { D { name: x, ioctl: handler } }\nfn handler() {}\n"),
            ["main.rs:2: fn handler must come before lunar::miscdevice! (line 1)"]
        );
        assert_eq!(
            found(
                "lunar::miscdevice! { D { name: x, ioctl: other::handler } }\nconst fn helper() {}\n"
            ),
            ["main.rs:2: fn helper must come before lunar::miscdevice! (line 1)"]
        );
        // An attributed function is a function.
        assert_eq!(
            found(
                "lunar::miscdevice! { D { name: x, ioctl: h } }\n#[lunar::ioctl_handler]\nfn h(arg: UserArg) -> i32 { 0 }\n"
            ),
            ["main.rs:3: fn h must come before lunar::miscdevice! (line 1)"]
        );
        assert_eq!(
            found("#[lunar::hook(android_vh_x)]\nfn on_x(data: &D) {}\nstatic S: u8 = 0;\n"),
            ["main.rs:3: static S must come before fn on_x (line 2)"]
        );
    }

    #[test]
    fn trace_events_rank_with_functions() {
        assert_eq!(
            found(
                "lunar::miscdevice! { D { name: x, ioctl: h } }\n#[trace_event]\nfn bare() {}\n#[lunar::trace_event]\nfn qualified() {}\n"
            ),
            [
                "main.rs:3: fn bare must come before lunar::miscdevice! (line 1)",
                "main.rs:5: fn qualified must come before lunar::miscdevice! (line 1)",
            ]
        );
    }

    #[test]
    fn the_module_type_follows_entries_and_its_impls_follow_its_definition() {
        let module = "lunar::module! { type: M, name: \"m\", license: \"GPL\" }\n";
        assert_eq!(
            found(&format!(
                "{module}impl Module for M {{}}\nfn f() {{}}\nstruct M;\nlunar::miscdevice! {{ D {{ name: x, ioctl: f }} }}\n"
            )),
            [
                "main.rs:3: fn f must come before impl Module for M (line 2)",
                "main.rs:4: struct M must come before impl Module for M (line 2)",
                "main.rs:5: lunar::miscdevice! must come before impl Module for M (line 2)",
            ]
        );
        assert_eq!(
            found(&format!(
                "{module}struct M;\nlunar::miscdevice! {{ D {{ name: x, ioctl: f }} }}\n"
            )),
            ["main.rs:3: lunar::miscdevice! must come before struct M (line 2)"]
        );
        // The module type of a module macro in another source of the feature.
        assert_eq!(
            found_in(&[
                ("main.rs", &format!("mod ffi;\n{module}")),
                ("ffi/mod.rs", "struct M;\nfn f() {}\n"),
            ]),
            ["ffi/mod.rs:2: fn f must come before struct M (line 1)"]
        );
        // Without a module macro it is a type like any other.
        assert_eq!(
            found("fn f() {}\nstruct M;\n"),
            ["main.rs:2: struct M must come before fn f (line 1)"]
        );
    }

    #[test]
    fn a_type_named_like_the_module_type_in_another_source_is_ordinary() {
        assert_eq!(
            found_in(&[
                (
                    "main.rs",
                    "mod helpers;\nlunar::module! { type: M, name: \"m\", license: \"GPL\" }\nstruct M;\n",
                ),
                ("helpers.rs", "struct M;\nfn f() {}\n"),
            ]),
            Vec::<String>::new()
        );
        // An impl of the module type in another source keeps the module type's rank there.
        assert_eq!(
            found_in(&[
                (
                    "main.rs",
                    "mod ops;\nlunar::module! { type: M, name: \"m\", license: \"GPL\" }\nstruct M;\n",
                ),
                ("ops.rs", "fn helper() {}\nimpl super::M {}\n"),
            ]),
            Vec::<String>::new()
        );
        // Two modules of one feature with the same module type name, each defining it.
        let module =
            "lunar::module! { type: M, name: \"m\", license: \"GPL\" }\nstruct M;\nfn f() {}\n";
        assert_eq!(
            found_in(&[("a/main.rs", module), ("b/main.rs", module)]),
            [
                "a/main.rs:3: fn f must come before struct M (line 2)",
                "b/main.rs:3: fn f must come before struct M (line 2)",
            ]
        );
    }

    #[test]
    fn module_macros_come_before_definitions_and_after_modules() {
        assert_eq!(
            found(
                "const C: u8 = 0;\nlunar::module! { type: M }\nmod a;\n#[cfg(test)]\nmod tests {}\nlunar::module_platform_driver! { type: D }\nlunar::module_version! { m { version: c\"1.0\" } }\n"
            ),
            [
                "main.rs:2: lunar::module! must come before const C (line 1)",
                "main.rs:3: mod a must come before const C (line 1)",
                "main.rs:6: lunar::module_platform_driver! must come before const C (line 1)",
                "main.rs:7: lunar::module_version! must come before const C (line 1)",
            ]
        );
    }

    #[test]
    fn only_a_cfg_that_implies_test_makes_a_test_module() {
        // A module that also builds without `test` is an ordinary module.
        assert_eq!(
            found("#[cfg(any(test, CONFIG_X))]\nmod helpers;\nfn f() {}\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            found("#[cfg(all(test, not(CONFIG_X)))]\nmod tests {}\nfn f() {}\n"),
            ["main.rs:3: fn f must come before #[cfg(test)] mod tests (line 2)"]
        );
        assert_eq!(
            found("#[cfg(any(test, all(test, CONFIG_X)))]\nmod tests {}\nfn f() {}\n"),
            ["main.rs:3: fn f must come before #[cfg(test)] mod tests (line 2)"]
        );
        assert_eq!(
            found("#[cfg(not(any(not(test), CONFIG_X)))]\nmod tests {}\nfn f() {}\n"),
            ["main.rs:3: fn f must come before #[cfg(test)] mod tests (line 2)"]
        );
        let deep = format!(
            "#[cfg({}test{})]\nmod m {{}}\nfn f() {{}}\n",
            "all(".repeat(200),
            ")".repeat(200)
        );
        assert_eq!(found(&deep), Vec::<String>::new());
    }

    #[test]
    fn other_macros_have_no_rank() {
        assert_eq!(
            found(
                "fn f() {}\nlocal!();\nlunar::branch!(any);\ninclude!(\"x.rs\");\nkernel::module! { type: M }\nlunar::unknown! {}\nstatic S: u8 = 0;\n"
            ),
            ["main.rs:7: static S must come before fn f (line 1)"]
        );
    }

    #[test]
    fn a_lunar_macro_is_known_by_its_path_or_its_import() {
        // Imported by name or through the module its path starts at.
        assert_eq!(
            found("use lunar::params as mp;\nfn f() {}\nmp! { P: u32 {} }\n"),
            ["main.rs:3: mp! must come before fn f (line 2)"]
        );
        // Under a glob import from lunar, unless the file defines a macro of that name.
        assert_eq!(
            found("use lunar::prelude::*;\nfn f() {}\nlunar::module! { type: M }\n"),
            ["main.rs:3: lunar::module! must come before fn f (line 2)"]
        );
        assert_eq!(
            found("use lunar::prelude::*;\nfn f() {}\nmodule! { type: M }\n"),
            ["main.rs:3: module! must come before fn f (line 2)"]
        );
        assert_eq!(
            found(
                "use lunar::prelude::*;\nmacro_rules! module { () => {} }\nmodule!();\nfn f() {}\n"
            ),
            Vec::<String>::new()
        );
        // Without an import it is another crate's or the file's own.
        assert_eq!(
            found("fn f() {}\nparams! { P: u32 {} }\nstats::counters! { C { a } }\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_macro_that_a_module_invokes_comes_before_the_modules() {
        let parent = "use core::ptr;\nmod ffi;\nmod a;\nmacro_rules! m { () => {} }\n";
        assert_eq!(
            found_in(&[("main.rs", parent), ("a.rs", "m!();\n")]),
            ["main.rs:4: macro_rules! m must come before mod ffi (line 2)"]
        );
        assert_eq!(
            found("mod a { fn f() { m!(); } }\nmacro_rules! m { () => {} }\n"),
            ["main.rs:2: macro_rules! m must come before mod a (line 1)"]
        );
        assert_eq!(
            found("macro_rules! m { () => {} }\nuse core::ptr;\nmod a { m!(); }\n"),
            ["main.rs:2: use core::ptr must come before macro_rules! m (line 1)"]
        );
        // Not when no module invokes it, or the other source defines its own.
        assert_eq!(found(parent), Vec::<String>::new());
        assert_eq!(
            found_in(&[
                ("main.rs", parent),
                ("a.rs", "macro_rules! m { () => {} }\nm!();\n")
            ]),
            Vec::<String>::new()
        );
    }
}
