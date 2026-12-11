// SPDX-License-Identifier: GPL-2.0

//! The interface nodes that a unit's Rust files create through the lunar crate's wrappers, as
//! lunar reads them for the ABI surface golden (`abi/surface.txt`), and the Rust evidence of
//! the `W-ABI` check: the first Rust ioctl handler and the first hit of each interface pattern.
//! lunar keeps the C scan, the module parameters, the golden and every judgment.
//!
//! The scan reads fixed node-creating calls, takes only literal
//! names and modes, and resolves a parent directory only within the same file, through a
//! variable that one recognised call with a literal name assigns once. A parent it cannot
//! resolve is written `?/`.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use crate::blank::blank_comments;
use crate::blocks::rust_items;
use crate::declarations;
use crate::facts::{
    AbiFacts,
    AbiFile,
    AbiPattern,
    AbiSite,
    Node, //
};
use crate::lexer::tokens;
use crate::unit::{
    self,
    Source, //
};

/// The ABI facts of every Rust file of `sources` outside `patches/`. The constants and
/// assertions that ioctl values resolve through come from all of them.
pub fn abi(sources: &[Source]) -> AbiFacts {
    let rust_files: Vec<(String, String)> = unit::rust_sources(sources)
        .map(|source| (source.path.clone(), blank_comments(&source.text)))
        .collect();
    let feature = RustFeature::new(&rust_files);
    let mut files = Vec::new();
    for (path, code) in &rust_files {
        let mut found = Vec::new();
        scan_rust(code, &feature, &mut found);
        let nodes: Vec<AbiSite> = found
            .into_iter()
            .map(|(offset, node)| AbiSite {
                line: unit::line_number(line_of(code, offset)),
                node,
            })
            .collect();
        let ioctl_handler =
            rust_ioctl_handler(code).map(|offset| unit::line_number(line_of(code, offset)));
        let patterns = pattern_hits(code);
        if nodes.is_empty() && ioctl_handler.is_none() && patterns.is_empty() {
            continue;
        }
        files.push(AbiFile {
            path: path.clone(),
            nodes,
            ioctl_handler,
            patterns,
        });
    }
    AbiFacts { files }
}

/// The first hit of each key of [`ABI_PATTERNS`] in `code` (comments blanked).
fn pattern_hits(code: &str) -> Vec<AbiPattern> {
    let mut hits = Vec::new();
    for (key, patterns) in ABI_PATTERNS {
        let first = patterns
            .iter()
            .filter_map(|p| code.find(p).map(|o| (o, *p)))
            .min();
        if let Some((offset, pattern)) = first {
            hits.push(AbiPattern {
                key: key.to_string(),
                pattern: pattern.to_string(),
                line: unit::line_number(line_of(code, offset)),
            });
        }
    }
    hits
}

/// Source patterns that create an interface, by `[abi]` key.
/// Interface patterns in C and Rust sources for `W-ABI`.
const ABI_PATTERNS: &[(&str, &[&str])] = &[
    (
        "sysfs",
        &[
            "DEVICE_ATTR",
            "__ATTR",
            "kobj_attribute",
            "KObj::new",
            "sysfs!",
            "elevator_attrs!",
        ],
    ),
    ("proc", &["proc_create", "procfs::", "proc!"]),
    ("debugfs", &["debugfs_create_", "debugfs::", "debugfs!"]),
    ("ioctl", &["_IOR(", "_IOW(", "_IOWR("]),
];

impl Node {
    fn new(kind: &str, path: impl Into<String>, mode: impl Into<String>) -> Self {
        Self {
            kind: kind.to_string(),
            path: path.into(),
            mode: mode.into(),
        }
    }

    /// The line of the golden, without its newline.
    pub fn row(&self) -> String {
        format!("{}\t{}\t{}", self.kind, self.path, self.mode)
    }
}

