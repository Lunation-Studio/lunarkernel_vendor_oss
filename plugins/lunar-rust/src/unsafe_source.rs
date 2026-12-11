// SPDX-License-Identifier: GPL-2.0

//! The facts and findings of the `unsafe` gate: the unsafe sites and the unsafe blocks and impls
//! without a `// SAFETY:` comment of each Rust source, read before macro expansion, and the
//! source rules that keep every source the compiler reads among the counted ones (`include!`
//! and `#[path]` targets, trace declarations). lunar judges the counts against the budgets.

use std::collections::BTreeSet;
use std::path::{
    Component,
    Path,
    PathBuf, //
};

use crate::error::{
    Context,
    Result, //
};
use crate::lexer::Token;
use crate::lexer::{
    path_literal,
    token_spans,
    tokens, //
};

/// The name of an FFI boundary directory.
pub const FFI_NAME: &str = "ffi";
/// The staged file, in the boundary of the `[rust.bindgen]` header, that includes the bindgen
/// output.
pub const FFI_BINDINGS: &str = "ffi_bindings.rs";
/// The bindgen output of `[rust.bindgen]`, in the same boundary.
pub const FFI_BINDINGS_OUTPUT: &str = "ffi_bindings_generated.rs";
/// The file name of every Rust root: `main.rs` at the feature root in a feature with one
/// object, `<module>/main.rs` in a feature with several.
pub const RUST_ROOT: &str = "main.rs";
/// The Rust module that the module directories of a feature with several Rust objects share.
pub const COMMON_ROOT: &str = "common/mod.rs";

