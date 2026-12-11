// SPDX-License-Identifier: GPL-2.0

//! Scans copies laid out as lunar lays them out below the input directory, and runs the plugin
//! as lunar runs it.

use std::fs;
use std::path::{
    Path,
    PathBuf, //
};
use std::process::{
    Command,
    Stdio, //
};

use lunar_rust::protocol::*;
use lunar_rust::scan::GATES;
use lunar_rust::scan::{
    run,
    to_json, //
};
use lunar_rust::{
    HookPlugin,
    HookRun,
    Stage, //
};

const BIN: &str = env!("CARGO_BIN_EXE_lunar-rust");
const PROVIDER: &str = "rust/lunar";

/// A fresh input directory for the test `name`.
fn input(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Copies `files` (path, text) of feature `id` below `input` as lunar does: only `.rs`, `.c`
/// and `.h` files; and returns its unit, the other files listed too.
fn unit(input: &Path, id: &str, files: &[(&str, &str)]) -> ScanUnit {
    let mut paths: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
    paths.sort_by(|a, b| Path::new(a).cmp(Path::new(b)));
    for (path, text) in files {
        if [".rs", ".c", ".h"].iter().any(|ext| path.ends_with(ext)) {
            let path = input.join("src").join(id).join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }
    ScanUnit {
        id: id.to_string(),
        vendor: "lunar".to_string(),
        dir: format!("src/{id}"),
        real: format!("/work/vendor/{id}"),
        files: paths.into_iter().map(str::to_string).collect(),
        unread: Vec::new(),
        boundaries: Some(ScanBoundaries::default()),
        rust_roots: Vec::new(),
        bindgen_types: Vec::new(),
        kernel_types: Vec::new(),
    }
}

fn context(units: Vec<ScanUnit>) -> ScanContext {
    ScanContext {
        schema_version: SCAN_SCHEMA_VERSION,
        stage: Stage::Scan,
        plugin: HookPlugin {
            name: "lunar-rust".to_string(),
            version: "1.0.0".to_string(),
            dir: PathBuf::from("/lunar/plugin"),
            vendor: Some("lunar".to_string()),
        },
        run: HookRun {
            dir: PathBuf::from("/lunar/run"),
        },
        view: ScanView::Full,
        runtime: ScanRuntime {
            feature: PROVIDER.to_string(),
            crates: vec!["lunar".to_string(), "lunar_core".to_string()],
        },
        gates: GATES.map(str::to_string).to_vec(),
        units,
    }
}

/// The findings of `gate` in the only unit of `result`, as `<file> <line> <message>` lines.
fn findings(result: &ScanResult, gate: &str) -> Vec<String> {
    let gate = result.units[0]
        .gates
        .iter()
        .find(|g| g.gate == gate)
        .unwrap();
    assert_eq!(gate.failure, None, "{gate:?}");
    gate.findings
        .iter()
        .map(|f| {
            format!(
                "{} {} {:?} {}",
                f.code,
                f.file.as_deref().unwrap_or("-"),
                f.line,
                f.message
            )
        })
        .collect()
}

fn complete<T: Clone>(fact: &Option<Fact<T>>) -> T {
    match fact {
        Some(Fact::Complete { value }) => value.clone(),
        other => panic!("not complete: {}", other.is_some()),
    }
}

#[test]
fn every_unit_answers_every_gate_in_order_with_every_fact() {
    let dir = input("every-gate");
    let a = unit(&dir, "core/a", &[("main.rs", "fn f() {}\n")]);
    let b = unit(&dir, "core/b", &[("b.c", "int x;\n"), ("build.toml", "")]);
    let mut context = context(vec![a, b]);
    context.gates.push("later".to_string());
    let result = run(&context, &dir);
    assert_eq!(result.schema_version, SCAN_SCHEMA_VERSION);
    let ids: Vec<&str> = result.units.iter().map(|u| u.id.as_str()).collect();
    assert_eq!(ids, ["core/a", "core/b"]);
    for unit in &result.units {
        let gates: Vec<&str> = unit.gates.iter().map(|g| g.gate.as_str()).collect();
        assert_eq!(gates, context.gates);
        assert!(unit.facts.missing().is_empty());
        let later = unit.gates.last().unwrap().failure.as_ref().unwrap();
        assert_eq!(later.kind, FailureKind::Internal);
        assert!(unit.gates[..7].iter().all(|g| g.failure.is_none()));
    }
    // A unit without Rust sources has empty facts.
    let facts = &result.units[1].facts;
    assert_eq!(complete(&facts.unsafe_sites), UnsafeSites::default());
    assert_eq!(complete(&facts.kernel_paths), PathSites::default());
}

#[test]
fn the_source_facts_are_complete_and_empty_over_the_files_and_roots_of_the_unit() {
    let dir = input("source-facts");
    let mut a = unit(
        &dir,
        "core/a",
        &[
            ("main.rs", "fn f() {}\n"),
            ("util.rs", "fn g() {}\n"),
            (".hidden/x.rs", "fn h() {}\n"),
            ("a.c", "int x;\n"),
            ("a.h", "int y;\n"),
        ],
    );
    a.rust_roots = vec![
        ScanRoot {
            path: "main.rs".to_string(),
            glue: true,
        },
        ScanRoot {
            path: "util.rs".to_string(),
            glue: false,
        },
    ];
    let result = run(&context(vec![a]), &dir);
    let facts = &result.units[0].facts;
    let rust = [".hidden/x.rs", "main.rs", "util.rs"];
    let exports = complete(&facts.native_exports);
    let files: Vec<&str> = exports.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, rust);
    let roots: Vec<&str> = exports.roots.iter().map(|r| r.root.as_str()).collect();
    assert_eq!(roots, ["main.rs", "util.rs"]);
    let imports = complete(&facts.imports);
    let files: Vec<&str> = imports.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, rust);
    let c_data = complete(&facts.c_data_sites);
    let files: Vec<&str> = c_data.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, ["a.c"]);
    // The kernel type roots leave out the hidden files.
    let types = complete(&facts.kernel_type_roots);
    let files: Vec<&str> = types.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, ["main.rs", "util.rs"]);
    let crates = complete(&facts.crates);
    let roots: Vec<&str> = crates.roots.iter().map(|r| r.root.as_str()).collect();
    assert_eq!(roots, ["main.rs", "util.rs"]);
    // Only the glue roots have a glue scan.
    let glue = complete(&facts.glue);
    let roots: Vec<&str> = glue.roots.iter().map(|r| r.root.as_str()).collect();
    assert_eq!(roots, ["main.rs"]);
    // The sparse kinds list nothing.
    assert_eq!(complete(&facts.hook_sites), HookSites::default());
    assert_eq!(complete(&facts.abi), AbiFacts::default());
    assert_eq!(complete(&facts.facade_table), FacadeTable::default());
}

