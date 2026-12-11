// SPDX-License-Identifier: GPL-2.0

//! The bridge form of `#[lunar::export]` and `#[lunar::hook]`: the Rust function that a
//! C wrapper of object glue calls, and the C name it has. The export readers and the object
//! glue share this reader.

use std::collections::BTreeSet;

use crate::attr;
use crate::error::{
    Context,
    Result, //
};
use crate::exports::{
    check_legacy,
    doc_attributes,
    ident,
    is_legacy, //
};
use crate::facts::{
    Parsed,
    RustBridge, //
};
use crate::lexer::tokens;
use crate::unit;

/// The bridges that the `#[lunar::export]` and `#[lunar::hook]` functions of `source` declare,
/// in token order, each by its generated symbol (`lunar_rust_export_<id>` or
/// `lunar_rust_vh_<id>`) with the vendor hook of a vendor hook bridge; up to and including
/// the first error.
pub fn bridges(source: &str) -> Vec<Parsed<RustBridge>> {
    let tokens = tokens(&doc_attributes(source));
    let mut symbols = BTreeSet::new();
    let mut bridges = Vec::new();
    for item in attr::find(&tokens) {
        if !matches!(item.kind, "export" | "hook") {
            continue;
        }
        let native = item.declaration().is_some_and(|(_, body)| {
            let words: Vec<&str> = body.iter().map(|token| token.0.as_str()).collect();
            native_hook(&words)
        });
        if native {
            continue;
        }
        let bridge = bridge(&item, &mut symbols);
        let failed = bridge.is_err();
        bridges.push(unit::parsed(bridge));
        if failed {
            break;
        }
    }
    bridges
}

/// The bridge of the `#[lunar::export]` or `#[lunar::hook]` item `item`, whose symbol is not
/// among the `symbols` before it.
fn bridge(item: &attr::Attributed<'_>, symbols: &mut BTreeSet<String>) -> Result<RustBridge> {
    let (kind, body) = item
        .declaration()
        .with_context(|| format!("malformed #[lunar::{}] on {}", item.kind, item.name))?;
    ensure!(
        kind != "restricted_vendor_hook",
        "object glue supports normal vendor hooks only"
    );
    let words: Vec<&str> = body.iter().map(|token| token.0.as_str()).collect();
    let (name, id) = rust_bridge(kind, &words)?;
    let prefix = if kind == "export" {
        "lunar_rust_export_"
    } else {
        "lunar_rust_vh_"
    };
    let symbol = format!("{prefix}{id}");
    ensure!(
        symbols.insert(symbol.clone()),
        "duplicate Rust bridge {symbol}"
    );
    Ok(RustBridge {
        symbol,
        hook: (kind == "vendor_hook").then_some(name),
    })
}

/// Whether the body `body` of a `#[lunar::hook]` declaration names a hook that lunar's hook
/// table registers from Rust: the catalogue and permanent forms, whose arguments after the data
/// borrow carry no types. Only the other forms are object glue bridges, which C registers.
pub fn native_hook(body: &[&str]) -> bool {
    body.windows(2)
        .any(|pair| pair[0] == "__lunar_arg0" && pair[1] != ":")
}

/// The bridge that the body `body` (the tokens inside its brackets) of a
/// `#[lunar::export]` or `#[lunar::hook]` declaration (`kind`) declares in its bridge
/// form: the Rust name (the vendor hook for a vendor hook) and the C name,
/// the `as` identifier or else the Rust name. An export bridge starts with
/// `#[c_header]`.
pub fn rust_bridge(kind: &str, body: &[&str]) -> Result<(String, String)> {
    let body = if kind == "export" {
        ensure!(
            is_legacy(body),
            "object glue requires the legacy export bridge form, which starts with #[c_header]"
        );
        check_legacy(&body[4..])?;
        &body[4..]
    } else {
        body
    };
    let keyword = if kind == "export" { "fn" } else { "struct" };
    let declaration = body
        .iter()
        .position(|word| *word == keyword)
        .context("missing Rust bridge declaration")?;
    let mut tail = body
        .get(declaration + 1..)
        .context("missing Rust bridge name")?;
    if kind != "export" {
        ensure!(
            tail.get(1) == Some(&":"),
            "expected a normal vendor hook bridge"
        );
        tail = &tail[2..];
    }
    let name = *tail.first().context("missing Rust bridge name")?;
    let id = match tail.get(1..) {
        Some(["as", id, "(", ..]) => id,
        Some(["(", ..]) => name,
        _ => bail!("invalid Rust {kind}! bridge"),
    };
    ensure!(ident(name) && ident(id), "invalid Rust bridge identity");
    Ok((name.to_string(), (*id).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridges_name_their_symbol_and_vendor_hook() {
        let found = bridges(
            "/// Docs.\n#[lunar::export(c_header, symbol = public_add, id = bridge_add)]\nfn add(value: i32) -> i32 { value }\n\
             #[lunar::hook(android_vh_x, abi)]\nfn on_x(data: &Data, rq: *mut rq) {}\n",
        );
        assert_eq!(
            found,
            [
                Parsed::Ok {
                    value: RustBridge {
                        symbol: "lunar_rust_export_bridge_add".to_string(),
                        hook: None,
                    },
                },
                Parsed::Ok {
                    value: RustBridge {
                        symbol: "lunar_rust_vh_android_vh_x".to_string(),
                        hook: Some("android_vh_x".to_string()),
                    },
                },
            ]
        );
        assert_eq!(
            rust_bridge("export", &["fn", "x", "("])
                .unwrap_err()
                .to_string(),
            "object glue requires the legacy export bridge form, which starts with #[c_header]"
        );
    }

    #[test]
    fn catalogue_and_permanent_hooks_are_not_bridges() {
        let found = bridges(
            "#[lunar::hook(android_vh_x)]\nfn on_x(data: &Data, rq: &Rq) {}\n\
             #[lunar::hook(android_vh_y, permanent)]\nfn on_y(data: &u8, p: &P) {}\n\
             #[lunar::hook(android_rvh_z)]\nfn on_z(data: &Data, rq: &Rq) {}\n",
        );
        assert_eq!(found, []);
    }

    #[test]
    fn the_bridges_of_a_rust_file_stop_at_the_first_error() {
        let found = bridges(
            "#[lunar::hook(android_vh_x)]\nfn on_x(data: &Data) {}\n\
             #[lunar::export] fn native() {}\n\
             #[lunar::hook(android_vh_y)]\nfn on_y(data: &Data) {}\n",
        );
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[1],
            Parsed::Error {
                message:
                    "object glue requires the legacy export bridge form, which starts with #[c_header]"
                        .to_string(),
            }
        );
        assert_eq!(bridges("fn plain() {}\n"), []);
        let twice = bridges(
            "#[lunar::hook(android_vh_x)]\nfn on_x(data: &Data) {}\n\
             #[lunar::hook(android_vh_x)]\nfn again(data: &Data) {}\n",
        );
        assert_eq!(
            twice[1],
            Parsed::Error {
                message: "duplicate Rust bridge lunar_rust_vh_android_vh_x".to_string(),
            }
        );
    }
}
