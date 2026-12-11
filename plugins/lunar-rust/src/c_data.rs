// SPDX-License-Identifier: GPL-2.0

//! The C data exports that the C sources of a native-export feature define with
//! `LUNAR_RUST_EXPORT_VAR*` of `<lunar/rust/export.h>`. lunar keeps the judgments: the sizes,
//! the duplicates and the golden.

use crate::blank::blank_comments;
use crate::exports::ident;
use crate::facts::{
    CDataFile,
    CDataSite,
    CDataSites, //
};
use crate::unit::{
    self,
    Unit, //
};

/// The suffixes of the `LUNAR_RUST_EXPORT_VAR` macros of `<lunar/rust/export.h>`.
const VAR_MACROS: &[&str] = &[
    "",
    "_GPL",
    "_AS",
    "_GPL_AS",
    "_NS",
    "_GPL_NS",
    "_NS_AS",
    "_GPL_NS_AS",
];

/// The type tokens of `LUNAR_RUST_EXPORT_VAR*` and their sizes on arm64.
const VAR_TYPES: &[(&str, u64)] = &[
    ("bool", 1),
    ("int", 4),
    ("uint", 4),
    ("long", 8),
    ("ulong", 8),
];

/// The `LUNAR_RUST_EXPORT_VAR*(type, name, ...)` definitions of the C text `text`, outside
/// comments and preprocessor lines, in text order.
pub fn c_data_sites(text: &str) -> Vec<CDataSite> {
    let code = blank_comments(text);
    let bytes = code.as_bytes();
    let mut sites = Vec::new();
    let mut from = 0;
    while let Some(found) = code[from..].find("LUNAR_RUST_EXPORT_VAR") {
        let at = from + found;
        let end = at
            + code[at..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
        from = end;
        let word = &code[at..end];
        let line_start = code[..at].rfind('\n').map_or(0, |n| n + 1);
        if (at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_'))
            || !VAR_MACROS.contains(&&word["LUNAR_RUST_EXPORT_VAR".len()..])
            || code[line_start..at].trim_start().starts_with('#')
        {
            continue;
        }
        let Some(open) = code[end..].trim_start().strip_prefix('(') else {
            continue;
        };
        let args: Vec<&str> = open.split([',', ')']).take(2).map(str::trim).collect();
        let [ty, name] = args[..] else {
            continue;
        };
        if !ident(name) {
            continue;
        }
        sites.push(CDataSite {
            name: name.to_string(),
            ty: ty.to_string(),
            size: VAR_TYPES
                .iter()
                .find(|(token, _)| *token == ty)
                .map(|(_, size)| *size),
            line: unit::line_number(code[..at].matches('\n').count() + 1),
        });
    }
    sites
}

/// The C data export definitions of each copied `.c` file of `unit`, in file order.
pub fn sites(unit: &Unit) -> CDataSites {
    let files = unit
        .files
        .iter()
        .filter(|source| source.path.ends_with(".c"))
        .map(|source| CDataFile {
            path: source.path.clone(),
            sites: c_data_sites(&source.text),
        })
        .collect();
    CDataSites { files }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::Source;

    #[test]
    fn c_data_exports_come_from_the_c_sources_and_leave_the_function_baseline() {
        assert_eq!(
            c_data_sites(
                "/* LUNAR_RUST_EXPORT_VAR(int, in_comment, 0); */\n#define X LUNAR_RUST_EXPORT_VAR(int, in_define, 0)\nMY_LUNAR_RUST_EXPORT_VAR(int, other, 0);\nLUNAR_RUST_EXPORT_VAR_GPL(int, demo_flag, 0);\nLUNAR_RUST_EXPORT_VAR_GPL_NS_AS (ulong, wide, wide_id, 1, NS);\nLUNAR_RUST_EXPORT_VAR(u16, odd, 0);\n"
            ),
            [
                CDataSite {
                    name: "demo_flag".into(),
                    ty: "int".into(),
                    size: Some(4),
                    line: 4,
                },
                CDataSite {
                    name: "wide".into(),
                    ty: "ulong".into(),
                    size: Some(8),
                    line: 5,
                },
                CDataSite {
                    name: "odd".into(),
                    ty: "u16".into(),
                    size: None,
                    line: 6,
                },
            ]
        );
    }

    #[test]
    fn every_c_file_of_the_unit_is_listed_in_file_order() {
        let source = |path: &str, text: &str| Source {
            path: path.into(),
            text: text.into(),
        };
        let unit = Unit {
            files: vec![
                source("a.c", "LUNAR_RUST_EXPORT_VAR(bool, flag, 0);\n"),
                source("a.h", "LUNAR_RUST_EXPORT_VAR(bool, header, 0);\n"),
                source("b/c.c", "int x;\n"),
            ],
            ..Unit::default()
        };
        let files = sites(&unit).files;
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["a.c", "b/c.c"]);
        assert_eq!(files[0].sites[0].name, "flag");
        assert!(files[1].sites.is_empty());
    }
}