/// Whether `path` (relative to the feature) is a generated binding file in a directory named
/// [`FFI_NAME`], which no source scan reads.
pub fn is_generated_binding(path: &str) -> bool {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    dir.rsplit('/').next() == Some(FFI_NAME) && matches!(file, FFI_BINDINGS | FFI_BINDINGS_OUTPUT)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SourceCount {
    pub count: usize,
    pub sites: Vec<String>,
}

/// The unsafe sites of a source: each `unsafe` and each lint escape attribute
/// (`no_mangle`, `export_name`, `link_section`, `allow(unsafe_code)`, `expect(unsafe_code)`),
/// with its line.
pub fn unsafe_sites(source: &str) -> Vec<(usize, String)> {
    let tokens = tokens(source);
    let mut result = Vec::new();
    for (i, (token, line)) in tokens.iter().enumerate() {
        let is_unsafe = token == "unsafe";
        let is_attribute = matches!(token.as_str(), "no_mangle" | "export_name" | "link_section");
        let is_allow = matches!(token.as_str(), "allow" | "expect")
            && tokens.get(i + 1).is_some_and(|t| t.0 == "(")
            && tokens[i + 2..]
                .iter()
                .take_while(|t| t.0 != ")")
                .any(|t| t.0 == "unsafe_code");
        if is_unsafe || is_attribute || is_allow {
            result.push((*line, token.clone()));
        }
    }
    result
}

/// [`unsafe_sites`] as a count and `<line>: <token>` strings.
#[cfg(test)]
pub fn count_source(source: &str) -> SourceCount {
    let sites = unsafe_sites(source);
    SourceCount {
        count: sites.len(),
        sites: sites
            .into_iter()
            .map(|(line, token)| format!("{line}: {token}"))
            .collect(),
    }
}

/// Whether `tokens[at]` lies inside a `macro_rules!` matcher: an enclosing group that is an arm
/// of a `macro_rules! name { … }` body (its parent group follows `macro_rules ! name`) and whose
/// closing delimiter is directly followed by `=>`. Matchers only describe input syntax, while a
/// transcriber's `unsafe { $crate::f() }` expands to a real block; match guards are not arms.
fn in_macro_matcher(tokens: &[Token], at: usize) -> bool {
    let mut openers = Vec::new();
    let mut depth = 0usize;
    for open in (0..at).rev() {
        match tokens[open].0.as_str() {
            "}" | ")" | "]" => depth += 1,
            "{" | "(" | "[" if depth > 0 => depth -= 1,
            "{" | "(" | "[" => openers.push(open),
            _ => {}
        }
    }
    openers.windows(2).any(|pair| {
        let (group, body) = (pair[0], pair[1]);
        let mut inner = 0usize;
        let close = tokens[group..].iter().position(|(token, _)| {
            match token.as_str() {
                "{" | "(" | "[" => inner += 1,
                "}" | ")" | "]" => inner -= 1,
                _ => {}
            }
            inner == 0
        });
        let arrow = close.is_some_and(|close| {
            tokens.get(group + close + 1).is_some_and(|t| t.0 == "=")
                && tokens.get(group + close + 2).is_some_and(|t| t.0 == ">")
        });
        arrow && body >= 3 && tokens[body - 3].0 == "macro_rules" && tokens[body - 2].0 == "!"
    })
}

/// Count unsafe blocks and impls without an adjacent SAFETY line comment.
pub fn count_undocumented(source: &str) -> SourceCount {
    let tokens = tokens(source);
    let lines: Vec<_> = source.lines().collect();
    let mut result = SourceCount::default();
    for (i, (token, line)) in tokens.iter().enumerate() {
        // `r#unsafe` is a raw identifier, not the keyword.
        let raw_identifier = i >= 2
            && tokens[i - 1].0 == "#"
            && tokens[i - 2].0 == "r"
            && tokens[i - 2].1 == *line
            && lines[line - 1].contains("r#unsafe");
        if token != "unsafe" || raw_identifier {
            continue;
        }
        let is_block = tokens.get(i + 1).is_some_and(|t| t.0 == "{");
        let is_impl = tokens.get(i + 1).is_some_and(|t| t.0 == "impl");
        if (!is_block && !is_impl) || in_macro_matcher(&tokens, i) {
            continue;
        }
        let documented = lines[..line - 1]
            .iter()
            .rev()
            .map(|line| line.trim())
            // Only a line holding nothing but one attribute may sit between; code after an
            // attribute on the same line is a separate item that needs its own comment.
            .take_while(|line| {
                line.starts_with("//") || (line.starts_with("#[") && line.ends_with(']'))
            })
            .any(|line| line.starts_with("//") && line.contains("SAFETY:"));
        if !documented {
            result.count += 1;
            result.sites.push(line.to_string());
        }
    }
    result
}

/// The files of a feature as lunar lists them, relative to the feature directory: lunar copies
/// no links, so a lexical path names a file of the feature exactly when the path the compiler
/// would read is one.
#[derive(Debug, Default)]
pub struct Files {
    /// Every regular file.
    all: BTreeSet<PathBuf>,
    /// The Rust sources (`.rs`), which the scan counts.
    scanned: BTreeSet<PathBuf>,
    /// Every directory that holds one of `all`, the feature directory excluded.
    dirs: BTreeSet<PathBuf>,
}

impl Files {
    pub fn new<'a>(
        all: impl IntoIterator<Item = &'a str>,
        scanned: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let all: BTreeSet<PathBuf> = all.into_iter().map(PathBuf::from).collect();
        let dirs = all
            .iter()
            .flat_map(|path| path.ancestors().skip(1))
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .collect();
        Self {
            all,
            scanned: scanned.into_iter().map(PathBuf::from).collect(),
            dirs,
        }
    }

    /// Whether `path`, below or above the feature directory `dir`, is a directory.
    fn is_dir(&self, dir: &Path, path: &Path) -> bool {
        dir.starts_with(path)
            || path
                .strip_prefix(dir)
                .is_ok_and(|relative| self.dirs.contains(relative))
    }

    /// The scanned file, relative to the feature directory `dir`, that the absolute `path`
    /// resolves to as the file system would resolve it: every directory on the way exists and
    /// `..` goes up from it. A directory outside the feature that is not one of its ancestors
    /// counts as missing.
    fn resolve(&self, dir: &Path, path: &Path) -> Option<PathBuf> {
        let parts: Vec<Component> = path.components().collect();
        let mut at = PathBuf::new();
        for (index, part) in parts.iter().enumerate() {
            match part {
                Component::Prefix(_) => return None,
                Component::RootDir => at.push(part),
                Component::CurDir => {}
                Component::ParentDir => {
                    at.pop();
                }
                Component::Normal(name) => {
                    at.push(name);
                    if index + 1 < parts.len() && !self.is_dir(dir, &at) {
                        return None;
                    }
                }
            }
        }
        let relative = at.strip_prefix(dir).ok()?;
        self.scanned
            .contains(relative)
            .then(|| relative.to_path_buf())
    }
}

/// The Rust FFI boundaries of a feature, as lunar works them out.
#[derive(Debug, Clone, Default)]
pub struct Boundaries {
    /// Its `ffi/` directories that hold a `mod.rs`, relative to the feature directory.
    pub dirs: Vec<String>,
    /// With `rust.bindgen`, the boundary whose `mod.rs` and other files may include the
    /// generated `ffi_bindings.rs`.
    pub bindgen: Option<String>,
}

impl Boundaries {
    /// Whether the feature has an FFI boundary.
    pub fn ffi(&self) -> bool {
        !self.dirs.is_empty()
    }
}

fn check_target(
    literal: &str,
    input: &str,
    path: &Path,
    line: usize,
    dir: &Path,
    files: &Files,
    local_path_only: bool,
) -> Result<()> {
    let target =
        path_literal(literal).with_context(|| format!("{}:{line}: {input}", path.display()))?;
    let target = Path::new(&target);
    let local = target
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    // A module root `<module>/main.rs` of a feature with several Rust objects
    // reaches the shared `common/` one level up, written as `../common/mod.rs`
    // or `../common/ffi/<path>`; the root `ffi/` is no module's to share. One
    // leading `..` and nothing else keeps the file rustc reads inside the
    // feature even when an inline module makes rustc start from a deeper
    // directory.
    let shared = {
        let mut parts = target.components();
        let up = parts.next() == Some(Component::ParentDir);
        let rest: PathBuf = parts.collect();
        let normal = rest
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        let common_ffi = Path::new(COMMON_ROOT).with_file_name(FFI_NAME);
        let shared_dir =
            rest == Path::new(COMMON_ROOT) || (rest.starts_with(&common_ffi) && rest != common_ffi);
        up && normal
            && shared_dir
            && path.parent().and_then(Path::parent) == Some(dir)
            && path.file_name().is_some_and(|name| name == RUST_ROOT)
    };
    let parent = path.parent().context("source has no parent")?;
    let target = parent.join(target);
    let valid = (!local_path_only || local || shared)
        && target.extension().is_some_and(|ext| ext == "rs")
        && files.resolve(dir, &target).is_some();
    if !valid {
        bail!(
            "{}:{line}: {input} target {} must be a scanned .rs file inside the feature",
            path.display(),
            target.display()
        );
    }
    Ok(())
}

