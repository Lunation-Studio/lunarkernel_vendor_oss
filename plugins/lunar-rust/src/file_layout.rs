// SPDX-License-Identifier: GPL-2.0

//! `W-FILE-LAYOUT`: the file names and the directory layout of a feature's Rust sources and FFI
//! boundaries.
//!
//! A feature's sources are cut by topic: `<topic>.rs` holds a topic, `<topic>/` its parts, and
//! `ffi/<topic>.rs` the unsafe part of `<topic>.rs`. The scan reads every `.rs` file of the
//! feature and every file inside an FFI boundary (an `ffi/` directory that holds a `mod.rs`),
//! never another C file (an imported C source keeps its names) and nothing below `patches/` or
//! the generated bindings. It reports each file once, for the first rule that it breaks, in this
//! order, at line 1 unless noted:
//!
//! 1. a `mod.rs` outside a directory named `ffi` or `common`: the module file is `<dir>.rs`
//!    next to `<dir>/`;
//! 2. a `#[path = ".."]` that renames: the module's name is not the stem of its file (for
//!    `x/mod.rs` the stem is `x`), at the attribute's line; a test-only `mod` (as
//!    [`test_ranges`] and [`test_files`] find it) is not read;
//! 3. a file named after the feature: its stem is the feature's name (the last segment of its
//!    ID) or starts with `<name>_`; a name of the template ([`TEMPLATE`]: `main.rs`, `trace.rs`,
//!    the fixed names of a boundary and the parts of a topic) is not reported;
//! 4. a `.rs` file `<dir>/<p>_<rest>.rs` beside the topic `<p>`: `<dir>/<p>.rs` or a file below
//!    `<dir>/<p>/` exists, for the longest such `_`-prefix `<p>` of the stem;
//! 5. a file in a boundary `D` whose parent is `P` (empty for the feature root), with the path
//!    `R` below `D` and `S` that path without its extension: other than the fixed names
//!    ([`FIXED`]), `P/S.rs` or a file below `P/S/` must exist; otherwise it is reported as
//!    `layouts.rs`, as named by kind (the last component of `S` is one of [`KINDS`]), as another
//!    `.rs` file, or as another `.c` or `.h` file.
//!
//! How the topics are cut, what `main.rs` holds and which headers `include/` holds are left to
//! review. The runtime provider is not checked.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::lexer::Token;
use crate::lexer::{
    matching,
    path_literal,
    tokens, //
};
use crate::rust_order::is_cfg_test;
use crate::unsafe_source::is_generated_binding;

/// The names a boundary always may hold, relative to it.
pub const FIXED: &[&str] = &["mod.rs", "layout.rs", "bindings.h", "kernel.c", "kernel.h"];

/// The stems that the feature template gives, which rule 3 never reports even in a feature
/// of that name: the root, the trace module, the fixed names of a boundary and the parts of a
/// topic.
const TEMPLATE: &[&str] = &[
    "main",
    "trace",
    "mod",
    "layout",
    "bindings",
    "kernel",
    "policy",
    "files",
    "input",
    "lifecycle",
];

/// The names that say what kind of code a boundary file holds instead of which topic it serves.
pub const KINDS: &[&str] = &[
    "hooks",
    "hook",
    "exports",
    "export",
    "raw",
    "views",
    "view",
    "calls",
    "call",
    "objects",
    "registration",
    "registrations",
    "layouts",
    "native",
    "runtime",
    "callbacks",
    "types",
    "helpers",
    "glue",
    "bridge",
    "bridges",
    "wrappers",
    "util",
    "utils",
];

/// The directories whose module file is `mod.rs`.
const MOD_RS_DIRS: &[&str] = &["ffi", "common"];

fn word(tokens: &[Token], i: usize) -> &str {
    tokens.get(i).map_or("", |t| t.0.as_str())
}

/// The index after the item that starts at `from`: after its first brace group, or after its
/// `;`, outside parentheses and brackets.
fn item_end(tokens: &[Token], from: usize) -> usize {
    let mut depth = 0usize;
    let mut i = from;
    while i < tokens.len() {
        match word(tokens, i) {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            "{" if depth == 0 => return matching(tokens, i) + 1,
            ";" if depth == 0 => return i + 1,
            _ => {}
        }
        i += 1;
    }
    tokens.len()
}

