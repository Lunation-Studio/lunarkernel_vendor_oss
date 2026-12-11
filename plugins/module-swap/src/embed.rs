// SPDX-License-Identifier: GPL-2.0

//! The two embed rounds and the detailed check log.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use serde::Serialize;

use crate::checks::{
    self,
    Checks,
    StockModule, //
};
use crate::facts::{
    Facts,
    Set, //
};
use crate::protocol::validate_relative;
use crate::protocol::{
    Context,
    Embed,
    GroupSummary,
    HookResult,
    Record,
    RunDir,
    SetSummary, //
};
use crate::render::BLOBS_FILE;
use crate::render::TABLE_FILE;
use crate::render::{
    GroupRecord,
    Table, //
};
use crate::stock;
use crate::too_many_sets;

const RECORD_LIMIT: usize = 64 * 1024;

#[derive(Serialize)]
struct GroupChecks<'a> {
    id: &'a str,
    name: &'a str,
    checks: Vec<Checks>,
}

#[derive(Serialize)]
struct Log<'a> {
    groups: &'a [GroupChecks<'a>],
    swap: Vec<GroupRecord<'a>>,
}

/// Round one supplies the empty table and assembly for the first Image pass.
pub fn placeholder(context: &Context, out: &RunDir) -> Result<HookResult, String> {
    let embed = write_render(context, out, &Table::default())?;
    Ok(HookResult {
        embed: vec![embed],
        ..HookResult::new()
    })
}

/// Round two checks every group and set, then generates the populated table and blob requests.
pub fn run(context: &Context, out: &RunDir) -> Result<HookResult, String> {
    let file = context
        .facts
        .as_deref()
        .ok_or("embed round 2 needs a facts file")?;
    let facts = Facts::read(out, file)?;
    if !facts
        .sets
        .iter()
        .map(|set| &set.name)
        .eq(&context.build.sets)
    {
        return Err("invalid facts: module sets disagree with context build.sets".to_string());
    }
    if facts.sets.len() > crate::MAX_SETS {
        return Ok(HookResult::rejected(vec![too_many_sets(facts.sets.len())]));
    }

    let groups = check_groups(context, &facts)?;
    let mut problems = group_problems(&groups);
    if !problems.is_empty() {
        out.write_json(
            "log.json",
            &Log {
                groups: &groups,
                swap: Vec::new(),
            },
        )?;
        let plugin = context.plugin.name.as_deref().unwrap_or("module-swap");
        problems.push(format!(
            "{} module group checks failed (details in {plugin}.embed-2.json)",
            problems.len()
        ));
        return Ok(HookResult::rejected(problems));
    }

    let members: BTreeSet<_> = context
        .modules
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    let mut problems = stock::conflicts(&members, &facts.kernel);
    let stock = stock::collect(&members, &facts.sets, &mut problems)?;
    if !problems.is_empty() {
        out.write_json(
            "log.json",
            &Log {
                groups: &groups,
                swap: Vec::new(),
            },
        )?;
        problems.push(format!("{} module swap checks failed", problems.len()));
        return Ok(HookResult::rejected(problems));
    }

    let table = Table::new(context, stock)?;
    out.write_json(
        "log.json",
        &Log {
            groups: &groups,
            swap: table.records(),
        },
    )?;
    let record = summary(context, &groups);
    let size = serde_json::to_vec(&record)
        .map_err(|error| format!("cannot serialize record: {error}"))?
        .len();
    if size > RECORD_LIMIT {
        return Ok(HookResult::rejected(vec![format!(
            "module swap record is {size} bytes, more than {RECORD_LIMIT}"
        )]));
    }
    let embed = write_render(context, out, &table)?;
    Ok(HookResult {
        embed: vec![embed],
        record: Some(record),
        ..HookResult::new()
    })
}

