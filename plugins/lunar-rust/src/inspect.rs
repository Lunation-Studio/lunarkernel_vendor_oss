// SPDX-License-Identifier: GPL-2.0

//! The `inspect` hook: the facts and findings of the object gates for every unit of the context,
//! from the copies of the unit's objects, of the image and of the DWARF text below the input
//! directory. lunar keeps every judgment: the slots against `[kmi] slots`, the legacy list
//! against the declarations, the by-value aggregates it approves, the export records and
//! markers against the exports it derived, the glue kCFI against the feature's baseline and
//! whether a unit needs objects at all.
//!
//! The result follows the context: one entry per unit in the context's order, in each one entry
//! per gate of the context that applies to the unit's kind, in the context's order, and every
//! kind of fact of the unit's kind. A gate's error is a finding when it has one of the gate's
//! codes, and fails the gate otherwise: `unreadable` when an input could not be read,
//! `malformed` when it was read and is wrong. The chain of a failure starts at what the gate
//! says; lunar puts the feature and the gate in front of it. Paths in messages are those of the
//! objects in the unit (`objects` of the context) and `vmlinux` for the image; lunar prints the
//! paths in the build itself.
//!
//! The plugin opens only the files that the context lists, below the input directory, and lists
//! no directory. Messages, chains and notes have their control characters escaped as the scan's
//! are, and each is cut to [`INSPECT_TEXT_LIMIT`] bytes.

pub mod exports;
pub mod glue;
pub mod hooks;
pub mod kcfi;
pub mod legacy;
pub mod signature;
pub mod slots;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::path::{
    Path,
    PathBuf, //
};

use crate::error::{
    Context,
    Error,
    Result, //
};
use crate::inspect_protocol::{
    Branch,
    ByValueUses,
    CheckedCall,
    ExportMarkers,
    ExportRecords,
    GlueFunction,
    GlueKcfi,
    GlueOwner,
    IndirectCall,
    InspectContext,
    InspectFacts,
    InspectFinding,
    InspectGate,
    InspectNote,
    InspectObject,
    InspectResult,
    InspectUnit,
    InspectUnitResult,
    KcfiChecks,
    LegacyList,
    ObjectMarkers,
    ObjectSlots,
    SlotRecords,
    UnitKind,
    INSPECT_SCHEMA_VERSION,
    INSPECT_TEXT_LIMIT, //
};
use crate::protocol::{
    Fact,
    Failure,
    FailureKind, //
};
use crate::render::glue::glue_leaf;
use crate::scan::escape;

use self::exports::object_of;
use self::hooks::HookGate;
use self::kcfi::KcfiFunction;

/// The gates this plugin answers, as plugin.toml declares them.
pub const GATES: [&str; 5] = [SIGNATURE, HOOKS, SLOT_RECORDS, LEGACY_LIST, EXPORT_RECORDS];

const SIGNATURE: &str = "signature";
const HOOKS: &str = "hooks";
const SLOT_RECORDS: &str = "slot-records";
const LEGACY_LIST: &str = "legacy-list";
const EXPORT_RECORDS: &str = "export-records";

/// The code of a C/Rust pair whose signatures differ.
pub const SIGNATURE_MISMATCH: &str = "kmi.signature_mismatch";

/// The kind of unit a gate answers for; `None` for a gate this plugin does not have.
fn gate_kind(gate: &str) -> Option<UnitKind> {
    match gate {
        SIGNATURE | HOOKS | SLOT_RECORDS | EXPORT_RECORDS => Some(UnitKind::Built),
        LEGACY_LIST => Some(UnitKind::Image),
        _ => None,
    }
}

/// A gate's answer for one unit: its findings, or why it has none.
type Answer = std::result::Result<Vec<InspectFinding>, Failure>;

/// What one gate of a unit gives: its answer, its fact and its notes.
struct Gate<T> {
    answer: Answer,
    fact: Fact<T>,
    notes: Vec<InspectNote>,
}