/// The index after the attribute `# [ .. ]` (or `# ! [ .. ]`) at `at`, and the tokens inside its
/// brackets; `None` when no attribute starts at `at`.
fn attribute(tokens: &[Token], at: usize) -> Option<(usize, &[Token])> {
    if word(tokens, at) != "#" {
        return None;
    }
    let open = at + 1 + usize::from(word(tokens, at + 1) == "!");
    if word(tokens, open) != "[" {
        return None;
    }
    let close = matching(tokens, open);
    Some((close + 1, &tokens[open + 1..close.min(tokens.len())]))
}

/// The token ranges of the test-only code of `tokens`: each item under an outer `cfg` that cannot
/// hold outside test builds (`cfg(test)`, `cfg(all(test, ..))`, as `W-RUST-ORDER` ranks a test
/// module), from its first attribute to its end, and the whole file for such an inner attribute.
pub fn test_ranges(tokens: &[Token]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let Some((mut end, inside)) = attribute(tokens, i) else {
            i += 1;
            continue;
        };
        if word(tokens, i + 1) == "!" {
            if is_cfg_test(inside) {
                let whole = 0..tokens.len();
                return vec![whole];
            }
            i = end;
            continue;
        }
        let start = i;
        let mut test = is_cfg_test(inside);
        while word(tokens, end) == "#" && word(tokens, end + 1) == "[" {
            let Some((next, inside)) = attribute(tokens, end) else {
                break;
            };
            test |= is_cfg_test(inside);
            end = next;
        }
        if test {
            let item = item_end(tokens, end);
            ranges.push(start..item);
            i = item;
        } else {
            i = end;
        }
    }
    ranges
}

/// A `mod` item of a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModItem {
    pub name: String,
    /// The `path = ".."` values of its attributes (also inside `cfg_attr`), each with its line.
    pub paths: Vec<(usize, String)>,
    /// Whether it is test-only.
    pub test: bool,
    /// Whether it is declared (`mod x;`) rather than inline.
    pub declared: bool,
}

/// The `mod` items of `tokens`, in order, inline modules' own items included.
pub fn mod_items(tokens: &[Token]) -> Vec<ModItem> {
    let tests = test_ranges(tokens);
    let mut items = Vec::new();
    let mut paths = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if let Some((end, inside)) = attribute(tokens, i) {
            if word(tokens, i + 1) != "!" {
                paths.extend(
                    inside
                        .iter()
                        .enumerate()
                        .filter(|(j, token)| token.0 == "path" && word(inside, j + 1) == "=")
                        .filter_map(|(j, token)| {
                            Some((token.1, path_literal(word(inside, j + 2)).ok()?))
                        }),
                );
            }
            i = end;
            continue;
        }
        let mut k = i;
        if word(tokens, k) == "pub" {
            k += 1;
            if word(tokens, k) == "(" {
                k = matching(tokens, k) + 1;
            }
        }
        if word(tokens, k) == "mod" && !word(tokens, k + 1).is_empty() {
            items.push(ModItem {
                name: word(tokens, k + 1).to_string(),
                paths: std::mem::take(&mut paths),
                test: tests.iter().any(|range| range.contains(&k)),
                declared: word(tokens, k + 2) == ";",
            });
            i = k + 2;
            continue;
        }
        paths.clear();
        i += 1;
    }
    items
}

/// The directory of `path`, empty for the feature root.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `dir/name`, or `name` when `dir` is the feature root.
fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// `path` with `.` and `..` components resolved; `None` when it leaves the feature.
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The file name of `path`.
fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// The stem of `name`: the name without its last extension.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// The files that the Rust sources `sources` declare test-only, directly (a test-only
/// `mod x;`) or through a test-only file, as feature paths. `roots` are the Rust roots, whose
/// modules live in their own directory as those of `main.rs` and `mod.rs` do.
pub fn test_files(sources: &[(String, String)], roots: &[String]) -> BTreeSet<String> {
    let declared: Vec<(&str, Vec<ModItem>)> = sources
        .iter()
        .map(|(path, text)| {
            let items = mod_items(&tokens(text))
                .into_iter()
                .filter(|item| item.declared)
                .collect();
            (path.as_str(), items)
        })
        .collect();
    let children = |path: &str, item: &ModItem| -> Vec<String> {
        let dir = parent(path);
        if let Some((_, target)) = item.paths.last() {
            return normalize(&join(dir, target)).into_iter().collect();
        }
        let name = file_name(path);
        let own =
            matches!(name, "main.rs" | "mod.rs" | "lib.rs") || roots.iter().any(|r| r == path);
        let base = if own {
            dir.to_string()
        } else {
            join(dir, stem(name))
        };
        vec![
            join(&base, &format!("{}.rs", item.name)),
            join(&base, &format!("{}/mod.rs", item.name)),
        ]
    };
    let mut test: BTreeSet<String> = BTreeSet::new();
    for (path, items) in &declared {
        for item in items.iter().filter(|item| item.test) {
            test.extend(children(path, item));
        }
    }
    loop {
        let before = test.len();
        for (path, items) in &declared {
            if test.contains(*path) {
                for item in items {
                    test.extend(children(path, item));
                }
            }
        }
        if test.len() == before {
            return test;
        }
    }
}

