// SPDX-License-Identifier: GPL-2.0

//! Runs the plugin as lunar does and compares its output with the build-tree goldens.

use std::fs;
use std::io::Write;
use std::path::{
    Path,
    PathBuf, //
};
use std::process::{
    Command,
    Output,
    Stdio, //
};

use serde::Deserialize;
use serde_json::json;
use serde_json::value::{
    RawValue,
    Value, //
};

const BIN: &str = env!("CARGO_BIN_EXE_module-swap");
const FILES: [&str; 2] = ["generated_blobs.S", "generated_table.h"];

fn tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn case(name: &str) -> PathBuf {
    tests().join("golden").join(name)
}

fn run_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn invoke(out: &Path, context: &Value) -> Output {
    let path = out.join("context.json");
    fs::write(&path, context.to_string()).unwrap();
    Command::new(BIN)
        .env_clear()
        .env("LUNAR_PLUGIN_CONTEXT", path)
        .env("LUNAR_PLUGIN_OUT", out)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn result(out: &Path, output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}: {}",
        out.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    read_json(&out.join("result.json"))
}

fn failed(out: &Path, output: Output, message: &str) {
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(message), "{}: {stderr:?}", out.display());
    assert!(!out.join("result.json").exists());
}

#[derive(Deserialize)]
struct Log<'a> {
    #[serde(borrow)]
    groups: Vec<LogGroup<'a>>,
    swap: &'a RawValue,
}

#[derive(Deserialize)]
struct LogGroup<'a> {
    id: &'a str,
    name: &'a str,
    checks: &'a RawValue,
}

fn unnest(value: &RawValue, indent: &str) -> String {
    let mut lines = value.get().lines();
    let mut text = lines.next().unwrap().to_string();
    for line in lines {
        text.push('\n');
        text.push_str(line.strip_prefix(indent).unwrap());
    }
    text
}

fn assert_log(out: &Path, expected: &Path, context: &Value) {
    let text = fs::read_to_string(out.join("log.json")).unwrap();
    let log: Log<'_> = serde_json::from_str(&text).unwrap();
    let groups = context["groups"].as_array().unwrap();
    assert_eq!(log.groups.len(), groups.len(), "{}", expected.display());
    let checks: Vec<_> = log
        .groups
        .iter()
        .zip(groups)
        .map(|(group, declared)| {
            assert_eq!(group.id, declared["id"]);
            assert_eq!(group.name, declared["name"]);
            format!("  {}", unnest(group.checks, "    "))
        })
        .collect();
    assert_eq!(
        format!("[\n{}\n]\n", checks.join(",\n")),
        fs::read_to_string(expected.join("checks.json")).unwrap(),
        "{}",
        expected.display()
    );
    assert_eq!(
        unnest(log.swap, "  ") + "\n",
        fs::read_to_string(expected.join("records.json")).unwrap(),
        "{}",
        expected.display()
    );
}

fn assert_render(out: &Path, expected: &Path, feature: &str) {
    for file in FILES {
        assert_eq!(
            fs::read(out.join("files").join(feature).join(file)).unwrap(),
            fs::read(expected.join(file)).unwrap(),
            "{}/{file}",
            expected.display()
        );
    }
}

fn expected_errors(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap();
    let mut lines = text.lines();
    let Some(summary) = lines.next() else {
        return Vec::new();
    };
    let mut errors: Vec<_> = lines
        .map(|line| line.strip_prefix("  ").unwrap().to_string())
        .collect();
    errors.push(
        summary
            .strip_suffix(':')
            .unwrap()
            .replace("module-groups.json", "module-swap.embed-2.json"),
    );
    errors
}

