// SPDX-License-Identifier: GPL-2.0

//! The runtime crates that a unit's Rust sources name, and what the runtime provider's crate
//! roots expose under a `#[cfg]`, so that lunar can derive a feature's `requires` from the
//! facades it uses.
//!
//! A use is any path whose first segment is a runtime crate (or an alias of one): a leaf of a
//! `use` tree (grouped, aliased or `::`-rooted), a qualified path in an expression or a type,
//! and a macro call. An alias (`use lunar_core as lc;`, `use lunar_core::{self as lc};`) holds
//! in the block or module that declares it, wherever in it the declaration stands, and not in
//! an inline `mod` inside it. A path with a leading `::` names a crate whatever is in scope. A
//! binding under a `#[cfg]` hides no crate: a path through it is a use of its crate under its
//! predicates as well. Each use carries the `#[cfg]` predicates of the items around it, and each
//! file the predicates of the `mod` declarations on its least gated path from a Rust root.
//! lunar keeps the mapping from a predicate to a feature and every judgment.

use std::collections::BTreeMap;

use crate::facts::{
    FacadeFile,
    FacadeItem,
    FacadeKind,
    FacadeTable,
    FacadeUse,
    FacadeUses, //
};
use crate::glue::Tokens;
use crate::glue::{
    after_visibility,
    attributes_before,
    item_end,
    join,
    normalize,
    skip_group, //
};
use crate::lexer::{
    is_ident,
    matching,
    tokens, //
};
use crate::unit::{
    self,
    Root,
    Source, //
};

/// The crate roots of the runtime provider, each with the crate it defines.
const CRATE_ROOTS: [(&str, &str); 2] = [("core/lib.rs", "lunar_core"), ("src/lib.rs", "lunar")];

/// A range of tokens that a `#[cfg]` predicate gates: `[start, end)`.
struct Gate {
    start: usize,
    end: usize,
    predicate: String,
}

/// The tokens of one Rust file and the ranges its `#[cfg]` predicates gate.
struct File {
    tokens: Tokens,
    gates: Vec<Gate>,
}

impl File {
    fn new(text: &str) -> Self {
        let tokens = tokens(text);
        let gates = gates(&tokens);
        Self { tokens, gates }
    }

    /// The predicates that gate the token at `at`, outermost first.
    fn gates_at(&self, at: usize) -> Vec<String> {
        self.gates
            .iter()
            .filter(|gate| gate.covers(at))
            .map(|gate| gate.predicate.clone())
            .collect()
    }

    /// The indices of the gates of the token at `at`.
    fn gate_indices(&self, at: usize) -> Vec<usize> {
        (0..self.gates.len())
            .filter(|i| self.gates[*i].covers(at))
            .collect()
    }
}

impl Gate {
    /// Whether the gate covers the token at `at`.
    fn covers(&self, at: usize) -> bool {
        self.start <= at && at < self.end
    }
}

/// The uses of the runtime crates `crates` in the Rust files of `sources` outside `patches/`,
/// with what gates each file from the roots `roots`.
pub fn facade_uses(sources: &[Source], roots: &[Root], crates: &[String]) -> FacadeUses {
    let files = parsed(sources);
    let root_paths: Vec<&str> = roots.iter().map(|root| root.path.as_str()).collect();
    let reach = reach(&files, &root_paths);
    let mut found = Vec::new();
    for (path, file) in &files {
        let uses = uses(file, crates);
        if uses.is_empty() {
            continue;
        }
        found.push(FacadeFile {
            path: path.clone(),
            reach: reach.get(path).cloned(),
            uses,
        });
    }
    FacadeUses { files: found }
}

/// What the crate roots of the runtime provider (`core/lib.rs` for `lunar_core`, `src/lib.rs`
/// for `lunar`) among the files of `sources` expose: their `pub mod` and `pub use` items and
/// the `#[macro_export]` macros of the files they reach. Only the provider's unit answers it.
pub fn facade_table(sources: &[Source]) -> FacadeTable {
    let files = parsed(sources);
    let mut items = Vec::new();
    for (root, krate) in CRATE_ROOTS {
        let Some(file) = files.iter().find(|(path, _)| path == root).map(|(_, f)| f) else {
            continue;
        };
        root_items(root, krate, file, &mut items);
        let reach = reach(&files, &[root]);
        for (path, file) in &files {
            if let Some(gates) = reach.get(path) {
                macros(path, krate, file, gates, &mut items);
            }
        }
    }
    FacadeTable { items }
}

/// The Rust files of `sources` outside `patches/`, parsed, in unit order.
fn parsed(sources: &[Source]) -> Vec<(String, File)> {
    unit::rust_sources(sources)
        .map(|source| (source.path.clone(), File::new(&source.text)))
        .collect()
}