#[test]
fn the_same_input_gives_the_same_result_byte_for_byte() {
    let dir = input("deterministic");
    let files = [
        ("z.rs", "use core::ffi::c_int;\nfn lunar_z() {}\n"),
        ("a/lunar_a.c", "static int lunar_y;\n"),
        (
            "a/x.rs",
            "unsafe {}\nuse kernel::sync::Arc;\nstatic S: u8 = 0;\nfn f() {}\n",
        ),
        (
            "ffi/mod.rs",
            "#![allow(unsafe_code)]\nuse lunar::bindings::x;\n",
        ),
        ("README.md", ""),
    ];
    let mut a = unit(&dir, "core/a", &files);
    a.boundaries = Some(ScanBoundaries {
        dirs: vec!["ffi".to_string()],
        bindgen: None,
    });
    let context = context(vec![a, unit(&dir, PROVIDER, &files)]);
    let first = to_json(&run(&context, &dir));
    let second = to_json(&run(&context, &dir));
    assert_eq!(first, second);
    assert!(first.ends_with(b"}\n"));
    let read: ScanResult = serde_json::from_slice(&first).unwrap();
    assert_eq!(read, run(&context, &dir));
}

#[test]
fn unsafe_reports_sites_and_source_rules_with_the_resolved_paths() {
    let dir = input("unsafe");
    let files = [
        (
            "a.rs",
            "// SAFETY: fine\nunsafe {}\n#[no_mangle]\nfn f() {}\n",
        ),
        ("b.rs", "unsafe impl Send for S {}\n"),
    ];
    let result = run(&context(vec![unit(&dir, "core/a", &files)]), &dir);
    assert_eq!(findings(&result, "unsafe"), Vec::<String>::new());
    let sites = complete(&result.units[0].facts.unsafe_sites);
    let site = |line, token: &str| UnsafeSite {
        line,
        token: token.to_string(),
    };
    assert_eq!(
        sites,
        UnsafeSites {
            files: vec![
                UnsafeFile {
                    path: "a.rs".to_string(),
                    sites: vec![site(2, "unsafe"), site(3, "no_mangle")],
                    undocumented: vec![],
                },
                UnsafeFile {
                    path: "b.rs".to_string(),
                    sites: vec![site(1, "unsafe")],
                    undocumented: vec![1],
                },
            ],
            stopped: None,
        }
    );
    let files = [("a.rs", "include!(\"gone.rs\");\n"), ("b.rs", "")];
    let result = run(&context(vec![unit(&dir, "core/b", &files)]), &dir);
    assert_eq!(
        findings(&result, "unsafe"),
        [
            "E-RUST a.rs None /work/vendor/core/b/a.rs:1: include! target /work/vendor/core/b/gone.rs must be a scanned .rs file inside the feature"
        ]
    );
    let sites = complete(&result.units[0].facts.unsafe_sites);
    assert_eq!(sites.stopped.as_deref(), Some("a.rs"));
    assert_eq!(sites.files, []);
}