/// The 1-based line of byte offset `offset` in `text`.
pub fn line_of(text: &str, offset: usize) -> usize {
    let end = offset.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

// ---------------------------------------------------------------------------------------
// Lexing helpers. They work on code whose comments are blanked; string and character
// literals are kept.

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The end (exclusive) of the literal that starts at the quote `at`. A `'` that does not
/// open a character literal (a Rust lifetime or label) is one byte.
fn literal_end(b: &[u8], at: usize) -> usize {
    let quote = b[at];
    if quote == b'\'' {
        match b.get(at + 1) {
            Some(b'\\') => {}
            Some(_) if b.get(at + 2) == Some(&b'\'') => return at + 3,
            _ => return at + 1,
        }
    }
    let mut i = at + 1;
    while i < b.len() && b[i] != quote {
        if b[i] == b'\\' {
            i += 1;
        }
        if quote == b'\'' && b.get(i) == Some(&b'\n') {
            return at + 1;
        }
        i += 1;
    }
    (i + 1).min(b.len())
}

/// The index of the bracket that closes the one at `open`, skipping literals.
fn close_of(code: &str, open: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = literal_end(b, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The arguments of the bracketed list that opens at `open` (split at commas outside
/// brackets and literals, trimmed), and the index of its closing bracket.
fn args_at(code: &str, open: usize) -> Option<(Vec<&str>, usize)> {
    let close = close_of(code, open)?;
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = open + 1;
    let mut i = open + 1;
    while i < close {
        match b[i] {
            b'"' | b'\'' => {
                i = literal_end(b, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(code[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let last = code[start..close].trim();
    if !last.is_empty() || !out.is_empty() {
        out.push(last);
    }
    Some((out, close))
}

/// One identifier outside literals: its start and end.
fn identifiers(code: &str) -> Vec<(usize, usize)> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                // A Rust `c"..."` or `b"..."` prefix is an identifier byte before the quote;
                // either way the literal is skipped.
                i = literal_end(b, i);
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < b.len() && is_ident_byte(b[i]) {
                    i += 1;
                }
                // `c"..."`: the prefix belongs to the literal.
                if b.get(i) == Some(&b'"') && i - start == 1 {
                    continue;
                }
                out.push((start, i));
            }
            c if c.is_ascii_digit() => {
                while i < b.len() && (is_ident_byte(b[i]) || b[i] == b'.') {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_ws_back(b: &[u8], mut i: usize) -> usize {
    while i > 0 && b[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

/// A call: the identifier `name` at `at` and its arguments. A Rust turbofish (`name::<T>(`) and a macro bang (`name!(`) are allowed
/// between the name and the parenthesis.
struct Call<'a> {
    name: &'a str,
    at: usize,
    args: Vec<&'a str>,
}

fn calls(code: &str) -> Vec<Call<'_>> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    for (start, end) in identifiers(code) {
        let mut i = skip_ws(b, end);
        if code[i..].starts_with("::<") {
            let Some(close) = angle_close(code, i + 2) else {
                continue;
            };
            i = skip_ws(b, close + 1);
        }
        if b.get(i) == Some(&b'!') {
            i = skip_ws(b, i + 1);
        }
        if b.get(i) != Some(&b'(') {
            continue;
        }
        if let Some((args, _)) = args_at(code, i) {
            out.push(Call {
                name: &code[start..end],
                at: start,
                args,
            });
        }
    }
    out
}

fn angle_close(code: &str, open: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut depth = 0usize;
    for (i, c) in b.iter().enumerate().skip(open) {
        match c {
            b'<' => depth += 1,
            b'>' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            b';' | b'{' | b'}' => return None,
            _ => {}
        }
    }
    None
}

/// The path that qualifies the identifier at `at` (`a::b::` before it), without the
/// trailing `::`; empty when there is none.
fn qualifier(code: &str, at: usize) -> &str {
    let b = code.as_bytes();
    let mut start = at;
    loop {
        let i = skip_ws_back(b, start);
        if i < 2 || &code[i - 2..i] != "::" {
            break;
        }
        let j = skip_ws_back(b, i - 2);
        let mut k = j;
        while k > 0 && is_ident_byte(b[k - 1]) {
            k -= 1;
        }
        if k == j {
            break;
        }
        start = k;
    }
    let end = skip_ws_back(b, at);
    let end = if start < end { end - 2 } else { end };
    code[start..end.max(start)].trim()
}

/// The receiver of the method called at `at` (the identifier before `.`): `Some(name)`
/// for a plain variable, `Some("")` for anything else (a field, a call), `None` when the
/// identifier is not called as a method.
fn receiver(code: &str, at: usize) -> Option<&str> {
    let b = code.as_bytes();
    let dot = skip_ws_back(b, at);
    if dot == 0 || b[dot - 1] != b'.' {
        return None;
    }
    let end = skip_ws_back(b, dot - 1);
    let mut start = end;
    while start > 0 && is_ident_byte(b[start - 1]) {
        start -= 1;
    }
    if start == end {
        return Some("");
    }
    let before = skip_ws_back(b, start);
    if before > 0 && (b[before - 1] == b'.' || b[before - 1] == b':') {
        return Some("");
    }
    Some(&code[start..end])
}

/// The text of a Rust C string literal that is the whole of `arg`.
fn rust_string(arg: &str) -> Option<String> {
    let literal = arg.trim().strip_prefix("c\"")?;
    let name = literal.strip_suffix('"')?;
    (!name.contains(['"', '\\'])).then(|| name.to_owned())
}

/// An integer literal (C or Rust), with suffixes and `_` separators.
pub(crate) fn int_literal(text: &str) -> Option<u64> {
    let text = text.trim().replace('_', "");
    let lower = text.to_ascii_lowercase();
    let (digits, radix) = if let Some(hex) = lower.strip_prefix("0x") {
        (hex.to_string(), 16)
    } else if let Some(oct) = lower.strip_prefix("0o") {
        (oct.to_string(), 8)
    } else if let Some(bin) = lower.strip_prefix("0b") {
        (bin.to_string(), 2)
    } else if lower.len() > 1 && lower.starts_with('0') {
        (lower[1..].to_string(), 8)
    } else {
        (lower.clone(), 10)
    };
    let digits = strip_rust_suffix(&digits);
    let digits = digits.trim_end_matches(['u', 'l']);
    if digits.is_empty() {
        return None;
    }
    u64::from_str_radix(digits, radix).ok()
}

fn strip_rust_suffix(digits: &str) -> &str {
    for suffix in [
        "usize", "isize", "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64",
    ] {
        if let Some(rest) = digits.strip_suffix(suffix).filter(|rest| !rest.is_empty()) {
            return rest;
        }
    }
    digits
}

/// The mode of the argument `arg`: an octal literal (C `0644`, Rust `0o644`) as `0644`,
/// otherwise `-`.
fn mode_of(arg: &str, rust: bool) -> String {
    let arg = arg.trim().replace('_', "");
    let digits = if rust {
        arg.strip_prefix("0o").map(strip_rust_suffix)
    } else {
        arg.strip_prefix('0').filter(|_| arg.len() > 1)
    };
    match digits.map(|d| i64::from_str_radix(d, 8)) {
        Some(Ok(mode)) => octal(mode),
        _ => "-".to_string(),
    }
}

fn named_perm(name: &str) -> Option<i64> {
    match name {
        "read_only" => Some(0o444),
        "root_only" => Some(0o600),
        "root_read" => Some(0o400),
        "root_write" => Some(0o200),
        "group_rw" => Some(0o660),
        "group_read" => Some(0o640),
        _ => None,
    }
}

fn rust_perm(arg: &str) -> String {
    let arg = declarations::text(&tokens(arg));
    let Some((path, perm)) = arg.rsplit_once("::") else {
        return "-".to_string();
    };
    if path.rsplit("::").next() != Some("Perm") {
        return "-".to_string();
    }
    if let Some(mode) = perm
        .strip_prefix("octal(")
        .and_then(|arg| arg.strip_suffix(')'))
    {
        return int_literal(mode)
            .and_then(|mode| u16::try_from(mode).ok())
            .map_or_else(|| "-".to_string(), |mode| octal(i64::from(mode)));
    }
    if perm == "DEFAULT" {
        return octal(0o644);
    }
    named_perm(&perm.to_ascii_lowercase()).map_or_else(|| "-".to_string(), octal)
}

fn octal(mode: i64) -> String {
    format!("0{mode:03o}")
}

fn hex(value: u64) -> String {
    format!("0x{value:x}")
}

// ---------------------------------------------------------------------------------------
// Rust (the lunar crate's wrappers).

/// What the Rust files of a feature declare for one another.
struct RustFeature {
    /// `static <name>: Table<N>` sysctl tables.
    tables: BTreeSet<String>,
    /// `const <name>: u32 = <expr>;`.
    consts: BTreeMap<String, String>,
    /// `const _: () = assert!(<name> == <int>);`.
    asserted: BTreeMap<String, u64>,
}

impl RustFeature {
    fn new(files: &[(String, String)]) -> Self {
        let mut feature = Self {
            tables: BTreeSet::new(),
            consts: BTreeMap::new(),
            asserted: BTreeMap::new(),
        };
        for (_, code) in files {
            for (name, ty, value) in items(code, "static") {
                let base = ty.split('<').next().unwrap_or("").trim();
                if base.rsplit("::").next() == Some("Table") && value.contains("Table::new") {
                    feature.tables.insert(name.to_string());
                }
            }
            for (name, ty, value) in items(code, "const") {
                if ty == "u32" {
                    feature.consts.insert(name.to_string(), value.to_string());
                }
            }
            for call in calls(code).into_iter().filter(|call| call.name == "assert") {
                let Some((left, right)) = call.args.first().and_then(|expr| expr.split_once("=="))
                else {
                    continue;
                };
                let name = left.trim().rsplit("::").next().unwrap_or("");
                if let Some(value) = int_literal(right) {
                    feature.asserted.insert(name.to_string(), value);
                }
            }
        }
        feature
    }

    /// The value of the ioctl command `name` (a `u32` constant).
    fn ioctl_value(&self, name: &str) -> String {
        let literal = self
            .consts
            .get(name)
            .filter(|value| value.trim().starts_with("0x"))
            .and_then(|value| int_literal(value));
        match literal.or_else(|| self.asserted.get(name).copied()) {
            Some(value) => hex(value),
            None => "?".to_string(),
        }
    }
}

/// The items `<keyword> <name>: <type> = <value>;` of `code` (`static` or `const`, at any
/// visibility): (name, type, value).
fn items<'a>(code: &'a str, keyword: &str) -> Vec<(&'a str, &'a str, &'a str)> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    for (start, end) in identifiers(code) {
        if &code[start..end] != keyword {
            continue;
        }
        let rest = &code[end..];
        let rest_start = end + (rest.len() - rest.trim_start().len());
        let mut i = rest_start;
        if code[i..].starts_with("mut ") {
            i = skip_ws(b, i + 3);
        }
        let name_start = i;
        while i < b.len() && is_ident_byte(b[i]) {
            i += 1;
        }
        if i == name_start {
            continue;
        }
        let name = &code[name_start..i];
        let i = skip_ws(b, i);
        if b.get(i) != Some(&b':') {
            continue;
        }
        let Some(eq) = code[i..].find(['=', ';']).map(|e| i + e) else {
            continue;
        };
        if b[eq] != b'=' {
            continue;
        }
        let ty = code[i + 1..eq].trim();
        let Some(semi) = statement_end(code, eq + 1) else {
            continue;
        };
        out.push((name, ty, code[eq + 1..semi].trim()));
    }
    out
}

/// The index of the `;` that ends the statement going on at `from`, outside brackets.
fn statement_end(code: &str, from: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut depth = 0usize;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = literal_end(b, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            b';' if depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Which wrapper an unqualified `Dir` or `Root` names in a Rust file, by its `use`
/// declarations.
#[derive(Default)]
struct Imports {
    proc_dir: bool,
    proc_root: bool,
    debugfs_dir: bool,
}

fn imports(code: &str) -> Imports {
    let mut out = Imports::default();
    for (start, end) in identifiers(code) {
        if &code[start..end] != "use" {
            continue;
        }
        let Some(semi) = statement_end(code, end) else {
            continue;
        };
        let decl = &code[end..semi];
        for (module, dir, mut root) in [
            ("procfs", &mut out.proc_dir, Some(&mut out.proc_root)),
            ("debugfs", &mut out.debugfs_dir, None),
        ] {
            let mut from = 0;
            while let Some(pos) = decl[from..].find(&format!("{module}::")) {
                let at = from + pos + module.len() + 2;
                from = at;
                let names = if decl[at..].starts_with('{') {
                    close_of(decl, at).map_or("", |close| &decl[at..close])
                } else {
                    let end = decl[at..]
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .map_or(decl.len(), |e| at + e);
                    &decl[at..end]
                };
                let words: Vec<&str> = names
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .collect();
                if words.contains(&"Dir") {
                    *dir = true;
                }
                if let Some(root) = root.as_deref_mut().filter(|_| words.contains(&"Root")) {
                    *root = true;
                }
            }
        }
    }
    out
}

/// A Rust file being scanned.
struct RustFile<'a> {
    code: &'a str,
    calls: Vec<Call<'a>>,
    imports: Imports,
    /// Variable to the ranges of code that bind it: the value of `let [mut] x = ...;`,
    /// or the scrutinee of the `match` of an `Ok([mut] x) =>` or `Some([mut] x) =>` arm;
    /// with whether it is a `let`.
    bindings: BTreeMap<&'a str, Vec<(usize, usize, bool)>>,
    /// The functions of the file.
    fns: Vec<RustFn<'a>>,
    procfs: bool,
}

/// A Rust function with a body.
struct RustFn<'a> {
    name: &'a str,
    /// The offset of `fn`.
    at: usize,
    /// The parameters, as written.
    params: Vec<&'a str>,
    /// The offsets of the braces of the body.
    body: (usize, usize),
}

/// The functions of `code` that have a body.
fn rust_fns(code: &str) -> Vec<RustFn<'_>> {
    let b = code.as_bytes();
    let idents = identifiers(code);
    let mut out = Vec::new();
    for window in idents.windows(2) {
        let [(fs, fe), (ns, ne)] = window else {
            continue;
        };
        if &code[*fs..*fe] != "fn" {
            continue;
        }
        let mut i = skip_ws(b, *ne);
        if b.get(i) == Some(&b'<') {
            let Some(close) = angle_close(code, i) else {
                continue;
            };
            i = skip_ws(b, close + 1);
        }
        if b.get(i) != Some(&b'(') {
            continue;
        }
        let Some((params, close)) = args_at(code, i) else {
            continue;
        };
        let Some(open) = fn_body_open(code, close + 1) else {
            continue;
        };
        let Some(end) = close_of(code, open) else {
            continue;
        };
        out.push(RustFn {
            name: &code[*ns..*ne],
            at: *fs,
            params,
            body: (open, end),
        });
    }
    out
}

/// The brace that opens the body of a function whose parameter list ends before `from`:
/// the first `{` outside the brackets of the return type (`-> Result<(), E>`) and the
/// where-clause. `None` when a `;` (a declaration) or the end of an enclosing item or
/// list comes first.
fn fn_body_open(code: &str, from: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut depth = 0usize;
    let mut in_where = false;
    let mut j = from;
    loop {
        match *b.get(j)? {
            b'{' if depth == 0 => return Some(j),
            b';' | b'}' | b'{' => return None,
            b'-' if b.get(j + 1) == Some(&b'>') => {
                j += 2;
                continue;
            }
            b'(' | b'[' | b'<' => depth += 1,
            b')' | b']' | b'>' => depth = depth.checked_sub(1)?,
            b',' if depth == 0 && !in_where => return None,
            b'"' | b'\'' => {
                j = literal_end(b, j);
                continue;
            }
            c if is_ident_byte(c) => {
                let start = j;
                while b.get(j).copied().is_some_and(is_ident_byte) {
                    j += 1;
                }
                let word_start = start == 0 || !is_ident_byte(b[start - 1]);
                if depth == 0 && word_start && &code[start..j] == "where" {
                    in_where = true;
                }
                continue;
            }
            _ => {}
        }
        j += 1;
    }
}

impl RustFn<'_> {
    /// The names of the parameters of type `u32`.
    fn u32_params(&self) -> Vec<&str> {
        self.params
            .iter()
            .filter_map(|p| {
                let (name, ty) = p.split_once(':')?;
                (ty.trim() == "u32").then(|| name.trim().trim_start_matches("mut ").trim())
            })
            .collect()
    }

    fn holds(&self, at: usize) -> bool {
        (self.body.0..self.body.1).contains(&at)
    }
}

/// Whether the function name `name` is an ioctl handler: `ioctl`, `ioctl_*` or `*_ioctl`.
fn is_ioctl_handler(name: &str) -> bool {
    name == "ioctl" || name.starts_with("ioctl_") || name.ends_with("_ioctl")
}

/// The offset of the first Rust ioctl handler in `code` (comments blanked) that dispatches
/// on whole command numbers: a function named `ioctl`, `ioctl_*` or `*_ioctl` with a `u32`
/// parameter that it, or a function of the file it passes that parameter to (one level),
/// matches on as a whole (`match <cmd> {`) or offsets (`<cmd>.wrapping_sub(`). A handler
/// that dispatches on an index (`cmd & 0xff`) or hands the command to a registry has no
/// fixed command numbers of its own.
pub fn rust_ioctl_handler(code: &str) -> Option<usize> {
    let fns = rust_fns(code);
    fns.iter()
        .find(|f| is_ioctl_handler(f.name) && whole_dispatch(code, &fns, f, &f.u32_params(), 1))
        .map(|f| f.at)
}

/// Whether the function `f` matches on one of its `u32` parameters `commands` as a whole or
/// offsets it, or passes it to a function of the file that does, `follow` levels deep.
fn whole_dispatch(
    code: &str,
    fns: &[RustFn<'_>],
    f: &RustFn<'_>,
    commands: &[&str],
    follow: usize,
) -> bool {
    if commands.is_empty() {
        return false;
    }
    let b = code.as_bytes();
    let idents: Vec<(usize, usize)> = identifiers(code)
        .into_iter()
        .filter(|(s, _)| f.holds(*s))
        .collect();
    let is_command = |(s, e): &(usize, usize)| commands.contains(&&code[*s..*e]);
    let matched = idents.windows(2).any(|pair| {
        let [(ks, ke), command] = pair else {
            return false;
        };
        &code[*ks..*ke] == "match"
            && is_command(command)
            && b.get(skip_ws(b, command.1)) == Some(&b'{')
    });
    let offset = idents
        .iter()
        .any(|ident| is_command(ident) && wrapping_sub_follows(code, ident.1));
    if matched || offset {
        return true;
    }
    follow > 0
        && calls(code).into_iter().any(|call| {
            let Some(callee) = callee(code, fns, f, &call) else {
                return false;
            };
            let names: Vec<&str> = callee
                .params
                .iter()
                .zip(&call.args)
                .filter(|(_, arg)| commands.contains(&arg.trim()))
                .filter_map(|(param, _)| {
                    let (name, ty) = param.split_once(':')?;
                    (ty.trim() == "u32").then(|| name.trim().trim_start_matches("mut ").trim())
                })
                .collect();
            whole_dispatch(code, fns, callee, &names, follow - 1)
        })
}

/// Whether the identifier that ends at `end` is followed by `.wrapping_sub(`, with any
/// whitespace between the tokens.
fn wrapping_sub_follows(code: &str, end: usize) -> bool {
    const NAME: &str = "wrapping_sub";
    let b = code.as_bytes();
    let dot = skip_ws(b, end);
    if b.get(dot) != Some(&b'.') {
        return false;
    }
    let name = skip_ws(b, dot + 1);
    code[name..].starts_with(NAME)
        && !b.get(name + NAME.len()).copied().is_some_and(is_ident_byte)
        && b.get(skip_ws(b, name + NAME.len())) == Some(&b'(')
}

/// The function of the file that `call`, in the body of `f`, reaches: the only function
/// of the file with its name, called without a receiver and with no qualifier but
/// `self::` or `Self::`. `None` when another function of the file has the same name or
/// the path may lead out of the file: the dispatch is not followed.
fn callee<'f, 'a>(
    code: &str,
    fns: &'f [RustFn<'a>],
    f: &RustFn<'_>,
    call: &Call<'_>,
) -> Option<&'f RustFn<'a>> {
    if !f.holds(call.at) || receiver(code, call.at).is_some() {
        return None;
    }
    if !matches!(qualifier(code, call.at), "" | "self" | "Self") {
        return None;
    }
    let mut named = fns.iter().filter(|g| g.name == call.name);
    let only = named.next()?;
    (named.next().is_none() && only.at != f.at).then_some(only)
}

/// What a recognised Rust call creates.
struct Created {
    kind: &'static str,
    /// The path; a directory ends with `/` (empty for the procfs root).
    path: String,
    mode: String,
}

/// How many times `code` assigns the variable `name` with `=` (a `let` with a value
/// counts; `==`, `=>` and compound operators do not).
fn assignments(code: &str, name: &str) -> usize {
    let b = code.as_bytes();
    identifiers(code)
        .into_iter()
        .filter(|(s, e)| &code[*s..*e] == name)
        .filter(|(s, e)| {
            let before = skip_ws_back(b, *s);
            if before > 0 && matches!(b[before - 1], b'.' | b':') {
                return false;
            }
            let mut i = skip_ws(b, *e);
            // `let x: T = ...`
            if b.get(i) == Some(&b':') && b.get(i + 1) != Some(&b':') {
                match code[i..].find(['=', ';']) {
                    Some(at) => i += at,
                    None => return false,
                }
            }
            b.get(i) == Some(&b'=') && !matches!(b.get(i + 1), Some(b'=' | b'>'))
        })
        .count()
}

impl<'a> RustFile<'a> {
    fn new(code: &'a str) -> Self {
        let b = code.as_bytes();
        let mut bindings: BTreeMap<&str, Vec<(usize, usize, bool)>> = BTreeMap::new();
        let idents = identifiers(code);
        for (index, (start, end)) in idents.iter().enumerate() {
            match &code[*start..*end] {
                "let" => {
                    let mut next = index + 1;
                    if idents
                        .get(next)
                        .is_some_and(|(s, e)| &code[*s..*e] == "mut")
                    {
                        next += 1;
                    }
                    let Some((s, e)) = idents.get(next) else {
                        continue;
                    };
                    let before = idents[next - 1].1;
                    if !code[before..*s].trim().is_empty() {
                        continue;
                    }
                    let i = skip_ws(b, *e);
                    let eq = match b.get(i) {
                        Some(b'=') if b.get(i + 1) != Some(&b'=') => i,
                        Some(b':') => match code[i..].find(['=', ';']) {
                            Some(at) if b[i + at] == b'=' => i + at,
                            _ => continue,
                        },
                        _ => continue,
                    };
                    if let Some(semi) = statement_end(code, eq + 1) {
                        bindings
                            .entry(&code[*s..*e])
                            .or_default()
                            .push((eq + 1, semi, true));
                    }
                }
                "Ok" | "Some" => {
                    let i = skip_ws(b, *end);
                    if b.get(i) != Some(&b'(') {
                        continue;
                    }
                    let Some(close) = close_of(code, i) else {
                        continue;
                    };
                    let inner = code[i + 1..close].trim();
                    let inner = inner.strip_prefix("mut ").unwrap_or(inner).trim();
                    if inner.is_empty() || !inner.bytes().all(is_ident_byte) {
                        continue;
                    }
                    if !code[close + 1..].trim_start().starts_with("=>") {
                        continue;
                    }
                    // The scrutinee of the nearest `match` before the arm.
                    let Some(m) = idents[..index]
                        .iter()
                        .rev()
                        .find(|(s, e)| &code[*s..*e] == "match")
                    else {
                        continue;
                    };
                    let Some(open) = code[m.1..*start].find('{').map(|o| m.1 + o) else {
                        continue;
                    };
                    bindings.entry(inner).or_default().push((m.1, open, false));
                }
                _ => {}
            }
        }
        Self {
            code,
            calls: calls(code),
            imports: imports(code),
            bindings,
            fns: rust_fns(code),
            procfs: code.contains("procfs"),
        }
    }

    /// The directory that the variable `name` holds where the code at `at` uses it: `name`
    /// is no parameter of the function around `at`, which binds it once (in any block), to
    /// the result of a recognised call that creates a directory, and never assigns it again.
    fn dir_of_var(
        &self,
        feature: &RustFeature,
        name: &str,
        at: usize,
        depth: usize,
    ) -> Option<Created> {
        let body = self
            .fns
            .iter()
            .filter(|f| f.holds(at))
            .min_by_key(|f| f.body.1 - f.body.0)?;
        // A parameter holds what the caller passes, whatever a block binds to its name.
        let is_param = body.params.iter().any(|p| {
            p.split_once(':')
                .is_some_and(|(n, _)| n.trim().trim_start_matches("mut ").trim() == name)
        });
        if is_param {
            return None;
        }
        let ranges: Vec<_> = self
            .bindings
            .get(name)?
            .iter()
            .filter(|(start, _, _)| body.holds(*start))
            .collect();
        let [&(start, end, is_let)] = ranges[..] else {
            return None;
        };
        let (open, close) = body.body;
        if assignments(&self.code[open..close], name) != usize::from(is_let) || depth > 8 {
            return None;
        }
        let call = self
            .calls
            .iter()
            .filter(|c| (start..end).contains(&c.at))
            .find_map(|c| self.created(feature, c, depth + 1))?;
        (call.path.is_empty() || call.path.ends_with('/')).then_some(call)
    }

    /// The directory of the receiver of the method `call`, as (kind, path); the kind is
    /// `None` when it is unknown.
    fn parent(
        &self,
        feature: &RustFeature,
        call: &Call<'_>,
        depth: usize,
    ) -> (Option<&'static str>, String) {
        match receiver(self.code, call.at) {
            Some(name) if !name.is_empty() => {
                match self.dir_of_var(feature, name, call.at, depth) {
                    Some(dir) => (Some(dir.kind), dir.path),
                    None => (None, "?/".to_string()),
                }
            }
            _ => (None, "?/".to_string()),
        }
    }

    /// What `call` creates, when it is a recognised call with a literal name.
    fn created(&self, feature: &RustFeature, call: &Call<'_>, depth: usize) -> Option<Created> {
        let code = self.code;
        let arg = |i: usize| call.args.get(i).copied().unwrap_or("");
        let qualifier = qualifier(code, call.at);
        let owner = qualifier.rsplit("::").next().unwrap_or("");
        let method = receiver(code, call.at).is_some();
        let dir = |kind, path: String| {
            Some(Created {
                kind,
                path,
                mode: "-".to_string(),
            })
        };
        match (call.name, owner) {
            ("new", "Dir") if !method => {
                let kind = if qualifier.contains("procfs") {
                    "proc"
                } else if qualifier.contains("debugfs") {
                    "debugfs"
                } else if qualifier == "Dir" && self.imports.proc_dir != self.imports.debugfs_dir {
                    if self.imports.proc_dir {
                        "proc"
                    } else {
                        "debugfs"
                    }
                } else {
                    return None;
                };
                dir(kind, format!("{}/", rust_string(arg(0))?))
            }
            ("new", "Root")
                if !method
                    && (qualifier.contains("procfs")
                        || (qualifier == "Root" && self.imports.proc_root)) =>
            {
                dir("proc", String::new())
            }
            ("new", "ResidentDir") if !method => {
                let name = rust_string(arg(0))?;
                let parent = match arg(1).trim() {
                    "None" => String::new(),
                    other => {
                        let inner = other
                            .strip_prefix("Some(")
                            .and_then(|o| o.strip_suffix(')'))
                            .map(|o| o.trim().trim_start_matches('&').trim());
                        match inner.and_then(|v| self.dir_of_var(feature, v, call.at, depth)) {
                            Some(parent) if parent.kind == "debugfs" => parent.path,
                            _ => "?/".to_string(),
                        }
                    }
                };
                dir("debugfs", format!("{parent}{name}/"))
            }
            ("new", "KObj") if !method => {
                let name = rust_string(arg(0))?;
                let parent = arg(1).trim();
                let root = parent.rsplit("Parent::").next().unwrap_or("").trim();
                let parent = match root {
                    "Root" => String::new(),
                    "Kernel" => "kernel/".to_string(),
                    "Mm" => "kernel/mm/".to_string(),
                    "Power" => "power/".to_string(),
                    "Fs" => "fs/".to_string(),
                    other => {
                        let var = other
                            .strip_prefix("Kobj(")
                            .and_then(|o| o.strip_suffix(')'))
                            .map(|o| o.trim().trim_start_matches('&').trim());
                        match var.and_then(|v| self.dir_of_var(feature, v, call.at, depth)) {
                            Some(parent) if parent.kind == "sysfs" => parent.path,
                            _ => "?/".to_string(),
                        }
                    }
                };
                dir("sysfs", format!("{parent}{name}/"))
            }
            ("get", "Dir") if qualifier.contains("stats") && code.contains("File::add") => {
                let (a, b) = (rust_string(arg(0))?, rust_string(arg(1))?);
                Some(Created {
                    kind: "sysfs",
                    path: format!("kernel/lunar/{a}/{b}/stats"),
                    mode: "-".to_string(),
                })
            }
            ("add_dir" | "add_file" | "add_file_at_path", _) if method => {
                let name = rust_string(arg(0))?;
                let (kind, parent) = self.parent(feature, call, depth);
                if kind.is_some_and(|k| k != "proc") || (kind.is_none() && !self.procfs) {
                    return None;
                }
                if call.name == "add_dir" {
                    dir("proc", format!("{parent}{name}/"))
                } else {
                    Some(Created {
                        kind: "proc",
                        path: format!("{parent}{name}"),
                        mode: rust_perm(arg(1)),
                    })
                }
            }
            (name, _) if method => {
                // A directory or file of a lunar debugfs directory.
                let leaf = rust_string(arg(0))?;
                let (kind, parent) = self.parent(feature, call, depth);
                if kind != Some("debugfs") {
                    return None;
                }
                if matches!(name, "subdir" | "dir") {
                    dir("debugfs", format!("{parent}{leaf}/"))
                } else {
                    Some(Created {
                        kind: "debugfs",
                        path: format!("{parent}{leaf}"),
                        mode: rust_perm(arg(1)),
                    })
                }
            }
            _ => None,
        }
    }

    /// Raw `Entry::from_raw(ctl_table { ... })` rows of a locally defined sysctl table.
    fn sysctl_entries(&self, table: &str) -> Option<Vec<(String, String)>> {
        let (_, _, value) = items(self.code, "static")
            .into_iter()
            .find(|(name, ty, _)| *name == table && ty.contains("Table"))?;
        let start = value.as_ptr() as usize - self.code.as_ptr() as usize;
        let range = start..start + value.len();
        let mut out = Vec::new();
        for call in self.calls.iter().filter(|c| range.contains(&c.at)) {
            if call.name != "from_raw" || !qualifier(self.code, call.at).ends_with("Entry") {
                continue;
            }
            let entry = call
                .args
                .first()
                .and_then(|arg| arg.split_once('{'))
                .filter(|(head, _)| head.trim().rsplit("::").next() == Some("ctl_table"));
            if let Some((_, fields)) = entry {
                let fields = tokens(fields.trim_end().trim_end_matches('}'));
                if let Some(name) = declarations::field(&fields, "procname").and_then(|value| {
                    let value = declarations::text(value);
                    let name = value
                        .strip_suffix(".as_ptr().cast()")
                        .or_else(|| value.strip_suffix(".as_ptr()"))
                        .unwrap_or(&value);
                    rust_string(name)
                }) {
                    let mode = declarations::field(&fields, "mode").map_or_else(
                        || "-".to_string(),
                        |mode| mode_of(&declarations::text(mode), true),
                    );
                    out.push((name, mode));
                }
            }
        }
        Some(out)
    }
}

fn scan_rust(code: &str, feature: &RustFeature, out: &mut Vec<(usize, Node)>) {
    let file = RustFile::new(code);
    for call in &file.calls {
        // Sysctl registrations of a known table.
        let table = matches!(call.name, "register" | "register_lunar")
            .then(|| receiver(code, call.at))
            .flatten()
            .filter(|table| feature.tables.contains(*table));
        if let Some(table) = table {
            let path = match (call.name, &call.args[..]) {
                ("register", [path]) => rust_string(path),
                ("register_lunar", [a, b]) => rust_string(a)
                    .zip(rust_string(b))
                    .map(|(a, b)| format!("lunar/{a}/{b}")),
                _ => None,
            };
            let Some(path) = path else {
                continue;
            };
            match file.sysctl_entries(table) {
                Some(entries) if !entries.is_empty() => {
                    for (name, mode) in entries {
                        out.push((call.at, Node::new("sysctl", format!("{path}/{name}"), mode)));
                    }
                }
                _ => out.push((call.at, Node::new("sysctl", format!("{path}/"), "-"))),
            }
            continue;
        }
        // Generic netlink families.
        let family = (call.name == "new" && qualifier(code, call.at).ends_with("Family"))
            .then(|| {
                let config = call.args.first()?;
                let open = config.find('{')?;
                if !config[..open].trim().ends_with("Config") {
                    return None;
                }
                args_at(config, open)
            })
            .flatten();
        if let Some((fields, _)) = family {
            let field = |key: &str| {
                fields
                    .iter()
                    .find_map(|f| f.strip_prefix(key)?.trim_start().strip_prefix(':'))
                    .map(str::trim)
            };
            if let Some(name) = field("name").and_then(rust_string) {
                let version = field("version")
                    .and_then(int_literal)
                    .map_or("-".to_string(), |v| format!("v{v}"));
                out.push((call.at, Node::new("genl", name, version)));
            }
            continue;
        }
        if let Some(created) = file.created(feature, call, 0) {
            if created.path.is_empty() {
                continue;
            }
            out.push((call.at, Node::new(created.kind, created.path, created.mode)));
        }
    }
    declaration_macros(code, out);
    rust_ioctls(code, feature, out);
}

fn declaration_macros(code: &str, out: &mut Vec<(usize, Node)>) {
    let b = code.as_bytes();
    for (start, end) in identifiers(code) {
        let kind = match &code[start..end] {
            "sysfs" | "elevator_attrs" => "sysfs",
            "sysctl" => "sysctl",
            "proc" => "proc",
            "debugfs" => "debugfs",
            "miscdevice" => "dev",
            "cgroup" => "cgroup",
            _ => continue,
        };
        let i = skip_ws(b, end);
        if b.get(i) != Some(&b'!') {
            continue;
        }
        let open = skip_ws(b, i + 1);
        if !matches!(b.get(open), Some(b'{' | b'(' | b'[')) {
            continue;
        }
        let Some(close) = close_of(code, open) else {
            continue;
        };
        let elevator = &code[start..end] == "elevator_attrs";
        let body = tokens(&code[open + 1..close]);
        for group in declarations::items(&body).filter_map(|item| item.body) {
            let field = |key| declarations::field(group, key);
            if kind == "dev" {
                if let Some(name) = field("name").and_then(declarations::name) {
                    out.push((start, Node::new(kind, name, block_perm(field("perm"), "-"))));
                }
                continue;
            }
            if kind == "cgroup" {
                // The cftype name, as the C scan writes it: `<prefix>.<file>` or `<file>`, without
                // the controller.
                let prefix = field("prefix").and_then(declarations::name);
                for row in declarations::items(group).filter(|row| row.body.is_some()) {
                    let name = match &prefix {
                        Some(prefix) => format!("{prefix}.{}", row.name),
                        None => row.name.to_string(),
                    };
                    out.push((start, Node::new(kind, name, "-")));
                }
                continue;
            }
            let dir = field("dir").and_then(declarations::name);
            let prefix = match kind {
                "sysctl" => {
                    let Some(path) = field("path").and_then(sysctl_path) else {
                        continue;
                    };
                    format!("{path}/")
                }
                "sysfs" if elevator => "block/*/queue/iosched/".to_string(),
                "sysfs" => dir.map_or_else(|| "?/".to_string(), |dir| format!("?/{dir}/")),
                _ => dir.map_or_else(String::new, |dir| format!("{dir}/")),
            };
            if matches!(kind, "proc" | "debugfs") && !prefix.is_empty() {
                out.push((start, Node::new(kind, prefix.clone(), "-")));
            }
            for row in declarations::items(group) {
                let is_file = match kind {
                    "sysctl" => row.value.is_some() && row.body.is_some(),
                    "sysfs" => row.value.is_none() && row.body.is_some(),
                    _ => row.name != "dir" && (row.value.is_some() != row.body.is_some()),
                };
                if is_file {
                    let mode = row.body.and_then(|body| declarations::field(body, "perm"));
                    let mode = block_perm(mode, "0644");
                    out.push((
                        start,
                        Node::new(kind, format!("{prefix}{}", row.name), mode),
                    ));
                }
            }
        }
    }
}

fn block_perm(value: Option<&[(String, usize)]>, default: &str) -> String {
    value.map_or_else(
        || default.to_string(),
        |value| {
            let text = declarations::text(value);
            named_perm(&text).map_or_else(|| mode_of(&text, true), octal)
        },
    )
}

fn sysctl_path(value: &[(String, usize)]) -> Option<String> {
    match value {
        [(open, _), pair @ .., (close, _)] if open == "(" && close == ")" => {
            let mut pair = rust_items(pair);
            let subsystem = declarations::string(pair.next()?)?;
            let feature = declarations::string(pair.next()?)?;
            return pair
                .next()
                .is_none()
                .then(|| format!("lunar/{subsystem}/{feature}"));
        }
        _ => {}
    }
    declarations::string(value)
}

/// The commands that a Rust ioctl handler `fn ioctl(.., <cmd>: u32, ..)` (or `fn ioctl_*`,
/// `fn *_ioctl`) dispatches:
/// - the arms of `match <cmd>`: a hex literal or an inclusive range of them (name `-`),
///   or a constant of the feature with a hex value or an asserted one (`?` otherwise);
/// - after `let <x> = <cmd>.wrapping_sub(<hex base>);`, the integer literal arms of
///   `match <x>`, offsets from the base (name `-`, value base + offset);
/// - the same in a function of the file that the handler calls with `<cmd>` as a `u32`
///   argument (one level).
fn rust_ioctls(code: &str, feature: &RustFeature, out: &mut Vec<(usize, Node)>) {
    let fns = rust_fns(code);
    for handler in fns.iter().filter(|f| is_ioctl_handler(f.name)) {
        dispatched(code, feature, &fns, handler, &handler.u32_params(), 1, out);
    }
}

/// The commands that the function `f` dispatches on its `u32` parameters `commands`
/// ([`rust_ioctls`]), following calls `follow` levels deep.
fn dispatched(
    code: &str,
    feature: &RustFeature,
    fns: &[RustFn<'_>],
    f: &RustFn<'_>,
    commands: &[&str],
    follow: usize,
    out: &mut Vec<(usize, Node)>,
) {
    if commands.is_empty() {
        return;
    }
    let b = code.as_bytes();
    let (body_open, body_close) = f.body;
    let body_idents: Vec<(usize, usize)> = identifiers(code)
        .into_iter()
        .filter(|(s, _)| (body_open..body_close).contains(s))
        .collect();
    // `let <x> = <cmd>.wrapping_sub(<hex>);`: <x> to the base.
    let mut offsets: BTreeMap<&str, u64> = BTreeMap::new();
    for (index, (s, e)) in body_idents.iter().enumerate() {
        if &code[*s..*e] != "let" {
            continue;
        }
        let Some((xs, xe)) = body_idents.get(index + 1) else {
            continue;
        };
        let Some(semi) = statement_end(code, *xe) else {
            continue;
        };
        let statement: String = code[*xe..semi].split_whitespace().collect();
        let Some(rest) = statement.strip_prefix('=') else {
            continue;
        };
        let Some((command, base)) = rest.split_once(".wrapping_sub(") else {
            continue;
        };
        let Some(base) = base.strip_suffix(')') else {
            continue;
        };
        let base = (commands.contains(&command) && base.starts_with("0x"))
            .then(|| int_literal(base))
            .flatten();
        if let Some(base) = base {
            offsets.insert(&code[*xs..*xe], base);
        }
    }
    // A variable bound more than once (shadowed in another block, say) or assigned again
    // may hold another value at the match: its offsets are not read.
    let body = &code[body_open..body_close];
    offsets.retain(|name, _| {
        let lets = body_idents
            .windows(3)
            .filter(|w| {
                &code[w[0].0..w[0].1] == "let"
                    && (&code[w[1].0..w[1].1] == *name
                        || (&code[w[1].0..w[1].1] == "mut" && &code[w[2].0..w[2].1] == *name))
            })
            .count();
        lets == 1 && assignments(body, name) == 1
    });
    for pair in body_idents.windows(2) {
        let [(ms, me), (vs, ve)] = pair else {
            continue;
        };
        let scrutinee = &code[*vs..*ve];
        if &code[*ms..*me] != "match" {
            continue;
        }
        let base = offsets.get(scrutinee).copied();
        if base.is_none() && !commands.contains(&scrutinee) {
            continue;
        }
        let open = skip_ws(b, *ve);
        if b.get(open) != Some(&b'{') {
            continue;
        }
        let Some(end) = close_of(code, open) else {
            continue;
        };
        for (at, pattern) in match_arms(code, open, end) {
            let pattern = pattern.split(" if ").next().unwrap_or("");
            for alt in pattern.split('|') {
                let alt = alt.trim();
                if let Some(base) = base {
                    // An offset from the base: a decimal or hex literal.
                    let value = alt
                        .starts_with(|c: char| c.is_ascii_digit())
                        .then(|| int_literal(alt))
                        .flatten();
                    if let Some(value) = value {
                        let value = base.wrapping_add(value) & 0xffff_ffff;
                        out.push((at, Node::new("ioctl", "-", hex(value))));
                    }
                    continue;
                }
                let range = alt
                    .split_once("..=")
                    .filter(|(low, high)| {
                        low.trim().starts_with("0x") && high.trim().starts_with("0x")
                    })
                    .and_then(|(low, high)| Some((int_literal(low)?, int_literal(high)?)))
                    .filter(|(low, high)| low <= high && high - low < 64);
                if let Some((low, high)) = range {
                    for value in low..=high {
                        out.push((at, Node::new("ioctl", "-", hex(value))));
                    }
                    continue;
                }
                let node = if alt.starts_with("0x") {
                    int_literal(alt).map(|v| Node::new("ioctl", "-", hex(v)))
                } else if !alt.is_empty()
                    && alt != "_"
                    && alt.bytes().all(|c| is_ident_byte(c) || c == b':')
                    && !alt.starts_with(|c: char| c.is_ascii_digit())
                {
                    let name = alt.rsplit("::").next().unwrap_or(alt);
                    Some(Node::new("ioctl", name, feature.ioctl_value(name)))
                } else {
                    None
                };
                if let Some(node) = node {
                    out.push((at, node));
                }
            }
        }
    }
    if follow == 0 {
        return;
    }
    // A function of the file called with a command as an argument.
    for call in calls(code) {
        let Some(callee) = callee(code, fns, f, &call) else {
            continue;
        };
        let names: Vec<&str> = callee
            .params
            .iter()
            .zip(&call.args)
            .filter(|(param, arg)| commands.contains(&arg.trim()) && param.contains(':'))
            .filter_map(|(param, _)| {
                let (name, ty) = param.split_once(':')?;
                (ty.trim() == "u32").then(|| name.trim().trim_start_matches("mut ").trim())
            })
            .collect();
        dispatched(code, feature, fns, callee, &names, follow - 1, out);
    }
}

/// The patterns of the arms of the `match` block from `open` to `end`: (offset, text
/// before `=>`).
fn match_arms(code: &str, open: usize, end: usize) -> Vec<(usize, &str)> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = open + 1;
    while i < end {
        i = skip_ws(b, i);
        if i >= end {
            break;
        }
        let Some(arrow) = code[i..end].find("=>").map(|a| i + a) else {
            break;
        };
        out.push((i, code[i..arrow].trim()));
        let mut j = skip_ws(b, arrow + 2);
        if b.get(j) == Some(&b'{') {
            j = close_of(code, j).map_or(end, |c| c + 1);
            j = skip_ws(b, j);
            if b.get(j) == Some(&b',') {
                j += 1;
            }
        } else {
            let mut depth = 0usize;
            while j < end {
                match b[j] {
                    b'"' | b'\'' => {
                        j = literal_end(b, j);
                        continue;
                    }
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                    b',' if depth == 0 => {
                        j += 1;
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
        }
        i = j;
    }
    out
}

// ---------------------------------------------------------------------------------------

#[cfg(test)]
#[path = "abi/tests.rs"]
mod tests;
