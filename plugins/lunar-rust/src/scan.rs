// SPDX-License-Identifier: GPL-2.0

//! One scan: the result of every gate of the context for every unit, from the copies of the
//! unit's files below the input directory.
//!
//! The result follows the context: one entry per unit in the context's order, in each one
//! entry per gate in the order of `gates`, and every kind of fact. The files of each fact and
//! the findings follow the unit's `files`, which lunar lists in path order, so the same input
//! gives the same result byte for byte.
//!
//! No message or chain of the result holds a control character other than a tab: a source
//! can put one in a message (an `include!` path with an escape), and lunar takes a finding
//! with one as malformed and a chain with one as a broken answer. Each such character is
//! written as its `\u{..}` escape. The source facts keep the text the readers give, a decoded
//! description with a line feed included: lunar compares those values as they are.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::kernel_imports::{
    self,
    Site, //
};
use crate::protocol::SCAN_SCHEMA_VERSION;
use crate::protocol::{
    FacadeTable,
    Fact,
    Failure,
    FailureKind,
    Finding,
    GateResult,
    MacroStyle,
    PathFile,
    PathSites,
    ScanContext,
    ScanFacts,
    ScanResult,
    ScanUnit,
    StyleViolation,
    UnitResult,
    UnsafeFile,
    UnsafeSite,
    UnsafeSites, //
};
use crate::unit::{
    self,
    Root,
    Source, //
};
use crate::unsafe_source::is_generated_binding;
use crate::unsafe_source::{
    self,
    Boundaries,
    Files, //
};
use crate::{
    abi,
    c_data,
    entry_names,
    exports,
    facade,
    file_layout,
    glue,
    hook_sites,
    imports,
    lunar_prefix,
    macro_style,
    modinfo,
    params,
    path_attrs,
    rust_order,
    trace,
    type_roots, //
};

/// The gates this plugin answers, as plugin.toml declares them.
pub const GATES: [&str; 7] = [
    MACRO_STYLE,
    UNSAFE,
    KERNEL_IMPORTS,
    RUST_ORDER,
    LUNAR_PREFIX,
    FILE_LAYOUT,
    ENTRY_NAMES,
];

const MACRO_STYLE: &str = "macro-style";
const UNSAFE: &str = "unsafe";
const KERNEL_IMPORTS: &str = "kernel-imports";
const RUST_ORDER: &str = "rust-order";
const LUNAR_PREFIX: &str = "lunar-prefix";
const FILE_LAYOUT: &str = "file-layout";
const ENTRY_NAMES: &str = "entry-names";

const E_RUST: &str = "E-RUST";
const W_CORE_FFI: &str = "W-CORE-FFI";
const W_RUST_ORDER: &str = "W-RUST-ORDER";
const W_LUNAR_PREFIX: &str = "W-LUNAR-PREFIX";
const W_FILE_LAYOUT: &str = "W-FILE-LAYOUT";
const W_ENTRY_NAME: &str = "W-ENTRY-NAME";

/// A gate's answer for one unit: its findings, or why it has none.
type Answer = Result<Vec<Finding>, Failure>;

/// Scans every unit of `context`, whose copies lie below `input`.
pub fn run(context: &ScanContext, input: &Path) -> ScanResult {
    let mut result = ScanResult {
        schema_version: SCAN_SCHEMA_VERSION,
        units: context
            .units
            .iter()
            .map(|unit| scan_unit(context, unit, input))
            .collect(),
    };
    for unit in &mut result.units {
        escape_unit(unit);
    }
    result
}

