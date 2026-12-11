// SPDX-License-Identifier: GPL-2.0

//! Source shapes shared by the vendor crate's declaration macros, as lunar reads them for the
//! object glue and the ABI surface.

use crate::blocks::{
    rust_items,
    skip_group, //
};
use crate::literal;

type Tokens = [(String, usize)];

#[derive(Clone, Copy)]
pub struct Item<'a> {
    pub name: &'a str,
    pub line: usize,
    pub conditional: bool,
    pub value: Option<&'a Tokens>,
    pub body: Option<&'a Tokens>,
}

impl<'a> Item<'a> {
    pub fn parse(mut item: &'a Tokens) -> Option<Self> {
        let mut conditional = false;
        while let [hash, open, ..] = item {
            if hash.0 != "#" || open.0 != "[" {
                break;
            }
            conditional |= item.get(2).is_some_and(|token| token.0 == "cfg");
            item = &item[skip_group(item, 1)..];
        }
        if item.first().is_some_and(|token| token.0 == "pub") {
            let end = if item.get(1).is_some_and(|token| token.0 == "(") {
                skip_group(item, 1)
            } else {
                1
            };
            item = &item[end..];
        }
        let ((name, line), mut rest) = identifier(item)?;
        let colon = rest.first().is_some_and(|token| token.0 == ":");
        if colon {
            rest = &rest[1..];
        }
        let mut body = None;
        let mut end = 0;
        while let Some((token, _)) = rest.get(end) {
            if matches!(token.as_str(), "(" | "[" | "{") {
                let close = skip_group(rest, end);
                if token == "{" && close == rest.len() && rest[close - 1].0 == "}" {
                    body = Some(&rest[end + 1..close - 1]);
                    rest = &rest[..end];
                    break;
                }
                end = close;
            } else {
                end += 1;
            }
        }
        if !colon && !rest.is_empty() || colon && rest.is_empty() && body.is_none() {
            return None;
        }
        let value = (colon && (!rest.is_empty() || body.is_none())).then_some(rest);
        Some(Self {
            name,
            line,
            conditional,
            value,
            body,
        })
    }
}

pub fn items(body: &Tokens) -> impl Iterator<Item = Item<'_>> {
    rust_items(body).filter_map(Item::parse)
}

pub fn field<'a>(body: &'a Tokens, key: &str) -> Option<&'a Tokens> {
    rust_items(body).find_map(|item| match item {
        [(name, _), (colon, _), value @ ..] if name == key && colon == ":" => Some(value),
        _ => None,
    })
}

pub fn text(tokens: &Tokens) -> String {
    tokens.iter().map(|(token, _)| token.as_str()).collect()
}

fn is_ident(word: &str) -> bool {
    word.starts_with(|ch: char| ch == '_' || ch.is_alphabetic())
        && word.chars().all(|ch| ch == '_' || ch.is_alphanumeric())
}

fn identifier(tokens: &Tokens) -> Option<((&str, usize), &Tokens)> {
    let (name, rest) = match tokens {
        [(raw, _), (hash, _), name, rest @ ..] if raw == "r" && hash == "#" => (name, rest),
        _ => tokens.split_first()?,
    };
    is_ident(&name.0).then_some(((name.0.as_str(), name.1), rest))
}

pub fn string(value: &Tokens) -> Option<String> {
    let [(token, _)] = value else {
        return None;
    };
    literal::rust_string(token.strip_prefix('c').unwrap_or(token))
}

pub fn name(value: &Tokens) -> Option<String> {
    if let Some(((name, _), [])) = identifier(value) {
        return Some(name.to_string());
    }
    string(value)
}
