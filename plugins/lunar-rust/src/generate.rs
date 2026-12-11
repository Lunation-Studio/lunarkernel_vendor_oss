// SPDX-License-Identifier: GPL-2.0

//! The `generate` hook: renders each unit of the context from the requests lunar judged. The
//! plugin reads no file; lunar checks the result and writes it.

use crate::error::Result;
use crate::generate_protocol::{
    self,
    FeatureRequest,
    GenerateContext,
    GenerateFailure,
    GenerateFailureKind,
    GenerateRequest,
    GenerateResult,
    GenerateUnitResult,
    GeneratedFile,
    Member,
    RuntimeFiles,
    RuntimeRequest, //
};
use crate::render::{
    ext,
    glue,
    native,
    trace, //
};

/// The result of every unit of `context`, in its order.
pub fn run(context: &GenerateContext) -> GenerateResult {
    let units = context
        .units
        .iter()
        .map(|unit| {
            let rendered = match &unit.request {
                GenerateRequest::Feature(request) => feature(&context.marker, request),
                GenerateRequest::Runtime(request) => Ok(runtime(&context.marker, request)),
            };
            match rendered {
                Ok(mut result) => {
                    result.id = unit.id.clone();
                    result
                }
                Err(error) => GenerateUnitResult {
                    id: unit.id.clone(),
                    failure: Some(GenerateFailure {
                        kind: GenerateFailureKind::Malformed,
                        chain: error.chain().to_vec(),
                    }),
                    ..GenerateUnitResult::default()
                },
            }
        })
        .collect();
    GenerateResult {
        schema_version: generate_protocol::GENERATE_SCHEMA_VERSION,
        units,
    }
}

/// The result as `result.json` holds it.
pub fn to_json(result: &GenerateResult) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(result).expect("a generate result serializes");
    bytes.push(b'\n');
    bytes
}

fn file(path: String, text: String) -> GeneratedFile {
    GeneratedFile { path, text }
}

/// Where a member goes when it is added at the end of `object`: after the sources the object
/// has and the members of this result added to it before.
fn end_of(request: &FeatureRequest, members: &[Member], object: &str) -> Result<u32> {
    let sources = request
        .objects
        .iter()
        .find(|o| o.name == object)
        .map(|o| o.sources.len())
        .ok_or_else(|| crate::error::Error::msg(format!("no object {object}")))?;
    let added = members.iter().filter(|m| m.object == object).count();
    Ok(u32::try_from(sources + added).expect("an object has few sources"))
}

/// The files of one staged feature: the object glue or the native exports, then the trace
/// events, in the order staging adds them.
fn feature(marker: &str, request: &FeatureRequest) -> Result<GenerateUnitResult> {
    let mut result = GenerateUnitResult::default();
    for unit in &request.glue {
        let object = request
            .objects
            .iter()
            .find(|o| o.name == unit.object)
            .ok_or_else(|| crate::error::Error::msg(format!("no glue object {}", unit.object)))?;
        let position = glue::glue_position(object)?;
        let generated = glue::glue_leaf(&object.name);
        let text = glue::render_glue(marker, &object.name, &unit.glue)?;
        result.files.push(file(generated.clone(), text));
        result.members.push(Member {
            object: object.name.clone(),
            file: generated,
            index: u32::try_from(position).expect("an object has few sources"),
        });
    }
    if let Some(helpers) = &request.helper_header {
        result.files.push(file(
            glue::HELPER_BINDGEN_HEADER.to_string(),
            glue::helper_bindgen_header(marker, helpers),
        ));
    }
    for exports in &request.native {
        let (leaf, c, types) = native::render(marker, &request.objects, exports);
        if !types.is_empty() {
            result.append.push(file(exports.root.clone(), types));
        }
        let index = end_of(request, &result.members, &exports.object)?;
        result.files.push(file(leaf.clone(), c));
        result.members.push(Member {
            object: exports.object.clone(),
            file: leaf,
            index,
        });
    }
    if !request.traces.is_empty() {
        let first = request
            .objects
            .first()
            .ok_or_else(|| crate::error::Error::msg("trace generation needs an object"))?;
        let mut systems = Vec::new();
        for traced in &request.traces {
            result.files.push(file(
                trace::header_name(&traced.system),
                trace::header(marker, &traced.system),
            ));
            result
                .append
                .push(file(traced.path.clone(), trace::types(&traced.system)));
            systems.push(&traced.system);
        }
        result.files.push(file(
            trace::GENERATED.to_string(),
            trace::c(marker, &systems),
        ));
        let index = end_of(request, &result.members, &first.name)?;
        result.members.push(Member {
            object: first.name.clone(),
            file: trace::GENERATED.to_string(),
            index,
        });
        result.flags.local_include_dirs.push(".".to_string());
    }
    Ok(result)
}

/// The extension layout files of the runtime unit.
fn runtime(marker: &str, request: &RuntimeRequest) -> GenerateUnitResult {
    GenerateUnitResult {
        runtime: Some(RuntimeFiles {
            ext_layout_h: ext::header(marker, request),
            ext_layout_rs: request.provider_builtin.then(|| ext::rust(marker, request)),
        }),
        ..GenerateUnitResult::default()
    }
}