/// `text` with every control character but a tab written as its `\u{..}` escape.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() && c != '\t' {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// Escapes the messages and chains of `unit`.
fn escape_unit(unit: &mut UnitResult) {
    fn chain(chain: &mut [String]) {
        for link in chain {
            *link = escape(link);
        }
    }
    fn fact<T>(fact: &mut Option<Fact<T>>) {
        if let Some(Fact::Unreadable { chain: links }) = fact {
            chain(links);
        }
    }
    for gate in &mut unit.gates {
        for finding in &mut gate.findings {
            finding.message = escape(&finding.message);
        }
        if let Some(failure) = &mut gate.failure {
            chain(&mut failure.chain);
        }
    }
    let facts = &mut unit.facts;
    if let Some(Fact::Complete { value }) = &mut facts.macro_style {
        for violation in &mut value.violations {
            violation.message = escape(&violation.message);
        }
    }
    fact(&mut facts.unsafe_sites);
    fact(&mut facts.macro_style);
    fact(&mut facts.raw_sites);
    fact(&mut facts.kernel_paths);
    fact(&mut facts.public_kernel_paths);
    fact(&mut facts.unstable_paths);
    fact(&mut facts.core_ffi_paths);
    fact(&mut facts.native_exports);
    fact(&mut facts.header_refs);
    fact(&mut facts.c_data_sites);
    fact(&mut facts.imports);
    fact(&mut facts.provider_index);
    fact(&mut facts.bindgen_uses);
    fact(&mut facts.kernel_type_roots);
    fact(&mut facts.modules);
    fact(&mut facts.params);
    fact(&mut facts.crates);
    fact(&mut facts.glue);
    fact(&mut facts.hook_sites);
    fact(&mut facts.abi);
    fact(&mut facts.path_attrs);
    fact(&mut facts.trace_decls);
    fact(&mut facts.facade_uses);
    fact(&mut facts.facade_table);
}

/// `result.json`: `result` as pretty JSON with a final newline.
pub fn to_json(result: &ScanResult) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(result).expect("a scan result serializes");
    bytes.push(b'\n');
    bytes
}

/// The text of one copied file, read lossily, or why it cannot be read.
type Text = Result<String, Vec<String>>;

/// One unit with the text of its copied files.
struct Unit<'a> {
    unit: &'a ScanUnit,
    /// Whether the unit is the runtime provider.
    provider: bool,
    /// Every file of the unit, with its text when it was copied and read.
    files: Vec<(&'a str, Option<Text>)>,
}

impl<'a> Unit<'a> {
    /// Reads the files of `unit` that lunar copies (`.rs`, `.c` and `.h`, except those it could
    /// not read) below `input`.
    fn read(context: &ScanContext, unit: &'a ScanUnit, input: &Path) -> Result<Self, Vec<String>> {
        let dir = relative(&unit.dir).map(|dir| input.join(dir))?;
        let mut files = Vec::new();
        for file in &unit.files {
            let copied = [".rs", ".c", ".h"].iter().any(|ext| file.ends_with(ext))
                && !unit.unread.contains(file);
            let text = if copied {
                let path = relative(file).map(|file| dir.join(file))?;
                Some(read(&path))
            } else {
                None
            };
            files.push((file.as_str(), text));
        }
        Ok(Self {
            unit,
            provider: unit.id == context.runtime.feature,
            files,
        })
    }

    /// The copied Rust sources, with their text, in order; the generated bindings too unless
    /// `generated` is false. Why one cannot be read when one cannot.
    fn sources(&self, generated: bool) -> Result<Vec<(&'a str, &str)>, Vec<String>> {
        let mut sources = Vec::new();
        for (path, text) in &self.files {
            if !is_rust(path) || (!generated && is_generated_binding(path)) {
                continue;
            }
            match text {
                Some(Ok(text)) => sources.push((*path, text.as_str())),
                Some(Err(chain)) => return Err(chain.clone()),
                None => {}
            }
        }
        Ok(sources)
    }
}

/// Whether `path` is a Rust source as lunar lists them, by its extension.
fn is_rust(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|ext| ext == "rs")
}

/// `path` when it is a plain relative path below the input directory. Any other name that
/// lunar copies is one, a backslash in it included.
fn relative(path: &str) -> Result<&str, Vec<String>> {
    if path.is_empty()
        || path
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | "..") || part.contains('\0'))
    {
        return Err(vec![format!("invalid input path {path:?}")]);
    }
    Ok(path)
}

