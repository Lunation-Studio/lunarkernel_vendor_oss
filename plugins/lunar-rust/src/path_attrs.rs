// SPDX-License-Identifier: GPL-2.0

//! The `#[path = "..."]` attributes of a unit's Rust files, as lunar reads them for the rule
//! that a Rust module lives in the directory of its object. lunar keeps the normalization, the
//! exceptions and the judgment.

use crate::facts::{
    PathAttr,
    PathAttrFile,
    PathAttrs, //
};
use crate::lexer::{
    path_literal,
    tokens, //
};
use crate::unit::{
    self,
    Source, //
};

/// The `#[path]` attributes of every Rust file of `sources` outside `patches/`.
pub fn path_attrs(sources: &[Source]) -> PathAttrs {
    let files = unit::rust_sources(sources)
        .filter_map(|source| {
            let attrs: Vec<PathAttr> = path_attributes(&source.text)
                .into_iter()
                .map(|(line, target, module)| PathAttr {
                    line: unit::line_number(line),
                    target,
                    module,
                })
                .collect();
            (!attrs.is_empty()).then(|| PathAttrFile {
                path: source.path.clone(),
                attrs,
            })
        })
        .collect();
    PathAttrs { files }
}

/// The `path = "..."` items of the attributes of the Rust source `text`
/// (`#[path = ...]`, also inside `cfg_attr`), comments skipped: the line of
/// each, its path, and the name of the module it is attached to when a `mod`
/// item follows the attribute.
fn path_attributes(text: &str) -> Vec<(usize, String, Option<String>)> {
    let tokens = tokens(text);
    let word = |i: usize| tokens.get(i).map(|t| t.0.as_str());
    let mut found = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if word(i) != Some("#") {
            i += 1;
            continue;
        }
        let open = i + 1 + usize::from(word(i + 1) == Some("!"));
        if word(open) != Some("[") {
            i += 1;
            continue;
        }
        let mut depth = 0usize;
        let mut close = open;
        let mut paths = Vec::new();
        for (j, (token, line)) in tokens.iter().enumerate().skip(open) {
            match token.as_str() {
                "[" => depth += 1,
                "]" => {
                    depth -= 1;
                    if depth == 0 {
                        close = j;
                        break;
                    }
                }
                "path" if word(j + 1) == Some("=") => {
                    if let Some(Ok(path)) = word(j + 2).map(path_literal) {
                        paths.push((*line, path));
                    }
                }
                _ => {}
            }
        }
        // The item the attribute belongs to: skip further attributes and a visibility.
        let mut k = close + 1;
        loop {
            if word(k) == Some("#") && word(k + 1) == Some("[") {
                let mut depth = 0usize;
                while let Some(token) = word(k) {
                    k += 1;
                    match token {
                        "[" => depth += 1,
                        "]" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            } else if word(k) == Some("pub") {
                k += 1;
                if word(k) == Some("(") {
                    while word(k).is_some_and(|t| t != ")") {
                        k += 1;
                    }
                    k += 1;
                }
            } else {
                break;
            }
        }
        let module = (word(k) == Some("mod"))
            .then(|| word(k + 1).map(str::to_string))
            .flatten();
        found.extend(
            paths
                .into_iter()
                .map(|(line, path)| (line, path, module.clone())),
        );
        i = close + 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(usize, String, Option<String>)> {
        path_attributes(text)
    }

    fn row(line: usize, target: &str, module: Option<&str>) -> (usize, String, Option<String>) {
        (line, target.to_string(), module.map(str::to_string))
    }

    #[test]
    fn path_items_name_their_module_through_attributes_and_visibility() {
        let text = r##"#[path = "a/x.rs"]
mod x;
#[path = r"b.rs"]
#[cfg(CONFIG_B)]
pub(crate) mod b;
#[cfg_attr(CONFIG_C, path = "c1.rs")]
#[cfg_attr(not(CONFIG_C), path = "c2.rs")]
pub mod c;
#![path = "inner.rs"]
// #[path = "comment.rs"]
const S: &str = "#[path = \"string.rs\"]";
#[path = "no_module.rs"]
fn f() {}
"##;
        assert_eq!(
            read(text),
            [
                row(1, "a/x.rs", Some("x")),
                row(3, "b.rs", Some("b")),
                row(6, "c1.rs", Some("c")),
                row(7, "c2.rs", Some("c")),
                row(9, "inner.rs", None),
                row(12, "no_module.rs", None),
            ]
        );
    }

    #[test]
    fn files_without_path_items_are_left_out() {
        let sources = [
            Source {
                path: "main.rs".into(),
                text: "#[path = \"../x.rs\"]\nmod x;\n#[path = \"../x.rs\"]\nmod y;\n".into(),
            },
            Source {
                path: "plain.rs".into(),
                text: "mod z;\n".into(),
            },
            Source {
                path: "patches/p.rs".into(),
                text: "#[path = \"p.rs\"]\nmod p;\n".into(),
            },
        ];
        let found = path_attrs(&sources);
        assert_eq!(
            found.files,
            [PathAttrFile {
                path: "main.rs".into(),
                attrs: vec![
                    PathAttr {
                        line: 1,
                        target: "../x.rs".into(),
                        module: Some("x".into()),
                    },
                    PathAttr {
                        line: 3,
                        target: "../x.rs".into(),
                        module: Some("y".into()),
                    },
                ],
            }]
        );
    }
}
