// SPDX-License-Identifier: GPL-2.0

//! `lunar::module!`: the module declaration, with the project's defaults filled in.

use crate::block::{
    self,
    brace,
    code,
    error,
    once,
    Result, //
};
use proc_macro::{
    Delimiter,
    Literal,
    Span,
    TokenStream,
    TokenTree, //
};

const KEYS: &str = "type, name, authors, description, license, log_prefix, init, \
                    restricted_hooks, restricted_failure, alias, firmware, permanent and modinfo";

/// The order in which `__module!` takes the keys.
const ORDER: [&str; 12] = [
    "type",
    "name",
    "authors",
    "description",
    "license",
    "init",
    "restricted_hooks",
    "restricted_failure",
    "alias",
    "firmware",
    "permanent",
    "modinfo",
];

/// `[on_fork => &FORKS, ..]`: each handler of a `#[lunar::hook]` becomes its `Hook` marker.
fn restricted_hooks(item: &block::Item, value: TokenStream) -> Result<TokenStream> {
    let message =
        "`restricted_hooks` takes `[handler => &DATA, ..]`, naming #[lunar::hook] functions";
    let mut tokens = value.into_iter();
    let group = match (tokens.next(), tokens.next()) {
        (Some(TokenTree::Group(group)), None) if group.delimiter() == Delimiter::Bracket => group,
        _ => return error(item.span(), message),
    };
    let mut out = TokenStream::new();
    let mut input = group.stream().into_iter().peekable();
    while input.peek().is_some() {
        let mut path = Vec::new();
        loop {
            match input.next() {
                Some(TokenTree::Punct(punct)) if punct.as_char() == '=' => {
                    if !matches!(input.next(), Some(TokenTree::Punct(next)) if next.as_char() == '>')
                    {
                        return error(punct.span(), message);
                    }
                    break;
                }
                Some(token) => path.push(token),
                None => return error(group.span(), message),
            }
        }
        if path.is_empty() {
            return error(group.span(), message);
        }
        out.extend(path);
        out.extend(code("::Hook =>"));
        while let Some(token) = input.next() {
            let comma = matches!(&token, TokenTree::Punct(punct) if punct.as_char() == ',');
            out.extend([token]);
            if comma {
                break;
            }
        }
    }
    Ok(TokenStream::from_iter([block::bracket(out)]))
}

fn expand(input: TokenStream) -> Result<TokenStream> {
    let mut values: Vec<Option<TokenStream>> = vec![None; ORDER.len()];
    let mut log_prefix = None;
    for item in block::parse(input)? {
        item.plain()?;
        let key = item.key();
        if key == "log_prefix" {
            let prefix = match item.token()? {
                TokenTree::Ident(ident) if ident.to_string() == "none" => code("::core::option::Option::None"),
                TokenTree::Literal(_) => {
                    let (literal, text) = item.string()?;
                    if text.is_empty() {
                        return error(literal.span(), "an empty log prefix is `log_prefix: none`");
                    }
                    let mut prefix: Literal = format!("c{literal}").parse().unwrap();
                    prefix.set_span(literal.span());
                    let mut some = code("::core::option::Option::Some");
                    some.extend([block::paren(TokenTree::Literal(prefix).into())]);
                    some
                }
                other => {
                    return error(
                        other.span(),
                        "`log_prefix` takes `none` or a string literal; leave it out for the module name",
                    )
                }
            };
            once(&mut log_prefix, &item, prefix)?;
            continue;
        }
        let Some(index) = ORDER.iter().position(|name| *name == key) else {
            return Err(block::unknown(&item, "module!", KEYS));
        };
        let mut value = item.value()?;
        if key == "restricted_hooks" {
            value = restricted_hooks(&item, value)?;
        }
        once(&mut values[index], &item, value)?;
    }
    let has = |key: &str| values[ORDER.iter().position(|name| *name == key).unwrap()].is_some();
    for key in ["name", "description"] {
        if !has(key) {
            return error(Span::call_site(), format!("module! needs `{key}`"));
        }
    }
    if has("type") == has("init") {
        return error(Span::call_site(), "module! needs either `type` or `init`");
    }
    if has("restricted_hooks") != has("restricted_failure") {
        return error(
            Span::call_site(),
            "`restricted_hooks` and `restricted_failure: disable` go together",
        );
    }
    let defaults = [
        ("authors", "[\"LunarKernel Developers\"]"),
        ("license", "\"GPL\""),
    ];
    for (key, value) in defaults {
        let index = ORDER.iter().position(|name| *name == key).unwrap();
        if values[index].is_none() {
            values[index] = Some(code(value));
        }
    }

    let mut fields = TokenStream::new();
    for (key, value) in ORDER.iter().zip(values) {
        if let Some(value) = value {
            fields.extend([block::ident(key), block::punct(':')]);
            fields.extend(value);
            fields.extend([block::punct(',')]);
        }
    }
    let mut out = code("::lunar::__module!");
    out.extend([brace(fields)]);
    out.extend(code(
        "#[doc(hidden)] const __PR_PREFIX: ::core::option::Option<&'static ::core::ffi::CStr> =",
    ));
    out.extend(log_prefix.unwrap_or_else(|| code("::lunar::log::__module_prefix(__LOG_PREFIX)")));
    out.extend(code(";"));
    Ok(out)
}

/// See `lunar::module!`.
pub(crate) fn module(input: TokenStream) -> TokenStream {
    expand(input).unwrap_or_else(block::Error::into_tokens)
}
