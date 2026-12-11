// SPDX-License-Identifier: GPL-2.0

//! `W-LUNAR-PREFIX`: names local to a feature that carry a `lunar_` prefix.
//!
//! Only names that the whole kernel or user space shares keep the product prefix: module names,
//! exported and other non-static C symbols, `#[no_mangle]` Rust symbols, Kconfig symbols, uapi,
//! and the headers a feature installs. The scan reads none of those. In every feature directory
//! it reports:
//!
//! - a regular file whose name starts with `lunar_` (directories carry object names and are not
//!   checked);
//! - in each `.c` file, a name starting with `lunar_` or `LUNAR_` that the file defines for
//!   itself: a file-scope or function-local `static` function or variable (the declared
//!   identifier, not its type: `static struct lunar_x *y;` declares `y`; `static
//!   DEFINE_MUTEX(x);` and the like declare their name argument, the last one for `*PER_CPU*`),
//!   a struct, union or enum tag the file defines, and a `#define`;
//! - in the Rust sources of a feature other than the runtime provider (not the generated bindgen
//!   output): an item (`fn`, `static`, `const`, `type`, `struct`, `enum`, `union`, `trait`,
//!   `mod`, `macro_rules!`) or `let` binding named `lunar_*`, a `const` or `static` named
//!   `LUNAR_*`, and a type named `Lunar` followed by an uppercase letter. Items with
//!   `#[no_mangle]` or `#[export_name]`, `#[trace_event]`, `#[lunar::c_fn]` and native `#[lunar::export]` functions, foreign items of `extern`
//!   blocks and items directly in a trait `impl` (the trait names them) are not reported, and nothing inside a macro
//!   invocation or a `macro_rules!` body is read.
//!
//! A C name is not reported when it is not the file's own to choose:
//!
//! - an argument that a macro can turn into a user-visible name ([`stringified`]): the first
//!   argument of the kernel's parameter and attribute macros, which they stringify (a later one,
//!   such as the variable of `module_param_named`, is a plain C name), every argument of
//!   `__stringify`, and an argument that a function-like macro of the file applies `#` to or
//!   passes on in one of those places; for the attribute macros also `<name>_show` and
//!   `<name>_store`, which they paste from their first argument;
//! - a header (`.h`) of the feature names it too;
//! - it starts with a symbol prefix that the build checks ([`SYMBOL_PREFIXES`]);
//! - for a `#define`: it sits alone inside `#ifndef NAME` … `#endif` (a fallback for a value
//!   the build passes with `-D`), it follows `#undef NAME` (it replaces a header's macro), or an
//!   `#include` lies between it and a later `#undef NAME` (an included header reads it).
//!
//! One finding per name and file, at its first line.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};
use std::ops::Range;
use std::path::Path;

use crate::lexer::{
    is_ident,
    joined,
    matching, //
};
use crate::unsafe_source::is_generated_binding;

/// Prefixes of global symbols that the build recognizes by name; a name with one keeps it.
pub const SYMBOL_PREFIXES: &[&str] =
    &["lunar_rust_vh_", "lunar_rust_export_", "lunar_rust_helper_"];

/// The positions of the arguments of a call that a macro can turn into a user-visible name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Positions {
    at: BTreeSet<usize>,
    /// Every position from this one on (`__stringify`, `#__VA_ARGS__`).
    from: Option<usize>,
}

impl Positions {
    fn contains(&self, position: usize) -> bool {
        self.at.contains(&position) || self.from.is_some_and(|from| position >= from)
    }

    fn is_empty(&self) -> bool {
        self.at.is_empty() && self.from.is_none()
    }

    /// Adds the positions of `other`; whether that added any.
    fn merge(&mut self, other: &Positions) -> bool {
        let before = (self.at.len(), self.from);
        self.at.extend(other.at.iter().copied());
        self.from = match (self.from, other.from) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        (self.at.len(), self.from) != before
    }
}

/// The arguments that the kernel macro `name` can turn into a user-visible name: the first one,
/// the name, of a module or core parameter macro or a sysfs attribute macro, and every one of
/// `__stringify`. `None` for any other macro.
pub fn stringified(name: &str) -> Option<Positions> {
    if name == "__stringify" {
        return Some(Positions {
            at: BTreeSet::new(),
            from: Some(0),
        });
    }
    let named = name.starts_with("module_param")
        || name == "MODULE_PARM_DESC"
        || name.starts_with("core_param")
        || name.starts_with("__ATTR")
        || name.starts_with("DEVICE_ATTR")
        || ["_ATTR_RO", "_ATTR_RW", "_ATTR_WO", "_ATTR_ADMIN"]
            .iter()
            .any(|part| name.contains(part));
    named.then(|| Positions {
        at: BTreeSet::from([0]),
        from: None,
    })
}

/// The prefix that `name` carries, if any: `lunar_`, or `LUNAR_` when `upper` admits it.
fn prefix(name: &str, upper: bool) -> Option<&'static str> {
    if name.starts_with("lunar_") {
        Some("lunar_")
    } else if upper && name.starts_with("LUNAR_") {
        Some("LUNAR_")
    } else {
        None
    }
}

/// One C token: its text (string, character and number literals become `""`, `''` and `0`),
/// line, byte range, and the preprocessor directive it belongs to.
struct CToken {
    text: String,
    line: usize,
    start: usize,
    end: usize,
    directive: Option<usize>,
}