/// The ranges of `t` that `#[cfg(..)]` and `#![cfg(..)]` attributes gate. An outer attribute
/// gates the item, statement, field or arm after it; an inner one the rest of its block.
fn gates(t: &Tokens) -> Vec<Gate> {
    let word = |i: usize| t.get(i).map_or("", |token| token.0.as_str());
    let mut found = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for i in 0..t.len() {
        match word(i) {
            "(" | "[" | "{" => open.push(i),
            ")" | "]" | "}" => {
                open.pop();
            }
            "#" => {}
            _ => continue,
        }
        if word(i) != "#" {
            continue;
        }
        let inner = word(i + 1) == "!";
        let bracket = i + 1 + usize::from(inner);
        if word(bracket) != "[" || word(bracket + 1) != "cfg" || word(bracket + 2) != "(" {
            continue;
        }
        let close = matching(t, bracket + 2);
        let predicate = predicate(&t[(bracket + 3).min(close)..close]);
        let end = if inner {
            open.last().map_or(t.len(), |&at| matching(t, at))
        } else {
            item_end(t, skip_group(t, bracket))
        };
        found.push(Gate {
            start: i,
            end,
            predicate,
        });
    }
    found
}

/// The text of a `cfg` predicate: its tokens, with a space after each comma and around
/// each `=`.
fn predicate(t: &[(String, usize)]) -> String {
    let mut text = String::new();
    for (token, _) in t {
        match token.as_str() {
            "," => text.push_str(", "),
            "=" => text.push_str(" = "),
            token => text.push_str(token),
        }
    }
    text
}

/// The first segment of a path written with a leading `::`: what follows
/// is a crate, never a name in scope.
const ROOT: &str = "::";

/// One leaf of a `use` tree: its segments ([`ROOT`] first for a leading
/// `::`), its alias and the line of its second named segment (of its first,
/// for a single one).
struct Leaf {
    segments: Vec<String>,
    alias: Option<String>,
    line: usize,
    /// The index of the token of the first segment.
    at: usize,
}

/// The leaves of the `use` tree in `t[start..end]`, with the segments of `prefix` in front.
fn leaves(t: &Tokens, start: usize, end: usize, prefix: &[String], out: &mut Vec<Leaf>) {
    let word = |i: usize| t.get(i).map_or("", |token| token.0.as_str());
    let mut segments = prefix.to_vec();
    let mut first: Option<usize> = None;
    let mut line: Option<usize> = None;
    let mut i = start;
    while i < end {
        match word(i) {
            ":" => {
                if segments.is_empty() {
                    segments.push(ROOT.to_string());
                }
                i += 1;
            }
            "{" => {
                let close = matching(t, i).min(end);
                let mut item = i + 1;
                while item < close {
                    let mut part = item;
                    while part < close && word(part) != "," {
                        if matches!(word(part), "{" | "(" | "[") {
                            part = matching(t, part);
                        }
                        part += 1;
                    }
                    let part = part.min(close);
                    if item < part {
                        leaves(t, item, part, &segments, out);
                    }
                    item = part + 1;
                }
                return;
            }
            "as" => {
                let alias = Some(word(i + 1).to_string());
                if let Some(at) = first {
                    out.push(Leaf {
                        segments,
                        alias,
                        line: line.unwrap_or(t[at].1),
                        at,
                    });
                }
                return;
            }
            segment => {
                if first.is_none() {
                    first = Some(i);
                }
                let named = segments.iter().filter(|s| *s != ROOT).count();
                if named == 1 && line.is_none() {
                    line = Some(t[i].1);
                }
                segments.push(segment.to_string());
                i += 1;
            }
        }
    }
    if let Some(at) = first {
        out.push(Leaf {
            segments,
            alias: None,
            line: line.unwrap_or(t[at].1),
            at,
        });
    }
}

/// The brace scopes of a file: for each token, the innermost `{` that
/// encloses it, and which `{` opens the body of an inline `mod`.
struct Scopes {
    /// Token index to the index of the innermost enclosing `{`.
    parent: Vec<Option<usize>>,
    /// The `{` tokens that open an inline `mod x { ... }`.
    modules: Vec<usize>,
}

impl Scopes {
    fn new(t: &Tokens) -> Self {
        let mut parent = Vec::with_capacity(t.len());
        let mut modules = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        for (i, (token, _)) in t.iter().enumerate() {
            if token == "}" {
                open.pop();
            }
            parent.push(open.last().copied());
            if token == "{" {
                let named = i >= 2 && t[i - 2].0 == "mod" && is_ident(&t[i - 1].0);
                if named {
                    modules.push(i);
                }
                open.push(i);
            }
        }
        Self { parent, modules }
    }

    /// The scope that a `use` at token `at` declares its names in: the
    /// innermost enclosing `{`, `None` for the file.
    fn of(&self, at: usize) -> Option<usize> {
        self.parent.get(at).copied().flatten()
    }

    /// How far out from token `at` the scope `scope` is, counted in braces;
    /// `None` when it does not enclose `at`, or when an inline `mod` lies
    /// between them (a module does not see the names of the one around it).
    fn depth(&self, at: usize, scope: Option<usize>) -> Option<usize> {
        let mut current = self.of(at);
        let mut depth = 0;
        loop {
            if current == scope {
                return Some(depth);
            }
            let open = current?;
            if self.modules.contains(&open) {
                return None;
            }
            current = self.of(open);
            depth += 1;
        }
    }

