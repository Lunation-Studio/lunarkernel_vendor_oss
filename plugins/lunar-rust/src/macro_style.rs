// SPDX-License-Identifier: GPL-2.0

//! The facts of the `macro-style` gate, the source rules of the lunar declarations: inline
//! bodies of the declaration macros stay one expression (statements go in ordinary functions,
//! which the attribute front ends sit on), every lunar macro and attribute front end is written
//! by its full path, and the hidden backends of the front ends are not invoked directly. lunar
//! reports the first violation of a feature unless an entry exempts it.

use crate::blocks::BLOCKS;
use crate::lexer::{
    self,
    Token, //
};

/// The first violation of a source: its line and the message, without the path and line that
/// lunar puts in front.
type Checked = Result<(), (usize, String)>;

/// The declaration macros whose inline bodies must stay one expression.
const MACROS: [&str; 3] = ["params", "module", "module_version"];

/// The attribute front ends; an attributed function may hold any statements.
const ATTRIBUTES: [&str; 5] = ["hook", "export", "c_fn", "ioctl_handler", "trace_event"];

/// The item macros that the build reads by their path.
const ITEMS: [&str; 2] = ["trace_system", "export_var"];

/// The hidden backends that the front ends expand to (`lunar::__<name>!`), besides one per
/// declaration block.
const BACKENDS: [&str; 8] = [
    "vendor_hook",
    "restricted_vendor_hook",
    "export",
    "export_var",
    "ioctl_handler",
    "lunar_hook_table",
    "module",
    "params",
];

/// Rejects imports that would let a checked macro be invoked under another name: importing a
/// checked macro itself (not a module path through it) or renaming the `lunar` crate.
fn check_imports(tokens: &[Token]) -> Checked {
    for (i, (token, line)) in tokens.iter().enumerate() {
        let crate_name = if tokens.get(i + 2).is_some_and(|t| t.0 == "r")
            && tokens.get(i + 3).is_some_and(|t| t.0 == "#")
        {
            i + 4
        } else {
            i + 2
        };
        if token == "extern"
            && tokens.get(i + 1).is_some_and(|t| t.0 == "crate")
            && tokens.get(crate_name).is_some_and(|t| t.0 == "lunar")
            && tokens.get(crate_name + 1).is_some_and(|t| t.0 == "as")
            && tokens.get(crate_name + 2).is_some_and(|t| t.0 != "_")
        {
            return Err((*line, "do not rename the lunar crate".to_string()));
        }
        if token != "use" {
            continue;
        }
        let end = tokens[i..]
            .iter()
            .position(|t| t.0 == ";")
            .map_or(tokens.len(), |end| i + end);
        let item = &tokens[i + 1..end];
        if !item.iter().any(|t| t.0 == "lunar") {
            continue;
        }
        let mut prefix = Vec::new();
        let mut groups = Vec::new();
        let mut alias = false;
        for (j, (token, _)) in item.iter().enumerate() {
            match token.as_str() {
                "{" => groups.push(prefix.len()),
                "}" => prefix.truncate(groups.pop().unwrap_or(0)),
                "," => {
                    prefix.truncate(groups.last().copied().unwrap_or(0));
                    alias = false;
                }
                ":" => {}
                "as" => alias = true,
                _ if alias => {}
                _ => {
                    let next = item.get(j + 1).map(|t| t.0.as_str());
                    let attribute = ATTRIBUTES.contains(&token.as_str());
                    let imports_macro = prefix.contains(&"lunar")
                        && (MACROS.contains(&token.as_str())
                            || ITEMS.contains(&token.as_str())
                            || attribute
                            || BLOCKS.contains(&token.as_str()) && prefix.last() == Some(&"lunar")
                            || token == "import")
                        && next != Some(":");
                    let crate_leaf =
                        token == "lunar" || token == "self" && prefix.last() == Some(&"lunar");
                    let renames_crate = crate_leaf
                        && next == Some("as")
                        && item.get(j + 2).is_some_and(|t| t.0 != "_");
                    let imports_glob = token == "*" && prefix.last() == Some(&"lunar");
                    if imports_macro && attribute {
                        return Err((
                            *line,
                            format!(
                                "write #[lunar::{token}] by its full path; imports and renames bypass the source checks"
                            ),
                        ));
                    }
                    if imports_macro || renames_crate || imports_glob {
                        return Err((
                            *line,
                            format!(
                                "invoke lunar::{}! by its full path; imports and renames bypass the macro style check",
                                if imports_macro {
                                    token.as_str()
                                } else {
                                    "<macro>"
                                }
                            ),
                        ));
                    }
                    prefix.push(token.as_str());
                }
            }
        }
    }
    Ok(())
}

