// SPDX-License-Identifier: GPL-2.0

//! The native export records of the Rust roots and the export markers of the generated C units.
//!
//! lunar compares the native records with the export declarations from its scan. For each
//! object with a generated C unit, lunar compares the reported markers with the exports
//! of that object.
//!
//! `#[lunar::export]` writes one record per native export to the section [`SECTION`] of its
//! Rust root's object: six NUL-terminated fields, `LEX2`, the name, `GPL` or empty, the
//! namespace, the `#[crc_pin]` and the signature ([`from_record`]). The generated C unit of an
//! object defines one `__export_symbol_<name>` marker per export; the plugin reports the markers
//! of every unit that generate added to an object with native exports or glue, which lunar
//! names in the context.

use std::collections::BTreeSet;

use object::{
    Object,
    ObjectSection,
    ObjectSymbol, //
};

use crate::error::{
    Context,
    Result, //
};
use crate::export_derive::{
    c_text,
    canonical_rust, //
};
use crate::facts::{
    ExportSignature,
    Typed, //
};
use crate::inspect_protocol::{
    ExportRecord,
    Generated,
    InspectBuild,
    InspectObject, //
};

/// The section of the native export records.
pub const SECTION: &str = ".rodata..lunar_export";
/// The prefix of an export marker.
pub const MARKER: &str = "__export_symbol_";
/// The separator before each parameter in the signature field of a record.
const PARAM: char = '\x1e';
/// The separator between a C override and its Rust type in a record.
const TYPE: char = '\x1f';
/// The separator before the return type in a record.
const RETURN: char = '\x1d';

/// The object of a source or generated C file: `x.o` for `x.rs` or `x.c`.
pub fn object_of(source: &str) -> String {
    std::path::Path::new(source)
        .with_extension("o")
        .to_string_lossy()
        .into_owned()
}

/// The object of each Rust root of `build`, in build order; none when an object has glue,
/// whose exports the glue unit defines.
pub fn roots(build: &InspectBuild) -> Vec<String> {
    if build.objects.iter().any(|object| object.glue) {
        return Vec::new();
    }
    build
        .objects
        .iter()
        .flat_map(|object| object.sources.iter())
        .filter(|source| source.ends_with(".rs"))
        .map(|source| object_of(source))
        .collect()
}

/// The generated C units whose markers the unit reports, in build order and then in the order
/// of the object's generated members: every member of each object that exports native exports
/// and of each glue object, of the glue kind for a glue object.
pub fn marked(build: &InspectBuild) -> Vec<(&InspectObject, Generated, String)> {
    let mut found = Vec::new();
    for object in build.objects.iter().filter(|o| o.exports || o.glue) {
        let kind = if object.glue {
            Generated::Glue
        } else {
            Generated::Native
        };
        for file in &object.generated {
            found.push((object, kind, object_of(file)));
        }
    }
    found
}

/// The native export records of the object `name`, `file`, in section order. Only their syntax
/// is checked: lunar compares them with the declared exports and finds the duplicates.
pub fn records(name: &str, file: &object::File<'_>) -> Result<Vec<ExportRecord>> {
    let mut found = Vec::new();
    for section in file.sections().filter(|s| s.name() == Ok(SECTION)) {
        let mut data = section.data()?;
        while !data.is_empty() {
            let mut fields = Vec::new();
            for _ in 0..6 {
                let end = data
                    .iter()
                    .position(|b| *b == 0)
                    .context("unterminated export record")?;
                fields.push(std::str::from_utf8(&data[..end])?);
                data = &data[end + 1..];
            }
            ensure!(
                fields[0] == "LEX2" && matches!(fields[2], "GPL" | ""),
                "invalid export record"
            );
            let signature =
                from_record(fields[5]).with_context(|| format!("export record {}", fields[1]))?;
            found.push(ExportRecord {
                object: name.to_string(),
                name: fields[1].to_string(),
                gpl: fields[2] == "GPL",
                namespace: fields[3].to_string(),
                pin: fields[4].to_string(),
                signature,
            });
        }
    }
    Ok(found)
}

/// The signature field of a native export record: for each parameter [`PARAM`], its
/// `#[c_type]`, [`TYPE`] and its Rust type, then [`RETURN`], `#[c_return]`, [`TYPE`] and the
/// return type, as `stringify!` prints the types.
pub fn from_record(text: &str) -> Result<ExportSignature> {
    ensure!(
        !text.contains(|c: char| c.is_control() && ![PARAM, TYPE, RETURN].contains(&c)),
        "invalid export record signature"
    );
    let (params, ret) = text
        .split_once(RETURN)
        .context("export record signature has no return type")?;
    let typed = |part: &str| -> Result<Typed> {
        let (c, rust) = part
            .split_once(TYPE)
            .context("invalid export record type")?;
        Ok(Typed {
            c: (!c.is_empty()).then(|| c_text(c)).transpose()?,
            rust: canonical_rust(rust),
        })
    };
    let mut parts = params.split(PARAM);
    ensure!(parts.next() == Some(""), "invalid export record parameters");
    let params = parts.map(typed).collect::<Result<Vec<_>>>()?;
    ensure!(
        params.iter().all(|p| !p.rust.is_empty()),
        "export record parameter without a type"
    );
    Ok(ExportSignature {
        params,
        ret: typed(ret)?,
    })
}