/// The text of the regular file `path`, decoded lossily: lunar judges the bytes that are not
/// UTF-8 itself.
fn read(path: &Path) -> Text {
    let failed =
        |error: std::io::Error| vec![format!("read {}", path.display()), error.to_string()];
    let metadata = fs::symlink_metadata(path).map_err(failed)?;
    if !metadata.is_file() {
        return Err(vec![
            format!("read {}", path.display()),
            "not a regular file".to_string(),
        ]);
    }
    let bytes = fs::read(path).map_err(failed)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn scan_unit(context: &ScanContext, unit: &ScanUnit, input: &Path) -> UnitResult {
    let read = match Unit::read(context, unit, input) {
        Ok(read) => read,
        Err(chain) => return unreadable_unit(context, unit, chain),
    };
    let unsafe_scan = unsafe_gate(&read);
    let style = style_facts(&read);
    let paths = path_facts(&read);
    let gates = context
        .gates
        .iter()
        .map(|gate| {
            let answer = match gate.as_str() {
                MACRO_STYLE => style
                    .as_ref()
                    .map(|_| Vec::new())
                    .map_err(|chain| unreadable(chain)),
                UNSAFE => unsafe_scan
                    .as_ref()
                    .map(|(findings, _)| findings.clone())
                    .map_err(|chain| unreadable(chain)),
                KERNEL_IMPORTS => paths
                    .as_ref()
                    .map(|paths| paths.findings.clone())
                    .map_err(|chain| unreadable(chain)),
                RUST_ORDER => rust_order_gate(&read),
                LUNAR_PREFIX => lunar_prefix_gate(&read),
                FILE_LAYOUT => file_layout_gate(&read),
                ENTRY_NAMES => entry_names_gate(&read),
                other => Err(Failure {
                    kind: FailureKind::Internal,
                    chain: vec![format!("lunar-rust has no scan gate {other:?}")],
                }),
            };
            gate_result(gate, answer)
        })
        .collect();
    let facts = ScanFacts {
        unsafe_sites: Some(match &unsafe_scan {
            Ok((_, sites)) => Fact::Complete {
                value: sites.clone(),
            },
            Err(chain) => unreadable_fact(chain),
        }),
        macro_style: Some(match &style {
            Ok(style) => Fact::Complete {
                value: style.clone(),
            },
            Err(chain) => unreadable_fact(chain),
        }),
        raw_sites: Some(path_fact(&paths, |paths| &paths.raw)),
        kernel_paths: Some(path_fact(&paths, |paths| &paths.kernel)),
        public_kernel_paths: Some(path_fact(&paths, |paths| &paths.public)),
        unstable_paths: Some(path_fact(&paths, |paths| &paths.unstable)),
        core_ffi_paths: Some(path_fact(&paths, |paths| &paths.core_ffi)),
        ..source_facts(context, &read)
    };
    UnitResult {
        id: unit.id.clone(),
        gates,
        facts,
    }
}

fn unreadable_fact<T>(chain: &[String]) -> Fact<T> {
    Fact::Unreadable {
        chain: chain.to_vec(),
    }
}

fn unreadable(chain: &[String]) -> Failure {
    Failure {
        kind: FailureKind::Unreadable,
        chain: chain.to_vec(),
    }
}

fn gate_result(gate: &str, answer: Answer) -> GateResult {
    match answer {
        Ok(findings) => GateResult {
            gate: gate.to_string(),
            findings,
            failure: None,
        },
        Err(failure) => GateResult {
            gate: gate.to_string(),
            findings: Vec::new(),
            failure: Some(failure),
        },
    }
}

/// The result of a unit whose files cannot be found: every gate fails and every fact is
/// unreadable, with `chain`.
fn unreadable_unit(context: &ScanContext, unit: &ScanUnit, chain: Vec<String>) -> UnitResult {
    UnitResult {
        id: unit.id.clone(),
        gates: context
            .gates
            .iter()
            .map(|gate| gate_result(gate, Err(unreadable(&chain))))
            .collect(),
        facts: ScanFacts {
            unsafe_sites: Some(unreadable_fact(&chain)),
            macro_style: Some(unreadable_fact(&chain)),
            raw_sites: Some(unreadable_fact(&chain)),
            kernel_paths: Some(unreadable_fact(&chain)),
            public_kernel_paths: Some(unreadable_fact(&chain)),
            unstable_paths: Some(unreadable_fact(&chain)),
            core_ffi_paths: Some(unreadable_fact(&chain)),
            native_exports: Some(unreadable_fact(&chain)),
            header_refs: Some(unreadable_fact(&chain)),
            c_data_sites: Some(unreadable_fact(&chain)),
            imports: Some(unreadable_fact(&chain)),
            provider_index: Some(unreadable_fact(&chain)),
            bindgen_uses: Some(unreadable_fact(&chain)),
            kernel_type_roots: Some(unreadable_fact(&chain)),
            modules: Some(unreadable_fact(&chain)),
            params: Some(unreadable_fact(&chain)),
            crates: Some(unreadable_fact(&chain)),
            glue: Some(unreadable_fact(&chain)),
            hook_sites: Some(unreadable_fact(&chain)),
            abi: Some(unreadable_fact(&chain)),
            path_attrs: Some(unreadable_fact(&chain)),
            trace_decls: Some(unreadable_fact(&chain)),
            facade_uses: Some(unreadable_fact(&chain)),
            facade_table: Some(unreadable_fact(&chain)),
        },
    }
}

/// The extensions of the files that the source facts read.
const SOURCE_EXTENSIONS: [&str; 3] = ["rs", "c", "h"];

/// Whether `path` has one of `extensions`, as lunar tells them apart.
fn has_extension(path: &str, extensions: &[&str]) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| extensions.iter().any(|e| ext == *e))
}