fn assert_round_two(name: &str) {
    let case = case(name);
    let out = run_dir(name);
    let context = read_json(&case.join("context.json"));
    let facts = if name == "synthetic" {
        let fixture = tests().join("fixtures/facts.json");
        assert_eq!(
            fs::read(&fixture).unwrap(),
            fs::read(case.join("facts.json")).unwrap()
        );
        fixture
    } else {
        case.join("facts.json")
    };
    fs::copy(facts, out.join("facts.json")).unwrap();
    let result = result(&out, invoke(&out, &context));
    let expected = case.join("expected");
    assert_log(&out, &expected, &context);
    let mut errors = expected_errors(&expected.join("errors.txt"));
    if matches!(name, "a_consistent_group_passes" | "crc_ipam_report_only") {
        // The legacy checks-only fixtures stop before stock N1. Both stock members lack modinfo name.
        assert!(errors.is_empty());
        errors = [
            "N1: the stock image vendor_dlkm/plat.ko of member plat has no modinfo name",
            "N1: the stock image vendor_dlkm/wl.ko of member wl has no modinfo name",
            "2 module swap checks failed",
        ]
        .map(str::to_string)
        .to_vec();
    }
    if errors.is_empty() {
        assert_render(&out, &expected, "core/module_swap");
        let groups = context["groups"].as_array().unwrap();
        let mut modules: Vec<_> = context["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|module| module["name"].as_str().unwrap())
            .collect();
        modules.sort_unstable();
        let group_counts: Vec<_> = groups
            .iter()
            .map(|group| {
                json!({
                    "id": group["id"],
                    "name": group["name"],
                    "members": group["members"].as_array().unwrap().len(),
                })
            })
            .collect();
        let set_counts: Vec<_> = context["build"]["sets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| {
                json!({
                    "name": name,
                    "checks": groups.len(),
                    "problems": 0,
                })
            })
            .collect();
        assert_eq!(
            result,
            json!({
                "schema_version": 2,
                "embed": [{"feature": "core/module_swap", "files": FILES, "blobs": modules}],
                "record": {"groups": group_counts, "sets": set_counts},
            })
        );
    } else {
        assert_eq!(
            result,
            json!({"schema_version": 2, "errors": errors}),
            "{name}"
        );
        assert!(!out.join("files").exists());
    }
}

macro_rules! round_two_goldens {
    ($($name:ident),+ $(,)?) => {
        $(#[test]
        fn $name() {
            assert_round_two(stringify!($name));
        })+
    };
}

round_two_goldens!(
    a_consistent_group_passes,
    crc_built_module,
    crc_hwid,
    crc_hwid_missing,
    crc_ipam,
    crc_ipam_report_only,
    crc_ipam_uncovered,
    crc_stock_module,
    crc_vmlinux,
    crc_without_provider,
    every_set_is_compared_with_its_own_ipam,
    n3_outside_importer,
    n4_provider_outside_the_closure,
    n5_duplicate_export,
    n5_duplicate_export_built,
    n5_duplicate_export_vmlinux,
    n6_parameters,
    n6_parameters_type,
    synthetic,
    synthetic_n2,
    synthetic_n8,
    synthetic_pass,
    synthetic_stock_n1,
    synthetic_swap_errors,
);

#[test]
fn synthetic_read_error_stops_before_the_hook() {
    // read_set aborts before the core writes facts or launches this hook.
    let case = case("synthetic_read_error");
    let context = read_json(&case.join("context.json"));
    assert!(context.get("facts").is_none());
    assert!(!case.join("facts.json").exists());
    assert_eq!(context["modules"], json!([]));
    let errors = fs::read_to_string(case.join("expected/errors.txt")).unwrap();
    assert!(errors.contains("system_dlkm/radio.ko"));
}

#[test]
fn plan_selects_only_for_groups_and_limits_only_their_sets() {
    for has_groups in [false, true] {
        for count in [1, 30, 31] {
            let out = run_dir(&format!("plan-{has_groups}-{count}"));
            let sets: Vec<_> = (0..count).map(|index| format!("set-{index}")).collect();
            let groups = if has_groups {
                json!([{"id": "groups/qcom/wlan", "vendor": "qcom"}])
            } else {
                json!([])
            };
            let context = json!({
                "schema_version": 2,
                "stage": "plan",
                "build": {"sets": sets},
                "targets": ["core/module_swap"],
                "features": [{"id": "core/hooks", "mode": "builtin", "vendor": "lunar"}],
                "groups": groups,
            });
            let mut expected = json!({"schema_version": 2});
            if has_groups {
                expected["select"] = json!(["core/module_swap"]);
                if count == 31 {
                    expected["errors"] =
                        json!(["31 module sets are allowlisted; at most 30 fit the mask"]);
                }
            }
            assert_eq!(result(&out, invoke(&out, &context)), expected);
        }
    }
}

