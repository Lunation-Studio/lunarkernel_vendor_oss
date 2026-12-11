// SPDX-License-Identifier: GPL-2.0

//! The block forms of `lunar::trace_system!` and `lunar::export_var!`.

use crate::block::{
    self,
    code,
    error,
    once,
    Item,
    Result, //
};
use proc_macro::{
    Delimiter,
    Literal,
    Span,
    TokenStream,
    TokenTree, //
};

fn trace_system(input: TokenStream) -> Result<TokenStream> {
    let mut name = None;
    let mut headers = None;
    for item in block::parse(input)? {
        item.plain()?;
        match item.key().as_str() {
            "name" => {
                let ident = item.ident()?;
                once(&mut name, &item, ident)?;
            }
            "headers" => {
                let value = item.token()?;
                let TokenTree::Group(group) = &value else {
                    return error(
                        value.span(),
                        "`headers` takes a list: [\"linux/sched.h\", ..]",
                    );
                };
                if group.delimiter() != Delimiter::Bracket {
                    return error(
                        group.span(),
                        "`headers` takes a list: [\"linux/sched.h\", ..]",
                    );
                }
                let mut tokens = group.stream().into_iter().peekable();
                while let Some(token) = tokens.next() {
                    match &token {
                        TokenTree::Literal(literal) if block::plain_string(literal).is_some() => (),
                        other => return error(other.span(), "a header is a string literal"),
                    }
                    match tokens.next() {
                        None => (),
                        Some(TokenTree::Punct(punct)) if punct.as_char() == ',' => (),
                        Some(other) => return error(other.span(), "expected `,` between headers"),
                    }
                }
                once(&mut headers, &item, ())?;
            }
            _ => return Err(block::unknown(&item, "trace_system!", "name and headers")),
        }
    }
    let Some(name) = name else {
        return error(Span::call_site(), "trace_system! needs `name`");
    };
    let mut literal = Literal::string(&name.to_string());
    literal.set_span(name.span());
    let mut out = code("#[doc(hidden)] const __LUNAR_TRACE_SYSTEM: &str =");
    out.extend([TokenTree::Literal(literal), block::punct(';')]);
    Ok(out)
}

/// See `lunar::trace_system`.
pub(crate) fn trace_system_macro(input: TokenStream) -> TokenStream {
    trace_system(input).unwrap_or_else(block::Error::into_tokens)
}

/// The keys of a `lunar::export_var!` entry.
const VAR_KEYS: &str = "symbol, gpl, namespace, crc_pin and default";

/// Whether `ty` is one of the scalar types whose C storage the build generates.
fn var_type(ty: &TokenStream) -> bool {
    let mut tokens = ty.clone().into_iter();
    matches!(
        (tokens.next(), tokens.next()),
        (Some(TokenTree::Ident(ident)), None)
            if matches!(ident.to_string().as_str(), "bool" | "i32" | "u32" | "isize" | "usize")
    )
}

/// Checks that `value` is a literal the build can write as the C initializer: a literal, a
/// negative literal, `true` or `false`.
fn var_default(item: &Item) -> Result<TokenStream> {
    let value = item.value()?;
    let tokens: Vec<TokenTree> = value.clone().into_iter().collect();
    match tokens.as_slice() {
        [TokenTree::Literal(_)] => Ok(value),
        [TokenTree::Punct(minus), TokenTree::Literal(_)] if minus.as_char() == '-' => Ok(value),
        [TokenTree::Ident(ident)] if matches!(ident.to_string().as_str(), "true" | "false") => {
            Ok(value)
        }
        _ => error(
            tokens[0].span(),
            "`default` takes a literal: an integer, a negative integer, `true` or `false`",
        ),
    }
}

fn export_var(input: TokenStream) -> Result<TokenStream> {
    let mut out = TokenStream::new();
    for item in block::parse(input)? {
        let Some(ty) = item.ty() else {
            return error(
                item.span(),
                "a variable is `NAME: Type { symbol: c_name, }`",
            );
        };
        if !var_type(&ty) {
            return error(
                item.span(),
                "export_var! takes bool, i32, u32, isize or usize",
            );
        }
        let (mut symbol, mut gpl, mut namespace, mut pin, mut default) =
            (None, None, None, None, None);
        for key in item.block()? {
            key.plain()?;
            match key.key().as_str() {
                "symbol" => once(&mut symbol, &key, key.ident()?)?,
                "gpl" => {
                    let token = key.token()?;
                    if !matches!(&token, TokenTree::Ident(ident) if ident.to_string() == "true") {
                        return error(token.span(), "`gpl` takes `true`; omit it for `false`");
                    }
                    once(&mut gpl, &key, ())?;
                }
                "namespace" => once(&mut namespace, &key, key.ident()?)?,
                "crc_pin" => {
                    let (literal, text) = key.string()?;
                    let crc = text.strip_prefix("0x").is_some_and(|digits| {
                        digits.len() == 8
                            && digits
                                .bytes()
                                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    });
                    if !crc {
                        return error(
                            literal.span(),
                            "`crc_pin` takes \"0x\" and eight lowercase hex digits",
                        );
                    }
                    once(&mut pin, &key, ())?;
                }
                "default" => {
                    let value = var_default(&key)?;
                    once(&mut default, &key, value)?;
                }
                _ => return Err(block::unknown(&key, "export_var!", VAR_KEYS)),
            }
        }
        let Some(symbol) = symbol else {
            return error(
                item.span(),
                "a variable needs `symbol`, the C variable's name",
            );
        };
        let mut decl = TokenStream::new();
        for attr in &item.attrs {
            decl.extend(attr.clone());
        }
        decl.extend(item.vis.clone());
        decl.extend([TokenTree::Ident(item.name.clone()), block::punct(':')]);
        decl.extend(ty.clone());
        decl.extend([block::punct('='), TokenTree::Ident(symbol)]);
        decl.extend([block::punct(';')]);
        out.extend(code("::lunar::__export_var!"));
        out.extend([block::brace(decl)]);
        // The build writes the default into the C initializer; rustc checks its type here.
        if let Some(default) = default {
            out.extend(code("const _:"));
            out.extend(ty);
            out.extend([block::punct('=')]);
            out.extend(default);
            out.extend([block::punct(';')]);
        }
    }
    Ok(out)
}

/// See `lunar::export_var`.
pub(crate) fn export_var_macro(input: TokenStream) -> TokenStream {
    export_var(input).unwrap_or_else(block::Error::into_tokens)
}
