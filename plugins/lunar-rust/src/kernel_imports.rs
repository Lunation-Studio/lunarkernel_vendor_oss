// SPDX-License-Identifier: GPL-2.0

//! The facts and findings of the `kernel-imports` gate: which paths a Rust source names, read
//! before macro expansion. Every path that starts at the `kernel` crate counts, one per leaf of
//! a use tree, and so does `extern crate kernel`; so do the paths into `lunar::raw` and
//! `lunar::bindings` (raw bindings), into `lunar::unstable`, the kernel paths in the signatures of
//! unrestricted `pub` items (the public interface of the runtime provider), and the C types of
//! Rust's own `core::ffi`, which differ from the kernel's (`c_long` is `isize` in the kernel and
//! `i64` in `core::ffi`): a source that names them gets a `W-CORE-FFI` finding. lunar judges the
//! paths against the boundaries, budgets and entries.
//!
//! An item covers its own path and the paths below it: `kernel::sync::Arc` covers
//! `kernel::sync::Arc::new`. A glob (`kernel::time::*`) is the path of its module.

use std::ops::Range;

use crate::lexer::Token;
use crate::lexer::{
    is_ident,
    joined,
    matching, //
};

/// The crate that features may not name.
const KERNEL: &str = "kernel";
/// The crate that features name instead.
const LUNAR: &str = "lunar";
/// The lunar modules that hold raw bindings.
const RAW_MODULES: &[&str] = &["raw", "bindings"];
/// The lunar module whose interfaces may still change.
const UNSTABLE: &str = "unstable";
/// The crate whose C types code does not name.
const CORE: &str = "core";

/// The C types of `core::ffi` that the kernel defines differently or that lunar re-exports.
const C_TYPES: &[&str] = &[
    "c_char",
    "c_schar",
    "c_uchar",
    "c_short",
    "c_ushort",
    "c_int",
    "c_uint",
    "c_long",
    "c_ulong",
    "c_longlong",
    "c_ulonglong",
    "c_void",
];

/// The keywords that can stand right before a path (`*mut ::kernel::x`, `as ::kernel::x`,
/// `use ::kernel::x`); the path keywords `self`, `super`, `crate` and `Self` are segments and are
/// not listed.
const KEYWORDS: &[&str] = &[
    "as", "break", "const", "dyn", "else", "for", "if", "impl", "in", "let", "loop", "match",
    "move", "mut", "ref", "return", "static", "unsafe", "use", "where", "while", "yield",
];

/// One path, at the line of its last segment.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Site {
    pub line: usize,
    pub path: String,
}

impl Site {
    fn describe(&self) -> String {
        format!("{}: {}", self.line, self.path)
    }
}

/// Whether `tokens[at]` starts a path at the crate root: it is not the segment of a longer
/// path (`lunar::kernel`, `$crate::kernel`), a field or a macro variable.
fn at_crate_root(tokens: &[Token], at: usize) -> bool {
    let Some(previous) = at.checked_sub(1).map(|i| tokens[i].0.as_str()) else {
        return true;
    };
    match previous {
        "." | "$" => false,
        // `<T as Trait>::kernel` is qualified; `-> ::kernel`, `=> ::kernel`, `*mut ::kernel` and
        // `&'a ::kernel` start at the root.
        "::" => at.checked_sub(2).is_none_or(|i| {
            let before = tokens[i].0.as_str();
            let arrow = i > 0 && matches!(tokens[i - 1].0.as_str(), "-" | "=");
            let lifetime = i > 0 && tokens[i - 1].0 == "'";
            // `r#in::kernel` is a path below a module named `in`.
            let raw = i > 1 && tokens[i - 1].0 == "#" && tokens[i - 2].0 == "r";
            (KEYWORDS.contains(&before) && !raw)
                || lifetime
                || (!is_ident(before) && (before != ">" || arrow))
        }),
        _ => true,
    }
}

