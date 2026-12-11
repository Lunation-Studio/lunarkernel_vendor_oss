// SPDX-License-Identifier: GPL-2.0

//! The module parameters that `lunar::params!` blocks declare, and the Rust files that each
//! Rust root of a unit reaches, which give a parameter its object. lunar keeps the C
//! declarations, the owners, the one-block-per-object rule and every other judgment.

use std::collections::BTreeMap;

use crate::blocks::{
    rust_items,
    skip_group, //
};
use crate::facts::{
    CrateFiles,
    ParamDefault,
    ParamFile,
    ParamType,
    RustCrates,
    RustParam,
    RustParams, //
};
use crate::glue::rust_files;
use crate::lexer::tokens;
use crate::literal::{
    self,
    Language,
    Value, //
};
use crate::modinfo::{
    macro_body,
    under_cfg, //
};
use crate::unit::{
    self,
    Root,
    Source, //
};

/// The parameters that the `params!` blocks of every Rust file of `sources` outside
/// `patches/` declare.
pub fn params(sources: &[Source]) -> RustParams {
    let mut files = Vec::new();
    for source in unit::rust_sources(sources) {
        let mut blocks = Vec::new();
        let mut nul_descriptions = Vec::new();
        let declared = rust_annotations(
            &tokens(&source.text),
            |line| blocks.push(line),
            |line| nul_descriptions.push(line),
        );
        if blocks.is_empty() && nul_descriptions.is_empty() {
            continue;
        }
        files.push(ParamFile {
            path: source.path.clone(),
            blocks: blocks.into_iter().map(unit::line_number).collect(),
            nul_descriptions: nul_descriptions
                .into_iter()
                .map(unit::line_number)
                .collect(),
            declared: declared.into_iter().map(rust_param).collect(),
        });
    }
    RustParams { files }
}

/// The Rust files that each root of `roots` reaches among the Rust files of `sources` outside
/// `patches/`.
pub fn crates(sources: &[Source], roots: &[Root]) -> RustCrates {
    let texts: BTreeMap<String, String> = unit::rust_sources(sources)
        .map(|source| (source.path.clone(), source.text.clone()))
        .collect();
    let mut found: Vec<CrateFiles> = Vec::new();
    for root in roots {
        if found.iter().any(|entry| entry.root == root.path) {
            continue;
        }
        found.push(CrateFiles {
            root: root.path.clone(),
            files: rust_files(&root.path, &texts),
        });
    }
    RustCrates { roots: found }
}

/// The parameter `declared` as the protocol writes it; `params!` declares every one.
pub(crate) fn rust_param(declared: Declared) -> RustParam {
    RustParam {
        array: declared.kind.is_some_and(|(_, array)| array),
        name: declared.name,
        kind: declared.kind.map(|(kind, _)| kind),
        perm: declared.perm,
        perm_unread: declared.perm_unread,
        default: declared.default.map(|value| match value {
            Value::Boolean(value) => ParamDefault::Bool(value),
            Value::Integer(value) => ParamDefault::Integer(value),
            Value::String(value) => ParamDefault::String(value),
        }),
        descriptions: declared.descriptions,
        written: declared.written,
        line: unit::line_number(declared.line),
        prefix: declared.prefix,
        symbol: declared.symbol,
        conditional: declared.conditional,
    }
}

/// Whether `name` is a parameter name: a C identifier.
fn is_param_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// One parameter a source declares.
#[derive(Debug, Clone, PartialEq)]
pub struct Declared {
    pub name: String,
    /// The type and whether it is an array; `None` for a callback
    /// parameter, whose type the code decides.
    pub kind: Option<(ParamType, bool)>,
    /// The permission, when it is a literal.
    pub perm: Option<i64>,
    /// The permission as written, when it is not a literal (`S_IRUGO |
    /// S_IWUSR`): it cannot be compared.
    pub perm_unread: Option<String>,
    /// The default, when the source gives a plain scalar initializer.
    pub default: Option<Value>,
    /// The literal descriptions the source gives to this name.
    pub descriptions: Vec<String>,
    /// The type as the source writes it.
    pub written: String,
    /// The declaring macro.
    pub by: &'static str,
    pub line: usize,
    pub prefix: Option<String>,
    pub symbol: Option<String>,
    pub conditional: bool,
}

