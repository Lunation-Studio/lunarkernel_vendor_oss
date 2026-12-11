// SPDX-License-Identifier: GPL-2.0

//! The build hooks of the lunar crate: reads the context from the file that
//! `LUNAR_PLUGIN_CONTEXT` names or from stdin and answers its stage. `scan` scans the copies
//! below `/lunar/in`; `generate` renders the requests of the context and reads no file;
//! `inspect` reads the copies of objects below `/lunar/in`. Each writes `result.json` in the run
//! directory (`LUNAR_PLUGIN_OUT`, else `run.dir` of the context).

#![forbid(unsafe_code)]

use std::env;
use std::fs::{
    self,
    OpenOptions, //
};
use std::io::{
    self,
    Read,
    Write, //
};
use std::path::{
    Path,
    PathBuf, //
};
use std::process::ExitCode;

use lunar_rust::generate_protocol::{
    self,
    GenerateContext, //
};
use lunar_rust::inspect_protocol::{
    self,
    InspectContext, //
};
use lunar_rust::protocol::{
    self,
    ScanContext, //
};
use serde::Deserialize;

/// The exit status of a context the plugin cannot read.
const UNREADABLE_CONTEXT: u8 = 4;

/// A context of one of the stages the plugin answers.
enum Context {
    Scan(ScanContext),
    Generate(GenerateContext),
    Inspect(InspectContext),
}

/// What every context says first: its stage and schema version.
#[derive(Deserialize)]
struct Probe {
    stage: lunar_rust::Stage,
    schema_version: u32,
}

fn main() -> ExitCode {
    let context = match read_context() {
        Ok(context) => context,
        Err(error) => {
            eprintln!("lunar-rust: {error}");
            return ExitCode::from(UNREADABLE_CONTEXT);
        }
    };
    let done = match &context {
        Context::Scan(context) => run_scan(context),
        Context::Generate(context) => run_generate(context),
        Context::Inspect(context) => run_inspect(context),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lunar-rust: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the context from the file named by lunar or from stdin.
fn read_context() -> Result<Context, String> {
    let mut text = String::new();
    match env::var_os("LUNAR_PLUGIN_CONTEXT").map(PathBuf::from) {
        Some(path) => {
            text = fs::read_to_string(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        }
        None => {
            io::stdin()
                .read_to_string(&mut text)
                .map_err(|error| format!("cannot read the context from stdin: {error}"))?;
        }
    }
    let probe: Probe =
        serde_json::from_str(&text).map_err(|error| format!("invalid context: {error}"))?;
    let want = match probe.stage {
        lunar_rust::Stage::Scan => protocol::SCAN_SCHEMA_VERSION,
        lunar_rust::Stage::Generate => generate_protocol::GENERATE_SCHEMA_VERSION,
        lunar_rust::Stage::Inspect => inspect_protocol::INSPECT_SCHEMA_VERSION,
        stage => return Err(format!("unknown stage {:?}", stage.as_str())),
    };
    if probe.schema_version != want {
        return Err(format!(
            "context schema_version {} is not {want}",
            probe.schema_version
        ));
    }
    let invalid = |error: serde_json::Error| format!("invalid context: {error}");
    Ok(match probe.stage {
        lunar_rust::Stage::Generate => {
            Context::Generate(serde_json::from_str(&text).map_err(invalid)?)
        }
        lunar_rust::Stage::Inspect => {
            Context::Inspect(serde_json::from_str(&text).map_err(invalid)?)
        }
        _ => Context::Scan(serde_json::from_str(&text).map_err(invalid)?),
    })
}

/// The run directory to write `result.json` to.
fn out_dir(run: &Path) -> Result<PathBuf, String> {
    let out = env::var_os("LUNAR_PLUGIN_OUT").map_or_else(|| run.to_path_buf(), PathBuf::from);
    if out.as_os_str().is_empty() {
        return Err("missing run directory".to_string());
    }
    Ok(out)
}

/// Writes `bytes` to a new `result.json` in `out`.
fn write_result(out: &Path, bytes: &[u8]) -> Result<(), String> {
    let path = out.join("result.json");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn run_scan(context: &ScanContext) -> Result<(), String> {
    let out = out_dir(&context.run.dir)?;
    let result = lunar_rust::scan::run(context, Path::new(protocol::SCAN_INPUT_DIR));
    write_result(&out, &lunar_rust::scan::to_json(&result))
}

fn run_generate(context: &GenerateContext) -> Result<(), String> {
    let out = out_dir(&context.run.dir)?;
    let result = lunar_rust::generate::run(context);
    write_result(&out, &lunar_rust::generate::to_json(&result))
}

fn run_inspect(context: &InspectContext) -> Result<(), String> {
    let out = out_dir(&context.run.dir)?;
    let result = lunar_rust::inspect::run(context, Path::new(inspect_protocol::INSPECT_INPUT_DIR));
    write_result(&out, &lunar_rust::inspect::to_json(&result))
}
