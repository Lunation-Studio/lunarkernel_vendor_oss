// SPDX-License-Identifier: GPL-2.0

//! Feature imports (`lunar::import!`) and the Rust definitions they can name: what the
//! Rust sources of a provider define and export. lunar keeps the judgments: which provider
//! a name resolves to, the kinds and signatures it compares, and the relations it requires.

use std::collections::{
    BTreeMap,
    BTreeSet, //
};

use crate::bridge::rust_bridge;
use crate::error::{
    Context,
    Error,
    Result, //
};
use crate::exports::{
    closing,
    derive,
    export_bodies,
    is_legacy,
    native, //
};
use crate::facts::{
    Defined,
    DefinedKind,
    Import,
    ImportFile,
    ImportItem,
    ImportSignature,
    ImportSite,
    Imports,
    Names,
    ProvidedExport,
    ProviderFile,
    ProviderIndex, //
};
use crate::lexer::{
    is_ident,
    path_literal,
    tokens, //
};
use crate::unit::{
    self,
    Unit, //
};
use crate::unsafe_source::is_generated_binding;

/// The most segments of a feature ID.
const MAX_FEATURE_ID_DEPTH: usize = 6;

impl ImportSignature {
    pub fn new(params: &[String], ret: &str) -> Self {
        Self {
            params: params.iter().map(|ty| canonical_type(ty)).collect(),
            ret: canonical_type(ret),
        }
    }
}

fn is_string(word: &str) -> bool {
    word.starts_with('"') || word.starts_with("r\"") || word.starts_with("r#")
}

fn literal(word: &str) -> Result<String> {
    ensure!(is_string(word), "expected a string literal");
    path_literal(word)
}

fn group_end(words: &[&str], open: usize) -> Result<usize> {
    let close = match words.get(open) {
        Some(&"(") => ")",
        Some(&"[") => "]",
        Some(&"{") => "}",
        _ => bail!("expected a delimited group"),
    };
    let mut cursor = open + 1;
    while let Some(word) = words.get(cursor) {
        match *word {
            word if word == close => return Ok(cursor),
            "(" | "[" | "{" => cursor = group_end(words, cursor)?,
            ")" | "]" | "}" => bail!("mismatched delimiters"),
            _ => {}
        }
        cursor += 1;
    }
    bail!("unterminated group")
}

fn attributes<'a, 'b>(words: &'a [&'b str], cursor: &mut usize) -> Result<Vec<&'a [&'b str]>> {
    let mut attrs = Vec::new();
    while words
        .get(*cursor..)
        .is_some_and(|tail| tail.starts_with(&["#", "["]))
    {
        let close = group_end(words, *cursor + 1)?;
        attrs.push(&words[*cursor + 2..close]);
        *cursor = close + 1;
    }
    Ok(attrs)
}

fn after_visibility(words: &[&str], mut cursor: usize) -> Result<usize> {
    if words.get(cursor) == Some(&"pub") {
        cursor += 1;
        if words.get(cursor) == Some(&"(") {
            cursor = group_end(words, cursor)? + 1;
        }
    }
    Ok(cursor)
}

fn parts<'a, 'b>(words: &'a [&'b str], separator: &str) -> Result<Vec<&'a [&'b str]>> {
    let (mut cursor, mut start, mut angles) = (0, 0, 0usize);
    let mut items = Vec::new();
    while let Some(word) = words.get(cursor) {
        match *word {
            "(" | "[" | "{" => cursor = group_end(words, cursor)?,
            "<" => angles += 1,
            ">" if cursor == 0 || words[cursor - 1] != "-" => angles = angles.saturating_sub(1),
            word if word == separator && angles == 0 => {
                items.push(&words[start..cursor]);
                start = cursor + 1;
            }
            _ => {}
        }
        cursor += 1;
    }
    if start < words.len() {
        items.push(&words[start..]);
    }
    Ok(items)
}