#[test]
fn plan_selects_the_one_feature_that_names_the_plugin() {
    let groups = json!([{"id": "groups/qcom/wlan", "vendor": "qcom"}]);
    let context = |targets: Value| {
        json!({
            "schema_version": 2,
            "stage": "plan",
            "build": {"sets": ["set-0"]},
            "targets": targets,
            "features": [{"id": "core/hooks", "mode": "builtin", "vendor": "lunar"}],
            "groups": groups,
        })
    };
    let out = run_dir("plan-target");
    assert_eq!(
        result(&out, invoke(&out, &context(json!(["x/swap"])))),
        json!({"schema_version": 2, "select": ["x/swap"]})
    );
    for (targets, wanted) in [
        (
            json!([]),
            "plugin module-swap drives exactly one feature, the one that embeds the module groups, and 0 name it",
        ),
        (
            json!(["a/x", "b/y"]),
            "plugin module-swap drives exactly one feature, the one that embeds the module groups, and 2 name it (a/x, b/y)",
        ),
    ] {
        let out = run_dir("plan-targets");
        assert_eq!(
            result(&out, invoke(&out, &context(targets))),
            json!({"schema_version": 2, "errors": [wanted]})
        );
    }
}

fn round_one() -> Value {
    let mut context = read_json(&case("placeholder").join("context.json"));
    context["round"] = json!(1);
    context["groups"] = json!([{"id": "groups/qcom/wlan", "vendor": "qcom", "name": "wlan"}]);
    context.as_object_mut().unwrap().remove("modules");
    context
}

#[test]
fn first_round_returns_empty_renders_and_no_record() {
    let out = run_dir("round-one");
    let result = result(&out, invoke(&out, &round_one()));
    assert_eq!(
        result,
        json!({
            "schema_version": 2,
            "embed": [{"feature": "core/module_swap", "files": FILES, "blobs": []}],
        })
    );
    assert_render(
        &out,
        &case("placeholder").join("expected"),
        "core/module_swap",
    );
    assert!(!out.join("log.json").exists());
    assert!(!out.join("files/core/module_swap/blobs").exists());
}

#[test]
fn first_round_uses_the_declared_feature_and_file_paths() {
    let out = run_dir("declared-paths");
    let mut context = round_one();
    context["features"] = json!([{
        "id": "core/another_consumer",
        "generated": ["generated/generated_table.h", "generated/generated_blobs.S"],
        "blobs": "blobs/",
    }]);
    let result = result(&out, invoke(&out, &context));
    assert_eq!(
        result["embed"],
        json!([{
            "feature": "core/another_consumer",
            "files": ["generated/generated_blobs.S", "generated/generated_table.h"],
            "blobs": [],
        }])
    );
    assert_render(
        &out,
        &case("placeholder").join("expected"),
        "core/another_consumer/generated",
    );
}

#[test]
fn stdin_and_run_directory_are_supported() {
    let out = run_dir("stdin");
    let context = json!({
        "schema_version": 2,
        "stage": "plan",
        "run": {"dir": out},
        "targets": ["core/module_swap"],
    });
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
        json!({"schema_version": 2})
    );
}

#[test]
fn unknown_fields_are_ignored_in_context_and_facts() {
    let out = run_dir("unknown-fields");
    let fixture = case("synthetic_pass");
    let mut context = read_json(&fixture.join("context.json"));
    context["extra"] = json!(true);
    context["features"][0]["extra"] = json!(true);
    context["facts"] = json!("inputs/facts.json");
    let mut facts = read_json(&fixture.join("facts.json"));
    facts["extra"] = json!(true);
    facts["groups"][0]["members"][0]["module"]["parse"]["extra"] = json!(true);
    fs::create_dir(out.join("inputs")).unwrap();
    fs::write(out.join("inputs/facts.json"), facts.to_string()).unwrap();
    let result = result(&out, invoke(&out, &context));
    assert_eq!(result["embed"][0]["blobs"], json!(["radio", "wifi_client"]));
    assert_log(&out, &fixture.join("expected"), &context);
    assert_render(&out, &fixture.join("expected"), "core/module_swap");
}