/// Paths rooted at crate `root` in `tokens[range]`, one per leaf of a use tree.
fn rooted_paths(tokens: &[Token], root: &str, range: Range<usize>) -> Vec<Site> {
    let token = |i: usize| {
        if (range.start..range.end).contains(&i) {
            tokens[i].0.as_str()
        } else {
            ""
        }
    };
    let mut sites = Vec::new();
    let mut i = range.start;
    while i < range.end {
        if token(i) == "extern" && token(i + 1) == "crate" && token(i + 2) == root {
            sites.push(Site {
                line: tokens[i + 2].1,
                path: root.to_string(),
            });
            i += 3;
        } else if token(i) == root
            && matches!(token(i + 1), "as" | ";" | "," | "}")
            && (token(i.wrapping_sub(1)) == "use"
                || (token(i.wrapping_sub(1)) == "::" && token(i.wrapping_sub(2)) == "use")
                || (matches!(token(i.wrapping_sub(1)), "{" | ",") && in_root_use_group(tokens, i))
                || (token(i.wrapping_sub(1)) == "::"
                    && matches!(token(i.wrapping_sub(2)), "{" | ",")
                    && in_root_use_group(tokens, i - 1)))
        {
            // `use kernel as k;`, `use ::kernel;` and `use {kernel as k, ::kernel, …};` name
            // the crate itself.
            sites.push(Site {
                line: tokens[i].1,
                path: root.to_string(),
            });
            i += 1;
        } else if token(i) == root && token(i + 1) == "::" && at_crate_root(tokens, i) {
            let line = tokens[i].1;
            i = tail(tokens, range.end, i + 2, root.to_string(), line, &mut sites);
        } else {
            i += 1;
        }
    }
    sites
}

/// Whether `tokens[at]` is an element of a brace group that starts a use tree at the crate
/// root (`use {…}`, `use ::{…}`, or a group nested directly in one), not below a path
/// (`use a::{…}`).
fn in_root_use_group(tokens: &[Token], at: usize) -> bool {
    let token = |i: usize| tokens.get(i).map_or("", |t| t.0.as_str());
    let mut depth = 0usize;
    let mut i = at;
    while i > 0 {
        i -= 1;
        match token(i) {
            "}" => depth += 1,
            "{" if depth > 0 => depth -= 1,
            "{" => {
                let previous = i.checked_sub(1).map_or("", token);
                if previous == "use"
                    || (previous == "::" && i.checked_sub(2).map_or("", token) == "use")
                {
                    return true;
                }
                if !matches!(previous, "{" | ",") {
                    return false;
                }
            }
            ";" if depth == 0 => return false,
            _ => {}
        }
    }
    false
}

/// Reads the rest of a path after `prefix::`, from `tokens[at]`, into `sites`; returns the
/// index after it.
fn tail(
    tokens: &[Token],
    end: usize,
    mut at: usize,
    mut prefix: String,
    mut line: usize,
    sites: &mut Vec<Site>,
) -> usize {
    let token = |i: usize| if i < end { tokens[i].0.as_str() } else { "" };
    loop {
        match token(at) {
            "{" => return group(tokens, end, at + 1, &prefix, line, sites),
            "*" => {
                sites.push(Site { line, path: prefix });
                return at + 1;
            }
            segment if is_ident(segment) => {
                prefix = format!("{prefix}::{segment}");
                line = tokens[at].1;
                at += 1;
                if token(at) == "::" {
                    at += 1;
                } else {
                    sites.push(Site { line, path: prefix });
                    return at;
                }
            }
            _ => {
                sites.push(Site { line, path: prefix });
                return at;
            }
        }
    }
}

/// Reads a use group after `prefix::{`, from `tokens[at]`; returns the index after its `}`.
fn group(
    tokens: &[Token],
    end: usize,
    mut at: usize,
    prefix: &str,
    line: usize,
    sites: &mut Vec<Site>,
) -> usize {
    let token = |i: usize| if i < end { tokens[i].0.as_str() } else { "" };
    while at < end {
        match token(at) {
            "}" => return at + 1,
            "," => at += 1,
            "self" | "*" => {
                sites.push(Site {
                    line: tokens[at].1,
                    path: prefix.to_string(),
                });
                at += 1;
            }
            "{" => at = group(tokens, end, at + 1, prefix, line, sites),
            segment if is_ident(segment) => {
                at = tail(tokens, end, at, prefix.to_string(), line, sites);
            }
            _ => at += 1,
        }
        if token(at) == "as" {
            at += 2;
        }
    }
    at
}