    /// The module that token `at` is in: the `{` of the innermost inline
    /// `mod` around it, `None` for the file.
    fn module(&self, at: usize) -> Option<usize> {
        let mut current = self.of(at);
        while let Some(open) = current {
            if self.modules.contains(&open) {
                return Some(open);
            }
            current = self.of(open);
        }
        None
    }
}

/// A name that a `use` binds in a scope, with the runtime crate it stands
/// for (`None` for anything else, which hides a crate of the same name)
/// and the gates it holds under: the indices of the file's gates around
/// the declaration and around the bindings it goes through.
#[derive(PartialEq)]
struct Binding {
    name: String,
    krate: Option<String>,
    scope: Option<usize>,
    gates: Vec<usize>,
}

/// A runtime crate that a path starts with, how many of its segments name
/// it, and the gates of the bindings it goes through that do not gate the
/// path itself.
#[derive(PartialEq)]
struct Resolved {
    krate: String,
    used: usize,
    gates: Vec<usize>,
}

/// What a path of one file is resolved against.
struct Names<'a> {
    file: &'a File,
    crates: &'a [String],
    bindings: &'a [Binding],
    scopes: &'a Scopes,
}

impl Names<'_> {
    /// The runtime crates that the path `segments` at token `at` starts
    /// with: a name in scope at `at`, a name that `self::` or `super::`
    /// reaches in an inline module of the file, or the crate after a
    /// leading `::`. A binding that holds wherever `at` is hides the names
    /// further out; one under a `#[cfg]` that `at` is not under hides
    /// nothing and stands for its crate under that `#[cfg]`, so that
    /// bindings of one name under exclusive predicates give each crate.
    fn resolve(&self, segments: &[String], at: usize) -> Vec<Resolved> {
        if segments.first().is_some_and(|first| first == ROOT) {
            let Some(name) = segments.get(1).filter(|name| self.crates.contains(name)) else {
                return Vec::new();
            };
            return vec![Resolved {
                krate: name.clone(),
                used: 2,
                gates: Vec::new(),
            }];
        }
        let mut module = None;
        let mut used = 0;
        for segment in segments {
            let current = match module {
                Some(current) => current,
                None => self.scopes.module(at),
            };
            match segment.as_str() {
                "self" if used == 0 => module = Some(current),
                // Above the file is another file.
                "super" if used == 0 || module.is_some() => {
                    let Some(current) = current else {
                        return Vec::new();
                    };
                    module = Some(self.scopes.module(current));
                }
                _ => break,
            }
            used += 1;
        }
        let Some(name) = segments.get(used) else {
            return Vec::new();
        };
        // The bindings of `name` that `at` sees, each with how far out it
        // is, and the gates of each that `at` is not under.
        let visible: Vec<(usize, &Binding, Vec<usize>)> = self
            .bindings
            .iter()
            .filter(|binding| binding.name == *name)
            .filter_map(|binding| {
                let depth = match module {
                    None => self.scopes.depth(at, binding.scope)?,
                    Some(scope) => (binding.scope == scope).then_some(0)?,
                };
                let gates = binding
                    .gates
                    .iter()
                    .copied()
                    .filter(|gate| !self.file.gates[*gate].covers(at))
                    .collect();
                Some((depth, binding, gates))
            })
            .collect();
        let nearest = visible
            .iter()
            .filter(|(_, _, gates)| gates.is_empty())
            .map(|(depth, _, _)| *depth)
            .min();
        let mut found: Vec<Resolved> = visible
            .into_iter()
            .filter(|(depth, _, _)| nearest.is_none_or(|nearest| *depth <= nearest))
            .filter_map(|(_, binding, gates)| {
                Some(Resolved {
                    krate: binding.krate.clone()?,
                    used: used + 1,
                    gates,
                })
            })
            .collect();
        if nearest.is_none() && module.is_none() && self.crates.contains(name) {
            found.push(Resolved {
                krate: name.clone(),
                used: used + 1,
                gates: Vec::new(),
            });
        }
        found
    }

    /// The predicates of the gates `gates`.
    fn predicates(&self, gates: &[usize]) -> Vec<String> {
        gates
            .iter()
            .map(|gate| self.file.gates[*gate].predicate.clone())
            .collect()
    }
}

/// One `use` (or `extern crate`) declaration: the token range it spans,
/// the scope it declares its names in and the leaves of its tree.
struct UseItem {
    range: (usize, usize),
    scope: Option<usize>,
    leaves: Vec<Leaf>,
}

