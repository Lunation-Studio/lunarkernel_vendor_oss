// SPDX-License-Identifier: GPL-2.0

//! Parsed module, kernel and module-set facts supplied by lunar in round two.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use serde::{
    Deserialize,
    Deserializer, //
};

use crate::protocol::{
    Digest,
    RunDir, //
};

#[derive(Deserialize)]
pub struct Facts {
    schema_version: u32,
    pub kernel: Kernel,
    pub groups: Vec<Group>,
    pub sets: Vec<Set>,
}

impl Facts {
    pub fn read(out: &RunDir, file: &str) -> Result<Self, String> {
        let bytes = out.read(file)?;
        let facts: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid facts {file:?}: {error}"))?;
        if facts.schema_version != 1 {
            return Err(format!(
                "invalid facts {file:?}: schema_version {} is not 1",
                facts.schema_version
            ));
        }
        Ok(facts)
    }
}

#[derive(Deserialize)]
pub struct Kernel {
    #[serde(deserialize_with = "pairs")]
    pub exports: BTreeMap<String, String>,
    pub builtin: Vec<String>,
    pub built: Vec<BuiltModule>,
    pub not_loaded: Vec<String>,
}

#[derive(Deserialize)]
pub struct BuiltModule {
    pub file: String,
    pub name: String,
    pub exports: Vec<(String, Option<String>)>,
}

#[derive(Deserialize)]
pub struct Group {
    pub id: String,
    pub members: Vec<Member>,
    pub crcs: BTreeMap<String, Vec<(String, String)>>,
    pub complete: BTreeSet<String>,
    #[serde(deserialize_with = "pairs")]
    pub msm: BTreeMap<String, String>,
}

#[derive(Deserialize)]
pub struct Member {
    pub file: String,
    pub module: Module,
}

#[derive(Deserialize)]
pub struct Set {
    pub name: String,
    pub files: BTreeMap<String, StockFile>,
    pub read: Vec<ReadEntry>,
    pub stock: Vec<StockEntry>,
    pub scope: BTreeMap<String, BTreeSet<String>>,
}

impl Set {
    pub fn file(&self, label: &str) -> Result<&StockFile, String> {
        self.files.get(label).ok_or_else(|| {
            format!(
                "invalid facts: module set {} has no file {label:?}",
                self.name
            )
        })
    }
}

#[derive(Deserialize)]
pub struct ReadEntry {
    pub name: String,
    pub file: String,
}

#[derive(Deserialize)]
pub struct StockEntry {
    pub key: String,
    pub file: String,
}

#[derive(Deserialize)]
pub struct StockFile {
    pub sha256: Option<Digest>,
    pub trailer: Trailer,
    pub module: Module,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trailer {
    Ok,
    None,
    #[serde(untagged)]
    Bad {
        bad: String,
    },
}

/// The two ELF operations can succeed or fail independently.
#[derive(Deserialize)]
pub struct Module {
    pub parse: Outcome<ModuleInfo>,
    pub this_module: Outcome<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Outcome<T> {
    Ok { ok: T },
    Error { error: String },
}

impl<T> Outcome<T> {
    pub fn as_result(&self) -> Result<&T, &str> {
        match self {
            Self::Ok { ok } => Ok(ok),
            Self::Error { error } => Err(error),
        }
    }
}

#[derive(Deserialize)]
pub struct ModuleInfo {
    pub undefined: BTreeSet<String>,
    #[serde(rename = "exports", deserialize_with = "pairs")]
    pub exported: BTreeMap<String, Option<String>>,
    #[serde(rename = "imports")]
    pub versions: Vec<(String, String)>,
    pub modinfo: Vec<(String, String)>,
}

impl ModuleInfo {
    pub fn modinfo_value(&self, key: &str) -> Option<&str> {
        self.modinfo
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

fn pairs<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    Vec::<(String, T)>::deserialize(deserializer).map(|pairs| pairs.into_iter().collect())
}
