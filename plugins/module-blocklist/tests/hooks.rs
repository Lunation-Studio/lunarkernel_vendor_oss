// SPDX-License-Identifier: GPL-2.0

//! Runs the plugin binary as lunar does on the contexts of
//! `tests/fixtures/<case>/context.json` and compares its `result.json`
//! with the expected one next to the context.

use std::fs;
use std::io::Write;
use std::path::{
    Path,
    PathBuf, //
};
use std::process::{
    Command,
    Stdio, //
};

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_module-blocklist");

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn run_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn every_fixture_context_gets_its_expected_result() {
    let mut cases: Vec<PathBuf> = fs::read_dir(fixtures())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    cases.sort();
    assert!(cases.len() >= 10, "{cases:?}");
    for case in cases {
        let name = case.file_name().unwrap().to_str().unwrap().to_string();
        let out = run_dir(&name);
        let status = Command::new(BIN)
            .env_clear()
            .env("LUNAR_PLUGIN_CONTEXT", case.join("context.json"))
            .env("LUNAR_PLUGIN_OUT", &out)
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "{name}: {status}");
        assert_eq!(
            read_json(&out.join("result.json")),
            read_json(&case.join("result.json")),
            "{name}"
        );
    }
}

#[test]
fn the_context_may_come_on_stdin_and_the_result_go_to_the_run_directory() {
    let out = run_dir("stdin");
    let mut context = read_json(&fixtures().join("plan-block/context.json"));
    context["run"]["dir"] = Value::String(out.display().to_string());
    let mut child = Command::new(BIN)
        .env_clear()
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(context.to_string().as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(
        read_json(&out.join("result.json")),
        read_json(&fixtures().join("plan-block/result.json"))
    );
}

#[test]
fn an_unknown_stage_or_schema_is_rejected_and_a_broken_context_fails() {
    let out = run_dir("unknown");
    let context = out.join("context.json");
    for (text, error) in [
        (
            r#"{"schema_version": 2, "stage": "later"}"#,
            "unknown stage",
        ),
        (
            r#"{"schema_version": 3, "stage": "plan"}"#,
            "schema_version 3",
        ),
    ] {
        fs::write(&context, text).unwrap();
        let status = Command::new(BIN)
            .env_clear()
            .env("LUNAR_PLUGIN_CONTEXT", &context)
            .env("LUNAR_PLUGIN_OUT", &out)
            .status()
            .unwrap();
        assert!(status.success());
        let result = read_json(&out.join("result.json"));
        assert!(
            result["errors"][0].as_str().unwrap().contains(error),
            "{result}"
        );
    }
    fs::write(&context, "{").unwrap();
    let output = Command::new(BIN)
        .env_clear()
        .env("LUNAR_PLUGIN_CONTEXT", &context)
        .env("LUNAR_PLUGIN_OUT", &out)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid context"));
}