/// Rejects an attribute front end written without its path (`#[hook(..)]`), a direct
/// invocation of a hidden backend (`lunar::__export!`) and, outside the lunar crates
/// (`internal`), the one lunar item that only lunar_core may call.
fn check_paths(tokens: &[Token], internal: bool) -> Checked {
    let word = |i: usize| tokens.get(i).map_or("", |t| t.0.as_str());
    for (i, (token, line)) in tokens.iter().enumerate() {
        if ATTRIBUTES.contains(&token.as_str())
            && i >= 2
            && word(i - 2) == "#"
            && word(i - 1) == "["
            && matches!(word(i + 1), "(" | "]")
        {
            return Err((
                *line,
                format!(
                    "write #[lunar::{token}] by its full path; the build reads the attribute only in that form"
                ),
            ));
        }
        // Only as a path (`KObj::from_raw_get`): a feature's own function may have the name.
        if token == "from_raw_get"
            && !internal
            && word(i.wrapping_sub(1)) == ":"
            && word(i.wrapping_sub(2)) == ":"
        {
            return Err((
                *line,
                "KObj::from_raw_get is internal to lunar and lunar_core; take the kobject from the lunar_core API"
                    .to_string(),
            ));
        }
        if token == "lunar" && word(i + 1) == ":" && word(i + 2) == ":" && word(i + 4) == "!" {
            let name = word(i + 3);
            let backend = name
                .strip_prefix("__")
                .filter(|backend| BACKENDS.contains(backend) || BLOCKS.contains(backend));
            if backend.is_some() {
                return Err((
                    *line,
                    format!(
                        "lunar::{name}! is internal to lunar; write the attribute or block that expands to it"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// The first violation of the source rules in `source`, as its line and message: the imports
/// first, then the paths, the attribute front ends and the inline bodies.
#[cfg(test)]
fn check_source(source: &str) -> Checked {
    check_source_in(source, false)
}

/// [`check_source`] of a file of the runtime provider when `internal`.
pub fn check_source_in(source: &str, internal: bool) -> Checked {
    let tokens = lexer::tokens(source);
    check_imports(&tokens)?;
    check_paths(&tokens, internal)?;
    if let Some((kind, line)) = crate::attr::unread(&tokens).first() {
        return Err((
            *line,
            format!(
                "the build cannot read this #[lunar::{kind}]: put it on a plain fn without generics, with each option once and no second lunar attribute"
            ),
        ));
    }
    for (i, (token, line)) in tokens.iter().enumerate() {
        if token != "lunar"
            || !tokens.get(i + 1).is_some_and(|t| t.0 == ":")
            || !tokens.get(i + 2).is_some_and(|t| t.0 == ":")
            || !tokens
                .get(i + 3)
                .is_some_and(|t| MACROS.contains(&t.0.as_str()))
            || !tokens.get(i + 4).is_some_and(|t| t.0 == "!")
        {
            continue;
        }
        let close = match tokens.get(i + 5).map(|t| t.0.as_str()) {
            Some("{") => "}",
            Some("(") => ")",
            Some("[") => "]",
            _ => continue,
        };
        let mut depth = 0;
        let mut cursor = i + 6;
        while let Some((token, _)) = tokens.get(cursor) {
            match token.as_str() {
                // A handler path may carry const generic blocks; skip it whole.
                "=" if depth == 0 && tokens.get(cursor + 1).is_some_and(|t| t.0 == ">") => {
                    let mut nested = 0;
                    cursor += 2;
                    while let Some((token, _)) = tokens.get(cursor) {
                        match token.as_str() {
                            "(" | "[" | "{" => nested += 1,
                            ")" | "]" | "}" if nested > 0 => nested -= 1,
                            ";" if nested == 0 => break,
                            t if t == close && nested == 0 => break,
                            _ => {}
                        }
                        cursor += 1;
                    }
                    continue;
                }
                "(" | "[" => depth += 1,
                ")" | "]" if depth > 0 => depth -= 1,
                "{" if depth == 0 => {
                    let body = &tokens[cursor + 1..];
                    let end = body.iter().position(|t| t.0 == "}");
                    if end.is_none_or(|end| {
                        end == 0
                            || body[..end]
                                .iter()
                                .any(|t| matches!(t.0.as_str(), ";" | "{"))
                    }) {
                        return Err((
                            *line,
                            format!(
                                "lunar::{}! inline bodies require one expression without semicolons or nested blocks; use => handler;",
                                tokens[i + 3].0
                            ),
                        ));
                    }
                    cursor += end.unwrap() + 2;
                    continue;
                }
                t if t == close && depth == 0 => break,
                _ => {}
            }
            cursor += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declaration_blocks_allow_nested_fields_and_require_the_macro_path() {
        let source = r#"
lunar::sysfs! { Attrs { state { show: State::show } } }
lunar::of_device_table! { IDS { module_table: MODULE_IDS, entries: [(Id::new(c"vendor,demo"), ())] } }
lunar::i2c_device_table! { IDS { module_table: MODULE_IDS, entries: [(Id::new(c"demo"), ())] } }
lunar::input_handler! { H { name: c"h", event: on_event, keys { evbit: [EV_KEY] } } }
lunar::ioctl_registrations! { Handlers { unsafe: true, register: register_one, unregister: unregister_one } }
"#;
        assert!(check_source(source).is_ok());
        // Spelled out: a name missing from the production lists must fail here.
        let read_by_name = [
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
            "params",
            "module",
            "module_version",
            "trace_system",
            "export_var",
        ];
        for name in read_by_name {
            let source = format!("use lunar::{name} as renamed;");
            let (_, error) = check_source(&source).unwrap_err();
            assert!(error.contains(&format!("invoke lunar::{name}!")));
        }
        for name in ["hook", "export", "c_fn", "ioctl_handler", "trace_event"] {
            let (_, error) = check_source(&format!("use lunar::{name};")).unwrap_err();
            assert!(
                error.contains(&format!("write #[lunar::{name}] by its full path")),
                "{error}"
            );
        }
    }

    #[test]
    fn the_cgroup_module_is_imported_through_its_items_not_bare() {
        // `lunar::cgroup` is both a module and the cgroup! block: a path through the module
        // passes, and a bare import, which would bring the macro too, does not.
        for source in [
            "use lunar::bindings::cgroup;",
            "use lunar::bindings::{cgroup, css_set};",
            "use lunar::cgroup::{Css, MemCgroup};",
            "use lunar::cgroup::files::{seq_write, SeqFile};",
            "use lunar::{cgroup::Css, str::CStr};",
            "lunar::cgroup! { FILES { controller: cpu, id { read_s64: id_read } } }",
        ] {
            assert!(check_source(source).is_ok(), "{source}");
        }
        for source in ["use lunar::cgroup;", "use lunar::{cgroup, cpu};"] {
            let (_, error) = check_source(source).unwrap_err();
            assert!(error.contains("invoke lunar::cgroup!"), "{error}");
        }
        let (_, error) = check_source("lunar::__cgroup! {}").unwrap_err();
        assert!(error.contains("internal to lunar"), "{error}");
    }

    #[test]
    fn attribute_front_ends_need_their_path_and_the_backends_stay_internal() {
        // An attributed function is an ordinary function: any statements.
        let source = concat!(
            "#[lunar::hook(android_vh_x)]\nfn on_x(d: &D) { if d.on() { first(); } second() }\n",
            "#[lunar::export(gpl)]\nfn x() -> i32 { let v = 1; v }\n",
        );
        assert!(check_source(source).is_ok());
        for source in [
            "#[hook(android_vh_x)]\nfn on_x(d: &D) {}",
            "#[export]\nfn x() {}",
            "#[c_fn(x)]\nfn x_rust() {}",
        ] {
            let error = check_source(source).unwrap_err().1;
            assert!(error.contains("by its full path"), "{source}: {error}");
        }
        // A front end the build cannot read is an error, not a skipped item.
        for source in [
            "#[lunar::hook(android_vh_x)]\nfn on_x<T>(d: &T) {}",
            "#[lunar::hook(android_vh_x)]\nstruct S;",
            "#[lunar::export(gpl, gpl)]\nfn x() {}",
            "#[lunar::export]\n#[lunar::c_fn(y)]\nfn x() {}",
            // The compiler applies these; the build would not see them.
            "#[cfg_attr(all(), lunar::hook(android_rvh_x))]\nfn on_x(d: &D) {}",
            "#[cfg_attr(CONFIG_X, ::lunar::export(gpl))]\nfn x() {}",
            "#[lunar::c_fn[y]]\nfn y_rust() {}",
            "#[lunar::ioctl_handler{}]\nfn h(arg: UserArg) -> i32 { 0 }",
            "#[cfg_attr(all(), lunar::r#hook(android_rvh_x))]\nfn on_x(d: &D) {}",
            "#[lunar::r#c_fn(y)]\nfn y_rust() {}",
            "#[r#cfg_attr(all(), lunar::hook(android_rvh_x))]\nfn on_x(d: &D) {}",
            "#[r#lunar::hook(android_rvh_x)]\nfn on_x(d: &D) {}",
        ] {
            let error = check_source(source).unwrap_err().1;
            assert!(error.contains("the build cannot read"), "{source}: {error}");
        }
        for source in [
            "lunar::__vendor_hook! { struct H: android_vh_x(data: &D) => h; }",
            "::lunar::__export! { fn x() {} }",
            "lunar::__sysfs! { }",
            "fn f() { unsafe { lunar::sysfs::KObj::from_raw_get(p) }; }",
        ] {
            let error = check_source(source).unwrap_err().1;
            assert!(error.contains("is internal to lunar"), "{source}: {error}");
        }
        // A function of the feature's own that has the name is not the lunar one.
        assert!(
            check_source(
                "fn from_raw_get(p: *mut T) -> u32 { 0 }\nfn g(p: *mut T) -> S { S { v: from_raw_get(p) } }")
            .is_ok()
        );
        // A lunar path in an attribute's value is not an attribute.
        assert!(check_source("#[doc = stringify!(lunar::hook)]\nfn x() {}").is_ok());
        // lunar_core, in the lunar feature, may call it.
        assert!(check_source_in("fn f() { unsafe { KObj::from_raw_get(p) }; }", true).is_ok());
        // Other attributes and helpers keep their names.
        assert!(check_source("#[export_name = \"x\"]\nfn x() {}\nlunar::__c_str!(x);").is_ok());
    }

    #[test]
    fn permits_single_expressions_and_requires_handlers_for_statements_or_blocks() {
        for name in MACROS {
            for (open, close) in [("{", "}"), ("(", ")"), ("[", "]")] {
                let prefix = format!("lunar::{name}!{open}");
                for body in ["a", "TABLE.forward(a)", "|| a", "()", r#""{;}""#] {
                    assert!(
                        check_source(&format!("{prefix} fn x(a: T) {{ {body} }} {close}")).is_ok(),
                        "{name}: {body}"
                    );
                }
                for body in [
                    "if x { return; }",
                    "first(); second()",
                    "{ a }",
                    "|| { a }",
                    "a;",
                    "",
                ] {
                    assert!(
                        check_source(&format!("{prefix} fn x(a: T) {{ {body} }} {close}")).is_err(),
                        "{name}: {body}"
                    );
                }
                assert!(
                    check_source(&format!("{prefix} fn x(a: T) => handlers::x; {close}")).is_ok()
                );
            }
        }
        for source in [
            "use lunar::ioctl_handler as ih;",
            "use lunar::{bindings, hook};",
            "use lunar as l;",
            "use lunar::export;",
            "pub use lunar::{self as l, export::Object};",
            "use lunar::*;",
            "use {lunar::{ioctl_handler as ih}, kernel::task::Task};",
            "extern crate lunar as l;",
            "extern crate r#lunar as l;",
        ] {
            assert!(check_source(source).is_err(), "{source}");
        }
        for source in [
            "use lunar::{bindings, export::Object, miscdevice::UserArg, prelude::*};",
            "use kernel::export;",
            "use lunar::export::Object as export;",
            "use {lunar::export::Object as vendor_hook, kernel::export};",
            "extern crate lunar as _;",
            "extern crate r#lunar as _;",
            "use lunar as _;",
            "use lunar::{self as _, export::Object};",
            "lunar::params! { X: u32 { description: \"x\" }, } fn f() => handler::<{ let n = 1; n }>;",
        ] {
            assert!(check_source(source).is_ok(), "{source}");
        }
        let source = r##"// lunar::params! { X: u32 { default: { a; b } }, }
            const S: &str = r#"lunar::module! { x: { a; b } }"#;
            lunar::params! { X: u32 { default: 1 }, }
            fn handler() {}"##;
        assert!(check_source(source).is_ok());
    }
}
