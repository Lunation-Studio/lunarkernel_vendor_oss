// SPDX-License-Identifier: GPL-2.0

//! `W-ENTRY-NAME`: the names of the functions under the lunar attribute front ends.
//!
//! An entry point is found by the name of what it serves, so its function carries that name.
//! In the Rust sources of a feature (not the generated bindings, nothing below `patches/`), at
//! the line of the function's name, it reports:
//!
//! - `#[lunar::export(.., symbol = X)]`: the `symbol =` option, either because the function is
//!   already named `X` or because the function should be named `X` (a `c_header` bridge
//!   included);
//! - `#[lunar::hook(H, ..)]`: a handler not named `H` without a leading `android_vh_`,
//!   `android_rvh_`, `lunar_vh_` or `lunar_rvh_`. Where one file has several handlers of `H`,
//!   which cannot share a name, each may also add a suffix: `<name>_<suffix>`. A hook's
//!   `symbol =` (its registration ID) is not judged;
//! - `#[lunar::c_fn(C)]`: a function not named `C_rust`.
//!
//! Test-only code (under `cfg(test)` or `cfg(all(test, ..))`, and the files that only test
//! modules declare) is not read. There is no rule on the length of a name. The runtime provider
//! is not checked.

use crate::attr::{
    self,
    option, //
};
use crate::file_layout::{
    test_files,
    test_ranges, //
};
use crate::lexer::tokens;
use crate::unsafe_source::is_generated_binding;

/// The prefixes that a hook handler's name leaves out.
const HOOK_PREFIXES: &[&str] = &["android_vh_", "android_rvh_", "lunar_vh_", "lunar_rvh_"];

/// The finding for one attributed function, if its name breaks the rule of its front end.
/// `shared` says that the file has another handler of the same hook.
fn judge(item: &attr::Attributed, shared: bool) -> Option<String> {
    let name = item.name;
    match item.kind {
        "export" => {
            let symbol = item.value("symbol")?;
            Some(if name == symbol {
                format!("drop `symbol = {symbol}`: the function's name is the symbol")
            } else {
                format!("name the function `{symbol}` and drop `symbol =`")
            })
        }
        "hook" => {
            let hook = item.hook()?;
            let (expected, prefix) = HOOK_PREFIXES
                .iter()
                .find_map(|prefix| hook.strip_prefix(prefix).map(|rest| (rest, *prefix)))
                .unwrap_or((hook, ""));
            let suffixed = shared
                && name
                    .strip_prefix(expected)
                    .is_some_and(|rest| rest.len() > 1 && rest.starts_with('_'));
            (name != expected && !suffixed).then(|| {
                if prefix.is_empty() {
                    format!("name the handler `{expected}`: the hook's name")
                } else {
                    format!("name the handler `{expected}`: the hook's name without {prefix}")
                }
            })
        }
        "c_fn" => {
            let [c_name] = item.options[..] else {
                return None;
            };
            let (c_name, None) = option(c_name)? else {
                return None;
            };
            let expected = format!("{c_name}_rust");
            (name != expected).then(|| format!("name the function `{expected}`"))
        }
        _ => None,
    }
}