/// The `use` and `extern crate` declarations of `t`.
fn use_items(t: &Tokens, scopes: &Scopes) -> Vec<UseItem> {
    let word = |i: usize| t.get(i).map_or("", |token| token.0.as_str());
    let mut items = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let start = match word(i) {
            "use" => i + 1,
            "extern" if word(i + 1) == "crate" => i + 2,
            _ => {
                i += 1;
                continue;
            }
        };
        let mut end = start;
        while end < t.len() && word(end) != ";" {
            if word(end) == "{" {
                end = matching(t, end);
            }
            end += 1;
        }
        let mut leaves_found = Vec::new();
        leaves(t, start, end.min(t.len()), &[], &mut leaves_found);
        items.push(UseItem {
            range: (i, end),
            scope: scopes.of(i),
            leaves: leaves_found,
        });
        i = end;
    }
    items
}

/// The names that the declarations `items` of `file` bind, each with the
/// runtime crate of `crates` it stands for: an alias (`use lunar_core as
/// lc;`, `use lunar_core::{self as lc};`, `extern crate lunar_core as
/// lc;`), an alias of an alias, a name brought into a module again (`use
/// super::lc;`), or a crate itself. Names in a scope do not depend on the
/// order they are declared in.
fn bindings(file: &File, items: &[UseItem], crates: &[String], scopes: &Scopes) -> Vec<Binding> {
    let leaves: Vec<(&UseItem, &Leaf)> = items
        .iter()
        .flat_map(|item| item.leaves.iter().map(move |leaf| (item, leaf)))
        .collect();
    let mut found: Vec<Binding> = Vec::new();
    // Each round resolves every name against the names of the round
    // before; a chain of aliases settles in as many rounds as it is long.
    for _ in 0..=leaves.len() {
        let names = Names {
            file,
            crates,
            bindings: &found,
            scopes,
        };
        let next: Vec<Binding> = leaves
            .iter()
            .flat_map(|(item, leaf)| binding(item, leaf, &names))
            .collect();
        if next == found {
            break;
        }
        found = next;
    }
    found
}

/// The names that the leaf `leaf` of the declaration `item` binds, one for
/// each runtime crate it stands for by `names`, or one that stands for
/// none; nothing for a glob or `_`.
fn binding(item: &UseItem, leaf: &Leaf, names: &Names) -> Vec<Binding> {
    let Some((last, rest)) = leaf.segments.split_last() else {
        return Vec::new();
    };
    let (path, last) = match last.as_str() {
        "self" => match rest.last() {
            Some(before) => (rest, before),
            None => return Vec::new(),
        },
        _ => (leaf.segments.as_slice(), last),
    };
    let name = leaf.alias.as_ref().unwrap_or(last);
    if name == "*" || name == "_" {
        return Vec::new();
    }
    let at = item.range.0;
    let own = names.file.gate_indices(at);
    let bound = |krate: Option<String>, mut gates: Vec<usize>| {
        gates.extend(&own);
        gates.sort_unstable();
        gates.dedup();
        Binding {
            name: name.clone(),
            krate,
            scope: item.scope,
            gates,
        }
    };
    let found: Vec<Binding> = names
        .resolve(path, at)
        .into_iter()
        .filter(|resolved| resolved.used == path.len())
        .map(|resolved| bound(Some(resolved.krate), resolved.gates))
        .collect();
    if found.is_empty() {
        return vec![bound(None, Vec::new())];
    }
    found
}

/// How many tokens one segment of a path and the `::` after it take.
const PATH_STEP: usize = 3;

/// The segments of the path that starts at token `j`: identifiers joined
/// by `::`.
fn path_at(t: &Tokens, j: usize) -> Vec<String> {
    let word = |i: usize| t.get(i).map_or("", |token| token.0.as_str());
    let mut segments = vec![word(j).to_string()];
    let mut at = j;
    while word(at + 1) == ":" && word(at + 2) == ":" && is_ident(word(at + PATH_STEP)) {
        at += PATH_STEP;
        segments.push(word(at).to_string());
    }
    segments
}