fn canonical_type(text: &str) -> String {
    let tokens = tokens(text);
    let words = tokens
        .iter()
        .map(|(word, _)| word.as_str())
        .collect::<Vec<_>>();
    let mut words = words.as_slice();
    let mut normalized = Vec::new();
    while let Some(word) = words.first().copied() {
        match words {
            [":", ":", root, ..]
                if matches!(*root, "lunar" | "lunar_core" | "core" | "std" | "kernel") =>
            {
                words = &words[2..]
            }
            ["lunar", ":", ":", "bindings", ":", ":", ..] => {
                normalized.extend(["bindings", ":", ":"]);
                words = &words[6..];
            }
            ["b", ":", ":", ..] => {
                normalized.extend(["bindings", ":", ":"]);
                words = &words[3..];
            }
            [root, ":", ":", "ffi", ":", ":", ..]
                if matches!(*root, "core" | "lunar" | "kernel" | "std") =>
            {
                words = &words[6..];
            }
            _ => {
                normalized.push(match word {
                    "c_int" => "i32",
                    "c_uint" => "u32",
                    "c_short" => "i16",
                    "c_ushort" => "u16",
                    "c_schar" => "i8",
                    "c_uchar" => "u8",
                    "c_longlong" => "i64",
                    "c_ulonglong" => "u64",
                    "c_long" => "isize",
                    "c_ulong" => "usize",
                    _ => word,
                });
                words = &words[1..];
            }
        }
    }
    normalized.join(" ")
}

pub fn function_signature(words: &[&str]) -> Result<ImportSignature> {
    let close = group_end(words, 0)?;
    ensure!(words.first() == Some(&"("), "expected function parameters");
    let mut params = Vec::new();
    for arg in parts(&words[1..close], ",")? {
        let mut cursor = 0;
        attributes(arg, &mut cursor)?;
        let ty = match &arg[cursor..] {
            [".", ".", "."] => &arg[cursor..],
            [name, ":", ty @ ..] if is_ident(name) && !ty.is_empty() => ty,
            _ => bail!("expected a named parameter and type"),
        };
        params.push(ty.join(" "));
    }
    let ret = match &words[close + 1..] {
        [] => "()".into(),
        ["-", ">", ty @ ..] if !ty.is_empty() => ty.join(" "),
        _ => bail!("expected a function return type"),
    };
    Ok(ImportSignature::new(&params, &ret))
}