impl Declared {
    pub fn builtin_name(&self) -> Option<String> {
        self.prefix
            .as_ref()
            .map(|prefix| format!("{prefix}.{}", self.name))
    }
}

/// The `[params]` type of a parameter type as C or the lunar macros write
/// it: bool and invbool are bool; int, short, long and llong int; uint,
/// ushort, ulong, ullong, byte and hexint uint; charp and string string.
pub fn param_type(written: &str) -> Option<ParamType> {
    Some(match written {
        "bool" | "invbool" => ParamType::Bool,
        "int" | "short" | "long" | "llong" | "i8" | "i16" | "i32" | "i64" | "isize" => {
            ParamType::Int
        }
        "uint" | "ushort" | "ulong" | "ullong" | "byte" | "hexint" | "u8" | "u16" | "u32"
        | "u64" | "usize" => ParamType::Uint,
        "charp" | "string" => ParamType::String,
        _ => return None,
    })
}

type RustTokens = [(String, usize)];

fn token_text(tokens: &RustTokens) -> String {
    tokens.iter().map(|(token, _)| token.as_str()).collect()
}

/// The `symbol` names of the parameters that the `params!` blocks of `text` declare, in
/// declaration order: the data that a provider defines for its importers.
pub fn symbols(text: &str) -> Vec<String> {
    rust_declarations(text)
        .into_iter()
        .filter_map(|param| param.symbol)
        .collect()
}

/// The scalar, charp and callback parameters declared by `params!`.
pub fn rust_declarations(text: &str) -> Vec<Declared> {
    rust_annotations(&tokens(text), |_| {}, |_| {})
}

fn rust_annotations(
    tokens: &RustTokens,
    mut block: impl FnMut(usize),
    mut invalid_description: impl FnMut(usize),
) -> Vec<Declared> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some((word, line)) = tokens.get(at) {
        if word == "macro_rules" && tokens.get(at + 1).is_some_and(|token| token.0 == "!") {
            at = skip_group(tokens, at + 3);
        } else if let Some(body) = macro_body(tokens, at) {
            if word == "params" && !under_cfg(tokens, at) {
                block(*line);
                found.extend(rust_param_block(body, &mut invalid_description));
            }
            at = skip_group(tokens, at + 2);
        } else {
            at += 1;
        }
    }
    found
}

pub fn rust_param_block(
    body: &RustTokens,
    invalid_description: &mut impl FnMut(usize),
) -> Vec<Declared> {
    // `symbol_prefix` applies to the whole block wherever it is written.
    let is_prefix = |item: &RustTokens| matches!(item, [(key, _), (colon, _), _] if key == "symbol_prefix" && colon == ":");
    let symbol_prefix = rust_items(body)
        .find(|item| is_prefix(item))
        .and_then(|item| literal::rust_string(&item[2].0))
        .unwrap_or_default();
    rust_items(body)
        .filter(|item| !is_prefix(item))
        .filter_map(|item| rust_entry(item, &symbol_prefix, invalid_description))
        .collect()
}

