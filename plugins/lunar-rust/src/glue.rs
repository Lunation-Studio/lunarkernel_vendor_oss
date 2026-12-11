// SPDX-License-Identifier: GPL-2.0

//! What the Rust files of each object with glue name for its object glue, before lunar joins
//! it with the feature's C headers and export golden: the `#[no_mangle]` and `#[export_name]`
//! definitions, the `symbol:` of the lunar macros, the bridges, callbacks, indirect calls,
//! storage macros and trace bridges, and the malformed glue macros.
//!
//! The Rust files of an object are those its Rust root reaches through `mod x;` and
//! `#[path = "..."] mod x;`. An item under a `#[cfg…]` attribute is skipped. lunar keeps the
//! header scan, the classification and every judgment.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use crate::attr::{
    self,
    find, //
};
use crate::blocks::rust_items;
use crate::bridge::{
    native_hook,
    rust_bridge, //
};
use crate::declarations;
use crate::facts::{
    GlueArg,
    GlueBridge,
    GlueCallback,
    GlueFileProblems,
    GlueIndirect,
    GlueProblem,
    GlueScan,
    GlueScans,
    GlueSite,
    GlueStorage,
    GlueStorageKind, //
};
use crate::lexer::tokens;
use crate::literal;
use crate::params::rust_param_block;
use crate::unit::{
    self,
    Root,
    Source, //
};

/// The code of a malformed glue declaration.
const E_DECL: &str = "E-DECL";

/// The glue scans of a unit.
#[derive(Debug, Default)]
pub struct Scans {
    /// One scan per Rust root of an object with glue, in the order of the roots, each path once.
    pub roots: Vec<(String, Scan)>,
    /// The glue macros of every Rust file outside `patches/` not written with their path
    /// ([`unqualified_glue_macros`]), in path order; lunar keeps those of the glue files.
    pub unqualified: Vec<DeclProblem>,
}

/// A problem of the derivation, with a file relative to the feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclProblem {
    pub code: &'static str,
    pub file: String,
    pub line: Option<usize>,
    pub message: String,
}

/// The storage entries of lunar's glue entries, the only ones the scan gives.
#[derive(Debug, Clone, PartialEq)]
pub enum GlueEntry {
    Srcu { name: String },
    AtomicNotifierHead { name: String },
    PercpuSpinlock { name: String },
    PercpuRwlock { name: String },
}

/// The glue scan of every Rust root of `roots` that has glue, over the Rust files of `sources`
/// outside `patches/`.
pub fn scan(sources: &[Source], roots: &[Root]) -> Scans {
    let rust: BTreeMap<String, String> = unit::rust_sources(sources)
        .map(|source| (source.path.clone(), source.text.clone()))
        .collect();
    let mut scans: Vec<(String, Scan)> = Vec::new();
    for root in roots.iter().filter(|root| root.glue) {
        if scans.iter().any(|(path, _)| *path == root.path) {
            continue;
        }
        let files = rust_files(&root.path, &rust);
        scans.push((root.path.clone(), Scan::new(&files, &rust)));
    }
    let mut unqualified = Vec::new();
    for (file, text) in &rust {
        unqualified_glue_macros(file, text, &mut unqualified);
    }
    Scans {
        roots: scans,
        unqualified,
    }
}

/// [`scan`] of `sources` and `roots` as the protocol writes it: the problems written without
/// their path per Rust file, in unit order.
pub fn glue(sources: &[Source], roots: &[Root]) -> GlueScans {
    let scans = scan(sources, roots);
    let unqualified = unit::rust_sources(sources)
        .filter_map(|source| {
            let problems: Vec<GlueProblem> = scans
                .unqualified
                .iter()
                .filter(|problem| problem.file == source.path)
                .map(glue_problem)
                .collect();
            (!problems.is_empty()).then(|| GlueFileProblems {
                path: source.path.clone(),
                problems,
            })
        })
        .collect();
    GlueScans {
        roots: scans
            .roots
            .into_iter()
            .map(|(root, scan)| glue_scan(root, scan))
            .collect(),
        unqualified,
    }
}

/// The scan `scan` of the glue root `root` as the protocol writes it.
fn glue_scan(root: String, scan: Scan) -> GlueScan {
    GlueScan {
        root,
        definitions: glue_sites(scan.definitions),
        bridges: scan
            .bridges
            .into_iter()
            .map(|bridge| GlueBridge {
                id: bridge.id,
                name: bridge.name,
                hook: bridge.hook,
                site: glue_site(bridge.site),
            })
            .collect(),
        callbacks: scan
            .callbacks
            .into_iter()
            .map(|(c_name, target, site)| GlueCallback {
                c_name,
                target,
                site: glue_site(site),
            })
            .collect(),
        indirect: scan
            .indirect
            .into_iter()
            .map(|(name, args, targets, site)| GlueIndirect {
                name,
                args,
                targets,
                site: glue_site(site),
            })
            .collect(),
        storage: scan
            .storage
            .into_iter()
            .map(|(name, entry, site)| GlueStorage {
                kind: match entry {
                    GlueEntry::Srcu { .. } => GlueStorageKind::Srcu,
                    GlueEntry::AtomicNotifierHead { .. } => GlueStorageKind::AtomicNotifierHead,
                    GlueEntry::PercpuSpinlock { .. } => GlueStorageKind::PercpuSpinlock,
                    GlueEntry::PercpuRwlock { .. } => GlueStorageKind::PercpuRwlock,
                },
                name,
                site: glue_site(site),
            })
            .collect(),
        traces: glue_sites(scan.traces),
        problems: scan.problems.iter().map(glue_problem).collect(),
    }
}