#[test]
fn kernel_imports_report_every_path_kind_and_core_ffi_findings() {
    let dir = input("kernel-imports");
    let files = [
        (
            "main.rs",
            "use kernel::sync::Arc;\nuse lunar::raw::X;\nuse lunar::unstable::Y;\npub fn f(_: kernel::A) {}\nfn g(_: core::ffi::c_long) {}\n",
        ),
        ("other.rs", "fn h() {}\n"),
    ];
    for (id, instead) in [
        ("core/a", "lunar::ffi or lunar::prelude"),
        (PROVIDER, "crate::ffi or crate::prelude"),
    ] {
        let result = run(&context(vec![unit(&dir, id, &files)]), &dir);
        assert_eq!(
            findings(&result, "kernel-imports"),
            [format!(
                "W-CORE-FFI main.rs Some(5) main.rs: 1 C type path(s) from Rust's core::ffi, whose c_long and c_ulong are not the kernel's; name them through {instead}: 5: core::ffi::c_long"
            )]
        );
        let facts = &result.units[0].facts;
        let first = |fact: &Option<Fact<PathSites>>| {
            let sites = complete(fact);
            let paths: Vec<&str> = sites.files.iter().map(|f| f.path.as_str()).collect();
            assert_eq!(paths, ["main.rs", "other.rs"]);
            assert!(sites.files[1].sites.is_empty());
            sites.files[0]
                .sites
                .iter()
                .map(|s| format!("{}: {}", s.line, s.path))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            first(&facts.kernel_paths),
            ["1: kernel::sync::Arc", "4: kernel::A"]
        );
        assert_eq!(first(&facts.raw_sites), ["2: lunar::raw::X"]);
        assert_eq!(first(&facts.unstable_paths), ["3: lunar::unstable::Y"]);
        assert_eq!(first(&facts.public_kernel_paths), ["4: kernel::A"]);
        assert_eq!(first(&facts.core_ffi_paths), ["5: core::ffi::c_long"]);
    }
}

#[test]
fn macro_style_reports_the_first_violation_of_each_source() {
    let dir = input("macro-style");
    let files = [
        ("a.rs", "use lunar::export;\n#[hook(x)]\nfn f() {}\n"),
        ("b.rs", "fn ok() {}\n"),
        ("c/d.rs", "\nfn f() { unsafe { KObj::from_raw_get(p) }; }\n"),
    ];
    let result = run(&context(vec![unit(&dir, "core/a", &files)]), &dir);
    assert_eq!(findings(&result, "macro-style"), Vec::<String>::new());
    let style = complete(&result.units[0].facts.macro_style);
    assert_eq!(
        style.violations,
        [
            StyleViolation {
                path: "a.rs".to_string(),
                line: 1,
                message: "write #[lunar::export] by its full path; imports and renames bypass the source checks".to_string(),
            },
            StyleViolation {
                path: "c/d.rs".to_string(),
                line: 2,
                message: "KObj::from_raw_get is internal to lunar and lunar_core; take the kobject from the lunar_core API".to_string(),
            },
        ]
    );
    // The provider may call what is internal to it.
    let result = run(&context(vec![unit(&dir, PROVIDER, &files)]), &dir);
    let style = complete(&result.units[0].facts.macro_style);
    assert_eq!(style.violations.len(), 1);
}

#[test]
fn rust_order_reports_lints_and_skips_the_lunar_crate_and_generated_bindings() {
    let dir = input("rust-order");
    let mut files = vec![("main.rs", "// fn x\nfn f() {}\nstatic S: u8 = 0;\n")];
    // Generated bindings in any ffi/ directory are not read.
    for file in ["m/ffi/ffi_bindings.rs", "m/ffi/ffi_bindings_generated.rs"] {
        files.push((file, "fn f() {}\nstatic S: u8 = 0;\n"));
    }
    let result = run(&context(vec![unit(&dir, "test/a", &files)]), &dir);
    assert_eq!(
        findings(&result, "rust-order"),
        ["W-RUST-ORDER main.rs Some(3) main.rs: static S must come before fn f (line 2)"]
    );
    let result = run(&context(vec![unit(&dir, PROVIDER, &files)]), &dir);
    assert_eq!(findings(&result, "rust-order"), Vec::<String>::new());
}

#[test]
fn file_layout_and_entry_names_report_features_with_rust_roots_but_not_the_lunar_crate() {
    let dir = input("file-layout");
    let files = [
        ("main.rs", "mod engine;\n"),
        ("engine/mod.rs", "#[lunar::c_fn(do_work)]\nfn work() {}\n"),
        (
            "ffi/mod.rs",
            "#[lunar::hook(android_vh_tick)]\nfn on_tick(d: &D) {}\n",
        ),
        ("ffi/hooks.rs", ""),
        ("ffi/ffi_bindings.rs", "#[lunar::c_fn(x)]\nfn y() {}\n"),
        ("other.c", ""),
    ];
    let with_roots = |id: &str| {
        let mut unit = unit(&dir, id, &files);
        unit.boundaries = Some(ScanBoundaries {
            dirs: vec!["ffi".to_string()],
            bindgen: None,
        });
        unit.rust_roots = vec![ScanRoot {
            path: "main.rs".to_string(),
            glue: false,
        }];
        unit
    };
    let result = run(&context(vec![with_roots("test/a")]), &dir);
    assert_eq!(
        findings(&result, "file-layout"),
        [
            "W-FILE-LAYOUT engine/mod.rs Some(1) engine/mod.rs: name the module file `<dir>.rs` next to `<dir>/`; only `ffi/` and `common/` use mod.rs",
            "W-FILE-LAYOUT ffi/hooks.rs Some(1) ffi/hooks.rs: `hooks.rs` is named by kind; split the boundary by topic: `ffi/<topic>.rs` holds the unsafe part of `<topic>.rs`",
        ]
    );
    assert_eq!(
        findings(&result, "entry-names"),
        [
            "W-ENTRY-NAME engine/mod.rs Some(2) engine/mod.rs: name the function `do_work_rust`",
            "W-ENTRY-NAME ffi/mod.rs Some(2) ffi/mod.rs: name the handler `tick`: the hook's name without android_vh_",
        ]
    );
    for unit in [with_roots(PROVIDER), unit(&dir, "test/b", &files)] {
        let result = run(&context(vec![unit]), &dir);
        assert_eq!(findings(&result, "file-layout"), Vec::<String>::new());
        assert_eq!(findings(&result, "entry-names"), Vec::<String>::new());
    }
}