fn rust_entry(
    mut entry: &RustTokens,
    symbol_prefix: &str,
    invalid_description: &mut impl FnMut(usize),
) -> Option<Declared> {
    let mut conditional = false;
    while matches!(entry, [(hash, _), (open, _), ..] if hash == "#" && open == "[") {
        conditional |= entry.get(2).is_some_and(|token| token.0 == "cfg");
        entry = &entry[skip_group(entry, 1)..];
    }
    if entry.first()?.0 == "pub" {
        let start = if entry.get(1).is_some_and(|token| token.0 == "(") {
            skip_group(entry, 1)
        } else {
            1
        };
        entry = &entry[start..];
    }
    let [(id, line), (colon, _), tail @ .., (close, _)] = entry else {
        return None;
    };
    if colon != ":" || close != "}" {
        return None;
    }
    let mut at = 0;
    let (ty, body) = loop {
        match tail.get(at)?.0.as_str() {
            "{" if skip_group(entry, at + 2) == entry.len() => {
                break (&tail[..at], &tail[at + 1..]);
            }
            "(" | "[" | "{" => at = skip_group(tail, at),
            _ => at += 1,
        }
    };
    let scalar_type = |word: &str| match word {
        "bool" => "bool",
        "i32" => "int",
        "u32" => "uint",
        "isize" => "long",
        "usize" => "ulong",
        _ => "callback",
    };
    // An array `[T; N]` takes the C type of its element.
    let (written, array) = match ty {
        [(word, _)] => (scalar_type(word), false),
        [(first, _), .., (last, _)] if first == "&" && last == "CStr" => ("charp", false),
        [(open, _), (word, _), (semi, _), (_, _), (close, _)]
            if open == "[" && semi == ";" && close == "]" =>
        {
            (scalar_type(word), true)
        }
        _ => ("callback", false),
    };
    let mut name = id.to_lowercase();
    let mut permission = "0o644".to_string();
    let mut default = None;
    let mut symbol = None;
    let mut prefix = None;
    let mut descriptions = Vec::new();
    for part in rust_items(body) {
        let [(key, _), (colon, _), value @ ..] = part else {
            continue;
        };
        if colon != ":" {
            continue;
        }
        match (key.as_str(), value) {
            ("name", [(param, _)]) => name.clone_from(param),
            ("perm", value) => permission = rust_perm(token_text(value)),
            ("default", value) => default = Some(token_text(value)),
            ("prefix", [(value, _)]) => prefix = Some(value.clone()),
            ("symbol", [(value, _)]) if value == "true" => symbol = Some(None),
            ("symbol", [(value, _)]) => symbol = literal::rust_string(value).map(Some),
            ("description", [(value, _)]) => {
                if let Some(description) = literal::rust_string(value) {
                    if description.contains('\0') {
                        invalid_description(*line);
                    } else {
                        descriptions.push(description);
                    }
                }
            }
            _ => {}
        }
    }
    if !is_param_name(&name) {
        return None;
    }
    let perm = permission
        .starts_with("0o")
        .then(|| literal::initializer(&permission, "u16", Language::Rust))
        .flatten()
        .and_then(|value| value.as_integer());
    let perm_unread = perm.is_none().then_some(permission);
    let kind = param_type(written).map(|kind| (kind, array));
    // An array's default, as a C array's, is written in `[params]`.
    let default = kind.filter(|_| !array).and_then(|_| {
        let value = default.as_deref().unwrap_or(match written {
            "bool" => "false",
            "charp" => "c\"\"",
            _ => "0",
        });
        let value = if written == "charp" {
            value.strip_prefix('c')?
        } else {
            value
        };
        literal::initializer(value, written, Language::Rust)
    });
    let scalar = kind.is_some() && written != "charp" && !array;
    let symbol = symbol
        .filter(|_| scalar)
        .map(|base| format!("{symbol_prefix}{}", base.as_deref().unwrap_or(&name)));
    Some(Declared {
        name,
        kind,
        perm,
        perm_unread,
        default,
        descriptions,
        written: written.to_string(),
        by: "params",
        line: *line,
        prefix: prefix.filter(|_| scalar),
        symbol,
        conditional,
    })
}

