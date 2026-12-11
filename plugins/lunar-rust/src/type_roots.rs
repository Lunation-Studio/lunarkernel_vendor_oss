// SPDX-License-Identifier: GPL-2.0

//! The roots of a feature's kernel types: the names its Rust sources use in type
//! positions without a path into `lunar::bindings`.
//!
//! This is a token scan, not a Rust parser. It reads every `.rs` file of the feature
//! with comments and literals blanked and applies the rules below.
//!
//! - `bindings` and every name that a `use` binds to `lunar::bindings` are the paths of
//!   the lunar crate; a name imported from below them is the lunar crate's in its file,
//!   and so is a bare name that `lunar::bindings` defines in a file that imports it with
//!   a glob and does not include the bindgen output.
//! - Any other name is a type use where a type stands: after `:`, `->`, `as`, `<`, `*mut`
//!   or `*const`, after `&`/`&mut` in a type, as a generic argument, before `>`, as the
//!   first argument of `offset_of!`, `size_of!` or `align_of!`, as the last segment of a
//!   path that is not called, or as the leaf of a `use` of the feature's own modules.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};
use std::path::Path;

use crate::blank::blank_rust;
use crate::facts::{
    self,
    GlobUses,
    KernelTypeRoots,
    OutputUses,
    PathRoot, //
};
use crate::unit::Unit;
use crate::unsafe_source::{
    bindings_includes,
    is_generated_binding, //
};

/// The first segments of paths that do not lead into the feature.
const EXTERNAL: &[&str] = &[
    "lunar",
    "lunar_core",
    "core",
    "alloc",
    "kernel",
    "macros",
    "pin_init",
    "std",
];

/// Keywords that stand in types and Rust's primitive types: never a C type of the
/// feature (bindgen renames a C name that is one).
const NOT_TYPES: &[&str] = &[
    "mut", "const", "dyn", "impl", "crate", "super", "self", "Self", "bool", "char", "str", "u8",
    "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64",
];

/// The name the include of the bindgen output is rewritten to before the scan, so that
/// it survives the blanking of string literals.
pub const INCLUDE_MARK: &str = "FFI_BINDINGS_RS";

/// `text` with each include of the bindgen output, in any spelling that the unsafe
/// source check admits ([`bindings_includes`]), rewritten to
/// `include!(FFI_BINDINGS_RS)` ([`INCLUDE_MARK`]).
pub fn mark_include(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for span in bindings_includes(text) {
        out.push_str(&text[done..span.start]);
        out.push_str("include!(");
        out.push_str(INCLUDE_MARK);
        out.push(')');
        done = span.end;
    }
    out.push_str(&text[done..]);
    out
}

/// The tokens of blanked Rust source: `::`, `->` and the other two-character operators,
/// identifiers, lifetimes, numbers and single characters.
pub fn tokens(text: &str) -> Vec<&str> {
    const PAIRS: &[&str] = &[
        "::", "->", "=>", "<=", ">=", "==", "!=", "<<", ">>", "&&", "||",
    ];
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if PAIRS.iter().any(|p| bytes[i..].starts_with(p.as_bytes())) {
            i += 2;
        } else if c.is_ascii_alphabetic() || c == b'_' || c.is_ascii_digit() {
            while i < bytes.len() && word(bytes[i]) {
                i += 1;
            }
        } else if c == b'\''
            && bytes
                .get(i + 1)
                .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_')
        {
            i += 1;
            while i < bytes.len() && word(bytes[i]) {
                i += 1;
            }
        } else {
            // One character, whole even when it is not ASCII.
            i += text[i..].chars().next().map_or(1, char::len_utf8);
        }
        out.push(&text[start..i]);
    }
    out
}

/// Whether the token is an identifier or keyword.
pub fn is_ident(token: &str) -> bool {
    token
        .bytes()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
}

/// One name that a `use` binds: the path before the leaf, the leaf (`*` for a glob,
/// `self`) and the name it binds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UseItem {
    path: Vec<String>,
    leaf: String,
    alias: String,
}