/// The uses of the runtime crates `crates` in `file`.
fn uses(file: &File, crates: &[String]) -> Vec<FacadeUse> {
    let t = &file.tokens;
    let word = |i: usize| t.get(i).map_or("", |token| token.0.as_str());
    let path_start = |i: usize| -> bool {
        // Not a later segment of another path (`a::lunar::x`), a field or a method.
        if i >= 2 && word(i - 1) == ":" && word(i - 2) == ":" {
            return i < 3 || !(is_ident(word(i - 3)) || matches!(word(i - 3), ">" | ")" | "]"));
        }
        i == 0 || word(i - 1) != "."
    };
    let scopes = Scopes::new(t);
    let items = use_items(t, &scopes);
    let bindings = bindings(file, &items, crates, &scopes);
    let names = Names {
        file,
        crates,
        bindings: &bindings,
        scopes: &scopes,
    };
    // A use at `at`, under the gates of `at` and those of the bindings of
    // `resolved`.
    let found_at = |at: usize, line: usize, item: &str, resolved: Resolved| {
        let mut gates = file.gates_at(at);
        gates.extend(names.predicates(&resolved.gates));
        FacadeUse {
            line: unit::line_number(line),
            krate: resolved.krate,
            item: item.to_string(),
            gates,
        }
    };
    let mut found: Vec<(usize, FacadeUse)> = Vec::new();
    for item in &items {
        for leaf in &item.leaves {
            for resolved in names.resolve(&leaf.segments, item.range.0) {
                let Some(name) = leaf
                    .segments
                    .get(resolved.used)
                    .filter(|name| *name != "self")
                else {
                    continue;
                };
                found.push((leaf.at, found_at(leaf.at, leaf.line, name, resolved)));
            }
        }
    }
    let in_use = |j: usize| {
        items
            .iter()
            .any(|item| item.range.0 <= j && j < item.range.1)
    };
    for j in 0..t.len() {
        if in_use(j) {
            continue;
        }
        if word(j + 1) != ":" || word(j + 2) != ":" || !is_ident(word(j + 3)) || !path_start(j) {
            continue;
        }
        let mut segments = path_at(t, j);
        let absolute = j >= 2 && word(j - 1) == ":" && word(j - 2) == ":";
        if absolute {
            segments.insert(0, ROOT.to_string());
        }
        for resolved in names.resolve(&segments, j) {
            let Some(item) = segments.get(resolved.used).cloned() else {
                continue;
            };
            // The token of the segment after the crate.
            let after = j + PATH_STEP * (resolved.used - usize::from(absolute));
            found.push((j, found_at(j, t[after].1, &item, resolved)));
        }
    }
    // Bindings of one name under exclusive predicates, in any order.
    found.sort_by(|(a, x), (b, y)| (a, &x.krate, &x.gates).cmp(&(b, &y.krate, &y.gates)));
    found.into_iter().map(|(_, found)| found).collect()
}