/// The token ranges of the signatures of unrestricted `pub` items: up to the body, the value of
/// a constant, the fields of a tuple struct, or the end of a field or a use declaration; and the
/// items of a public trait and the variants of a public enum, which are public with them.
fn public_signatures(tokens: &[Token]) -> Vec<Range<usize>> {
    let token = |i: usize| tokens.get(i).map_or("", |t| t.0.as_str());
    let mut spans: Vec<Range<usize>> = Vec::new();
    for start in 0..tokens.len() {
        if token(start) != "pub" || token(start + 1) == "(" {
            continue;
        }
        let keyword = item_keyword(tokens, start + 1);
        let (first, clause) = signature(tokens, start + 1, keyword);
        let end = clause.as_ref().map_or(first.end, |r| r.end);
        spans.push(start..first.end);
        spans.extend(clause);
        if token(end) == "{" && matches!(keyword, "trait" | "enum") {
            let close = matching(tokens, end);
            if keyword == "enum" {
                spans.push(end + 1..close);
            } else {
                let mut depth = 0usize;
                for at in end + 1..close {
                    match token(at) {
                        "(" | "[" | "{" => depth += 1,
                        ")" | "]" | "}" => depth = depth.saturating_sub(1),
                        "fn" | "type" | "const" if depth == 0 => {
                            let (first, clause) = signature(tokens, at, token(at));
                            spans.push(first);
                            spans.extend(clause);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    spans.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for span in spans {
        match merged.last_mut() {
            Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
            _ => merged.push(span),
        }
    }
    merged
}

/// The keyword of the item whose qualifiers start at `tokens[at]`: `fn` for `const unsafe fn`.
fn item_keyword(tokens: &[Token], mut at: usize) -> &str {
    let token = |i: usize| tokens.get(i).map_or("", |t| t.0.as_str());
    loop {
        match token(at) {
            "unsafe" | "async" | "extern" | "default" => at += 1,
            "const" if matches!(token(at + 1), "fn" | "unsafe" | "extern" | "async") => at += 1,
            literal if literal.starts_with('"') => at += 1,
            keyword => return keyword,
        }
    }
}

/// The signature of the item `keyword` from `tokens[from]`: one range, and a second for the
/// `where` clause after the private fields of a tuple struct. It ends before the body, the value
/// of a constant or static, the fields of a tuple struct, or at the end of a field or use
/// declaration. Angle brackets count at the outer level only, where `->` and `=>` are arrows.
fn signature(tokens: &[Token], from: usize, keyword: &str) -> (Range<usize>, Option<Range<usize>>) {
    let token = |i: usize| tokens.get(i).map_or("", |t| t.0.as_str());
    let is_use = keyword == "use";
    let is_value = matches!(keyword, "static" | "const");
    let is_tuple = matches!(keyword, "struct" | "union");
    // A field ends at its comma; in an item a comma outside brackets is in a where clause.
    let is_field = !matches!(
        keyword,
        "fn" | "struct"
            | "union"
            | "enum"
            | "trait"
            | "type"
            | "const"
            | "static"
            | "use"
            | "where"
    );
    let (mut depth, mut angle) = (0usize, 0usize);
    let mut end = from;
    while end < tokens.len() {
        let outer = depth == 0 && angle == 0;
        match token(end) {
            "<" if depth == 0 => angle += 1,
            ">" if depth == 0 && !matches!(token(end.wrapping_sub(1)), "-" | "=") => {
                angle = angle.saturating_sub(1);
            }
            "(" if is_tuple && outer => {
                let close = matching(tokens, end);
                let clause =
                    (token(close + 1) == "where").then(|| signature(tokens, close + 1, "where").0);
                return (from..end, clause);
            }
            "{" if !is_use && outer => break,
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => break,
            },
            ";" if depth == 0 => break,
            "," if outer && is_field => break,
            "=" if outer && is_value && token(end + 1) != ">" => break,
            _ => {}
        }
        end += 1;
    }
    (from..end, None)
}

/// The tokens of `source` with `::` joined and the raw identifier of `root` (`r#kernel`)
/// written as `root`, since it names the same crate.
fn rooted_tokens(source: &str, root: &str) -> Vec<Token> {
    let mut tokens = joined(source);
    let mut at = 0;
    while at + 2 < tokens.len() {
        if tokens[at].0 == "r" && tokens[at + 1].0 == "#" && tokens[at + 2].0 == root {
            tokens.drain(at..at + 2);
        }
        at += 1;
    }
    tokens
}

/// The kernel paths that the source of a feature names.
pub fn kernel_paths(source: &str) -> Vec<Site> {
    let tokens = rooted_tokens(source, KERNEL);
    rooted_paths(&tokens, KERNEL, 0..tokens.len())
}

/// The paths into `lunar::raw` and `lunar::bindings` that a source names.
pub fn raw_paths(source: &str) -> Vec<Site> {
    lunar_paths(source, RAW_MODULES)
}

fn lunar_paths(source: &str, modules: &[&str]) -> Vec<Site> {
    let tokens = rooted_tokens(source, LUNAR);
    rooted_paths(&tokens, LUNAR, 0..tokens.len())
        .into_iter()
        .filter(|site| {
            site.path
                .split("::")
                .nth(1)
                .is_some_and(|module| modules.contains(&module))
        })
        .collect()
}

/// The kernel paths in the signatures of the `pub` items of a source of the lunar crate.
pub fn public_kernel_paths(source: &str) -> Vec<Site> {
    let tokens = rooted_tokens(source, KERNEL);
    public_signatures(&tokens)
        .into_iter()
        .flat_map(|span| rooted_paths(&tokens, KERNEL, span))
        .collect()
}

/// The paths that name a C type of Rust's own `core::ffi` (`core::ffi::c_long`), which the kernel
/// defines differently; `core::ffi::CStr` and the other items do not count.
pub fn core_ffi_paths(source: &str) -> Vec<Site> {
    let tokens = rooted_tokens(source, CORE);
    rooted_paths(&tokens, CORE, 0..tokens.len())
        .into_iter()
        .filter(|site| {
            let segments: Vec<&str> = site.path.split("::").collect();
            matches!(segments.as_slice(), [_, "ffi", ty, ..] if C_TYPES.contains(ty))
        })
        .collect()
}

/// The paths into `lunar::unstable` that a source names.
pub fn unstable_paths(source: &str) -> Vec<Site> {
    lunar_paths(source, &[UNSTABLE])
}

/// The message of the `W-CORE-FFI` finding of the source `relative` with the `core::ffi` C type
/// paths `sites`, at the first of them, for the runtime provider when `provider`; `None` without
/// sites.
pub fn core_ffi_finding(relative: &str, sites: &[Site], provider: bool) -> Option<(usize, String)> {
    let first = sites.first()?;
    let instead = if provider {
        "crate::ffi or crate::prelude"
    } else {
        "lunar::ffi or lunar::prelude"
    };
    Some((
        first.line,
        format!(
            "{relative}: {} C type path(s) from Rust's core::ffi, whose c_long and c_ulong are not the kernel's; name them through {instead}: {}",
            sites.len(),
            sites
                .iter()
                .map(Site::describe)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(sites: Vec<Site>) -> Vec<String> {
        sites.into_iter().map(|s| s.path).collect()
    }

    #[test]
    fn kernel_paths_count_each_leaf_of_a_use_tree() {
        let source = r#"
use kernel::{
    prelude::*,
    sync::{Arc, self as s},
    task::Task as T, //
};
extern crate kernel;
fn f() -> ::kernel::error::Result { kernel::c_str!("kernel::x"); Ok(()) }
const NODE: &core::ffi::CStr = c"kernel::ignored";
use kernel as k;
use ::kernel;
macro_rules! m { () => ::kernel::bar!() }
"#;
        assert_eq!(
            paths(kernel_paths(source)),
            [
                "kernel::prelude",
                "kernel::sync::Arc",
                "kernel::sync",
                "kernel::task::Task",
                "kernel",
                "kernel::error::Result",
                "kernel::c_str",
                "kernel",
                "kernel",
                "kernel::bar",
            ]
        );
    }

    #[test]
    fn c_literals_are_not_import_paths() {
        let source = r##"
const COOKED: &core::ffi::CStr = c"kernel::x \" core::ffi::c_long";
const RAW: &core::ffi::CStr = cr#"kernel::x " core::ffi::c_uint"#;
"##;
        assert!(kernel_paths(source).is_empty());
        assert!(core_ffi_paths(source).is_empty());
    }

    #[test]
    fn a_grouped_crate_alias_is_a_kernel_path() {
        let source = "use {kernel as k, core::mem};\nuse ::{core::ptr, kernel};\n\
                      use {::kernel as k2};\nuse lunar::{kernel as lk};\n\
                      use {::r#kernel as k3};\nuse r#kernel as k4;\n\
                      fn f() { let kernel = 1; S { kernel }; r#kernel::x(); r#in::kernel::y(); }\n";
        assert_eq!(
            paths(kernel_paths(source)),
            [
                "kernel",
                "kernel",
                "kernel",
                "kernel",
                "kernel",
                "kernel::x"
            ]
        );
    }

    #[test]
    fn kernel_paths_skip_other_crates_comments_and_literals() {
        let source = r#"
// kernel::task::Task
/* kernel::sync */
use lunar::kernel::x;
use lunar::{kernel as k};
use crate::kernel::y;
use super::kernel::z;
fn f(kernel: u32) -> u32 { self.kernel; $kernel::x; <T as Tr>::kernel::q; kernel }
const S: &str = "kernel::sync";
"#;
        assert!(
            kernel_paths(source).is_empty(),
            "{:?}",
            kernel_paths(source)
        );
    }

    #[test]
    fn kernel_paths_after_keywords_start_at_the_root() {
        let source = "fn f(p: *mut ::kernel::A, q: *const ::kernel::B) -> &'static dyn ::kernel::C {\n    let x = y as ::kernel::D;\n    return ::kernel::E;\n}\nimpl ::kernel::F for G {}\nuse ::kernel::G;\nfn h<'a>(x: &'a ::kernel::H, y: &'_ ::kernel::I) {}\n";
        assert_eq!(
            paths(kernel_paths(source)),
            [
                "kernel::A",
                "kernel::B",
                "kernel::C",
                "kernel::D",
                "kernel::E",
                "kernel::F",
                "kernel::G",
                "kernel::H",
                "kernel::I",
            ]
        );
        // Path keywords and raw identifiers are segments of a longer path.
        assert!(kernel_paths("use self::kernel::a;\nuse super::kernel::b;\nfn f() { $crate::kernel::c(); Self::kernel::d(); r#in::kernel::e(); }\n").is_empty());
    }

    #[test]
    fn core_ffi_paths_find_the_c_types_only() {
        let source = r#"
use core::ffi::{c_int, CStr};
use core::{
    ffi::c_ulong,
    ptr, //
};
use core::ffi::c_char as cc;
fn f(p: *mut ::core::ffi::c_void) -> core::ffi::c_long { 0 }
macro_rules! m { () => { $p as *const () as *mut ::core::ffi::c_void } }
// core::ffi::c_int
const S: &str = "core::ffi::c_int";
use crate::ffi::c_int;
use lunar::ffi::c_long;
use ::core::ffi::c_uint;
fn h<'a>(x: &'a ::core::ffi::c_char) -> usize { core::ffi::c_ulong::MAX as usize }
fn g() -> lunar::core::ffi::c_int { crate::core::ffi::c_uint::MAX; core::ffi::CStr::from_bytes_until_nul(b"\0"); core::ptr::null::<u8>(); }
"#;
        assert_eq!(
            paths(core_ffi_paths(source)),
            [
                "core::ffi::c_int",
                "core::ffi::c_ulong",
                "core::ffi::c_char",
                "core::ffi::c_void",
                "core::ffi::c_long",
                "core::ffi::c_void",
                "core::ffi::c_uint",
                "core::ffi::c_char",
                "core::ffi::c_ulong::MAX",
            ]
        );
    }

    #[test]
    fn core_ffi_c_types_are_lints_in_features_and_in_lunar() {
        let source =
            "use lunar::ffi::c_int;\nfn f(_: core::ffi::c_long, _: *mut ::core::ffi::c_void) {}\n";
        let sites = core_ffi_paths(source);
        assert_eq!(
            core_ffi_finding("main.rs", &sites, false),
            Some((
                2,
                "main.rs: 2 C type path(s) from Rust's core::ffi, whose c_long and c_ulong are not the kernel's; name them through lunar::ffi or lunar::prelude: 2: core::ffi::c_long, 2: core::ffi::c_void".to_string()
            ))
        );
        let (_, lunar) = core_ffi_finding("main.rs", &sites, true).unwrap();
        assert!(
            lunar.starts_with("main.rs: 2 C type path(s) from Rust's core::ffi, whose c_long and c_ulong are not the kernel's; name them through crate::ffi or crate::prelude"),
            "{lunar}"
        );
        let sites = core_ffi_paths("use lunar::ffi::c_int;\n");
        assert_eq!(core_ffi_finding("main.rs", &sites, false), None);
    }

    #[test]
    fn raw_paths_find_lunar_raw_and_bindings_in_groups() {
        let source = "use lunar::{prelude::*, bindings, raw::Opaque};\nfn f() { lunar::bindings::foo(); lunar::task::current(); }\n";
        assert_eq!(
            paths(raw_paths(source)),
            [
                "lunar::bindings",
                "lunar::raw::Opaque",
                "lunar::bindings::foo"
            ]
        );
    }

    #[test]
    fn public_signatures_stop_at_bodies_values_and_private_fields() {
        let source = r#"
pub use kernel::{error::Error, time::*};
pub(crate) use kernel::hidden::A;
pub fn f(a: kernel::ffi::c_long) -> kernel::prelude::Result<()> where T: kernel::B { kernel::body(); }
pub const C: kernel::ffi::c_int = kernel::value();
pub type J = kernel::ffi::c_ulong;
pub struct Private(kernel::types::Opaque<u8>);
pub struct Named { pub open: kernel::Open, closed: kernel::Closed }
pub trait M: kernel::Module {}
fn private(a: kernel::Private) {}
pub fn g<T, U>(x: kernel::G1) -> Result<kernel::G2, kernel::G3> where T: A, U: kernel::G4 {}
pub type Map = BTreeMap<u8, kernel::G5>;
pub trait Tr { fn m(&self) -> kernel::T1 { kernel::body() } type A: kernel::T2; }
pub enum E { A(kernel::E1), B { x: kernel::E2 } }
pub struct W<T>(T) where T: kernel::W1;
pub struct D<const N: usize = { 1 }>(u8, kernel::Hidden);
"#;
        assert_eq!(
            paths(public_kernel_paths(source)),
            [
                "kernel::error::Error",
                "kernel::time",
                "kernel::ffi::c_long",
                "kernel::prelude::Result",
                "kernel::B",
                "kernel::ffi::c_int",
                "kernel::ffi::c_ulong",
                "kernel::Open",
                "kernel::Module",
                "kernel::G1",
                "kernel::G2",
                "kernel::G3",
                "kernel::G4",
                "kernel::G5",
                "kernel::T1",
                "kernel::T2",
                "kernel::E1",
                "kernel::E2",
                "kernel::W1",
            ]
        );
    }
}
