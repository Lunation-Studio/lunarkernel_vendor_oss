// SPDX-License-Identifier: GPL-2.0

//! `lunar::params!`: module parameters, one block per entry.

use crate::block::{
    self,
    brace,
    bracket,
    code,
    error,
    field,
    ident,
    once,
    paren,
    string,
    Item,
    Result, //
};
use proc_macro::{
    Delimiter,
    Ident,
    Span,
    TokenStream,
    TokenTree, //
};

const KEYS: &str = "name, default, perm, symbol, prefix and description";

/// The C spelling and operations of a scalar Rust type.
fn scalar(ty: &TokenStream) -> Option<(&'static str, &'static str)> {
    let mut tokens = ty.clone().into_iter();
    let (Some(TokenTree::Ident(ident)), None) = (tokens.next(), tokens.next()) else {
        return None;
    };
    Some(match ident.to_string().as_str() {
        "bool" => ("bool", "param_ops_bool"),
        "i32" => ("int", "param_ops_int"),
        "u32" => ("uint", "param_ops_uint"),
        "isize" => ("long", "param_ops_long"),
        "usize" => ("ulong", "param_ops_ulong"),
        _ => return None,
    })
}

/// The element type and length of an array type `[T; N]`.
fn array(ty: &TokenStream) -> Option<(TokenStream, TokenStream)> {
    let mut tokens = ty.clone().into_iter();
    let (Some(TokenTree::Group(group)), None) = (tokens.next(), tokens.next()) else {
        return None;
    };
    if group.delimiter() != Delimiter::Bracket {
        return None;
    }
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    let semi = inner
        .iter()
        .position(|token| matches!(token, TokenTree::Punct(punct) if punct.as_char() == ';'))?;
    Some((
        TokenStream::from_iter(inner[..semi].iter().cloned()),
        TokenStream::from_iter(inner[semi + 1..].iter().cloned()),
    ))
}

/// Whether the type is `&CStr` (a C `charp`).
fn is_charp(ty: &TokenStream) -> bool {
    let tokens: Vec<_> = ty.clone().into_iter().collect();
    matches!(tokens.first(), Some(TokenTree::Punct(punct)) if punct.as_char() == '&')
        && matches!(tokens.last(), Some(TokenTree::Ident(ident)) if ident.to_string() == "CStr")
}

/// An entry's attributes, and `cfg!(all(..))` of its `#[cfg(..)]` attributes (or `true`).
///
/// `#[cfg_attr(..)]` is refused: it can add a `cfg` that the `.modinfo` records would not follow.
fn split_cfg(attrs: &[TokenStream]) -> Result<(TokenStream, TokenStream)> {
    let mut cfgs = TokenStream::new();
    let mut kept = TokenStream::new();
    for attr in attrs {
        kept.extend(attr.clone());
        if let Some(TokenTree::Group(group)) = attr.clone().into_iter().nth(1) {
            let mut tokens = group.stream().into_iter();
            let first = tokens.next();
            if let Some(TokenTree::Ident(name)) = &first {
                if name.to_string() == "cfg_attr" {
                    return error(
                        name.span(),
                        "a parameter takes `#[cfg(..)]`, not `#[cfg_attr(..)]`",
                    );
                }
            }
            if let (Some(TokenTree::Ident(name)), Some(TokenTree::Group(args)), None) =
                (first, tokens.next(), tokens.next())
            {
                if name.to_string() == "cfg" && args.delimiter() == Delimiter::Parenthesis {
                    cfgs.extend(args.stream());
                    cfgs.extend(code(","));
                }
            }
        }
    }
    let enabled = if cfgs.is_empty() {
        code("true")
    } else {
        let mut all = code("all");
        all.extend([paren(cfgs)]);
        let mut enabled = code("cfg!");
        enabled.extend([paren(all)]);
        enabled
    };
    Ok((enabled, kept))
}