/// The first `#[path]` of the Rust source `text` that gives a module another name than its
/// file's, outside test-only code: its line, the module and the path.
fn rename(text: &str, test_file: bool) -> Option<(usize, String, String)> {
    if test_file {
        return None;
    }
    mod_items(&tokens(text))
        .into_iter()
        .filter(|item| !item.test)
        .find_map(|item| {
            item.paths.iter().find_map(|(line, target)| {
                let name = file_name(target);
                let stem = if name == "mod.rs" {
                    file_name(parent(target))
                } else {
                    stem(name)
                };
                (stem != item.name).then(|| (*line, item.name.clone(), target.clone()))
            })
        })
}

/// The findings for the files of one feature named `feature` (the last segment of its ID):
/// `files` lists every file of the feature, relative to its directory, with its text when it is
/// a Rust source that was read; `boundaries` its FFI boundaries; `roots` its Rust roots.
/// `(file, line, message)` in file order, one per file.
pub fn findings(
    files: &[(String, Option<String>)],
    feature: &str,
    boundaries: &[String],
    roots: &[String],
) -> Vec<(String, usize, String)> {
    let all: BTreeSet<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
    let exists = |file: &str, dir: &str| {
        all.contains(file) || {
            let prefix = format!("{dir}/");
            all.range(prefix.as_str()..)
                .next()
                .is_some_and(|path| path.starts_with(&prefix))
        }
    };
    let sources: Vec<(String, String)> = files
        .iter()
        .filter(|(path, _)| path.ends_with(".rs") && !path.starts_with("patches/"))
        .filter_map(|(path, text)| Some((path.clone(), text.clone()?)))
        .collect();
    let test = test_files(&sources, roots);
    let mut result = Vec::new();
    for (path, text) in files {
        if path.starts_with("patches/") || is_generated_binding(path) {
            continue;
        }
        let rust = path.ends_with(".rs");
        let boundary = boundaries
            .iter()
            .find(|dir| path.starts_with(&format!("{dir}/")));
        if !rust && boundary.is_none() {
            continue;
        }
        let dir = parent(path);
        let name = file_name(path);
        let stem = stem(name);
        let found = (|| {
            if rust && name == "mod.rs" && !MOD_RS_DIRS.contains(&file_name(dir)) {
                return Some((
                    1,
                    "name the module file `<dir>.rs` next to `<dir>/`; only `ffi/` and `common/` \
                     use mod.rs"
                        .to_string(),
                ));
            }
            if let Some((line, module, target)) = text
                .as_deref()
                .filter(|_| rust)
                .and_then(|text| rename(text, test.contains(path)))
            {
                return Some((
                    line,
                    format!(
                        "#[path] reads module `{module}` from `{target}`; give the module its \
                         file's name"
                    ),
                ));
            }
            if !TEMPLATE.contains(&stem)
                && (stem == feature || stem.starts_with(&format!("{feature}_")))
            {
                return Some((1, "drop the feature name from the file name".to_string()));
            }
            if rust {
                let topic = stem
                    .match_indices('_')
                    .map(|(at, _)| at)
                    .rev()
                    .filter(|&at| at > 0 && at + 1 < stem.len())
                    .find(|&at| {
                        let topic = join(dir, &stem[..at]);
                        exists(&format!("{topic}.rs"), &topic)
                    });
                if let Some(at) = topic {
                    return Some((
                        1,
                        format!(
                            "move it to `{}/{}.rs`: parts of a topic go in the topic's directory",
                            &stem[..at],
                            &stem[at + 1..]
                        ),
                    ));
                }
            }
            let boundary = boundary?;
            let below = &path[boundary.len() + 1..];
            if FIXED.contains(&below) {
                return None;
            }
            let topic_stem = stem_path(below);
            let topic = join(parent(boundary), topic_stem);
            if exists(&format!("{topic}.rs"), &topic) {
                return None;
            }
            let last = file_name(topic_stem);
            let message = if below == "layouts.rs" {
                "use ffi/layout.rs".to_string()
            } else if KINDS.contains(&last) {
                format!(
                    "`{below}` is named by kind; split the boundary by topic: `ffi/<topic>.rs` \
                     holds the unsafe part of `<topic>.rs`"
                )
            } else if rust {
                format!(
                    "no topic `{topic_stem}.rs` next to the boundary; name the file after the \
                     topic it serves"
                )
            } else if path.ends_with(".c") || path.ends_with(".h") {
                "C in a boundary is bindings.h, kernel.c, kernel.h or named after a topic"
                    .to_string()
            } else {
                return None;
            };
            Some((1, message))
        })();
        if let Some((line, message)) = found {
            result.push((path.clone(), line, message));
        }
    }
    result
}

