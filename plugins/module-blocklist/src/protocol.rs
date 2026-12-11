// SPDX-License-Identifier: GPL-2.0

//! The parts of lunar's build hook protocol (version 2) that this plugin
//! reads and writes. lunar writes `context.json`; the plugin writes
//! `result.json` into the run directory.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{
    Deserialize,
    Serialize, //
};
use serde_json::Value;

/// The `schema_version` of the context and the result.
pub const SCHEMA_VERSION: u32 = 2;

/// The name of the result file in the run directory.
pub const RESULT_FILE: &str = "result.json";

/// `context.json`. Fields this plugin does not read are ignored.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Context {
    pub schema_version: u32,
    /// `plan` or `configure`.
    pub stage: String,
    pub run: Run,
    pub build: Build,
    /// The keys the plugin registers, by `<table>.<name>`.
    pub keys: BTreeMap<String, Key>,
    /// The features that name this plugin in their manifest, sorted.
    pub targets: Vec<String>,
    pub features: Vec<Feature>,
    pub data: Vec<Data>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Run {
    pub dir: PathBuf,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Build {
    pub profile: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Key {
    pub value: Value,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Feature {
    pub id: String,
    /// `builtin` or `module`.
    pub mode: String,
    pub replaces_modules: Vec<String>,
    /// At `configure`: the declared options, by name.
    pub options: Option<BTreeMap<String, OptionSpec>>,
}

impl Feature {
    pub fn is_builtin(&self) -> bool {
        self.mode == "builtin"
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct OptionSpec {
    #[serde(rename = "type")]
    pub kind: String,
}

/// One `*.toml` file of a data directory, parsed by lunar.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Data {
    pub vendor: String,
    pub dir: String,
    /// The path from the vendor's root, such as `blocklists/qcom-debug.toml`.
    pub file: String,
    pub value: Value,
}

/// `result.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct HookResult {
    pub schema_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<BTreeMap<String, BTreeMap<String, Value>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect: Option<Expect>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

impl HookResult {
    pub fn new() -> Self {
        HookResult {
            schema_version: SCHEMA_VERSION,
            ..HookResult::default()
        }
    }

    pub fn rejected(errors: Vec<String>) -> Self {
        HookResult {
            errors,
            ..HookResult::new()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Expect {
    pub modules_not_loaded: Vec<NotLoaded>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_loaded_log: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotLoaded {
    pub name: String,
    pub origin: String,
}