/// The tokens of C source `source`, without comments. A directive starts at a `#` that is the
/// first token of a line and runs to the end of the line, across escaped newlines and comments.
fn c_tokens(source: &str) -> Vec<CToken> {
    let b = source.as_bytes();
    let mut result = Vec::new();
    let (mut i, mut line) = (0, 1);
    let mut first = true;
    let mut directive: Option<usize> = None;
    let mut directives = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\\' && b.get(i + 1) == Some(&b'\n') {
            i += 2;
            line += 1;
            continue;
        }
        if c == b'\\' && b.get(i + 1) == Some(&b'\r') && b.get(i + 2) == Some(&b'\n') {
            i += 3;
            line += 1;
            continue;
        }
        if c == b'\n' {
            i += 1;
            line += 1;
            first = true;
            directive = None;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                if b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(b.len());
            continue;
        }
        if c == b'#' && first {
            directives += 1;
            directive = Some(directives);
        }
        first = false;
        let (start, at) = (i, line);
        let text = if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            source[start..i].to_string()
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            while i < b.len()
                && (b[i].is_ascii_alphanumeric()
                    || b[i] == b'_'
                    || b[i] == b'.'
                    || (matches!(b[i], b'+' | b'-')
                        && matches!(b[i - 1], b'e' | b'E' | b'p' | b'P')))
            {
                i += 1;
            }
            "0".to_string()
        } else if c == b'"' || c == b'\'' {
            i += 1;
            while i < b.len() && b[i] != c && b[i] != b'\n' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    if b[i + 1] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            if c == b'"' { "\"\"" } else { "''" }.to_string()
        } else if c == b'#' && b.get(i + 1) == Some(&b'#') {
            i += 2;
            "##".to_string()
        } else if b[i..].starts_with(b"...") {
            i += 3;
            "...".to_string()
        } else {
            let width = source[i..].chars().next().map_or(1, char::len_utf8);
            i += width;
            source[start..i].to_string()
        };
        result.push(CToken {
            text,
            line: at,
            start,
            end: i,
            directive,
        });
    }
    result
}

