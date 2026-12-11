// SPDX-License-Identifier: GPL-2.0

//! The vendor hook registrations that a unit's sources write in lunar's conventions: the Rust
//! handlers under `#[lunar::hook]` and the legacy C bridge macros `LUNAR_RUST_[R]VH[_AS]`.
//! lunar keeps the direct C registrations, the pairing of bridges, the `not_built` filter and
//! every slot judgment.

use crate::attr::find;
use crate::facts::{
    HookFile,
    HookSite,
    HookSites, //
};
use crate::lexer::tokens;
use crate::unit::{
    self,
    Source, //
};

/// The hook prefix of restricted hooks.
const RESTRICTED_PREFIX: &str = "android_rvh_";

/// The hook prefix of normal hooks.
const NORMAL_PREFIX: &str = "android_vh_";

/// The C bridge macros of restricted hooks: plain, then with an alias.
const RESTRICTED: [&str; 2] = ["LUNAR_RUST_RVH", "LUNAR_RUST_RVH_AS"];

/// The C bridge macros of normal hooks: plain, then with an alias.
const NORMAL: [&str; 2] = ["LUNAR_RUST_VH", "LUNAR_RUST_VH_AS"];

/// A `LUNAR_RUST_[R]VH(HOOK, ..)` or `LUNAR_RUST_[R]VH_AS(ID, HOOK, ..)` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CBridge {
    pub line: usize,
    /// Whether the macro is one of a restricted hook.
    pub restricted: bool,
    /// The bridge's identity: its first argument.
    pub id: String,
    /// The hook as written, prefix included: the second argument of an aliased bridge, else
    /// the first.
    pub hook: String,
}

/// The hook registrations of the `.rs`, `.c` and `.h` files of `sources` outside `patches/`.
/// A C bridge is a site with its identity as the symbol, and only with the hook prefix of its
/// macro's family, the only bridges lunar pairs: the prefix of its hook then tells the family.
pub fn hook_sites(sources: &[Source]) -> HookSites {
    let mut files = Vec::new();
    for source in sources {
        let path = &source.path;
        if path.starts_with("patches/")
            || !(path.ends_with(".c") || path.ends_with(".h") || path.ends_with(".rs"))
        {
            continue;
        }
        let tokens = tokens(&source.text);
        let sites = if path.ends_with(".rs") {
            rust_hooks(&tokens)
        } else {
            let mut bridges = c_bridges(&tokens, &RESTRICTED, true);
            bridges.extend(c_bridges(&tokens, &NORMAL, false));
            bridges.sort_by_key(|bridge| bridge.line);
            bridges.into_iter().filter_map(bridge_site).collect()
        };
        if !sites.is_empty() {
            files.push(HookFile {
                path: path.clone(),
                sites,
            });
        }
    }
    HookSites { files }
}

/// The C bridge `bridge` as a site, when its hook has the prefix of its macro's family.
fn bridge_site(bridge: CBridge) -> Option<HookSite> {
    let prefix = if bridge.restricted {
        RESTRICTED_PREFIX
    } else {
        NORMAL_PREFIX
    };
    bridge.hook.starts_with(prefix).then(|| HookSite {
        line: unit::line_number(bridge.line),
        hook: bridge.hook,
        symbol: Some(bridge.id),
        abi: false,
        bridge: false,
    })
}

/// The calls of the bridge macros `macros` (plain, aliased) in the C tokens `tokens`.
fn c_bridges(tokens: &[(String, usize)], macros: &[&str; 2], restricted: bool) -> Vec<CBridge> {
    let mut found = Vec::new();
    let at = |i: usize| tokens.get(i).map(|t| t.0.as_str()).unwrap_or("");
    for (i, (token, line)) in tokens.iter().enumerate() {
        let aliased = token == macros[1];
        if !(aliased || token == macros[0]) || at(i + 1) != "(" {
            continue;
        }
        let id = at(i + 2);
        let hook = if aliased { at(i + 4) } else { id };
        if at(i + 3) == "," && (!aliased || at(i + 5) == ",") {
            found.push(CBridge {
                line: *line,
                restricted,
                id: id.to_string(),
                hook: hook.to_string(),
            });
        }
    }
    found
}

/// The handlers under `#[lunar::hook]` in the Rust tokens `tokens`.
fn rust_hooks(tokens: &[(String, usize)]) -> Vec<HookSite> {
    let mut found = Vec::new();
    for item in find(tokens).iter().filter(|item| item.kind == "hook") {
        let Some(hook) = item.hook() else {
            continue;
        };
        found.push(HookSite {
            line: unit::line_number(item.line),
            hook: hook.to_string(),
            symbol: item.value("symbol").map(str::to_string),
            abi: item.flag("abi"),
            bridge: item.flag("bridge"),
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sites(files: &[(&str, &str)]) -> HookSites {
        let sources: Vec<Source> = files
            .iter()
            .map(|(path, text)| Source {
                path: (*path).to_string(),
                text: (*text).to_string(),
            })
            .collect();
        hook_sites(&sources)
    }

    #[test]
    fn rust_rvh_scanner_ignores_comments_literals_and_patches() {
        let declaration =
            "#[lunar::hook(android_rvh_shared)] fn handler(data: &(), task: *mut T) {}";
        let found = sites(&[
            (
                "hook.rs",
                &format!(
                    "// SPDX-License-Identifier: GPL-2.0\n// {declaration}\n/* outer /* nested */ {declaration} */\nconst DOC: &str = r###\"{declaration}\"###;\nconst TEXT: &str = \"#[lunar::hook(android_rvh_shared)] fn h(data: &(), task: *mut T) {{}}\";\n"
                ),
            ),
            ("patches/hook.rs", declaration),
            (
                "bridge.c",
                "// SPDX-License-Identifier: GPL-2.0\n/* LUNAR_RUST_RVH(android_rvh_shared, x, y); */\n",
            ),
        ]);
        assert_eq!(found, HookSites::default());
    }

    #[test]
    fn rust_handlers_and_c_bridges_keep_what_lunar_pairs() {
        let rust = "#[lunar::hook(android_rvh_shared, symbol = one_shared, abi)]\nfn a(data: &(), task: *mut T) {}\n#[lunar::hook(android_vh_exit, bridge)]\nfn b(value: i32) {}\n#[lunar::hook(android_vh_plain)]\nfn c(data: &()) {}\n";
        let c = "LUNAR_RUST_VH(android_vh_exit, int, value);\nLUNAR_RUST_RVH_AS(one_shared, android_rvh_shared, void, struct task_struct *, task);\nLUNAR_RUST_RVH(broken);\nLUNAR_RUST_RVH(android_vh_other, int, value);\n";
        let found = sites(&[("hooks.rs", rust), ("bridge.c", c), ("notes.txt", c)]);
        let site =
            |line: u32, hook: &str, symbol: Option<&str>, abi: bool, bridge: bool| HookSite {
                line,
                hook: hook.into(),
                symbol: symbol.map(str::to_string),
                abi,
                bridge,
            };
        assert_eq!(
            found.files,
            [
                HookFile {
                    path: "hooks.rs".into(),
                    sites: vec![
                        site(1, "android_rvh_shared", Some("one_shared"), true, false),
                        site(3, "android_vh_exit", None, false, true),
                        site(5, "android_vh_plain", None, false, false),
                    ],
                },
                HookFile {
                    path: "bridge.c".into(),
                    sites: vec![
                        site(1, "android_vh_exit", Some("android_vh_exit"), false, false),
                        site(2, "android_rvh_shared", Some("one_shared"), false, false),
                    ],
                },
            ]
        );
    }
}
