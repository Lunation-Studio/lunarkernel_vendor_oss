// SPDX-License-Identifier: GPL-2.0

//! CRC, N3 through N6, and replay checks for one group on one module set.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use serde::Serialize;

use crate::facts::ModuleInfo;

const MODULE_LAYOUT: &str = "module_layout";

/// A module of the allowlisted module set.
pub struct StockModule<'a> {
    pub name: &'a str,
    pub partition: &'a str,
    pub info: &'a ModuleInfo,
}

pub struct Input<'a> {
    pub module_set: &'a str,
    /// The new members, by name.
    pub members: &'a BTreeMap<String, &'a ModuleInfo>,
    pub stock: &'a [StockModule<'a>],
    /// Member name -> the stock modules modprobe has loaded before it.
    pub scope: &'a BTreeMap<String, BTreeSet<String>>,
    /// This kernel'symbol exports (`vmlinux.symvers`), symbol -> CRC.
    pub vmlinux: &'a BTreeMap<String, String>,
    /// Exports of modules this build built, symbol -> (CRC, module).
    pub built: &'a BTreeMap<String, (String, String)>,
    /// Stock providers whose CRCs were recomputed, symbol -> CRC.
    pub computed: &'a BTreeMap<String, BTreeMap<String, String>>,
    /// Computed providers that must cover and equal every stock export;
    /// for the others the whole-source comparison is only reported.
    pub complete: &'a BTreeSet<String>,
    /// The msm tree'symbol `Module.symvers`, symbol -> CRC (replay only).
    pub msm: &'a BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Tally {
    pub equal: usize,
    pub differ: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ProviderTally {
    /// Member imports compared with the recomputed CRC.
    pub equal: usize,
    pub differ: Vec<String>,
    /// Member imports the recomputed sources do not export.
    pub uncovered: Vec<String>,
    /// Recomputed CRCs against the stock module'symbol exports (fails the
    /// checks only for a complete provider).
    pub source_vs_stock: Tally,
    /// Member imports compared with this module set'symbol stock provider,
    /// so every allowlisted set is judged, not only the one the group
    /// was built against.
    pub set_stock: Tally,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct CrcChecks {
    pub vmlinux: Tally,
    pub built_modules: Tally,
    pub stock_modules: Tally,
    pub stock_providers: BTreeMap<String, ProviderTally>,
    pub in_group: usize,
    pub no_provider: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Replay {
    pub equal: usize,
    pub differ: usize,
    pub missing: usize,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Checks {
    pub module_set: String,
    pub crc: CrcChecks,
    pub n3: Vec<String>,
    pub n4: Vec<String>,
    pub n5: Vec<String>,
    pub n6: Vec<String>,
    /// Parameters only the new members have (information).
    pub new_parameters: Vec<String>,
    /// The stock members' `__versions` against the msm `Module.symvers`
    /// and this kernel (report only).
    pub replay: Replay,
    pub problems: Vec<String>,
    pub passed: bool,
}

fn stock_outside<'a>(input: &'a Input<'a>) -> impl Iterator<Item = &'a StockModule<'a>> {
    input
        .stock
        .iter()
        .filter(|module| !input.members.contains_key(module.name))
}

fn stock_members<'a>(input: &'a Input<'a>) -> impl Iterator<Item = &'a StockModule<'a>> {
    input
        .stock
        .iter()
        .filter(|module| input.members.contains_key(module.name))
}

/// The first stock image of each member name (vendor_boot and vendor_dlkm
/// may both carry one).
fn first_stock_members<'a>(input: &'a Input<'a>) -> BTreeMap<&'a str, &'a StockModule<'a>> {
    let mut first = BTreeMap::new();
    for module in stock_members(input) {
        first.entry(module.name).or_insert(module);
    }
    first
}

pub fn crc(input: &Input) -> CrcChecks {
    let mut out = CrcChecks::default();
    for name in input.computed.keys() {
        out.stock_providers.entry(name.clone()).or_default();
    }
    let member_exports: BTreeSet<&str> = input
        .members
        .values()
        .flat_map(|module| module.exported.keys().map(String::as_str))
        .collect();
    for (member, info) in input.members {
        for (symbol, crc) in &info.versions {
            if symbol == MODULE_LAYOUT {
                continue;
            }
            let entry = |what: &str, other: &str| {
                format!("{member}: {symbol} recorded {crc}, {what} {other}")
            };
            if member_exports.contains(symbol.as_str()) {
                out.in_group += 1;
            } else if let Some(kernel) = input.vmlinux.get(symbol) {
                if kernel == crc {
                    out.vmlinux.equal += 1;
                } else {
                    out.vmlinux.differ.push(entry("this kernel has", kernel));
                }
            } else if let Some((built, module)) = input.built.get(symbol) {
                if built == crc {
                    out.built_modules.equal += 1;
                } else {
                    out.built_modules
                        .differ
                        .push(entry(&format!("{module} of this build has"), built));
                }
            } else {
                let exporters: Vec<&StockModule> = stock_outside(input)
                    .filter(|module| module.info.exported.contains_key(symbol))
                    .collect();
                for (provider, computed) in input.computed {
                    if computed.contains_key(symbol)
                        && !exporters.iter().any(|module| module.name == provider)
                    {
                        out.stock_providers
                            .entry(provider.clone())
                            .or_default()
                            .set_stock
                            .differ
                            .push(format!(
                                "{member}: {symbol} is not exported by {provider} of this module set"
                            ));
                    }
                }
                let Some(first) = exporters.first() else {
                    out.no_provider.push(format!(
                        "{member}: {symbol} is exported by neither this kernel nor a module of the set"
                    ));
                    continue;
                };
                if let Some(computed) = input.computed.get(first.name) {
                    let tally = out
                        .stock_providers
                        .entry(first.name.to_string())
                        .or_default();
                    match computed.get(symbol) {
                        None => tally.uncovered.push(format!(
                            "{member}: {symbol} of {} is not exported by the recomputed sources",
                            first.name
                        )),
                        Some(ours) if ours == crc => tally.equal += 1,
                        Some(ours) => tally.differ.push(entry("the recomputed source has", ours)),
                    }
                    let mut differ = None;
                    for exporter in &exporters {
                        let stock = exporter.info.exported[symbol].as_deref().unwrap_or("none");
                        if stock != crc {
                            differ = Some(entry(
                                &format!("{}/{} exports", exporter.partition, exporter.name),
                                stock,
                            ));
                        }
                    }
                    match differ {
                        Some(text) => tally.set_stock.differ.push(text),
                        None => tally.set_stock.equal += 1,
                    }
                } else {
                    let mut differ = None;
                    for exporter in &exporters {
                        let stock = exporter.info.exported[symbol].as_deref().unwrap_or("none");
                        if stock != crc {
                            differ = Some(entry(
                                &format!("{}/{} exports", exporter.partition, exporter.name),
                                stock,
                            ));
                        }
                    }
                    match differ {
                        Some(text) => out.stock_modules.differ.push(text),
                        None => out.stock_modules.equal += 1,
                    }
                }
            }
        }
    }
    for (provider, computed) in input.computed {
        let tally = out.stock_providers.entry(provider.clone()).or_default();
        let Some(stock) = stock_outside(input).find(|module| module.name == provider) else {
            tally
                .source_vs_stock
                .differ
                .push(format!("{provider} is not in the module set"));
            continue;
        };
        for (symbol, ours) in computed {
            match stock.info.exported.get(symbol) {
                Some(Some(theirs)) if theirs == ours => tally.source_vs_stock.equal += 1,
                Some(theirs) => tally.source_vs_stock.differ.push(format!(
                    "{provider}: {symbol} recomputed {ours}, stock {}",
                    theirs.as_deref().unwrap_or("none")
                )),
                None if input.complete.contains(provider) => tally.source_vs_stock.differ.push(
                    format!("{provider}: {symbol} is not exported by the stock module"),
                ),
                None => {}
            }
        }
        if input.complete.contains(provider) {
            for symbol in stock.info.exported.keys() {
                if !computed.contains_key(symbol) {
                    tally.source_vs_stock.differ.push(format!(
                        "{provider}: stock export {symbol} is missing from the recomputed source"
                    ));
                }
            }
        }
    }
    out
}

pub fn n3(input: &Input) -> Vec<String> {
    let mut exports: BTreeMap<&str, &str> = BTreeMap::new();
    for (name, info) in input.members {
        for symbol in info.exported.keys() {
            exports.entry(symbol).or_insert(name);
        }
    }
    for module in stock_members(input) {
        for symbol in module.info.exported.keys() {
            exports.entry(symbol).or_insert(module.name);
        }
    }
    let mut problems = Vec::new();
    for module in stock_outside(input) {
        let hits: Vec<String> = module
            .info
            .undefined
            .iter()
            .filter_map(|symbol| {
                exports
                    .get(symbol.as_str())
                    .map(|module| format!("{symbol} ({module})"))
            })
            .collect();
        if !hits.is_empty() {
            problems.push(format!(
                "{}/{} is outside the group but imports exports of its members: {}",
                module.partition,
                module.name,
                hits.join(", ")
            ));
        }
    }
    problems
}

pub fn n4(input: &Input) -> Vec<String> {
    let empty = BTreeSet::new();
    let mut problems = Vec::new();
    for (member, info) in input.members {
        let scope = input.scope.get(member).unwrap_or(&empty);
        for symbol in &info.undefined {
            if input.vmlinux.contains_key(symbol)
                || input
                    .members
                    .iter()
                    .any(|(other, module)| other != member && module.exported.contains_key(symbol))
            {
                continue;
            }
            let providers: BTreeSet<&str> = stock_outside(input)
                .filter(|module| module.info.exported.contains_key(symbol))
                .map(|module| module.name)
                .collect();
            if providers.iter().any(|provider| scope.contains(*provider)) {
                continue;
            }
            problems.push(if providers.is_empty() {
                format!("{member}: nothing provides {symbol}")
            } else {
                format!(
                    "{member}: {symbol} comes from {}, which is not loaded before the stock {member} (its modules.dep closure)",
                    providers.into_iter().collect::<Vec<_>>().join(", ")
                )
            });
        }
    }
    problems
}

pub fn n5(input: &Input) -> Vec<String> {
    let mut problems = Vec::new();
    for (member, info) in input.members {
        for symbol in info.exported.keys() {
            if input.vmlinux.contains_key(symbol) {
                problems.push(format!(
                    "{member}: {symbol} is also exported by this kernel"
                ));
            }
            if let Some((_, module)) = input.built.get(symbol) {
                problems.push(format!(
                    "{member}: {symbol} is also exported by {module} of this build"
                ));
            }
            for module in
                stock_outside(input).filter(|module| module.info.exported.contains_key(symbol))
            {
                problems.push(format!(
                    "{member}: {symbol} is also exported by {}/{}",
                    module.partition, module.name
                ));
            }
        }
    }
    problems
}

/// Parameter name -> type (`None` when only `parm=` names it).
fn parameters(info: &ModuleInfo) -> BTreeMap<String, Option<String>> {
    let mut out: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (key, value) in &info.modinfo {
        let name = value
            .split_once(':')
            .map_or(value.as_str(), |(name, _)| name);
        match key.as_str() {
            "parmtype" => {
                out.insert(
                    name.to_string(),
                    value.split_once(':').map(|(_, kind)| kind.to_string()),
                );
            }
            "parm" => {
                out.entry(name.to_string()).or_insert(None);
            }
            _ => {}
        }
    }
    out
}

pub fn n6(input: &Input) -> (Vec<String>, Vec<String>) {
    let mut problems = Vec::new();
    let mut added = Vec::new();
    let stock = first_stock_members(input);
    for (member, info) in input.members {
        let ours = parameters(info);
        let theirs = stock
            .get(member.as_str())
            .map(|module| parameters(module.info))
            .unwrap_or_default();
        for (name, kind) in &theirs {
            match ours.get(name) {
                None => problems.push(format!(
                    "{member}: parameter {name} of the stock module is missing"
                )),
                Some(found) if found != kind => problems.push(format!(
                    "{member}: parameter {name} has type {} but the stock module has {}",
                    found.as_deref().unwrap_or("?"),
                    kind.as_deref().unwrap_or("?")
                )),
                Some(_) => {}
            }
        }
        for name in ours.keys().filter(|name| !theirs.contains_key(*name)) {
            added.push(format!("{member}: new parameter {name}"));
        }
    }
    (problems, added)
}

pub fn replay(input: &Input) -> Replay {
    let mut out = Replay::default();
    for module in first_stock_members(input).values() {
        for (symbol, crc) in &module.info.versions {
            if symbol == MODULE_LAYOUT {
                continue;
            }
            match input.vmlinux.get(symbol).or_else(|| input.msm.get(symbol)) {
                Some(found) if found == crc => out.equal += 1,
                Some(_) => out.differ += 1,
                None => out.missing += 1,
            }
        }
    }
    out
}

pub fn run(input: &Input) -> Checks {
    let crc = crc(input);
    let n3 = n3(input);
    let n4 = n4(input);
    let n5 = n5(input);
    let (n6, new_parameters) = n6(input);
    let mut problems: Vec<String> = Vec::new();
    for (what, tally) in [
        ("vmlinux", &crc.vmlinux),
        ("built module", &crc.built_modules),
        ("stock module", &crc.stock_modules),
    ] {
        problems.extend(
            tally
                .differ
                .iter()
                .map(|detail| format!("CRC ({what}): {detail}")),
        );
    }
    for (provider, tally) in &crc.stock_providers {
        problems.extend(
            tally
                .differ
                .iter()
                .map(|detail| format!("CRC ({provider}): {detail}")),
        );
        problems.extend(
            tally
                .uncovered
                .iter()
                .map(|detail| format!("CRC ({provider}): {detail}")),
        );
        problems.extend(
            tally
                .set_stock
                .differ
                .iter()
                .map(|detail| format!("CRC ({provider} stock): {detail}")),
        );
        if input.complete.contains(provider) {
            problems.extend(
                tally
                    .source_vs_stock
                    .differ
                    .iter()
                    .map(|detail| format!("CRC ({provider} source): {detail}")),
            );
        }
    }
    problems.extend(
        crc.no_provider
            .iter()
            .map(|detail| format!("CRC: {detail}")),
    );
    problems.extend(n3.iter().map(|detail| format!("N3: {detail}")));
    problems.extend(n4.iter().map(|detail| format!("N4: {detail}")));
    problems.extend(n5.iter().map(|detail| format!("N5: {detail}")));
    problems.extend(n6.iter().map(|detail| format!("N6: {detail}")));
    Checks {
        module_set: input.module_set.to_string(),
        replay: replay(input),
        passed: problems.is_empty(),
        crc,
        n3,
        n4,
        n5,
        n6,
        new_parameters,
        problems,
    }
}