#[test]
fn malformed_facts_exit_with_a_clear_message() {
    let out = run_dir("malformed-facts");
    let context = read_json(&case("synthetic").join("context.json"));
    fs::write(out.join("facts.json"), "{").unwrap();
    failed(&out, invoke(&out, &context), "invalid facts \"facts.json\"");
}

#[test]
fn an_oversized_summary_is_rejected() {
    let out = run_dir("large-record");
    let fixture = case("synthetic_pass");
    let mut context = read_json(&fixture.join("context.json"));
    let mut facts = read_json(&fixture.join("facts.json"));
    let id = format!("groups/qcom/{}", "a".repeat(64 * 1024));
    let old_id = context["groups"][0]["id"].clone();
    context["groups"][0]["id"] = json!(id);
    facts["groups"][0]["id"] = json!(id);
    for module in context["modules"].as_array_mut().unwrap() {
        if module["group"] == old_id {
            module["group"] = json!(id);
        }
    }
    fs::write(out.join("facts.json"), facts.to_string()).unwrap();
    let result = result(&out, invoke(&out, &context));
    let error = result["errors"][0].as_str().unwrap();
    assert!(error.starts_with("module swap record is "));
    assert!(error.ends_with("more than 65536"));
    assert!(result.get("record").is_none());
    assert!(result.get("embed").is_none());
    assert!(!out.join("files").exists());
}

#[test]
fn invalid_relative_paths_are_refused() {
    let mut context = read_json(&case("synthetic").join("context.json"));
    for (index, path) in [
        "/facts.json",
        "../facts.json",
        "./facts.json",
        "a//facts.json",
        "a\\facts.json",
        "facts\0.json",
    ]
    .iter()
    .enumerate()
    {
        let out = run_dir(&format!("invalid-input-{index}"));
        context["facts"] = json!(path);
        failed(&out, invoke(&out, &context), "invalid run-relative path");
    }
    let out = run_dir("invalid-generated-path");
    let mut context = round_one();
    context["features"][0]["generated"][1] = json!("dir/../generated_blobs.S");
    failed(&out, invoke(&out, &context), "invalid run-relative path");
    assert!(!out.join("files").exists());
}

#[cfg(unix)]
#[test]
fn output_paths_refuse_symlinks() {
    use std::os::unix::fs::symlink;

    for (index, link) in ["files", "files/core", "files/core/module_swap"]
        .iter()
        .enumerate()
    {
        let out = run_dir(&format!("output-link-{index}"));
        let outside = out.join("unrelated");
        fs::create_dir(&outside).unwrap();
        let link = out.join(link);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&outside, &link).unwrap();
        failed(&out, invoke(&out, &round_one()), "is not a directory");
        assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    }
    for (index, link) in [
        "files/core/module_swap/generated_blobs.S",
        "log.json",
        "result.json",
    ]
    .iter()
    .enumerate()
    {
        let out = run_dir(&format!("output-file-link-{index}"));
        let target = out.join("untouched");
        fs::write(&target, "untouched").unwrap();
        let link_path = out.join(link);
        fs::create_dir_all(link_path.parent().unwrap()).unwrap();
        symlink(&target, link_path).unwrap();
        let context = if *link == "log.json" {
            let fixture = case("synthetic");
            fs::copy(fixture.join("facts.json"), out.join("facts.json")).unwrap();
            read_json(&fixture.join("context.json"))
        } else {
            round_one()
        };
        let output = invoke(&out, &context);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("cannot write"));
        assert_eq!(fs::read_to_string(target).unwrap(), "untouched");
    }
}

#[cfg(unix)]
#[test]
fn facts_paths_refuse_symlinks() {
    use std::os::unix::fs::symlink;

    let mut context = read_json(&case("synthetic").join("context.json"));
    let out = run_dir("facts-link");
    let outside = run_dir("facts-link-target");
    let facts = outside.join("facts.json");
    fs::copy(case("synthetic").join("facts.json"), &facts).unwrap();
    symlink(&facts, out.join("facts.json")).unwrap();
    failed(&out, invoke(&out, &context), "is not a regular file");

    symlink(outside, out.join("inputs")).unwrap();
    context["facts"] = json!("inputs/facts.json");
    failed(&out, invoke(&out, &context), "is not a directory");
}
