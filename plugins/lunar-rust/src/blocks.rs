// SPDX-License-Identifier: GPL-2.0

//! Source shapes of the lunar declaration blocks (`name { key: value, }`), as the order check
//! reads the lunar macros that it ranks by their contents.

use crate::lexer::Token;

type Tokens = [Token];

/// The declaration blocks of the lunar crate, read by their names.
pub const BLOCKS: &[&str] = &[
    "sysfs",
    "sysctl",
    "proc",
    "debugfs",
    "cgroup",
    "miscdevice",
    "netlink",
    "cpuhp",
    "elevator_attrs",
    "chrdev_ops",
    "of_device_table",
    "i2c_device_table",
    "input_handler",
    "ioctl_registrations",
    "indirect_call",
    "impl_has_hr_timer",
    "per_cpu",
    "static_key",
];

/// One item of a block: `name: value`, `name { body }` or `name: value { body }`.
#[derive(Clone, Copy)]
pub struct Item<'a> {
    pub name: &'a str,
    pub value: Option<&'a Tokens>,
    pub body: Option<&'a Tokens>,
}

impl<'a> Item<'a> {
    pub fn parse(mut item: &'a Tokens) -> Option<Self> {
        while let [hash, open, ..] = item {
            if hash.0 != "#" || open.0 != "[" {
                break;
            }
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
        let (name, mut rest) = identifier(item)?;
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
        Some(Self { name, value, body })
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

fn is_ident(word: &str) -> bool {
    word.starts_with(|ch: char| ch == '_' || ch.is_alphabetic())
        && word.chars().all(|ch| ch == '_' || ch.is_alphanumeric())
}

fn identifier(tokens: &Tokens) -> Option<(&str, &Tokens)> {
    let (name, rest) = match tokens {
        [(raw, _), (hash, _), name, rest @ ..] if raw == "r" && hash == "#" => (name, rest),
        _ => tokens.split_first()?,
    };
    is_ident(&name.0).then_some((name.0.as_str(), rest))
}

pub fn string(value: &Tokens) -> Option<String> {
    let [(token, _)] = value else {
        return None;
    };
    rust_string(token.strip_prefix('c').unwrap_or(token))
}

/// The index after the group that opens at `open`, or the end of the tokens.
pub fn skip_group(t: &Tokens, open: usize) -> usize {
    let mut depth = 0usize;
    let mut i = open;
    while i < t.len() {
        match t[i].0.as_str() {
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    t.len()
}

/// The comma-separated parts of `tokens` outside brackets; `<` and `>` nest, except in `->`
/// and `=>`.
pub fn rust_items(mut tokens: &Tokens) -> impl Iterator<Item = &Tokens> {
    std::iter::from_fn(move || {
        let mut end = 0;
        let mut angles = 0usize;
        let mut previous = "";
        while let Some((word, _)) = tokens.get(end) {
            match word.as_str() {
                "," if angles == 0 => break,
                "(" | "[" | "{" => {
                    end = skip_group(tokens, end);
                    previous = "";
                    continue;
                }
                "<" => angles += 1,
                ">" if previous != "-" && previous != "=" => angles = angles.saturating_sub(1),
                _ => {}
            }
            previous = word;
            end += 1;
        }
        let part = &tokens[..end];
        tokens = tokens.get(end + 1..).unwrap_or_default();
        (!part.is_empty()).then_some(part)
    })
}

/// A cooked or raw Rust string literal.
pub fn rust_string(text: &str) -> Option<String> {
    if let Some(raw) = text.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let opener = &raw[..hashes];
        let body = raw[hashes..].strip_prefix('"')?;
        let close = body
            .match_indices('"')
            .find(|(at, _)| body[*at + 1..].starts_with(opener))?
            .0;
        return (close + 1 + hashes == body.len()).then(|| body[..close].to_string());
    }
    let mut bytes = Vec::new();
    if !quoted(text, &mut bytes)?.is_empty() {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// One cooked Rust string literal at the start of `text`, decoded into `out`; the rest of
/// `text`.
fn quoted<'a>(text: &'a str, out: &mut Vec<u8>) -> Option<&'a str> {
    let mut rest = text.strip_prefix('"')?;
    loop {
        let end = rest.find(['"', '\\'])?;
        out.extend_from_slice(&rest.as_bytes()[..end]);
        if rest.as_bytes()[end] == b'"' {
            return Some(&rest[end + 1..]);
        }
        let escaped = &rest[end + 1..];
        let escape = *escaped.as_bytes().first()?;
        rest = escaped.get(1..)?;
        let byte = match escape {
            b'\\' | b'\'' | b'"' => escape,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'0' => 0,
            b'x' => {
                let len = rest
                    .bytes()
                    .take(2)
                    .take_while(|byte| byte.is_ascii_hexdigit())
                    .count();
                let value = u8::from_str_radix(&rest[..len], 16).ok()?;
                if len != 2 || !value.is_ascii() {
                    return None;
                }
                rest = &rest[len..];
                value
            }
            b'u' => {
                let (digits, tail) = rest.strip_prefix('{')?.split_once('}')?;
                let ch = char::from_u32(u32::from_str_radix(&digits.replace('_', ""), 16).ok()?)?;
                out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                rest = tail;
                continue;
            }
            b'\n' | b'\r' => {
                if escape == b'\r' {
                    rest = rest.strip_prefix('\n')?;
                }
                rest = rest.trim_start_matches([' ', '\t', '\n', '\r']);
                continue;
            }
            _ => return None,
        };
        out.push(byte);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_strings_decode_escapes() {
        assert_eq!(
            rust_string(r#""Lu\x6ear\u{1f319}""#).as_deref(),
            Some("Lunar🌙")
        );
        assert_eq!(
            rust_string(r##"r#""a; b"\n"#"##).as_deref(),
            Some(r#""a; b"\n"#)
        );
        assert_eq!(rust_string(r#""one" "two""#), None);
    }
}