/// The `mod` declarations of `t`, followed also under `#[cfg]`: each named file with whether
/// it owns its directory and the index of the `mod` token. `dir` is the directory that a
/// `#[path]` is relative to and `children` the one that holds the files of `mod x;`; an inline
/// `mod x { ... }` moves both to `<children>/x`. Only files among `files` are named.
fn modules(
    t: &Tokens,
    range: (usize, usize),
    dir: &str,
    children: &str,
    files: &[(String, File)],
    found: &mut Vec<(String, bool, usize)>,
) {
    let known = |path: &str| files.iter().any(|(file, _)| file == path);
    let (mut i, end) = range;
    while i < end {
        if t[i].0 == "macro_rules" && t.get(i + 1).is_some_and(|x| x.0 == "!") {
            i = skip_group(t, i + 3);
            continue;
        }
        if t[i].0 != "mod" || !t.get(i + 1).is_some_and(|x| is_ident(&x.0)) {
            i += 1;
            continue;
        }
        let attrs = attributes_before(t, after_visibility(t, i));
        let name = &t[i + 1].0;
        match t.get(i + 2).map(|x| x.0.as_str()) {
            Some(";") => match attrs.path {
                Some(path) => {
                    if let Some(path) = normalize(&join(dir, &path)) {
                        found.push((path, true, i));
                    }
                }
                None => {
                    let candidates = [
                        join(children, &format!("{name}.rs")),
                        join(children, &format!("{name}/mod.rs")),
                    ];
                    if let Some(candidate) = candidates.into_iter().find(|c| known(c)) {
                        found.push((candidate, false, i));
                    }
                }
            },
            Some("{") => {
                let close = skip_group(t, i + 2);
                let inner = join(children, name);
                let range = (i + 3, close.saturating_sub(1));
                modules(t, range, &inner, &inner, files, found);
                i = close;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
}

/// The predicates on the least gated path from one of `roots` to each file of `files` that
/// a root reaches: those of the `mod` declarations on the way, outermost first.
fn reach(files: &[(String, File)], roots: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut best: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut todo: Vec<(String, bool, Vec<String>)> = roots
        .iter()
        .rev()
        .map(|root| (root.to_string(), true, Vec::new()))
        .collect();
    while let Some((path, owns, gates)) = todo.pop() {
        if best
            .get(&path)
            .is_some_and(|known| known.len() <= gates.len())
        {
            continue;
        }
        let Some((_, file)) = files.iter().find(|(file, _)| *file == path) else {
            continue;
        };
        best.insert(path.clone(), gates.clone());
        let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let owns = owns || path.rsplit('/').next() == Some("mod.rs");
        let children = if owns {
            dir.to_string()
        } else {
            path.trim_end_matches(".rs").to_string()
        };
        let t = &file.tokens;
        let mut found = Vec::new();
        modules(t, (0, t.len()), dir, &children, files, &mut found);
        for (child, owns, at) in found.into_iter().rev() {
            let mut child_gates = gates.clone();
            child_gates.extend(file.gates_at(at));
            todo.push((child, owns, child_gates));
        }
    }
    best
}

/// `gates` as one predicate: none, the one, or `all(..)` of several.
fn combined(gates: &[String]) -> Option<String> {
    match gates {
        [] => None,
        [one] => Some(one.clone()),
        all => Some(format!("all({})", all.join(", "))),
    }
}

/// The `pub mod` and `pub use` items at the top level of the crate root `file` (`path`) of
/// `krate`.
fn root_items(path: &str, krate: &str, file: &File, out: &mut Vec<FacadeItem>) {
    let t = &file.tokens;
    let word = |i: usize| t.get(i).map_or("", |token| token.0.as_str());
    let mut i = 0;
    while i < t.len() {
        if matches!(word(i), "(" | "[" | "{") {
            i = skip_group(t, i);
            continue;
        }
        if word(i) != "pub" {
            i += 1;
            continue;
        }
        let mut at = i + 1;
        if word(at) == "(" {
            at = skip_group(t, at);
        }
        let item = |name: String, kind, at: usize| FacadeItem {
            krate: krate.to_string(),
            name,
            kind,
            cfg: combined(&file.gates_at(at)),
            file: path.to_string(),
            line: unit::line_number(t[at].1),
        };
        match word(at) {
            "mod" if is_ident(word(at + 1)) => {
                out.push(item(word(at + 1).to_string(), FacadeKind::Module, at));
            }
            "use" => {
                let mut end = at + 1;
                while end < t.len() && word(end) != ";" {
                    if word(end) == "{" {
                        end = matching(t, end);
                    }
                    end += 1;
                }
                let mut tree = Vec::new();
                leaves(t, at + 1, end.min(t.len()), &[], &mut tree);
                for leaf in tree {
                    let name = leaf.alias.or_else(|| leaf.segments.last().cloned());
                    if let Some(name) = name.filter(|name| name != "*" && name != "self") {
                        out.push(item(name, FacadeKind::Reexport, leaf.at));
                    }
                }
                i = end;
                continue;
            }
            _ => {}
        }
        i = at;
    }
}

/// The `#[macro_export]` macros of `file` (`path`), a file that the crate root of `krate`
/// reaches through the predicates `reach`.
fn macros(path: &str, krate: &str, file: &File, reach: &[String], out: &mut Vec<FacadeItem>) {
    let t = &file.tokens;
    for i in 0..t.len() {
        if t[i].0 != "macro_rules" || !t.get(i + 1).is_some_and(|x| x.0 == "!") {
            continue;
        }
        let Some(name) = t.get(i + 2).filter(|x| is_ident(&x.0)) else {
            continue;
        };
        if !exported(t, i) {
            continue;
        }
        let mut gates = reach.to_vec();
        gates.extend(file.gates_at(i));
        out.push(FacadeItem {
            krate: krate.to_string(),
            name: name.0.clone(),
            kind: FacadeKind::Macro,
            cfg: combined(&gates),
            file: path.to_string(),
            line: unit::line_number(t[i].1),
        });
    }
}

/// Whether the attributes right before the token at `item` hold `#[macro_export]`.
fn exported(t: &Tokens, item: usize) -> bool {
    let mut end = item;
    while end >= 2 && t[end - 1].0 == "]" {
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
        let Some(open) = open else {
            return false;
        };
        if open == 0 || t[open].0 != "[" || t[open - 1].0 != "#" {
            return false;
        }
        if t.get(open + 1).is_some_and(|x| x.0 == "macro_export") {
            return true;
        }
        end = open - 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runtime crates of the tests.
    const CRATES: [&str; 2] = ["lunar", "lunar_core"];

    fn sources(files: &[(&str, &str)]) -> Vec<Source> {
        files
            .iter()
            .map(|(path, text)| Source {
                path: (*path).to_string(),
                text: (*text).to_string(),
            })
            .collect()
    }

    fn found(files: &[(&str, &str)]) -> FacadeUses {
        let roots = [Root {
            path: "main.rs".into(),
            glue: false,
        }];
        let crates: Vec<String> = CRATES.iter().map(|krate| krate.to_string()).collect();
        facade_uses(&sources(files), &roots, &crates)
    }

    /// The uses of the first file as (line, crate, item, gates).
    fn rows(uses: &FacadeUses) -> Vec<(u32, &str, &str, Vec<&str>)> {
        uses.files[0]
            .uses
            .iter()
            .map(|found| {
                let gates = found.gates.iter().map(String::as_str).collect();
                (found.line, found.krate.as_str(), found.item.as_str(), gates)
            })
            .collect()
    }

    #[test]
    fn grouped_aliased_and_rooted_uses_name_their_items() {
        let main = "use lunar_core::{\n    ctx,\n    stats::{self, Dir},\n};\nuse ::lunar_core::boost as b;\nuse lunar_core as core_facades;\nuse other::lunar_core::state;\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (2, "lunar_core", "ctx", vec![]),
                (3, "lunar_core", "stats", vec![]),
                (3, "lunar_core", "stats", vec![]),
                (5, "lunar_core", "boost", vec![]),
            ]
        );
    }

    #[test]
    fn paths_and_macro_calls_count_and_an_alias_resolves() {
        let main = "use lunar_core as lc;\nstatic H: lunar_core::ctx::HintSource = lc::ctx::HintSource::new();\nlunar_core::counters! { A }\nfn f() { ::lunar::pr_info!(\"lunar_core::state\"); x.lunar_core::y(); }\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (2, "lunar_core", "ctx", vec![]),
                (2, "lunar_core", "ctx", vec![]),
                (3, "lunar_core", "counters", vec![]),
                (4, "lunar", "pr_info", vec![]),
            ]
        );
    }

    #[test]
    fn a_self_alias_names_the_crate() {
        let main =
            "use lunar_core::{self as lc};\nuse lunar::{self};\nfn f() { lc::stats::get(); }\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(rows(&uses), [(3, "lunar_core", "stats", vec![])]);
    }

    #[test]
    fn an_alias_is_seen_in_its_own_scope_but_not_in_another_module() {
        let main = "mod a {\n    use lunar_core as lc;\n    fn f() { lc::ctx::x(); }\n    mod inner {\n        fn g() { lc::boost::y(); }\n    }\n}\nmod b {\n    fn g() { lc::boost::y(); }\n}\nfn h() {\n    use lunar_core as k;\n    { k::state::z(); }\n}\nfn i() { k::stats::w(); }\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (3, "lunar_core", "ctx", vec![]),
                (13, "lunar_core", "state", vec![]),
            ]
        );
    }

    #[test]
    fn an_alias_declared_later_in_the_scope_resolves() {
        let main = "use lc::stats;\nuse lunar_core as lc;\nuse l2::ctx;\nuse lc as l2;\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (1, "lunar_core", "stats", vec![]),
                (3, "lunar_core", "ctx", vec![]),
            ]
        );
    }

    #[test]
    fn a_name_brought_into_a_module_again_names_the_crate() {
        let main = "use lunar_core as lc;\nmod child {\n    use super::lc;\n    use super::lc::ctx;\n    fn f() { lc::stats::get(); super::lc::boost::grant(); }\n    mod deeper {\n        use super::super::lc as again;\n        fn g() { again::state::get(); self::again::stats::get(); }\n    }\n}\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (4, "lunar_core", "ctx", vec![]),
                (5, "lunar_core", "stats", vec![]),
                (5, "lunar_core", "boost", vec![]),
                (8, "lunar_core", "state", vec![]),
                (8, "lunar_core", "stats", vec![]),
            ]
        );
    }

    #[test]
    fn a_name_bound_in_scope_hides_the_crate_of_that_name() {
        let main = "use lunar_core as lunar;\nfn f() { lunar::stats::get(); ::lunar::pr_info!(); }\nmod other {\n    use crate::helpers as lunar_core;\n    fn g() { lunar_core::state::get(); lunar::ctx::x(); }\n}\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (2, "lunar_core", "stats", vec![]),
                (2, "lunar", "pr_info", vec![]),
                (5, "lunar", "ctx", vec![]),
            ]
        );
    }

    #[test]
    fn an_absolute_path_in_a_use_names_the_crate_whatever_is_in_scope() {
        let main = "use lunar_core as lunar;\nuse ::lunar::ctx;\nuse ::lunar as rt;\nuse ::lunar::{self as top};\nfn f() { rt::stats::get(); top::boost::grant(); lunar::state::get(); }\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (2, "lunar", "ctx", vec![]),
                (5, "lunar", "stats", vec![]),
                (5, "lunar", "boost", vec![]),
                (5, "lunar_core", "state", vec![]),
            ]
        );
    }

    #[test]
    fn a_binding_under_a_cfg_hides_no_crate() {
        let main = "#[cfg(any())]\nuse crate::helpers as lunar_core;\nfn f() { lunar_core::stats::get(); }\nmod m {\n    #[cfg(CONFIG_X)]\n    use lunar_core as lunar;\n    fn g() { lunar::ctx::get(); }\n}\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (3, "lunar_core", "stats", vec![]),
                (7, "lunar", "ctx", vec![]),
                (7, "lunar_core", "ctx", vec!["CONFIG_X"]),
            ]
        );
    }

    #[test]
    fn exclusive_bindings_of_one_name_give_the_same_uses_in_either_order() {
        let core = "#[cfg(CONFIG_A)]\nuse lunar_core as rt;\n";
        let lunar = "#[cfg(not(CONFIG_A))]\nuse lunar as rt;\n";
        let rest = "fn f() { rt::stats::get(); }\nuse rt::ctx;\n";
        let first = found(&[("main.rs", &format!("{core}{lunar}{rest}"))]);
        let second = found(&[("main.rs", &format!("{lunar}{core}{rest}"))]);
        let expected = [
            (5, "lunar", "stats", vec!["not(CONFIG_A)"]),
            (5, "lunar_core", "stats", vec!["CONFIG_A"]),
            (6, "lunar", "ctx", vec!["not(CONFIG_A)"]),
            (6, "lunar_core", "ctx", vec!["CONFIG_A"]),
        ];
        assert_eq!(rows(&first), expected);
        assert_eq!(rows(&second), expected);
    }

    #[test]
    fn enclosing_cfg_predicates_gate_a_use() {
        let main = "#[cfg(CONFIG_LUNAR_CORE_CTX)]\nmod hints {\n    #[cfg(not(CONFIG_X))]\n    use lunar_core::ctx;\n}\n#[cfg(all(CONFIG_A, feature = \"b\"))]\nlunar_core::counters! { A }\nfn f() {\n    #[cfg(CONFIG_LUNAR_CORE_BOOST)]\n    lunar_core::boost::grant();\n    lunar_core::state::get();\n}\n";
        let uses = found(&[("main.rs", main)]);
        assert_eq!(
            rows(&uses),
            [
                (
                    4,
                    "lunar_core",
                    "ctx",
                    vec!["CONFIG_LUNAR_CORE_CTX", "not(CONFIG_X)"]
                ),
                (
                    7,
                    "lunar_core",
                    "counters",
                    vec!["all(CONFIG_A, feature = \"b\")"]
                ),
                (10, "lunar_core", "boost", vec!["CONFIG_LUNAR_CORE_BOOST"]),
                (11, "lunar_core", "state", vec![]),
            ]
        );
    }

    #[test]
    fn gated_mod_declarations_give_the_reach_of_a_file() {
        let open = "use lunar_core::ctx;\n#[cfg(CONFIG_B)]\nmod both;\n";
        let uses = found(&[
            (
                "main.rs",
                "mod open;\n#[cfg(CONFIG_LUNAR_CORE_STATE)]\nmod category;\n#[cfg(CONFIG_A)]\nmod both;\n",
            ),
            ("open.rs", open),
            ("category.rs", "use lunar_core::state;\n"),
            ("both.rs", "use lunar_core::stats;\n"),
            ("open/both.rs", "use lunar_core::stats;\n"),
            ("unreached.rs", "use lunar_core::boost;\n"),
        ]);
        let reach: Vec<(&str, Option<Vec<&str>>)> = uses
            .files
            .iter()
            .map(|file| {
                let reach = file
                    .reach
                    .as_ref()
                    .map(|gates| gates.iter().map(String::as_str).collect());
                (file.path.as_str(), reach)
            })
            .collect();
        assert_eq!(
            reach,
            [
                ("open.rs", Some(vec![])),
                ("category.rs", Some(vec!["CONFIG_LUNAR_CORE_STATE"])),
                ("both.rs", Some(vec!["CONFIG_A"])),
                ("open/both.rs", Some(vec!["CONFIG_B"])),
                ("unreached.rs", None),
            ]
        );
    }

    #[test]
    fn the_provider_table_lists_modules_reexports_and_exported_macros() {
        let lib = "#![no_std]\n#[cfg(not(CONFIG_LUNAR_RUST_LUNAR))]\ncompile_error!(\"x\");\n#[cfg(CONFIG_LUNAR_CORE_CTX)]\npub mod ctx;\n#[cfg(CONFIG_LUNAR_CORE_STATS)]\npub mod stats;\nmod private;\n#[cfg(CONFIG_LUNAR_CORE_EXT)]\n#[doc(inline)]\npub use crate::__lunar_task_ext as task_ext;\npub mod open;\n";
        let stats = "#[macro_export]\n#[allow_internal_unsafe]\nmacro_rules! counters {\n    () => {};\n}\nmacro_rules! local {\n    () => {};\n}\n";
        let table = facade_table(&sources(&[
            ("core/lib.rs", lib),
            ("core/ctx.rs", "pub struct Hint;\n"),
            ("core/stats.rs", stats),
            ("other/lib.rs", "pub mod ignored;\n"),
        ]));
        let rows: Vec<(&str, FacadeKind, Option<&str>, &str, u32)> = table
            .items
            .iter()
            .map(|item| {
                let cfg = item.cfg.as_deref();
                (
                    item.name.as_str(),
                    item.kind,
                    cfg,
                    item.file.as_str(),
                    item.line,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "ctx",
                    FacadeKind::Module,
                    Some("CONFIG_LUNAR_CORE_CTX"),
                    "core/lib.rs",
                    5
                ),
                (
                    "stats",
                    FacadeKind::Module,
                    Some("CONFIG_LUNAR_CORE_STATS"),
                    "core/lib.rs",
                    7
                ),
                (
                    "task_ext",
                    FacadeKind::Reexport,
                    Some("CONFIG_LUNAR_CORE_EXT"),
                    "core/lib.rs",
                    11
                ),
                ("open", FacadeKind::Module, None, "core/lib.rs", 12),
                (
                    "counters",
                    FacadeKind::Macro,
                    Some("CONFIG_LUNAR_CORE_STATS"),
                    "core/stats.rs",
                    3
                ),
            ]
        );
        assert!(table.items.iter().all(|item| item.krate == "lunar_core"));
    }
}
