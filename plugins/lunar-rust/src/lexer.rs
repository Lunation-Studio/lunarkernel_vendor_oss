// SPDX-License-Identifier: GPL-2.0

//! The Rust lexer that the source checks share: identifiers, punctuation and opaque literals,
//! with comments discarded, each with its line.

use crate::error::{
    Context,
    Result, //
};

/// A source token and its line.
pub type Token = (String, usize);

/// Tokenize identifiers, punctuation and opaque literals, discarding comments.
/// Keeping punctuation makes attributes independent of whitespace and comments.
pub fn tokens(source: &str) -> Vec<Token> {
    token_spans(source)
        .into_iter()
        .map(|(span, line)| (source[span].to_string(), line))
        .collect()
}

/// [`tokens`] as byte ranges of `source`, each with its line.
pub fn token_spans(source: &str) -> Vec<(std::ops::Range<usize>, usize)> {
    let b = source.as_bytes();
    let mut result = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < b.len() {
        if b[i] == b'\n' {
            line += 1;
            i += 1;
        } else if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i..].starts_with(b"/*") {
            let mut depth = 1;
            i += 2;
            while i < b.len() && depth != 0 {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    line += usize::from(b[i] == b'\n');
                    i += 1;
                }
            }
        } else {
            let literal_start = i;
            let literal_line = line;
            // Raw strings (r, br and cr), including arbitrary hash delimiters.
            let raw = if b[i] == b'r' {
                Some(i + 1)
            } else if matches!(b[i], b'b' | b'c') && b.get(i + 1) == Some(&b'r') {
                Some(i + 2)
            } else {
                None
            };
            if let Some(start) = raw {
                let mut quote = start;
                while b.get(quote) == Some(&b'#') {
                    quote += 1;
                }
                if b.get(quote) == Some(&b'"') {
                    let hashes = quote - start;
                    i = quote + 1;
                    while i < b.len() {
                        if b[i] == b'"'
                            && b.get(i + 1..i + 1 + hashes)
                                .is_some_and(|tail| tail.iter().all(|c| *c == b'#'))
                        {
                            i += hashes + 1;
                            break;
                        }
                        line += usize::from(b[i] == b'\n');
                        i += 1;
                    }
                    result.push((literal_start..i, literal_line));
                    continue;
                }
            }
            let quote = if matches!(b[i], b'b' | b'c') && matches!(b.get(i + 1), Some(b'"' | b'\''))
            {
                i + 1
            } else {
                i
            };
            let character = b[quote] == b'\''
                && (b.get(quote + 1) == Some(&b'\\')
                    || source[quote + 1..]
                        .chars()
                        .next()
                        .is_some_and(|c| b.get(quote + 1 + c.len_utf8()) == Some(&b'\'')));
            if b[quote] == b'"' || character {
                let delimiter = b[quote];
                i = quote + 1;
                while i < b.len() {
                    line += usize::from(b[i] == b'\n');
                    if b[i] == b'\\' {
                        line += usize::from(b.get(i + 1) == Some(&b'\n'));
                        i = (i + 2).min(b.len());
                    } else if b[i] == delimiter {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                result.push((literal_start..i, literal_line));
            } else if b[i].is_ascii_alphabetic() || b[i] == b'_' || b[i] >= 128 {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] >= 128) {
                    i += 1;
                }
                result.push((start..i, line));
            } else {
                if !b[i].is_ascii_whitespace() {
                    result.push((i..i + 1, line));
                }
                i += 1;
            }
        }
    }
    result
}

/// The text of a Rust string literal (cooked or raw) that names a source path.
pub fn path_literal(literal: &str) -> Result<String> {
    // Rust normalizes CRLF before interpreting both raw and cooked literals.
    let normalized = literal.replace("\r\n", "\n");
    let literal = normalized.as_str();
    if let Some((raw, quote)) = literal
        .strip_prefix('r')
        .and_then(|raw| Some((raw, raw.find('"')?)))
    {
        let hashes = &raw[..quote];
        let path = raw[quote + 1..]
            .strip_suffix(&format!("\"{hashes}"))
            .filter(|_| hashes.bytes().all(|b| b == b'#'));
        if let Some(path) = path {
            return Ok(path.to_string());
        }
    }
    let text = literal
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .context("source path must use a Rust string literal")?;
    let mut path = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            path.push(c);
            continue;
        }
        let escaped = match chars.next().context("incomplete source path escape")? {
            '\\' => '\\',
            '"' => '"',
            '\'' => '\'',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '0' => '\0',
            'x' => {
                let digits: String = chars.by_ref().take(2).collect();
                let value = u8::from_str_radix(&digits, 16)?;
                if digits.len() != 2 || value > 0x7f {
                    bail!("invalid ASCII source path escape");
                }
                char::from(value)
            }
            'u' if chars.next() == Some('{') => {
                let mut digits = String::new();
                loop {
                    match chars
                        .next()
                        .context("incomplete Unicode source path escape")?
                    {
                        '}' => break,
                        '_' => {}
                        c if c.is_ascii_hexdigit() => digits.push(c),
                        _ => bail!("invalid Unicode source path escape"),
                    }
                }
                if digits.is_empty() || digits.len() > 6 {
                    bail!("invalid Unicode source path escape");
                }
                char::from_u32(u32::from_str_radix(&digits, 16)?)
                    .context("invalid Unicode source path escape")?
            }
            '\n' => {
                while chars.peek().is_some_and(char::is_ascii_whitespace) {
                    chars.next();
                }
                continue;
            }
            _ => bail!("unsupported source path escape"),
        };
        path.push(escaped);
    }
    Ok(path)
}

pub fn is_ident(token: &str) -> bool {
    let mut chars = token.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// The tokens with `::` joined into one token.
pub fn joined(source: &str) -> Vec<Token> {
    let mut result: Vec<Token> = Vec::new();
    for (token, line) in tokens(source) {
        if token == ":" && result.last().is_some_and(|(t, _)| t == ":") {
            result.last_mut().expect("just checked").0 = "::".to_string();
        } else {
            result.push((token, line));
        }
    }
    result
}

/// The index of the bracket that closes the one at `tokens[open]`, or the end of the tokens.
pub fn matching(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (at, (token, _)) in tokens.iter().enumerate().skip(open) {
        match token.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}
