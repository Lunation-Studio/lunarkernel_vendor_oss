// SPDX-License-Identifier: GPL-2.0

//! Build hooks for the kernel module swap table of `core/module_swap`.

#![forbid(unsafe_code)]

mod checks;
mod embed;
mod facts;
mod protocol;
mod render;
mod stock;

use std::process::ExitCode;

use protocol::{
    Context,
    HookResult,
    RunDir,
    SCHEMA_VERSION, //
};

/// The kernel reserves 30 bits for module sets.
const MAX_SETS: usize = 30;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("module-swap: {error}");
            ExitCode::FAILURE
        }
    }
}

fn too_many_sets(count: usize) -> String {
    format!("{count} module sets are allowlisted; at most {MAX_SETS} fit the mask")
}

/// The feature that embeds the module groups: the one feature that names
/// this plugin (`targets`).
fn consumer(context: &Context) -> Result<&str, String> {
    match context.targets.as_slice() {
        [one] => Ok(one),
        others => Err(format!(
            "plugin module-swap drives exactly one feature, the one that embeds the module groups, and {} name it{}",
            others.len(),
            if others.is_empty() {
                String::new()
            } else {
                format!(" ({})", others.join(", "))
            }
        )),
    }
}

fn plan(context: &Context) -> HookResult {
    let feature = match consumer(context) {
        Ok(feature) => feature,
        Err(problem) => return HookResult::rejected(vec![problem]),
    };
    let mut result = HookResult::new();
    if !context.groups.is_empty() {
        result.select.push(feature.to_string());
        let count = context.build.sets.len();
        if count > MAX_SETS {
            result.errors.push(too_many_sets(count));
        }
    }
    result
}

fn answer(context: &Context, out: &RunDir) -> Result<HookResult, String> {
    if context.schema_version != SCHEMA_VERSION {
        return Ok(HookResult::rejected(vec![format!(
            "context schema_version {} is not {SCHEMA_VERSION}",
            context.schema_version
        )]));
    }
    match context.stage.as_str() {
        "plan" => Ok(plan(context)),
        "embed" => match context.round {
            Some(1) => embed::placeholder(context, out),
            Some(2) => embed::run(context, out),
            Some(round) => Ok(HookResult::rejected(vec![format!(
                "unknown embed round {round}"
            )])),
            None => Ok(HookResult::rejected(vec!["missing embed round".into()])),
        },
        other => Ok(HookResult::rejected(vec![format!(
            "unknown stage {other:?}"
        )])),
    }
}

fn run() -> Result<(), String> {
    let context = Context::read()?;
    let out = RunDir::from_context(&context)?;
    out.write_json("result.json", &answer(&context, &out)?)
}
