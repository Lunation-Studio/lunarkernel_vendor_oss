// SPDX-License-Identifier: GPL-2.0

//! The inspect hook end to end: a context and copies of crafted objects below a scratch input
//! directory, and the result of [`run`].

use std::fs;
use std::path::{
    Path,
    PathBuf, //
};

use object::write::{
    Object as WriteObject,
    Relocation,
    Symbol,
    SymbolSection, //
};
use object::{
    Architecture,
    BinaryFormat,
    Endianness,
    RelocationFlags,
    SectionKind,
    SymbolFlags,
    SymbolKind,
    SymbolScope, //
};

use super::exports::tests::{
    object as records_object,
    record,
    SIGNATURE, //
};
use super::hooks::tests::{
    body_object_in,
    probe_object,
    scratch,
    CHECKED_CALL, //
};
use super::hooks::{
    CALL_ROUTES_SECTION,
    CALL_ROUTE_PREFIX,
    EXTERNAL_SECTION,
    INVENTORY_SECTION,
    LOCAL_SECTION, //
};
use super::legacy::tests::{
    image,
    image_without_a_list,
    rodata,
    STRINGS, //
};
use super::*;
use crate::facts::{
    ParamDefault,
    ParamType,
    RustParam, //
};
use crate::generate_protocol::{
    DerivedEntry,
    GlueEntry,
    ObjectGlue, //
};
use crate::inspect_protocol::{
    ByValueUse,
    CallKind,
    DwarfText,
    Generated,
    InspectBuild,
    InspectMode,
    LegacyEntry,
    ValueKind,
    ValueType, //
};
use crate::{
    HookPlugin,
    HookRun,
    ScanRuntime,
    Stage, //
};

const BY_VALUE_C: &str = include_str!("../../tests/fixtures/signatures/by-value-aggregate-c.txt");

const BY_VALUE_RUST: &str =
    include_str!("../../tests/fixtures/signatures/by-value-aggregate-rust.txt");

/// Writes `data` to `name` below `dir`.
fn put(dir: &Path, name: &str, data: &[u8]) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

fn built(id: &str, dir: &str, objects: &[&str], build: InspectBuild) -> InspectUnit {
    InspectUnit {
        id: id.to_string(),
        kind: UnitKind::Built,
        dir: dir.to_string(),
        objects: strings(objects),
        build: Some(build),
        provider: false,
        dwarf: Vec::new(),
    }
}

fn image_unit() -> InspectUnit {
    InspectUnit {
        id: "image".to_string(),
        kind: UnitKind::Image,
        ..InspectUnit::default()
    }
}

fn object(name: &str, sources: &[&str]) -> InspectObject {
    InspectObject {
        name: name.to_string(),
        sources: strings(sources),
        ..InspectObject::default()
    }
}

fn context(units: Vec<InspectUnit>) -> InspectContext {
    InspectContext {
        schema_version: INSPECT_SCHEMA_VERSION,
        stage: Stage::Inspect,
        plugin: HookPlugin {
            name: "lunar-rust".to_string(),
            version: "1.0.0".to_string(),
            dir: PathBuf::from("/lunar/plugin"),
            vendor: Some("lunar".to_string()),
        },
        run: HookRun {
            dir: PathBuf::from("/lunar/run"),
        },
        runtime: ScanRuntime {
            feature: "rust/lunar".to_string(),
            crates: strings(&["lunar", "lunar_core"]),
        },
        mode: InspectMode::Builtin,
        gates: strings(&GATES),
        vmlinux: "kernel/vmlinux".to_string(),
        units,
    }
}

/// The input of three built units and the image: a kCFI mismatch, a bad slot section, and a
/// signature pair that passes a struct by value.
fn input() -> (PathBuf, InspectContext) {
    let dir = scratch("inspect-input");
    put(
        &dir,
        "kernel/vmlinux",
        &image(&rodata(&STRINGS, &[(0, 1), (2, 1), (0, 1)], false)),
    );
    // A local indirect call checks hash 8 against a target whose entry hash is 7.
    let mut code = CHECKED_CALL;
    code[1] = 0x5280_0111;
    let mismatch = body_object_in(
        &["rust_dispatch"],
        &code,
        &[("rust_dispatch", "rust_dispatch")],
        LOCAL_SECTION,
    );
    put(&dir, "units/0/kcfi_main.o", &mismatch);
    put(
        &dir,
        "units/0/sub/slots.o",
        &slots::tests::object(&[b"task_struct.android_oem_data1[5]\0"]),
    );
    put(
        &dir,
        "units/1/a.o",
        &slots::tests::object(&[b"task_struct.android_oem_data1[5]"]),
    );
    put(
        &dir,
        "units/2/c.o",
        &probe_object("lunar_rust_vh_probe_test", None, SymbolKind::Text, None),
    );
    put(
        &dir,
        "units/2/rust.o",
        &probe_object("lunar_rust_vh_test", None, SymbolKind::Text, None),
    );
    put(&dir, "dwarf/2/c.o.txt", BY_VALUE_C.as_bytes());
    put(&dir, "dwarf/2/rust.o.txt", BY_VALUE_RUST.as_bytes());
    let mut pair = built(
        "demo/pair",
        "units/2",
        &["c.o", "rust.o"],
        InspectBuild {
            objects: vec![object("c", &["c.c"])],
        },
    );
    pair.dwarf = vec![
        DwarfText {
            object: "c.o".to_string(),
            text: "dwarf/2/c.o.txt".to_string(),
        },
        DwarfText {
            object: "rust.o".to_string(),
            text: "dwarf/2/rust.o.txt".to_string(),
        },
    ];
    let context = context(vec![
        built(
            "demo/kcfi",
            "units/0",
            &["kcfi_main.o", "sub/slots.o"],
            InspectBuild {
                objects: vec![object("kcfi", &["kcfi_main.rs"])],
            },
        ),
        built("demo/slots", "units/1", &["a.o"], InspectBuild::default()),
        pair,
        image_unit(),
    ]);
    (dir, context)
}