/// The names of the export markers that `file` defines, without [`MARKER`], in name order.
pub fn markers(file: &object::File<'_>) -> Vec<String> {
    let names: BTreeSet<String> = file
        .symbols()
        .filter(|symbol| !symbol.is_undefined())
        .filter_map(|symbol| symbol.name().ok()?.strip_prefix(MARKER).map(str::to_string))
        .collect();
    names.into_iter().collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use object::write::{
        Object as WriteObject,
        Symbol,
        SymbolSection, //
    };
    use object::{
        Architecture,
        BinaryFormat,
        Endianness,
        SectionKind,
        SymbolFlags,
        SymbolKind,
        SymbolScope, //
    };

    use super::*;

    /// The bytes of one record of the export `name` with the signature field `signature`.
    pub(crate) fn record(name: &str, gpl: bool, signature: &str) -> Vec<u8> {
        let gpl = if gpl { "GPL" } else { "" };
        format!("LEX2\0{name}\0{gpl}\0\0\0{signature}\0").into_bytes()
    }

    /// The signature field of `fn(u32) -> i32`.
    pub(crate) const SIGNATURE: &str = "\x1e\x1fu32\x1d\x1fi32";

    /// An arm64 object with one section of export records per entry of `sections`, and the
    /// symbols `symbols`, each defined in `.data` or undefined.
    pub(crate) fn object(sections: &[&[u8]], symbols: &[(&str, bool)]) -> Vec<u8> {
        let mut obj =
            WriteObject::new(BinaryFormat::Elf, Architecture::Aarch64, Endianness::Little);
        for data in sections {
            let id = obj.add_section(
                Vec::new(),
                SECTION.as_bytes().to_vec(),
                SectionKind::ReadOnlyData,
            );
            obj.append_section_data(id, data, 1);
        }
        let section = obj.add_section(Vec::new(), b".data".to_vec(), SectionKind::Data);
        obj.append_section_data(section, &[0; 8], 8);
        for &(name, defined) in symbols {
            obj.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: 0,
                size: if defined { 4 } else { 0 },
                kind: SymbolKind::Data,
                scope: SymbolScope::Linkage,
                weak: false,
                section: if defined {
                    SymbolSection::Section(section)
                } else {
                    SymbolSection::Undefined
                },
                flags: SymbolFlags::None,
            });
        }
        obj.write().unwrap()
    }

    fn read(data: &[u8]) -> Result<Vec<ExportRecord>> {
        records("walt.o", &object::File::parse(data).unwrap())
    }

    /// The error of an object with the records `section`.
    fn error(section: &[u8]) -> String {
        format!("{:#}", read(&object(&[section], &[])).unwrap_err())
    }

    fn built(objects: &[(&str, &[&str], bool, bool)]) -> InspectBuild {
        InspectBuild {
            objects: objects
                .iter()
                .map(|&(name, sources, glue, exports)| InspectObject {
                    name: name.to_string(),
                    sources: sources.iter().map(ToString::to_string).collect(),
                    glue,
                    exports,
                    ..InspectObject::default()
                })
                .collect(),
        }
    }

    /// `build` with the generated members `members` of each object, by name.
    fn with_members(mut build: InspectBuild, members: &[(&str, &[&str])]) -> InspectBuild {
        for &(name, files) in members {
            let object = build.objects.iter_mut().find(|o| o.name == name).unwrap();
            object.generated = files.iter().map(ToString::to_string).collect();
        }
        build
    }

    /// The units of [`marked`] of `build`, as `(object, kind, file)`.
    fn units(build: &InspectBuild) -> Vec<(String, Generated, String)> {
        marked(build)
            .into_iter()
            .map(|(object, kind, file)| (object.name.clone(), kind, file))
            .collect()
    }

    #[test]
    fn records_read_in_section_order_with_their_fields() {
        let first = [record("a", true, SIGNATURE), record("b", false, SIGNATURE)].concat();
        let pinned = [
            "LEX2",
            "c",
            "",
            "ns",
            "0x12345678",
            "\x1e\x1f*const u8\x1d\x1f",
            "",
        ]
        .join("\0")
        .into_bytes();
        let found = read(&object(&[&first, &pinned], &[])).unwrap();
        let names: Vec<_> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert!(found.iter().all(|r| r.object == "walt.o"));
        assert_eq!(
            found[0].signature,
            ExportSignature {
                params: vec![Typed {
                    c: None,
                    rust: "u32".to_string(),
                }],
                ret: Typed {
                    c: None,
                    rust: "i32".to_string(),
                },
            }
        );
        assert!(found[0].gpl && !found[1].gpl);
        assert_eq!(found[2].namespace, "ns");
        assert_eq!(found[2].pin, "0x12345678");
        assert_eq!(found[2].signature.params[0].rust, "* const u8");
        assert_eq!(found[2].signature.ret.rust, "");
        assert!(read(&object(&[], &[])).unwrap().is_empty());
    }

    // Guard: a record that is cut, of another kind, with a bad signature or not UTF-8 makes the
    // object malformed, and a duplicate is reported for lunar to refuse.
    #[test]
    fn a_bad_record_is_an_error_and_a_duplicate_is_reported() {
        let mut cut = record("a", true, SIGNATURE);
        cut.pop();
        assert_eq!(error(&cut), "unterminated export record");
        let kind = b"LEX1\0a\0GPL\0\0\0\x1e\x1fu32\x1d\x1fi32\0";
        assert_eq!(error(kind), "invalid export record");
        let gpl = b"LEX2\0a\0gpl\0\0\0\x1e\x1fu32\x1d\x1fi32\0";
        assert_eq!(error(gpl), "invalid export record");
        assert_eq!(
            error(&record("a", true, "\x1fu32\x1d\x1fi32")),
            "export record a: invalid export record parameters"
        );
        assert_eq!(
            error(&record("a", true, "\x1e\x1fu32")),
            "export record a: export record signature has no return type"
        );
        assert_eq!(
            error(&record("a", true, "\x1e\x1f\x1d\x1fi32")),
            "export record a: export record parameter without a type"
        );
        assert_eq!(
            error(&record("a", true, "\x1eu32\x1d\x1fi32")),
            "export record a: invalid export record type"
        );
        assert_eq!(
            error(&record("a", true, "\x1e\x1fu32\x07\x1d\x1fi32")),
            "export record a: invalid export record signature"
        );
        assert!(error(&record("a", true, "\x1e2x\x1fu32\x1d\x1fi32")).contains("invalid C type"));
        let mut bytes = record("a", true, SIGNATURE);
        bytes[5] = 0xff;
        assert!(error(&bytes).contains("invalid utf-8"), "{}", error(&bytes));
        let twice = [record("a", true, SIGNATURE), record("a", true, SIGNATURE)].concat();
        let found = read(&object(&[&twice], &[])).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], found[1]);
    }

    // Guard: every Rust root of every object is read, in build order; a feature with glue has
    // no records.
    #[test]
    fn every_rust_root_has_its_object() {
        let build = built(&[
            ("one", &["one.c", "one_main.rs"], false, true),
            ("two", &["sub/two.rs", "two.c", "sub/more.rs"], false, false),
            ("three", &["three.c"], false, false),
            ("four", &["one_main.rs"], false, false),
        ]);
        assert_eq!(
            roots(&build),
            ["one_main.o", "sub/two.o", "sub/more.o", "one_main.o"]
        );
        let glued = built(&[
            ("one", &["one_main.rs"], false, true),
            ("glued", &["glued.rs"], true, false),
        ]);
        assert!(roots(&glued).is_empty());
    }

    // Guard: the units are the generated members that lunar names, every one of each object
    // with native exports or glue, whatever their names; an object without either has none.
    #[test]
    fn markers_come_from_each_generated_member_of_an_exporting_or_glue_object() {
        let single = with_members(
            built(&[("walt", &["walt_main.rs"], false, true)]),
            &[("walt", &["lunar_exports.gen.c"])],
        );
        assert_eq!(
            units(&single),
            [(
                "walt".to_string(),
                Generated::Native,
                "lunar_exports.gen.o".to_string()
            )]
        );
        let several = with_members(
            built(&[
                ("a", &["a.rs"], false, true),
                ("b", &["b.rs"], false, false),
                ("c", &["c.rs"], true, false),
            ]),
            &[
                ("a", &["a_exports.gen.c"]),
                ("b", &["lunar_traces.gen.c"]),
                ("c", &["c_glue.gen.c", "sub/odd.gen.c"]),
            ],
        );
        assert_eq!(
            units(&several),
            [
                (
                    "a".to_string(),
                    Generated::Native,
                    "a_exports.gen.o".to_string()
                ),
                ("c".to_string(), Generated::Glue, "c_glue.gen.o".to_string()),
                (
                    "c".to_string(),
                    Generated::Glue,
                    "sub/odd.gen.o".to_string()
                ),
            ]
        );
        let unlisted = built(&[("a", &["a.rs"], false, true), ("c", &["c.rs"], true, false)]);
        assert!(units(&unlisted).is_empty());
    }

    // Guard: only defined markers count, each once and in name order.
    #[test]
    fn markers_are_the_defined_symbols_with_the_prefix() {
        let data = object(
            &[],
            &[
                ("__export_symbol_zeta", true),
                ("__export_symbol_alpha", true),
                ("__export_symbol_gone", false),
                ("export_symbol_other", true),
                ("alpha", true),
            ],
        );
        assert_eq!(
            markers(&object::File::parse(data.as_slice()).unwrap()),
            ["alpha", "zeta"]
        );
        let none = object(&[], &[]);
        assert!(markers(&object::File::parse(none.as_slice()).unwrap()).is_empty());
    }
}
