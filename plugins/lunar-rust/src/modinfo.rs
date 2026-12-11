// SPDX-License-Identifier: GPL-2.0

//! The module information that a Rust file states in its module macro (`module!` and the
//! driver macros built on it): the literal `name:` of a lunar module macro, which names the
//! object, and the license, authors and description that win over `manifest.toml`. lunar keeps
//! the C and SPDX readers and every judgment.

use crate::blocks::{
    rust_items,
    skip_group, //
};
use crate::facts::{
    ModuleFile,
    ModuleName,
    RustModules,
    Stated,
    StatedModinfo, //
};
use crate::lexer::tokens;
use crate::unit::{
    self,
    Source, //
};

/// The module macros of every Rust file of `sources` outside `patches/`, at any depth.
pub fn modules(sources: &[Source]) -> RustModules {
    let files = unit::rust_sources(sources)
        .filter_map(|source| {
            let lunar_name = module_name(&source.text).map(|(name, line)| ModuleName {
                name,
                line: unit::line_number(line),
            });
            let stated = scan_rust(&source.path, &source.text);
            let found = lunar_name.is_some() || stated != StatedModinfo::default();
            found.then(|| ModuleFile {
                path: source.path.clone(),
                lunar_name,
                stated,
            })
        })
        .collect();
    RustModules { files }
}

impl<T> Stated<T> {
    fn new(value: Option<T>, file: &str, line: usize) -> Self {
        Stated {
            value,
            file: file.to_string(),
            line: unit::line_number(line),
        }
    }
}

/// The macros that declare a Rust module: `module!` and the driver macros
/// that pass their keys on to it (`module_platform_driver!`, ...).
fn is_module_macro(name: &str) -> bool {
    name == "module" || (name.starts_with("module_") && name.ends_with("_driver"))
}

/// The license, authors and description of the first module macro called
/// at the top level of the Rust file `file` (not inside a function, a
/// `macro_rules!` body or another macro's arguments) without a `#[cfg]`
/// attribute. `lunar::module!` supplies the project's default license and authors.
pub fn scan_rust(file: &str, text: &str) -> StatedModinfo {
    let t = tokens(text);
    let Some((at, body)) = module_call(&t, |at| is_module_macro(&t[at].0)) else {
        return StatedModinfo::default();
    };
    let mut stated = module_keys(file, body);
    if is_lunar_macro(&t, at) {
        stated.name = rust_key(body, "name").map(|value| {
            let line = value.first().map_or(t[at].1, |(_, line)| *line);
            let name = match value {
                [(literal, _)] => rust_string(literal),
                _ => None,
            };
            Stated::new(name, file, line)
        });
    }
    if is_lunar_module(&t, at) && rust_key(body, "name").is_some() {
        let line = t[at].1;
        stated
            .license
            .get_or_insert_with(|| Stated::new(Some("GPL".into()), file, line));
        stated.authors.get_or_insert_with(|| {
            Stated::new(Some(vec!["LunarKernel Developers".into()]), file, line)
        });
    }
    stated
}

fn is_lunar_module(tokens: &[(String, usize)], at: usize) -> bool {
    at >= 3
        && tokens[at - 3..=at]
            .iter()
            .map(|(word, _)| word.as_str())
            .eq(["lunar", ":", ":", "module"])
}

/// Whether the module macro that `tokens[at]` names is called by its `lunar::` path
/// (`lunar::module!`, `lunar::module_platform_driver!`).
fn is_lunar_macro(tokens: &[(String, usize)], at: usize) -> bool {
    at >= 3
        && is_module_macro(&tokens[at].0)
        && tokens[at - 3..at]
            .iter()
            .map(|(word, _)| word.as_str())
            .eq(["lunar", ":", ":"])
}

/// The literal `name:` of the lunar module macro (`lunar::module!` or a driver
/// macro built on it) at the top level of the Rust file `text`, with its line;
/// `None` without one or for a name that is not a plain string literal.
pub fn module_name(text: &str) -> Option<(String, usize)> {
    let t = tokens(text);
    let (_, body) = module_call(&t, |at| is_lunar_macro(&t, at))?;
    let [(name, line)] = rust_key(body, "name")? else {
        return None;
    };
    rust_string(name).map(|name| (name, *line))
}