/// `include!(concat!(env!("OBJTREE"), "<path>"))`: bindgen output generated in the kernel build
/// tree, which only the provider of the Rust runtime includes and no source scan can see.
fn is_generated_include(tokens: &[Token], bang: usize) -> bool {
    let rest: Vec<&str> = tokens[bang + 1..]
        .iter()
        .take(14)
        .map(|t| t.0.as_str())
        .collect();
    let head = [
        "(",
        "concat",
        "!",
        "(",
        "env",
        "!",
        "(",
        "\"OBJTREE\"",
        ")",
        ",",
    ];
    // Only the build tree's generated `rust/lunar/*_generated.rs` files, never a path escape.
    let target = rest.get(10).copied().unwrap_or_default();
    rest.len() >= 13
        && rest[..10] == head
        && target.starts_with("\"/rust/lunar/")
        && target.ends_with("_generated.rs\"")
        && !target.contains("..")
        && !target.contains('\\')
        && (rest[11..13] == [")", ")"] || rest[11..14] == [",", ")", ")"])
}

/// The index of the closing delimiter when `tokens[at]` starts an include of the bindgen
/// output: `include`, `!`, a delimiter, the literal `"ffi_bindings.rs"`, an optional `,`
/// and the closing delimiter. The checker admits this spelling and the bindgen derivation
/// finds it ([`bindings_includes`]), so that both read the same include.
fn bindings_include_end(tokens: &[Token], at: usize) -> Option<usize> {
    let text = |i: usize| tokens.get(i).map_or("", |t| t.0.as_str());
    let close = match text(at + 2) {
        "(" => ")",
        "[" => "]",
        "{" => "}",
        _ => return None,
    };
    let end = at + 4 + usize::from(text(at + 4) == ",");
    (text(at) == "include"
        && text(at + 1) == "!"
        && text(at + 3) == format!("\"{FFI_BINDINGS}\"")
        && text(end) == close)
        .then_some(end)
}

/// The byte ranges of `source`, from `include` to the closing delimiter, of its includes of
/// the bindgen output ([`bindings_include_end`]); comments and literals hold none.
pub fn bindings_includes(source: &str) -> Vec<std::ops::Range<usize>> {
    let spans = token_spans(source);
    let tokens: Vec<Token> = spans
        .iter()
        .map(|(span, line)| (source[span.clone()].to_string(), *line))
        .collect();
    (0..tokens.len())
        .filter_map(|at| {
            bindings_include_end(&tokens, at).map(|end| spans[at].0.start..spans[end].0.end)
        })
        .collect()
}