/// The source facts of `read` from the readers of lunar's conventions, each listing the files
/// or the Rust roots of the unit as its rule in the protocol says. A kind whose files cannot
/// all be read is unreadable, with why. The facts of the gates are left out.
fn source_facts(context: &ScanContext, read: &Unit) -> ScanFacts {
    let mut files = Vec::new();
    let mut rust_failed = None;
    let mut c_failed = None;
    let mut source_failed = None;
    for (path, text) in &read.files {
        if !has_extension(path, &SOURCE_EXTENSIONS) {
            continue;
        }
        match text {
            Some(Ok(text)) => files.push(Source {
                path: path.to_string(),
                text: text.clone(),
            }),
            Some(Err(chain)) => {
                if has_extension(path, &["rs"]) {
                    rust_failed.get_or_insert(chain);
                }
                if has_extension(path, &["c"]) {
                    c_failed.get_or_insert(chain);
                }
                source_failed.get_or_insert(chain);
            }
            None => {}
        }
    }
    let unit = unit::Unit {
        files,
        roots: read
            .unit
            .rust_roots
            .iter()
            .map(|root| Root {
                path: root.path.clone(),
                glue: root.glue,
            })
            .collect(),
        bindgen: read.unit.bindgen_types.clone(),
    };
    let sources = &unit.files;
    let rust = rust_failed.map(Vec::as_slice);
    ScanFacts {
        native_exports: read_fact(rust, || exports::native_exports(&unit)),
        header_refs: read_fact(rust, || exports::header_refs(&unit)),
        c_data_sites: read_fact(c_failed.map(Vec::as_slice), || c_data::sites(&unit)),
        imports: read_fact(rust, || imports::imports(&unit)),
        provider_index: read_fact(rust, || {
            imports::provider_index(&unit, &provider_types(read.unit), &params::symbols)
        }),
        bindgen_uses: read_fact(rust, || type_roots::bindgen_uses(&unit)),
        kernel_type_roots: read_fact(rust, || type_roots::kernel_type_roots(&unit)),
        modules: read_fact(rust, || modinfo::modules(sources)),
        params: read_fact(rust, || params::params(sources)),
        crates: read_fact(rust, || params::crates(sources, &unit.roots)),
        glue: read_fact(rust, || glue::glue(sources, &unit.roots)),
        hook_sites: read_fact(source_failed.map(Vec::as_slice), || {
            hook_sites::hook_sites(sources)
        }),
        abi: read_fact(rust, || abi::abi(sources)),
        path_attrs: read_fact(rust, || path_attrs::path_attrs(sources)),
        trace_decls: read_fact(rust, || trace::trace_decls(sources)),
        facade_uses: read_fact(rust, || {
            facade::facade_uses(sources, &unit.roots, &context.runtime.crates)
        }),
        facade_table: read_fact(rust, || {
            if read.provider {
                facade::facade_table(sources)
            } else {
                FacadeTable::default()
            }
        }),
        ..ScanFacts::default()
    }
}

/// The struct tags that the signatures `unit` provides to importing features may name: those
/// its bindgen output generates and the kernel types of its golden, with or without
/// `[rust.bindgen]`, sorted.
fn provider_types(unit: &ScanUnit) -> Vec<String> {
    let types: BTreeSet<&String> = unit
        .bindgen_types
        .iter()
        .chain(&unit.kernel_types)
        .collect();
    types.into_iter().cloned().collect()
}