/// The index of the bracket that closes the one at `s[open]`, or the end of `s`.
fn close(s: &[&str], open: usize) -> usize {
    let mut depth = 0usize;
    for (at, token) in s.iter().enumerate().skip(open) {
        match *token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    s.len()
}

/// The arguments of the call whose `(` is `s[open]`: one index range per argument.
fn arguments(s: &[&str], open: usize) -> Vec<Range<usize>> {
    let end = close(s, open);
    let mut result = Vec::new();
    let (mut from, mut at) = (open + 1, open + 1);
    while at < end {
        match s[at] {
            "(" | "[" | "{" => at = close(s, at) + 1,
            "," => {
                result.push(from..at);
                at += 1;
                from = at;
            }
            _ => at += 1,
        }
    }
    if from < end || !result.is_empty() {
        result.push(from..end.min(s.len()));
    }
    result
}

/// Qualifiers and attributes that a declaration may carry anywhere among its specifiers.
const QUALIFIERS: &[&str] = &[
    "const",
    "volatile",
    "restrict",
    "inline",
    "register",
    "extern",
    "noinline",
    "notrace",
    "asmlinkage",
    "_Noreturn",
    "_Thread_local",
    "thread_local",
];

/// Type operators whose parenthesized operand names a type: `typeof(x) y` declares `y`.
const TYPEOF: &[&str] = &[
    "typeof",
    "typeof_unqual",
    "__typeof__",
    "__typeof",
    "_Atomic",
];

fn is_qualifier(token: &str) -> bool {
    (token.starts_with("__") && !TYPEOF.contains(&token)) || QUALIFIERS.contains(&token)
}

/// The index after the qualifiers and attributes (with their arguments) at `s[at]`.
fn skip_qualifiers(s: &[&str], mut at: usize) -> usize {
    while at < s.len() && is_qualifier(s[at]) {
        at += 1;
        if s.get(at) == Some(&"(") {
            at = close(s, at) + 1;
        }
    }
    at
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Declared {
    Function,
    Variable,
}

impl Declared {
    fn label(self) -> &'static str {
        match self {
            Declared::Function => "static function",
            Declared::Variable => "static variable",
        }
    }
}

/// The names that the `static` declaration at `s[at]` declares, as indices into `s`: the
/// declarators, not the types, through pointers, arrays, function and function-pointer
/// declarators, initializers and attributes. A `static` followed by a macro call before any
/// type (`static DEFINE_MUTEX(lock);`) declares the macro's name argument: the first one, or the
/// last for `*PER_CPU*`.
fn static_declaration(s: &[&str], at: usize) -> Vec<(usize, Declared)> {
    let mut found = Vec::new();
    let mut typed = false;
    let mut k = at + 1;
    loop {
        k = skip_qualifiers(s, k);
        let Some(&token) = s.get(k) else {
            return found;
        };
        // Where the declarator ends: after its name and suffixes.
        let mut end;
        match token {
            "struct" | "union" | "enum" => {
                typed = true;
                k = skip_qualifiers(s, k + 1);
                if s.get(k).is_some_and(|t| is_ident(t)) {
                    k += 1;
                }
                k = skip_qualifiers(s, k);
                if s.get(k) == Some(&"{") {
                    k = close(s, k) + 1;
                }
                continue;
            }
            "*" => {
                typed = true;
                k += 1;
                continue;
            }
            "(" => {
                // A parenthesized declarator: `(*name)(..)`, `(*name[4])(..)` or `(name)`.
                let inner = close(s, k);
                let pointer = s[k..inner].contains(&"*");
                if let Some(name) = (k + 1..inner).find(|&n| is_ident(s[n]) && !is_qualifier(s[n]))
                {
                    let function = !pointer && s.get(inner + 1) == Some(&"(");
                    let kind = if function {
                        Declared::Function
                    } else {
                        Declared::Variable
                    };
                    found.push((name, kind));
                }
                end = inner + 1;
            }
            t if TYPEOF.contains(&t) => {
                typed = true;
                k += 1;
                if s.get(k) == Some(&"(") {
                    k = close(s, k) + 1;
                }
                continue;
            }
            t if is_ident(t) => {
                let next = skip_qualifiers(s, k + 1);
                let after = s.get(next).copied().unwrap_or("");
                if after == "(" && s.get(next + 1) == Some(&"*") {
                    // `int (*name)(..)`: `t` is the type.
                    typed = true;
                    k += 1;
                    continue;
                }
                if after == "(" && !typed {
                    let arguments = arguments(s, next);
                    let argument = if t.contains("PER_CPU") {
                        arguments.last()
                    } else {
                        arguments.first()
                    };
                    if let Some(range) =
                        argument.filter(|range| range.len() == 1 && is_ident(s[range.start]))
                    {
                        found.push((range.start, Declared::Variable));
                    }
                    return found;
                }
                if is_ident(after) || after == "*" {
                    typed = true;
                    k += 1;
                    continue;
                }
                let kind = if after == "(" {
                    Declared::Function
                } else {
                    Declared::Variable
                };
                found.push((k, kind));
                end = next;
            }
            _ => return found,
        }
        // Array and parameter suffixes, then attributes.
        while matches!(s.get(end), Some(&"[") | Some(&"(")) {
            end = skip_qualifiers(s, close(s, end) + 1);
        }
        end = skip_qualifiers(s, end);
        match s.get(end) {
            Some(&"{") | None => return found,
            Some(&"=") | Some(&":") => {
                while end < s.len() && !matches!(s[end], "," | ";") {
                    end = match s[end] {
                        "(" | "[" | "{" => close(s, end) + 1,
                        ")" | "]" | "}" => return found,
                        _ => end + 1,
                    };
                }
            }
            _ => {}
        }
        if s.get(end) == Some(&",") {
            k = end + 1;
        } else {
            return found;
        }
    }
}

/// A `#define` of a C file: the directive's index, the name's token, and for a function-like
/// macro its parameters (`__VA_ARGS__` for `...`) with the index of the variadic one, and its
/// body.
struct Define {
    directive: usize,
    name: usize,
    params: Option<(Vec<String>, Option<usize>)>,
    body: Range<usize>,
}

/// The `lunar_`/`LUNAR_` names that C file `source` defines for itself, each with its first
/// line and what it is; `shared` holds the identifiers of the feature's headers.
fn c_names(source: &str, shared: &BTreeSet<String>) -> Vec<(String, usize, String)> {
    let tokens = c_tokens(source);
    let text: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
    // The directives as token ranges, in order.
    let mut directives: Vec<Range<usize>> = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if let Some(id) = token.directive {
            match directives.last_mut() {
                Some(range) if tokens[range.start].directive == Some(id) => range.end = at + 1,
                _ => directives.push(at..at + 1),
            }
        }
    }
    let keyword = |d: &Range<usize>| text.get(d.start + 1).copied().filter(|_| d.len() > 1);
    let operand = |d: &Range<usize>| text.get(d.start + 2).copied().filter(|_| d.len() > 2);
    let mut defines = Vec::new();
    for (index, d) in directives.iter().enumerate() {
        if keyword(d) != Some("define") || !operand(d).is_some_and(is_ident) {
            continue;
        }
        let name = d.start + 2;
        let open = name + 1;
        let function = open < d.end && text[open] == "(" && tokens[open].start == tokens[name].end;
        let (params, body) = if function {
            let end = close(&text[..d.end], open);
            let mut params: Vec<String> = Vec::new();
            let mut variadic = None;
            for (at, token) in text.iter().enumerate().take(end.min(d.end)).skip(open + 1) {
                if is_ident(token) {
                    params.push(token.to_string());
                } else if *token == "..." {
                    // `name...` names the variadic arguments; a bare `...` is `__VA_ARGS__`.
                    if !is_ident(text[at - 1]) {
                        params.push("__VA_ARGS__".to_string());
                    }
                    variadic = params.len().checked_sub(1);
                }
            }
            (Some((params, variadic)), (end + 1).min(d.end)..d.end)
        } else {
            (None, open..d.end)
        };
        defines.push(Define {
            directive: index,
            name,
            params,
            body,
        });
    }

    // The parameters that each function-like macro of the file stringifies, with `#` or by
    // passing them to a stringified argument of another macro.
    let mut user: BTreeMap<&str, Positions> = BTreeMap::new();
    let positions = |user: &BTreeMap<&str, Positions>, name: &str| {
        stringified(name).or_else(|| user.get(name).cloned())
    };
    loop {
        let mut changed = false;
        for define in &defines {
            let Some((params, variadic)) = &define.params else {
                continue;
            };
            let body = &text[define.body.clone()];
            let mut found = Positions::default();
            let mut mark = |param: &str| {
                if let Some(index) = params.iter().position(|p| p == param) {
                    if Some(index) == *variadic {
                        found.from = Some(index);
                    } else {
                        found.at.insert(index);
                    }
                }
            };
            for at in 0..body.len().saturating_sub(1) {
                if body[at] == "#" {
                    mark(body[at + 1]);
                }
                if body[at + 1] != "(" || !is_ident(body[at]) || (at > 0 && body[at - 1] == "#") {
                    continue;
                }
                let Some(called) = positions(&user, body[at]) else {
                    continue;
                };
                for (index, range) in arguments(body, at + 1).into_iter().enumerate() {
                    if called.contains(index) {
                        body[range].iter().for_each(|t| mark(t));
                    }
                }
            }
            // Two definitions of one macro (#ifdef branches, #undef) count together, so that
            // the positions only grow and the loop ends.
            let name = text[define.name];
            if !found.is_empty() && user.entry(name).or_default().merge(&found) {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Identifiers that a stringifying macro may turn into a user-visible name.
    let code: Vec<usize> = (0..tokens.len())
        .filter(|&at| tokens[at].directive.is_none())
        .collect();
    let mut sequences: Vec<Vec<&str>> = vec![code.iter().map(|&at| text[at]).collect()];
    sequences.extend(directives.iter().map(|d| text[d.clone()].to_vec()));
    let mut exempt: BTreeSet<String> = BTreeSet::new();
    for s in &sequences {
        for at in 0..s.len().saturating_sub(1) {
            let name = s[at];
            if s[at + 1] != "(" {
                continue;
            }
            let Some(called) = positions(&user, name) else {
                continue;
            };
            let args = arguments(s, at + 1);
            for (index, range) in args.iter().enumerate() {
                if called.contains(index) {
                    exempt.extend(
                        s[range.clone()]
                            .iter()
                            .filter(|t| is_ident(t))
                            .map(|t| t.to_string()),
                    );
                }
            }
            let first = args
                .first()
                .filter(|first| first.len() == 1 && is_ident(s[first.start]));
            if let Some(first) = first.filter(|_| name.contains("ATTR") && called.contains(0)) {
                exempt.insert(format!("{}_show", s[first.start]));
                exempt.insert(format!("{}_store", s[first.start]));
            }
        }
    }
    let kept = |name: &str| {
        exempt.contains(name)
            || shared.contains(name)
            || SYMBOL_PREFIXES.iter().any(|p| name.starts_with(p))
    };

    let mut found: Vec<(String, usize, String)> = Vec::new();
    let mut report = |name: &str, line: usize, what: &str| {
        if let Some(prefix) = prefix(name, true).filter(|_| !kept(name)) {
            found.push((
                name.to_string(),
                line,
                format!("{what} {name} starts with {prefix}"),
            ));
        }
    };

    // Macros.
    let is = |index: usize, word: &str, name: &str| {
        directives
            .get(index)
            .is_some_and(|d| keyword(d) == Some(word) && operand(d) == Some(name))
    };
    for define in &defines {
        let name = text[define.name];
        let index = define.directive;
        let alone = index > 0
            && directives[index - 1].end == directives[index].start
            && directives.get(index + 1).is_some_and(|next| {
                directives[index].end == next.start && keyword(next) == Some("endif")
            });
        let guarded = is(index.wrapping_sub(1), "ifndef", name) || {
            // `#if !defined(NAME)` or `#if !defined NAME`.
            index > 0 && {
                let d = &directives[index - 1];
                let words: Vec<&str> = text[d.start + 1..d.end]
                    .iter()
                    .copied()
                    .filter(|t| !matches!(*t, "(" | ")"))
                    .collect();
                words == ["if", "!", "defined", name]
            }
        };
        let fallback = alone && guarded;
        let replaces = (0..index).any(|j| is(j, "undef", name));
        let read = (index + 1..directives.len()).any(|j| {
            is(j, "undef", name)
                && (index + 1..j).any(|m| keyword(&directives[m]) == Some("include"))
        });
        if !(fallback || replaces || read) {
            report(name, tokens[define.name].line, "macro");
        }
    }

    // Static functions and variables, and tags, outside directives.
    let s: Vec<&str> = code.iter().map(|&at| text[at]).collect();
    for at in 0..s.len() {
        match s[at] {
            "static" if at == 0 || s[at - 1] != "[" => {
                for (name, kind) in static_declaration(&s, at) {
                    report(s[name], tokens[code[name]].line, kind.label());
                }
            }
            "struct" | "union" | "enum" => {
                let tag = skip_qualifiers(&s, at + 1);
                if s.get(tag).is_some_and(|t| is_ident(t) && !is_qualifier(t))
                    && s.get(skip_qualifiers(&s, tag + 1)) == Some(&"{")
                {
                    report(s[tag], tokens[code[tag]].line, &format!("{} tag", s[at]));
                }
            }
            _ => {}
        }
    }
    found
}

/// The `lunar_`-prefixed names that Rust source `source` gives its own items and bindings, each
/// with its line and what it is.
fn rust_names(source: &str) -> Vec<(String, usize, String)> {
    let t = joined(source);
    let s = |i: usize| t.get(i).map_or("", |(token, _)| token.as_str());
    let mut found: Vec<(String, usize, String)> = Vec::new();
    let mut report = |at: usize, what: &str, upper: bool, typed: bool| {
        let name = s(at);
        let lunar = prefix(name, upper).or_else(|| {
            (typed
                && name
                    .strip_prefix("Lunar")
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase())))
            .then_some("Lunar")
        });
        if let Some(prefix) = lunar {
            found.push((
                name.to_string(),
                t[at].1,
                format!("{what} {name} starts with {prefix}"),
            ));
        }
    };
    // Whether the next item names a shared symbol or trace event.
    let mut symbol = false;
    // For each open brace, whether it is the body of a trait `impl`.
    let mut braces: Vec<bool> = Vec::new();
    let mut trait_body: Option<usize> = None;
    let mut i = 0;
    while i < t.len() {
        let token = s(i);
        match token {
            "#" if s(i + 1) == "[" || (s(i + 1) == "!" && s(i + 2) == "[") => {
                let open = if s(i + 1) == "[" { i + 1 } else { i + 2 };
                let end = matching(&t, open);
                if open == i + 1 {
                    let first = open + 1;
                    let name = match (s(first), s(first + 1), s(first + 2)) {
                        ("::", "lunar", "::") => first + 3,
                        ("lunar", "::", _) => first + 2,
                        _ => first,
                    };
                    symbol |= s(name) == "trace_event" && matches!(s(name + 1), "(" | "]");
                    // A native export without `symbol = ..` and a `#[lunar::c_fn]` target are
                    // C symbols under their Rust names.
                    let inner = &t[open..end.min(t.len())];
                    symbol |= name != first
                        && (s(name) == "c_fn"
                            || (s(name) == "export"
                                && !inner.iter().any(|(word, _)| word == "symbol")))
                        && matches!(s(name + 1), "(" | "]");
                    symbol |= t[open..end.min(t.len())]
                        .iter()
                        .any(|(word, _)| word == "no_mangle" || word == "export_name");
                }
                i = end + 1;
                continue;
            }
            "macro_rules" if s(i + 1) == "!" && is_ident(s(i + 2)) => {
                report(i + 2, "macro_rules!", false, false);
                i = if matches!(s(i + 3), "(" | "[" | "{") {
                    matching(&t, i + 3) + 1
                } else {
                    i + 3
                };
                continue;
            }
            "!" if i > 0
                && is_ident(s(i - 1))
                && !matches!(
                    s(i - 1),
                    "if" | "while" | "match" | "return" | "in" | "break"
                )
                && matches!(s(i + 1), "(" | "[" | "{") =>
            {
                if s(i - 1) == "import" {
                    symbol = false;
                }
                i = matching(&t, i + 1) + 1;
                continue;
            }
            "extern" => {
                let open = if s(i + 1).starts_with('"') {
                    i + 2
                } else {
                    i + 1
                };
                if s(open) == "{" {
                    // Foreign items name symbols defined elsewhere.
                    symbol = false;
                    i = matching(&t, open) + 1;
                    continue;
                }
            }
            "impl" => {
                let mut j = i + 1;
                let mut of_trait = false;
                while j < t.len() && !matches!(s(j), "{" | ";") {
                    if matches!(s(j), "(" | "[") {
                        j = matching(&t, j) + 1;
                        continue;
                    }
                    if s(j) == "for" && s(j + 1) != "<" {
                        of_trait = true;
                    }
                    j += 1;
                }
                if of_trait && s(j) == "{" {
                    trait_body = Some(j);
                }
            }
            "{" => {
                braces.push(trait_body == Some(i));
                symbol = false;
            }
            "}" => {
                braces.pop();
                symbol = false;
            }
            ";" => symbol = false,
            "fn" | "static" | "const" | "type" | "struct" | "enum" | "union" | "trait" | "mod"
            | "let" => {
                let exempt = symbol || braces.last() == Some(&true);
                if token != "let" {
                    symbol = false;
                }
                if !exempt {
                    match token {
                        "fn" if is_ident(s(i + 1)) => report(i + 1, "fn", false, false),
                        "static" => {
                            let at = if s(i + 1) == "mut" { i + 2 } else { i + 1 };
                            if s(at + 1) == ":" {
                                report(at, "static", true, false);
                            }
                        }
                        "const"
                            if !matches!(i.checked_sub(1).map_or("", s), "*" | "raw")
                                && s(i + 2) == ":" =>
                        {
                            report(i + 1, "const", true, false);
                        }
                        "type" | "struct" | "enum" | "trait" if is_ident(s(i + 1)) => {
                            report(i + 1, token, false, true);
                        }
                        "union" if matches!(s(i + 2), "{" | "<" | "where") => {
                            report(i + 1, "union", false, true);
                        }
                        "mod" if is_ident(s(i + 1)) => report(i + 1, "mod", false, false),
                        "let" => {
                            // Every binding of the pattern, up to its type or initializer:
                            // `let (a, mut b)`, `let Some(x)`, `let S { f: x, y, .. }`.
                            let mut depth = 0usize;
                            let mut at = i + 1;
                            while at < t.len() {
                                let token = s(at);
                                // A macro in the pattern takes its input as tokens.
                                if is_ident(token)
                                    && s(at + 1) == "!"
                                    && matches!(s(at + 2), "(" | "[" | "{")
                                {
                                    at = matching(&t, at + 2) + 1;
                                    continue;
                                }
                                match token {
                                    "(" | "[" | "{" => depth += 1,
                                    ")" | "]" | "}" if depth == 0 => break,
                                    ")" | "]" | "}" => depth -= 1,
                                    "=" | ";" | ":" | "else" if depth == 0 => break,
                                    _ => {}
                                }
                                if is_ident(token)
                                    && !matches!(token, "mut" | "ref" | "box")
                                    && token.starts_with(|c: char| c.is_lowercase() || c == '_')
                                    && !matches!(s(at + 1), "(" | "{" | "::" | "!")
                                    // `f: x` in a struct pattern names field `f`.
                                    && !(depth > 0 && s(at + 1) == ":")
                                    && !matches!(at.checked_sub(1).map_or("", s), "::" | ".")
                                {
                                    report(at, "let binding", false, false);
                                }
                                at += 1;
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// The identifiers of a feature header that a C file of the feature may share: every
/// identifier except the parameter names of the header's function declarations, which name
/// nothing outside them. Macro bodies count whole, since they expand in the C files.
fn header_names(source: &str) -> BTreeSet<String> {
    let tokens = c_tokens(source);
    let text = |i: usize| tokens.get(i).map_or("", |t| t.text.as_str());
    let mut names = BTreeSet::new();
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate() {
        if token.directive.is_some() {
            if is_ident(&token.text) {
                names.insert(token.text.clone());
            }
            continue;
        }
        match token.text.as_str() {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            name if is_ident(name) => {
                let previous = at.checked_sub(1).map_or("", text);
                // `(*name)` at the outer level declares a function pointer; inside a parameter
                // list it names a callback parameter.
                let pointer =
                    previous == "*" && at.checked_sub(2).map_or("", text) == "(" && depth == 1;
                // A parameter name follows its type (a name, a keyword or `*`); an argument of
                // a macro call such as `DECLARE_BITMAP(bits, LUNAR_WIDTH)` follows `(` or `,`.
                let parameter = depth > 0
                    && matches!(text(at + 1), "," | ")" | "[")
                    && (is_ident(previous) || previous == "*")
                    && !matches!(previous, "struct" | "union" | "enum")
                    && !pointer;
                if !parameter {
                    names.insert(name.to_string());
                }
            }
            _ => {}
        }
    }
    names
}

/// The findings for the files of one feature, given as paths relative to its directory with
/// their text (`None` for a file that is not read): `(file, line, message)` in file order, one
/// per name and file. `rust` says whether the Rust sources are checked.
pub fn findings(files: &[(String, Option<String>)], rust: bool) -> Vec<(String, usize, String)> {
    let mut shared = BTreeSet::new();
    for (relative, text) in files {
        if let Some(text) = text.as_ref().filter(|_| relative.ends_with(".h")) {
            shared.extend(header_names(text));
        }
    }
    let mut result = Vec::new();
    for (relative, text) in files {
        let name = Path::new(relative)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if name.starts_with("lunar_") {
            result.push((
                relative.clone(),
                0,
                format!("file name {name} starts with lunar_; drop the prefix"),
            ));
        }
        let Some(text) = text else {
            continue;
        };
        let names = if relative.ends_with(".c") {
            c_names(text, &shared)
        } else if rust && relative.ends_with(".rs") && !is_generated_binding(relative) {
            rust_names(text)
        } else {
            continue;
        };
        let mut first: BTreeMap<String, (usize, String)> = BTreeMap::new();
        for (name, line, what) in names {
            let entry = first.entry(name).or_insert((line, what.clone()));
            if line < entry.0 {
                *entry = (line, what);
            }
        }
        let mut lines: Vec<(usize, String)> = first.into_values().collect();
        lines.sort();
        result.extend(
            lines
                .into_iter()
                .map(|(line, what)| (relative.clone(), line, format!("{what}; drop the prefix"))),
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The findings for C file `main.c` with `source`, as `line: message`.
    fn c(source: &str) -> Vec<String> {
        found(&[("main.c", source)])
    }

    fn rs(source: &str) -> Vec<String> {
        found(&[("main.rs", source)])
    }

    fn found(files: &[(&str, &str)]) -> Vec<String> {
        let files: Vec<(String, Option<String>)> = files
            .iter()
            .map(|(name, text)| (name.to_string(), Some(text.to_string())))
            .collect();
        findings(&files, true)
            .into_iter()
            .map(|(file, line, message)| format!("{file}:{line}: {message}"))
            .collect()
    }

    #[test]
    fn a_static_declaration_counts_its_declared_name_not_its_type() {
        assert_eq!(
            c(
                "static const struct lunar_stats_file foo = {\n\t.nr = 1,\n};\n\
               static struct lunar_x *lunar_y;\n\
               static enum lunar_kind kind_of(struct lunar_x *x);\n"
            ),
            ["main.c:4: static variable lunar_y starts with lunar_; drop the prefix"]
        );
    }

    #[test]
    fn function_declarators_are_static_functions() {
        assert_eq!(
            c("static int __init lunar_init(void)\n{\n\treturn 0;\n}\n\
               static int lunar_proto(int a);\n\
               static struct lunar_dir *\nlunar_find(const char *name)\n{\n\treturn 0;\n}\n\
               static u32 __read_mostly lunar_flags;\n\
               static int lunar_late __read_mostly = 1;\n"),
            [
                "main.c:1: static function lunar_init starts with lunar_; drop the prefix",
                "main.c:5: static function lunar_proto starts with lunar_; drop the prefix",
                "main.c:7: static function lunar_find starts with lunar_; drop the prefix",
                "main.c:11: static variable lunar_flags starts with lunar_; drop the prefix",
                "main.c:12: static variable lunar_late starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn arrays_and_function_pointers_are_static_variables() {
        assert_eq!(
            c(
                "static const char *const lunar_names[] = { \"a\", \"b\" };\n\
               static int (*lunar_cb)(int);\n\
               static void (*lunar_ops[2])(void) = { 0 };\n\
               static struct attribute *lunar_attrs[4] __aligned(8);\n"
            ),
            [
                "main.c:1: static variable lunar_names starts with lunar_; drop the prefix",
                "main.c:2: static variable lunar_cb starts with lunar_; drop the prefix",
                "main.c:3: static variable lunar_ops starts with lunar_; drop the prefix",
                "main.c:4: static variable lunar_attrs starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn every_declarator_of_a_static_declaration_counts() {
        assert_eq!(
            c("static int a = f(1, 2), lunar_b, *lunar_c[2] = { 0, 0 }, d;\n"),
            [
                "main.c:1: static variable lunar_b starts with lunar_; drop the prefix",
                "main.c:1: static variable lunar_c starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn function_local_statics_count() {
        assert_eq!(
            c(
                "int run(void)\n{\n\tstatic bool lunar_once;\n\tint lunar_local = 0;\n\treturn lunar_local;\n}\n\
               void sum(int a[static 4]);\n"
            ),
            ["main.c:3: static variable lunar_once starts with lunar_; drop the prefix"]
        );
    }

    #[test]
    fn lock_work_and_per_cpu_definitions_declare_their_name_argument() {
        assert_eq!(
            c("static DEFINE_MUTEX(lunar_lock);\n\
               static DEFINE_SPINLOCK(lunar_spin);\n\
               static DECLARE_WORK(lunar_work, lunar_work_fn);\n\
               static DEFINE_PER_CPU(u64[4], lunar_values);\n\
               static DEFINE_PER_CPU(struct lunar_pcpu, pcpu);\n"),
            [
                "main.c:1: static variable lunar_lock starts with lunar_; drop the prefix",
                "main.c:2: static variable lunar_spin starts with lunar_; drop the prefix",
                "main.c:3: static variable lunar_work starts with lunar_; drop the prefix",
                "main.c:4: static variable lunar_values starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn tags_that_the_file_defines_count() {
        assert_eq!(
            c("struct lunar_a {\n\tint x;\n};\n\
               struct lunar_b;\n\
               union lunar_u { int a; long b; };\n\
               enum lunar_e { ONE, TWO };\n\
               struct lunar_c *use_only;\n\
               static struct { int a; } plain;\n"),
            [
                "main.c:1: struct tag lunar_a starts with lunar_; drop the prefix",
                "main.c:5: union tag lunar_u starts with lunar_; drop the prefix",
                "main.c:6: enum tag lunar_e starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn macros_count() {
        assert_eq!(
            c("#define LUNAR_MAX 4\n#define lunar_dbg(x) pr_debug(x)\n#define OTHER 1\n"),
            [
                "main.c:1: macro LUNAR_MAX starts with LUNAR_; drop the prefix",
                "main.c:2: macro lunar_dbg starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn a_define_alone_in_an_ifndef_of_its_name_is_a_fallback() {
        assert_eq!(
            c(
                "#ifndef LUNAR_SOURCE_ID\n#define LUNAR_SOURCE_ID \"unknown\"\n#endif\n\
               #if !defined(LUNAR_OGKI)\n#define LUNAR_OGKI 0\n#endif\n\
               #ifndef LUNAR_C\n#define LUNAR_D 1\n#endif\n\
               #ifndef LUNAR_E\nint x;\n#define LUNAR_E 1\n#endif\n\
               #ifndef LUNAR_F\n#define LUNAR_F 1\n#define LUNAR_G 2\n#endif\n"
            ),
            [
                "main.c:8: macro LUNAR_D starts with LUNAR_; drop the prefix",
                "main.c:12: macro LUNAR_E starts with LUNAR_; drop the prefix",
                "main.c:15: macro LUNAR_F starts with LUNAR_; drop the prefix",
                "main.c:16: macro LUNAR_G starts with LUNAR_; drop the prefix",
            ]
        );
    }

    #[test]
    fn a_define_that_replaces_or_feeds_a_header_macro_is_not_reported() {
        assert_eq!(
            c("#undef LUNAR_RUST_VH_AS\n#define LUNAR_RUST_VH_AS(a) a\n\
               #define LUNAR_ABI_WITNESS(x) x\n#include <lunar/optional_abi.h>\n#undef LUNAR_ABI_WITNESS\n\
               #define LUNAR_LOCAL 1\nint y = LUNAR_LOCAL;\n#undef LUNAR_LOCAL\n"),
            ["main.c:6: macro LUNAR_LOCAL starts with LUNAR_; drop the prefix"]
        );
    }

    #[test]
    fn the_name_argument_of_parameter_and_attribute_macros_is_not_reported() {
        assert_eq!(
            c(
                "static int lunar_debug;\nmodule_param(lunar_debug, int, 0644);\n\
               MODULE_PARM_DESC(lunar_debug, \"debug\");\n\
               static ssize_t lunar_state_show(struct kobject *k, struct kobj_attribute *a, char *b)\n{\n\treturn 0;\n}\n\
               static struct kobj_attribute lunar_state_attr = __ATTR_RO(lunar_state);\n\
               static ssize_t lunar_mode_store(struct device *d, struct device_attribute *a, const char *b, size_t n);\n\
               static DEVICE_ATTR_RW(lunar_mode);\n\
               #define LUNAR_NAME demo\nstatic const char *name = __stringify(x, LUNAR_NAME);\n"
            ),
            ["main.c:8: static variable lunar_state_attr starts with lunar_; drop the prefix"]
        );
    }

    #[test]
    fn later_arguments_of_parameter_and_attribute_macros_are_reported() {
        assert_eq!(
            c(
                "static char *lunar_lists;\nmodule_param_named(lists, lunar_lists, charp, 0);\n\
               static int lunar_arg;\nmodule_param_cb(arg, &param_ops_int, &lunar_arg, 0644);\n\
               static char lunar_buf[8];\nmodule_param_string(buf, lunar_buf, sizeof(lunar_buf), 0);\n\
               static ssize_t lunar_get(struct kobject *k, struct kobj_attribute *a, char *b);\n\
               static struct kobj_attribute value_attr = __ATTR(value, 0444, lunar_get, NULL);\n"
            ),
            [
                "main.c:1: static variable lunar_lists starts with lunar_; drop the prefix",
                "main.c:3: static variable lunar_arg starts with lunar_; drop the prefix",
                "main.c:5: static variable lunar_buf starts with lunar_; drop the prefix",
                "main.c:7: static function lunar_get starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn a_macro_of_the_file_that_stringifies_a_parameter_exempts_its_arguments() {
        assert_eq!(
            c(
                "#define NAME_OF(x) #x\nstatic int lunar_v;\nconst char *n = NAME_OF(lunar_v);\n\
               #define PARAM(x) module_param(x, int, 0)\nstatic int lunar_w;\nPARAM(lunar_w);\n\
               #define PASTE(x) x##_y\nstatic int lunar_z;\nint q = PASTE(lunar_z);\n\
               #define NAMED(n, v) module_param_named(n, v, int, 0)\nstatic int lunar_q;\nNAMED(q, lunar_q);\n\
               #define DESC(...) MODULE_PARM_DESC(__VA_ARGS__)\nstatic int lunar_r;\nDESC(lunar_r, \"r\");\n"
            ),
            [
                "main.c:8: static variable lunar_z starts with lunar_; drop the prefix",
                "main.c:11: static variable lunar_q starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn two_definitions_of_one_macro_count_together() {
        assert_eq!(
            c(
                "#ifdef A\n#define NAME(x, y) #x\n#else\n#define NAME(x, y) #y\n#endif\n\
               static int lunar_a;\nstatic int lunar_b;\nstatic int lunar_c;\n\
               const char *n = NAME(lunar_a, lunar_b);\n"
            ),
            ["main.c:8: static variable lunar_c starts with lunar_; drop the prefix"]
        );
    }

    #[test]
    fn every_binding_of_a_let_pattern_counts() {
        assert_eq!(
            rs("fn f() {\n    let (lunar_a, mut b) = (1, 2);\n    \
                if let Some(lunar_c) = g() {}\n    \
                let S { field: lunar_d, lunar_e, .. } = s;\n    \
                let lunar_f: u8 = lunar::x::Y;\n    let None = h() else { return };\n    \
                let pat!(lunar_g) = v;\n}\n"),
            [
                "main.rs:2: let binding lunar_a starts with lunar_; drop the prefix",
                "main.rs:3: let binding lunar_c starts with lunar_; drop the prefix",
                "main.rs:4: let binding lunar_d starts with lunar_; drop the prefix",
                "main.rs:4: let binding lunar_e starts with lunar_; drop the prefix",
                "main.rs:5: let binding lunar_f starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn names_that_a_header_of_the_feature_shares_are_not_reported() {
        assert_eq!(
            found(&[
                (
                    "include/stats.h",
                    "struct lunar_stats_dir;\n/* struct lunar_other; */\n"
                ),
                (
                    "stats.c",
                    "struct lunar_stats_dir {\n\tint n;\n};\nstruct lunar_other {\n\tint n;\n};\n",
                ),
            ]),
            ["stats.c:4: struct tag lunar_other starts with lunar_; drop the prefix"]
        );
    }

    #[test]
    fn a_parameter_name_of_a_header_declaration_shares_nothing() {
        assert_eq!(
            found(&[
                (
                    "include/x.h",
                    "int x_add(struct lunar_dir *d, int lunar_state);\nextern int (*lunar_cb)(int lunar_arg);\n\
                     #define X_GET(v) lunar_get(v)\nDECLARE_BITMAP(bits, LUNAR_WIDTH);\n\
                     void install(void (*lunar_hook)(int));\n"
                ),
                (
                    "x.c",
                    "static int lunar_state;\nstatic int lunar_arg;\nstatic int lunar_get(int v);\nstruct lunar_dir {\n\tint n;\n};\nint (*lunar_cb)(int);\n\
                     #define LUNAR_WIDTH 8\nstatic int lunar_hook;\n",
                ),
            ]),
            [
                "x.c:1: static variable lunar_state starts with lunar_; drop the prefix",
                "x.c:2: static variable lunar_arg starts with lunar_; drop the prefix",
                "x.c:9: static variable lunar_hook starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn symbol_prefixes_that_the_build_checks_are_not_reported() {
        assert_eq!(
            c(
                "static void lunar_rust_vh_probe_x(void *data)\n{\n}\nstatic int lunar_rust_helper_y;\n"
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn comments_literals_and_macro_bodies_are_not_read() {
        assert_eq!(
            c("/* static int lunar_a; */\n// static int lunar_b;\n\
               const char *s = \"static int lunar_c;\";\n\
               #define DECL static int lunar_d; \\\n\tstatic int lunar_e;\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_name_is_reported_once_at_its_first_line() {
        assert_eq!(
            c(
                "static int lunar_f(void);\nint g(void) { return lunar_f(); }\nstatic int lunar_f(void)\n{\n\treturn 1;\n}\n"
            ),
            ["main.c:1: static function lunar_f starts with lunar_; drop the prefix"]
        );
    }

    #[test]
    fn rust_items_and_bindings_with_the_prefix_count() {
        assert_eq!(
            rs(
                "mod lunar_m;\nconst lunar_c: u8 = 0;\nstatic LUNAR_S: u8 = 0;\ntype LunarT = u8;\n\
                struct LunarSync;\nenum LunarE { A }\nunion LunarU { a: u8 }\ntrait LunarTr {}\n\
                macro_rules! lunar_mac { () => {} }\n\
                fn lunar_f() {\n    let lunar_x = 1;\n    let mut lunar_y = lunar_x;\n}\n\
                struct Lunary;\nfn lunarx() {}\nconst LUNAR_NOT_A_PREFIX_FOR: fn() = lunarx;\n"
            ),
            [
                "main.rs:1: mod lunar_m starts with lunar_; drop the prefix",
                "main.rs:2: const lunar_c starts with lunar_; drop the prefix",
                "main.rs:3: static LUNAR_S starts with LUNAR_; drop the prefix",
                "main.rs:4: type LunarT starts with Lunar; drop the prefix",
                "main.rs:5: struct LunarSync starts with Lunar; drop the prefix",
                "main.rs:6: enum LunarE starts with Lunar; drop the prefix",
                "main.rs:7: union LunarU starts with Lunar; drop the prefix",
                "main.rs:8: trait LunarTr starts with Lunar; drop the prefix",
                "main.rs:9: macro_rules! lunar_mac starts with lunar_; drop the prefix",
                "main.rs:10: fn lunar_f starts with lunar_; drop the prefix",
                "main.rs:11: let binding lunar_x starts with lunar_; drop the prefix",
                "main.rs:12: let binding lunar_y starts with lunar_; drop the prefix",
                "main.rs:16: const LUNAR_NOT_A_PREFIX_FOR starts with LUNAR_; drop the prefix",
            ]
        );
    }

    #[test]
    fn rust_symbols_foreign_items_trait_items_and_macro_bodies_are_not_reported() {
        assert_eq!(
            rs("#[no_mangle]\npub extern \"C\" fn lunar_a() {}\n\
                #[export_name = \"b\"]\nfn lunar_b() {}\n\
                #[unsafe(no_mangle)]\nstatic lunar_c: u8 = 0;\n\
                extern \"C\" {\n    fn lunar_d();\n    static lunar_e: i32;\n}\n\
                impl Tr for X {\n    fn lunar_f() {\n        let lunar_in_body = 1;\n    }\n}\n\
                impl X {\n    fn lunar_g() {}\n}\n\
                #[lunar::export]\nfn lunar_h() {}\n\
                #[lunar::c_fn(c)]\nfn lunar_j() {}\n\
                #[lunar::export(symbol = s)]\nfn lunar_k() {}\n\
                macro_rules! m { () => { fn lunar_i() {} } }\n\
                fn f(p: *const lunar_t) {}\n"),
            [
                "main.rs:13: let binding lunar_in_body starts with lunar_; drop the prefix",
                "main.rs:17: fn lunar_g starts with lunar_; drop the prefix",
                "main.rs:24: fn lunar_k starts with lunar_; drop the prefix",
            ]
        );
    }

    #[test]
    fn trace_event_names_are_shared_names() {
        let found = rs(r#"
            lunar::trace_system! { name: demo }
            #[trace_event]
            fn lunar_first(value: u32) { "%u" }
            #[lunar::trace_event(fields(value))]
            fn lunar_second(value: u32) { "%u" }
            #[::lunar::trace_event]
            fn lunar_third(value: u32) { "%u" }
            fn lunar_local() {}
            #[other::trace_event]
            fn lunar_other() {}
        "#);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("fn lunar_local"));
        assert!(found[1].contains("fn lunar_other"));
    }
}