impl<T> Gate<T> {
    /// A gate that failed with `error`.
    fn failed(error: &Error, notes: Vec<InspectNote>) -> Self {
        Self {
            answer: Err(failure(error)),
            fact: Fact::Unreadable {
                chain: error.chain().to_vec(),
            },
            notes,
        }
    }
}

/// The failure of a gate that `error` stopped.
fn failure(error: &Error) -> Failure {
    Failure {
        kind: if error.is_unreadable() {
            FailureKind::Unreadable
        } else {
            FailureKind::Malformed
        },
        chain: error.chain().to_vec(),
    }
}

/// The ELF object `name` with the bytes `data`; one that does not parse cannot be read.
fn parse<'a>(name: &str, data: &'a [u8]) -> Result<object::File<'a>> {
    object::File::parse(data)
        .map_err(Error::unreadable)
        .with_context(|| format!("cannot read {name}"))
}

/// The copies of one unit's objects: the files of `objects` of the context below its directory.
pub struct Objects {
    dir: PathBuf,
    names: BTreeSet<String>,
}

impl Objects {
    /// The objects `names` of the unit whose copies are below `dir`.
    pub fn new(dir: PathBuf, names: &[String]) -> Self {
        Self {
            dir,
            names: names.iter().cloned().collect(),
        }
    }

    /// Whether the unit has the object `name`.
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// The bytes of the object `name`, which the unit must have.
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        if !self.contains(name) {
            return Err(Error::unreadable("lunar did not copy it"))
                .context(format!("cannot read {name}"));
        }
        read_input(&self.dir, name)
    }
}

/// `path` when it is a plain relative path below the input directory.
fn relative(path: &str) -> Result<&str> {
    if path.is_empty()
        || path
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | "..") || part.contains('\0'))
    {
        return Err(Error::unreadable(format!("invalid input path {path:?}")));
    }
    Ok(path)
}

/// The bytes of the regular file `name` below `dir`.
fn read_input(dir: &Path, name: &str) -> Result<Vec<u8>> {
    read_named(dir, name, &format!("cannot read {name}"))
}

/// The bytes of the regular file `name` below `dir`, with `context` in front of an error.
fn read_named(dir: &Path, name: &str, context: &str) -> Result<Vec<u8>> {
    let path = dir.join(relative(name).context(context)?);
    let failed = |error: std::io::Error| Error::unreadable(error);
    let metadata = fs::symlink_metadata(&path)
        .map_err(failed)
        .context(context)?;
    if !metadata.is_file() {
        return Err(Error::unreadable("not a regular file")).context(context);
    }
    fs::read(&path).map_err(failed).context(context)
}

/// Inspects every unit of `context`, whose copies lie below `input`.
pub fn run(context: &InspectContext, input: &Path) -> InspectResult {
    // Every unit reads the image: a built unit's C callers are in it.
    let image = if context.units.is_empty() {
        Err(Error::msg("no unit reads the image"))
    } else {
        read_named(input, &context.vmlinux, "cannot read vmlinux")
    };
    let kernel = match &image {
        Ok(data) if context.units.iter().any(|u| u.kind == UnitKind::Built) => HookGate::new(data),
        Ok(_) => Err(Error::msg("no built unit")),
        Err(error) => Err(error.clone()),
    };
    let mut result = InspectResult {
        schema_version: INSPECT_SCHEMA_VERSION,
        units: context
            .units
            .iter()
            .map(|unit| match unit.kind {
                UnitKind::Built => built_unit(context, unit, input, &kernel),
                UnitKind::Image => image_unit(context, unit, &image),
            })
            .collect(),
    };
    for unit in &mut result.units {
        escape_unit(unit);
    }
    result
}

/// The result as `result.json` holds it.
pub fn to_json(result: &InspectResult) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(result).expect("an inspect result serializes");
    bytes.push(b'\n');
    bytes
}