fn link_names(attr: &[&str], conditional: &mut Vec<String>) -> Result<Option<String>> {
    match attr {
        ["link_name", "=", name] => Ok(Some(
            literal(name).context("link_name takes a string literal")?,
        )),
        ["link_name", ..] => bail!("link_name takes a string literal"),
        ["cfg_attr", "(", body @ .., ")"] => {
            for attr in parts(body, ",")?.into_iter().skip(1) {
                if let Some(name) = link_names(attr, conditional)? {
                    conditional.push(name);
                }
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn import_item(words: &[&str]) -> Result<ImportItem> {
    let mut cursor = 0;
    let attrs = attributes(words, &mut cursor)?;
    let mut links = Vec::new();
    let mut link = None;
    for attr in attrs {
        if let Some(name) = link_names(attr, &mut links)? {
            ensure!(link.replace(name).is_none(), "duplicate link_name");
        }
    }
    let cursor = after_visibility(words, cursor)?;
    let (name, signature) = match &words[cursor..] {
        ["fn", name, tail @ ..] => (*name, Some(function_signature(tail)?)),
        ["static", "mut", name, ":", ty @ ..] | ["static", name, ":", ty @ ..]
            if !ty.is_empty() =>
        {
            (*name, None)
        }
        _ => bail!("expected a foreign function or static declaration"),
    };
    ensure!(is_ident(name), "expected a foreign item name");
    let link = link.unwrap_or_else(|| name.into());
    if !links.contains(&link) {
        links.push(link);
    }
    Ok(ImportItem {
        name: name.into(),
        links,
        signature,
    })
}

fn import(words: &[&str]) -> Result<Import> {
    let (stock, tail) = match words {
        ["stock", ":", tail @ ..] => (true, tail),
        ["from", ":", tail @ ..] => (false, tail),
        _ => bail!("expected `from: \"feature/id\",` or `stock: \"module\",`"),
    };
    let end = tail
        .iter()
        .position(|word| *word == ",")
        .context("expected `,` after provider")?;
    let [name] = &tail[..end] else {
        bail!("expected a string literal for the provider");
    };
    let provider = literal(name)?;
    let mut items = &tail[end + 1..];
    ensure!(
        if stock {
            !provider.is_empty()
                && provider
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        } else {
            is_feature_id(&provider)
        },
        "invalid provider {provider:?}"
    );
    let mut declarations = Vec::new();
    while !items.is_empty() {
        let mut end = 0;
        while let Some(word) = items.get(end) {
            match *word {
                "(" | "[" | "{" => end = group_end(items, end)?,
                ";" => break,
                _ => {}
            }
            end += 1;
        }
        ensure!(end < items.len(), "expected `;` after imported declaration");
        declarations.push(import_item(&items[..end])?);
        items = &items[end + 1..];
    }
    ensure!(!declarations.is_empty(), "no imported declarations");
    Ok(Import {
        provider,
        stock,
        items: declarations,
    })
}

pub fn scan(source: &str) -> (Vec<usize>, Vec<(usize, Result<Import>)>) {
    let tokens = tokens(source);
    let words: Vec<_> = tokens.iter().map(|(word, _)| word.as_str()).collect();
    let mut blocks = Vec::new();
    let mut imports = Vec::new();
    for (cursor, (word, line)) in tokens.iter().enumerate() {
        let tail = &words[cursor..];
        if word == "extern"
            && !words[..cursor].ends_with(&["r", "#"])
            && (tail.get(1) == Some(&"{")
                || (tail.get(1).is_some_and(|abi| is_string(abi)) && tail.get(2) == Some(&"{")))
        {
            blocks.push(*line);
        }
        if tail.starts_with(&["lunar", ":", ":", "import", "!"]) {
            let declaration = group_end(tail, 5).and_then(|end| import(&tail[6..end]));
            imports.push((*line, declaration));
        } else if tail.starts_with(&["import", "!"])
            && !words[..cursor].ends_with(&["lunar", ":", ":"])
        {
            imports.push((*line, Err(Error::msg("use the full path lunar::import!"))));
        }
    }
    (blocks, imports)
}

/// Whether `value` is a feature ID: 1 to [`MAX_FEATURE_ID_DEPTH`] segments of
/// `^[a-z0-9_]+$` separated by `/`.
fn is_feature_id(value: &str) -> bool {
    let segments: Vec<&str> = value.split('/').collect();
    segments.len() <= MAX_FEATURE_ID_DEPTH && segments.iter().all(|s| is_feature_segment(s))
}

/// Whether `value` is one segment of a feature ID or alias (`^[a-z0-9_]+$`).
fn is_feature_segment(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn macro_data(words: &[&str], symbols: &mut Vec<Defined>) -> Result<()> {
    let ["lunar", ":", ":", name, "!", ..] = words else {
        return Ok(());
    };
    if *name != "export_var" {
        return Ok(());
    }
    let close = group_end(words, 5)?;
    let body = &words[6..close];
    // `NAME: Ty { symbol: x, .. }` exports the storage under `x`.
    for window in body.windows(3) {
        match window {
            ["symbol", ":", symbol] if is_ident(symbol) => symbols.push(Defined {
                name: (*symbol).into(),
                kind: DefinedKind::Data,
            }),
            _ => {}
        }
    }
    Ok(())
}

fn attributed_symbol(words: &[&str], symbols: &mut Vec<Defined>) -> Result<()> {
    let mut cursor = 0;
    let attrs = attributes(words, &mut cursor)?;
    let mut unmangled = false;
    let mut export = None;
    for attr in attrs {
        let attr = match attr {
            ["unsafe", "(", inner @ .., ")"] => inner,
            attr => attr,
        };
        match attr {
            ["no_mangle"] => unmangled = true,
            ["export_name", "=", name] => export = Some(literal(name)?),
            _ => {}
        }
    }
    if !unmangled && export.is_none() {
        return Ok(());
    }
    cursor = after_visibility(words, cursor)?;
    while matches!(
        words.get(cursor),
        Some(&"const" | &"unsafe" | &"extern" | &"async")
    ) || words.get(cursor).is_some_and(|word| is_string(word))
    {
        cursor += 1;
    }
    let (name, kind) = match &words[cursor..] {
        ["fn", name, ..] => (*name, DefinedKind::Function),
        ["static", "mut", name, ..] | ["static", name, ..] => (*name, DefinedKind::Data),
        _ => return Ok(()),
    };
    symbols.push(Defined {
        name: export.unwrap_or_else(|| name.into()),
        kind,
    });
    Ok(())
}

/// The seam to the reader of Rust parameters: the `symbol` names of the `lunar::params!`
/// declarations of a Rust source, in declaration order.
pub type ParamSymbols<'a> = &'a dyn Fn(&str) -> Vec<String>;

/// The symbols that the Rust source `source` defines, in the order lunar records them:
/// the parameter symbols (`params`), then the `lunar::export_var!` symbols and the
/// `#[no_mangle]` and `#[export_name]` items in token order. A later entry of a name
/// replaces an earlier one.
pub fn defined(source: &str, params: ParamSymbols<'_>) -> Vec<Defined> {
    let mut symbols = Vec::new();
    if !source.contains('#') && !source.contains("lunar") {
        return symbols;
    }
    let tokens = tokens(source);
    symbols.extend(params(source).into_iter().map(|name| Defined {
        name,
        kind: DefinedKind::Data,
    }));
    let words: Vec<_> = tokens.iter().map(|(word, _)| word.as_str()).collect();
    for (cursor, word) in words.iter().enumerate() {
        if *word == "lunar" {
            let _ = macro_data(&words[cursor..], &mut symbols);
        } else if *word == "#" {
            let _ = attributed_symbol(&words[cursor..], &mut symbols);
        }
    }
    symbols
}

/// The signature of the Rust function of the `#[c_header]` bridge whose declaration body is
/// `words`: what an import of it must write.
pub fn bridge_signature(words: &[&str]) -> Result<ImportSignature> {
    let open = words
        .iter()
        .position(|word| *word == "fn")
        .context("missing bridge function")?;
    let open = open
        + if words.get(open + 2) == Some(&"as") {
            4
        } else {
            2
        };
    let close = closing(words, open)?;
    let end = (close + 1..words.len())
        .find(|&at| words[at..].starts_with(&["=", ">"]) || matches!(words[at], "{" | ";"))
        .unwrap_or(words.len());
    function_signature(&words[open..end])
}

/// The signatures that the Rust `sources` (path, text) of a provider export, each with its
/// file, in the order lunar records them: the bridges of `#[c_header]` exports, and the
/// native exports derived in the names of the first Rust root of `roots` (in object order)
/// that reaches their file, else of their file as a root. `bindgen` are the struct tags of
/// its bindgen output.
pub fn import_signatures(
    roots: &[String],
    sources: &BTreeMap<String, String>,
    bindgen: &[String],
) -> Vec<(String, ProvidedExport)> {
    let mut names_by_root = None;
    let mut signatures = Vec::new();
    for (file, source) in sources {
        if !source.contains("export") {
            continue;
        }
        for body in export_bodies(source).unwrap_or_default() {
            let words: Vec<_> = body.iter().map(String::as_str).collect();
            if is_legacy(&words) {
                if let Ok((name, alias)) = rust_bridge("export", &words) {
                    let signature = unit::parsed(bridge_signature(&words));
                    let export = ProvidedExport {
                        alias: (name != alias).then_some(alias),
                        name,
                        signature,
                    };
                    signatures.push((file.clone(), export));
                }
            } else if let Ok(Some(declared)) = native(&words) {
                let names_by_root = names_by_root.get_or_insert_with(|| {
                    roots
                        .iter()
                        .map(|root| {
                            let mut files = BTreeSet::new();
                            let names = Names::of_root_with(root, bindgen, |path| {
                                let text = sources.get_key_value(path)?;
                                files.insert(text.0.as_str());
                                Some(text.1.clone())
                            });
                            (files, names)
                        })
                        .collect::<Vec<_>>()
                });
                let signature = names_by_root
                    .iter()
                    .find(|(files, _)| files.contains(file.as_str()))
                    .map(|(_, names)| derive(&declared, names))
                    .unwrap_or_else(|| {
                        derive(
                            &declared,
                            &Names::of_root_with(file, bindgen, |path| sources.get(path).cloned()),
                        )
                    })
                    .map(|export| ImportSignature::new(&export.rust_args, &export.rust_ret));
                let export = ProvidedExport {
                    name: declared.name,
                    alias: None,
                    signature: unit::parsed(signature),
                };
                signatures.push((file.clone(), export));
            }
        }
    }
    signatures
}

/// Whether the Rust file `path` is an import source: outside `patches/` and not a
/// generated binding.
fn is_import_source(path: &str) -> bool {
    path.ends_with(".rs") && !path.starts_with("patches/") && !is_generated_binding(path)
}

/// The imports of each copied Rust file of `unit` ([`scan`]), in file order.
pub fn imports(unit: &Unit) -> Imports {
    let files = unit
        .rust()
        .map(|source| {
            let (bare_externs, sites) = scan(&source.text);
            ImportFile {
                path: source.path.clone(),
                bare_externs: bare_externs.into_iter().map(unit::line_number).collect(),
                imports: sites
                    .into_iter()
                    .map(|(line, import)| ImportSite {
                        line: unit::line_number(line),
                        import: unit::parsed(import),
                    })
                    .collect(),
            }
        })
        .collect();
    Imports { files }
}

/// What the Rust sources of `unit` define and export for the imports of other features, per
/// copied Rust file in file order; a file that is no import source is listed empty. `types`
/// are the struct tags of the provider's bindgen output, `params` reads the parameter
/// symbols of a source.
pub fn provider_index(unit: &Unit, types: &[String], params: ParamSymbols<'_>) -> ProviderIndex {
    let sources: BTreeMap<String, String> = unit
        .rust()
        .filter(|source| is_import_source(&source.path))
        .map(|source| (source.path.clone(), source.text.clone()))
        .collect();
    let roots: Vec<String> = unit.roots.iter().map(|root| root.path.clone()).collect();
    let mut signatures = import_signatures(&roots, &sources, types);
    let files = unit
        .rust()
        .map(|source| {
            if !is_import_source(&source.path) {
                return ProviderFile {
                    path: source.path.clone(),
                    ..ProviderFile::default()
                };
            }
            let (own, rest) = signatures
                .drain(..)
                .partition(|(file, _)| *file == source.path);
            signatures = rest;
            ProviderFile {
                path: source.path.clone(),
                defined: defined(&source.text, params),
                exports: own.into_iter().map(|(_, export)| export).collect(),
            }
        })
        .collect();
    ProviderIndex { files }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Parsed;
    use crate::unit::{
        Root,
        Source, //
    };

    fn unit(files: &[(&str, &str)]) -> Unit {
        Unit {
            files: files
                .iter()
                .map(|(path, text)| Source {
                    path: (*path).into(),
                    text: (*text).into(),
                })
                .collect(),
            ..Unit::default()
        }
    }

    #[test]
    fn bare_extern_blocks_are_errors_even_under_cfg_and_inside_functions() {
        let source = r##"
            extern "C" { fn first(); }
            fn local() { extern { static DATA: i32; } }
            #[cfg(any())]
            unsafe extern r#"C"# { fn third(); }
            extern "C" fn definition() {}
            type Callback = unsafe extern "C" fn();
            // extern "C" { fn commented(); }
            const TEXT: &str = r#"extern { fn quoted(); }"#;
        "##;
        let found = imports(&unit(&[("main.rs", source)])).files;
        assert_eq!(found[0].bare_externs, [2, 3, 5]);
        assert!(found[0].imports.is_empty());
    }

    /// The provider of the import tests: native exports, a bridge, parameters, storage and
    /// unmangled items.
    const PROVIDER: &str = r#"
            use lunar::task::Task;
            #[lunar::export(gpl, symbol = by_task)]
            fn accepts(task: &Task) -> bool { true }
            #[lunar::export(gpl, symbol = by_offset)]
            fn read_offset(offset: lunar::ffi::c_ulong) -> i32 { 0 }
            #[lunar::export(c_header, symbol = public_add, id = bridge_add)]
            fn add(value: i32) -> i32 { value }
            lunar::params! {
                LEVEL: u32 { symbol: true },
                ENABLE: bool { default: gate, symbol: "gate" },
            }
            lunar::export_var! { VALUE: i32 { symbol: value, gpl: true } }
            #[unsafe(export_name = "renamed_data")]
            static FLAG: bool = false;
            #[no_mangle] extern "C" fn unchecked() {}
            #[no_mangle] static NO_GOLDEN: bool = false;
        "#;

    /// The parameter symbols of [`PROVIDER`], as the parameter reader gives them.
    fn provider_params(source: &str) -> Vec<String> {
        if source.contains("lunar::params!") {
            vec!["level".into(), "gate".into()]
        } else {
            Vec::new()
        }
    }

    #[test]
    fn imports_check_native_legacy_data_and_link_names() {
        let imports_source = r##"
            lunar::import! {
                from: r#"core/provider"#,
                /// Function with a public C name.
                #[cfg(any())]
                #[cfg_attr(any(), link_name = "public_add")]
                #[link_name = "bridge_add"]
                fn local_add(argument: lunar::ffi::c_int) -> i32;
                #[link_name = "by_task"] fn first(task: *mut b::task_struct) -> bool;
                #[link_name = "by_task"] fn second(task: *mut bindings::task_struct) -> bool;
                fn by_task(task: *mut ::lunar::bindings::task_struct) -> bool;
                fn by_offset(offset: usize) -> i32;
                static level: u32;
                static mut gate: bool;
                static value: i32;
                static renamed_data: bool;
                fn unchecked(value: i64);
            }
            lunar::import! { stock: "sample-module", fn stock_test_only(); }
        "##;
        let found = imports(&unit(&[("main.rs", imports_source)])).files;
        let [first, stock] = &found[0].imports[..] else {
            panic!("two imports: {found:?}");
        };
        assert_eq!((first.line, stock.line), (2, 19));
        let Parsed::Ok { value: first } = &first.import else {
            panic!("the first import reads");
        };
        assert_eq!(
            (first.provider.as_str(), first.stock),
            ("core/provider", false)
        );
        let items: Vec<(&str, Vec<&str>)> = first
            .items
            .iter()
            .map(|item| {
                let links = item.links.iter().map(String::as_str).collect();
                (item.name.as_str(), links)
            })
            .collect();
        assert_eq!(items[0], ("local_add", vec!["public_add", "bridge_add"]));
        assert_eq!(items[1], ("first", vec!["by_task"]));
        assert_eq!(items[3], ("by_task", vec!["by_task"]));
        assert_eq!(items[5], ("level", vec!["level"]));
        assert!(first.items[5].signature.is_none());
        let local_add = first.items[0].signature.as_ref().unwrap();
        assert_eq!(local_add, &ImportSignature::new(&["i32".into()], "i32"));
        // Every spelling of the kernel type is one signature.
        let by_task = first.items[3].signature.as_ref().unwrap();
        for item in &first.items[1..3] {
            assert_eq!(item.signature.as_ref(), Some(by_task));
        }
        let Parsed::Ok { value: stock } = &stock.import else {
            panic!("the stock import reads");
        };
        assert_eq!(
            (stock.provider.as_str(), stock.stock),
            ("sample-module", true)
        );
        // The provider defines and exports what the imports name.
        let index = provider_index(&unit(&[("main.rs", PROVIDER)]), &[], &provider_params);
        let defined: Vec<(&str, DefinedKind)> = index.files[0]
            .defined
            .iter()
            .map(|defined| (defined.name.as_str(), defined.kind))
            .collect();
        assert_eq!(
            defined,
            [
                ("level", DefinedKind::Data),
                ("gate", DefinedKind::Data),
                ("value", DefinedKind::Data),
                ("renamed_data", DefinedKind::Data),
                ("unchecked", DefinedKind::Function),
                ("NO_GOLDEN", DefinedKind::Data),
            ]
        );
        let signatures: Vec<(&str, Option<&str>, &ImportSignature)> = index.files[0]
            .exports
            .iter()
            .map(|found| {
                let Parsed::Ok { value: signature } = &found.signature else {
                    panic!("{} has a signature", found.name);
                };
                (found.name.as_str(), found.alias.as_deref(), signature)
            })
            .collect();
        assert_eq!(
            signatures,
            [
                ("by_task", None, by_task),
                (
                    "by_offset",
                    None,
                    first.items[4].signature.as_ref().unwrap()
                ),
                ("public_add", Some("bridge_add"), local_add),
            ]
        );
    }

    #[test]
    fn bad_import_providers_names_kinds_and_signatures_are_errors() {
        for (import, diagnostic) in [
            (
                r#"stock: "sample-module", #[link_name = concat!("a", "b")] fn call();"#,
                "link_name takes a string literal",
            ),
            (
                r#"stock: "sample-module", #[cfg_attr(any(), link_name = 42)] fn call();"#,
                "link_name takes a string literal",
            ),
            (
                r#"stock: "sample-module", #[link_name = x] fn call();"#,
                "link_name takes a string literal: expected a string literal",
            ),
            (
                r#"stock: "sample-module", safe fn call();"#,
                "expected a foreign function or static declaration",
            ),
            (r#"from: "core/provider","#, "no imported declarations"),
            (
                r#"stock: 42, fn call();"#,
                "expected a string literal for the provider",
            ),
        ] {
            let source = format!("lunar::import! {{ {import} }}");
            let found = imports(&unit(&[("main.rs", &source)])).files;
            let [site] = &found[0].imports[..] else {
                panic!("{source}: {found:?}");
            };
            let error = Parsed::Error {
                message: diagnostic.to_string(),
            };
            assert_eq!(site.import, error, "{source}");
        }
        let found = imports(&unit(&[(
            "main.rs",
            r#"import! { from: "core/provider", fn call(); }"#,
        )]))
        .files;
        assert_eq!(
            found[0].imports[0].import,
            Parsed::Error {
                message: "use the full path lunar::import!".to_string(),
            }
        );
    }

    #[test]
    fn provider_signatures_derive_in_the_first_root_that_reaches_the_file() {
        let mut provider = unit(&[
            ("a.rs", "mod ffi;\n"),
            (
                "ffi.rs",
                "pub(crate) struct own;\n#[lunar::export] fn get(p: *mut own) -> u32 { 0 }\n",
            ),
            ("patches/p.rs", "#[lunar::export] fn patched() {}\n"),
            ("alone.rs", "#[lunar::export] fn alone(p: *mut own) {}\n"),
        ]);
        provider.roots = vec![Root {
            path: "a.rs".into(),
            glue: false,
        }];
        let index = provider_index(&provider, &[], &|_: &str| Vec::new());
        let paths: Vec<&str> = index.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["a.rs", "ffi.rs", "patches/p.rs", "alone.rs"]);
        // Each import source with its own exports; patches/ is listed empty.
        let names: Vec<Vec<&str>> = index
            .files
            .iter()
            .map(|file| file.exports.iter().map(|e| e.name.as_str()).collect())
            .collect();
        assert_eq!(names, [vec![], vec!["get"], vec![], vec!["alone"]]);
        assert_eq!(
            index.files[1].exports[0].signature,
            Parsed::Ok {
                value: ImportSignature::new(&["*mut crate::ffi::own".into()], "u32"),
            }
        );
        // A file no root reaches is its own root, where `own` is unknown.
        assert_eq!(
            index.files[3].exports[0].signature,
            Parsed::Error {
                message: "alone: parameter p: cannot derive the C type of * mut own; write #[c_type = \"..\"] (#[c_return] for the return type): unknown Rust type own".to_string(),
            }
        );
    }
}
