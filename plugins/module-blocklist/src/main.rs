// SPDX-License-Identifier: GPL-2.0

//! The module-blocklist plugin: lunar's build hooks for the kernel
//! blocklist of core/blocklist. lunar runs it in its sandbox with the
//! context in `$LUNAR_PLUGIN_CONTEXT` (and on stdin); it writes
//! `result.json` into `$LUNAR_PLUGIN_OUT`, the run directory. Exit 0 means
//! the result is there; problems of the build are `errors` of the result.

#![forbid(unsafe_code)]

mod blocklist;
mod protocol;

use std::env;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use protocol::{
    Context,
    HookResult,
    RESULT_FILE,
    SCHEMA_VERSION, //
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("module-blocklist: {err}");
            ExitCode::FAILURE
        }
    }
}

fn read_context() -> Result<String, String> {
    match env::var_os("LUNAR_PLUGIN_CONTEXT") {
        Some(path) => fs::read_to_string(&path)
            .map_err(|err| format!("cannot read {}: {err}", PathBuf::from(path).display())),
        None => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|err| format!("cannot read the context from stdin: {err}"))?;
            Ok(text)
        }
    }
}

/// The answer to `context`.
fn answer(context: &Context) -> HookResult {
    if context.schema_version != SCHEMA_VERSION {
        return HookResult::rejected(vec![format!(
            "context schema_version {} is not {SCHEMA_VERSION}",
            context.schema_version
        )]);
    }
    match context.stage.as_str() {
        "plan" => blocklist::plan(context),
        "configure" => blocklist::configure(context),
        other => HookResult::rejected(vec![format!("unknown stage {other:?}")]),
    }
}

fn run() -> Result<(), String> {
    let text = read_context()?;
    let context: Context =
        serde_json::from_str(&text).map_err(|err| format!("invalid context: {err}"))?;
    let out =
        env::var_os("LUNAR_PLUGIN_OUT").map_or_else(|| context.run.dir.clone(), PathBuf::from);
    let mut bytes = serde_json::to_vec_pretty(&answer(&context))
        .map_err(|err| format!("cannot write the result: {err}"))?;
    bytes.push(b'\n');
    let file = out.join(RESULT_FILE);
    fs::write(&file, bytes).map_err(|err| format!("cannot write {}: {err}", file.display()))
}