/// `text` escaped and cut to the most bytes lunar takes.
fn bounded(text: &str) -> String {
    let mut text = escape(text);
    if text.len() > INSPECT_TEXT_LIMIT {
        let mut end = INSPECT_TEXT_LIMIT - "...".len();
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("...");
    }
    text
}

/// Escapes and bounds the messages, chains and notes of `unit`.
fn escape_unit(unit: &mut InspectUnitResult) {
    fn chain(chain: &mut [String]) {
        for link in chain {
            *link = bounded(link);
        }
    }
    fn fact<T>(fact: &mut Option<Fact<T>>) {
        if let Some(Fact::Unreadable { chain: links }) = fact {
            chain(links);
        }
    }
    for gate in &mut unit.gates {
        for finding in &mut gate.findings {
            finding.message = bounded(&finding.message);
        }
        if let Some(failure) = &mut gate.failure {
            chain(&mut failure.chain);
        }
    }
    for note in &mut unit.notes {
        note.text = bounded(&note.text);
    }
    fact(&mut unit.facts.kcfi);
    fact(&mut unit.facts.slot_records);
    fact(&mut unit.facts.by_value_uses);
    fact(&mut unit.facts.export_records);
    fact(&mut unit.facts.export_markers);
    fact(&mut unit.facts.glue_kcfi);
    fact(&mut unit.facts.legacy);
}

/// The entries of the gates of `context` for a unit of `kind`, from `answer` of each gate the
/// plugin has.
fn gates(
    context: &InspectContext,
    kind: UnitKind,
    mut answer: impl FnMut(&str) -> Option<Answer>,
) -> Vec<InspectGate> {
    context
        .gates
        .iter()
        .filter(|gate| gate_kind(gate).is_none_or(|gate| gate == kind))
        .map(|gate| {
            let answer = answer(gate).unwrap_or_else(|| {
                Err(Failure {
                    kind: FailureKind::Internal,
                    chain: vec![format!("lunar-rust has no inspect gate {gate:?}")],
                })
            });
            match answer {
                Ok(findings) => InspectGate {
                    gate: gate.clone(),
                    findings,
                    failure: None,
                },
                Err(failure) => InspectGate {
                    gate: gate.clone(),
                    findings: Vec::new(),
                    failure: Some(failure),
                },
            }
        })
        .collect()
}

/// Whether `context` asks for `gate`.
fn asked(context: &InspectContext, gate: &str) -> bool {
    context.gates.iter().any(|g| g == gate)
}

fn built_unit(
    context: &InspectContext,
    unit: &InspectUnit,
    input: &Path,
    kernel: &Result<HookGate>,
) -> InspectUnitResult {
    let objects = relative(&unit.dir)
        .with_context(|| format!("cannot read the objects of {}", unit.id))
        .map(|dir| Objects::new(input.join(dir), &unit.objects));
    let (signature, hooks, slots, exports) = match &objects {
        Ok(objects) => (
            signature_gate(unit, input, objects),
            hooks_gate(unit, objects, kernel),
            slot_gate(unit, objects),
            export_gate(context, unit, objects),
        ),
        Err(error) => (
            Gate::failed(error, Vec::new()),
            Gate::failed(error, Vec::new()),
            Gate::failed(error, Vec::new()),
            Gate::failed(error, Vec::new()),
        ),
    };
    let (export_records, export_markers, glue_kcfi) = split(exports.fact);
    let mut notes = Vec::new();
    if asked(context, SIGNATURE) {
        notes.extend(signature.notes);
    }
    if asked(context, HOOKS) {
        notes.extend(hooks.notes);
    }
    if asked(context, SLOT_RECORDS) {
        notes.extend(slots.notes);
    }
    InspectUnitResult {
        id: unit.id.clone(),
        gates: gates(context, UnitKind::Built, |gate| match gate {
            SIGNATURE => Some(signature.answer.clone()),
            HOOKS => Some(hooks.answer.clone()),
            SLOT_RECORDS => Some(slots.answer.clone()),
            EXPORT_RECORDS => Some(exports.answer.clone()),
            _ => None,
        }),
        facts: InspectFacts {
            kcfi: Some(hooks.fact),
            slot_records: Some(slots.fact),
            by_value_uses: Some(signature.fact),
            export_records: Some(export_records),
            export_markers: Some(export_markers),
            glue_kcfi: Some(glue_kcfi),
            ..InspectFacts::default()
        },
        notes,
    }
}