/// Asserts that the three facts of the export gate are unreadable with `chain`.
fn assert_unreadable(facts: &InspectFacts, chain: &[String]) {
    fn unreadable<T>(fact: &Option<Fact<T>>) -> Option<&[String]> {
        match fact {
            Some(Fact::Unreadable { chain }) => Some(chain),
            _ => None,
        }
    }
    assert_eq!(unreadable(&facts.export_records), Some(chain));
    assert_eq!(unreadable(&facts.export_markers), Some(chain));
    assert_eq!(unreadable(&facts.glue_kcfi), Some(chain));
}

fn gate<'a>(unit: &'a InspectUnitResult, id: &str) -> &'a InspectGate {
    unit.gates.iter().find(|gate| gate.gate == id).unwrap()
}

fn complete<T: Clone>(fact: &Option<Fact<T>>) -> T {
    match fact {
        Some(Fact::Complete { value }) => value.clone(),
        other => panic!("not complete: {}", other.is_some()),
    }
}

#[test]
fn every_unit_gets_its_gates_and_facts_in_the_context_order() {
    let (dir, context) = input();
    let result = run(&context, &dir);
    assert_eq!(result.schema_version, INSPECT_SCHEMA_VERSION);
    let ids: Vec<_> = result.units.iter().map(|u| u.id.as_str()).collect();
    assert_eq!(ids, ["demo/kcfi", "demo/slots", "demo/pair", "image"]);
    for unit in &result.units[..3] {
        let gates: Vec<_> = unit.gates.iter().map(|g| g.gate.as_str()).collect();
        assert_eq!(
            gates,
            ["signature", "hooks", "slot-records", "export-records"]
        );
        assert!(unit
            .facts
            .missing(InspectFacts::kinds(UnitKind::Built))
            .is_empty());
        assert!(unit.facts.legacy.is_none());
    }
    let image = &result.units[3];
    assert_eq!(
        image
            .gates
            .iter()
            .map(|g| g.gate.as_str())
            .collect::<Vec<_>>(),
        ["legacy-list"]
    );
    assert!(image
        .facts
        .missing(InspectFacts::kinds(UnitKind::Image))
        .is_empty());
    assert!(image.facts.kcfi.is_none());
    // The result is what result.json holds, and reads back.
    let text = to_json(&result);
    let read: InspectResult = serde_json::from_slice(&text).unwrap();
    assert_eq!(read, result);
    // Two runs give the same bytes.
    assert_eq!(to_json(&run(&context, &dir)), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_kcfi_mismatch_is_a_finding_about_its_object() {
    let (dir, context) = input();
    let result = run(&context, &dir);
    let unit = &result.units[0];
    let hooks = gate(unit, "hooks");
    assert_eq!(hooks.failure, None);
    assert_eq!(
        hooks.findings,
        [InspectFinding {
            code: "kmi.kcfi_mismatch".to_string(),
            object: Some("kcfi_main.o".to_string()),
            message: "rust_dispatch: indirect kCFI mismatch: Rust 0x00000008, reference 0x00000007"
                .to_string(),
        }]
    );
    // The other gates of the unit read on.
    assert_eq!(
        gate(unit, "signature"),
        &InspectGate {
            gate: "signature".to_string(),
            ..InspectGate::default()
        }
    );
    assert_eq!(
        complete(&unit.facts.slot_records).objects,
        [ObjectSlots {
            object: "sub/slots.o".to_string(),
            records: strings(&["task_struct.android_oem_data1[5]"]),
        }]
    );
    assert_eq!(complete(&unit.facts.kcfi).probes, Vec::<String>::new());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bad_slot_section_fails_the_slot_gate_alone() {
    let (dir, context) = input();
    let result = run(&context, &dir);
    let unit = &result.units[1];
    let chain = strings(&[
        "demo/slots: cannot read the slot records of a.o",
        ".rodata.lunar_slots ends in an unterminated record",
    ]);
    assert_eq!(
        gate(unit, "slot-records").failure,
        Some(Failure {
            kind: FailureKind::Malformed,
            chain: chain.clone(),
        })
    );
    assert_eq!(unit.facts.slot_records, Some(Fact::Unreadable { chain }));
    assert_eq!(gate(unit, "hooks").failure, None);
    assert_eq!(complete(&unit.facts.by_value_uses).uses, Vec::new());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_by_value_struct_is_a_fact_for_lunar() {
    let (dir, context) = input();
    let result = run(&context, &dir);
    let unit = &result.units[2];
    assert_eq!(gate(unit, "signature").findings, Vec::new());
    // The gate names every object whose DWARF text it read, in lunar's order.
    let handed: Vec<String> = context.units[2]
        .dwarf
        .iter()
        .map(|d| d.object.clone())
        .collect();
    assert!(!handed.is_empty());
    assert_eq!(complete(&unit.facts.by_value_uses).objects, handed);
    let side = |bytes| ValueType {
        kind: ValueKind::Struct,
        name: "pair".to_string(),
        bytes: Some(bytes),
    };
    assert_eq!(
        complete(&unit.facts.by_value_uses).uses,
        [ByValueUse {
            call: CallKind::Direct,
            at: "hook test parameter 2".to_string(),
            c: side(16),
            rust: side(16),
            c_text: "Named { kind: Struct, name: \"pair\", bytes: Some(16) }".to_string(),
            rust_text: "Named { kind: Struct, name: \"pair\", bytes: Some(16) }".to_string(),
        }]
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_image_has_its_list_or_none() {
    let (dir, context) = input();
    let result = run(&context, &dir);
    let entry = |symbol: &str| LegacyEntry {
        symbol: symbol.to_string(),
        module: "panel_event_notifier".to_string(),
    };
    assert_eq!(
        complete(&result.units[3].facts.legacy),
        LegacyList::Present {
            entries: vec![
                entry("panel_event_notifier_register"),
                entry("panel_event_notifier_unregister"),
                entry("panel_event_notifier_register"),
            ],
        }
    );
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    let result = run(&context, &dir);
    assert_eq!(complete(&result.units[3].facts.legacy), LegacyList::Absent);
    assert_eq!(
        gate(&result.units[3], "legacy-list"),
        &InspectGate {
            gate: "legacy-list".to_string(),
            ..InspectGate::default()
        }
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unreadable_image_fails_the_gates_that_read_it() {
    let (dir, context) = input();
    fs::remove_file(dir.join("kernel/vmlinux")).unwrap();
    let result = run(&context, &dir);
    for unit in &result.units[..3] {
        let failure = gate(unit, "hooks").failure.clone().unwrap();
        assert_eq!(failure.kind, FailureKind::Unreadable);
        assert_eq!(failure.chain[0], "cannot read vmlinux");
        assert!(matches!(unit.facts.kcfi, Some(Fact::Unreadable { .. })));
        assert!(gate(unit, "signature").failure.is_none());
    }
    let failure = gate(&result.units[3], "legacy-list")
        .failure
        .clone()
        .unwrap();
    assert_eq!(failure.kind, FailureKind::Unreadable);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_gate_the_context_does_not_list_is_not_answered() {
    let (dir, mut context) = input();
    context.gates = strings(&["hooks", "legacy-list"]);
    let result = run(&context, &dir);
    for unit in &result.units[..3] {
        assert_eq!(
            unit.gates
                .iter()
                .map(|g| g.gate.as_str())
                .collect::<Vec<_>>(),
            ["hooks"]
        );
        // Every kind of fact is still there.
        assert!(unit
            .facts
            .missing(InspectFacts::kinds(UnitKind::Built))
            .is_empty());
        assert!(unit.notes.iter().all(|note| note.gate == "hooks"));
    }
    context.gates = strings(&["hooks", "later"]);
    let result = run(&context, &dir);
    let later = gate(&result.units[0], "later");
    assert_eq!(later.failure.as_ref().unwrap().kind, FailureKind::Internal);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_unit_without_objects_passes_unless_the_export_gate_needs_one() {
    let dir = scratch("inspect-empty");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    let unit = built("demo/empty", "units/0", &[], InspectBuild::default());
    let result = run(&context(vec![unit]), &dir);
    let unit = &result.units[0];
    assert!(unit
        .gates
        .iter()
        .all(|g| g.failure.is_none() && g.findings.is_empty()));
    assert_eq!(complete(&unit.facts.kcfi).probes, Vec::<String>::new());
    assert_eq!(complete(&unit.facts.slot_records).objects, Vec::new());
    assert_eq!(
        complete(&unit.facts.export_records),
        ExportRecords::default()
    );
    assert_eq!(
        complete(&unit.facts.export_markers),
        ExportMarkers::default()
    );
    assert_eq!(complete(&unit.facts.glue_kcfi), GlueKcfi::default());
    // A Rust root without its object is not a pass of the export gate.
    let unit = built(
        "demo/empty",
        "units/0",
        &[],
        InspectBuild {
            objects: vec![object("demo", &["demo_main.rs"])],
        },
    );
    let result = run(&context(vec![unit]), &dir);
    let unit = &result.units[0];
    for gate in &unit.gates[..3] {
        assert!(gate.failure.is_none() && gate.findings.is_empty());
    }
    let chain = strings(&["cannot read demo_main.o", "lunar did not copy it"]);
    assert_eq!(
        gate(unit, "export-records").failure,
        Some(Failure {
            kind: FailureKind::Unreadable,
            chain: chain.clone(),
        })
    );
    assert_unreadable(&unit.facts, &chain);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn notes_name_their_gate_and_object() {
    let dir = scratch("inspect-notes");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    let code = CHECKED_CALL;
    put(
        &dir,
        "units/0/demo_main.o",
        &body_object_in(
            &["rust_dispatch"],
            &code,
            &[("rust_dispatch", "rust_dispatch")],
            LOCAL_SECTION,
        ),
    );
    let mut unit = built(
        "demo/notes",
        "units/0",
        &["demo_main.o"],
        InspectBuild {
            objects: vec![object("demo", &["demo_main.rs"])],
        },
    );
    let result = run(&context(vec![unit.clone()]), &dir);
    let note = |text: &str| InspectNote {
        gate: "hooks".to_string(),
        object: Some("demo_main.o".to_string()),
        text: text.to_string(),
    };
    assert_eq!(
        result.units[0].notes,
        [
            note("rust_dispatch: indirect kCFI = local rust_dispatch PASS"),
            note("independent indirect coverage PASS (1 branches, 1 named routes)"),
        ]
    );
    // The runtime provider skips the indirect pass of its Rust roots.
    unit.provider = true;
    let result = run(&context(vec![unit]), &dir);
    assert!(result.units[0].notes.is_empty());
    fs::remove_dir_all(dir).unwrap();
}

// Each gate fails when an ABI producer's
// evidence is missing or broken, rather than reporting less.

#[test]
fn a_probe_without_its_record_fails_the_hook_gate() {
    let dir = scratch("inspect-probe");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    put(
        &dir,
        "units/0/x.ko",
        &probe_object(
            "lunar_hook.android_vh_test.sample",
            Some(7),
            SymbolKind::Text,
            None,
        ),
    );
    let result = run(
        &context(vec![built(
            "demo/x",
            "units/0",
            &["x.ko"],
            InspectBuild::default(),
        )]),
        &dir,
    );
    let failure = gate(&result.units[0], "hooks").failure.clone().unwrap();
    assert_eq!(failure.kind, FailureKind::Malformed);
    assert_eq!(
        failure.chain,
        [
            "feature demo/x kCFI hook gate",
            "lunar_hook.android_vh_test.sample: missing .rodata..lunar_kcfi inventory record",
        ]
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unchecked_indirect_call_fails_the_hook_gate() {
    let dir = scratch("inspect-unchecked");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    put(
        &dir,
        "units/0/demo_main.o",
        &body_object_in(&["thunk"], &[0xd63f_0100], &[], EXTERNAL_SECTION),
    );
    let unit = built(
        "demo/x",
        "units/0",
        &["demo_main.o"],
        InspectBuild {
            objects: vec![object("demo", &["demo_main.rs"])],
        },
    );
    let result = run(&context(vec![unit]), &dir);
    let failure = gate(&result.units[0], "hooks").failure.clone().unwrap();
    assert!(
        failure.chain[0].contains("unchecked indirect call"),
        "{failure:?}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bridge_without_dwarf_fails_and_a_missing_half_is_a_finding() {
    let dir = scratch("inspect-dwarf");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    put(
        &dir,
        "units/0/rust.o",
        &probe_object("lunar_rust_vh_test", None, SymbolKind::Text, None),
    );
    put(&dir, "dwarf/0/rust.o.txt", b"");
    let mut unit = built("demo/x", "units/0", &["rust.o"], InspectBuild::default());
    unit.dwarf = vec![DwarfText {
        object: "rust.o".to_string(),
        text: "dwarf/0/rust.o.txt".to_string(),
    }];
    let result = run(&context(vec![unit.clone()]), &dir);
    let failure = gate(&result.units[0], "signature").failure.clone().unwrap();
    assert_eq!(failure.kind, FailureKind::Malformed);
    assert_eq!(
        failure.chain,
        [
            "signature check of rust.o",
            "lunar_rust_vh_test: defined bridge has no mappable DWARF signature; enable full DWARF debug information",
        ]
    );
    assert!(matches!(
        result.units[0].facts.by_value_uses,
        Some(Fact::Unreadable { .. })
    ));
    put(&dir, "dwarf/0/rust.o.txt", BY_VALUE_RUST.as_bytes());
    let result = run(&context(vec![unit.clone()]), &dir);
    assert_eq!(
        gate(&result.units[0], "signature").findings,
        [InspectFinding {
            code: "kmi.signature_mismatch".to_string(),
            object: None,
            message: "hook test: missing C probe DWARF".to_string(),
        }]
    );
    // A DWARF text that lunar did not copy cannot be read.
    fs::remove_file(dir.join("dwarf/0/rust.o.txt")).unwrap();
    let result = run(&context(vec![unit]), &dir);
    let failure = gate(&result.units[0], "signature").failure.clone().unwrap();
    assert_eq!(failure.kind, FailureKind::Unreadable);
    assert_eq!(
        &failure.chain[..2],
        [
            "signature check of rust.o",
            "cannot read dwarf/0/rust.o.txt"
        ]
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_object_with_records_is_reported() {
    let dir = scratch("inspect-slots");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    let record = b"task_struct.android_oem_data1[5]\0";
    put(&dir, "units/0/a.o", &slots::tests::object(&[record]));
    put(
        &dir,
        "units/0/nested/b.ko",
        &slots::tests::object(&[record]),
    );
    put(&dir, "units/0/plain.o", &slots::tests::object(&[]));
    let unit = built(
        "demo/x",
        "units/0",
        &["a.o", "nested/b.ko", "plain.o"],
        InspectBuild::default(),
    );
    let result = run(&context(vec![unit]), &dir);
    let objects: Vec<_> = complete(&result.units[0].facts.slot_records)
        .objects
        .into_iter()
        .map(|o| o.object)
        .collect();
    assert_eq!(objects, ["a.o", "nested/b.ko"]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_list_with_one_boundary_fails_the_legacy_gate() {
    let dir = scratch("inspect-legacy");
    let mut list = rodata(&STRINGS, &[(0, 1)], false);
    list.symbols.pop();
    put(&dir, "kernel/vmlinux", &image(&list));
    let result = run(&context(vec![image_unit()]), &dir);
    let failure = gate(&result.units[0], "legacy-list")
        .failure
        .clone()
        .unwrap();
    assert_eq!(failure.kind, FailureKind::Malformed);
    assert!(failure.chain[0].contains("only one of"), "{failure:?}");
    assert!(matches!(
        result.units[0].facts.legacy,
        Some(Fact::Unreadable { .. })
    ));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn objects_outside_the_list_and_links_are_not_read() {
    let dir = scratch("inspect-links");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    put(&dir, "secret", b"key");
    fs::create_dir_all(dir.join("units/0")).unwrap();
    std::os::unix::fs::symlink(dir.join("secret"), dir.join("units/0/a.o")).unwrap();
    let unit = built("demo/x", "units/0", &["a.o"], InspectBuild::default());
    let result = run(&context(vec![unit]), &dir);
    let failure = gate(&result.units[0], "slot-records")
        .failure
        .clone()
        .unwrap();
    assert_eq!(failure.kind, FailureKind::Unreadable);
    assert_eq!(failure.chain, ["cannot read a.o", "not a regular file"]);
    let unit = built("demo/x", "../units/0", &["a.o"], InspectBuild::default());
    let result = run(&context(vec![unit]), &dir);
    let failure = gate(&result.units[0], "hooks").failure.clone().unwrap();
    assert_eq!(failure.kind, FailureKind::Unreadable);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn messages_are_escaped_and_bounded() {
    assert_eq!(bounded("a\u{1b}b\tc"), "a\\u{1b}b\tc");
    let long = "é".repeat(INSPECT_TEXT_LIMIT);
    let cut = bounded(&long);
    assert!(cut.len() <= INSPECT_TEXT_LIMIT && cut.ends_with("..."));
}

/// The text of the list `key = [ ... ]` that follows `after` in `text`.
fn list<'a>(text: &'a str, after: &str, key: &str) -> Vec<&'a str> {
    let start = text.find(after).unwrap();
    let rest = &text[start..];
    let open = rest.find(&format!("{key} = [")).unwrap();
    let rest = &rest[open..];
    let close = rest.find(']').unwrap();
    rest[..close]
        .lines()
        .skip(1)
        .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
        .filter(|line| !line.is_empty())
        .collect()
}

// Guard: every section and symbol prefix that the gates read is a marker of plugin.toml, so
// that lunar sees a unit with lunar ABI evidence where the plugin does not run.
#[test]
fn the_markers_cover_what_the_gates_read() {
    let manifest = include_str!("../../plugin.toml");
    let inspect = &manifest[manifest.find("\n[inspect]").unwrap()..];
    let sections = list(inspect, "objects = {", "sections");
    let symbols = list(inspect, "objects = {", "symbols");
    let image = list(inspect, "image = {", "symbols");
    let dwarf = list(inspect, "dwarf = {", "symbols");
    for section in [
        slots::SECTION,
        INVENTORY_SECTION,
        EXTERNAL_SECTION,
        LOCAL_SECTION,
        CALL_ROUTES_SECTION,
        ".rodata..lunar_indirect",
        legacy::SECTION,
        exports::SECTION,
        glue::DATA_LAYOUT,
        glue::RWLOCK_LAYOUT,
    ] {
        assert!(sections.contains(&section), "{section}");
    }
    let prefixed = |name: &str, markers: &[&str]| markers.iter().any(|m| name.starts_with(m));
    // The hook gate refuses any symbol with one of its candidate prefixes that has no record,
    // so the markers cover those prefixes whole.
    for name in [
        "lunar_hook.",
        "lunar_param.",
        "lunar_callback.",
        CALL_ROUTE_PREFIX,
        "lunar_indirect.",
        "lunar_indirect_record.",
        signature::HOOK,
        signature::EXPORT,
        signature::NATIVE_EXPORT,
    ] {
        assert!(prefixed(name, &symbols), "{name}");
    }
    // The export gate reads the Rust bridges that glue units call and the hook bridges of the
    // glue's vendor hooks.
    for name in ["lunar_rust_export_get", "lunar_rust_vh_tick"] {
        assert!(prefixed(name, &symbols), "{name}");
    }
    for name in [legacy::START, legacy::STOP] {
        assert!(prefixed(name, &image), "{name}");
    }
    for name in [signature::HOOK, signature::EXPORT, signature::NATIVE_EXPORT] {
        assert!(dwarf.contains(&name), "{name}");
    }
    assert!(dwarf.iter().all(|d| symbols.contains(d)));
    for markers in [&sections, &symbols, &image, &dwarf] {
        assert!(!markers.is_empty());
        assert!(markers.windows(2).all(|w| w[0] < w[1]), "{markers:?}");
    }
}

// The gates plugin.toml declares are those this plugin answers.
#[test]
fn plugin_toml_declares_the_inspect_gates() {
    let manifest = include_str!("../../plugin.toml");
    let gates = &manifest[manifest.find("\ninspect = [").unwrap()..];
    let gates = &gates[..gates.find("\n]").unwrap()];
    let ids: Vec<_> = gates
        .lines()
        .filter_map(|line| line.trim().strip_prefix("id = \""))
        .map(|id| id.trim_end_matches("\","))
        .collect();
    assert_eq!(ids, GATES);
    assert!(manifest.contains("  \"inspect\",\n]"));
}

/// An arm64 object with each function of `functions`, global and behind the kCFI type word 7,
/// whose first instruction calls the target of the function when it has one, and the data
/// symbols `data`.
fn functions_object(
    functions: &[(&str, &[u32], Option<&str>)],
    data: &[&str],
) -> WriteObject<'static> {
    let mut obj = WriteObject::new(BinaryFormat::Elf, Architecture::Aarch64, Endianness::Little);
    let text = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
    let symbol = |name: &str, value: u64, size: u64, kind, section| Symbol {
        name: name.as_bytes().to_vec(),
        value,
        size,
        kind,
        scope: SymbolScope::Linkage,
        weak: false,
        section,
        flags: SymbolFlags::None,
    };
    for (n, &(name, code, call)) in functions.iter().enumerate() {
        let at = obj.append_section_data(text, &7u32.to_le_bytes(), 4);
        let words: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
        obj.append_section_data(text, &words, 4);
        let size = u64::try_from(words.len()).unwrap();
        let section = SymbolSection::Section(text);
        for (label, offset) in [(format!("$d.{n}"), at), (format!("$x.{n}"), at + 4)] {
            obj.add_symbol(symbol(&label, offset, 0, SymbolKind::Label, section));
        }
        obj.add_symbol(symbol(name, at + 4, size, SymbolKind::Text, section));
        if let Some(target) = call {
            let target = obj.add_symbol(symbol(
                target,
                0,
                0,
                SymbolKind::Text,
                SymbolSection::Undefined,
            ));
            obj.add_relocation(
                text,
                Relocation {
                    offset: at + 4,
                    symbol: target,
                    addend: 0,
                    flags: RelocationFlags::Elf {
                        r_type: object::elf::R_AARCH64_CALL26,
                    },
                },
            )
            .unwrap();
        }
    }
    let section = obj.add_section(Vec::new(), b".data".to_vec(), SectionKind::Data);
    for name in data {
        let at = obj.append_section_data(section, &[0; 8], 8);
        obj.add_symbol(symbol(
            name,
            at,
            8,
            SymbolKind::Data,
            SymbolSection::Section(section),
        ));
    }
    obj
}

/// Adds the descriptor of the builtin `int` parameter `label` with the permission `perm` to
/// `obj`, with its storage starting at `initial`.
fn add_param(obj: &mut WriteObject<'static>, label: &str, perm: u16, initial: u8) {
    let storage = obj.add_section(Vec::new(), b".data.param".to_vec(), SectionKind::Data);
    obj.append_section_data(storage, &[initial, 0, 0, 0], 4);
    let strings = obj.add_section(Vec::new(), b".rodata".to_vec(), SectionKind::ReadOnlyData);
    let at = obj.append_section_data(strings, format!("{label}\0").as_bytes(), 1);
    let params = obj.add_section(Vec::new(), b"__param".to_vec(), SectionKind::Data);
    let mut descriptor = [0; 40];
    descriptor[24..26].copy_from_slice(&perm.to_le_bytes());
    descriptor[26] = 0xff;
    obj.append_section_data(params, &descriptor, 8);
    let ops = obj.add_symbol(Symbol {
        name: b"param_ops_int".to_vec(),
        value: 0,
        size: 0,
        kind: SymbolKind::Data,
        scope: SymbolScope::Linkage,
        weak: false,
        section: SymbolSection::Undefined,
        flags: SymbolFlags::None,
    });
    let label = obj.section_symbol(strings);
    let storage = obj.section_symbol(storage);
    for (offset, symbol, addend) in [
        (0, label, i64::try_from(at).unwrap()),
        (16, ops, 0),
        (32, storage, 0),
    ] {
        obj.add_relocation(
            params,
            Relocation {
                offset,
                symbol,
                addend,
                flags: RelocationFlags::Elf {
                    r_type: object::elf::R_AARCH64_ABS64,
                },
            },
        )
        .unwrap();
    }
}

/// A `bl` to a relocated target, then `ret`.
const BRIDGE: [u32; 2] = [0x9400_0000, 0xd65f_03c0];

/// The glue object `glued`: an export, an indirect call and a native function, with a
/// parameter.
fn glued() -> InspectObject {
    let entry = |entry| DerivedEntry {
        entry,
        header: Some("include/glued.h".to_string()),
        target_header: None,
    };
    InspectObject {
        name: "glued".to_string(),
        sources: strings(&["glued.rs"]),
        generated: strings(&["glued_glue.gen.c"]),
        glue: true,
        exports: false,
        derived_glue: Some(ObjectGlue {
            entries: vec![
                entry(GlueEntry::Export {
                    prototype: "int glued_get(int level)".to_string(),
                    gpl: true,
                    namespace: String::new(),
                }),
                entry(GlueEntry::Indirect {
                    prototype: "int glued_call(handler_t fn, int value)".to_string(),
                    args: None,
                    targets: strings(&["rust_target"]),
                }),
                entry(GlueEntry::Native {
                    prototype: "notifier_fn_t rust_notify".to_string(),
                }),
            ],
            helpers: Vec::new(),
        }),
        params: vec![RustParam {
            name: "level".to_string(),
            kind: Some(ParamType::Int),
            perm: Some(0o644),
            perm_unread: None,
            default: Some(ParamDefault::Integer(3)),
            descriptions: strings(&["the level"]),
            written: "int".to_string(),
            line: 7,
            prefix: Some("glued".to_string()),
            symbol: None,
            conditional: false,
            array: false,
        }],
    }
}

/// The objects of the glue feature: the glue unit's and the Rust one.
fn glue_objects(dir: &Path, bridge: bool, initial: u8, native: bool) {
    let call = bridge.then_some("lunar_rust_export_glued_get");
    let unit = functions_object(
        &[
            ("glued_get", &BRIDGE, call),
            ("glued_call", &CHECKED_CALL, None),
        ],
        &["__export_symbol_glued_get"],
    );
    put(dir, "units/1/glued_glue.gen.o", &unit.write().unwrap());
    let ret: &[u32] = &[0xd65f_03c0];
    let mut functions = vec![("lunar_rust_export_glued_get", ret, None)];
    if native {
        functions.push(("rust_notify", ret, None));
    }
    let mut rust = functions_object(&functions, &[]);
    add_param(&mut rust, "glued.level", 0o644, initial);
    put(dir, "units/1/glued.o", &rust.write().unwrap());
}

/// A native feature with two exports and a glue feature, as the golden context has them.
fn export_input() -> (PathBuf, InspectContext) {
    let dir = scratch("inspect-exports");
    put(&dir, "kernel/vmlinux", &image_without_a_list());
    let records = [record("a", true, SIGNATURE), record("b", false, SIGNATURE)].concat();
    put(
        &dir,
        "units/0/walt_main.o",
        &records_object(&[&records], &[]),
    );
    put(
        &dir,
        "units/0/lunar_exports.gen.o",
        &records_object(
            &[],
            &[
                ("__export_symbol_b", true),
                ("__export_symbol_a", true),
                ("__export_symbol_c", false),
            ],
        ),
    );
    glue_objects(&dir, true, 3, true);
    let mut walt = object("walt", &["walt.c", "walt_main.rs"]);
    walt.generated = strings(&["lunar_exports.gen.c"]);
    walt.exports = true;
    let context = context(vec![
        built(
            "demo/native",
            "units/0",
            &["lunar_exports.gen.o", "walt_main.o"],
            InspectBuild {
                objects: vec![walt],
            },
        ),
        built(
            "demo/glued",
            "units/1",
            &["glued.o", "glued_glue.gen.o"],
            InspectBuild {
                objects: vec![glued()],
            },
        ),
        image_unit(),
    ]);
    (dir, context)
}

#[test]
fn a_native_and_a_glue_feature_have_their_export_facts() {
    let (dir, context) = export_input();
    let result = run(&context, &dir);
    for unit in &result.units[..2] {
        assert_eq!(
            gate(unit, "export-records"),
            &InspectGate {
                gate: "export-records".to_string(),
                ..InspectGate::default()
            }
        );
        assert!(unit.notes.iter().all(|note| note.gate != "export-records"));
    }
    let native = &result.units[0];
    let records = complete(&native.facts.export_records);
    assert_eq!(records.objects, ["walt_main.o"]);
    assert_eq!(
        records
            .records
            .iter()
            .map(|r| (r.object.as_str(), r.name.as_str(), r.gpl))
            .collect::<Vec<_>>(),
        [("walt_main.o", "a", true), ("walt_main.o", "b", false)]
    );
    assert_eq!(
        complete(&native.facts.export_markers).objects,
        [ObjectMarkers {
            object: "walt".to_string(),
            kind: Generated::Native,
            file: "lunar_exports.gen.o".to_string(),
            names: strings(&["a", "b"]),
        }]
    );
    assert_eq!(complete(&native.facts.glue_kcfi), GlueKcfi::default());
    let glue = &result.units[1];
    // A feature with glue has no native export records.
    assert_eq!(
        complete(&glue.facts.export_records),
        ExportRecords::default()
    );
    assert_eq!(
        complete(&glue.facts.export_markers).objects,
        [ObjectMarkers {
            object: "glued".to_string(),
            kind: Generated::Glue,
            file: "glued_glue.gen.o".to_string(),
            names: strings(&["glued_get"]),
        }]
    );
    let owners = complete(&glue.facts.glue_kcfi).owners;
    assert_eq!(owners.len(), 1);
    let owner = &owners[0];
    assert_eq!(owner.owner, "glued");
    assert_eq!(owner.names, ["glued_call", "glued_get", "rust_notify"]);
    assert_eq!(
        owner.indirect,
        [IndirectCall {
            name: "glued_call".to_string(),
            targets: strings(&["rust_target"]),
        }]
    );
    // The glue unit's functions, then the native ones of the Rust object.
    assert_eq!(
        owner
            .functions
            .iter()
            .map(|f| (f.name.as_str(), f.offset, f.prefix_hash))
            .collect::<Vec<_>>(),
        [
            ("glued_get", 4, Some(7)),
            ("glued_call", 16, Some(7)),
            ("rust_notify", 12, Some(7)),
        ]
    );
    assert!(owner.functions.iter().all(|f| f.section == ".text"));
    assert_eq!(owner.functions[0].calls, Vec::new());
    assert_eq!(
        owner.functions[1].calls,
        [CheckedCall {
            offset: 24,
            hash: 7,
        }]
    );
    assert_eq!(
        owner.branches,
        [Branch {
            section: ".text".to_string(),
            offset: 40,
        }]
    );
    // The result reads back.
    let read: InspectResult = serde_json::from_slice(&to_json(&result)).unwrap();
    assert_eq!(read, result);
    fs::remove_dir_all(dir).unwrap();
}

// Guard: every generated member that lunar names for an object is read, the trace unit that
// generate adds to the first object too, so a marker in it reaches lunar.
#[test]
fn every_generated_member_of_a_glue_object_has_its_markers() {
    let (dir, mut context) = export_input();
    put(
        &dir,
        "units/1/lunar_traces.gen.o",
        &records_object(&[], &[("__export_symbol_stray", true)]),
    );
    let unit = &mut context.units[1];
    unit.objects = strings(&["glued.o", "glued_glue.gen.o", "lunar_traces.gen.o"]);
    let build = unit.build.as_mut().unwrap();
    build.objects[0]
        .generated
        .push("lunar_traces.gen.c".to_string());
    let result = run(&context, &dir);
    let unit = &result.units[1];
    assert_eq!(gate(unit, "export-records").failure, None);
    let marked = |file: &str, names: &[&str]| ObjectMarkers {
        object: "glued".to_string(),
        kind: Generated::Glue,
        file: file.to_string(),
        names: strings(names),
    };
    assert_eq!(
        complete(&unit.facts.export_markers).objects,
        [
            marked("glued_glue.gen.o", &["glued_get"]),
            marked("lunar_traces.gen.o", &["stray"]),
        ]
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn records_of_every_root_are_reported_with_duplicates() {
    let (dir, mut context) = export_input();
    let twice = [record("a", true, SIGNATURE), record("a", true, SIGNATURE)].concat();
    put(&dir, "units/0/sub/more.o", &records_object(&[&twice], &[]));
    // With two objects, generate names the unit after the exporting object.
    fs::rename(
        dir.join("units/0/lunar_exports.gen.o"),
        dir.join("units/0/walt_exports.gen.o"),
    )
    .unwrap();
    let unit = &mut context.units[0];
    unit.objects = strings(&["sub/more.o", "walt_exports.gen.o", "walt_main.o"]);
    let build = unit.build.as_mut().unwrap();
    build.objects[0].sources.push("sub/more.rs".to_string());
    build.objects[0].generated = strings(&["walt_exports.gen.c"]);
    build.objects.push(object("other", &["walt_main.rs"]));
    let result = run(&context, &dir);
    let unit = &result.units[0];
    assert_eq!(gate(unit, "export-records").failure, None);
    let records = complete(&unit.facts.export_records);
    assert_eq!(
        records.objects,
        ["walt_main.o", "sub/more.o", "walt_main.o"]
    );
    let found: Vec<_> = records
        .records
        .iter()
        .map(|r| (r.object.as_str(), r.name.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("walt_main.o", "a"),
            ("walt_main.o", "b"),
            ("sub/more.o", "a"),
            ("sub/more.o", "a"),
            ("walt_main.o", "a"),
            ("walt_main.o", "b"),
        ]
    );
    assert_eq!(
        complete(&unit.facts.export_markers).objects[0].file,
        "walt_exports.gen.o"
    );
    fs::remove_dir_all(dir).unwrap();
}

// Guard: a record, marker or glue object that cannot be read or parsed makes the three facts
// unreadable, and a bad record malformed.
#[test]
fn an_export_input_that_cannot_be_read_fails_the_gate() {
    let (dir, context) = export_input();
    let mut missing = context.clone();
    missing.units[1].objects = strings(&["glued.o"]);
    let result = run(&missing, &dir);
    let unit = &result.units[1];
    let chain = strings(&["cannot read glued_glue.gen.o", "lunar did not copy it"]);
    assert_eq!(
        gate(unit, "export-records").failure,
        Some(Failure {
            kind: FailureKind::Unreadable,
            chain: chain.clone(),
        })
    );
    assert_unreadable(&unit.facts, &chain);
    assert_eq!(gate(unit, "slot-records").failure, None);
    put(&dir, "units/0/lunar_exports.gen.o", b"not an object");
    let result = run(&context, &dir);
    let failure = gate(&result.units[0], "export-records")
        .failure
        .clone()
        .unwrap();
    assert_eq!(failure.kind, FailureKind::Unreadable);
    assert_eq!(failure.chain[0], "cannot read lunar_exports.gen.o");
    let mut cut = record("a", true, SIGNATURE);
    cut.pop();
    put(&dir, "units/0/walt_main.o", &records_object(&[&cut], &[]));
    let result = run(&context, &dir);
    let unit = &result.units[0];
    let chain = strings(&["unterminated export record"]);
    assert_eq!(
        gate(unit, "export-records").failure,
        Some(Failure {
            kind: FailureKind::Malformed,
            chain: chain.clone(),
        })
    );
    assert_unreadable(&unit.facts, &chain);
    let mut underived = context.clone();
    underived.units[1].build.as_mut().unwrap().objects[0].derived_glue = None;
    let result = run(&underived, &dir);
    let failure = gate(&result.units[1], "export-records")
        .failure
        .clone()
        .unwrap();
    assert_eq!(
        failure.chain,
        ["glued: object glue was not derived from the feature's sources"]
    );
    fs::remove_dir_all(dir).unwrap();
}

// Guard: a failed glue check fails the gate as malformed, and lunar still gets every fact.
#[test]
fn a_failed_glue_check_keeps_the_facts() {
    let (dir, mut context) = export_input();
    let failed = |context: &InspectContext| {
        let result = run(context, &dir);
        let unit = &result.units[1];
        assert!(complete(&unit.facts.glue_kcfi).owners.len() == 1);
        assert!(!complete(&unit.facts.export_markers).objects.is_empty());
        complete(&unit.facts.export_records);
        let failure = gate(unit, "export-records").failure.clone().unwrap();
        assert_eq!(failure.kind, FailureKind::Malformed);
        failure.chain
    };
    glue_objects(&dir, false, 3, true);
    assert_eq!(
        failed(&context),
        ["glued_get: compiled C bridge calls [], expected lunar_rust_export_glued_get"]
    );
    glue_objects(&dir, true, 4, true);
    assert_eq!(
        failed(&context),
        ["level: the parameter storage starts as [04, 00, 00, 00], not the source's default"]
    );
    // A native function that only the glue unit defines is not read from the Rust object.
    glue_objects(&dir, true, 3, false);
    assert_eq!(
        failed(&context),
        ["missing Rust function rust_notify in owning leaf"]
    );
    let result = run(&context, &dir);
    let owner = &complete(&result.units[1].facts.glue_kcfi).owners[0];
    assert!(owner.functions.iter().all(|f| f.name != "rust_notify"));
    // The module pass wants the descriptor of a module parameter.
    glue_objects(&dir, true, 3, true);
    context.mode = InspectMode::Module;
    assert_eq!(
        failed(&context),
        ["level: missing Rust parameter descriptor for level"]
    );
    fs::remove_dir_all(dir).unwrap();
}