/// One parameter, normalised for `__params!`.
fn entry(
    item: &Item,
    symbol_prefix: Option<&str>,
    records: &mut TokenStream,
) -> Result<TokenStream> {
    let id = item.name.clone();
    let Some(ty) = item.ty() else {
        return error(
            item.span(),
            format!("parameter `{id}` needs a type: `{id}: u32 {{ .. }}`"),
        );
    };
    let (enabled, attrs) = split_cfg(&item.attrs)?;
    let (mut name, mut default, mut perm, mut symbol, mut prefix, mut description) =
        (None, None, None, None, None, None);
    for key in item.block()? {
        key.plain()?;
        match key.key().as_str() {
            "name" => once(&mut name, &key, key.ident()?)?,
            "default" => once(&mut default, &key, key.value()?)?,
            "perm" => once(&mut perm, &key, block::perm(&key)?)?,
            "symbol" => {
                let text = match key.token()? {
                    TokenTree::Ident(value) if value.to_string() == "true" => None,
                    TokenTree::Literal(_) => Some(key.string()?.1),
                    other => {
                        return error(other.span(), "`symbol` takes `true` or a string literal")
                    }
                };
                once(&mut symbol, &key, text)?
            }
            "prefix" => once(&mut prefix, &key, key.ident()?)?,
            "description" => once(&mut description, &key, key.string()?.0)?,
            _ => return Err(block::unknown(&key, "parameter", KEYS)),
        }
    }
    let name = name.unwrap_or_else(|| Ident::new(&id.to_string().to_lowercase(), id.span()));
    let symbol = symbol.map(|text| {
        let base = text.unwrap_or_else(|| name.to_string());
        format!("{}{base}", symbol_prefix.unwrap_or(""))
    });

    let record = |records: &mut TokenStream, text: TokenStream| {
        let mut pair = enabled.clone();
        pair.extend(code(","));
        pair.extend(text);
        records.extend([paren(pair)]);
        records.extend(code(","));
    };
    let parm = |records: &mut TokenStream| {
        if let Some(description) = &description {
            let mut text = code("concat!");
            let mut args = TokenStream::from_iter([string(&format!("parm={name}:"))]);
            args.extend(code(","));
            args.extend([TokenTree::Literal(description.clone())]);
            text.extend([paren(args)]);
            record(records, text);
        }
    };

    let mut fields = TokenStream::new();
    field(&mut fields, "attrs", bracket(attrs));
    field(&mut fields, "vis", bracket(item.vis.clone()));
    field(&mut fields, "id", TokenTree::Ident(id));
    field(&mut fields, "name", TokenTree::Ident(name.clone()));
    field(
        &mut fields,
        "perm",
        perm.unwrap_or_else(block::default_perm),
    );

    let kind = if let Some((elem, len)) = array(&ty) {
        let Some((kind, ops)) = scalar(&elem) else {
            return error(
                item.span(),
                "an array parameter's element is bool, i32, u32, isize or usize",
            );
        };
        if symbol.is_some() || prefix.is_some() {
            return error(
                item.span(),
                "`symbol` and `prefix` are only for bool, i32, u32, isize and usize parameters",
            );
        }
        let mut tokens = len.clone().into_iter();
        // A plain decimal: the length is both the array's usize and the descriptor's u32.
        let (Some(TokenTree::Literal(literal)), None) = (tokens.next(), tokens.next()) else {
            return error(
                item.span(),
                "an array parameter's length is an integer literal: `[u32; 4]`",
            );
        };
        let digits = literal.to_string();
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits == "0" {
            return error(
                literal.span(),
                "an array parameter's length is a plain decimal above 0, without a suffix: `[u32; 4]`",
            );
        }
        record(
            records,
            TokenStream::from_iter([string(&format!("parmtype={name}:array of {kind}"))]),
        );
        parm(records);
        let zero = if kind == "bool" { "false" } else { "0" };
        let mut zeros = code(zero);
        zeros.extend(code(";"));
        zeros.extend(len.clone());
        field(&mut fields, "ty", paren(elem));
        field(&mut fields, "len", paren(len));
        field(&mut fields, "ops", ident(ops));
        field(
            &mut fields,
            "default",
            paren(default.unwrap_or_else(|| TokenStream::from_iter([bracket(zeros)]))),
        );
        "array"
    } else if let Some((kind, ops)) = scalar(&ty) {
        let zero = if kind == "bool" { "false" } else { "0" };
        record(
            records,
            TokenStream::from_iter([string(&format!("parmtype={name}:{kind}"))]),
        );
        parm(records);
        field(&mut fields, "ty", paren(ty));
        field(&mut fields, "ops", ident(ops));
        field(&mut fields, "kind", string(kind));
        field(
            &mut fields,
            "default",
            paren(default.unwrap_or_else(|| code(zero))),
        );
        field(
            &mut fields,
            "symbol",
            bracket(TokenStream::from_iter(symbol.as_deref().map(string))),
        );
        field(
            &mut fields,
            "prefix",
            bracket(TokenStream::from_iter(prefix.map(TokenTree::Ident))),
        );
        "scalar"
    } else if symbol.is_some() || prefix.is_some() {
        return error(
            item.span(),
            "`symbol` and `prefix` are only for bool, i32, u32, isize and usize parameters",
        );
    } else if is_charp(&ty) {
        record(
            records,
            TokenStream::from_iter([string(&format!("parmtype={name}:charp"))]),
        );
        parm(records);
        field(&mut fields, "ty", paren(ty));
        field(
            &mut fields,
            "default",
            paren(default.unwrap_or_else(|| code("c\"\""))),
        );
        "charp"
    } else {
        if default.is_some() {
            return error(item.span(), "a callback parameter has no `default`");
        }
        if !item.vis.is_empty() {
            return error(item.span(), "a callback parameter has no visibility");
        }
        parm(records);
        field(&mut fields, "handler", paren(ty));
        "callback"
    };
    let mut out = code(kind);
    out.extend([brace(fields)]);
    out.extend(code(","));
    Ok(out)
}

fn expand(input: TokenStream) -> Result<TokenStream> {
    let items = block::parse(input)?;
    let mut symbol_prefix = None;
    for item in &items {
        if item.body.is_none() && item.key() == "symbol_prefix" {
            item.plain()?;
            let text = item.string()?.1;
            once(&mut symbol_prefix, item, text)?;
        } else if item.body.is_none() {
            return error(
                item.span(),
                format!(
                    "expected a parameter `NAME: TYPE {{ .. }}` or `symbol_prefix: \"..\"`, found `{}`",
                    item.name
                ),
            );
        }
    }
    let mut entries = TokenStream::new();
    let mut records = TokenStream::new();
    let mut count = 0;
    for item in items.iter().filter(|item| item.body.is_some()) {
        entries.extend(entry(item, symbol_prefix.as_deref(), &mut records)?);
        count += 1;
    }
    if count == 0 {
        return error(Span::call_site(), "params! declares no parameter");
    }
    let mut body = TokenStream::new();
    field(&mut body, "records", bracket(records));
    field(&mut body, "items", bracket(entries));
    let mut out = code("::lunar::__params!");
    out.extend([brace(body)]);
    Ok(out)
}

/// See `lunar::params!`.
pub(crate) fn params(input: TokenStream) -> TokenStream {
    expand(input).unwrap_or_else(block::Error::into_tokens)
}
