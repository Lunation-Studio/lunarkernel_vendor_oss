// SPDX-License-Identifier: GPL-2.0

//! Comment and literal blanking, byte for byte, so that offsets and lines stay: the C-style
//! comment blanking that the export and C data readers apply, and the Rust blanking that the
//! kernel type roots read.

/// `text` with C and Rust comments replaced by spaces, byte for byte, so
/// offsets and lines stay; string and character literals are kept.
pub fn blank_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    out[i] = b' ';
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |e| i + 2 + e + 2);
                for b in &mut out[i..end] {
                    if *b != b'\n' {
                        *b = b' ';
                    }
                }
                i = end;
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    // Only ASCII bytes were replaced by ASCII spaces, or whole multi-byte
    // characters inside comments byte by byte, so the result is UTF-8.
    String::from_utf8(out).unwrap_or_default()
}

/// The Rust source `text` with comments, string and character literals
/// replaced by spaces; newlines and byte offsets are kept.
pub fn blank_rust(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    let erase = |out: &mut Vec<u8>, from: usize, to: usize| {
        for b in &mut out[from..to] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|&b| b == b'\n')
                .map_or(bytes.len(), |p| i + p);
            erase(&mut out, i, end);
            i = end;
        } else if rest.starts_with(b"/*") {
            // Rust block comments nest.
            let mut depth = 0usize;
            let mut j = i;
            while j < bytes.len() {
                if bytes[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if bytes[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            erase(&mut out, i, j.min(bytes.len()));
            i = j;
        } else if raw_string_start(rest).is_some() {
            let (hashes, open) = raw_string_start(rest).unwrap_or_default();
            let close: Vec<u8> = std::iter::once(b'"')
                .chain(std::iter::repeat_n(b'#', hashes))
                .collect();
            let body = i + open;
            let end = bytes[body..]
                .windows(close.len())
                .position(|w| w == close.as_slice())
                .map_or(bytes.len(), |p| body + p + close.len());
            erase(&mut out, i, end);
            i = end;
        } else if rest[0] == b'"' || (rest[0] == b'\'' && is_char_literal(rest)) {
            let quote = rest[0];
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != quote {
                if bytes[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            let end = (j + 1).min(bytes.len());
            erase(&mut out, i, end);
            i = end;
        } else if rest[0].is_ascii_alphanumeric() || rest[0] == b'_' {
            // Skip a whole word so a quote or `r` inside it starts nothing.
            let end = rest
                .iter()
                .position(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
                .map_or(bytes.len(), |p| i + p);
            i = end;
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// For a Rust raw string at the start of `rest` (`r"`, `r#"`, `br"`...),
/// the number of `#` and the length of the opening.
fn raw_string_start(rest: &[u8]) -> Option<(usize, usize)> {
    let after_b = rest.strip_prefix(b"b").unwrap_or(rest);
    let after_r = after_b.strip_prefix(b"r")?;
    let hashes = after_r.iter().take_while(|&&b| b == b'#').count();
    (after_r.get(hashes) == Some(&b'"')).then(|| (hashes, rest.len() - after_r.len() + hashes + 1))
}

/// Whether the `'` at the start of `rest` opens a character literal rather
/// than a Rust lifetime or label.
fn is_char_literal(rest: &[u8]) -> bool {
    match rest.get(1) {
        Some(b'\\') => true,
        Some(&first) => {
            // 'x' is a literal; 'a without a closing quote is a lifetime.
            let width = match first {
                0xf0..=0xff => 4,
                0xe0..=0xef => 3,
                0xc0..=0xdf => 2,
                _ => 1,
            };
            rest.get(1 + width) == Some(&b'\'')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_keeps_rust_lifetimes_and_nested_comments() {
        let rs = "fn f<'a>(x: &'a u8) /* outer /* inner */ CONFIG_A */ { CONFIG_B; let c = 'q'; r#\"CONFIG_C\"#; }";
        let out = blank_rust(rs);
        assert!(!out.contains("CONFIG_A"));
        assert!(out.contains("CONFIG_B"));
        assert!(!out.contains("CONFIG_C"));
        assert!(out.contains("&'a u8"));
    }
}
