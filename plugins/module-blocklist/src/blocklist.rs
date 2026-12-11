// SPDX-License-Identifier: GPL-2.0

//! The kernel blocklist of a build: which modules core/blocklist makes
//! load_module() skip, and where each name comes from.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::protocol::{
    Context,
    Data,
    Expect,
    Feature,
    HookResult,
    NotLoaded, //
};

/// The string option of the feature that blocks the modules in the kernel
/// (the feature that names this plugin), which takes the names, comma
/// separated.
pub const NAMES_OPTION: &str = "names";
/// The data directory of the shared lists, at the root of each vendor.
pub const LISTS_DIR: &str = "blocklists";
/// Modules a profile blocks itself.
pub const BLOCK_KEY: &str = "modules.block";
/// Names of shared lists, `blocklists/<name>.toml`.
pub const LISTS_KEY: &str = "modules.block_lists";
/// The origin of the names of [`BLOCK_KEY`].
pub const PROFILE_ORIGIN: &str = "profile";
/// The line core/blocklist logs for a blocked module (the pr_info() of its
/// patches), with `{name}` where the module's name goes.
pub const NOT_LOADED_LOG: &str = "lunar: module {name} is blocked by the kernel blocklist";

/// The feature that blocks the modules in the kernel: the one feature that
/// names this plugin (`targets`).
pub fn provider(context: &Context) -> Result<&str, String> {
    match context.targets.as_slice() {
        [one] => Ok(one),
        others => Err(format!(
            "plugin module-blocklist drives exactly one feature, the kernel blocklist, and {} name it{}",
            others.len(),
            if others.is_empty() {
                String::new()
            } else {
                format!(" ({})", others.join(", "))
            }
        )),
    }
}

/// Letters, digits, `_` and `-`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// The kernel compares module names with `_` for `-`.
pub fn normalize(name: &str) -> String {
    name.replace('-', "_")
}

pub fn list_path(name: &str) -> String {
    format!("{LISTS_DIR}/{name}.toml")
}

/// `blocklists/<name>.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlocklistFile {
    pub description: String,
    pub modules: Vec<String>,
}

impl BlocklistFile {
    /// The list in `value`, or the problem with it.
    pub fn parse(value: &Value) -> Result<Self, String> {
        if value.get("summary").is_some() {
            return Err("unknown field `summary`: `summary` was renamed to `description`".into());
        }
        BlocklistFile::deserialize(value).map_err(|err| err.to_string())
    }

    fn validate(&self, file: &str, problems: &mut Vec<String>) {
        if self.description.trim().is_empty() {
            problems.push(format!("{file}: description must not be empty"));
        }
        if self.modules.is_empty() {
            problems.push(format!("{file}: modules must not be empty"));
        }
        for name in self.modules.iter().filter(|name| !valid_name(name)) {
            problems.push(format!(
                "{file}: module name {name:?} must consist of letters, digits, '_' and '-'"
            ));
        }
    }
}

/// The value of list key `key`: empty when the context does not carry it.
pub fn strings(context: &Context, key: &str) -> Result<Vec<String>, String> {
    let Some(entry) = context.keys.get(key) else {
        return Ok(Vec::new());
    };
    match &entry.value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(ToString::to_string)
                    .ok_or_else(|| format!("{key}: entry {item} is not a string"))
            })
            .collect(),
        other => Err(format!("{key}: {other} is not a list")),
    }
}