fn glue_sites(sites: BTreeMap<String, Vec<Site>>) -> BTreeMap<String, Vec<GlueSite>> {
    sites
        .into_iter()
        .map(|(name, sites)| (name, sites.into_iter().map(glue_site).collect()))
        .collect()
}

fn glue_site(site: Site) -> GlueSite {
    GlueSite {
        file: site.file,
        line: unit::line_number(site.line),
    }
}

fn glue_problem(problem: &DeclProblem) -> GlueProblem {
    GlueProblem {
        file: problem.file.clone(),
        line: problem.line.map(unit::line_number),
        message: problem.message.clone(),
    }
}

/// The glue macros that the derivation reads only in the form
/// `lunar::<name>!`.
const GLUE_MACROS: &[&str] = &[
    "static_srcu",
    "percpu_spinlock",
    "percpu_rwlock",
    "atomic_notifier_head",
    "indirect_call",
];

/// Reports every invocation of a [`GLUE_MACROS`] name in the Rust file
/// `file` that is not written `lunar::<name>!`, and every glue attribute front
/// end not written `#[lunar::<name>]`, such as one brought in by a `use`: the
/// derivation would miss its glue.
fn unqualified_glue_macros(file: &str, text: &str, problems: &mut Vec<DeclProblem>) {
    let t = tokens(text);
    for i in 0..t.len() {
        let name = t[i].0.as_str();
        if matches!(name, "export" | "hook" | "c_fn")
            && i >= 2
            && t[i - 2].0 == "#"
            && t[i - 1].0 == "["
            && t.get(i + 1)
                .is_some_and(|x| matches!(x.0.as_str(), "(" | "]"))
        {
            problems.push(DeclProblem {
                code: E_DECL,
                file: file.to_string(),
                line: Some(t[i].1),
                message: format!(
                    "#[{name}]: write #[lunar::{name}] with its path; object glue is derived only from that form"
                ),
            });
            continue;
        }
        if GLUE_MACROS.contains(&name)
            && t.get(i + 1).is_some_and(|x| x.0 == "!")
            && t.get(i + 2)
                .is_some_and(|x| matches!(x.0.as_str(), "(" | "[" | "{"))
            && !(i >= 3 && t[i - 1].0 == ":" && t[i - 2].0 == ":" && t[i - 3].0 == "lunar")
        {
            problems.push(DeclProblem {
                code: E_DECL,
                file: file.to_string(),
                line: Some(t[i].1),
                message: format!(
                    "{name}!: call lunar::{name}! with its path; object glue is derived only from that form"
                ),
            });
        }
    }
}

pub(crate) type Tokens = Vec<(String, usize)>;

/// The Rust files of the crate rooted at `root`, in the order they are
/// reached, following `mod x;` and `#[path = "..."] mod x;`, also inside
/// inline `mod x { ... }` blocks. A module under a `#[cfg…]` attribute is
/// not followed. A file that is not in `files` (missing, or not read) is
/// left out.
pub fn rust_files(root: &str, files: &BTreeMap<String, String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    // Each file with whether it owns its directory (a crate root, a
    // `mod.rs` or a file reached through `#[path]`).
    let mut todo = vec![(root.to_string(), true)];
    while let Some((file, owns)) = todo.pop() {
        if seen.contains(&file) {
            continue;
        }
        let Some(text) = files.get(&file) else {
            continue;
        };
        seen.push(file.clone());
        let t = tokens(text);
        let dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
        let owns = owns || file.rsplit('/').next() == Some("mod.rs");
        let children = if owns {
            dir.to_string()
        } else {
            file.trim_end_matches(".rs").to_string()
        };
        let mut found = Vec::new();
        modules(&t, 0, t.len(), dir, &children, files, &mut found);
        // Visit in written order.
        todo.extend(found.into_iter().rev());
    }
    seen
}

/// The module files that the `mod` declarations of `t[start..end]` name,
/// each with whether it owns its directory. `dir` is the directory that a
/// `#[path]` is relative to and `children` the one that holds the files of
/// `mod x;`; an inline `mod x { ... }` moves both to `<children>/x`.
fn modules(
    t: &Tokens,
    start: usize,
    end: usize,
    dir: &str,
    children: &str,
    files: &BTreeMap<String, String>,
    found: &mut Vec<(String, bool)>,
) {
    let mut i = start;
    while i < end {
        if t[i].0 == "macro_rules" && t.get(i + 1).is_some_and(|x| x.0 == "!") {
            i = skip_group(t, i + 3);
            continue;
        }
        if t[i].0 == "mod" && t.get(i + 1).is_some_and(|x| is_ident(&x.0)) {
            let attrs = attributes_before(t, after_visibility(t, i));
            let name = &t[i + 1].0;
            match t.get(i + 2).map(|x| x.0.as_str()) {
                Some(";") if !attrs.cfg => match attrs.path {
                    Some(path) => {
                        if let Some(path) = normalize(&join(dir, &path)) {
                            found.push((path, true));
                        }
                    }
                    None => {
                        for candidate in [
                            join(children, &format!("{name}.rs")),
                            join(children, &format!("{name}/mod.rs")),
                        ] {
                            if files.contains_key(&candidate) {
                                found.push((candidate, false));
                                break;
                            }
                        }
                    }
                },
                Some("{") => {
                    let close = skip_group(t, i + 2);
                    if !attrs.cfg {
                        let inner = join(children, name);
                        modules(
                            t,
                            i + 3,
                            close.saturating_sub(1),
                            &inner,
                            &inner,
                            files,
                            found,
                        );
                    }
                    i = close;
                    continue;
                }
                _ => {}
            }
        }
        i += 1;
    }
}