/// The `use` declarations of `toks`, as (index of `use`, index of its `;`, its items).
fn use_statements(toks: &[&str]) -> Vec<(usize, usize, Vec<UseItem>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == "use"
            && (i == 0 || matches!(toks[i - 1], ";" | "}" | "{" | "pub" | ")" | "]"))
        {
            let mut j = i + 1;
            let mut depth = 0i32;
            while j < toks.len() && !(toks[j] == ";" && depth == 0) {
                match toks[j] {
                    "{" => depth += 1,
                    "}" => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            out.push((i, j, expand(&toks[i + 1..j], &[])));
            i = j;
        }
        i += 1;
    }
    out
}

/// The items of a `use` tree.
fn expand(toks: &[&str], prefix: &[String]) -> Vec<UseItem> {
    let mut out = Vec::new();
    let mut path = prefix.to_vec();
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if t == "::" {
            i += 1;
            continue;
        }
        if t == "{" {
            let mut depth = 0i32;
            let mut end = toks.len();
            for (k, token) in toks.iter().enumerate().skip(i) {
                match *token {
                    "{" => depth += 1,
                    "}" => {
                        depth -= 1;
                        if depth == 0 {
                            end = k;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let inner = &toks[i + 1..end];
            let mut parts: Vec<Vec<&str>> = Vec::new();
            let mut current = Vec::new();
            let mut depth = 0i32;
            for &x in inner {
                match x {
                    "{" => depth += 1,
                    "}" => depth -= 1,
                    _ => {}
                }
                if x == "," && depth == 0 {
                    parts.push(std::mem::take(&mut current));
                } else {
                    current.push(x);
                }
            }
            if !current.is_empty() {
                parts.push(current);
            }
            for part in parts {
                out.extend(expand(&part, &path));
            }
            return out;
        }
        if is_ident(t) || t == "*" {
            if i + 2 < toks.len() && toks[i + 1] == "as" {
                out.push(UseItem {
                    path,
                    leaf: t.to_string(),
                    alias: toks[i + 2].to_string(),
                });
                return out;
            }
            if i + 1 >= toks.len() {
                out.push(UseItem {
                    path,
                    leaf: t.to_string(),
                    alias: t.to_string(),
                });
                return out;
            }
            path.push(t.to_string());
        }
        i += 1;
    }
    out
}

fn is_bindings_path(path: &[String], aliases: &BTreeSet<String>) -> bool {
    path.iter().any(|segment| segment == "bindings")
        || path.first().is_some_and(|first| aliases.contains(first))
}

/// The names of `lunar::bindings` in the whole crate: `bindings` and what `use
/// lunar::bindings as X`, `use lunar::{bindings as X}` or `use
/// lunar::bindings::{self as X}` binds.
pub fn crate_aliases(files: &[Vec<&str>]) -> BTreeSet<String> {
    let mut aliases = BTreeSet::from(["bindings".to_string()]);
    for toks in files {
        for (_, _, items) in use_statements(toks) {
            for item in items {
                let lunar_bindings =
                    item.path.len() == 1 && item.path[0] == "lunar" && item.leaf == "bindings";
                let self_of = item.leaf == "self" && item.path == ["lunar", "bindings"];
                if lunar_bindings || self_of {
                    aliases.insert(if item.alias == "self" {
                        "bindings".to_string()
                    } else {
                        item.alias
                    });
                }
            }
        }
    }
    aliases
}

pub struct IncludeScope<'source> {
    /// A feature-root `mod.rs` has no parent name in its relative path.
    pub module_name: Option<&'source str>,
    pub names: BTreeSet<String>,
}

/// The module including the bindgen output and the names it defines or imports itself
/// (`struct`, `union`, `enum`, `type` and `trait` at its top level and non-glob `use`
/// declarations). The module is the innermost `mod NAME { … }` around the include or the
/// module named by the file's relative path. Returns one scope for each include, none for a
/// file without it.
pub fn include_scopes<'source>(
    toks: &[&'source str],
    path: &'source Path,
) -> Vec<IncludeScope<'source>> {
    (0..toks.len())
        .filter(|&i| {
            toks[i] == "include"
                && toks.get(i + 1) == Some(&"!")
                && toks.get(i + 3) == Some(&INCLUDE_MARK)
        })
        .map(|at| include_scope_at(toks, path, at))
        .collect()
}

fn include_scope_at<'source>(
    toks: &[&'source str],
    path: &'source Path,
    at: usize,
) -> IncludeScope<'source> {
    let mut stack = Vec::new();
    for (i, t) in toks[..at].iter().enumerate() {
        match *t {
            "{" => stack.push(i),
            "}" => {
                stack.pop();
            }
            _ => {}
        }
    }
    let (mut start, mut end) = (0, toks.len());
    let mut module_name = None;
    for &open in stack.iter().rev() {
        if open >= 2 && toks[open - 2] == "mod" {
            module_name = Some(toks[open - 1]);
            start = open + 1;
            let mut depth = 0i32;
            for (j, t) in toks.iter().enumerate().skip(open) {
                match *t {
                    "{" => depth += 1,
                    "}" => {
                        depth -= 1;
                        if depth == 0 {
                            end = j;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            break;
        }
    }
    let body = &toks[start..end];
    let mut names = BTreeSet::new();
    let mut depth = 0i32;
    // The depth of each token: only the items of the module itself are in its scope, not
    // those of its functions or child modules.
    let mut depths = Vec::with_capacity(body.len());
    for (i, t) in body.iter().enumerate() {
        depths.push(depth);
        match *t {
            "{" => depth += 1,
            "}" => depth -= 1,
            "struct" | "union" | "enum" | "type" | "trait" if depth == 0 => {
                if let Some(name) = body.get(i + 1).filter(|n| is_ident(n)) {
                    names.insert((*name).to_string());
                }
            }
            _ => {}
        }
    }
    for (use_start, _, items) in use_statements(body) {
        if depths.get(use_start) != Some(&0) {
            continue;
        }
        for item in items {
            if item.leaf != "*" {
                names.insert(item.alias);
            }
        }
    }
    let module_name = module_name.or_else(|| {
        let name = if path.file_name().is_some_and(|name| name == "mod.rs") {
            path.parent()?.file_name()?
        } else {
            path.file_stem()?
        };
        name.to_str()
    });
    IncludeScope { module_name, names }
}

/// The names a file defines as Rust types: what follows `struct`, `union`, `enum`,
/// `type` or `trait`.
pub fn rust_types(toks: &[&str]) -> BTreeSet<String> {
    toks.windows(2)
        .filter(|w| {
            matches!(w[0], "struct" | "union" | "enum" | "type" | "trait") && is_ident(w[1])
        })
        .map(|w| w[1].to_string())
        .collect()
}

/// The names a file defines as Rust functions, constants or statics.
pub fn rust_values(toks: &[&str]) -> BTreeSet<String> {
    toks.iter()
        .enumerate()
        .filter_map(|(index, keyword)| match (*keyword, &toks[index + 1..]) {
            ("fn", [name, ..]) | ("static", ["mut", name, ":", ..] | [name, ":", ..]) => {
                Some(*name)
            }
            ("const", [name, ":", ..]) if index == 0 || !matches!(toks[index - 1], "<" | ",") => {
                Some(*name)
            }
            _ => None,
        })
        .filter(|name| *name != "_" && is_ident(name))
        .map(str::to_string)
        .collect()
}

/// The uses of one file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Uses {
    /// Names in type positions, path leaves and imports, not of `lunar::bindings`.
    pub types: BTreeSet<String>,
    /// The subset of `types` that appear as roots only through imports in this file.
    pub import_only: BTreeSet<String>,
    /// Every name not of `lunar::bindings`, for the enum constants.
    pub any: BTreeSet<String>,
    /// Path roots as (segment before the leaf, leaf).
    pub paths: BTreeSet<(String, String)>,
}

/// The uses of the file `toks`, given the names `lunar::bindings` defines (`lunar_all`)
/// and the crate's names of `lunar::bindings` (`aliases`).
pub fn scan_file(toks: &[&str], lunar_all: &BTreeSet<String>, aliases: &BTreeSet<String>) -> Uses {
    scan_split(toks, aliases).with_lunar(lunar_all)
}

/// The uses of one file before the names of `lunar::bindings` are known.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RootUses {
    /// [`Uses::types`] without the names of [`Self::glob`] and the imports.
    pub types: BTreeSet<String>,
    /// [`Uses::any`] without the names of [`Self::glob`].
    pub any: BTreeSet<String>,
    /// The names that the file imports from its own modules, before the names in type
    /// positions are taken out.
    pub import_only: BTreeSet<String>,
    /// [`Uses::paths`].
    pub paths: BTreeSet<(String, String)>,
    /// `Some` when the file imports `lunar::bindings` with a glob and does not include the
    /// bindgen output.
    pub glob: Option<GlobUses>,
}

impl RootUses {
    /// The uses of the file given the names `lunar::bindings` defines (`lunar_all`).
    pub fn with_lunar(self, lunar_all: &BTreeSet<String>) -> Uses {
        let mut uses = Uses {
            types: self.types,
            import_only: self.import_only,
            any: self.any,
            paths: self.paths,
        };
        if let Some(glob) = self.glob {
            uses.any.extend(glob.any.difference(lunar_all).cloned());
            uses.types.extend(glob.types.difference(lunar_all).cloned());
        }
        uses.import_only.retain(|name| !uses.types.contains(name));
        uses.types.extend(uses.import_only.iter().cloned());
        uses
    }
}

/// The uses of the file `toks` given the crate's names of `lunar::bindings` (`aliases`),
/// the part that depends on the names `lunar::bindings` defines apart.
pub fn scan_split(toks: &[&str], aliases: &BTreeSet<String>) -> RootUses {
    let mut aliases = aliases.clone();
    let mut lunar_imported = BTreeSet::new();
    let mut glob_lunar = false;
    let mut in_use = vec![false; toks.len()];
    let mut uses = Uses::default();
    for (start, end, items) in use_statements(toks) {
        for flag in in_use.iter_mut().take(end + 1).skip(start) {
            *flag = true;
        }
        for item in items {
            if item.path.len() == 1 && item.path[0] == "lunar" && item.leaf == "bindings" {
                aliases.insert(item.alias);
                continue;
            }
            if is_bindings_path(&item.path, &aliases) {
                match item.leaf.as_str() {
                    "*" => glob_lunar = true,
                    "self" => {
                        aliases.insert(item.alias);
                    }
                    _ => {
                        lunar_imported.insert(item.alias);
                    }
                }
            } else if item.leaf != "*"
                && item.leaf != "self"
                && !item
                    .path
                    .first()
                    .is_some_and(|first| EXTERNAL.contains(&first.as_str()))
            {
                if let Some(module) = item.path.last() {
                    uses.paths.insert((module.clone(), item.leaf.clone()));
                }
                uses.any.insert(item.leaf.clone());
                uses.import_only.insert(item.leaf);
            }
        }
    }
    // Attributes name macros and lints, never a type: `#[lunar::trace_event]` is not
    // a use of `struct trace_event`.
    let mut in_attribute = vec![false; toks.len()];
    let mut i = 0;
    while i < toks.len() {
        let open = match (toks[i], toks.get(i + 1), toks.get(i + 2)) {
            ("#", Some(&"["), _) => i + 1,
            ("#", Some(&"!"), Some(&"[")) => i + 2,
            _ => {
                i += 1;
                continue;
            }
        };
        let mut depth = 0i32;
        let mut end = toks.len() - 1;
        for (k, token) in toks.iter().enumerate().skip(open) {
            match *token {
                "[" => depth += 1,
                "]" => {
                    depth -= 1;
                    if depth == 0 {
                        end = k;
                        break;
                    }
                }
                _ => {}
            }
        }
        for flag in &mut in_attribute[i..=end] {
            *flag = true;
        }
        i = end + 1;
    }
    let enclosing = enclosing(toks);
    let at = |i: usize| -> &str { toks.get(i).copied().unwrap_or("") };
    // In the module that includes the bindgen output, a bare name may be the output's.
    let includes = toks.contains(&INCLUDE_MARK);
    let mut glob = (glob_lunar && !includes).then(GlobUses::default);
    for (i, &t) in toks.iter().enumerate() {
        if in_use[i] || in_attribute[i] || !is_ident(t) || NOT_TYPES.contains(&t) {
            continue;
        }
        let prev = if i > 0 { toks[i - 1] } else { "" };
        let next = at(i + 1);
        if next == "::" {
            continue;
        }
        if prev == "::" {
            let mut path = Vec::new();
            let mut k = i - 1;
            while k >= 1 && toks[k] == "::" && is_ident(toks[k - 1]) {
                path.insert(0, toks[k - 1].to_string());
                if k < 2 {
                    break;
                }
                k -= 2;
            }
            if is_bindings_path(&path, &aliases) {
                continue;
            }
            uses.any.insert(t.to_string());
            if next != "(" && next != "!" {
                if let Some(module) = path.pop() {
                    uses.paths.insert((module, t.to_string()));
                }
                uses.types.insert(t.to_string());
            }
            continue;
        }
        if lunar_imported.contains(t) {
            continue;
        }
        // In a file that imports `lunar::bindings` with a glob, `lunar_all` decides.
        let (any, types) = match glob.as_mut() {
            Some(GlobUses { any, types }) => (any, types),
            None => (&mut uses.any, &mut uses.types),
        };
        any.insert(t.to_string());
        // A binding, a call, a macro or the target of an assignment.
        if matches!(next, ":" | "(" | "!" | "=")
            && !(next == ":" && matches!(prev, "*" | "mut" | "const"))
        {
            continue;
        }
        let before = |back: usize| if i >= back { toks[i - back] } else { "" };
        let type_use = starts_type(toks, &enclosing, i)
            || next == ">"
            || (prev == "("
                && before(2) == "!"
                && matches!(before(3), "offset_of" | "size_of" | "align_of"))
            // `impl T {` and `impl Trait for T {`, not `for x in`.
            || (matches!(prev, "impl" | "for") && matches!(next, "{" | "where"));
        if type_use {
            types.insert(t.to_string());
        }
    }
    RootUses {
        types: uses.types,
        any: uses.any,
        import_only: uses.import_only,
        paths: uses.paths,
        glob,
    }
}

/// What the Rust `sources` (path relative to the feature, text) take from the bindgen
/// output; empty when no source includes it.
pub fn output_uses(sources: &[(String, String)]) -> OutputUses {
    let texts: Vec<String> = sources
        .iter()
        .map(|(_, text)| blank_rust(&mark_include(text)))
        .collect();
    let files: Vec<Vec<&str>> = texts.iter().map(|text| tokens(text)).collect();
    let mut out = OutputUses::default();
    for (toks, (path, _)) in files.iter().zip(sources) {
        for scope in include_scopes(toks, Path::new(path)) {
            out.modules.extend(scope.module_name.map(str::to_string));
            out.defined.extend(scope.names);
        }
    }
    if out.modules.is_empty() {
        return out;
    }
    let statements: Vec<_> = files.iter().map(|toks| use_statements(toks)).collect();
    // `use …::generated as g;`, `pub use generated;` and `use …::generated::{self as g}`
    // bind other names to the module, in any file, also through each other.
    let external = |first: &str| EXTERNAL.contains(&first);
    loop {
        let mut grown = false;
        for item in statements.iter().flatten().flat_map(|(_, _, items)| items) {
            if item.path.first().is_some_and(|first| external(first)) {
                continue;
            }
            let binds = match item.leaf.as_str() {
                "*" => false,
                "self" => item.path.last().is_some_and(|m| out.modules.contains(m)),
                leaf => out.modules.contains(leaf),
            };
            if binds && !matches!(item.alias.as_str(), "self" | "_") {
                grown |= out.modules.insert(item.alias.clone());
            }
        }
        if !grown {
            break;
        }
    }
    for (toks, statements) in files.iter().zip(&statements) {
        out.defined.extend(rust_types(toks));
        out.defined.extend(rust_values(toks));
        out.defined.extend(
            toks.windows(2)
                .filter(|w| w[0] == "mod" && is_ident(w[1]))
                .map(|w| w[1].to_string()),
        );
        let mut in_use = vec![false; toks.len()];
        // The names this file imports from the output, by the name they bind, and the
        // names it imports from outside the feature (`use lunar::bindings;` where the
        // module that includes the output is named `bindings` too).
        let mut imported: BTreeMap<&str, &str> = BTreeMap::new();
        let mut foreign: BTreeSet<&str> = BTreeSet::new();
        for (start, end, items) in statements {
            for flag in in_use.iter_mut().take(end + 1).skip(*start) {
                *flag = true;
            }
            for item in items {
                if item.path.first().is_some_and(|first| external(first)) {
                    foreign.insert(&item.alias);
                }
                if matches!(item.leaf.as_str(), "*" | "self")
                    || out.modules.contains(&item.leaf)
                    || item.path.first().is_some_and(|first| external(first))
                    || !item
                        .path
                        .iter()
                        .any(|segment| out.modules.contains(segment))
                {
                    continue;
                }
                out.names.entry(item.leaf.clone()).or_insert(false);
                imported.insert(&item.alias, &item.leaf);
            }
        }
        let enclosing = enclosing(toks);
        let at = |i: usize| -> &str { toks.get(i).copied().unwrap_or("") };
        for (i, &t) in toks.iter().enumerate() {
            if in_use[i] || !is_ident(t) || at(i + 1) == "::" {
                continue;
            }
            let prev = if i > 0 { toks[i - 1] } else { "" };
            let (name, start) = if prev == "::"
                && i >= 2
                && out.modules.contains(toks[i - 2])
                && !foreign.contains(toks[i - 2])
            {
                // The first segment of the path: one outside the feature is not the output.
                let mut first = i - 2;
                while first >= 2 && toks[first - 1] == "::" && is_ident(toks[first - 2]) {
                    first -= 2;
                }
                if external(toks[first]) || (first >= 1 && toks[first - 1] == "::") {
                    continue;
                }
                (t, first)
            } else if let Some(leaf) = imported.get(t).filter(|_| !matches!(prev, "::" | ".")) {
                (*leaf, i)
            } else {
                continue;
            };
            let next = at(i + 1);
            let called = out.names.entry(name.to_string()).or_insert(false);
            if next == "(" {
                *called = true;
                continue;
            }
            let before = if start > 0 { toks[start - 1] } else { "" };
            // `State { ticks: generated::jiffies }` initializes a field with a value;
            // `struct S { f: generated::T }` declares one of a type. The value may start
            // with the `&`, `&mut` or `[` that `starts_type` walks back through.
            let mut value = start;
            loop {
                match value.checked_sub(1).map(|i| toks[i]) {
                    Some("&" | "[") => value -= 1,
                    Some("mut") if value >= 2 && toks[value - 2] == "&" => value -= 2,
                    _ => break,
                }
            }
            let field_value = value >= 3
                && toks[value - 1] == ":"
                && is_ident(toks[value - 2])
                && matches!(toks[value - 3], "{" | ",")
                && enclosing[value] == "{"
                && open_brace(toks, value).is_some_and(|open| !declares_fields(toks, open));
            // `>` closes generics only inside `<`; elsewhere it compares.
            if (starts_type(toks, &enclosing, start) && !field_value)
                || (next == ">" && enclosing[i] == "<")
                || (matches!(before, "impl" | "for") && matches!(next, "{" | "where"))
            {
                out.types.insert(name.to_string());
            }
        }
    }
    out
}

/// The `{` that opens the braces around `toks[at]`.
fn open_brace(toks: &[&str], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in (0..at).rev() {
        match toks[i] {
            "}" => depth += 1,
            "{" if depth == 0 => return Some(i),
            "{" => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Whether the `{` at `open` starts the fields of a `struct`, `union` or `enum` item or of
/// a variant of an `enum`, rather than a struct expression.
fn declares_fields(toks: &[&str], open: usize) -> bool {
    let item = |open: usize, keywords: &[&str]| {
        toks[..open]
            .iter()
            .rev()
            .take_while(|t| !matches!(**t, ";" | "{" | "}"))
            .any(|t| keywords.contains(t))
    };
    item(open, &["struct", "union", "enum"])
        || open_brace(toks, open).is_some_and(|outer| item(outer, &["enum"]))
}

/// The bracket that encloses each token of `toks`; `<` only where it opens generics.
fn enclosing<'t>(toks: &[&'t str]) -> Vec<&'t str> {
    let mut enclosing = Vec::with_capacity(toks.len());
    let mut stack: Vec<&str> = Vec::new();
    for (i, &t) in toks.iter().enumerate() {
        // A `<` taken for generics that is still open at a `;` or `{` was a comparison.
        if matches!(t, ";" | "{") {
            while stack.last() == Some(&"<") {
                stack.pop();
            }
        }
        enclosing.push(stack.last().copied().unwrap_or(""));
        match t {
            "(" | "[" | "{" => stack.push(t),
            "<" if i > 0
                && (is_ident(toks[i - 1])
                    || matches!(
                        toks[i - 1],
                        "::" | "&" | "*" | "mut" | "const" | "as" | ":" | "->"
                    )) =>
            {
                stack.push("<");
            }
            ")" | "]" | "}" => {
                while stack.last() == Some(&"<") {
                    stack.pop();
                }
                stack.pop();
            }
            ">" => {
                if stack.last() == Some(&"<") {
                    stack.pop();
                }
            }
            ">>" => {
                for _ in 0..2 {
                    if stack.last() == Some(&"<") {
                        stack.pop();
                    }
                }
            }
            _ => {}
        }
    }
    enclosing
}

/// Whether the token at `at` starts a type, by what precedes it: `:`, `->`, `<`, `as`, a
/// `,` among generic arguments, `*mut`/`*const`, a lifetime after `&`, the `=` of a type
/// alias or of an associated type, or `&`, `&mut` or `[` that start a type themselves
/// (`x: &[T; 4]`).
fn starts_type(toks: &[&str], enclosing: &[&str], at: usize) -> bool {
    let before = |back: usize| if at >= back { toks[at - back] } else { "" };
    match before(1) {
        "<" | "->" | "as" | ":" => true,
        "," => enclosing[at] == "<",
        "mut" | "const" if before(2) == "*" => true,
        "mut" if before(2) == "&" => starts_type(toks, enclosing, at - 2),
        "mut" if is_lifetime(before(2)) && before(3) == "&" => true,
        lifetime if is_lifetime(lifetime) => before(2) == "&",
        "&" | "[" => starts_type(toks, enclosing, at - 1),
        // `Iterator<Item = T>` or `type X = T`.
        "=" => (enclosing[at] == "<" && is_ident(before(2))) || in_type_alias(toks, at - 1),
        _ => false,
    }
}

/// Whether the `=` at `at` is that of a `type` item.
fn in_type_alias(toks: &[&str], at: usize) -> bool {
    toks[..at]
        .iter()
        .rev()
        .take_while(|t| !matches!(**t, ";" | "{" | "}"))
        .any(|t| *t == "type")
}

fn is_lifetime(token: &str) -> bool {
    token
        .strip_prefix('\'')
        .and_then(|rest| rest.bytes().next())
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
}

/// The type of the enum constants `name` may be one of: the lowercase identifier before
/// its first `_` and capital letter (`cpq_layout` of `cpq_layout_CPQ_X`).
pub fn constant_prefix(name: &str) -> Option<&str> {
    let upper = name.bytes().position(|b| b.is_ascii_uppercase())?;
    let prefix = name[..upper].strip_suffix('_')?;
    let valid = prefix
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase())
        && !prefix.ends_with('_')
        && !prefix.contains("__")
        && prefix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    valid.then_some(prefix)
}

/// What the Rust sources of `unit` take from its bindgen output ([`output_uses`]): those
/// outside `patches/` that are no generated binding.
pub fn bindgen_uses(unit: &Unit) -> OutputUses {
    let sources: Vec<(String, String)> = unit
        .rust()
        .filter(|source| {
            !source.path.starts_with("patches/") && !is_generated_binding(&source.path)
        })
        .map(|source| (source.path.clone(), source.text.clone()))
        .collect();
    output_uses(&sources)
}

/// The roots of the kernel types of `unit`: its `.rs` files, each path without a hidden
/// component, `patches/` and generated bindings included.
pub fn kernel_type_roots(unit: &Unit) -> KernelTypeRoots {
    let sources: Vec<(&str, &str)> = unit
        .rust()
        .filter(|source| !source.path.split('/').any(|part| part.starts_with('.')))
        .map(|source| (source.path.as_str(), source.text.as_str()))
        .collect();
    let texts: Vec<String> = sources
        .iter()
        .map(|(_, text)| blank_rust(&mark_include(text)))
        .collect();
    let files: Vec<Vec<&str>> = texts.iter().map(|t| tokens(t)).collect();
    let aliases = crate_aliases(&files);
    let mut roots = KernelTypeRoots {
        rust_values: files.iter().flat_map(|t| rust_values(t)).collect(),
        ..KernelTypeRoots::default()
    };
    for (toks, (path, _)) in files.iter().zip(&sources) {
        let uses = scan_split(toks, &aliases);
        roots
            .paths
            .extend(uses.paths.iter().map(|(parent, leaf)| PathRoot {
                parent: parent.clone(),
                leaf: leaf.clone(),
            }));
        roots.files.push(facts::RootUses {
            path: (*path).to_string(),
            types: uses.types,
            any: uses.any,
            import_only: uses.import_only,
            glob: uses.glob,
        });
        for including in include_scopes(toks, Path::new(path)) {
            roots
                .include_modules
                .extend(including.module_name.map(str::to_string));
            roots.scope.extend(including.names);
        }
        roots.rust_types.extend(rust_types(toks));
        roots.prefixes.extend(
            toks.iter()
                .filter(|t| is_ident(t))
                .filter_map(|t| constant_prefix(t))
                .map(str::to_string),
        );
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blanked(text: &str) -> String {
        blank_rust(&mark_include(text))
    }

    fn scan(text: &str, lunar: &[&str]) -> Uses {
        let text = blanked(text);
        let toks = tokens(&text);
        let aliases = crate_aliases(std::slice::from_ref(&toks));
        let lunar = lunar.iter().map(|s| (*s).to_string()).collect();
        scan_file(&toks, &lunar, &aliases)
    }

    fn names(set: &BTreeSet<String>) -> Vec<&str> {
        set.iter().map(String::as_str).collect()
    }

    #[test]
    fn output_uses_follow_the_including_module_and_what_binds_it() {
        let sources = [
            (
                "ffi/layout.rs",
                "pub use generated::{plat_set as set, plat_get};\n\
                 pub mod generated {\n use lunar::bindings::*;\n type local_t = u8;\n \
                 include!(\"ffi_bindings.rs\");\n}\n\
                 fn f(p: *mut generated::grp) -> u32 { unsafe { generated::lookup(1) }; set(); generated::jiffies }\n",
            ),
            (
                "ffi/mod.rs",
                "use lunar::bindings as b;\nuse layout::generated as g;\nmod layout;\n\
                 fn h() { let x = g::hook_ptr; let t = b::task_struct_fn(); let c = core::ffi::c_int; \
                 let l = g::local_t; let s = g::Kind::Value; }\n",
            ),
        ]
        .map(|(path, text)| (path.to_string(), text.to_string()));
        let uses = output_uses(&sources);
        assert_eq!(names(&uses.modules), ["g", "generated"]);
        let called: Vec<(&str, bool)> = uses.names.iter().map(|(n, c)| (n.as_str(), *c)).collect();
        assert_eq!(
            called,
            [
                ("grp", false),
                ("hook_ptr", false),
                ("jiffies", false),
                ("local_t", false),
                ("lookup", true),
                ("plat_get", false),
                ("plat_set", true),
            ]
        );
        assert_eq!(names(&uses.types), ["grp"]);
        assert!(uses.defined.contains("local_t") && uses.defined.contains("h"));
        // Without the include, nothing is taken from an output.
        assert_eq!(output_uses(&sources[1..]), OutputUses::default());
    }

    #[test]
    fn output_uses_find_every_spelling_of_the_include_that_the_check_admits() {
        for include in [
            "include!(\"ffi_bindings.rs\")",
            "include!(\"ffi_bindings.rs\",)",
            "core::include! {\n \"ffi_bindings.rs\" }",
            "include ! [ \"ffi_bindings.rs\" , ]",
        ] {
            let sources = [(
                "ffi/mod.rs".to_string(),
                format!(
                    "mod generated {{ {include}; }}\nfn f() -> u32 {{ unsafe {{ generated::x_read() }} }}\n"
                ),
            )];
            let uses = output_uses(&sources);
            assert_eq!(names(&uses.modules), ["generated"], "{include}");
            assert_eq!(uses.names.get("x_read"), Some(&true), "{include}");
        }
        // Quoted in a comment or a string, it includes nothing.
        let sources = [(
            "ffi/mod.rs".to_string(),
            "// include!(\"ffi_bindings.rs\")\nconst S: &str = \"include!(\\\"ffi_bindings.rs\\\")\";\n"
                .to_string(),
        )];
        assert_eq!(output_uses(&sources), OutputUses::default());
    }

    #[test]
    fn output_uses_take_field_values_and_comparisons_for_values() {
        let sources = [(
            "ffi/mod.rs".to_string(),
            "mod generated { include!(\"ffi_bindings.rs\"); }\n\
             struct D { f: generated::grp_t, g: *mut generated::grp_ptr }\n\
             enum K { A { k: generated::kind_t }, B }\n\
             fn f(n: u64) -> State {\n if generated::jiffies > n { }\n \
             let v: Vec<generated::vec_t> = Vec::new();\n \
             State { ticks: generated::ticks, slot: generated::slot }\n}\n"
                .to_string(),
        )];
        let uses = output_uses(&sources);
        assert_eq!(names(&uses.types), ["grp_ptr", "grp_t", "kind_t", "vec_t"]);
        for value in ["jiffies", "slot", "ticks"] {
            assert_eq!(uses.names.get(value), Some(&false), "{value}");
        }
    }

    #[test]
    fn output_uses_follow_every_module_that_includes_the_output() {
        let sources = [(
            "ffi/mod.rs".to_string(),
            "mod first { use other::kept_a; include!(\"ffi_bindings.rs\"); }\n\
             mod second { type local_b = u8; include!(\"ffi_bindings.rs\"); }\n\
             fn f() -> u32 { unsafe { first::a_read() + second::b_read() } }\n"
                .to_string(),
        )];
        let uses = output_uses(&sources);
        assert_eq!(names(&uses.modules), ["first", "second"]);
        assert_eq!(uses.names.get("a_read"), Some(&true));
        assert_eq!(uses.names.get("b_read"), Some(&true));
        assert!(uses.defined.contains("kept_a") && uses.defined.contains("local_b"));
    }

    #[test]
    fn output_uses_take_field_values_behind_references_and_arrays_for_values() {
        let sources = [(
            "ffi/mod.rs".to_string(),
            "mod generated { include!(\"ffi_bindings.rs\"); }\n\
             struct D { r: &'static generated::ref_t, m: &mut generated::mut_t, a: [generated::arr_t; 2] }\n\
             fn f() -> State {\n \
             State { r: &generated::ref_v, m: &mut generated::mut_v, a: [generated::arr_v; 2], s: &[generated::slice_v] }\n}\n"
                .to_string(),
        )];
        let uses = output_uses(&sources);
        assert_eq!(names(&uses.types), ["arr_t", "mut_t", "ref_t"]);
        for value in ["arr_v", "mut_v", "ref_v", "slice_v"] {
            assert_eq!(uses.names.get(value), Some(&false), "{value}");
        }
    }

    #[test]
    fn comments_strings_and_char_literals_are_blanked() {
        let text = blanked(
            "// a: Foo\n/* b: /* nested */ Bar */ let s = \"x: Baz\"; let r = r#\"y: Qux\"#; \
             let c = c\"z: Quux\"; let b = b\"w: Corge\"; let q = ':'; fn f<'a>(x: &Real, y: &'a u8) {}",
        );
        let found = scan(&text, &[]).types;
        assert_eq!(names(&found), ["Real"]);
    }

    #[test]
    fn attributes_are_not_type_uses() {
        let found = scan(
            "#![expect(clippy::seq_buf)]\n#[lunar::trace_event(fields(pid, mask))]\n#[cfg(x)]\nfn emit(t: &ffi::Real) {}\n",
            &[],
        );
        assert_eq!(names(&found.types), ["Real"]);
        assert!(!found.any.contains("trace_event"), "{:?}", found.any);
    }

    #[test]
    fn tokens_keep_two_character_operators_and_lifetimes() {
        let expected = [
            "a", "::", "b", "->", "'x", ">>", "c", "<=", "d", "'", "?", "'",
        ];
        assert_eq!(tokens("a::b -> 'x >> c<=d '?'"), expected);
    }

    #[test]
    fn aliases_and_use_trees_name_the_lunar_bindings() {
        let text = "use lunar::bindings as b; use lunar::{bindings as c}; \
                    use lunar::bindings::{self as d, task_struct}; \
                    fn f(x: *mut b::cpufreq_policy, y: c::rq, z: d::cfs_rq, t: task_struct, o: block::blkcg::X) {}";
        let found = scan(text, &[]).types;
        assert_eq!(names(&found), ["X"]);
        let toks_text = blanked(text);
        let toks = tokens(&toks_text);
        let aliases = crate_aliases(std::slice::from_ref(&toks));
        assert_eq!(names(&aliases), ["b", "bindings", "c", "d"]);
    }

    #[test]
    fn type_positions_are_type_uses_and_bindings_and_calls_are_not() {
        let found = scan(
            "fn f(a: A, rq: Ptr) -> B { let x = g(a, rq); let y = &rq; let z: &C = &D; \
             let w: Vec<E, F> = h::<G>(); let p = q as H; let s: *const I = null(); \
             let o = offset_of!(J, field); let k = K { v: L }; m!(M); n.call(); \
             let t: &mut N = x; let u = <O as Tr>::new(); let v: P<Q> = mod_a::R; }",
            &[],
        );
        let expected = [
            "A", "B", "E", "F", "G", "H", "J", "L", "O", "P", "Ptr", "Q", "R", "Tr", "Vec",
        ];
        assert_eq!(names(&found.types), expected);
        // A name before `=` is taken for an assignment target, even after `*const`.
        assert!(!found.types.contains("I"));
        // `rq` is a binding and an argument: no type use.
        assert!(!found.types.contains("rq"));
        assert!(found.any.contains("rq"));
    }

    #[test]
    fn aliases_arrays_lifetimes_and_impls_are_type_positions() {
        let found = scan(
            "use crate::ffi::*;\n\
             type Local = alias_t; struct S<'a> { r: &'a ref_t, m: &'a mut mref_t, a: [array_t; 4] }\n\
             fn f(s: &[slice_t], b: Box<dyn Iterator<Item = item_t>>) {}\n\
             impl impl_t {}\nunsafe impl Send for send_t {}\n\
             fn g() { let a = val_t; for loop_t in it {} let i = arr[idx_t]; let r = [rep_t; 4]; h(&amp_t); }\n\
             fn c(a: u8, b: u8) { let o = a < b; let s = after_cmp_t; if a < b { } let t = [after_block_t; 2]; }",
            &[],
        );
        // `b` of `a < b` is taken for a generic argument (the probe output then has no such
        // type); the names after the comparison's statement or block are not.
        assert_eq!(
            names(&found.types),
            [
                "Box", "alias_t", "array_t", "b", "impl_t", "item_t", "mref_t", "ref_t", "send_t",
                "slice_t"
            ]
        );
    }

    #[test]
    fn a_name_imported_from_the_lunar_bindings_is_the_lunar_crates() {
        let found = scan(
            "use lunar::bindings::{rq, cfs_rq as c};\nfn f(x: *mut rq, y: c, z: walt_rq) {}",
            &[],
        );
        assert_eq!(names(&found.types), ["walt_rq"]);
        // With a glob, the names that the lunar crate defines are its own.
        let found = scan(
            "use lunar::bindings::*;\nfn f(x: *mut task_struct, y: walt_rq) {}",
            &["task_struct"],
        );
        assert_eq!(names(&found.types), ["walt_rq"]);
        // Not in the module that includes the bindgen output, which may define the name.
        let found = scan(
            "use lunar::bindings::*;\ntype x = *mut blkcg;\ninclude!(\"ffi_bindings.rs\");",
            &["blkcg"],
        );
        assert_eq!(names(&found.types), ["blkcg"]);
        // A use of the feature's own modules is a root; one of other crates is not.
        let found = scan(
            "use crate::ffi::private::{binder_proc, X as Y}; use core::ffi::c_int;",
            &[],
        );
        assert_eq!(names(&found.types), ["X", "binder_proc"]);
    }

    #[test]
    fn path_roots_record_the_segment_before_the_leaf() {
        let found = scan(
            "use lunar::bindings as raw; use crate::ffi::generated::{imported_t as Alias};\n\
             fn f(flags: generated::rq_flags, request: crate::ffi::generated::freq_qos_request, \
             direct: lunar::bindings::direct_t, alias: raw::alias_t) { generated::call(); }",
            &["rq_flags", "freq_qos_request"],
        );
        assert_eq!(
            found
                .paths
                .iter()
                .map(|(module, name)| (module.as_str(), name.as_str()))
                .collect::<Vec<_>>(),
            [
                ("generated", "freq_qos_request"),
                ("generated", "imported_t"),
                ("generated", "rq_flags"),
            ]
        );
    }

    #[test]
    fn the_include_scope_is_the_including_module() {
        let text = blanked(
            "mod outer { struct NotHere;\n\
             pub mod private {\n use lunar::bindings::*;\n use lunar::ffi::c_void;\n \
             use super::{a as b};\n type binder_node = c_void;\n struct Local;\n \
             fn f() { struct Inner; }\n include!(\"ffi_bindings.rs\");\n}}\nstruct After;",
        );
        let toks = tokens(&text);
        let path = Path::new("ffi/mod.rs");
        let scope = include_scopes(&toks, path).remove(0);
        assert_eq!(scope.module_name, Some("private"));
        assert_eq!(names(&scope.names), ["Local", "b", "binder_node", "c_void"]);
        // A use in a function or a child module is not in the scope.
        let text = blanked(
            "mod private {\n fn f() { use other::hidden_t; }\n mod child { use other::child_t; }\n \
             use super::kept_t;\n include!(\"ffi_bindings.rs\");\n}",
        );
        let scope = include_scopes(&tokens(&text), path).remove(0);
        assert_eq!(names(&scope.names), ["kept_t"]);
        // Without a module, the whole file.
        let text =
            blanked("use lunar::ffi::c_void;\ntype x = c_void;\ninclude!(\"ffi_bindings.rs\");\n");
        let file_tokens = tokens(&text);
        for (relative, module_name) in [
            ("ffi/layout.rs", Some("layout")),
            ("ffi/mod.rs", Some("ffi")),
            ("mod.rs", None),
        ] {
            let scope = include_scopes(&file_tokens, Path::new(relative)).remove(0);
            assert_eq!(scope.module_name, module_name);
            assert_eq!(names(&scope.names), ["c_void", "x"]);
        }
        assert!(include_scopes(&tokens("fn f() {}"), path).is_empty());
        assert_eq!(
            names(&rust_types(&toks)),
            ["After", "Inner", "Local", "NotHere", "binder_node"]
        );
    }

    #[test]
    fn enum_constants_name_their_type() {
        assert_eq!(constant_prefix("cpq_layout_CPQ_X"), Some("cpq_layout"));
        assert_eq!(
            constant_prefix("binder_work_BINDER_WORK_NODE"),
            Some("binder_work")
        );
        assert_eq!(constant_prefix("CPQ_X"), None);
        assert_eq!(constant_prefix("cpqX"), None);
        assert_eq!(constant_prefix("a__b_C"), None);
        assert_eq!(constant_prefix("plain"), None);
    }

    #[test]
    fn rust_value_items_define_names() {
        let text = blanked(
            "fn plain<'a>() {}\n\
             const fn const_fn() {}\n\
             unsafe extern \"C\" fn external() {}\n\
             pub const CONSTANT: u8 = 0;\n\
             static STATIC: u8 = 0;\n\
             static mut MUTABLE: u8 = 0;\n\
             const _: () = ();\n\
             fn generic<T, const N: usize>(ptr: *const pointee) {}",
        );
        let expected = [
            "CONSTANT", "MUTABLE", "STATIC", "const_fn", "external", "generic", "plain",
        ];
        assert_eq!(names(&rust_values(&tokens(&text))), expected);
    }

    fn unit(files: &[(&str, &str)]) -> Unit {
        Unit {
            files: files
                .iter()
                .map(|(path, text)| crate::unit::Source {
                    path: (*path).into(),
                    text: (*text).into(),
                })
                .collect(),
            ..Unit::default()
        }
    }

    #[test]
    fn the_roots_keep_the_names_that_the_lunar_glob_may_hide_apart() {
        let files = [
            (
                "glob.rs",
                "use lunar::bindings::*;\nfn f(x: *mut task_struct, y: walt_rq) { let v = jiffies; }",
            ),
            (
                "including.rs",
                "mod generated { use lunar::bindings::*; fn bare(f: rq_flags) {} include!(\"ffi_bindings.rs\"); }",
            ),
            (
                "plain.rs",
                "use crate::ffi::x_t;\nfn g(a: x_t, b: *mut task_struct) {}",
            ),
            ("patches/p.rs", "fn h(p: patch_t) {}"),
            (".hidden/q.rs", "fn i(q: hidden_t) {}"),
        ];
        let roots = kernel_type_roots(&unit(&files));
        let paths: Vec<&str> = roots.files.iter().map(|uses| uses.path.as_str()).collect();
        assert_eq!(
            paths,
            ["glob.rs", "including.rs", "plain.rs", "patches/p.rs"]
        );
        let glob = roots.files[0].glob.as_ref().unwrap();
        assert_eq!(names(&glob.types), ["task_struct", "walt_rq"]);
        assert!(glob.any.contains("jiffies"));
        assert!(roots.files[0].types.is_empty());
        assert!(roots.files[1].glob.is_none() && roots.files[2].glob.is_none());
        assert_eq!(names(&roots.include_modules), ["generated"]);
        // Each file reports the split of the scan, and with the names of lunar::bindings the
        // split reads as the scan that knows them.
        let texts: Vec<String> = files[..4].iter().map(|(_, text)| blanked(text)).collect();
        let toks: Vec<Vec<&str>> = texts.iter().map(|text| tokens(text)).collect();
        let aliases = crate_aliases(&toks);
        let splits: Vec<RootUses> = toks.iter().map(|t| scan_split(t, &aliases)).collect();
        for (file, split) in roots.files.iter().zip(&splits) {
            assert_eq!(
                (&file.types, &file.any, &file.import_only, &file.glob),
                (&split.types, &split.any, &split.import_only, &split.glob),
                "{}",
                file.path
            );
        }
        let all_paths: BTreeSet<(String, String)> = splits
            .iter()
            .flat_map(|split| split.paths.clone())
            .collect();
        let reported: BTreeSet<(String, String)> = roots
            .paths
            .iter()
            .map(|root| (root.parent.clone(), root.leaf.clone()))
            .collect();
        assert_eq!(reported, all_paths);
        for lunar in [
            &[][..],
            &["task_struct"],
            &["task_struct", "walt_rq", "rq_flags"],
        ] {
            let lunar: BTreeSet<String> = lunar.iter().map(|s| (*s).to_string()).collect();
            for (split, toks) in splits.iter().zip(&toks) {
                assert_eq!(
                    split.clone().with_lunar(&lunar),
                    scan_file(toks, &lunar, &aliases)
                );
            }
        }
    }

    #[test]
    fn the_bindgen_uses_leave_out_patches_and_generated_bindings() {
        let module = "mod generated { include!(\"ffi_bindings.rs\"); }\nfn f() -> u32 { generated::x_read() }";
        let used = bindgen_uses(&unit(&[
            ("ffi/mod.rs", module),
            ("patches/p.rs", "fn g() -> u32 { generated::patched() }"),
            (
                "ffi/ffi_bindings.rs",
                "fn h() -> u32 { generated::binding() }",
            ),
        ]));
        assert_eq!(used.names.keys().collect::<Vec<_>>(), ["x_read"]);
    }
}