/// Finds each named list among the data files of the vendors in scope and
/// checks it.
pub fn load_lists(
    data: &[Data],
    names: &[String],
) -> Result<Vec<(String, BlocklistFile)>, Vec<String>> {
    let mut problems = Vec::new();
    let mut lists = Vec::new();
    // lunar checks the entries of the key (`items = "name"`).
    for name in names {
        let path = list_path(name);
        let wanted = format!("{name}.toml");
        let found: Vec<&Data> = data
            .iter()
            .filter(|file| file.dir == LISTS_DIR)
            .filter(|file| {
                Path::new(&file.file)
                    .file_name()
                    .is_some_and(|base| base == wanted.as_str())
            })
            .collect();
        let file = match found.as_slice() {
            [] => {
                problems.push(format!(
                    "{LISTS_KEY} entry {name:?}: cannot read {path}: no vendor of the build has it (is the list in the vendor source?)"
                ));
                continue;
            }
            [file] => *file,
            several => {
                let places: Vec<String> = several
                    .iter()
                    .map(|file| format!("vendor {} ({})", file.vendor, file.file))
                    .collect();
                problems.push(format!(
                    "{LISTS_KEY} entry {name:?}: found in {}; rename one of the lists",
                    places.join(" and ")
                ));
                continue;
            }
        };
        match BlocklistFile::parse(&file.value) {
            Ok(list) => {
                list.validate(&file.file, &mut problems);
                lists.push((name.clone(), list));
            }
            Err(err) => problems.push(format!("{}: {err}", file.file)),
        }
    }
    if problems.is_empty() {
        Ok(lists)
    } else {
        Err(problems)
    }
}

/// Normalized module name to the origins that block it.
pub type Sources = BTreeMap<String, BTreeSet<String>>;

fn add(sources: &mut Sources, problems: &mut Vec<String>, name: &str, origin: String) {
    if valid_name(name) {
        sources.entry(normalize(name)).or_default().insert(origin);
    } else {
        problems.push(format!(
            "{origin}: module name {name:?} must consist of letters, digits, '_' and '-'"
        ));
    }
}

/// Merges the stock modules of builtin features (`feature:<id>`), the
/// profile's own (`profile`) and the shared lists (`list:<name>`).
/// A module-mode feature's replaced modules are not blocked: the feature
/// loads in their place.
pub fn compute(
    features: &[Feature],
    profile_block: &[String],
    lists: &[(String, BlocklistFile)],
) -> Result<Sources, Vec<String>> {
    let mut sources = Sources::new();
    let mut problems = Vec::new();
    for feature in features.iter().filter(|f| f.is_builtin()) {
        for name in &feature.replaces_modules {
            let origin = format!("feature:{}", feature.id);
            add(&mut sources, &mut problems, name, origin);
        }
    }
    // lunar checks the entries of the key (`items = "module"`).
    for name in profile_block {
        sources
            .entry(normalize(name))
            .or_default()
            .insert(PROFILE_ORIGIN.to_string());
    }
    for (list, file) in lists {
        for name in &file.modules {
            add(&mut sources, &mut problems, name, format!("list:{list}"));
        }
    }
    if problems.is_empty() {
        Ok(sources)
    } else {
        Err(problems)
    }
}

/// `plan`: select core/blocklist when the build may block a module and the
/// features do not have it yet.
pub fn plan(context: &Context) -> HookResult {
    let provider = match provider(context) {
        Ok(provider) => provider,
        Err(problem) => return HookResult::rejected(vec![problem]),
    };
    let (block, lists) = match (strings(context, BLOCK_KEY), strings(context, LISTS_KEY)) {
        (Ok(block), Ok(lists)) => (block, lists),
        (block, lists) => {
            return HookResult::rejected(block.err().into_iter().chain(lists.err()).collect());
        }
    };
    let replaces = context
        .features
        .iter()
        .any(|f| f.is_builtin() && !f.replaces_modules.is_empty());
    let present = context.features.iter().any(|f| f.id == provider);
    let mut result = HookResult::new();
    if (!block.is_empty() || !lists.is_empty() || replaces) && !present {
        result.select = Some(vec![provider.to_string()]);
    }
    result
}