fn check_groups<'a>(context: &'a Context, facts: &Facts) -> Result<Vec<GroupChecks<'a>>, String> {
    let mut built = BTreeMap::new();
    for module in &facts.kernel.built {
        for (symbol, crc) in &module.exports {
            built.insert(
                symbol.clone(),
                (crc.clone().unwrap_or_default(), module.file.clone()),
            );
        }
    }
    let read = facts
        .sets
        .iter()
        .map(read_view)
        .collect::<Result<Vec<_>, _>>()?;
    let mut groups = Vec::new();
    for group in &context.groups {
        let fact = facts
            .groups
            .iter()
            .find(|entry| entry.id == group.id)
            .ok_or_else(|| format!("invalid facts: missing module group {}", group.id))?;
        let mut members = BTreeMap::new();
        for entry in &fact.members {
            let name = entry
                .file
                .strip_suffix(".ko")
                .ok_or_else(|| {
                    format!(
                        "invalid facts: group {} member {:?} is missing .ko",
                        group.id, entry.file
                    )
                })?
                .replace('-', "_");
            let info = entry.module.parse.as_result().map_err(|error| {
                format!(
                    "invalid facts: group {} member {}: {error}",
                    group.id, entry.file
                )
            })?;
            members.insert(name, info);
        }
        if members.len() != group.members.len()
            || group.members.iter().any(|name| !members.contains_key(name))
        {
            return Err(format!(
                "invalid facts: members of group {} disagree with context",
                group.id
            ));
        }
        let computed = fact
            .crcs
            .iter()
            .map(|(name, symbols)| (name.clone(), symbols.iter().cloned().collect()))
            .collect();
        let checks = facts
            .sets
            .iter()
            .zip(&read)
            .map(|(set, stock)| {
                checks::run(&checks::Input {
                    module_set: &set.name,
                    members: &members,
                    stock,
                    scope: &set.scope,
                    vmlinux: &facts.kernel.exports,
                    built: &built,
                    computed: &computed,
                    complete: &fact.complete,
                    msm: &fact.msm,
                })
            })
            .collect();
        groups.push(GroupChecks {
            id: &group.id,
            name: &group.name,
            checks,
        });
    }
    Ok(groups)
}

fn read_view(set: &Set) -> Result<Vec<StockModule<'_>>, String> {
    set.read
        .iter()
        .map(|entry| {
            let (partition, _) = entry.file.split_once('/').ok_or_else(|| {
                format!(
                    "invalid facts: module set {} file {:?} has no partition",
                    set.name, entry.file
                )
            })?;
            let info = set
                .file(&entry.file)?
                .module
                .parse
                .as_result()
                .map_err(|error| {
                    format!(
                        "invalid facts: module set {} file {} in read view: {error}",
                        set.name, entry.file
                    )
                })?;
            Ok(StockModule {
                name: &entry.name,
                partition,
                info,
            })
        })
        .collect()
}

fn group_problems(groups: &[GroupChecks<'_>]) -> Vec<String> {
    let mut problems = Vec::new();
    for group in groups {
        for check in &group.checks {
            for problem in &check.problems {
                problems.push(format!("{} on {}: {problem}", group.name, check.module_set));
            }
        }
    }
    problems
}

fn summary(context: &Context, groups: &[GroupChecks<'_>]) -> Record {
    Record {
        groups: context
            .groups
            .iter()
            .map(|group| GroupSummary {
                id: group.id.clone(),
                name: group.name.clone(),
                members: group.members.len(),
            })
            .collect(),
        sets: context
            .build
            .sets
            .iter()
            .enumerate()
            .map(|(index, name)| SetSummary {
                name: name.clone(),
                checks: groups.len(),
                problems: groups
                    .iter()
                    .map(|group| group.checks[index].problems.len())
                    .sum(),
            })
            .collect(),
    }
}

fn write_render(context: &Context, out: &RunDir, table: &Table<'_>) -> Result<Embed, String> {
    let [feature] = context.features.as_slice() else {
        return Err("module swap needs one generated feature in the embed context".to_string());
    };
    validate_relative(&feature.id)?;
    let mut paths = BTreeMap::new();
    for declared in &feature.generated {
        if let Some(dir) = declared.strip_suffix('/') {
            validate_relative(dir)?;
            continue;
        }
        validate_relative(declared)?;
        let name = declared.rsplit('/').next().unwrap_or(declared);
        if !matches!(name, BLOBS_FILE | TABLE_FILE) || paths.insert(name, declared).is_some() {
            return Err(format!(
                "unexpected generated path {declared:?} for {}",
                feature.id
            ));
        }
    }
    let (Some(blobs), Some(header)) = (paths.get(BLOBS_FILE), paths.get(TABLE_FILE)) else {
        return Err(format!(
            "feature {} must declare {BLOBS_FILE} and {TABLE_FILE}",
            feature.id
        ));
    };
    let mut files = Vec::new();
    for (path, text) in [
        (blobs, table.render_blobs()),
        (header, table.render_table()),
    ] {
        out.write(&format!("files/{}/{path}", feature.id), text.as_bytes())?;
        files.push((*path).clone());
    }
    Ok(Embed {
        feature: feature.id.clone(),
        files,
        blobs: table.blobs(),
    })
}