/// `path` without the extension of its file name.
fn stem_path(path: &str) -> &str {
    let name = file_name(path);
    match name.rsplit_once('.') {
        Some((stem, _)) => &path[..path.len() - name.len() + stem.len()],
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The findings for feature `name` with `files` (text for each `.rs`), `boundaries` and the
    /// root `main.rs`, as `file:line: message`.
    fn found_in(name: &str, boundaries: &[&str], files: &[(&str, &str)]) -> Vec<String> {
        let boundaries: Vec<String> = boundaries.iter().map(|b| b.to_string()).collect();
        // lunar lists a unit's files in path order.
        let mut files: Vec<(String, Option<String>)> = files
            .iter()
            .map(|(path, text)| {
                let text = path.ends_with(".rs").then(|| text.to_string());
                (path.to_string(), text)
            })
            .collect();
        files.sort();
        findings(&files, name, &boundaries, &["main.rs".to_string()])
            .into_iter()
            .map(|(file, line, message)| format!("{file}:{line}: {message}"))
            .collect()
    }

    fn found(files: &[(&str, &str)]) -> Vec<String> {
        found_in("feat", &["ffi"], files)
    }

    #[test]
    fn mod_rs_only_in_ffi_and_common() {
        assert_eq!(
            found(&[
                ("common/mod.rs", ""),
                ("engine/mod.rs", ""),
                ("ffi/mod.rs", ""),
                ("main.rs", "mod engine;\n"),
                ("mod.rs", ""),
                ("x/common/mod.rs", ""),
            ]),
            [
                "engine/mod.rs:1: name the module file `<dir>.rs` next to `<dir>/`; only `ffi/` \
                 and `common/` use mod.rs",
                "mod.rs:1: name the module file `<dir>.rs` next to `<dir>/`; only `ffi/` and \
                 `common/` use mod.rs",
            ]
        );
    }

    #[test]
    fn a_path_that_renames_is_reported_at_its_line() {
        assert_eq!(
            found(&[
                (
                    "main.rs",
                    "mod a;\n#[path = \"debugfs_output.rs\"]\nmod output;\n"
                ),
                ("a.rs", ""),
                ("debugfs_output.rs", ""),
            ]),
            [
                "main.rs:2: #[path] reads module `output` from `debugfs_output.rs`; give the \
                 module its file's name"
            ]
        );
        assert_eq!(
            found(&[(
                "main.rs",
                "#[cfg_attr(CONFIG_X, path = \"x/y.rs\")]\npub(crate) mod z;\n"
            )]),
            ["main.rs:1: #[path] reads module `z` from `x/y.rs`; give the module its file's name"]
        );
    }

    #[test]
    fn a_path_that_keeps_the_name_is_not_a_rename() {
        let text = "#[path = \"../common/mod.rs\"]\nmod common;\n\
                    #[path = \"engine/stats.rs\"]\nmod stats;\n#[path = \"x/mod.rs\"]\nmod x;\n";
        let none = found(&[("main.rs", text)]);
        assert!(none.is_empty(), "{none:?}");
    }

    #[test]
    fn a_test_only_path_is_not_read() {
        let text = "#[cfg(test)]\n#[path = \"engine/stats.rs\"]\nmod numbers;\n\
                    #[cfg(all(test, CONFIG_X))]\n#[path = \"a.rs\"]\nmod b;\n\
                    #[cfg(test)]\nmod tests {\n    #[path = \"c.rs\"]\n    mod d;\n}\n";
        let none = found(&[("main.rs", text)]);
        assert!(none.is_empty(), "{none:?}");
        assert_eq!(
            found(&[(
                "main.rs",
                "#[cfg(any(test, CONFIG_X))]\n#[path = \"a.rs\"]\nmod b;\n"
            )]),
            ["main.rs:2: #[path] reads module `b` from `a.rs`; give the module its file's name"]
        );
    }

    #[test]
    fn a_path_in_a_test_only_file_is_not_read() {
        let files = [
            ("main.rs", "#[cfg(test)]\nmod tests;\n"),
            ("tests.rs", "mod helpers;\n#[path = \"x.rs\"]\nmod y;\n"),
            ("tests/helpers.rs", "#[path = \"../z.rs\"]\nmod w;\n"),
        ];
        assert!(found(&files).is_empty());
        let roots = vec!["main.rs".to_string()];
        let sources: Vec<(String, String)> = files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect();
        assert_eq!(
            test_files(&sources, &roots),
            [
                "tests.rs",
                "tests/helpers.rs",
                "tests/helpers/mod.rs",
                "tests/mod.rs",
                "x.rs",
                "z.rs",
            ]
            .map(str::to_string)
            .into()
        );
    }

    #[test]
    fn a_file_named_after_the_feature() {
        assert_eq!(
            found_in(
                "walt",
                &["ffi"],
                &[
                    ("main.rs", ""),
                    ("walt.rs", ""),
                    ("walt_cycles.rs", ""),
                    ("waltz.rs", ""),
                    ("ffi/walt_avg.h", ""),
                    ("walt_other.c", ""),
                ]
            ),
            [
                "ffi/walt_avg.h:1: drop the feature name from the file name",
                "walt.rs:1: drop the feature name from the file name",
                "walt_cycles.rs:1: drop the feature name from the file name",
            ]
        );
        assert!(found_in("main", &[], &[("main.rs", "")]).is_empty());
        assert!(found_in(
            "trace",
            &["ffi"],
            &[
                ("main.rs", ""),
                ("trace.rs", ""),
                ("ffi/mod.rs", ""),
                ("ffi/trace.rs", ""),
            ]
        )
        .is_empty());
        assert!(found_in("kernel", &["ffi"], &[("ffi/kernel.c", "")]).is_empty());
    }

    #[test]
    fn a_part_of_a_topic_beside_the_topic() {
        assert_eq!(
            found(&[
                ("main.rs", ""),
                ("smart_cache.rs", ""),
                ("smart_cache_input.rs", ""),
                ("xswapd_files.rs", ""),
                ("xswapd/run.rs", ""),
                ("group_output.rs", ""),
                ("a/b_c.rs", ""),
                ("a/b.rs", ""),
                ("_lead.rs", ""),
                ("lead_.rs", ""),
                ("lead.rs", ""),
            ]),
            [
                "a/b_c.rs:1: move it to `b/c.rs`: parts of a topic go in the topic's directory",
                "smart_cache_input.rs:1: move it to `smart_cache/input.rs`: parts of a topic go \
                 in the topic's directory",
                "xswapd_files.rs:1: move it to `xswapd/files.rs`: parts of a topic go in the \
                 topic's directory",
            ]
        );
    }

    #[test]
    fn the_longest_topic_prefix_wins() {
        assert_eq!(
            found(&[("a.rs", ""), ("a_b.rs", ""), ("a_b_c.rs", "")]),
            [
                "a_b.rs:1: move it to `a/b.rs`: parts of a topic go in the topic's directory",
                "a_b_c.rs:1: move it to `a_b/c.rs`: parts of a topic go in the topic's directory",
            ]
        );
    }

    #[test]
    fn boundary_files_mirror_topics() {
        let none = found(&[
            ("ffi/mod.rs", ""),
            ("ffi/layout.rs", ""),
            ("ffi/bindings.h", ""),
            ("ffi/kernel.c", ""),
            ("ffi/kernel.h", ""),
            ("ffi/policy.rs", ""),
            ("ffi/governor.rs", ""),
            ("ffi/governor/env.rs", ""),
            ("ffi/state.h", ""),
            ("ffi/notes.txt", ""),
            ("governor.rs", ""),
            ("governor/env.rs", ""),
            ("policy/x.rs", ""),
            ("state.rs", ""),
        ]);
        assert!(none.is_empty(), "{none:?}");
    }

    #[test]
    fn boundary_files_without_a_topic() {
        assert_eq!(
            found(&[
                ("ffi/mod.rs", ""),
                ("ffi/layouts.rs", ""),
                ("ffi/hooks.rs", ""),
                ("ffi/sysctl/helpers.rs", ""),
                ("ffi/sysctl/handlers.rs", ""),
                ("ffi/native.c", ""),
                ("ffi/calls.h", ""),
                ("ffi/orphan.rs", ""),
                ("ffi/orphan.h", ""),
                ("sysctl.rs", ""),
            ]),
            [
                "ffi/calls.h:1: `calls.h` is named by kind; split the boundary by topic: \
                 `ffi/<topic>.rs` holds the unsafe part of `<topic>.rs`",
                "ffi/hooks.rs:1: `hooks.rs` is named by kind; split the boundary by topic: \
                 `ffi/<topic>.rs` holds the unsafe part of `<topic>.rs`",
                "ffi/layouts.rs:1: use ffi/layout.rs",
                "ffi/native.c:1: `native.c` is named by kind; split the boundary by topic: \
                 `ffi/<topic>.rs` holds the unsafe part of `<topic>.rs`",
                "ffi/orphan.h:1: C in a boundary is bindings.h, kernel.c, kernel.h or named after \
                 a topic",
                "ffi/orphan.rs:1: no topic `orphan.rs` next to the boundary; name the file after \
                 the topic it serves",
                "ffi/sysctl/handlers.rs:1: no topic `sysctl/handlers.rs` next to the boundary; \
                 name the file after the topic it serves",
                "ffi/sysctl/helpers.rs:1: `sysctl/helpers.rs` is named by kind; split the \
                 boundary by topic: `ffi/<topic>.rs` holds the unsafe part of `<topic>.rs`",
            ]
        );
    }

    #[test]
    fn a_nested_boundary_mirrors_its_parent() {
        assert_eq!(
            found_in(
                "millet",
                &["core/ffi", "common/ffi"],
                &[
                    ("core/ffi/mod.rs", ""),
                    ("core/ffi/pkg.rs", ""),
                    ("core/ffi/sig.rs", ""),
                    ("core/pkg.rs", ""),
                    ("core/main.rs", ""),
                    ("common/mod.rs", ""),
                    ("common/ffi/mod.rs", ""),
                    ("common/ffi/abi.rs", ""),
                    ("sig.rs", ""),
                    ("ffi/other.c", ""),
                ]
            ),
            [
                "common/ffi/abi.rs:1: no topic `abi.rs` next to the boundary; name the file \
                 after the topic it serves",
                "core/ffi/sig.rs:1: no topic `sig.rs` next to the boundary; name the file after \
                 the topic it serves",
            ]
        );
    }

    #[test]
    fn one_finding_per_file_for_the_first_rule() {
        assert_eq!(
            found_in(
                "walt",
                &["ffi"],
                &[
                    ("ffi/mod.rs", ""),
                    ("ffi/walt_hooks.rs", ""),
                    ("walt/mod.rs", "#[path = \"x.rs\"]\nmod y;\n"),
                ]
            ),
            [
                "ffi/walt_hooks.rs:1: drop the feature name from the file name",
                "walt/mod.rs:1: name the module file `<dir>.rs` next to `<dir>/`; only `ffi/` \
                 and `common/` use mod.rs",
            ]
        );
    }

    #[test]
    fn patches_generated_bindings_and_other_c_files_are_not_read() {
        let none = found_in(
            "walt",
            &["ffi"],
            &[
                ("patches/mod.rs", ""),
                ("patches/walt.rs", ""),
                ("ffi/ffi_bindings.rs", ""),
                ("ffi/ffi_bindings_generated.rs", ""),
                ("walt.c", ""),
                ("include/walt_x.h", ""),
            ],
        );
        assert!(none.is_empty(), "{none:?}");
    }
}