fn rust_perm(mode: String) -> String {
    match mode.as_str() {
        "read_only" => "0o444",
        "root_only" => "0o600",
        "root_read" => "0o400",
        "root_write" => "0o200",
        "group_rw" => "0o660",
        "group_read" => "0o640",
        _ => return mode,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    type Row<'a> = (&'a str, Option<(ParamType, bool)>, Option<i64>, usize);

    fn names(found: &[Declared]) -> Vec<Row<'_>> {
        found
            .iter()
            .map(|d| (d.name.as_str(), d.kind, d.perm, d.line))
            .collect()
    }

    #[test]
    fn rust_macros_give_name_type_and_perm() {
        let text = r#"lunar::params! {
    SYNC: u32 { name: sched_sync },
    // GONE: u32 {},
    pub(crate) VERSION: &CStr { perm: read_only, default: c"3.5.0" },
    MIGT_FREQ: Callback<0> {},
    WARN: usize { symbol: "warn", default: 131072, name: warn_space },
    FREEZE: i32 { perm: group_rw, symbol: true },
    HOOK: Hook { perm: root_only, description: "h" },
}"#;
        let found = rust_declarations(text);
        assert_eq!(
            names(&found),
            [
                ("sched_sync", Some((ParamType::Uint, false)), Some(0o644), 2),
                ("version", Some((ParamType::String, false)), Some(0o444), 4),
                ("migt_freq", None, Some(0o644), 5),
                ("warn_space", Some((ParamType::Uint, false)), Some(0o644), 6),
                ("freeze", Some((ParamType::Int, false)), Some(0o660), 7),
                ("hook", None, Some(0o600), 8),
            ]
        );
        assert_eq!(found[4].symbol.as_deref(), Some("freeze"));
        assert_eq!(found[3].symbol.as_deref(), Some("warn"));
        assert_eq!(found[0].default, Some(Value::Integer(0)));
        assert!(found[2].descriptions.is_empty());
    }

    #[test]
    fn array_entries_take_the_element_type_and_no_default() {
        let text = r#"lunar::params! {
    THRESH: [u32; 4] { default: [150, 150, 150, 150], description: "Limits." },
    pub(crate) FLAGS: [bool; 2] { perm: read_only },
}"#;
        let found = rust_declarations(text);
        assert_eq!(
            names(&found),
            [
                ("thresh", Some((ParamType::Uint, true)), Some(0o644), 2),
                ("flags", Some((ParamType::Bool, true)), Some(0o444), 3),
            ]
        );
        assert_eq!(found[0].default, None);
        assert_eq!(found[0].descriptions, ["Limits."]);
        assert!(rust_param(found[0].clone()).array);
        assert!(!rust_param(rust_declarations("lunar::params! { A: u32 {} }")[0].clone()).array);
    }

    #[test]
    fn prefixed_parameters_and_symbols_use_their_own_names() {
        let text = r#"lunar::params! {
    symbol_prefix: "storage_",
    #[cfg(CONFIG_WALT)]
    /// Boot frequency.
    MIDPOINT_FREQ: i32 { perm: root_read, prefix: sched_walt, symbol: true },
    QOS_TIMEOUT_MS: i32 { prefix: sched_walt, symbol: "timeout", },
    LIMIT: i32 { prefix: sched_walt, description: "Set the limit.", perm: 0o400 },
}"#;
        let found = rust_declarations(text);
        assert_eq!(
            names(&found),
            [
                (
                    "midpoint_freq",
                    Some((ParamType::Int, false)),
                    Some(0o400),
                    5
                ),
                (
                    "qos_timeout_ms",
                    Some((ParamType::Int, false)),
                    Some(0o644),
                    6
                ),
                ("limit", Some((ParamType::Int, false)), Some(0o400), 7),
            ]
        );
        assert!(found[0].descriptions.is_empty());
        assert_eq!(found[2].descriptions, ["Set the limit."]);
        assert_eq!(
            found[0].builtin_name().as_deref(),
            Some("sched_walt.midpoint_freq")
        );
        assert_eq!(found[0].symbol.as_deref(), Some("storage_midpoint_freq"));
        assert_eq!(found[1].symbol.as_deref(), Some("storage_timeout"));
        assert!(found[2].symbol.is_none());
        assert!(found[0].conditional);
        // The block-level key may come after the entries.
        let last = rust_declarations(
            r#"lunar::params! {
    LIMIT: i32 { symbol: true },
    symbol_prefix: "storage_",
}"#,
        );
        assert_eq!(
            names(&last),
            [("limit", Some((ParamType::Int, false)), Some(0o644), 2)]
        );
        assert_eq!(last[0].symbol.as_deref(), Some("storage_limit"));
    }

    #[test]
    fn scalar_defaults_must_fit_the_declared_width_and_sign() {
        for (_kind, _c_type, rust_type, min, max) in [
            ("uint", "unsigned int", "u32", 0, i64::from(u32::MAX)),
            ("hexint", "unsigned int", "u32", 0, i64::from(u32::MAX)),
            ("ushort", "unsigned short", "u16", 0, 65535),
            ("ulong", "unsigned long", "usize", 0, i64::MAX),
            ("ullong", "unsigned long long", "u64", 0, i64::MAX),
            ("byte", "unsigned char", "u8", 0, 255),
            ("short", "short", "i16", -32768, 32767),
            ("int", "int", "i32", -2147483648, 2147483647),
            ("long", "long", "isize", i64::MIN, i64::MAX),
            ("llong", "long long", "i64", i64::MIN, i64::MAX),
        ] {
            for (value, expected) in [
                (i128::from(min) - 1, None),
                (i128::from(min), Some(Value::Integer(min))),
                (i128::from(max), Some(Value::Integer(max))),
                (i128::from(max) + 1, None),
            ] {
                if matches!(rust_type, "i32" | "u32" | "isize" | "usize") {
                    let rust_source =
                        format!("lunar::params! {{ MASK: {rust_type} {{ default: {value} }}, }}");
                    assert_eq!(
                        rust_declarations(&rust_source)[0].default,
                        expected,
                        "{rust_source}"
                    );
                }
            }
        }
        assert_eq!(
            rust_declarations("lunar::params! { MASK: i8 {} }")[0].default,
            None
        );
    }

    #[test]
    fn rust_annotations_give_defaults_and_descriptions() {
        let found = rust_declarations(
            r##"
lunar::params! {
    NUM: i32 { description: "Start here.", default: -0o10, name: number, perm: 0o000 },
    TEXT: &CStr { default: cr#"x; "quoted""# },
    SET: Set<One, Two> { description: "Write; then read." },
    EXPR: bool { default: const { true } },
    READ: Read { description: "Read this." },
    LIMIT: u32 { symbol: "storage", description: "Max.", default: 0x10 },
    FLAG: bool { perm: root_write },
    EMPTY: &core::ffi::CStr { perm: group_read },
}
"##,
        );
        assert_eq!(found.len(), 8);
        assert_eq!(found[0].default, Some(Value::Integer(-8)));
        assert_eq!(found[0].descriptions, ["Start here."]);
        assert_eq!(
            found[1].default,
            Some(Value::String("x; \"quoted\"".into()))
        );
        assert_eq!(found[2].descriptions, ["Write; then read."]);
        assert_eq!(found[2].default, None);
        assert_eq!(found[3].default, None);
        assert_eq!(found[4].descriptions, ["Read this."]);
        assert_eq!(found[5].default, Some(Value::Integer(16)));
        assert_eq!(found[5].descriptions, ["Max."]);
        assert_eq!(found[6].perm, Some(0o200));
        assert_eq!(found[6].default, Some(Value::Boolean(false)));
        assert_eq!(found[7].perm, Some(0o640));
        assert_eq!(found[7].default, Some(Value::String(String::new())));
    }
}
