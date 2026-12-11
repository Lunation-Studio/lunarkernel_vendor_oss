// SPDX-License-Identifier: GPL-2.0

//! Native C exports: the conservative source declarations of `#[lunar::export]`, their
//! derivation in the names of the Rust root that exports them, the `lunar::export_var!`
//! entries and the headers that `lunar::export_headers!` names. lunar keeps the judgments:
//! which root owns which export, duplicate names, CRC pins, goldens and the objects.

use std::ops::Range;

use crate::attr;
use crate::blank::blank_comments;
use crate::blocks::{
    rust_items,
    skip_group, //
};
use crate::bridge::bridges;
use crate::bridge::rust_bridge;
use crate::error::{
    Context,
    Result, //
};
use crate::export_derive;
use crate::facts::{
    BridgeName,
    Declared,
    Export,
    ExportFile,
    ExportItem,
    ExportRoot,
    ExportSignature,
    ExportVar,
    ExportVarSite,
    HeaderFile,
    HeaderRef,
    HeaderRefs,
    Names,
    NativeExports,
    Parsed,
    RootExport,
    Typed, //
};
use crate::imports::bridge_signature;
use crate::lexer::Token;
use crate::lexer::{
    path_literal,
    tokens, //
};
use crate::literal::{
    self,
    Language,
    Value, //
};
use crate::modinfo::{
    macro_body,
    under_attr, //
};
use crate::unit::{
    self,
    Root,
    Unit, //
};

pub(crate) fn ident(s: &str) -> bool {
    !s.is_empty()
        && !s.as_bytes()[0].is_ascii_digit()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// The errors that `#[lunar::export]` reports the same way as the lunar macro.
fn duplicate(attr: &str) -> String {
    format!("#[lunar::export]: duplicate #[{attr}]")
}

const HEADER_FIRST: &str =
    "#[lunar::export]: #[c_header] must be the first token, before documentation and attributes";

fn mixed(attr: &str) -> String {
    format!(
        "#[lunar::export]: a #[c_header] bridge takes no #[{attr}]; its C wrapper declares the export"
    )
}

const UNSUPPORTED: &str = "#[lunar::export]: unsupported attribute; a native export takes documentation, #[gpl], #[namespace = \"..\"], #[crc_pin = \"..\"] and #[c_return = \"..\"]";

const UNSUPPORTED_PARAM: &str =
    "#[lunar::export]: unsupported parameter attribute; a parameter takes #[c_type = \"..\"] only";

const C_FIELD: &str = "#[lunar::export]: the c: field is gone; the C prototype is derived from the Rust signature, with #[c_type] or #[c_return] where it needs a C name";

/// Derives the native export `declared` in the names of its Rust root.
pub(crate) fn derive(declared: &Declared, names: &Names) -> Result<Export> {
    let Declared {
        name,
        gpl,
        namespace,
        pin,
        signature,
        args,
    } = declared;
    ensure!(ident(name), "invalid export name");
    ensure!(
        namespace.is_empty() || ident(namespace),
        "invalid export namespace"
    );
    ensure!(
        pin.is_empty()
            || (pin.len() == 10
                && pin.starts_with("0x")
                && u32::from_str_radix(&pin[2..], 16).is_ok()),
        "invalid crc_pin"
    );
    let c = |typed: &Typed| -> Result<String> {
        match &typed.c {
            Some(c) => Ok(c.clone()),
            None => names.c_of(&typed.rust),
        }
    };
    let ret = c(&signature.ret).with_context(|| format!("{name}: the return type"))?;
    let mut params = Vec::new();
    for (i, param) in signature.params.iter().enumerate() {
        let what = args
            .get(i)
            .map_or(format!("parameter {i}"), |arg| format!("parameter {arg}"));
        let ty = c(param).with_context(|| format!("{name}: {what}"))?;
        ensure!(ty != "void", "{name}: {what} has the C type void");
        params.push(ty);
    }
    let rust_ret = if ret == "void" {
        "()".into()
    } else {
        names
            .rust_of(&ret)
            .with_context(|| format!("{name}: the return type"))?
    };
    let rust_args = params
        .iter()
        .map(|ty| names.rust_of(ty))
        .collect::<Result<Vec<_>>>()
        .with_context(|| format!("{name}: a parameter type"))?;
    Ok(Export {
        name: name.clone(),
        gpl: *gpl,
        namespace: namespace.clone(),
        pin: pin.clone(),
        signature: signature.clone(),
        ret,
        params,
        rust_args,
        rust_ret,
    })
}

/// The index of the bracket that closes the one at `words[open]`.
pub(crate) fn closing(words: &[&str], open: usize) -> Result<usize> {
    let mut depth = 0usize;
    for (at, word) in words.iter().enumerate().skip(open) {
        match *word {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                if depth == 0 {
                    return Ok(at);
                }
            }
            _ => {}
        }
    }
    bail!("unterminated #[lunar::export]")
}