fn image_unit(
    context: &InspectContext,
    unit: &InspectUnit,
    image: &Result<Vec<u8>>,
) -> InspectUnitResult {
    let legacy = match image
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|data| legacy::read_list(data))
    {
        Ok(list) => Gate {
            answer: Ok(Vec::new()),
            fact: Fact::Complete {
                value: match list {
                    None => LegacyList::Absent,
                    Some(entries) => LegacyList::Present { entries },
                },
            },
            notes: Vec::new(),
        },
        Err(error) => Gate::failed(&error, Vec::new()),
    };
    InspectUnitResult {
        id: unit.id.clone(),
        gates: gates(context, UnitKind::Image, |gate| {
            (gate == LEGACY_LIST).then(|| legacy.answer.clone())
        }),
        facts: InspectFacts {
            legacy: Some(legacy.fact),
            ..InspectFacts::default()
        },
        notes: Vec::new(),
    }
}

/// The signature gate: the DWARF text of each object lunar selected, against the symbols the
/// object defines.
fn signature_gate(unit: &InspectUnit, input: &Path, objects: &Objects) -> Gate<ByValueUses> {
    let mut check = signature::Check::default();
    let mut read = Vec::new();
    for dwarf in &unit.dwarf {
        let added = objects
            .read(&dwarf.object)
            .and_then(|data| signature::defined_symbols(&dwarf.object, &data))
            .and_then(|symbols| {
                let text = read_input(input, &dwarf.text)?;
                check.add(&String::from_utf8_lossy(&text), &symbols)
            })
            .with_context(|| format!("signature check of {}", dwarf.object));
        if let Err(error) = added {
            return Gate::failed(&error, Vec::new());
        }
        read.push(dwarf.object.clone());
    }
    let mut uses = Vec::new();
    let finished = check.finish(&mut uses);
    let fact = Fact::Complete {
        value: ByValueUses {
            objects: read,
            uses,
        },
    };
    match finished {
        Ok(notes) => Gate {
            answer: Ok(Vec::new()),
            fact,
            notes: notes
                .into_iter()
                .map(|text| InspectNote {
                    gate: SIGNATURE.to_string(),
                    object: None,
                    text,
                })
                .collect(),
        },
        Err(error) => Gate {
            answer: Ok(vec![InspectFinding {
                code: SIGNATURE_MISMATCH.to_string(),
                object: None,
                message: format!("{error:#}"),
            }]),
            fact,
            notes: Vec::new(),
        },
    }
}