#[test]
fn lunar_prefix_reports_files_c_and_rust_and_skips_the_lunar_crate_rust_and_generated_bindings() {
    let dir = input("lunar-prefix");
    let files = [
        ("lunar_obj/obj.c", "static int lunar_y;\n"),
        ("lunar_boost.c", "int x;\n"),
        ("main.rs", "fn lunar_x() {}\n"),
        ("ffi/ffi_bindings.rs", "fn lunar_z() {}\n"),
    ];
    let result = run(&context(vec![unit(&dir, "test/a", &files)]), &dir);
    assert_eq!(
        findings(&result, "lunar-prefix"),
        [
            "W-LUNAR-PREFIX lunar_boost.c None lunar_boost.c: file name lunar_boost.c starts with lunar_; drop the prefix",
            "W-LUNAR-PREFIX lunar_obj/obj.c Some(1) lunar_obj/obj.c: static variable lunar_y starts with lunar_; drop the prefix",
            "W-LUNAR-PREFIX main.rs Some(1) main.rs: fn lunar_x starts with lunar_; drop the prefix",
        ]
    );
    let result = run(&context(vec![unit(&dir, PROVIDER, &files)]), &dir);
    assert_eq!(
        findings(&result, "lunar-prefix"),
        [
            "W-LUNAR-PREFIX lunar_boost.c None lunar_boost.c: file name lunar_boost.c starts with lunar_; drop the prefix",
            "W-LUNAR-PREFIX lunar_obj/obj.c Some(1) lunar_obj/obj.c: static variable lunar_y starts with lunar_; drop the prefix",
        ]
    );
}

#[test]
fn files_lunar_could_not_read_are_left_out_and_others_are_not_opened() {
    let dir = input("unread");
    let mut a = unit(
        &dir,
        "core/a",
        &[("a.rs", "unsafe {}\n"), ("notes.txt", "never read")],
    );
    a.files.insert(1, "b.rs".to_string());
    a.unread.push("b.rs".to_string());
    // `notes.txt` was not copied: the scan only takes its name.
    assert!(!dir.join("src/core/a/notes.txt").exists());
    let result = run(&context(vec![a]), &dir);
    let scanned = &result.units[0];
    assert!(scanned.gates.iter().all(|g| g.failure.is_none()));
    let sites = complete(&scanned.facts.unsafe_sites);
    let paths: Vec<&str> = sites.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["a.rs"]);
    // A source lunar could not read is still a source that another may include: lunar reports
    // it where its own scan reaches it.
    let mut c = unit(&dir, "core/c", &[("a.rs", "include!(\"z.rs\");\n")]);
    c.files.push("z.rs".to_string());
    c.unread.push("z.rs".to_string());
    let result = run(&context(vec![c]), &dir);
    assert_eq!(findings(&result, "unsafe"), Vec::<String>::new());
}

#[test]
fn a_nested_feature_reads_its_copy_inside_its_parent() {
    let dir = input("nested");
    let parent = unit(
        &dir,
        "core/x",
        &[("lib.rs", ""), ("y/lib.rs", "unsafe {}\n")],
    );
    let nested = ScanUnit {
        id: "core/x/y".to_string(),
        dir: "src/core/x/y".to_string(),
        real: "/work/vendor/core/x/y".to_string(),
        files: vec!["lib.rs".to_string()],
        ..parent.clone()
    };
    let result = run(&context(vec![parent, nested]), &dir);
    let sites = complete(&result.units[1].facts.unsafe_sites);
    assert_eq!(sites.files[0].sites.len(), 1);
}

#[test]
fn a_file_that_cannot_be_read_fails_the_gates_that_read_it() {
    let dir = input("missing");
    let mut a = unit(&dir, "core/a", &[("a.c", "")]);
    a.files.push("gone.rs".to_string());
    let result = run(&context(vec![a]), &dir);
    let unit = &result.units[0];
    for gate in &unit.gates {
        let failure = gate.failure.as_ref().map(|f| (f.kind, f.chain[0].clone()));
        let expected = Some((
            FailureKind::Unreadable,
            format!("read {}", dir.join("src/core/a/gone.rs").display()),
        ));
        assert_eq!(failure, expected, "{}", gate.gate);
        assert!(gate.findings.is_empty());
    }
    assert!(matches!(
        unit.facts.unsafe_sites,
        Some(Fact::Unreadable { .. })
    ));
    // An input path that leaves the input directory is not opened.
    let mut b = unit_with_dir(&dir, "../outside");
    b.files = vec!["a.rs".to_string()];
    let result = run(&context(vec![b]), &dir);
    assert!(result.units[0].gates.iter().all(|g| g.failure.is_some()));
}