/// The fact that `read` gives, or unreadable with `failed`, why one of the files it reads
/// cannot be read.
fn read_fact<T>(failed: Option<&[String]>, read: impl FnOnce() -> T) -> Option<Fact<T>> {
    Some(match failed {
        Some(chain) => unreadable_fact(chain),
        None => Fact::Complete { value: read() },
    })
}

fn line(line: usize) -> Option<u32> {
    u32::try_from(line).ok().filter(|line| *line > 0)
}

fn finding(code: &str, file: &str, at: Option<u32>, message: String) -> Finding {
    Finding {
        code: code.to_string(),
        file: Some(file.to_string()),
        line: at,
        message,
    }
}

/// The `unsafe` gate: the `E-RUST` findings of the source rules and the unsafe sites.
fn unsafe_gate(read: &Unit) -> Result<(Vec<Finding>, UnsafeSites), Vec<String>> {
    let sources = read.sources(true)?;
    // Every Rust source of the feature is a file the compiler may read, those that lunar could
    // not copy included: lunar reports those where the scan reaches them.
    let files = Files::new(
        read.files.iter().map(|(path, _)| *path),
        read.files
            .iter()
            .map(|(path, _)| *path)
            .filter(|path| is_rust(path)),
    );
    let found = read
        .unit
        .boundaries
        .as_ref()
        .map(|found| Boundaries {
            dirs: found.dirs.clone(),
            bindgen: found.bindgen.clone(),
        })
        .unwrap_or_default();
    let scan = unsafe_source::scan(
        &sources,
        Path::new(&read.unit.real),
        &files,
        read.provider,
        &found,
    );
    let findings = scan
        .findings
        .into_iter()
        .map(|(file, message)| finding(E_RUST, &file, None, message))
        .collect();
    let sites = UnsafeSites {
        files: scan
            .files
            .into_iter()
            .map(|file| UnsafeFile {
                path: file.path,
                sites: file
                    .sites
                    .into_iter()
                    .filter_map(|(at, token)| {
                        Some(UnsafeSite {
                            line: line(at)?,
                            token,
                        })
                    })
                    .collect(),
                undocumented: file.undocumented.into_iter().filter_map(line).collect(),
            })
            .collect(),
        stopped: scan.stopped,
    };
    Ok((findings, sites))
}

/// The `macro-style` facts: the first violation of each source, in order. The sources of the
/// runtime provider may name what is internal to it.
fn style_facts(read: &Unit) -> Result<MacroStyle, Vec<String>> {
    let violations = read
        .sources(true)?
        .into_iter()
        .filter_map(|(path, text)| {
            let (at, message) = macro_style::check_source_in(text, read.provider).err()?;
            Some(StyleViolation {
                path: path.to_string(),
                line: line(at)?,
                message,
            })
        })
        .collect();
    Ok(MacroStyle { violations })
}

/// The paths of the `kernel-imports` facts, per source, and the `W-CORE-FFI` findings.
struct Paths {
    raw: PathSites,
    kernel: PathSites,
    public: PathSites,
    unstable: PathSites,
    core_ffi: PathSites,
    findings: Vec<Finding>,
}

fn path_facts(read: &Unit) -> Result<Paths, Vec<String>> {
    let sources = read.sources(true)?;
    let sites = |find: fn(&str) -> Vec<Site>| PathSites {
        files: sources
            .iter()
            .map(|(path, text)| PathFile {
                path: path.to_string(),
                sites: find(text)
                    .into_iter()
                    .filter_map(|site| {
                        Some(crate::protocol::Site {
                            line: line(site.line)?,
                            path: site.path,
                        })
                    })
                    .collect(),
            })
            .collect(),
    };
    let findings = sources
        .iter()
        .filter_map(|(path, text)| {
            let sites = kernel_imports::core_ffi_paths(text);
            let (at, message) = kernel_imports::core_ffi_finding(path, &sites, read.provider)?;
            Some(finding(W_CORE_FFI, path, line(at), message))
        })
        .collect();
    Ok(Paths {
        raw: sites(kernel_imports::raw_paths),
        kernel: sites(kernel_imports::kernel_paths),
        public: sites(kernel_imports::public_kernel_paths),
        unstable: sites(kernel_imports::unstable_paths),
        core_ffi: sites(kernel_imports::core_ffi_paths),
        findings,
    })
}