fn module_call(
    t: &[(String, usize)],
    matches: impl Fn(usize) -> bool,
) -> Option<(usize, &[(String, usize)])> {
    let mut i = 0;
    while i < t.len() {
        if matches!(t[i].0.as_str(), "{" | "(" | "[") {
            // A group at the top level that is not a module macro's body:
            // an item's body, an attribute, `macro_rules!` rules.
            i = skip_group(t, i);
            continue;
        }
        if matches(i) {
            match macro_body(t, i) {
                Some(body) if !under_cfg(t, i) => return Some((i, body)),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

pub fn macro_body(t: &[(String, usize)], at: usize) -> Option<&[(String, usize)]> {
    let [(_, _), (bang, _), (open, _), ..] = t.get(at..)? else {
        return None;
    };
    (bang == "!" && matches!(open.as_str(), "{" | "(" | "[")).then(|| group_body(t, at + 2))
}

/// Whether the macro path that ends at `t[name]` (`module`, `lunar::module`,
/// `::lunar::module`) has a `#[cfg(...)]` attribute,
/// or follows a `.` (a method-like position, no macro call).
pub fn under_cfg(t: &[(String, usize)], name: usize) -> bool {
    under_attr(t, name, &["cfg"])
}

/// Whether the path that ends at `t[name]` has an attribute named one of `names`
/// (`#[cfg(...)]`, `#[cfg_attr(...)]`), or follows a `.`.
pub fn under_attr(t: &[(String, usize)], name: usize, names: &[&str]) -> bool {
    let ident = |token: &str| token.starts_with(|c: char| c.is_alphabetic() || c == '_');
    let mut start = name;
    while start >= 2 && t[start - 1].0 == ":" && t[start - 2].0 == ":" {
        start -= 2;
        if start >= 1 && ident(&t[start - 1].0) {
            start -= 1;
        } else {
            break;
        }
    }
    if start >= 1 && t[start - 1].0 == "." {
        return true;
    }
    // Walk back over the attributes before the path.
    let mut end = start;
    while end >= 1 && t[end - 1].0 == "]" {
        let mut depth = 0usize;
        let mut open = end - 1;
        loop {
            match t[open].0.as_str() {
                "]" => depth += 1,
                "[" => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            if open == 0 {
                return false;
            }
            open -= 1;
        }
        if open == 0 || t[open - 1].0 != "#" {
            return false;
        }
        if t.get(open + 1)
            .is_some_and(|(token, _)| names.contains(&token.as_str()))
        {
            return true;
        }
        end = open - 1;
    }
    false
}

/// The tokens inside the group that opens at `t[open]`, without its
/// delimiters; up to the end when the group is not closed.
fn group_body(t: &[(String, usize)], open: usize) -> &[(String, usize)] {
    let end = skip_group(t, open);
    let closed = end > open + 1 && matches!(t[end - 1].0.as_str(), "}" | ")" | "]");
    let body_end = if closed { end - 1 } else { end };
    t.get(open + 1..body_end).unwrap_or(&[])
}

/// The keys of a module macro body `t` at nesting depth 0.
fn rust_key<'a>(body: &'a [(String, usize)], name: &str) -> Option<&'a [(String, usize)]> {
    rust_items(body).find_map(|item| match item {
        [(key, _), (colon, _), value @ ..] if key == name && colon == ":" => Some(value),
        _ => None,
    })
}

fn module_keys(file: &str, t: &[(String, usize)]) -> StatedModinfo {
    let mut stated = StatedModinfo::default();
    let mut i = 0;
    while i < t.len() {
        if matches!(t[i].0.as_str(), "{" | "(" | "[") {
            i = skip_group(t, i);
            continue;
        }
        let key = t[i].0.as_str();
        if i + 2 < t.len()
            && t[i + 1].0 == ":"
            && matches!(key, "license" | "authors" | "description")
        {
            let line = t[i].1;
            match key {
                "authors" if t[i + 2].0 == "[" => {
                    let authors: Option<Vec<String>> = group_body(t, i + 2)
                        .iter()
                        .map(|(token, _)| token.as_str())
                        .filter(|token| *token != ",")
                        .map(rust_string)
                        .collect();
                    stated.authors = Some(Stated::new(authors, file, line));
                    i = skip_group(t, i + 2);
                    continue;
                }
                "authors" => stated.authors = Some(Stated::new(None, file, line)),
                "license" => {
                    stated.license = Some(Stated::new(rust_string(&t[i + 2].0), file, line));
                }
                "description" => {
                    stated.description = Some(Stated::new(rust_string(&t[i + 2].0), file, line));
                }
                _ => {}
            }
        }
        i += 1;
    }
    stated
}

/// The contents of a plain Rust string literal without escapes.
fn rust_string(token: &str) -> Option<String> {
    let inner = token.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains('\\')).then(|| inner.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_rust_module_keys_override_the_defaults() {
        let text = "// SPDX-License-Identifier: GPL-2.0\nmacro_rules! m { () => { lunar::module! { license: \"X\" } } }\nlunar::module! {\n    type: M,\n    name: \"m\",\n    authors: [\"A\", \"B\"],\n    description: \"D\",\n    license: \"GPL v2\",\n    modinfo: [softdep = \"pre: x\"],\n}\n";
        let s = scan_rust("main.rs", text);
        assert_eq!(
            s.authors.as_ref().unwrap().value,
            Some(vec!["A".into(), "B".into()])
        );
        assert_eq!(s.authors.as_ref().unwrap().line, 6);
        assert_eq!(s.license.unwrap().value.as_deref(), Some("GPL v2"));
        assert_eq!(s.description.unwrap().value.as_deref(), Some("D"));

        let driver = scan_rust(
            "main.rs",
            "lunar::module_platform_driver! { type: D, name: \"d\", authors: [\"A\"], description: \"x\", license: \"GPL\" }",
        );
        assert_eq!(driver.license.unwrap().value.as_deref(), Some("GPL"));
        // The module name of a lunar module macro, read for the object name.
        assert_eq!(driver.name.unwrap().value.as_deref(), Some("d"));
        let name = s.name.unwrap();
        assert_eq!((name.value.as_deref(), name.line), (Some("m"), 5));
        assert_eq!(scan_rust("main.rs", "module! { name: \"m\" }").name, None);
        let method = scan_rust("main.rs", "fn f() { s.module!{} }");
        assert!(method.license.is_none());
    }

    #[test]
    fn rust_module_macros_count_at_the_top_level_only() {
        // Parenthesized and bracketed calls count.
        let paren = scan_rust("main.rs", "lunar::module!(type: M, license: \"GPL\");\n");
        assert_eq!(paren.license.unwrap().value.as_deref(), Some("GPL"));
        let bracket = scan_rust(
            "main.rs",
            "::lunar::module![type: M, license: \"GPL v2\"];\n",
        );
        assert_eq!(bracket.license.unwrap().value.as_deref(), Some("GPL v2"));
        // Inside a function or another macro's arguments, or under #[cfg]:
        // not the module's word.
        let text = "const S: &str = stringify!(lunar::module! { license: \"A\" });\nfn f() { lunar::module! { license: \"B\" } }\n#[cfg(CONFIG_X)]\n#[doc = \"x\"]\nlunar::module! { license: \"C\" }\n#[cfg_attr(CONFIG_X, allow(unused))]\nlunar::module! { license: \"D\" }\n";
        assert_eq!(
            scan_rust("main.rs", text).license.unwrap().value.as_deref(),
            Some("D")
        );
        // An unfinished macro does not panic.
        assert!(scan_rust("main.rs", "lunar::module! {").license.is_none());
        let open = scan_rust("main.rs", "lunar::module! { authors: [\"A\"");
        assert_eq!(open.authors.unwrap().value, Some(vec!["A".to_string()]));
        let open = scan_rust("main.rs", "lunar::module! { license:");
        assert!(open.license.is_none());
    }

    #[test]
    fn lunar_module_supplies_defaults_and_accepts_reordered_keys() {
        let text = r#"lunar::module! {
    description: "Demo",
    log_prefix: none,
    init: || { start() },
    name: "demo",
}"#;
        let stated = scan_rust("main.rs", text);
        assert_eq!(
            module_name(text).map(|(name, _)| name).as_deref(),
            Some("demo")
        );
        assert_eq!(
            stated.license.as_ref().unwrap().value.as_deref(),
            Some("GPL")
        );
        assert_eq!(
            stated.authors.as_ref().unwrap().value.as_deref(),
            Some(["LunarKernel Developers".to_string()].as_slice())
        );
        assert_eq!(
            stated.description.as_ref().unwrap().value.as_deref(),
            Some("Demo")
        );
        assert_eq!(
            stated,
            scan_rust("main.rs", &text.replace("none", "\"qs\""))
        );
    }
}