#[test]
fn a_rust_file_that_cannot_be_read_makes_the_kinds_that_read_it_unreadable() {
    let dir = input("missing-facts");
    let mut a = unit(&dir, "core/a", &[("a.c", ""), ("b.rs", "")]);
    a.files.insert(1, "gone.rs".to_string());
    let result = run(&context(vec![a]), &dir);
    let facts = &result.units[0].facts;
    let chain = |fact: Option<Vec<String>>| fact.map(|chain| chain[0].clone());
    let expected = Some(format!("read {}", dir.join("src/core/a/gone.rs").display()));
    for (kind, fact) in own_read_chains(facts) {
        let wanted = if matches!(kind, "c_data_sites") {
            None
        } else {
            expected.clone()
        };
        assert_eq!(chain(fact), wanted, "{kind}");
    }
}

/// The chain of each kind of fact that the plugin reads itself, `None` when it is complete.
fn own_read_chains(facts: &ScanFacts) -> Vec<(&'static str, Option<Vec<String>>)> {
    fn chain<T>(fact: &Option<Fact<T>>) -> Option<Vec<String>> {
        match fact {
            Some(Fact::Unreadable { chain }) => Some(chain.clone()),
            Some(Fact::Complete { .. }) => None,
            None => panic!("a kind of fact is missing"),
        }
    }
    vec![
        ("native_exports", chain(&facts.native_exports)),
        ("header_refs", chain(&facts.header_refs)),
        ("c_data_sites", chain(&facts.c_data_sites)),
        ("imports", chain(&facts.imports)),
        ("provider_index", chain(&facts.provider_index)),
        ("bindgen_uses", chain(&facts.bindgen_uses)),
        ("kernel_type_roots", chain(&facts.kernel_type_roots)),
        ("modules", chain(&facts.modules)),
        ("params", chain(&facts.params)),
        ("crates", chain(&facts.crates)),
        ("glue", chain(&facts.glue)),
        ("hook_sites", chain(&facts.hook_sites)),
        ("abi", chain(&facts.abi)),
        ("path_attrs", chain(&facts.path_attrs)),
        ("trace_decls", chain(&facts.trace_decls)),
        ("facade_uses", chain(&facts.facade_uses)),
        ("facade_table", chain(&facts.facade_table)),
    ]
}

/// The root of the fixture unit: a glue root that reaches its module, its `#[path]` module
/// and every convention the readers know.
const FIXTURE_MAIN: &str = r#"// SPDX-License-Identifier: GPL-2.0
mod ffi;
#[path = "extra.rs"]
mod extra;
lunar::module! { name: "fixture", license: "GPL", }
lunar::export_headers!("linux/sched.h");
lunar::params! { LEVEL: u32 { symbol: "level", default: 3, description: "a level\nof two lines" } }
lunar::import! { from: "core/provider", fn provided(value: i32) -> i32; }
#[lunar::export(gpl)]
fn get(value: u32) -> u32 { value }
#[lunar::hook(android_vh_tick)]
fn on_tick(data: &()) {}
lunar::miscdevice! { NODE { name: node, ioctl: node_ioctl } }
fn facade() -> u32 { lunar_core::state::level() }
"#;

/// The files of the fixture unit, the runtime provider: every kind of fact finds something.
const FIXTURE: [(&str, &str); 8] = [
    ("main.rs", FIXTURE_MAIN),
    (
        "ffi.rs",
        "#[no_mangle]\nstatic mut COUNTER: u32 = 0;\nfn kernel(task: *mut task_struct) {}\nmod generated { include!(\"ffi_bindings.rs\"); }\nfn read() -> u32 { generated::x_read() }\n",
    ),
    (
        "extra.rs",
        "lunar::trace_system! { name: demo }\n#[lunar::trace_event]\nfn tick(#[c_type = \"pid_t\"] pid: i32) {\n    \"pid=%d\"\n}\n",
    ),
    ("loose.rs", "#[export]\nfn loose() {}\n"),
    (
        "src/lib.rs",
        "#[cfg(CONFIG_LUNAR_STATE)]\npub mod state;\n#[macro_export]\nmacro_rules! counters { () => {} }\n",
    ),
    ("src/state.rs", "pub fn level() -> u32 { 0 }\n"),
    (
        "bridge.c",
        "LUNAR_RUST_EXPORT_VAR(int, flag, 0);\nLUNAR_RUST_VH(android_vh_tick, int, value);\n",
    ),
    ("bridge.h", "int flag;\n"),
];

/// Why the files `listed` of a kind break its listing rule over `files`, the unit's files of
/// the kind in order: one that is not among them, one twice or out of order, or, when
/// `every`, one left out.
fn listing(listed: &[&str], files: &[&str], every: bool) -> Option<String> {
    let mut last = None;
    for path in listed {
        let Some(at) = files.iter().position(|f| f == path) else {
            return Some(format!("{path} is not one of {files:?}"));
        };
        if last.is_some_and(|before| at <= before) {
            return Some(format!("{path} is twice or out of order"));
        }
        last = Some(at);
    }
    let left = files.iter().find(|f| !listed.contains(f));
    (every && left.is_some()).then(|| format!("{left:?} is left out"))
}