/// The findings for the Rust sources of one feature, given as paths relative to its directory
/// with their text; `roots` are its Rust roots. `(file, line, message)` in file order, one per
/// function.
pub fn findings(sources: &[(String, String)], roots: &[String]) -> Vec<(String, usize, String)> {
    let sources: Vec<(String, String)> = sources
        .iter()
        .filter(|(path, _)| {
            path.ends_with(".rs") && !path.starts_with("patches/") && !is_generated_binding(path)
        })
        .cloned()
        .collect();
    let test = test_files(&sources, roots);
    let mut result = Vec::new();
    for (path, text) in &sources {
        if test.contains(path) {
            continue;
        }
        let tokens = tokens(text);
        let tests = test_ranges(&tokens);
        let items: Vec<attr::Attributed> = attr::find(&tokens)
            .into_iter()
            .filter(|item| !tests.iter().any(|range| range.contains(&item.name_at)))
            .collect();
        for item in &items {
            let shared = item.kind == "hook"
                && items
                    .iter()
                    .filter(|other| other.kind == "hook" && other.hook() == item.hook())
                    .count()
                    > 1;
            if let Some(message) = judge(item, shared) {
                result.push((path.clone(), tokens[item.name_at].1, message));
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found_in(files: &[(&str, &str)]) -> Vec<String> {
        let files: Vec<(String, String)> = files
            .iter()
            .map(|(path, text)| (path.to_string(), text.to_string()))
            .collect();
        findings(&files, &["main.rs".to_string()])
            .into_iter()
            .map(|(file, line, message)| format!("{file}:{line}: {message}"))
            .collect()
    }

    fn found(source: &str) -> Vec<String> {
        found_in(&[("main.rs", source)])
    }

    #[test]
    fn an_export_symbol_is_reported_both_ways() {
        assert_eq!(
            found(
                "#[lunar::export(gpl, symbol = foo_get)]\nfn foo_get() {}\n#[lunar::export(c_header, symbol = bar_set)]\npub fn set_bar(v: u32) {}\n#[lunar::export(gpl)]\nfn plain() {}\n"
            ),
            [
                "main.rs:2: drop `symbol = foo_get`: the function's name is the symbol",
                "main.rs:4: name the function `bar_set` and drop `symbol =`",
            ]
        );
    }

    #[test]
    fn a_hook_handler_is_named_after_its_hook() {
        assert_eq!(
            found(
                "#[lunar::hook(android_vh_freq_update)]\nfn freq_update(d: &D) {}\n\
                 #[lunar::hook(android_rvh_select_cpu)]\nfn select_cpu(d: &D) {}\n\
                 #[lunar::hook(android_vh_a_b, symbol = other_id, permanent)]\nfn a_b(d: &D) {}\n\
                 #[lunar::hook(android_vh_fork)]\n#[doc = \"x\"]\nfn on_fork(d: &D) {}\n\
                 #[lunar::hook(android_rvh_tick)]\nfn on_tick(d: &D) {}\n\
                 #[lunar::hook(plain_hook)]\nfn other(d: &D) {}\n\
                 #[lunar::hook(lunar_rvh_swap_write_direct)]\nfn swap_write_direct(d: &D) {}\n\
                 #[lunar::hook(lunar_vh_sched_tick)]\nfn lunar_vh_sched_tick(d: &D) {}\n"
            ),
            [
                "main.rs:9: name the handler `fork`: the hook's name without android_vh_",
                "main.rs:11: name the handler `tick`: the hook's name without android_rvh_",
                "main.rs:13: name the handler `plain_hook`: the hook's name",
                "main.rs:17: name the handler `sched_tick`: the hook's name without lunar_vh_",
            ]
        );
    }

    #[test]
    fn handlers_of_one_hook_in_one_file_may_add_a_suffix() {
        assert_eq!(
            found(
                "#[lunar::hook(android_vh_tune_swappiness)]\nfn tune_swappiness_low(d: &D) {}\n\
                 #[lunar::hook(android_vh_tune_swappiness, symbol = high)]\nfn tune_swappiness_high(d: &D) {}\n\
                 #[lunar::hook(android_vh_fork)]\nfn fork_child(d: &D) {}\n\
                 #[lunar::hook(android_vh_exit)]\nfn exit(d: &D) {}\n\
                 #[lunar::hook(android_vh_exit)]\nfn exit_(d: &D) {}\n"
            ),
            [
                "main.rs:6: name the handler `fork`: the hook's name without android_vh_",
                "main.rs:10: name the handler `exit`: the hook's name without android_vh_",
            ]
        );
    }

    #[test]
    fn a_c_fn_target_ends_with_rust() {
        assert_eq!(
            found(
                "#[lunar::c_fn(walt_register_debugfs)]\nfn walt_register_debugfs_rust() {}\n\
                 #[lunar::c_fn(midpoint_qos_remove_work)]\nunsafe fn remove_work() {}\n"
            ),
            ["main.rs:4: name the function `midpoint_qos_remove_work_rust`"]
        );
    }

    #[test]
    fn test_only_entries_are_not_read() {
        let none = found(
            "#[cfg(test)]\nmod tests {\n    #[lunar::c_fn(x)]\n    fn y() {}\n}\n\
             #[cfg(all(test, CONFIG_X))]\n#[lunar::hook(android_vh_a)]\nfn b(d: &D) {}\n\
             #[lunar::export(symbol = s)]\n#[cfg(test)]\nfn t() {}\n",
        );
        assert!(none.is_empty(), "{none:?}");
        let none = found_in(&[
            ("main.rs", "#[cfg(test)]\nmod tests;\n"),
            ("tests.rs", "mod model;\n#[lunar::c_fn(x)]\nfn y() {}\n"),
            ("tests/model.rs", "#[lunar::c_fn(x)]\nfn y() {}\n"),
        ]);
        assert!(none.is_empty(), "{none:?}");
        assert_eq!(
            found("#[cfg(any(test, CONFIG_X))]\n#[lunar::c_fn(x)]\nfn y() {}\n"),
            ["main.rs:3: name the function `x_rust`"]
        );
    }

    #[test]
    fn patches_and_generated_bindings_are_not_read() {
        let bad = "#[lunar::c_fn(x)]\nfn y() {}\n";
        assert_eq!(
            found_in(&[
                ("patches/p.rs", bad),
                ("ffi/ffi_bindings.rs", bad),
                ("ffi/mod.rs", bad),
            ]),
            ["ffi/mod.rs:2: name the function `x_rust`"]
        );
    }
}
