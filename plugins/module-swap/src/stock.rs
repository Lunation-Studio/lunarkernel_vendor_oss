// SPDX-License-Identifier: GPL-2.0

//! Swap conflicts (N2), stock allowlists (N8), and stock names (N1).

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use crate::facts::{
    Kernel,
    Module,
    Set,
    Trailer, //
};
use crate::protocol::Digest;

const THIS_MODULE_SECTION: &str = ".gnu.linkonce.this_module";

/// A stock image's set mask and the SHA-256 of its unsigned bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stock {
    pub sets: u32,
    pub sha256: Digest,
}

pub type StockMap = BTreeMap<String, Vec<Stock>>;

/// Checks replacement names against modules that this build blocks or provides.
pub fn conflicts(members: &BTreeSet<&str>, kernel: &Kernel) -> Vec<String> {
    let built: BTreeSet<&str> = kernel
        .built
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    let mut problems = Vec::new();
    for &member in members {
        if kernel.not_loaded.iter().any(|name| name == member) {
            problems.push(format!(
                "N2: member {member} is among the modules the build expects not to load"
            ));
        }
        if built.contains(member) {
            problems.push(format!(
                "N2: member {member} is also built by this build as a module"
            ));
        }
        if kernel.builtin.iter().any(|name| name == member) {
            problems.push(format!(
                "N2: member {member} is built into this kernel (modules.builtin)"
            ));
        }
    }
    problems
}

fn check_names(member: &str, file: &str, module: &Module, problems: &mut Vec<String>) {
    let what = format!("the stock image {file} of member {member}");
    match module.this_module.as_result() {
        Ok(name) if name == member => {}
        Ok(name) => problems.push(format!(
            "N1: {what} is named {name:?} in {THIS_MODULE_SECTION}"
        )),
        Err(error) => problems.push(format!("N1: {what}: {error}")),
    }
    match module
        .parse
        .as_result()
        .map(|info| info.modinfo_value("name"))
    {
        Ok(Some(name)) if name == member => {}
        Ok(Some(name)) => problems.push(format!("N1: {what} has modinfo name {name:?}")),
        Ok(None) => problems.push(format!("N1: {what} has no modinfo name")),
        Err(error) => problems.push(format!("N1: {what}: {error}")),
    }
}

/// Collects the ordered stock scan, merging identical hashes by set mask.
pub fn collect(
    members: &BTreeSet<&str>,
    sets: &[Set],
    problems: &mut Vec<String>,
) -> Result<StockMap, String> {
    let mut stock = BTreeMap::new();
    for &member in members {
        let mut hashes = BTreeMap::new();
        for (bit, set) in sets.iter().enumerate() {
            let mut files = set
                .stock
                .iter()
                .filter(|entry| entry.key == member)
                .peekable();
            if files.peek().is_none() {
                problems.push(format!(
                    "N8: module set {} has no stock image of member {member} (searched vendor_boot, vendor_dlkm, system_dlkm)",
                    set.name
                ));
            }
            for entry in files {
                let file = set.file(&entry.file)?;
                if let Trailer::Bad { bad } = &file.trailer {
                    problems.push(format!("N8: {}: {bad}", entry.file));
                    continue;
                }
                check_names(member, &entry.file, &file.module, problems);
                let sha256 = file.sha256.ok_or_else(|| {
                    format!(
                        "invalid facts: module set {} file {} has no sha256",
                        set.name, entry.file
                    )
                })?;
                *hashes.entry(sha256).or_insert(0) |= 1 << bit;
            }
        }
        let images = hashes
            .into_iter()
            .map(|(sha256, sets)| Stock { sets, sha256 })
            .collect();
        stock.insert(member.to_string(), images);
    }
    Ok(stock)
}