/// The source rules of one source: its `include!` and `#[path]` targets are scanned `.rs` files
/// of the feature. `generated` admits [`is_generated_include`] targets; only the provider of the
/// Rust runtime passes it.
fn check_inputs(
    source: &str,
    path: &Path,
    dir: &Path,
    files: &Files,
    generated: bool,
    found: &Boundaries,
) -> Result<()> {
    let tokens = tokens(source);
    let mut attribute_depth = None;
    for (i, (token, line)) in tokens.iter().enumerate() {
        if token == "include" {
            // Reject imports/aliases and paths other than the builtin spellings.
            let mut start = i;
            while start >= 2 && tokens[start - 2].0 == ":" && tokens[start - 1].0 == ":" {
                start -= 2;
                if start > 0
                    && tokens[start - 1]
                        .0
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_')
                    && !matches!(
                        tokens[start - 1].0.as_str(),
                        "return" | "break" | "yield" | "in"
                    )
                {
                    start -= 1;
                } else {
                    break;
                }
            }
            let name: String = tokens[start..=i].iter().map(|t| t.0.as_str()).collect();
            if !matches!(
                name.as_str(),
                "include" | "core::include" | "std::include" | "::core::include" | "::std::include"
            ) || !tokens.get(i + 1).is_some_and(|t| t.0 == "!")
            {
                bail!(
                    "{}:{line}: include must be a direct include!, core::include! or std::include! call; aliases are not supported",
                    path.display()
                );
            }
            if generated && is_generated_include(&tokens, i + 1) {
                continue;
            }
            let close = match tokens.get(i + 2).map(|t| t.0.as_str()) {
                Some("(") => ")",
                Some("[") => "]",
                Some("{") => "}",
                _ => bail!("{}:{line}: include! is missing a delimiter", path.display()),
            };
            let end = i + 4 + usize::from(tokens.get(i + 4).is_some_and(|t| t.0 == ","));
            if !tokens.get(end).is_some_and(|t| t.0 == close) {
                bail!(
                    "{}:{line}: include! must use a single Rust string literal",
                    path.display()
                );
            }
            let literal = &tokens.get(i + 3).context("missing include! target")?.0;
            let missing_output = found.bindgen.as_ref().is_some_and(|bindings| {
                path.parent() == Some(dir.join(bindings).as_path())
                    && bindings_include_end(&tokens, i).is_some()
                    && !files.all.contains(&Path::new(bindings).join(FFI_BINDINGS))
            });
            if missing_output {
                continue;
            }
            check_target(literal, "include!", path, *line, dir, files, false)?;
        }
        let opener = i + 1 + usize::from(tokens.get(i + 1).is_some_and(|t| t.0 == "!"));
        if token == "#" && tokens.get(opener).is_some_and(|t| t.0 == "[") {
            attribute_depth.get_or_insert(0usize);
        }
        if let Some(depth) = attribute_depth.as_mut() {
            match token.as_str() {
                "[" => *depth += 1,
                "]" if *depth == 1 => attribute_depth = None,
                "]" => *depth -= 1,
                "path" if tokens.get(i + 1).is_some_and(|t| t.0 == "=") => {
                    let literal = &tokens.get(i + 2).context("missing #[path] target")?.0;
                    // Inline modules can change the starting directory of #[path].
                    check_target(literal, "#[path]", path, *line, dir, files, found.ffi())?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The unsafe sites of one source.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FileSites {
    pub path: String,
    /// Each site's line and token.
    pub sites: Vec<(usize, String)>,
    /// The lines of the unsafe blocks and impls without an adjacent `// SAFETY:` comment.
    pub undocumented: Vec<usize>,
}

/// What the `unsafe` gate found in one feature.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// `E-RUST` findings: the source (relative to the feature) and the message.
    pub findings: Vec<(String, String)>,
    /// Every source in order, unless the scan stopped.
    pub files: Vec<FileSites>,
    /// The source at which a source rule stopped the scan.
    pub stopped: Option<String>,
}

/// Scans the Rust sources `sources` (relative to the feature, with their text) of the feature
/// that lunar resolved to `dir`, whose files are `files`. A source of a feature other than the
/// runtime provider (`generated`) has its trace declarations checked first; the first source
/// that breaks a source rule stops the scan, as the counts are no longer the feature's.
pub fn scan(
    sources: &[(&str, &str)],
    dir: &Path,
    files: &Files,
    generated: bool,
    found: &Boundaries,
) -> Scan {
    let mut scan = Scan::default();
    for (relative, source) in sources {
        let trace = match generated {
            true => Ok(()),
            false => crate::trace::check_source(source),
        };
        if let Err(err) = trace {
            scan.findings
                .push((relative.to_string(), format!("{err:#}")));
        }
        let path = dir.join(relative);
        if let Err(err) = check_inputs(source, &path, dir, files, generated, found) {
            scan.findings
                .push((relative.to_string(), format!("{err:#}")));
            scan.stopped = Some(relative.to_string());
            scan.files.clear();
            return scan;
        }
        let undocumented = count_undocumented(source);
        scan.files.push(FileSites {
            path: relative.to_string(),
            sites: unsafe_sites(source),
            undocumented: undocumented
                .sites
                .iter()
                .filter_map(|line| line.parse().ok())
                .collect(),
        });
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    const FFI_ROOT: &str = "ffi/mod.rs";
    /// The feature directory as lunar resolved it; the scan only joins paths to it.
    const DIR: &str = "/work/vendor/test/x";

    /// Scans the feature with the files `files` (path, text; the `.rs` files are scanned) and
    /// the FFI boundaries `dirs` with `bindgen`, as `generated` (the runtime provider) or not.
    fn scan_with(
        files: &[(&str, &str)],
        dirs: &[&str],
        bindgen: Option<&str>,
        generated: bool,
    ) -> Scan {
        let mut files = files.to_vec();
        files.sort_by(|a, b| Path::new(a.0).cmp(Path::new(b.0)));
        let sources: Vec<(&str, &str)> = files
            .iter()
            .copied()
            .filter(|(path, _)| path.ends_with(".rs"))
            .collect();
        let listed = Files::new(
            files.iter().map(|(path, _)| *path),
            sources.iter().map(|(path, _)| *path),
        );
        let found = Boundaries {
            dirs: dirs.iter().map(|dir| dir.to_string()).collect(),
            bindgen: bindgen.map(str::to_string),
        };
        scan(&sources, Path::new(DIR), &listed, generated, &found)
    }

    /// The findings of a feature that is not the runtime provider, one `<file>: <message>` line
    /// each.
    fn found(files: &[(&str, &str)]) -> String {
        messages(&scan_with(files, &[], None, false))
    }

    fn found_ffi(files: &[(&str, &str)], dirs: &[&str], bindgen: Option<&str>) -> String {
        messages(&scan_with(files, dirs, bindgen, false))
    }

    fn messages(scan: &Scan) -> String {
        scan.findings
            .iter()
            .map(|(file, message)| format!("{file}: {message}\n"))
            .collect()
    }

    /// The count of every scanned file of a scan that did not stop.
    fn counts(scan: &Scan) -> Vec<(&str, usize)> {
        assert_eq!(scan.stopped, None, "{scan:?}");
        scan.files
            .iter()
            .map(|file| (file.path.as_str(), file.sites.len()))
            .collect()
    }

    const FFI_MAIN: (&str, &str) = ("main.rs", "#![deny(unsafe_code)]\nmod ffi;\n");

    #[test]
    fn feature_bindgen_only_allows_its_missing_output_in_ffi() {
        let input = "include!(\"ffi_bindings.rs\");";
        let error = found_ffi(&[FFI_MAIN, (FFI_ROOT, input)], &["ffi"], None);
        assert_eq!(
            error,
            "ffi/mod.rs: /work/vendor/test/x/ffi/mod.rs:1: include! target /work/vendor/test/x/ffi/ffi_bindings.rs must be a scanned .rs file inside the feature\n"
        );
        assert_eq!(
            found_ffi(&[FFI_MAIN, (FFI_ROOT, input)], &["ffi"], Some("ffi")),
            ""
        );
        for wrong in [
            "include!(\"other.rs\");",
            "include!(r\"ffi_bindings.rs\");",
            "#[path = \"ffi_bindings.rs\"] mod generated;",
        ] {
            let error = found_ffi(&[FFI_MAIN, (FFI_ROOT, wrong)], &["ffi"], Some("ffi"));
            assert!(error.starts_with("ffi/mod.rs: "), "{wrong}: {error}");
        }
        let main = ("main.rs", "include!(\"ffi/ffi_bindings.rs\");");
        let error = found_ffi(&[main, (FFI_ROOT, input)], &["ffi"], Some("ffi"));
        assert!(error.contains("main.rs:1: include!"), "{error}");
        // Output that the feature supplies is a scanned file; lunar reports it with the
        // boundaries.
        for output in ["ffi/ffi_bindings.rs", "ffi_bindings.rs"] {
            let files = [FFI_MAIN, (FFI_ROOT, input), (output, "fn supplied() {}")];
            assert!(!found_ffi(&files, &["ffi"], Some("ffi")).contains("ffi/mod.rs:"));
        }
        // A header in a module's boundary binds the output there, not in the root ffi/.
        let module = ("m/ffi/mod.rs", input);
        let error = found_ffi(
            &[FFI_MAIN, (FFI_ROOT, input), module],
            &["ffi", "m/ffi"],
            Some("m/ffi"),
        );
        assert!(error.contains("ffi/mod.rs:1: include!"), "{error}");
        let files = [FFI_MAIN, (FFI_ROOT, ""), module];
        assert_eq!(found_ffi(&files, &["ffi", "m/ffi"], Some("m/ffi")), "");
    }

    #[test]
    fn the_foundation_is_counted_per_file_like_every_feature() {
        let lib = (
            "lib.rs",
            "pub unsafe fn raw() {}\n// SAFETY: test fixture\nunsafe impl Sync for S {}\n",
        );
        let scan = scan_with(&[lib], &[], None, true);
        assert_eq!(scan.findings, []);
        assert_eq!(
            scan.files,
            [FileSites {
                path: "lib.rs".to_string(),
                sites: vec![(1, "unsafe".to_string()), (3, "unsafe".to_string())],
                undocumented: vec![],
            }]
        );
        let scan = scan_with(
            &[
                ("lib.rs", "fn safe() {}\n"),
                ("other.rs", "pub unsafe fn raw() {}\n"),
            ],
            &[],
            None,
            true,
        );
        assert_eq!(counts(&scan), [("lib.rs", 0), ("other.rs", 1)]);
    }

    #[test]
    fn undocumented_sites_always_fail() {
        let sample = ("sample.rs", "unsafe {}\nunsafe impl Sync for S {}\n");
        for generated in [false, true] {
            let scan = scan_with(&[sample], &[], None, generated);
            assert_eq!(scan.files[0].undocumented, [1, 2]);
        }
        let sample = (
            "sample.rs",
            "// SAFETY: justified\nunsafe {}\n// SAFETY: justified\nunsafe impl Sync for S {}\n",
        );
        assert_eq!(
            scan_with(&[sample], &[], None, false).files[0].undocumented,
            Vec::<usize>::new()
        );
    }

    #[test]
    fn only_the_foundation_includes_generated_bindings_and_keeps_the_include_boundary() {
        let hidden = ("hidden.inc", "unsafe {}\n");
        let lib = ("lib.rs", "include!(\"hidden.inc\");\n");
        let error = messages(&scan_with(&[hidden, lib], &[], None, true));
        assert!(
            error.starts_with("lib.rs: ") && error.contains("hidden.inc"),
            "{error}"
        );
        let generated =
            "include!(concat!(env!(\"OBJTREE\"), \"/rust/lunar/bindings_generated.rs\"));\n";
        assert_eq!(
            messages(&scan_with(&[("lib.rs", generated)], &[], None, true)),
            ""
        );
        for escape in [
            "/../hidden.inc",
            "/rust/lunar/../../x_generated.rs",
            "/rust/lunar/x.rs",
        ] {
            let source = generated.replace("/rust/lunar/bindings_generated.rs", escape);
            let error = messages(&scan_with(&[("lib.rs", &source)], &[], None, true));
            assert!(error.starts_with("lib.rs: "), "{escape}: {error}");
        }
        // Only the foundation may include build-tree output.
        let error = found(&[("lib.rs", generated)]);
        assert!(error.contains("single Rust string literal"), "{error}");
    }

    #[test]
    fn ffi_source_paths_cannot_escape_the_scan() {
        // The file next to the feature directory, `x.rs`, exists but is no file of the feature.
        for escape in [
            "include!(\"../../x.rs\");".to_string(),
            "#[path = \"../../x.rs\"] mod hidden;".to_string(),
            "mod nested { #[cfg_attr(all(), path = \"../../../x.rs\")] mod hidden; }".to_string(),
        ] {
            let error = found_ffi(&[FFI_MAIN, (FFI_ROOT, &escape)], &["ffi"], None);
            assert!(
                error.contains("must be a scanned .rs file inside the feature"),
                "{error}"
            );
        }
        let files = [
            FFI_MAIN,
            ("safe.rs", "fn counted() {}\n"),
            (FFI_ROOT, "include!(\"../safe.rs\");\n"),
        ];
        assert_eq!(found_ffi(&files, &["ffi"], None), "");
    }

    #[test]
    fn module_roots_reach_only_common_one_level_up() {
        let root = "first/main.rs";
        let fixed = [
            (FFI_ROOT, "#![allow(unsafe_code)]\n"),
            ("ffi/first.rs", "fn boundary() {}\n"),
            ("first/ffi/mod.rs", "fn own() {}\n"),
            (COMMON_ROOT, "pub(crate) mod ffi;\n"),
            ("common/ffi/mod.rs", "fn shared() {}\n"),
            ("common/ffi/abi.rs", "fn abi() {}\n"),
            ("other.rs", "fn other() {}\n"),
        ];
        let dirs = ["common/ffi", "ffi", "first/ffi"];
        let mut files = fixed.to_vec();
        files.push((
            root,
            "mod ffi;\n#[path = \"../common/mod.rs\"]\nmod common;\n#[path = \"../common/ffi/abi.rs\"]\nmod abi;\n",
        ));
        assert_eq!(found_ffi(&files, &dirs, None), "");
        // Only one leading `..` and plain names after it: an inline module makes rustc
        // resolve from a deeper directory, so a longer chain could reach outside. The root
        // ffi/ is no module's to share.
        for (file, source) in [
            (root, "#[path = \"../other.rs\"] mod other;"),
            (root, "#[path = \"../../x/common/ffi/abi.rs\"] mod abi;"),
            (root, "#[path = \"../ffi/first.rs\"] mod boundary;"),
            (root, "#[path = \"../ffi/mod.rs\"] mod ffi;"),
            (root, "#[path = \"../common/../ffi/mod.rs\"] mod ffi;"),
            (root, "#[path = \"./../common/mod.rs\"] mod common;"),
            (root, "#[path = \"../common/ffi\"] mod abi;"),
            (
                "first/helper.rs",
                "#[path = \"../common/mod.rs\"] mod common;",
            ),
            (FFI_ROOT, "#[path = \"../common/mod.rs\"] mod common;"),
        ] {
            let mut files: Vec<(&str, &str)> = fixed
                .iter()
                .copied()
                .filter(|(path, _)| *path != file)
                .collect();
            for (path, text) in [
                (root, "mod helper;\n"),
                ("first/helper.rs", "fn helper() {}\n"),
            ] {
                if path != file {
                    files.push((path, text));
                }
            }
            files.push((file, source));
            let error = found_ffi(&files, &dirs, None);
            assert!(
                error.contains("must be a scanned .rs file inside the feature"),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn include_aliases_fail_but_data_includes_comments_and_literals_pass() {
        let data = ("boundary.inc", "unsafe fn hidden() {}\n");
        let main = r##"// use core::include as embed; include
/* include /* include */ include */
const TEXT: &str = r#"include!("boundary.inc")"#;
const NAME: &str = "include";
const ALIAS: &str = "use core::include as embed;";
const DATA: &[u8] = include_bytes!("boundary.inc");
"##;
        assert_eq!(found(&[data, ("main.rs", main)]), "");
        for source in [
            "use core::include as embed; embed!(\"boundary.inc\");",
            "use std::{include as embed}; embed!(\"boundary.inc\");",
            "use ::core::include;",
            "custom::include!(\"boundary.inc\");",
            "custom::core::include!(\"boundary.inc\");",
            "::include!(\"boundary.inc\");",
        ] {
            let error = found(&[data, ("main.rs", source)]);
            assert!(
                error.starts_with("main.rs: ") && error.contains("include must be a direct"),
                "{error}"
            );
        }
    }

    #[test]
    fn includes_resolve_relative_to_the_source_and_count_each_file_once() {
        let registry = (
            "registry.rs",
            "// SAFETY: test fixture\nunsafe fn counted() { unsafe {} unsafe {} unsafe {} unsafe {} unsafe {} }",
        );
        let child = ("sub/child.rs", "include!(\"../registry.rs\");");
        for source in [
            "include!(\"registry.rs\"); include!(\"registry.rs\");",
            "core::include /* comment */ ! (\"registry.rs\",);",
            "std::include![r#\"registry.rs\"#];",
            "::core::include! { \"registry.rs\" }",
            "::std::include!(\"registry.rs\");",
            "fn f() { return ::core::include!(\"registry.rs\"); }",
            r#"include!("\x72egistry\u{2e}rs");"#,
            "macro_rules! embed { () => { include!(\"registry.rs\"); }; }",
        ] {
            let scan = scan_with(&[registry, child, ("main.rs", source)], &[], None, false);
            assert_eq!(scan.findings, [], "{source}");
            assert_eq!(
                counts(&scan),
                [("main.rs", 0), ("registry.rs", 6), ("sub/child.rs", 0)],
                "{source}"
            );
        }
    }

    #[test]
    fn include_targets_must_be_literal_scanned_rust_files_inside_the_feature() {
        let data = ("boundary.inc", "unsafe fn hidden() {}\n");
        for source in [
            "include!(\"boundary.inc\");",
            "core::include /* comment */ ! (\"boundary.inc\");",
            "include! { \"boundary.inc\" }",
            "include!(\"missing.rs\");",
            "include!(\"../outside.rs\");",
            r#"include!("\u{2e}\x2e/outside.rs");"#,
            "include!(concat!(\"boundary\", \".inc\"));",
            "include!(env!(\"RUST_SOURCE\"));",
            "include!(SOURCE);",
            "include!(b\"boundary.inc\");",
            "include!(\"boundary.inc\", \"extra\");",
            "macro_rules! embed { ($file:literal) => { include!($file); }; }",
        ] {
            let scan = scan_with(&[data, ("main.rs", source)], &[], None, false);
            assert_eq!(scan.stopped.as_deref(), Some("main.rs"), "{source}");
            assert_eq!(scan.files, []);
            let error = messages(&scan);
            assert!(
                error.starts_with("main.rs: ") && error.contains("include!"),
                "{error}"
            );
            assert!(
                error.contains("must be a scanned .rs file inside the feature")
                    || error.contains("must use a single Rust string literal")
                    || error.contains("source path must use a Rust string literal"),
                "{error}"
            );
        }
    }

    #[test]
    fn path_modules_must_be_scanned_rust_files_inside_the_feature() {
        let target = ("sub/target.rs", "fn safe() {}\n");
        let main = ("main.rs", "#[path = r#\"sub/target.rs\"#] mod target;\n");
        let scan = scan_with(&[target, main], &[], None, false);
        assert_eq!(scan.findings, []);
        assert_eq!(counts(&scan), [("main.rs", 0), ("sub/target.rs", 0)]);
        let data = ("boundary.inc", "unsafe fn hidden() {}\n");
        for source in [
            "#[path = \"boundary.inc\"] mod hidden;",
            "#[path = \"../outside.rs\"] mod hidden;",
            "#[cfg_attr(any(), path = \"../outside.rs\")] mod hidden;",
            "#[path = \"missing.rs\"] mod hidden;",
            "#[path = \"sub/../missing/../sub/target.rs\"] mod hidden;",
            "#[path = \"main.rs/../sub/target.rs\"] mod hidden;",
        ] {
            let error = found(&[target, data, ("main.rs", source)]);
            assert!(
                error.contains("must be a scanned .rs file inside the feature"),
                "{source}: {error}"
            );
        }
        // `..` goes up from a directory that exists, as the file system resolves it.
        let source = "#[path = \"sub/../sub/target.rs\"] mod target;";
        assert_eq!(found(&[target, ("main.rs", source)]), "");
        let source = "#[path = \"../x/sub/target.rs\"] mod target;";
        assert_eq!(found(&[target, ("main.rs", source)]), "");
    }

    #[test]
    fn trace_declarations_are_checked_outside_the_foundation_only() {
        let main = ("main.rs", "lunar::__trace_event! { tick; pid: (i32) }");
        let scan = scan_with(&[main], &[], None, false);
        assert_eq!(scan.stopped, None);
        assert_eq!(
            messages(&scan),
            "main.rs: line 1: __trace_event! is internal; declare events with #[trace_event]\n"
        );
        assert_eq!(scan_with(&[main], &[], None, true).findings, []);
    }

    #[test]
    fn the_scan_stops_at_the_first_source_that_breaks_a_rule() {
        let files = [
            (
                "a.rs",
                "lunar::__trace_event! { tick; pid: (i32) }\ninclude!(\"gone.rs\");",
            ),
            ("b.rs", "include!(\"gone.rs\");"),
        ];
        let scan = scan_with(&files, &[], None, false);
        assert_eq!(scan.stopped.as_deref(), Some("a.rs"));
        assert_eq!(scan.findings.len(), 2);
        assert_eq!(scan.findings[0].0, "a.rs");
        assert_eq!(
            scan.findings[1],
            (
                "a.rs".to_string(),
                "/work/vendor/test/x/a.rs:2: include! target /work/vendor/test/x/gone.rs must be a scanned .rs file inside the feature".to_string()
            )
        );
    }

    #[test]
    fn undocumented_sites_require_adjacent_safety_line_comments() {
        for (source, expected) in [
            ("// SAFETY: justified\nunsafe {}", 0),
            ("unsafe {}", 1),
            ("unsafe impl Sync for S {}", 1),
            ("// SAFETY: justified\nunsafe impl Sync for S {}", 0),
            ("// SAFETY: too far\n\nunsafe {}", 1),
            ("// SAFETY: justified\n#[cfg(test)]\nunsafe {}", 0),
            (
                "// SAFETY: justified\n  // more detail\n  #[cfg(test)]\n  unsafe {}",
                0,
            ),
            ("// SAFETY: too far\nlet x = 1;\nunsafe {}", 1),
            ("// SAFETY: too far\n#[cfg(\n    test\n)]\nunsafe {}", 1),
            ("#[doc = \"SAFETY: not a comment\"]\nunsafe {}", 1),
            ("/* SAFETY: not a line comment */\nunsafe {}", 1),
            ("unsafe {} // SAFETY: too late", 1),
            ("// SAFETY: unsafe {}", 0),
            ("// safety: wrong case\nunsafe {}", 1),
            (
                "const TEXT: &str = \"a\\\nb\";\n// SAFETY: justified\nunsafe {}",
                0,
            ),
        ] {
            assert_eq!(count_undocumented(source).count, expected, "{source}");
        }
        assert_eq!(
            count_undocumented("unsafe {}\n\nunsafe impl Sync for S {}\n").sites,
            ["1", "3"]
        );
        assert_eq!(
            count_undocumented("const TEXT: &str = \"a\\\nb\";\nunsafe {}").sites,
            ["3"]
        );
    }

    #[test]
    fn undocumented_ignores_macro_matchers_declarations_comments_and_literals() {
        let source = r####"macro_rules! wrap {
    (unsafe { $($body:tt)* }) => { unsafe { run(); } };
}
macro_rules! call {
    ($f:ident) => {
        // SAFETY: Documented transcriber block.
        unsafe { $f(task) }
    };
}
macro_rules! bare {
    ($f:ident) => { unsafe { $f(task) } };
}
macro_rules! krate {
    () => { unsafe { $crate::f() } };
    (unsafe { run() }) => {};
    (unsafe impl $t:ty) => {};
}
// SAFETY: Covers only the impl on the next line.
#[allow(dead_code)] unsafe impl Send for A {}
unsafe impl Sync for A {}
struct r#unsafe {}
const RAW_ID: r#unsafe = r#unsafe {};
fn guard() {
    match () {
        _ if (unsafe { predicate() }) => (),
        _ => m!(r # unsafe { run() }),
    }
}
unsafe fn raw() {}
unsafe extern "C" {}
unsafe trait Raw {}
// unsafe {}
/* unsafe /* unsafe {} */ impl Sync for S {} */
const TEXT: &str = "unsafe {}";
const RAW: &str = r###"unsafe impl Sync for S {}"###;
const BYTES: &[u8] = b"unsafe {}";
const C: &core::ffi::CStr = cr#"unsafe {}"#;
"####;
        assert_eq!(
            count_undocumented(source),
            SourceCount {
                count: 6,
                sites: ["2", "11", "14", "20", "25", "26"]
                    .map(String::from)
                    .to_vec(),
            }
        );
    }

    #[test]
    fn ignores_literals_nested_comments_and_lifetimes() {
        let source = r####"// unsafe {}
/* unsafe /* no_mangle */ impl */
const TEXT: &str = r###"unsafe { #[allow(unsafe_code)] }"###;
const BYTES: &[u8] = b"export_name";
fn borrowed<'a>(x: &'a str) -> &'a str { x }
"####;
        assert_eq!(count_source(source).count, 0);
    }

    #[test]
    fn counts_unsafe_and_lint_escape_attributes_without_whitespace_assumptions() {
        let source = "unsafe{} unsafe fn f() {} unsafe impl Sync for S {}\n#[allow /* x */ (unused, unsafe_code)] #[no_mangle] #[export_name=\"x\"] #[link_section=\"x\"]";
        assert_eq!(count_source(source).count, 7);
        assert_eq!(
            count_source("unsafe\nextern \"C\" {} #[expect(unsafe_code)]").count,
            2
        );
    }
}