/// The kCFI hook gate: every object's probe and parameter definitions and registered routes,
/// then the indirect calls of the Rust roots unless the unit provides the runtime.
fn hooks_gate(
    unit: &InspectUnit,
    objects: &Objects,
    kernel: &Result<HookGate>,
) -> Gate<KcfiChecks> {
    let mut probes = Vec::new();
    let mut notes = Vec::new();
    let note = |object: &str, text: String| InspectNote {
        gate: HOOKS.to_string(),
        object: Some(object.to_string()),
        text,
    };
    let mut checked = || -> Result<()> {
        // A unit without objects has nothing to check; lunar decides whether it needs some.
        if unit.objects.is_empty() {
            return Ok(());
        }
        let kernel = kernel.as_ref().map_err(Clone::clone)?;
        let build = unit
            .build
            .as_ref()
            .with_context(|| format!("the built unit {} has no build description", unit.id))?;
        let gate = kernel.with_feature(objects, build)?;
        for object in &unit.objects {
            let data = objects.read(object)?;
            // The contexts are the ones lunar put around these checks when it ran them itself.
            for (probe, text) in gate
                .check_object(object, &data)
                .map_err(about(object))
                .with_context(|| format!("feature {} kCFI hook gate", unit.id))?
            {
                probes.push(probe);
                notes.push(note(object, text));
            }
            for text in gate
                .check_call_routes(object, &data)
                .map_err(about(object))
                .with_context(|| format!("feature {} registered indirect-call gate", unit.id))?
            {
                notes.push(note(object, text));
            }
        }
        if !unit.provider {
            for (object, text) in gate.check_indirect(objects, build)? {
                notes.push(note(&object, text));
            }
        }
        Ok(())
    };
    match checked() {
        Ok(()) => Gate {
            answer: Ok(Vec::new()),
            fact: Fact::Complete {
                value: KcfiChecks { probes },
            },
            notes,
        },
        Err(error) => match error.code() {
            Some(coded) => Gate {
                answer: Ok(vec![InspectFinding {
                    code: coded.code.to_string(),
                    object: coded.object.clone().filter(|o| objects.contains(o)),
                    message: format!("{error:#}"),
                }]),
                fact: Fact::Complete {
                    value: KcfiChecks { probes },
                },
                notes,
            },
            None => Gate::failed(&error, notes),
        },
    }
}

/// `error` about `object` when it is a finding: a finding of an object's records is about that
/// object, whoever's the caller.
fn about(object: &str) -> impl Fn(Error) -> Error + '_ {
    move |error| match error.code() {
        Some(coded) => {
            let code = coded.code;
            error.coded(code, Some(object.to_string()))
        }
        None => error,
    }
}

/// The slot records of every object of the unit.
fn slot_gate(unit: &InspectUnit, objects: &Objects) -> Gate<SlotRecords> {
    let mut found = Vec::new();
    for object in &unit.objects {
        let records = objects.read(object).and_then(|data| {
            slots::records(&data)
                .with_context(|| format!("{}: cannot read the slot records of {object}", unit.id))
        });
        match records {
            Ok(records) if records.is_empty() => {}
            Ok(records) => found.push(ObjectSlots {
                object: object.clone(),
                records,
            }),
            Err(error) => return Gate::failed(&error, Vec::new()),
        }
    }
    Gate {
        answer: Ok(Vec::new()),
        fact: Fact::Complete {
            value: SlotRecords { objects: found },
        },
        notes: Vec::new(),
    }
}

/// The facts of the export gate.
struct ExportFacts {
    records: ExportRecords,
    markers: ExportMarkers,
    kcfi: GlueKcfi,
}

/// The three facts of `fact`, each unreadable with its chain when it is.
fn split(fact: Fact<ExportFacts>) -> (Fact<ExportRecords>, Fact<ExportMarkers>, Fact<GlueKcfi>) {
    match fact {
        Fact::Complete { value } => (
            Fact::Complete {
                value: value.records,
            },
            Fact::Complete {
                value: value.markers,
            },
            Fact::Complete { value: value.kcfi },
        ),
        Fact::Unreadable { chain } => (
            Fact::Unreadable {
                chain: chain.clone(),
            },
            Fact::Unreadable {
                chain: chain.clone(),
            },
            Fact::Unreadable { chain },
        ),
    }
}

/// One glue object of a unit with the copies of its two objects, by their paths in the unit.
struct Owner<'a> {
    object: &'a InspectObject,
    names: glue::GlueNames,
    c: (String, Vec<u8>),
    rust: (String, Vec<u8>),
}