/// The items of `words` separated by commas outside brackets, angle brackets included
/// (not the `>` of an arrow).
pub(crate) fn top_level_items<'a>(words: &'a [&'a str]) -> Vec<&'a [&'a str]> {
    let mut items = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, word) in words.iter().enumerate() {
        match *word {
            "(" | "[" | "{" | "<" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            ">" if i == 0 || words[i - 1] != "-" => depth -= 1,
            "," if depth == 0 => {
                items.push(&words[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < words.len() {
        items.push(&words[start..]);
    }
    items
}

/// Whether the body `body` of an export declaration starts with `#[c_header]`, the marker of a
/// legacy bridge whose C wrapper and prototype the feature writes.
pub fn is_legacy(body: &[&str]) -> bool {
    body.starts_with(&["#", "[", "c_header", "]"])
}

/// Checks the legacy bridge after its `#[c_header]` marker: no second marker, no native
/// export attribute.
pub(crate) fn check_legacy(body: &[&str]) -> Result<()> {
    let mut i = 0;
    while body.get(i) == Some(&"#") && body.get(i + 1) == Some(&"[") {
        match body.get(i + 2) {
            Some(&"c_header") => bail!("{}", duplicate("c_header")),
            Some(attr @ (&"gpl" | &"namespace" | &"crc_pin" | &"c_return")) => {
                bail!("{}", mixed(attr))
            }
            _ => {}
        }
        i = closing(body, i + 1)? + 1;
    }
    ensure!(
        !body.windows(3).any(|w| w == ["#", "[", "c_type"]),
        "{}",
        mixed("c_type")
    );
    Ok(())
}

/// The native export that the body `body` (the tokens inside its braces) of a
/// export declaration declares; `None` for a legacy `#[c_header]` bridge.
pub(crate) fn native(body: &[&str]) -> Result<Option<Declared>> {
    if is_legacy(body) {
        check_legacy(&body[4..])?;
        return Ok(None);
    }
    let mut gpl = false;
    let (mut namespace, mut pin, mut c_return) = (None, None, None);
    let mut i = 0;
    while body.get(i) == Some(&"#") {
        ensure!(body.get(i + 1) == Some(&"["), "malformed export attribute");
        let close = closing(body, i + 1)?;
        match &body[i + 2..close] {
            ["doc", "=", text] => {
                path_literal(text)?;
            }
            ["gpl"] => {
                ensure!(!gpl, "{}", duplicate("gpl"));
                gpl = true;
            }
            [key @ ("namespace" | "crc_pin" | "c_return"), "=", value] => {
                let slot = match *key {
                    "namespace" => &mut namespace,
                    "crc_pin" => &mut pin,
                    _ => &mut c_return,
                };
                ensure!(slot.is_none(), "{}", duplicate(key));
                *slot = Some(path_literal(value)?);
            }
            ["c_header"] => bail!("{HEADER_FIRST}"),
            _ => bail!("{UNSUPPORTED}"),
        }
        i = close + 1;
    }
    ensure!(
        !(body.get(i) == Some(&"c") && body.get(i + 1) == Some(&":")),
        "{C_FIELD}"
    );
    if body.get(i) == Some(&"context") {
        ensure!(
            body.get(i + 1) == Some(&":")
                && body.get(i + 2).is_some_and(|w| ident(w))
                && body.get(i + 3) == Some(&","),
            "malformed export context"
        );
        i += 4;
    }
    if body.get(i) == Some(&"pub") {
        i += 1;
        if body.get(i) == Some(&"(") {
            i = closing(body, i)? + 1;
        }
    }
    ensure!(
        body.get(i) == Some(&"fn"),
        "native exports require a safe fn"
    );
    let name = *body.get(i + 1).context("missing export name")?;
    ensure!(ident(name), "invalid export name");
    ensure!(
        body.get(i + 2) == Some(&"("),
        "{name}: native exports take no `as` name and no generics"
    );
    let close = closing(body, i + 2)?;
    let mut params = Vec::new();
    let mut args = Vec::new();
    for item in top_level_items(&body[i + 3..close]) {
        let (c, rest) = match item {
            ["#", "[", "c_type", "=", value, "]", rest @ ..] => {
                (Some(export_derive::c_text(&path_literal(value)?)?), rest)
            }
            ["#", ..] => bail!("{UNSUPPORTED_PARAM}"),
            rest => (None, rest),
        };
        let [arg, ":", ty @ ..] = rest else {
            bail!("{name}: malformed export parameter");
        };
        ensure!(
            ident(arg) && !ty.is_empty(),
            "{name}: malformed export parameter"
        );
        args.push((*arg).to_string());
        params.push(Typed {
            c,
            rust: ty.join(" "),
        });
    }
    let mut j = close + 1;
    let mut ret = Vec::new();
    if body.get(j) == Some(&"-") && body.get(j + 1) == Some(&">") {
        j += 2;
        while j < body.len() && body[j] != "{" && !(body[j] == "=" && body.get(j + 1) == Some(&">"))
        {
            ret.push(body[j]);
            j += 1;
        }
        ensure!(!ret.is_empty(), "{name}: missing return type");
    }
    ensure!(
        body.get(j) == Some(&"{") || (body.get(j) == Some(&"=") && body.get(j + 1) == Some(&">")),
        "{name}: a native export has a body or => handler;"
    );
    Ok(Some(Declared {
        name: name.to_string(),
        gpl,
        namespace: namespace.unwrap_or_default(),
        pin: pin.unwrap_or_default(),
        signature: ExportSignature {
            params,
            ret: Typed {
                c: c_return.map(|c| export_derive::c_text(&c)).transpose()?,
                rust: ret.join(" "),
            },
        },
        args,
    }))
}

/// `source` with each line doc comment (`/// ..`) written as `#[doc = ""]`, as the macro
/// sees it: the token scan otherwise drops comments, and the position of `#[c_header]`
/// among the attributes matters.
pub(crate) fn doc_attributes(source: &str) -> String {
    let blank = blank_comments(source);
    source
        .split('\n')
        .zip(blank.split('\n'))
        .map(|(line, blank)| {
            // The comment of the line starts at the first byte that blanking changed.
            let start = line.bytes().zip(blank.bytes()).position(|(a, b)| a != b);
            match start {
                Some(at) if line[at..].starts_with("///") && !line[at..].starts_with("////") => {
                    format!("{}#[doc = \"\"]", &line[..at])
                }
                _ => line.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The declarations of the `#[lunar::export(..)]` functions of `source`, each the body of the
/// hidden export macro that the attribute expands to.
pub(crate) fn export_bodies(source: &str) -> Result<Vec<Vec<String>>> {
    let t = tokens(&doc_attributes(source));
    Ok(attr::find(&t)
        .iter()
        .filter(|item| item.kind == "export")
        .filter_map(|item| item.declaration())
        .map(|(_, body)| body.into_iter().map(|t| t.0).collect())
        .collect())
}

/// The native export declarations of `source`, as lunar reads them; legacy `#[c_header]`
/// bridges declare none.
#[cfg(test)]
fn declarations(source: &str) -> Result<Vec<Declared>> {
    let mut result = Vec::new();
    for body in export_bodies(source)? {
        let words: Vec<&str> = body.iter().map(String::as_str).collect();
        result.extend(native(&words)?);
    }
    Ok(result)
}

/// The header lists of the `lunar::export_headers!("a.h", ...);` invocations of `source`,
/// each checked: a relative header path without `..`.
pub fn export_headers(source: &str) -> Result<Vec<Vec<String>>> {
    let t = tokens(source);
    let words: Vec<&str> = t.iter().map(|t| t.0.as_str()).collect();
    let mut result = Vec::new();
    let mut i = 0;
    while i + 5 < words.len() {
        if words[i..i + 5] != ["lunar", ":", ":", "export_headers", "!"] {
            i += 1;
            continue;
        }
        ensure!(
            matches!(words[i + 5], "(" | "[" | "{"),
            "malformed lunar::export_headers!"
        );
        let close = closing(&words, i + 5)?;
        let mut headers = Vec::new();
        for item in top_level_items(&words[i + 6..close]) {
            let [literal] = item else {
                bail!("lunar::export_headers! takes header string literals");
            };
            let h = path_literal(literal)?;
            ensure!(
                !h.is_empty()
                    && h.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
                    && !h.split('/').any(|s| s == ".."),
                "invalid export header {h}"
            );
            headers.push(h);
        }
        ensure!(
            !headers.is_empty(),
            "lunar::export_headers! lists no header"
        );
        result.push(headers);
        i = close + 1;
    }
    Ok(result)
}

/// The native exports of `unit`: the `#[lunar::export]` items and bridges of each Rust file,
/// and for each Rust root its names and every native export of those files derived in them.
/// A file that the unit does not hold (a generated one) is not there for the names, as for
/// rustc it is no module of the root that the build checks.
pub fn native_exports(unit: &Unit) -> NativeExports {
    let files: Vec<ExportFile> = unit
        .rust()
        .map(|source| ExportFile {
            path: source.path.clone(),
            items: items(&source.text),
            bridges: bridges(&source.text),
            vars: vars(&source.text),
        })
        .collect();
    let texts = unit.texts();
    let roots = unit
        .roots
        .iter()
        .map(|root| root_exports(unit, &texts, &files, root))
        .collect();
    NativeExports { files, roots }
}

/// Each `#[lunar::export]` of `source` whose hidden declaration lowers, in token order: a
/// native export with its declaration, or a `#[c_header]` bridge with its names and the
/// signature of its Rust function.
fn items(source: &str) -> Vec<ExportItem> {
    let mut items = Vec::new();
    for body in export_bodies(source).unwrap_or_default() {
        let words: Vec<&str> = body.iter().map(String::as_str).collect();
        if is_legacy(&words) {
            let name = rust_bridge("export", &words);
            let signature = name
                .as_ref()
                .ok()
                .map(|_| unit::parsed(bridge_signature(&words)));
            items.push(ExportItem::Bridge {
                invalid: check_legacy(&words[4..])
                    .err()
                    .map(|err| format!("{err:#}")),
                name: unit::parsed(name.map(|(name, alias)| BridgeName { name, alias })),
                signature,
            });
            continue;
        }
        let declared = match native(&words) {
            Ok(Some(declared)) => Ok(declared),
            Ok(None) => continue,
            Err(err) => Err(err),
        };
        items.push(ExportItem::Native {
            declared: unit::parsed(declared),
        });
    }
    items
}

/// The keys that a `lunar::export_var!` entry takes.
const VAR_KEYS: &str = "symbol, gpl, namespace, crc_pin and default";

/// The attributes that can leave an item out of the build.
const CFG_ATTRS: [&str; 2] = ["cfg", "cfg_attr"];

/// Why a `lunar::export_var!` that a `#[cfg]` or `#[cfg_attr]` may leave out is refused.
const VAR_CFG: &str = "lunar::export_var! takes no #[cfg] or #[cfg_attr], on the macro, on an entry or on an inline module or a file that holds it: the build generates the C storage of every entry";

/// The token ranges of `t` that a `#[cfg]` or `#[cfg_attr]` may leave out of the build:
/// the body of each inline module with one of them on it, and the whole file when it has
/// one as an inner attribute (`#![cfg(..)]`, wherever it is: conservatively, one inside an
/// inline module counts for the file).
fn cfg_ranges(t: &[Token]) -> Vec<Range<usize>> {
    let is = |at: usize, word: &str| t.get(at).is_some_and(|token| token.0 == word);
    let mut ranges = Vec::new();
    for at in 0..t.len() {
        if is(at, "#")
            && is(at + 1, "!")
            && is(at + 2, "[")
            && t.get(at + 3)
                .is_some_and(|token| CFG_ATTRS.contains(&token.0.as_str()))
        {
            return vec![Range {
                start: 0,
                end: t.len(),
            }];
        }
        if is(at, "mod") && is(at + 2, "{") {
            // The attributes come before the visibility: `#[cfg(..)] pub(crate) mod m {`.
            let mut start = at;
            if start >= 1 && is(start - 1, ")") {
                let mut open = start - 1;
                while open > 0 && !is(open, "(") {
                    open -= 1;
                }
                if open >= 1 && is(open - 1, "pub") {
                    start = open - 1;
                }
            } else if start >= 1 && is(start - 1, "pub") {
                start -= 1;
            }
            if under_attr(t, start, &CFG_ATTRS) {
                ranges.push(at + 2..skip_group(t, at + 2));
            }
        }
    }
    ranges
}

/// Each entry of the `lunar::export_var!` blocks of `source`, in token order, with the line
/// of its name. Definitions of macros are not read. A block that a `#[cfg]` may leave out
/// ([`cfg_ranges`]) is one error.
fn vars(source: &str) -> Vec<ExportVarSite> {
    let t = tokens(source);
    let left_out = cfg_ranges(&t);
    let mut found = Vec::new();
    let mut at = 0;
    while let Some((word, line)) = t.get(at) {
        if word == "macro_rules" && t.get(at + 1).is_some_and(|token| token.0 == "!") {
            at = skip_group(&t, at + 3);
        } else if let Some(body) = macro_body(&t, at) {
            if word == "export_var" {
                if under_attr(&t, at, &CFG_ATTRS) || left_out.iter().any(|r| r.contains(&at)) {
                    found.push(ExportVarSite {
                        line: unit::line_number(*line),
                        var: unit::parsed(Err(crate::error::Error::msg(VAR_CFG))),
                    });
                } else {
                    found.extend(rust_items(body).map(|entry| {
                        let line = entry_line(entry).unwrap_or(*line);
                        ExportVarSite {
                            line: unit::line_number(line),
                            var: unit::parsed(var(entry)),
                        }
                    }));
                }
            }
            at = skip_group(&t, at + 2);
        } else {
            at += 1;
        }
    }
    found
}

/// The tokens of `entry` after its attributes and visibility.
fn var_head(mut entry: &[Token]) -> Result<&[Token]> {
    while matches!(entry, [(hash, _), (open, _), ..] if hash == "#" && open == "[") {
        ensure!(
            entry
                .get(2)
                .is_none_or(|token| !CFG_ATTRS.contains(&token.0.as_str())),
            "{VAR_CFG}"
        );
        entry = &entry[skip_group(entry, 1)..];
    }
    if entry.first().is_some_and(|token| token.0 == "pub") {
        let start = if entry.get(1).is_some_and(|token| token.0 == "(") {
            skip_group(entry, 1)
        } else {
            1
        };
        entry = &entry[start..];
    }
    Ok(entry)
}

/// The line of the name of `entry`.
fn entry_line(entry: &[Token]) -> Option<usize> {
    var_head(entry).ok()?.first().map(|token| token.1)
}

/// The variable that one `lunar::export_var!` entry declares: `NAME: Type { key: value, }`.
fn var(entry: &[Token]) -> Result<ExportVar> {
    let entry = var_head(entry)?;
    let [(name, _), (colon, _), rest @ ..] = entry else {
        bail!("a lunar::export_var! entry is `NAME: Type {{ symbol: c_name, }}`");
    };
    ensure!(
        colon == ":" && rest.last().is_some_and(|token| token.0 == "}"),
        "{name}: a lunar::export_var! entry is `NAME: Type {{ symbol: c_name, }}`"
    );
    let open = rest
        .iter()
        .position(|token| token.0 == "{")
        .with_context(|| format!("{name}: the entry has no block"))?;
    ensure!(
        skip_group(rest, open) == rest.len(),
        "{name}: a lunar::export_var! entry is `NAME: Type {{ symbol: c_name, }}`"
    );
    let rust = match &rest[..open] {
        [(ty, _)] => ty.as_str(),
        _ => "",
    };
    let c = match rust {
        "bool" => "bool",
        "i32" => "int",
        "u32" => "uint",
        "isize" => "long",
        "usize" => "ulong",
        _ => bail!("{name}: lunar::export_var! takes bool, i32, u32, isize or usize"),
    };
    let (mut symbol, mut gpl, mut namespace, mut pin, mut default) = (None, None, None, None, None);
    for item in rust_items(&rest[open + 1..rest.len() - 1]) {
        let [(key, _), (colon, _), value @ ..] = item else {
            bail!("{name}: a lunar::export_var! key is `key: value`");
        };
        ensure!(
            colon == ":" && !value.is_empty(),
            "{name}: a lunar::export_var! key is `key: value`"
        );
        let words: Vec<&str> = value.iter().map(|token| token.0.as_str()).collect();
        let slot = match key.as_str() {
            "symbol" => &mut symbol,
            "gpl" => &mut gpl,
            "namespace" => &mut namespace,
            "crc_pin" => &mut pin,
            "default" => &mut default,
            _ => bail!("{name}: unknown lunar::export_var! key `{key}`; the keys are {VAR_KEYS}"),
        };
        ensure!(slot.is_none(), "{name}: `{key}` is given twice");
        *slot = Some(words);
    }
    let one = |key: &str, words: &[&str]| -> Result<String> {
        match words {
            [word] => Ok((*word).to_string()),
            _ => bail!("{name}: `{key}` takes a single value"),
        }
    };
    let symbol = one(
        "symbol",
        &symbol
            .with_context(|| format!("{name}: a variable needs `symbol`, the C variable's name"))?,
    )?;
    ensure!(ident(&symbol), "{name}: `symbol` takes a name");
    if let Some(gpl) = &gpl {
        ensure!(
            gpl.as_slice() == ["true"],
            "{name}: `gpl` takes `true`; omit it for `false`"
        );
    }
    let namespace = namespace
        .map(|words| one("namespace", &words))
        .transpose()?
        .unwrap_or_default();
    ensure!(
        namespace.is_empty() || ident(&namespace),
        "{name}: `namespace` takes a name"
    );
    let pin = pin
        .map(|words| {
            literal::rust_string(&one("crc_pin", &words)?)
                .with_context(|| format!("{name}: `crc_pin` takes a string literal"))
        })
        .transpose()?
        .unwrap_or_default();
    let default = default
        .map(|words| {
            let text = words.concat();
            match literal::initializer(&text, rust, Language::Rust) {
                Some(Value::Boolean(value)) => Ok(value.to_string()),
                Some(Value::Integer(value)) => Ok(value.to_string()),
                _ => bail!("{name}: `default` takes a {rust} literal, got `{text}`"),
            }
        })
        .transpose()?;
    Ok(ExportVar {
        symbol,
        rust: rust.to_string(),
        c: c.to_string(),
        gpl: gpl.is_some(),
        namespace,
        pin,
        default,
    })
}

/// The names of `root` and every native export of `files` that reads, derived in them and
/// the struct tags of the unit's bindgen types.
fn root_exports(
    unit: &Unit,
    texts: &std::collections::BTreeMap<&str, &str>,
    files: &[ExportFile],
    root: &Root,
) -> ExportRoot {
    let names = Names::of_root_with(&root.path, &[], |path| {
        texts.get(path).map(|text| (*text).to_string())
    });
    let mut known = names.clone();
    known.structs.extend(unit.bindgen.iter().cloned());
    let exports = files
        .iter()
        .flat_map(|file| &file.items)
        .filter_map(|item| match item {
            ExportItem::Native {
                declared: Parsed::Ok { value },
            } => Some(value),
            _ => None,
        })
        .map(|declared| RootExport {
            name: declared.name.clone(),
            export: unit::parsed(derive(declared, &known)),
        })
        .collect();
    ExportRoot {
        root: root.path.clone(),
        names,
        exports,
    }
}

/// The `lunar::export_headers!` invocations of each copied Rust file of `unit`, in file
/// order.
pub fn header_refs(unit: &Unit) -> HeaderRefs {
    let files = unit
        .rust()
        .map(|source| HeaderFile {
            path: source.path.clone(),
            lists: unit::parsed(header_lists(&source.text)),
        })
        .collect();
    HeaderRefs { files }
}

/// [`export_headers`] of `text`, each header with the line that names it.
fn header_lists(text: &str) -> Result<Vec<Vec<HeaderRef>>> {
    let lists = export_headers(text)?;
    let code = blank_comments(text);
    Ok(lists
        .into_iter()
        .map(|list| {
            list.into_iter()
                .map(|header| {
                    let quoted = format!("\"{header}\"");
                    let line = code
                        .lines()
                        .position(|line| line.contains(&quoted))
                        .map(|n| unit::line_number(n + 1));
                    HeaderRef { header, line }
                })
                .collect()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::ImportSignature;
    use crate::unit::Source;

    #[test]
    fn named_handlers_retain_prototype_and_documentation() {
        let inline = declarations(r#"#[lunar::export(gpl)] fn demo(n: i32) -> i32 { n }"#).unwrap();
        let named = declarations(
            r#"#[doc = "Public declaration docs."]
            /// More docs.
            #[lunar::export(gpl, symbol = demo)]
            fn on_demo(n: i32) -> i32 { n }
        fn unrelated() {}"#,
        )
        .unwrap();
        assert_eq!(inline, named);
    }

    /// The export that `source` declares, derived in the names of the Rust text `root`.
    fn derived_export(source: &str, root: &str) -> Result<Export> {
        let declared = declarations(source)?.pop().context("no native export")?;
        derive(&declared, &Names::of_text(root, &[]))
    }

    #[test]
    fn the_c_prototype_is_derived_from_the_rust_signature() {
        let e = derived_export(
            r#"#[lunar::export(gpl)] fn demo(p: &Task, n: i32) -> c_ulong { n as _ }"#,
            "use lunar::task::Task;\nuse lunar::ffi::c_ulong;\n",
        )
        .unwrap();
        assert_eq!(e.ret, "unsigned long");
        assert_eq!(e.params, ["struct task_struct *", "int"]);
        assert_eq!(e.rust_args, ["*mut lunar::bindings::task_struct", "i32"]);
        assert_eq!(e.rust_ret, "kernel::ffi::c_ulong");
        assert!(e.gpl);
        // An override names the C type; rustc then checks the adapter against it.
        let e = derived_export(
            r#"#[lunar::export(c_return = "u32", symbol = demo)]
                pub(crate) fn on_demo(#[c_type = "u32"] q: u32, #[c_type = "const cpumask_t*"] m: ConstRef<'_, b::cpumask>) -> u32 { q }"#,
            "",
        )
        .unwrap();
        assert_eq!(e.ret, "u32");
        assert_eq!(e.params, ["u32", "const cpumask_t *"]);
        assert_eq!(e.rust_args, ["u32", "*const lunar::bindings::cpumask"]);
        assert_eq!(e.signature.ret.c.as_deref(), Some("u32"));
        let e = derived_export("#[lunar::export(context = CMD)] fn demo() { }", "").unwrap();
        assert_eq!((e.ret.as_str(), e.params.len()), ("void", 0));
    }

    #[test]
    fn the_derivation_maps_scalars_adapters_pointers_and_feature_names() {
        let root = r#"
use lunar::export::{Object, OpaqueRef};
use lunar::bindings as b;
use lunar::bindings::task_struct;
use lunar::miscdevice::ForeignHandler as Handler;
mod ffi {
    pub(crate) struct provider_data;
    pub(crate) type demo_cb_t = Option<unsafe extern "C" fn(i32) -> i32>;
    pub(crate) type Cb = unsafe extern "C" fn();
    pub(crate) type TaskArg = Object<task_struct>;
    pub(crate) type FreedTask<'a> = lunar::export::OpaqueRef<'a, bindings::task_struct>;
    pub(crate) type StaticTask = &'static Task;
}
impl Other for Thing { type Ignored = u32; }
fn body() { struct Inner; }
"#;
        let names = Names::of_text(root, &["bindgen_type"]);
        for (rust, c) in [
            ("()", "void"),
            ("bool", "bool"),
            ("u8", "u8"),
            ("i16", "s16"),
            ("i32", "int"),
            ("u32", "unsigned int"),
            ("i64", "s64"),
            ("u64", "u64"),
            ("usize", "unsigned long"),
            ("isize", "long"),
            ("::lunar::ffi::c_ulong", "unsigned long"),
            ("&Task", "struct task_struct *"),
            ("&::lunar::task::Task", "struct task_struct *"),
            ("Option<&Task>", "struct task_struct *"),
            ("OpaqueRef<'_, bindings::rq>", "struct rq *"),
            (
                "lunar::export::ConstRef<'_, b::cpumask>",
                "const struct cpumask *",
            ),
            (
                "&Object<*mut bindings::task_struct>",
                "struct task_struct **",
            ),
            ("Option<&Object<b::cpumask>>", "struct cpumask *"),
            ("&lunar::export::Shared<bool>", "bool *"),
            ("OpaqueRef<'_, lunar::ffi::c_void>", "void *"),
            ("*mut c_void", "void *"),
            ("*const c_char", "const char *"),
            ("*mut *mut b::rq", "struct rq **"),
            ("b::cpumask", "struct cpumask"),
            ("*mut provider_data", "struct provider_data *"),
            (
                "*const crate::ffi::provider_data",
                "const struct provider_data *",
            ),
            ("OpaqueRef<'_, ffi::bindgen_type>", "struct bindgen_type *"),
            ("demo_cb_t", "demo_cb_t"),
            ("Cb", "Cb"),
            ("&ffi::TaskArg", "struct task_struct *"),
            ("crate::ffi::FreedTask<'_>", "struct task_struct *"),
            ("StaticTask", "struct task_struct *"),
        ] {
            let tokens = export_derive::canonical_rust(rust);
            assert_eq!(names.c_of(&tokens).unwrap(), c, "{rust}");
        }
        for rust in [
            "Option<Cb>",
            "Handler",
            "lunar::miscdevice::ForeignHandler",
            "Unknown",
            "Inner",
            "Ignored",
            "bindings::pid_t",
            "Task",
            "&u32",
            "(u32, u32)",
            "*const *mut b::rq",
            "Option<u32>",
        ] {
            let tokens = export_derive::canonical_rust(rust);
            assert!(names.c_of(&tokens).is_err(), "{rust}");
        }
        // Two meanings of one name need #[c_type].
        for root in [
            "struct X;\ntype X = u32;\n",
            "type X = Object<u8>;\nmod m { type X = OpaqueRef<'static, u8>; }\n",
            "use a::X;\nmod m { use lunar::task::Task as X; }\n",
        ] {
            assert!(Names::of_text(root, &[]).c_of("X").is_err(), "{root}");
        }
        // The C types map back to the Rust types of the ABI assertion.
        for (c, rust) in [
            ("struct task_struct *", "*mut lunar::bindings::task_struct"),
            ("struct provider_data *", "*mut crate::ffi::provider_data"),
            ("struct bindgen_type", "crate::ffi::bindgen_type"),
            (
                "struct other_kernel_type *",
                "*mut lunar::bindings::other_kernel_type",
            ),
            ("demo_cb_t", "crate::ffi::demo_cb_t"),
            ("const demo_cb_t *", "*const crate::ffi::demo_cb_t"),
            ("const char **", "*mut *const kernel::ffi::c_char"),
            ("cpumask_t", "lunar::bindings::cpumask"),
        ] {
            assert_eq!(names.rust_of(c).unwrap(), rust, "{c}");
        }
        for c in [
            "TaskArg",
            "StaticTask",
            "unknown_t",
            "const int",
            "struct a b",
        ] {
            assert!(names.rust_of(c).is_err(), "{c}");
        }
    }

    #[test]
    fn the_names_come_from_the_module_files_that_the_root_reaches() {
        let file = |path: &str, text: &str| Source {
            path: path.into(),
            text: text.into(),
        };
        let unit = Unit {
            files: vec![
                file(
                    "m/main.rs",
                    "mod ffi;\n#[path = \"../common/mod.rs\"]\nmod common;\nmod inline { mod nested; }\n",
                ),
                file("m/ffi/mod.rs", "mod deep;\npub(crate) struct in_ffi;\n"),
                file("m/ffi/deep.rs", "mod deeper;\n"),
                file(
                    "m/ffi/deep/deeper.rs",
                    "pub(crate) type in_deeper_t = u32;\n",
                ),
                file("m/inline/nested.rs", "struct in_inline;\n"),
                file("common/mod.rs", "pub(crate) mod ffi;\n"),
                file("common/ffi/mod.rs", "struct in_common;\n"),
                file("unreached/mod.rs", "struct in_unreached;\n"),
            ],
            roots: vec![Root {
                path: "m/main.rs".into(),
                glue: false,
            }],
            bindgen: Vec::new(),
        };
        let names = native_exports(&unit).roots.remove(0).names;
        for (rust, c) in [
            ("in_ffi", "struct in_ffi"),
            ("in_deeper_t", "in_deeper_t"),
            ("in_inline", "struct in_inline"),
            ("in_common", "struct in_common"),
        ] {
            assert_eq!(names.c_of(rust).unwrap(), c);
        }
        assert!(names.c_of("in_unreached").is_err());
    }

    #[test]
    fn markers_and_attributes_fail_like_the_macro() {
        for (source, error) in [
            (
                "/// Docs.\n#[lunar::export(c_header, gpl)] fn f() {}",
                "#[lunar::export]: a #[c_header] bridge takes no #[gpl]",
            ),
            (
                "#[lunar::export(c_header)] fn f(#[c_type = \"u32\"] a: u32) {}",
                "#[lunar::export]: a #[c_header] bridge takes no #[c_type]",
            ),
            ("#[lunar::export] #[cfg(x)] fn f() {}", UNSUPPORTED),
            (
                "#[lunar::export] fn f(#[c_return = \"u32\"] a: u32) {}",
                UNSUPPORTED_PARAM,
            ),
            (
                "#[lunar::export] unsafe fn f() {}",
                "native exports require a safe fn",
            ),
            (
                "#[lunar::export(id = g)] fn f() {}",
                "native exports take no `as` name",
            ),
        ] {
            let found = declarations(source).unwrap_err().to_string();
            assert!(found.contains(error), "{source}: {found}");
        }
        // The legacy bridge keeps its own grammar and declares no native export.
        assert!(
            declarations(
                "/// Docs.\n#[lunar::export(c_header, symbol = f, id = g)]\n#[expect(dead_code)] unsafe fn h(a: *const i32) -> i32 { 0 }"
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn export_headers_are_read_from_the_source() {
        assert_eq!(
            export_headers(
                "lunar::export_headers!(\n    // Why.\n    \"linux/sched.h\",\n    \"lunar/x/y.h\",\n);\n// lunar::export_headers!(\"z.h\");"
            )
            .unwrap(),
            [["linux/sched.h", "lunar/x/y.h"]]
        );
        for bad in [
            "lunar::export_headers!(\"../x.h\");",
            "lunar::export_headers!(\"a b.h\");",
            "lunar::export_headers!(x);",
            "lunar::export_headers!();",
        ] {
            assert!(export_headers(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ignores_comments_strings_and_legacy() {
        let source = r##"// #[lunar::export] fn x() {}
const S: &str = r#"#[lunar::export] fn x() {}"#;
#[lunar::export(c_header)] fn old(a: i32) -> i32 { a }"##;
        assert!(declarations(source).unwrap().is_empty());
    }

    #[test]
    fn exports_from_c_and_rust() {
        let rust = r#"#[lunar::export(c_header, symbol = public_add, id = bridge_add)] fn add(value: i32) -> i32 { value }"#;
        let found = items(rust);
        let [item] = &found[..] else {
            panic!("one item");
        };
        let ExportItem::Bridge {
            invalid,
            name,
            signature,
        } = item
        else {
            panic!("a bridge");
        };
        assert_eq!(*invalid, None);
        assert_eq!(
            *name,
            Parsed::Ok {
                value: BridgeName {
                    name: "public_add".into(),
                    alias: "bridge_add".into(),
                },
            }
        );
        assert_eq!(
            *signature,
            Some(Parsed::Ok {
                value: ImportSignature::new(&["i32".into()], "i32"),
            })
        );
    }

    fn source(path: &str, text: &str) -> Source {
        Source {
            path: path.into(),
            text: text.into(),
        }
    }

    fn root(path: &str) -> Root {
        Root {
            path: path.into(),
            glue: false,
        }
    }

    /// The declarations of the native export items of `file`.
    fn declared(file: &ExportFile) -> Vec<&Parsed<Declared>> {
        file.items
            .iter()
            .filter_map(|item| match item {
                ExportItem::Native { declared } => Some(declared),
                ExportItem::Bridge { .. } => None,
            })
            .collect()
    }

    #[test]
    fn exports_are_declared_per_file_and_derived_in_each_root() {
        let unit = Unit {
            files: vec![
                source(
                    "a/main.rs",
                    "mod ffi;\ninclude!(\"ffi_bindings.rs\");\n#[lunar::export] fn a_get(p: *mut own) -> u32 { 0 }\n",
                ),
                source("a/ffi.rs", "pub(crate) struct own;\n"),
                source(
                    "b.rs",
                    "#[lunar::export] fn b_get(p: *mut own) -> u32 { 0 }\n",
                ),
                source(
                    "bad.rs",
                    "#[lunar::export] unsafe fn bad() {}\n#[lunar::export] fn good() {}\n",
                ),
                source("x.c", "int x;\n"),
            ],
            roots: vec![root("a/main.rs"), root("b.rs")],
            bindgen: vec!["kernel_type".into()],
        };
        let exports = native_exports(&unit);
        let paths: Vec<&str> = exports.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a/main.rs", "a/ffi.rs", "b.rs", "bad.rs"]);
        let Parsed::Ok { value } = declared(&exports.files[0])[0] else {
            panic!("a_get reads");
        };
        assert_eq!(value.name, "a_get");
        assert!(exports.files[1].items.is_empty());
        // Each item reads on its own.
        let bad = declared(&exports.files[3]);
        assert_eq!(
            *bad[0],
            Parsed::Error {
                message: "native exports require a safe fn".to_string(),
            }
        );
        assert!(matches!(bad[1], Parsed::Ok { .. }));
        // A root reaches its modules, not a generated file that the unit does not hold; its
        // names leave out the bindgen types, which the derivation still knows.
        let [a, b] = &exports.roots[..] else {
            panic!("two roots");
        };
        assert!(a.names.structs.contains("own") && !a.names.structs.contains("kernel_type"));
        // Each root derives every native export that reads.
        let names: Vec<&str> = a.exports.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a_get", "b_get", "good"]);
        let Parsed::Ok { value: export } = &a.exports[0].export else {
            panic!("a_get derives in a/main.rs");
        };
        assert_eq!(export.params, ["struct own *"]);
        assert_eq!(export.rust_args, ["*mut crate::ffi::own"]);
        assert_eq!(
            b.exports[1].export,
            Parsed::Error {
                message: "b_get: parameter p: cannot derive the C type of * mut own; write #[c_type = \"..\"] (#[c_return] for the return type): unknown Rust type own".to_string(),
            }
        );
        let kernel = Unit {
            files: vec![source(
                "k.rs",
                "#[lunar::export] fn k(p: *mut kernel_type) -> u32 { 0 }\n",
            )],
            roots: vec![root("k.rs")],
            bindgen: vec!["kernel_type".into()],
        };
        let kernel = native_exports(&kernel);
        assert!(matches!(
            kernel.roots[0].exports[0].export,
            Parsed::Ok { .. }
        ));
    }

    #[test]
    fn header_refs_carry_the_line_that_names_each_header() {
        let unit = Unit {
            files: vec![
                source(
                    "main.rs",
                    "// \"linux/sched.h\"\nlunar::export_headers!(\n    \"linux/sched.h\",\n    \"lunar/x/y.h\",\n);\n",
                ),
                source("escaped.rs", "lunar::export_headers!(\"\\x72aw.h\");\n"),
                source("bad.rs", "lunar::export_headers!();\n"),
                source("none.rs", "fn f() {}\n"),
            ],
            ..Unit::default()
        };
        let refs = header_refs(&unit).files;
        let header = |header: &str, line: Option<u32>| HeaderRef {
            header: header.into(),
            line,
        };
        assert_eq!(
            refs[0].lists,
            Parsed::Ok {
                value: vec![vec![
                    header("linux/sched.h", Some(3)),
                    header("lunar/x/y.h", Some(4)),
                ]],
            }
        );
        assert_eq!(
            refs[1].lists,
            Parsed::Ok {
                value: vec![vec![header("raw.h", None)]],
            }
        );
        assert_eq!(
            refs[2].lists,
            Parsed::Error {
                message: "lunar::export_headers! lists no header".to_string(),
            }
        );
        assert_eq!(refs[3].lists, Parsed::Ok { value: Vec::new() });
    }

    #[test]
    fn export_var_entries_give_their_c_storage() {
        let found = vars(
            r#"use lunar::Param;
macro_rules! ignored { () => { lunar::export_var! { X: i32 { symbol: x, }, } }; }
lunar::export_var! {
    /// Whether ART runs a GC.
    IS_DOING_GC: i32 {
        symbol: is_doing_gc,
        gpl: true,
        crc_pin: "0x2182515b",
    },
    pub(crate) READY: bool {
        symbol: demo_ready,
        namespace: DEMO,
        default: true,
    },
    LIMIT: usize { symbol: demo_limit, default: 0x10_usize },
    BELOW: isize { symbol: demo_below, default: -2 },
}
"#,
        );
        let ok = |line, symbol: &str, rust: &str, c: &str| ExportVarSite {
            line,
            var: Parsed::Ok {
                value: ExportVar {
                    symbol: symbol.into(),
                    rust: rust.into(),
                    c: c.into(),
                    ..ExportVar::default()
                },
            },
        };
        let mut gc = ok(5, "is_doing_gc", "i32", "int");
        let mut ready = ok(10, "demo_ready", "bool", "bool");
        let mut limit = ok(15, "demo_limit", "usize", "ulong");
        let mut below = ok(16, "demo_below", "isize", "long");
        if let Parsed::Ok { value } = &mut gc.var {
            value.gpl = true;
            value.pin = "0x2182515b".into();
        }
        if let Parsed::Ok { value } = &mut ready.var {
            value.namespace = "DEMO".into();
            value.default = Some("true".into());
        }
        if let Parsed::Ok { value } = &mut limit.var {
            value.default = Some("16".into());
        }
        if let Parsed::Ok { value } = &mut below.var {
            value.default = Some("-2".into());
        }
        assert_eq!(found, [gc, ready, limit, below]);
    }

    #[test]
    fn export_var_entries_that_the_macro_rejects_are_errors() {
        let error = |source: &str| match vars(source).pop().map(|site| site.var) {
            Some(Parsed::Error { message }) => message,
            other => panic!("{source}: {other:?}"),
        };
        assert_eq!(
            error("lunar::export_var! { V: i32 { symbol: v, id: w, }, }"),
            "V: unknown lunar::export_var! key `id`; the keys are symbol, gpl, namespace, crc_pin and default"
        );
        assert_eq!(
            error("lunar::export_var! { V: i32 { symbol: v, gpl: false, }, }"),
            "V: `gpl` takes `true`; omit it for `false`"
        );
        assert_eq!(
            error("lunar::export_var! { V: u64 { symbol: v, }, }"),
            "V: lunar::export_var! takes bool, i32, u32, isize or usize"
        );
        assert_eq!(
            error("lunar::export_var! { V: i32 { gpl: true, }, }"),
            "V: a variable needs `symbol`, the C variable's name"
        );
        assert_eq!(
            error("lunar::export_var! { V: u32 { symbol: v, default: -1, }, }"),
            "V: `default` takes a u32 literal, got `-1`"
        );
        // Whatever may leave the entry out of the build: #[cfg] or #[cfg_attr] on the
        // macro or the entry, on an inline module that holds it, or on the file.
        for source in [
            "#[cfg(test)]\nlunar::export_var! { V: i32 { symbol: v, }, }",
            "#[cfg_attr(test, cfg(any()))]\nlunar::export_var! { V: i32 { symbol: v, }, }",
            "lunar::export_var! { #[cfg(test)] V: i32 { symbol: v, }, }",
            "lunar::export_var! { #[cfg_attr(test, cfg(any()))] V: i32 { symbol: v, }, }",
            "#[cfg(test)]\nmod m { lunar::export_var! { V: i32 { symbol: v, }, } }",
            "#[cfg(test)]\npub(crate) mod m { mod n { lunar::export_var! { V: i32 { symbol: v, }, } } }",
            "#[cfg_attr(test, path = \"x.rs\")]\npub mod m { lunar::export_var! { V: i32 { symbol: v, }, } }",
            "#![cfg(test)]\nlunar::export_var! { V: i32 { symbol: v, }, }",
            "mod m { #![cfg_attr(test, cfg(any()))] }\nlunar::export_var! { V: i32 { symbol: v, }, }",
        ] {
            assert_eq!(error(source), VAR_CFG, "{source}");
        }
        // A module without one, or one beside it, leaves the entry in.
        for source in [
            "#[cfg(test)]\nmod tests {}\nlunar::export_var! { V: i32 { symbol: v, }, }",
            "#[doc = \"m\"]\npub mod m { lunar::export_var! { V: i32 { symbol: v, }, } }",
        ] {
            assert!(
                matches!(
                    vars(source).as_slice(),
                    [ExportVarSite {
                        var: Parsed::Ok { .. },
                        ..
                    }]
                ),
                "{source}"
            );
        }
    }
}