/// The paths of the line fields of the facts `value` that are 0, by JSON path.
fn zero_lines(value: &serde_json::Value, at: &str, out: &mut Vec<String>) {
    const LINES: [&str; 2] = ["line", "ioctl_handler"];
    const LINE_LISTS: [&str; 3] = ["bare_externs", "blocks", "nul_descriptions"];
    match value {
        serde_json::Value::Object(fields) => {
            for (name, item) in fields {
                let path = format!("{at}.{name}");
                let zero = |item: &serde_json::Value| item.as_u64() == Some(0);
                let listed = item.as_array().is_some_and(|items| items.iter().any(zero));
                if (LINES.contains(&name.as_str()) && zero(item))
                    || (LINE_LISTS.contains(&name.as_str()) && listed)
                {
                    out.push(path.clone());
                }
                zero_lines(item, &path, out);
            }
        }
        serde_json::Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                zero_lines(item, &format!("{at}[{i}]"), out);
            }
        }
        _ => {}
    }
}

#[test]
fn a_unit_gives_every_kind_of_fact_and_the_answer_follows_the_listing_rules() {
    let dir = input("every-kind");
    let mut a = unit(&dir, PROVIDER, &FIXTURE);
    a.rust_roots = vec![
        ScanRoot {
            path: "main.rs".to_string(),
            glue: true,
        },
        ScanRoot {
            path: "src/lib.rs".to_string(),
            glue: false,
        },
    ];
    a.bindgen_types = vec!["task_struct".to_string()];
    let result = run(&context(vec![a.clone()]), &dir);
    let facts = &result.units[0].facts;
    assert!(facts.missing().is_empty());
    for (kind, chain) in own_read_chains(facts) {
        assert_eq!(chain, None, "{kind}");
    }
    // The unit's files in its order, by kind.
    let files = |ext: &[&str]| -> Vec<&str> {
        a.files
            .iter()
            .map(String::as_str)
            .filter(|f| ext.iter().any(|e| f.ends_with(e)))
            .collect()
    };
    let rust = files(&[".rs"]);
    let sources = files(&[".rs", ".c", ".h"]);
    let roots = ["main.rs", "src/lib.rs"];
    let paths = |listed: Vec<&str>| listed.into_iter().map(str::to_string).collect::<Vec<_>>();
    let native = complete(&facts.native_exports);
    let header = complete(&facts.header_refs);
    let c_data = complete(&facts.c_data_sites);
    let imports = complete(&facts.imports);
    let provider = complete(&facts.provider_index);
    let bindgen = complete(&facts.bindgen_uses);
    let types = complete(&facts.kernel_type_roots);
    let modules = complete(&facts.modules);
    let params = complete(&facts.params);
    let crates = complete(&facts.crates);
    let glue = complete(&facts.glue);
    let hooks = complete(&facts.hook_sites);
    let abi = complete(&facts.abi);
    let path_attrs = complete(&facts.path_attrs);
    let traces = complete(&facts.trace_decls);
    let facade_uses = complete(&facts.facade_uses);
    let facade_table = complete(&facts.facade_table);
    // Every file kinds.
    let every = [
        (
            "native_exports",
            paths(native.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "header_refs",
            paths(header.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "imports",
            paths(imports.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "provider_index",
            paths(provider.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "kernel_type_roots",
            paths(types.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
    ];
    for (kind, listed, files) in every {
        let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
        assert_eq!(listing(&listed, files, true), None, "{kind}");
    }
    let listed: Vec<&str> = c_data.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(listed, ["bridge.c"]);
    // Sparse kinds.
    let sparse = [
        (
            "modules",
            paths(modules.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "params",
            paths(params.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "path_attrs",
            paths(path_attrs.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "trace_decls",
            paths(traces.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "facade_uses",
            paths(facade_uses.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "abi",
            paths(abi.files.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "glue",
            paths(glue.unqualified.iter().map(|f| f.path.as_str()).collect()),
            &rust,
        ),
        (
            "hook_sites",
            paths(hooks.files.iter().map(|f| f.path.as_str()).collect()),
            &sources,
        ),
    ];
    for (kind, listed, files) in sparse {
        let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
        assert!(!listed.is_empty(), "{kind} lists nothing");
        assert_eq!(listing(&listed, files, false), None, "{kind}");
    }
    // Root kinds.
    let listed: Vec<&str> = native.roots.iter().map(|r| r.root.as_str()).collect();
    assert_eq!(listed, roots);
    let listed: Vec<&str> = crates.roots.iter().map(|r| r.root.as_str()).collect();
    assert_eq!(listed, roots);
    let listed: Vec<&str> = glue.roots.iter().map(|r| r.root.as_str()).collect();
    assert_eq!(listed, ["main.rs"]);
    // Something in every kind.
    let derived: Vec<&str> = native.roots[0]
        .exports
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(derived, ["get"]);
    assert!(matches!(
        native.roots[0].exports[0].export,
        Parsed::Ok { .. }
    ));
    let listed = |f: &HeaderFile| matches!(&f.lists, Parsed::Ok { value } if !value.is_empty());
    assert!(header.files.iter().any(listed));
    assert_eq!(c_data.files[0].sites[0].name, "flag");
    assert!(imports.files.iter().any(|f| !f.imports.is_empty()));
    let ffi = provider.files.iter().find(|f| f.path == "ffi.rs").unwrap();
    assert_eq!(ffi.defined[0].name, "COUNTER");
    let main = provider.files.iter().find(|f| f.path == "main.rs").unwrap();
    assert_eq!(main.defined[0].name, "level");
    assert_eq!(main.exports[0].name, "get");
    assert!(bindgen.names.contains_key("x_read"));
    assert!(!types.rust_values.is_empty() && !types.files.iter().all(|f| f.types.is_empty()));
    assert_eq!(
        modules.files[0]
            .lunar_name
            .as_ref()
            .map(|n| n.name.as_str()),
        Some("fixture")
    );
    // A decoded description keeps its text, a line feed included.
    assert_eq!(
        params.files[0].declared[0].descriptions,
        ["a level\nof two lines"]
    );
    assert_eq!(crates.roots[0].files, ["main.rs", "ffi.rs", "extra.rs"]);
    assert!(!glue.roots[0].bridges.is_empty() || !glue.roots[0].problems.is_empty());
    let hook_files: Vec<&str> = hooks.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(hook_files, ["bridge.c", "main.rs"]);
    assert!(!abi.files[0].nodes.is_empty());
    assert_eq!(path_attrs.files[0].attrs[0].target, "extra.rs");
    assert!(matches!(traces.files[0].parsed, TraceParse::System { .. }));
    let main_uses = facade_uses.files.iter().find(|f| f.path == "main.rs");
    let state = |found: &FacadeUse| found.krate == "lunar_core" && found.item == "state";
    assert!(main_uses.unwrap().uses.iter().any(state));
    let table: Vec<&str> = facade_table.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(table, ["state", "counters"]);
    // Every line counts from 1.
    let mut zero = Vec::new();
    zero_lines(&serde_json::to_value(facts).unwrap(), "facts", &mut zero);
    assert_eq!(zero, Vec::<String>::new());
    // A unit that is not the runtime provider has no facade table.
    let mut b = a.clone();
    b.id = "core/b".to_string();
    b.dir = format!("src/{PROVIDER}");
    let result = run(&context(vec![b]), &dir);
    assert_eq!(
        complete(&result.units[0].facts.facade_table),
        FacadeTable::default()
    );
}

#[test]
fn provider_signatures_name_the_kernel_types_of_the_golden_without_bindgen() {
    let dir = input("kernel-types");
    let source = "#[lunar::export]\nfn by_task(task: *mut task_struct) -> u32 {\n    0\n}\n";
    let mut provider = unit(&dir, "core/p", &[("main.rs", source)]);
    let signature = |provider: &ScanUnit| {
        let result = run(&context(vec![provider.clone()]), &dir);
        let index = complete(&result.units[0].facts.provider_index);
        index.files[0].exports[0].signature.clone()
    };
    assert!(
        matches!(signature(&provider), Parsed::Error { .. }),
        "{:?}",
        signature(&provider)
    );
    provider.kernel_types = vec!["task_struct".to_string()];
    assert!(
        matches!(signature(&provider), Parsed::Ok { .. }),
        "{:?}",
        signature(&provider)
    );
}

fn unit_with_dir(dir: &Path, unit_dir: &str) -> ScanUnit {
    ScanUnit {
        dir: unit_dir.to_string(),
        ..unit(dir, "core/b", &[])
    }
}

/// Runs the plugin binary on `context` in a fresh run directory, as lunar runs it.
fn invoke(name: &str, context: &str) -> (std::process::Output, PathBuf) {
    let out = input(name);
    let path = out.join("context.json");
    fs::write(&path, context).unwrap();
    let output = Command::new(BIN)
        .env_clear()
        .env("LUNAR_PLUGIN_CONTEXT", &path)
        .env("LUNAR_PLUGIN_OUT", &out)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (output, out)
}

#[test]
fn the_plugin_writes_result_json_in_the_run_directory() {
    // A unit with no copied files: the binary reads its sources from /lunar/in.
    let mut a = unit(&input("binary-input"), "core/a", &[("build.toml", "")]);
    a.boundaries = None;
    let context = context(vec![a]);
    let text = serde_json::to_string(&context).unwrap();
    let mut results = Vec::new();
    for round in ["binary-1", "binary-2"] {
        let (output, out) = invoke(round, &text);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        results.push(fs::read(out.join("result.json")).unwrap());
    }
    assert_eq!(results[0], results[1]);
    assert_eq!(
        results[0],
        to_json(&run(&context, Path::new(SCAN_INPUT_DIR)))
    );
}

#[test]
fn the_plugin_exits_4_on_a_context_it_cannot_read() {
    let mut context = context(Vec::new());
    context.schema_version = SCAN_SCHEMA_VERSION + 1;
    for (name, text) in [
        ("schema", serde_json::to_string(&context).unwrap()),
        ("garbage", "{".to_string()),
    ] {
        let (output, out) = invoke(name, &text);
        assert_eq!(output.status.code(), Some(4), "{name}");
        assert!(!out.join("result.json").exists());
    }
}

#[test]
fn a_control_character_in_a_message_is_escaped() {
    let dir = input("control");
    // The string literal decodes to a path with a line feed.
    let files = [("a.rs", "include!(\"gone\\nx.rs\");\n")];
    let result = run(&context(vec![unit(&dir, "core/b", &files)]), &dir);
    assert_eq!(
        findings(&result, "unsafe"),
        [
            "E-RUST a.rs None /work/vendor/core/b/a.rs:1: include! target /work/vendor/core/b/gone\\u{a}x.rs must be a scanned .rs file inside the feature"
        ]
    );
    let text = String::from_utf8(to_json(&result)).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    fn controls(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::String(text) => text.chars().any(|c| c.is_control() && c != '\t'),
            serde_json::Value::Array(items) => items.iter().any(controls),
            serde_json::Value::Object(fields) => fields.values().any(controls),
            _ => false,
        }
    }
    assert!(!controls(&value), "{text}");
    assert_eq!(lunar_rust::scan::escape("a\tb\u{1b}c"), "a\tb\\u{1b}c");
}

#[test]
fn a_file_name_with_a_backslash_is_read_like_any_other() {
    let dir = input("backslash");
    let files = [("we\\ird.rs", "unsafe {}\n"), ("lib.rs", "fn f() {}\n")];
    let result = run(&context(vec![unit(&dir, "core/b", &files)]), &dir);
    assert!(
        result.units[0].gates.iter().all(|g| g.failure.is_none()),
        "{:?}",
        result.units[0].gates
    );
    let sites = complete(&result.units[0].facts.unsafe_sites);
    let paths: Vec<(&str, usize)> = sites
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.sites.len()))
        .collect();
    assert_eq!(paths, [("lib.rs", 0), ("we\\ird.rs", 1)]);
}

/// The path of `bwrap`, or `None` when the sandbox tests are skipped: without it they fail
/// unless `LUNAR_TEST_SKIP_SANDBOX=1`, as in lunar's own tests.
fn bwrap() -> Option<PathBuf> {
    let found = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("bwrap"))
            .find(|bwrap| bwrap.is_file())
    });
    if found.is_none() && std::env::var("LUNAR_TEST_SKIP_SANDBOX").as_deref() == Ok("1") {
        eprintln!("skipped: bwrap is not in PATH and LUNAR_TEST_SKIP_SANDBOX=1");
        return None;
    }
    Some(found.expect("this test runs the plugin as lunar does and needs bubblewrap (bwrap in PATH), or LUNAR_TEST_SKIP_SANDBOX=1 to skip it"))
}

/// Runs the plugin binary on `context` in a fresh process and run directory, with the copies
/// below `input` at `/lunar/in`, as lunar runs it.
fn invoke_on(bwrap: &Path, name: &str, context: &str, input: &Path) -> Vec<u8> {
    let out = self::input(name);
    let path = out.join("context.json");
    fs::write(&path, context).unwrap();
    let mut command = Command::new(bwrap);
    command
        .env_clear()
        .args(["--unshare-all", "--die-with-parent"]);
    for system in ["/usr", "/lib", "/lib64", "/lib32"] {
        if Path::new(system).exists() {
            command.args(["--ro-bind", system, system]);
        }
    }
    let output = command
        .args(["--ro-bind", BIN, BIN, "--dir", "/lunar", "--ro-bind"])
        .arg(input)
        .arg(SCAN_INPUT_DIR)
        .arg("--bind")
        .arg(&out)
        .arg(&out)
        .arg("--setenv")
        .arg("LUNAR_PLUGIN_CONTEXT")
        .arg(&path)
        .arg("--setenv")
        .arg("LUNAR_PLUGIN_OUT")
        .arg(&out)
        .arg(BIN)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::read(out.join("result.json")).unwrap()
}

#[test]
fn two_processes_give_the_same_result_for_sources_with_facts_and_findings() {
    let Some(bwrap) = bwrap() else {
        return;
    };
    let dir = input("two-processes");
    let files = [
        ("z.rs", "use core::ffi::c_int;\nfn lunar_z() {}\n"),
        ("a/lunar_a.c", "static int lunar_y;\n"),
        (
            "a/x.rs",
            "fn f() {}\nuse kernel::sync::Arc;\nunsafe {}\nlunar::__vendor_hook!(x);\n",
        ),
        (
            "ffi/mod.rs",
            "#![allow(unsafe_code)]\nuse lunar::bindings::x;\nuse lunar::unstable::y;\n",
        ),
        ("m.rs", "include!(\"gone.rs\");\n"),
        ("README.md", ""),
    ];
    let mut a = unit(&dir, "core/a", &files);
    a.boundaries = Some(ScanBoundaries {
        dirs: vec!["ffi".to_string()],
        bindgen: None,
    });
    let context = context(vec![a, unit(&dir, PROVIDER, &files)]);
    let text = serde_json::to_string(&context).unwrap();
    let first = invoke_on(&bwrap, "two-processes-1", &text, &dir);
    let second = invoke_on(&bwrap, "two-processes-2", &text, &dir);
    assert_eq!(first, second);
    assert_eq!(first, to_json(&run(&context, &dir)));
    // The fixture is not empty: every gate with findings has some, and the facts list sites.
    let result: ScanResult = serde_json::from_slice(&first).unwrap();
    for gate in ["unsafe", "kernel-imports", "rust-order", "lunar-prefix"] {
        assert!(!findings(&result, gate).is_empty(), "{gate}");
    }
    let style = complete(&result.units[0].facts.macro_style);
    assert!(!style.violations.is_empty());
    let kernel = complete(&result.units[0].facts.kernel_paths);
    assert!(kernel.files.iter().any(|f| !f.sites.is_empty()));
}