/// The export gate: the records of the Rust roots, the markers of the generated C units and the
/// kCFI readings of the glue, then the object checks of each glue object. A failure to read or
/// parse any of them makes all three facts unreadable; a failed glue check fails the gate with
/// the facts complete, so that lunar still judges them.
fn export_gate(
    context: &InspectContext,
    unit: &InspectUnit,
    objects: &Objects,
) -> Gate<ExportFacts> {
    let (facts, owners) = match read_exports(unit, objects) {
        Ok(read) => read,
        Err(error) => return Gate::failed(&error, Vec::new()),
    };
    let checked = owners.iter().try_for_each(|owner| {
        let c = parse(&owner.c.0, &owner.c.1)?;
        let rust = parse(&owner.rust.0, &owner.rust.1)?;
        glue::check_owner(owner.object, &owner.names, &c, &rust, context.mode)
    });
    Gate {
        answer: checked
            .map(|()| Vec::new())
            .map_err(|error| failure(&error)),
        fact: Fact::Complete { value: facts },
        notes: Vec::new(),
    }
}

/// What the export gate reads of `unit`, and the glue objects to check.
fn read_exports<'a>(
    unit: &'a InspectUnit,
    objects: &Objects,
) -> Result<(ExportFacts, Vec<Owner<'a>>)> {
    let build = unit
        .build
        .as_ref()
        .with_context(|| format!("the built unit {} has no build description", unit.id))?;
    let roots = exports::roots(build);
    let mut records = Vec::new();
    for root in &roots {
        let data = objects.read(root)?;
        records.extend(exports::records(root, &parse(root, &data)?)?);
    }
    let mut markers = Vec::new();
    for (object, kind, file) in exports::marked(build) {
        let data = objects.read(&file)?;
        let names = exports::markers(&parse(&file, &data)?);
        markers.push(ObjectMarkers {
            object: object.name.clone(),
            kind,
            file,
            names,
        });
    }
    let mut owners = Vec::new();
    let mut readings = Vec::new();
    for object in build.objects.iter().filter(|object| object.glue) {
        let glue = object.derived_glue.as_ref().with_context(|| {
            format!(
                "{}: object glue was not derived from the feature's sources",
                object.name
            )
        })?;
        let names = glue::glue_names(&object.name, glue)
            .with_context(|| format!("{} object glue", object.name))?;
        let c_name = object_of(&glue_leaf(&object.name));
        let c = objects.read(&c_name)?;
        parse(&c_name, &c)?;
        let rust_name = object_of(glue::rust_leaf(object)?);
        let rust = objects.read(&rust_name)?;
        parse(&rust_name, &rust)?;
        let mut functions = kcfi::read_kcfi(&c_name, &c, |name| names.functions.contains(name))?;
        if !names.native.is_empty() {
            functions.extend(kcfi::read_kcfi(&rust_name, &rust, |name| {
                names.native.contains(name)
            })?);
        }
        let branches = kcfi::checked_indirect_branches(&c_name, &c)?;
        readings.push(GlueOwner {
            owner: object.name.clone(),
            names: names.functions.union(&names.native).cloned().collect(),
            indirect: names
                .indirect
                .iter()
                .map(|(name, targets)| IndirectCall {
                    name: name.clone(),
                    targets: targets.clone(),
                })
                .collect(),
            functions: functions.into_iter().map(glue_function).collect(),
            branches: branches
                .into_iter()
                .map(|(section, offset)| Branch { section, offset })
                .collect(),
        });
        owners.push(Owner {
            object,
            names,
            c: (c_name, c),
            rust: (rust_name, rust),
        });
    }
    let facts = ExportFacts {
        records: ExportRecords {
            objects: roots,
            records,
        },
        markers: ExportMarkers { objects: markers },
        kcfi: GlueKcfi { owners: readings },
    };
    Ok((facts, owners))
}

/// A function of the glue as the fact holds it.
fn glue_function(function: KcfiFunction) -> GlueFunction {
    GlueFunction {
        name: function.reference.name,
        section: function.reference.section,
        offset: function.reference.offset,
        prefix_hash: function.reference.prefix_hash,
        calls: function
            .calls
            .into_iter()
            .map(|call| CheckedCall {
                offset: call.offset,
                hash: call.hash,
            })
            .collect(),
    }
}