/// The start of the visibility (`pub`, `pub(crate)`, `pub(in path)`) that
/// ends right before the token at `item`, else `item`: where the item's
/// outer attributes end.
pub(crate) fn after_visibility(t: &Tokens, item: usize) -> usize {
    if item >= 1 && t[item - 1].0 == "pub" {
        return item - 1;
    }
    if item >= 1 && t[item - 1].0 == ")" {
        let mut depth = 0usize;
        for at in (0..item).rev() {
            match t[at].0.as_str() {
                ")" => depth += 1,
                "(" => {
                    depth -= 1;
                    if depth == 0 {
                        return if at >= 1 && t[at - 1].0 == "pub" {
                            at - 1
                        } else {
                            item
                        };
                    }
                }
                _ => {}
            }
        }
    }
    item
}

pub(crate) fn join(dir: &str, path: &str) -> String {
    if dir.is_empty() {
        path.to_string()
    } else {
        format!("{dir}/{path}")
    }
}

/// `path` with `.` and `..` resolved; `None` when it leaves the feature.
pub(crate) fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The index past the group whose opening bracket is at `open`.
pub(crate) fn skip_group(t: &Tokens, open: usize) -> usize {
    let mut depth = 0usize;
    for (at, (token, _)) in t.iter().enumerate().skip(open) {
        match token.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    t.len()
}

/// The outer attributes of the item at `item`, read backwards.
#[derive(Debug, Default)]
pub(crate) struct Attributes {
    pub cfg: bool,
    /// A `#[cfg_attr]` that sets `no_mangle`, `export_name` or `path`.
    pub conditional_glue: bool,
    pub no_mangle: bool,
    pub export_name: Option<String>,
    pub path: Option<String>,
}

impl Attributes {
    /// Adds the attribute whose tokens between `#[` and `]` are `inner`.
    fn add(&mut self, inner: &[(String, usize)]) {
        let words: Vec<&str> = inner.iter().map(|t| t.0.as_str()).collect();
        // `unsafe(no_mangle)` and `unsafe(export_name = "x")`.
        let words = match words.as_slice() {
            ["unsafe", "(", rest @ .., ")"] => rest,
            all => all,
        };
        match words {
            ["cfg", ..] => self.cfg = true,
            ["cfg_attr", rest @ ..] => {
                if rest
                    .iter()
                    .any(|w| matches!(*w, "no_mangle" | "export_name" | "path"))
                {
                    self.conditional_glue = true;
                }
            }
            ["no_mangle"] => self.no_mangle = true,
            ["export_name", "=", value] => {
                self.export_name = string_literal(value);
            }
            ["path", "=", value] => self.path = string_literal(value),
            _ => {}
        }
    }
}

/// The contents of a plain string literal.
/// The contents of a plain (`"x"`) or raw (`r"x"`, `r#"x"#`) string literal
/// without escapes.
fn string_literal(token: &str) -> Option<String> {
    let (body, raw) = match token.strip_prefix('r') {
        Some(rest) => {
            let hashes = rest.len() - rest.trim_start_matches('#').len();
            let body = rest[hashes..].strip_suffix(&"#".repeat(hashes))?;
            (body, true)
        }
        None => (token, false),
    };
    let inner = body.strip_prefix('"')?.strip_suffix('"')?;
    (raw || !inner.contains('\\')).then(|| inner.to_string())
}

/// The attributes written right before the token at `item`.
pub(crate) fn attributes_before(t: &Tokens, item: usize) -> Attributes {
    let mut attrs = Attributes::default();
    let mut end = item;
    while end >= 3 && t[end - 1].0 == "]" {
        // Find the `[` that opens the group closing at end - 1.
        let mut depth = 0usize;
        let mut open = None;
        for at in (0..end).rev() {
            match t[at].0.as_str() {
                "]" | ")" | "}" => depth += 1,
                "[" | "(" | "{" => {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(at);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(open) = open else { break };
        if open == 0 || t[open].0 != "[" || t[open - 1].0 != "#" {
            break;
        }
        attrs.add(&t[open + 1..end - 1]);
        end = open - 1;
    }
    attrs
}

/// The attributes of the run that starts at `start` (a `#` followed by
/// `[`), and the index of the item after them.
fn attributes_from(t: &Tokens, start: usize) -> (Attributes, usize) {
    let mut attrs = Attributes::default();
    let mut at = start;
    while at + 1 < t.len() && t[at].0 == "#" && t[at + 1].0 == "[" {
        let end = skip_group(t, at + 1);
        attrs.add(&t[at + 2..end.saturating_sub(1).max(at + 2)]);
        at = end;
    }
    (attrs, at)
}

/// Where something is written: the file relative to the feature and the
/// line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Site {
    pub file: String,
    pub line: usize,
}

/// A bridge of `#[lunar::export(c_header)]` or `#[lunar::hook]`.
#[derive(Debug, Clone)]
pub struct Bridge {
    /// The C name: the `as` identifier, else the Rust name.
    pub id: String,
    /// The Rust name.
    pub name: String,
    /// The vendor hook, for a vendor hook bridge.
    pub hook: Option<String>,
    pub site: Site,
}

/// A glue entry of `lunar::indirect_call!`: name, arguments, targets.
pub type IndirectGlue = (String, Option<Vec<GlueArg>>, Vec<String>, Site);

/// What the Rust files of one object name.
#[derive(Debug, Default)]
pub struct Scan {
    /// `#[no_mangle]`, `#[export_name]`, `symbol:` and local macro names.
    pub definitions: BTreeMap<String, Vec<Site>>,
    pub bridges: Vec<Bridge>,
    /// `#[lunar::c_fn]`: C name, target.
    pub callbacks: Vec<(String, String, Site)>,
    /// Glue entries of `lunar::indirect_call!`.
    pub indirect: Vec<IndirectGlue>,
    /// The storage macros, as entries with their names.
    pub storage: Vec<(String, GlueEntry, Site)>,
    /// `rust_do_trace_<event>`: event, sites.
    pub traces: BTreeMap<String, Vec<Site>>,
    /// Malformed glue macros.
    pub problems: Vec<DeclProblem>,
}

impl Scan {
    fn new(files: &[String], texts: &BTreeMap<String, String>) -> Self {
        let parsed: Vec<(&String, Tokens)> = files
            .iter()
            .filter_map(|file| texts.get(file).map(|text| (file, tokens(text))))
            .collect();
        // The feature-local macros that define `#[no_mangle]` items.
        let mut macros = BTreeSet::new();
        for (_, t) in &parsed {
            for i in 0..t.len() {
                let name = (t[i].0 == "macro_rules" && t.get(i + 1).is_some_and(|x| x.0 == "!"))
                    .then(|| t.get(i + 2).filter(|x| is_ident(&x.0)))
                    .flatten();
                if let Some(name) = name {
                    let end = skip_group(t, i + 3);
                    let body = &t[(i + 3).min(end)..end];
                    if body.windows(4).any(|w| {
                        w[0].0 == "#" && w[1].0 == "[" && w[2].0 == "no_mangle" && w[3].0 == "]"
                    }) || body.windows(6).any(|w| {
                        w[0].0 == "#"
                            && w[1].0 == "["
                            && w[2].0 == "unsafe"
                            && w[3].0 == "("
                            && w[4].0 == "no_mangle"
                    }) {
                        macros.insert(name.0.clone());
                    }
                }
            }
        }
        let mut scan = Self::default();
        for (file, t) in &parsed {
            scan.file(file, t, &macros);
        }
        scan
    }

    fn file(&mut self, file: &str, t: &Tokens, macros: &BTreeSet<String>) {
        let site = |i: usize| Site {
            file: file.to_string(),
            line: t[i].1,
        };
        // The functions under a lunar attribute front end, by their first attribute.
        let attributed: BTreeMap<usize, attr::Attributed> =
            find(t).into_iter().map(|item| (item.start, item)).collect();
        let mut i = 0;
        while i < t.len() {
            let word = t[i].0.as_str();
            if word == "macro_rules" && t.get(i + 1).is_some_and(|x| x.0 == "!") {
                i = skip_group(t, i + 3);
                continue;
            }
            if word == "#" && t.get(i + 1).is_some_and(|x| x.0 == "[") {
                let (attrs, item) = attributes_from(t, i);
                let front = attributed.get(&i);
                if attrs.cfg {
                    // A cfg-gated item defines no glue. A trace it calls
                    // still is: the glue only defines the bridge, which is
                    // harmless when the condition is off and needed when it
                    // is on. A gated bridge would still meet the
                    // generator's scan of every Rust file, which does not
                    // read cfg.
                    let end = item_end(t, item).max(i + 1);
                    for at in item..end.min(t.len()) {
                        self.trace(t, at, file);
                    }
                    // The item itself, or one inside a gated module or block.
                    for front in attributed
                        .range(i..end)
                        .map(|(_, front)| front)
                        .filter(|f| matches!(f.kind, "export" | "hook" | "c_fn"))
                    {
                        self.problems.push(DeclProblem {
                            code: E_DECL,
                            file: file.to_string(),
                            line: Some(front.line),
                            message: format!(
                                "#[lunar::{}] under #[cfg]: object glue cannot gate it; move the condition into the function",
                                front.kind
                            ),
                        });
                    }
                    i = end;
                    continue;
                }
                if attrs.conditional_glue {
                    self.problems.push(DeclProblem {
                        code: E_DECL,
                        file: file.to_string(),
                        line: Some(t[i].1),
                        message: "#[cfg_attr] sets no_mangle, export_name or path: object glue cannot read a conditional one; use #[cfg] on the whole item".to_string(),
                    });
                }
                let declaration = front.and_then(|front| Some((front, front.declaration()?)));
                if let Some((front, (name, body))) = declaration {
                    if name == "c_fn" {
                        // The front end makes the target `#[no_mangle] extern "C"`.
                        self.definitions
                            .entry(front.name.to_string())
                            .or_default()
                            .push(site(front.name_at));
                    }
                    self.lunar_macro(name, &body, site(front.attr));
                }
                if let Some(name) = attrs.export_name {
                    self.definitions.entry(name).or_default().push(site(i));
                } else if let Some(name) = attrs.no_mangle.then(|| item_name(t, item)).flatten() {
                    self.definitions
                        .entry(name.to_string())
                        .or_default()
                        .push(site(i));
                }
                i = item.max(i + 1);
                continue;
            }
            if word == "lunar"
                && t.get(i + 1).is_some_and(|x| x.0 == ":")
                && t.get(i + 2).is_some_and(|x| x.0 == ":")
                && t.get(i + 4).is_some_and(|x| x.0 == "!")
                && t.get(i + 5)
                    .is_some_and(|x| matches!(x.0.as_str(), "(" | "[" | "{"))
            {
                let end = skip_group(t, i + 5);
                if !attributes_before(t, i).cfg {
                    let body = &t[i + 6..end.saturating_sub(1).max(i + 6)];
                    self.lunar_macro(&t[i + 3].0, body, site(i));
                }
                i += 1;
                continue;
            }
            if macros.contains(word)
                && t.get(i + 1).is_some_and(|x| x.0 == "!")
                && t.get(i + 2)
                    .is_some_and(|x| matches!(x.0.as_str(), "(" | "[" | "{"))
            {
                let end = skip_group(t, i + 2);
                for at in i + 3..end.saturating_sub(1).max(i + 3) {
                    self.trace(t, at, file);
                }
                if !attributes_before(t, i).cfg {
                    for (token, line) in &t[i + 3..end.saturating_sub(1).max(i + 3)] {
                        if is_ident(token) {
                            self.definitions
                                .entry(token.clone())
                                .or_default()
                                .push(Site {
                                    file: file.to_string(),
                                    line: *line,
                                });
                        }
                    }
                }
                i = end;
                continue;
            }
            self.trace(t, i, file);
            i += 1;
        }
    }

    /// Records the token at `at` when it names a trace bridge
    /// `rust_do_trace_<event>`.
    fn trace(&mut self, t: &Tokens, at: usize, file: &str) {
        let word = t[at].0.as_str();
        let event = word
            .strip_prefix("rust_do_trace_")
            .filter(|event| !event.is_empty() && is_ident(word));
        if let Some(event) = event {
            self.traces
                .entry(event.to_string())
                .or_default()
                .push(Site {
                    file: file.to_string(),
                    line: t[at].1,
                });
        }
    }

    fn lunar_macro(&mut self, name: &str, body: &[(String, usize)], site: Site) {
        let words: Vec<&str> = body.iter().map(|t| t.0.as_str()).collect();
        let bad = |what: &str| DeclProblem {
            code: E_DECL,
            file: site.file.clone(),
            line: Some(site.line),
            message: format!("lunar::{name}!: {what}"),
        };
        if name == "params" {
            for parameter in rust_param_block(body, &mut |_| {}) {
                if let Some(symbol) = parameter.symbol {
                    self.definitions.entry(symbol).or_default().push(Site {
                        file: site.file.clone(),
                        line: parameter.line,
                    });
                }
            }
            return;
        }
        if name == "indirect_call" {
            self.indirect_glue(body, &bad, &site);
            return;
        }
        if name == "elevator_attrs" {
            for table in declarations::items(body).filter(|item| !item.conditional) {
                if let Some(body) = table.body {
                    let symbol = match declarations::field(body, "symbol") {
                        Some(value) => declarations::name(value),
                        None => Some(table.name.to_string()),
                    };
                    if let Some(symbol) = symbol {
                        self.definitions.entry(symbol).or_default().push(Site {
                            file: site.file.clone(),
                            line: table.line,
                        });
                    }
                }
            }
            return;
        }
        // `symbol: "x"` names a definition in any lunar macro.
        for (k, window) in words.windows(3).enumerate() {
            let symbol = (window[0] == "symbol" && window[1] == ":")
                .then(|| string_literal(window[2]))
                .flatten();
            if let Some(symbol) = symbol {
                self.definitions.entry(symbol).or_default().push(Site {
                    file: site.file.clone(),
                    line: body[k].1,
                });
            }
        }
        match name {
            // A catalogue or permanent hook registers from Rust; it needs no glue.
            "vendor_hook" if native_hook(&words) => {}
            "export" | "vendor_hook" => {
                // The generator reports a malformed bridge, or a native export (no
                // `#[c_header]`), which object glue cannot own.
                if let Ok((rust, id)) = rust_bridge(name, &words) {
                    self.bridges.push(Bridge {
                        hook: (name == "vendor_hook").then(|| rust.clone()),
                        id,
                        name: rust,
                        site,
                    });
                }
            }
            "c_fn" => {
                let mut rest = words.as_slice();
                if rest.is_empty() {
                    self.problems
                        .push(bad("write one or more \"<C name> => <target>;\""));
                }
                while !rest.is_empty() {
                    match rest {
                        [c_name, "=", ">", target, ";", tail @ ..]
                            if is_ident(c_name) && is_ident(target) =>
                        {
                            self.callbacks
                                .push(((*c_name).into(), (*target).into(), site.clone()));
                            rest = tail;
                        }
                        [c_name, "=", ">", target] if is_ident(c_name) && is_ident(target) => {
                            self.callbacks
                                .push(((*c_name).into(), (*target).into(), site.clone()));
                            rest = &[];
                        }
                        _ => {
                            self.problems
                                .push(bad("write one or more \"<C name> => <target>;\""));
                            break;
                        }
                    }
                }
            }
            "static_srcu" | "percpu_spinlock" | "percpu_rwlock" => match words.as_slice() {
                [item] | [item, ","] if is_ident(item) => {
                    let item = (*item).to_string();
                    let entry = match name {
                        "static_srcu" => GlueEntry::Srcu { name: item.clone() },
                        "percpu_spinlock" => GlueEntry::PercpuSpinlock { name: item.clone() },
                        _ => GlueEntry::PercpuRwlock { name: item.clone() },
                    };
                    self.storage.push((item, entry, site));
                }
                _ => self.problems.push(bad("write the name it defines")),
            },
            "atomic_notifier_head" => match words.as_slice() {
                // The type of the chain's data matters to the Rust handle only.
                [item, ":", data @ ..] if is_ident(item) && !matches!(data, [] | [","]) => {
                    let item = (*item).to_string();
                    let entry = GlueEntry::AtomicNotifierHead { name: item.clone() };
                    self.storage.push((item, entry, site));
                }
                _ => self.problems.push(bad(
                    "write the name it defines and the type of its data: `name: Data`",
                )),
            },
            _ => {}
        }
    }

    fn indirect_glue(
        &mut self,
        body: &[(String, usize)],
        bad: &dyn Fn(&str) -> DeclProblem,
        site: &Site,
    ) {
        for tokens in rust_items(body) {
            let Some(item) = declarations::Item::parse(tokens) else {
                self.problems
                    .push(bad("write one or more `name { ... }` blocks"));
                continue;
            };
            if item.conditional {
                continue;
            }
            let entry_site = Site {
                file: site.file.clone(),
                line: item.line,
            };
            match indirect_entry(item, entry_site) {
                Ok(Some(entry)) => self.indirect.push(entry),
                Ok(None) => (),
                Err(message) => self.problems.push(DeclProblem {
                    line: Some(item.line),
                    ..bad(&format!("{}: {message}", item.name))
                }),
            }
        }
    }
}

fn indirect_entry(
    item: declarations::Item<'_>,
    site: Site,
) -> Result<Option<IndirectGlue>, String> {
    let body = item.body.ok_or("expected a declaration block")?;
    let field = |key| declarations::field(body, key);
    let Some(glue) = field("glue") else {
        for key in ["caller", "reference", "logical"] {
            if field(key).and_then(declarations::string).is_none() {
                return Err(format!("`{key}` takes a string literal"));
            }
        }
        if item.value.is_some() != field("function").is_some() {
            return Err("a local route needs both a type and `function: ...`".into());
        }
        if field("args").is_some() || field("targets").is_some() {
            return Err("`args` and `targets` require `glue: true`".into());
        }
        return Ok(None);
    };
    if !matches!(glue, [(flag, _)] if flag == "true") {
        return Err("write `glue: true`".into());
    }
    if item.value.is_some()
        || ["caller", "reference", "logical", "function"]
            .into_iter()
            .any(|key| field(key).is_some())
    {
        return Err("a glue entry cannot declare a route".into());
    }
    let list = |key| match field(key) {
        None => Ok(None),
        Some([(open, _), items @ .., (close, _)]) if open == "[" && close == "]" => {
            Ok(Some(rust_items(items).map(declarations::text)))
        }
        _ => Err(format!("`{key}` takes a bracketed list")),
    };
    let args = list("args")?
        .map(|args| {
            args.map(|arg| {
                if is_ident(&arg) {
                    Ok(GlueArg::Parameter(arg))
                } else if let Some(value) =
                    literal::initializer(&arg, "i32", literal::Language::Rust)
                        .and_then(|value| value.as_integer())
                        .and_then(|value| i32::try_from(value).ok())
                {
                    Ok(GlueArg::Integer(value))
                } else {
                    Err(format!(
                        "the argument {arg:?} is neither a parameter name nor an integer"
                    ))
                }
            })
            .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let targets: Vec<_> = list("targets")?.into_iter().flatten().collect();
    if !targets.iter().all(|target| is_ident(target)) {
        return Err("`targets` takes a list of C identifiers".into());
    }
    Ok(Some((item.name.to_string(), args, targets, site)))
}

/// The index past the item, statement, field or match arm that starts at
/// `at`: past its first braced group or the `;` that ends it, or at the
/// `,` or closing bracket that ends it (not consumed). Commas inside
/// generic arguments (`<A, B>`) do not end it.
pub(crate) fn item_end(t: &Tokens, mut at: usize) -> usize {
    let mut angle = 0usize;
    while at < t.len() {
        match t[at].0.as_str() {
            ";" => return at + 1,
            "{" => return skip_group(t, at),
            "(" | "[" => at = skip_group(t, at),
            ")" | "]" | "}" => return at,
            "," if angle == 0 => return at,
            "<" => {
                angle += 1;
                at += 1;
            }
            ">" => {
                // Not the `>` of `->` or `=>`.
                if !(at >= 1 && matches!(t[at - 1].0.as_str(), "-" | "=")) {
                    angle = angle.saturating_sub(1);
                }
                at += 1;
            }
            _ => at += 1,
        }
    }
    t.len()
}

/// The name of the item at `at` after its attributes: `[pub[(..)]]
/// [unsafe] [extern "C"] static [mut] <name>` or `fn <name>`.
fn item_name(t: &Tokens, mut at: usize) -> Option<&str> {
    while let Some((word, _)) = t.get(at) {
        match word.as_str() {
            "pub" => {
                at += 1;
                if t.get(at).is_some_and(|x| x.0 == "(") {
                    at = skip_group(t, at);
                }
            }
            "unsafe" | "extern" | "static" | "mut" | "fn" | "safe" | "const" | "async" => at += 1,
            literal if literal.starts_with('"') => at += 1,
            name if is_ident(name) => return Some(name),
            _ => return None,
        }
    }
    None
}

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glue scans of `files` for the roots `roots` (path, glue).
    fn scanned(roots: &[(&str, bool)], files: &[(&str, &str)]) -> Scans {
        let sources: Vec<Source> = files
            .iter()
            .map(|(path, text)| Source {
                path: (*path).to_string(),
                text: (*text).to_string(),
            })
            .collect();
        let roots: Vec<Root> = roots
            .iter()
            .map(|(path, glue)| Root {
                path: (*path).to_string(),
                glue: *glue,
            })
            .collect();
        scan(&sources, &roots)
    }

    /// The scan of the first root.
    fn first(scans: &Scans) -> &Scan {
        &scans.roots[0].1
    }

    fn messages(problems: &[DeclProblem]) -> Vec<String> {
        problems
            .iter()
            .map(|p| format!("{}:{}: {}", p.file, p.line.unwrap_or(0), p.message))
            .collect()
    }

    /// An indirect call: name, arguments, targets.
    type Indirect<'a> = (&'a str, Option<Vec<GlueArg>>, Vec<String>);

    fn indirect(scan: &Scan) -> Vec<Indirect<'_>> {
        scan.indirect
            .iter()
            .map(|(name, args, targets, _)| (name.as_str(), args.clone(), targets.clone()))
            .collect()
    }

    /// The names of `sites` with the files that define them.
    fn named(sites: &BTreeMap<String, Vec<Site>>) -> Vec<(&str, Vec<&str>)> {
        sites
            .iter()
            .map(|(name, sites)| {
                let files = sites.iter().map(|site| site.file.as_str()).collect();
                (name.as_str(), files)
            })
            .collect()
    }

    #[test]
    fn modules_follow_visibility_and_inline_blocks_and_cfg_skips_whole_items() {
        let main = r##"
#[path = r"alt.rs"] pub(crate) mod child;
#[cfg(test)] pub mod gated;
mod outer {
    mod inner;
}
#[cfg(test)]
mod tests {
    #[no_mangle]
    static mut in_test: u32 = 0;
    lunar::static_srcu!(test_domain);
}
#[cfg(CONFIG_X)]
fn gated_fn<A, B>() {
    rust_do_trace_gated();
    lunar::static_srcu!(gated_domain);
}
struct S {
    #[cfg(CONFIG_X)]
    a: u32,
    b: u32,
}
#[no_mangle]
static mut after_struct: u32 = 0;
#[export_name = r#"counter"#]
static COUNTER: u32 = 0;
#[cfg(CONFIG_X)]
#[lunar::export(c_header)]
fn gated_export() -> u32 { 0 }
#[cfg(CONFIG_X)]
#[lunar::c_fn(gated_c)]
fn gated_c_rust() {}
#[cfg(CONFIG_X)]
mod gated_mod {
    #[lunar::c_fn(nested_c)]
    fn nested_c_rust() {}
}
#[cfg(CONFIG_X)]
lunar::static_srcu!(direct_gated);
#[cfg(CONFIG_X)]
::lunar::percpu_rwlock!(rooted_gated);
"##;
        let scans = scanned(
            &[("main.rs", true)],
            &[
                ("main.rs", main),
                ("alt.rs", "#[no_mangle]\nstatic mut via_path: u32 = 0;\n"),
                (
                    "child.rs",
                    "#[no_mangle]\nstatic mut wrong_child: u32 = 0;\n",
                ),
                ("gated.rs", "#[no_mangle]\nstatic mut gated_def: u32 = 0;\n"),
                (
                    "outer/inner.rs",
                    "#[no_mangle]\nstatic mut nested: u32 = 0;\n",
                ),
            ],
        );
        let scan = first(&scans);
        assert_eq!(
            messages(&scan.problems),
            [
                "main.rs:28: #[lunar::export] under #[cfg]: object glue cannot gate it; move the condition into the function",
                "main.rs:31: #[lunar::c_fn] under #[cfg]: object glue cannot gate it; move the condition into the function",
                "main.rs:35: #[lunar::c_fn] under #[cfg]: object glue cannot gate it; move the condition into the function"
            ]
        );
        assert_eq!(
            named(&scan.definitions),
            [
                ("after_struct", vec!["main.rs"]),
                ("counter", vec!["main.rs"]),
                ("nested", vec!["outer/inner.rs"]),
                ("via_path", vec!["alt.rs"]),
            ]
        );
        // A gated item still calls the bridge when its condition is on; the bridge itself is
        // harmless when it is off.
        assert_eq!(named(&scan.traces), [("gated", vec!["main.rs"])]);
        assert!(scan.storage.is_empty(), "{:?}", scan.storage);
        assert!(scan.bridges.is_empty() && scan.callbacks.is_empty());
    }

    #[test]
    fn macros_give_exports_hooks_callbacks_indirect_calls_storage_and_traces() {
        let main = r#"
#[lunar::export(c_header)]
fn get_level() -> u32 { 0 }
#[lunar::export(c_header, id = level_set)]
fn set_level(v: u32) -> u32 { handlers::set(v) }
#[lunar::export(c_header)]
fn plain_export(v: u32) -> u32 { handlers::plain(v) }
#[lunar::hook(android_vh_exit, symbol = one_exit, abi)]
fn exit(data: &Data, task: &Task) {}
#[lunar::c_fn(timer_fn)]
fn timer_rust(t: *mut c_void) -> u32 { 0 }
#[lunar::c_fn(other_fn)]
fn other_rust(t: *mut c_void) -> u32 { 0 }
lunar::indirect_call! {
    call_send { targets: [timer_fn, other_fn], args: [conf, 80, 0], glue: true },
    call_plain { glue: true },
}
lunar::indirect_call! { ROUTE: T { function: handlers::x, caller: c"a", reference: c"b", logical: c"c" } }
lunar::static_srcu!(readers);
lunar::percpu_spinlock!(locks);
lunar::percpu_rwlock!(rwlocks,);
lunar::atomic_notifier_head!(chain: c::chain_data);
lunar::params! { LIMIT: i32 { perm: root_read, prefix: one, description: "Set the limit." }, }
fn fire() {
    unsafe { c::rust_do_trace_level_changed(1) };
}
"#;
        let scans = scanned(&[("main.rs", true)], &[("main.rs", main)]);
        let scan = first(&scans);
        assert!(scan.problems.is_empty(), "{:?}", messages(&scan.problems));
        let bridges: Vec<(&str, &str, Option<&str>)> = scan
            .bridges
            .iter()
            .map(|b| (b.id.as_str(), b.name.as_str(), b.hook.as_deref()))
            .collect();
        assert_eq!(
            bridges,
            [
                ("get_level", "get_level", None),
                ("level_set", "set_level", None),
                ("plain_export", "plain_export", None),
                ("one_exit", "android_vh_exit", Some("android_vh_exit")),
            ]
        );
        let callbacks: Vec<(&str, &str)> = scan
            .callbacks
            .iter()
            .map(|(c_name, target, _)| (c_name.as_str(), target.as_str()))
            .collect();
        assert_eq!(
            callbacks,
            [("timer_fn", "timer_rust"), ("other_fn", "other_rust")]
        );
        // The front end makes a callback's target `#[no_mangle]`.
        assert_eq!(
            named(&scan.definitions),
            [
                ("other_rust", vec!["main.rs"]),
                ("timer_rust", vec!["main.rs"])
            ]
        );
        assert_eq!(
            indirect(scan),
            [
                (
                    "call_send",
                    Some(vec![
                        GlueArg::Parameter("conf".into()),
                        GlueArg::Integer(80),
                        GlueArg::Integer(0),
                    ]),
                    vec!["timer_fn".to_string(), "other_fn".to_string()],
                ),
                ("call_plain", None, Vec::new()),
            ]
        );
        let storage: Vec<&GlueEntry> = scan.storage.iter().map(|(_, entry, _)| entry).collect();
        assert_eq!(
            storage,
            [
                &GlueEntry::Srcu {
                    name: "readers".into()
                },
                &GlueEntry::PercpuSpinlock {
                    name: "locks".into()
                },
                &GlueEntry::PercpuRwlock {
                    name: "rwlocks".into()
                },
                &GlueEntry::AtomicNotifierHead {
                    name: "chain".into()
                },
            ]
        );
        assert_eq!(named(&scan.traces), [("level_changed", vec!["main.rs"])]);
    }

    #[test]
    fn indirect_blocks_distinguish_routes_and_forwarding() {
        let main = r#"
lunar::indirect_call! {
    pub(crate) PLAIN { logical: c"stock", caller: c"caller", reference: c"reference" },
    LOCAL: unsafe extern "C" fn(u32, u32) { function: handler::local, caller: c"x", reference: c"y", logical: c"z" },
    #[cfg(CONFIG_TEST)] gated { glue: true },
    forward { glue: true },
    empty { args: [], glue: true },
}
"#;
        let scans = scanned(&[("main.rs", true)], &[("main.rs", main)]);
        let scan = first(&scans);
        assert!(scan.problems.is_empty(), "{:?}", messages(&scan.problems));
        assert_eq!(
            indirect(scan),
            [
                ("forward", None, Vec::new()),
                ("empty", Some(Vec::new()), Vec::new()),
            ]
        );
        let scans = scanned(
            &[("main.rs", true)],
            &[(
                "main.rs",
                "lunar::indirect_call! { invalid { args: [1 + 2], glue: true } }",
            )],
        );
        let problems = &first(&scans).problems;
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].code, E_DECL);
        let message = &problems[0].message;
        assert!(message.contains("neither a parameter name nor an integer"));
    }

    #[test]
    fn notifier_heads_name_the_type_of_their_data() {
        let main = "lunar::atomic_notifier_head!(bare);\nlunar::atomic_notifier_head!(empty:);\nlunar::atomic_notifier_head!(typed: Data);\n";
        let scans = scanned(&[("main.rs", true)], &[("main.rs", main)]);
        let scan = first(&scans);
        assert_eq!(
            messages(&scan.problems),
            [
                "main.rs:1: lunar::atomic_notifier_head!: write the name it defines and the type of its data: `name: Data`",
                "main.rs:2: lunar::atomic_notifier_head!: write the name it defines and the type of its data: `name: Data`"
            ]
        );
        let names: Vec<&str> = scan
            .storage
            .iter()
            .map(|(name, _, _)| name.as_str())
            .collect();
        assert_eq!(names, ["typed"]);
    }

    #[test]
    fn glue_macros_must_be_written_with_their_path() {
        let shared = r#"use lunar::{export, static_srcu};
#[export(c_header)] fn level() -> u32 { 0 }
static_srcu!(readers);
other::static_srcu!(x);
// export!(in_a_comment);
const TEXT: &str = "c_fn!(in_a_string)";
macro_rules! indirect_call { () => {} }
fn f() -> bool { let export = 1; export != 0 }
"#;
        let files = [
            ("first/main.rs", "#[path = \"../ffi/mod.rs\"]\nmod ffi;\n"),
            (
                "second/main.rs",
                "#[path = \"../ffi/mod.rs\"]\nmod ffi;\n::lunar::static_srcu!(own);\n",
            ),
            ("ffi/mod.rs", shared),
            (
                "plain/main.rs",
                "use lunar::export;\n#[export(c_header)] fn plain() {}\n",
            ),
        ];
        let scans = scanned(
            &[
                ("first/main.rs", true),
                ("second/main.rs", true),
                ("plain/main.rs", false),
            ],
            &files,
        );
        let path = |line: usize, name: &str| {
            format!(
                "ffi/mod.rs:{line}: {name}!: call lunar::{name}! with its path; object glue is derived only from that form"
            )
        };
        // lunar keeps the files that a glue object reaches.
        let reached: BTreeSet<String> = scans
            .roots
            .iter()
            .flat_map(|(root, _)| rust_files(root, &texts(&files)))
            .collect();
        let kept: Vec<DeclProblem> = scans
            .unqualified
            .iter()
            .filter(|problem| reached.contains(&problem.file))
            .cloned()
            .collect();
        assert_eq!(
            messages(&kept),
            [
                "ffi/mod.rs:2: #[export]: write #[lunar::export] with its path; object glue is derived only from that form".to_string(),
                path(3, "static_srcu"),
                path(4, "static_srcu")
            ]
        );
        // The plugin reports every file; the object without glue is not lunar's concern.
        assert_eq!(
            messages(&scans.unqualified).last().map(String::as_str),
            Some(
                "plain/main.rs:2: #[export]: write #[lunar::export] with its path; object glue is derived only from that form"
            )
        );
    }

    fn texts(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
            .collect()
    }
}