/// `configure`: compute the blocklist, give it to core/blocklist and say
/// which modules the kernel does not load.
pub fn configure(context: &Context) -> HookResult {
    let provider_id = match provider(context) {
        Ok(provider) => provider,
        Err(problem) => return HookResult::rejected(vec![problem]),
    };
    let (block, names) = match (strings(context, BLOCK_KEY), strings(context, LISTS_KEY)) {
        (Ok(block), Ok(names)) => (block, names),
        (block, names) => {
            return HookResult::rejected(block.err().into_iter().chain(names.err()).collect());
        }
    };
    let lists = match load_lists(&context.data, &names) {
        Ok(lists) => lists,
        Err(problems) => return HookResult::rejected(problems),
    };
    let sources = match compute(&context.features, &block, &lists) {
        Ok(sources) => sources,
        Err(problems) => return HookResult::rejected(problems),
    };
    let provider = context.features.iter().find(|f| f.id == provider_id);
    let mut result = HookResult::new();
    let Some(provider) = provider else {
        if !sources.is_empty() {
            let names: Vec<&str> = sources.keys().map(String::as_str).collect();
            result.errors.push(format!(
                "the kernel blocklist names {}, but feature {provider_id} is not planned",
                names.join(", ")
            ));
        }
        return result;
    };
    if sources.is_empty() {
        let profile = context.build.profile.as_deref().unwrap_or("of the build");
        result.errors.push(format!(
            "profile {profile}: feature {provider_id} is enabled but the kernel blocklist is empty; remove the feature or add blocked modules"
        ));
        return result;
    }
    let has_names = provider.options.as_ref().is_none_or(|options| {
        options
            .get(NAMES_OPTION)
            .is_some_and(|option| option.kind == "string")
    });
    if !has_names {
        result.errors.push(format!(
            "E-PROV feature {provider_id} has no string option {NAMES_OPTION}"
        ));
        return result;
    }
    let value = sources.keys().cloned().collect::<Vec<_>>().join(",");
    result.options = Some(BTreeMap::from([(
        provider_id.to_string(),
        BTreeMap::from([(NAMES_OPTION.to_string(), Value::String(value))]),
    )]));
    let modules_not_loaded = sources
        .iter()
        .flat_map(|(name, origins)| {
            origins.iter().map(|origin| NotLoaded {
                name: name.clone(),
                origin: origin.clone(),
            })
        })
        .collect();
    result.expect = Some(Expect {
        modules_not_loaded,
        not_loaded_log: Some(NOT_LOADED_LOG.to_string()),
    });
    result
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn feature(id: &str, mode: &str, replaces: &[&str]) -> Feature {
        Feature {
            id: id.to_string(),
            mode: mode.to_string(),
            replaces_modules: replaces.iter().map(ToString::to_string).collect(),
            options: None,
        }
    }

    fn strings_of(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    fn list(modules: &[&str]) -> BlocklistFile {
        BlocklistFile {
            description: "d".to_string(),
            modules: strings_of(modules),
        }
    }

    fn data(vendor: &str, file: &str, value: Value) -> Data {
        Data {
            vendor: vendor.to_string(),
            dir: LISTS_DIR.to_string(),
            file: file.to_string(),
            value,
        }
    }

    #[test]
    fn names_are_checked_and_normalized() {
        assert!(valid_name("qcom-cpufreq_hw2"));
        assert!(valid_name("-x"));
        for bad in ["", "a.ko", "x,y", "a/b", "bad name"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert_eq!(normalize("qcom-cpufreq-hw"), "qcom_cpufreq_hw");
    }

    #[test]
    fn features_profile_and_lists_are_merged_with_their_sources() {
        let features = [
            feature("cpufreq", "builtin", &["qcom-cpufreq-hw", "zram"]),
            feature("ignored", "module", &["never_blocked"]),
        ];
        let lists = [("debug".to_string(), list(&["rdbg", "zram", "a-b"]))];
        let sources = compute(&features, &strings_of(&["a_b", "extra", "extra"]), &lists).unwrap();
        let names: Vec<&str> = sources.keys().map(String::as_str).collect();
        assert_eq!(names, ["a_b", "extra", "qcom_cpufreq_hw", "rdbg", "zram"]);
        let origins = |name: &str| sources[name].iter().cloned().collect::<Vec<_>>();
        assert_eq!(origins("a_b"), ["list:debug", "profile"]);
        assert_eq!(origins("extra"), ["profile"]);
        assert_eq!(origins("qcom_cpufreq_hw"), ["feature:cpufreq"]);
        assert_eq!(origins("zram"), ["feature:cpufreq", "list:debug"]);
        assert!(compute(&[], &[], &[]).unwrap().is_empty());
    }

    #[test]
    fn invalid_names_are_rejected_with_their_origin() {
        let features = [feature("f", "builtin", &["bad name"])];
        let lists = [("l".to_string(), list(&["ok", "x,y"]))];
        // lunar checks the entries of the profile's key before the hook runs.
        let err = compute(&features, &strings_of(&["a.ko"]), &lists)
            .unwrap_err()
            .join("\n");
        for needle in [
            "feature:f: module name \"bad name\"",
            "list:l: module name \"x,y\"",
        ] {
            assert!(err.contains(needle), "{needle}: {err}");
        }
        assert!(!err.contains("profile:"), "{err}");
    }

    #[test]
    fn lists_are_found_in_the_data_of_any_vendor_of_the_scope() {
        let files = [
            data(
                "lunar",
                "blocklists/debug.toml",
                json!({"description": "d", "modules": ["a", "b-c"]}),
            ),
            data(
                "xiaomi",
                "blocklists/mi.toml",
                json!({"description": "m", "modules": ["m"]}),
            ),
        ];
        let lists = load_lists(&files, &strings_of(&["mi", "debug"])).unwrap();
        assert_eq!(lists[0].0, "mi");
        assert_eq!(lists[0].1.description, "m");
        assert_eq!(lists[1].0, "debug");
        assert_eq!(lists[1].1.modules, ["a", "b-c"]);
        assert!(load_lists(&files, &[]).unwrap().is_empty());
    }

    #[test]
    fn a_list_in_two_vendors_or_in_none_is_an_error() {
        let value = json!({"description": "d", "modules": ["a"]});
        let files = [
            data("lunar", "blocklists/debug.toml", value.clone()),
            data("xiaomi", "blocklists/debug.toml", value),
        ];
        let err = load_lists(&files, &strings_of(&["debug", "missing"]))
            .unwrap_err()
            .join("\n");
        for needle in [
            "modules.block_lists entry \"debug\": found in vendor lunar (blocklists/debug.toml) and vendor xiaomi (blocklists/debug.toml)",
            "modules.block_lists entry \"missing\": cannot read blocklists/missing.toml",
            "(is the list in the vendor source?)",
        ] {
            assert!(err.contains(needle), "{needle}: {err}");
        }
    }

    #[test]
    fn broken_lists_are_reported() {
        let files = [
            data(
                "lunar",
                "blocklists/typo.toml",
                json!({"description": "d", "module": ["a"]}),
            ),
            data(
                "lunar",
                "blocklists/empty.toml",
                json!({"description": " ", "modules": []}),
            ),
            data(
                "lunar",
                "blocklists/name.toml",
                json!({"description": "d", "modules": ["a/b"]}),
            ),
            data(
                "lunar",
                "blocklists/old.toml",
                json!({"summary": "d", "modules": ["a"]}),
            ),
            data("lunar", "blocklists/bare.toml", json!({"modules": ["a"]})),
        ];
        let names = strings_of(&["typo", "empty", "name", "old", "bare"]);
        let err = load_lists(&files, &names).unwrap_err().join("\n");
        for needle in [
            "blocklists/typo.toml: unknown field `module`",
            "blocklists/empty.toml: description must not be empty",
            "blocklists/empty.toml: modules must not be empty",
            "blocklists/name.toml: module name \"a/b\"",
            "blocklists/old.toml: unknown field `summary`: `summary` was renamed to `description`",
            "blocklists/bare.toml: missing field `description`",
        ] {
            assert!(err.contains(needle), "{needle}: {err}");
        }
    }

    #[test]
    fn other_data_directories_are_not_lists() {
        let mut other = data(
            "lunar",
            "other/debug.toml",
            json!({"description": "d", "modules": ["a"]}),
        );
        other.dir = "other".to_string();
        let err = load_lists(&[other], &strings_of(&["debug"])).unwrap_err();
        assert!(
            err[0].contains("cannot read blocklists/debug.toml"),
            "{err:?}"
        );
    }

    /// The feature that names the plugin in the vendor.
    const PROVIDER: &str = "core/blocklist";

    fn context(stage: &str, block: Value, features: Vec<Feature>) -> Context {
        serde_json::from_value(json!({
            "schema_version": 2,
            "stage": stage,
            "build": {"profile": "p"},
            "keys": {"modules.block": {"value": block, "origins": []}},
            "targets": [PROVIDER],
        }))
        .map(|mut context: Context| {
            context.features = features;
            context
        })
        .unwrap()
    }

    #[test]
    fn a_key_that_is_not_a_list_of_strings_is_rejected() {
        for value in [json!("rdbg"), json!([1])] {
            let result = plan(&context("plan", value.clone(), vec![]));
            assert!(
                result.errors[0].starts_with("modules.block: "),
                "{result:?}"
            );
            let result = configure(&context("configure", value, vec![]));
            assert!(
                result.errors[0].starts_with("modules.block: "),
                "{result:?}"
            );
        }
    }

    #[test]
    fn configure_needs_core_blocklist_planned_with_its_string_option() {
        let result = configure(&context("configure", json!(["rdbg"]), vec![]));
        assert_eq!(
            result.errors,
            ["the kernel blocklist names rdbg, but feature core/blocklist is not planned"]
        );
        let mut provider = feature(PROVIDER, "builtin", &[]);
        provider.options = Some(BTreeMap::new());
        let result = configure(&context("configure", json!(["rdbg"]), vec![provider]));
        assert_eq!(
            result.errors,
            ["E-PROV feature core/blocklist has no string option names"]
        );
        // Without the declared options (an older lunar) the option is set as is.
        let provider = feature(PROVIDER, "builtin", &[]);
        let result = configure(&context("configure", json!(["a-b"]), vec![provider]));
        assert!(result.errors.is_empty(), "{result:?}");
        assert_eq!(result.options.unwrap()[PROVIDER][NAMES_OPTION], "a_b");
    }

    #[test]
    fn the_feature_that_names_the_plugin_is_the_provider() {
        let replaces = feature("cpufreq", "builtin", &["qcom-cpufreq-hw"]);
        // The one target is what plan selects and configure fills.
        let mut named = context("plan", json!([]), vec![replaces.clone()]);
        named.targets = vec!["x/blocker".to_string()];
        assert_eq!(plan(&named).select, Some(vec!["x/blocker".to_string()]));
        let mut provider = feature("x/blocker", "builtin", &[]);
        provider.options = None;
        named.features.push(provider);
        named.stage = "configure".to_string();
        let result = configure(&named);
        assert!(result.errors.is_empty(), "{result:?}");
        assert_eq!(
            result.options.unwrap()["x/blocker"][NAMES_OPTION],
            "qcom_cpufreq_hw"
        );
        // None or two: both stages refuse, naming how many name it.
        for (targets, wanted) in [
            (
                vec![],
                "plugin module-blocklist drives exactly one feature, the kernel blocklist, and 0 name it",
            ),
            (
                vec!["a/x".to_string(), "b/y".to_string()],
                "plugin module-blocklist drives exactly one feature, the kernel blocklist, and 2 name it (a/x, b/y)",
            ),
        ] {
            for stage in ["plan", "configure"] {
                let mut context = context(stage, json!(["rdbg"]), vec![replaces.clone()]);
                context.targets = targets.clone();
                let result = match stage {
                    "plan" => plan(&context),
                    _ => configure(&context),
                };
                assert_eq!(result.errors, [wanted], "{stage}");
                assert_eq!(result.select, None);
                assert_eq!(result.options, None);
            }
        }
    }

    #[test]
    fn a_module_form_feature_neither_blocks_nor_selects() {
        let module = feature("misc/ntsync", "module", &["ntsync"]);
        let result = plan(&context("plan", json!([]), vec![module.clone()]));
        assert_eq!(result.select, None);
        let result = configure(&context("configure", json!([]), vec![module]));
        assert_eq!(result, HookResult::new());
    }

    #[test]
    fn the_log_line_is_the_one_core_blocklist_prints() {
        let patch = include_str!(
            "../../../core/blocklist/patches/android16-6.12/0001-module-skip-modules-on-the-lunar-blocklist.patch"
        );
        let printed = NOT_LOADED_LOG.replace("{name}", "%s");
        assert!(
            patch.contains(&format!("pr_info(\"{printed}\\n\"")),
            "{printed}"
        );
        assert_eq!(NOT_LOADED_LOG.matches("{name}").count(), 1);
    }
}