fn path_fact(
    paths: &Result<Paths, Vec<String>>,
    kind: fn(&Paths) -> &PathSites,
) -> Fact<PathSites> {
    match paths {
        Ok(paths) => Fact::Complete {
            value: kind(paths).clone(),
        },
        Err(chain) => unreadable_fact(chain),
    }
}

/// The `rust-order` gate: one `W-RUST-ORDER` finding per item out of order. Nothing for the
/// runtime provider, and the generated bindings are not read.
fn rust_order_gate(read: &Unit) -> Answer {
    if read.provider {
        return Ok(Vec::new());
    }
    let texts: Vec<(String, String)> = read
        .sources(false)
        .map_err(|chain| unreadable(&chain))?
        .into_iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    Ok(rust_order::findings(&texts)
        .into_iter()
        .map(|(file, at, message)| {
            let message = format!("{file}: {message}");
            finding(W_RUST_ORDER, &file, line(at), message)
        })
        .collect())
}

/// The `lunar-prefix` gate: one `W-LUNAR-PREFIX` finding per file name and per name of a `.c`
/// file or a Rust source. The Rust sources of the runtime provider are not read.
fn lunar_prefix_gate(read: &Unit) -> Answer {
    let rust = !read.provider;
    let mut files = Vec::new();
    for (path, text) in &read.files {
        let wanted =
            path.ends_with(".c") || path.ends_with(".h") || (rust && path.ends_with(".rs"));
        let text = match text {
            Some(Ok(text)) if wanted => Some(text.clone()),
            Some(Err(chain)) if wanted => return Err(unreadable(chain)),
            _ => None,
        };
        files.push((path.to_string(), text));
    }
    Ok(lunar_prefix::findings(&files, rust)
        .into_iter()
        .map(|(file, at, message)| {
            let message = format!("{file}: {message}");
            finding(W_LUNAR_PREFIX, &file, line(at), message)
        })
        .collect())
}

/// The Rust roots of `read`, as feature paths.
fn root_paths(read: &Unit) -> Vec<String> {
    read.unit
        .rust_roots
        .iter()
        .map(|root| root.path.clone())
        .collect()
}

/// The `file-layout` gate: one `W-FILE-LAYOUT` finding per file whose name or place breaks a
/// layout rule. Nothing for the runtime provider or a unit without Rust roots.
fn file_layout_gate(read: &Unit) -> Answer {
    let mut files = Vec::new();
    for (path, text) in &read.files {
        let text = match text {
            Some(Ok(text)) if is_rust(path) => Some(text.clone()),
            Some(Err(chain)) if is_rust(path) && !path.starts_with("patches/") => {
                return Err(unreadable(chain));
            }
            _ => None,
        };
        files.push((path.to_string(), text));
    }
    if read.provider || read.unit.rust_roots.is_empty() {
        return Ok(Vec::new());
    }
    let boundaries = read
        .unit
        .boundaries
        .as_ref()
        .map(|found| found.dirs.clone())
        .unwrap_or_default();
    let feature = read.unit.id.rsplit('/').next().unwrap_or_default();
    Ok(
        file_layout::findings(&files, feature, &boundaries, &root_paths(read))
            .into_iter()
            .map(|(file, at, message)| {
                let message = format!("{file}: {message}");
                finding(W_FILE_LAYOUT, &file, line(at), message)
            })
            .collect(),
    )
}

/// The `entry-names` gate: one `W-ENTRY-NAME` finding per function under a lunar attribute
/// front end whose name breaks the rule of that front end. Nothing for the runtime provider or a
/// unit without Rust roots, and the generated bindings are not read.
fn entry_names_gate(read: &Unit) -> Answer {
    let sources: Vec<(String, String)> = read
        .sources(false)
        .map_err(|chain| unreadable(&chain))?
        .into_iter()
        .filter(|(path, _)| !path.starts_with("patches/"))
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    if read.provider || read.unit.rust_roots.is_empty() {
        return Ok(Vec::new());
    }
    Ok(entry_names::findings(&sources, &root_paths(read))
        .into_iter()
        .map(|(file, at, message)| {
            let message = format!("{file}: {message}");
            finding(W_ENTRY_NAME, &file, line(at), message)
        })
        .collect())
}
