// SPDX-License-Identifier: GPL-2.0

//! The C prototype of a native `#[lunar::export]`, derived from its Rust signature.
//!
//! The Rust signature is the source of truth. Each parameter type and the return type map to
//! a C type by fixed rules ([`Names::c_of`]): the scalars, the lunar argument adapters (`&Task`,
//! `Option<&Task>`, `OpaqueRef`, `ConstRef`, `&Object`, `&Shared`), raw pointers, `bindings::X`
//! (`struct X`) and the names the exporting Rust root defines (`struct X` gives `struct X`, an
//! alias `type X = ..` of a lunar adapter is transparent, any other alias is the C typedef
//! `X`). What the rules cannot name, such as a kernel typedef or a function pointer, needs
//! `#[c_type = ".."]` on the parameter or `#[c_return = ".."]` on the export. The C type then
//! maps back to the Rust type of the generated ABI assertion ([`Names::rust_of`]), so rustc
//! checks every argument adapter against the C prototype independently.

use std::collections::BTreeSet;

use crate::error::{
    Context,
    Result, //
};
use crate::facts::Names;
use crate::lexer::{
    is_ident,
    path_literal,
    tokens, //
};

/// `text` as the tokens of a Rust type joined by single spaces.
pub fn canonical_rust(text: &str) -> String {
    tokens(text)
        .into_iter()
        .map(|t| t.0)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A C type as written in `#[c_type]` or `#[c_return]`, normalized: its words separated by
/// single spaces, then its pointer stars, as in `const struct cpumask *` or `u32 **`.
pub fn c_text(text: &str) -> Result<String> {
    let spaced = text.replace('*', " * ");
    let mut words = Vec::new();
    let mut stars = 0;
    for word in spaced.split_whitespace() {
        if word == "*" {
            stars += 1;
        } else {
            ensure!(
                stars == 0 && is_ident(word) && word.is_ascii(),
                "invalid C type {text:?}: write words, then pointer stars"
            );
            words.push(word);
        }
    }
    ensure!(!words.is_empty(), "empty C type {text:?}");
    let mut result = words.join(" ");
    if stars > 0 {
        result.push(' ');
        result.push_str(&"*".repeat(stars));
    }
    Ok(result)
}

/// `inner *`, or `const inner *` for a const pointee. A const pointee must not itself be a
/// pointer: its qualifier would follow the star.
fn pointer(inner: &str, constant: bool) -> Result<String> {
    if inner.ends_with('*') {
        ensure!(
            !constant,
            "a const pointer to the pointer {inner} has no default C type; write #[c_type]"
        );
        return Ok(format!("{inner}*"));
    }
    ensure!(
        !(constant && inner.starts_with("const ")),
        "doubly const pointee {inner}"
    );
    Ok(if constant {
        format!("const {inner} *")
    } else {
        format!("{inner} *")
    })
}

/// A Rust type of an export signature, as far as the derivation reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ty {
    Unit,
    /// `&T` or `&mut T`, any lifetime.
    Ref(Box<Ty>),
    /// `*const T` or `*mut T`.
    Ptr {
        constant: bool,
        to: Box<Ty>,
    },
    /// A path, its generic type arguments (lifetimes dropped) on the last segment.
    Path {
        segments: Vec<String>,
        args: Vec<Ty>,
    },
    /// A function pointer type, which has no C name.
    Fn,
}

impl Ty {
    fn parse(words: &[String]) -> Result<Self> {
        let mut parser = Parser { t: words, i: 0 };
        let ty = parser.ty()?;
        ensure!(
            parser.i == words.len(),
            "unsupported Rust type {:?}",
            words.join(" ")
        );
        Ok(ty)
    }
}

struct Parser<'a> {
    t: &'a [String],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&str> {
        self.t.get(self.i).map(String::as_str)
    }

    fn eat(&mut self, word: &str) -> bool {
        let found = self.peek() == Some(word);
        if found {
            self.i += 1;
        }
        found
    }

    fn lifetime(&mut self) -> bool {
        let found = self.peek() == Some("'");
        if found {
            self.i += 2;
        }
        found
    }

    fn ty(&mut self) -> Result<Ty> {
        match self.peek().context("missing Rust type")? {
            "&" => {
                self.i += 1;
                self.lifetime();
                self.eat("mut");
                Ok(Ty::Ref(Box::new(self.ty()?)))
            }
            "*" => {
                self.i += 1;
                let constant = match self.peek() {
                    Some("const") => true,
                    Some("mut") => false,
                    _ => bail!("a raw pointer needs const or mut"),
                };
                self.i += 1;
                Ok(Ty::Ptr {
                    constant,
                    to: Box::new(self.ty()?),
                })
            }
            "(" => {
                self.i += 1;
                ensure!(self.eat(")"), "tuple types have no C type");
                Ok(Ty::Unit)
            }
            "unsafe" | "extern" | "fn" => self.function(),
            _ => self.path(),
        }
    }

    fn function(&mut self) -> Result<Ty> {
        self.eat("unsafe");
        if self.eat("extern") && self.peek().is_some_and(|w| w.starts_with('"')) {
            self.i += 1;
        }
        ensure!(self.eat("fn"), "malformed function pointer type");
        ensure!(self.peek() == Some("("), "malformed function pointer type");
        let mut depth = 0usize;
        while let Some(word) = self.t.get(self.i) {
            self.i += 1;
            match word.as_str() {
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        if self.peek() == Some("-") && self.t.get(self.i + 1).is_some_and(|w| w == ">") {
            self.i += 2;
            if !self.eat("!") {
                self.ty()?;
            }
        }
        Ok(Ty::Fn)
    }

    fn path(&mut self) -> Result<Ty> {
        let mut segments = Vec::new();
        if self.peek() == Some(":") {
            ensure!(
                self.t.get(self.i + 1).is_some_and(|w| w == ":"),
                "malformed path"
            );
            self.i += 2;
        }
        loop {
            let word = self.peek().context("missing path segment")?;
            ensure!(is_ident(word), "unsupported Rust type token {word:?}");
            segments.push(word.to_string());
            self.i += 1;
            if self.peek() == Some(":") && self.t.get(self.i + 1).is_some_and(|w| w == ":") {
                self.i += 2;
            } else {
                break;
            }
        }
        let mut args = Vec::new();
        if self.eat("<") {
            loop {
                if !self.lifetime() {
                    args.push(self.ty()?);
                }
                if self.eat(">") {
                    break;
                }
                ensure!(self.eat(","), "malformed generic arguments");
                if self.eat(">") {
                    break;
                }
            }
        }
        Ok(Ty::Path { segments, args })
    }
}

/// What a path names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// A complete C type.
    C(String),
    Task,
    Object(Ty),
    Shared(Ty),
    OpaqueRef(Ty),
    ConstRef(Ty),
    Option(Ty),
    /// A transparent alias of the feature: its right-hand side.
    Alias(Ty),
}

const SCALARS: &[(&str, &str)] = &[
    ("bool", "bool"),
    ("i8", "s8"),
    ("u8", "u8"),
    ("i16", "s16"),
    ("u16", "u16"),
    ("i32", "int"),
    ("u32", "unsigned int"),
    ("i64", "s64"),
    ("u64", "u64"),
    ("isize", "long"),
    ("usize", "unsigned long"),
    ("c_char", "char"),
    ("c_int", "int"),
    ("c_uint", "unsigned int"),
    ("c_long", "long"),
    ("c_ulong", "unsigned long"),
    ("c_void", "void"),
];

/// The roots of paths into the Rust standard and kernel crates.
const CRATES: &[&str] = &["lunar", "lunar_core", "kernel", "core", "std"];

impl Names {
    /// The names of the Rust root `root` and the module files it reaches with `mod` and
    /// literal `include!`, each read with `read` (`None` for a file that is not there), plus
    /// the struct tags `bindgen` (the types that `[rust.bindgen]` generates).
    pub fn of_root_with(
        root: &str,
        bindgen: &[String],
        mut read: impl FnMut(&str) -> Option<String>,
    ) -> Self {
        let mut names = Self::default();
        names.structs.extend(bindgen.iter().cloned());
        let mut queue = vec![(root.to_string(), true)];
        let mut seen = BTreeSet::new();
        while let Some((file, mod_rs)) = queue.pop() {
            if !seen.insert(file.clone()) {
                continue;
            }
            let Some(text) = read(&file) else {
                // A missing module file is rustc's to report.
                continue;
            };
            let parent = file.rsplit_once('/').map_or("", |(d, _)| d).to_string();
            let children = if mod_rs || file.ends_with("/mod.rs") || file == "mod.rs" {
                parent.clone()
            } else {
                file.trim_end_matches(".rs").to_string()
            };
            for (module, own) in names.read(&text, &parent, &children) {
                if let Some(module) = normalize(&module) {
                    queue.push((module, own));
                }
            }
        }
        names
    }

    /// The names of a single source text, for tests.
    #[cfg(test)]
    pub fn of_text(text: &str, bindgen: &[&str]) -> Self {
        let mut names = Self::default();
        names.structs.extend(bindgen.iter().map(|s| s.to_string()));
        names.read(text, "", "");
        names
    }

    /// Reads the module-level definitions of `text`, a file in the directory `parent` whose
    /// child modules live in `children`; returns the module files it reaches, each with
    /// whether its children live beside it (a `mod.rs` or a `#[path]` target).
    fn read(&mut self, text: &str, parent: &str, children: &str) -> Vec<(String, bool)> {
        let t: Vec<String> = tokens(text).into_iter().map(|t| t.0).collect();
        let mut reached = Vec::new();
        // The open brackets; `Some(name)` for the brace of an inline module.
        let mut stack: Vec<Option<String>> = Vec::new();
        let mut path_attr: Option<String> = None;
        let mut i = 0;
        while i < t.len() {
            let module_level = stack.iter().all(Option::is_some);
            let inline: Vec<&str> = stack.iter().flatten().map(String::as_str).collect();
            let word = t[i].as_str();
            match word {
                "#" if module_level && t.get(i + 1).is_some_and(|w| w == "[") => {
                    let end = close(&t, i + 1);
                    if t.get(i + 2).is_some_and(|w| w == "path")
                        && t.get(i + 3).is_some_and(|w| w == "=")
                        && end == i + 5
                    {
                        path_attr = path_literal(&t[i + 4]).ok();
                    }
                    i = end + 1;
                    continue;
                }
                "(" | "[" | "{" => {
                    stack.push(None);
                    path_attr = None;
                }
                ")" | "]" | "}" => {
                    stack.pop();
                    path_attr = None;
                }
                ";" => path_attr = None,
                "mod" if module_level && t.get(i + 1).is_some_and(|w| is_ident(w)) => {
                    let name = t[i + 1].clone();
                    match t.get(i + 2).map(String::as_str) {
                        Some(";") => {
                            let base = join(children, &inline.join("/"));
                            match path_attr.take() {
                                Some(target) => {
                                    // Outside inline modules, relative to the file's directory.
                                    // A #[path] file owns its directory, like a mod.rs.
                                    let from = if inline.is_empty() { parent } else { &base };
                                    reached.push((join(from, &target), true));
                                }
                                None => {
                                    reached.push((join(&base, &format!("{name}.rs")), false));
                                    reached.push((join(&base, &format!("{name}/mod.rs")), true));
                                }
                            }
                            i += 3;
                            continue;
                        }
                        Some("{") => {
                            stack.push(Some(name));
                            path_attr = None;
                            i += 3;
                            continue;
                        }
                        _ => {}
                    }
                }
                "include"
                    if t.get(i + 1).is_some_and(|w| w == "!")
                        && t.get(i + 2).is_some_and(|w| w == "(")
                        && t.get(i + 4).is_some_and(|w| w == ")") =>
                {
                    if let Ok(target) = path_literal(&t[i + 3]) {
                        reached.push((join(parent, &target), false));
                    }
                }
                "struct" if module_level && t.get(i + 1).is_some_and(|w| is_ident(w)) => {
                    self.structs.insert(t[i + 1].clone());
                }
                "type" if module_level && t.get(i + 1).is_some_and(|w| is_ident(w)) => {
                    let name = t[i + 1].clone();
                    let mut j = i + 2;
                    if t.get(j).is_some_and(|w| w == "<") {
                        while j < t.len() && t[j] != ">" {
                            j += 1;
                        }
                        j += 1;
                    }
                    if t.get(j).is_some_and(|w| w == "=") {
                        let end = statement_end(&t, j + 1);
                        self.aliases
                            .entry(name)
                            .or_default()
                            .insert(t[j + 1..end].to_vec());
                        i = end + 1;
                        continue;
                    }
                }
                "use" if module_level => {
                    let end = statement_end(&t, i + 1);
                    self.use_tree(&t[i + 1..end], &[]);
                    i = end + 1;
                    continue;
                }
                _ => {}
            }
            i += 1;
        }
        reached
    }

    /// Records the imports of a use tree `t` below the path `prefix`.
    fn use_tree(&mut self, t: &[String], prefix: &[String]) {
        let mut path = prefix.to_vec();
        let mut i = 0;
        if t.first().is_some_and(|w| w == ":") && t.get(1).is_some_and(|w| w == ":") {
            i = 2;
        }
        while i < t.len() {
            let word = t[i].as_str();
            if word == "{" {
                let end = close(t, i);
                for item in split_commas(&t[i + 1..end.min(t.len())]) {
                    self.use_tree(item, &path);
                }
                return;
            }
            if word == "*" || !is_ident(word) {
                return;
            }
            if word == "self" && i + 1 >= t.len() {
                // `a::{self}` imports `a`.
                if let Some(last) = path.last().cloned() {
                    self.uses.entry(last).or_default().insert(path.clone());
                }
                return;
            }
            path.push(word.to_string());
            i += 1;
            match t.get(i).map(String::as_str) {
                Some(":") if t.get(i + 1).is_some_and(|w| w == ":") => i += 2,
                Some("as") => {
                    if let Some(alias) = t.get(i + 1).filter(|w| is_ident(w) && *w != "_") {
                        if path.last().is_some_and(|w| w == "self") {
                            path.pop();
                        }
                        self.uses.entry(alias.clone()).or_default().insert(path);
                    }
                    return;
                }
                None => {
                    let last = path.last().cloned().expect("pushed");
                    self.uses.entry(last).or_default().insert(path);
                    return;
                }
                _ => return,
            }
        }
    }

    /// Whether `name` is a C struct tag of the feature: a Rust `struct` of the root or a
    /// bindgen type.
    fn is_struct(&self, name: &str) -> bool {
        self.structs.contains(name)
    }

    /// Whether `name` is a C typedef name of the feature: an alias of the root that is not
    /// a transparent alias of a lunar adapter.
    fn is_typedef(&self, name: &str) -> bool {
        self.aliases.contains_key(name)
            && !self.is_struct(name)
            && matches!(self.alias(name, 0), Ok(None))
    }

    /// The right-hand side of the alias `name` when it is transparent (a lunar adapter);
    /// `None` when it is a C typedef name.
    fn alias(&self, name: &str, depth: usize) -> Result<Option<Ty>> {
        let rhs = self.aliases.get(name).context("not an alias")?;
        let [rhs] = rhs.iter().collect::<Vec<_>>()[..] else {
            bail!("{name} has several definitions in the Rust root; write #[c_type]");
        };
        let ty = match Ty::parse(rhs) {
            Ok(ty) => ty,
            Err(_) => return Ok(None),
        };
        Ok(self.adapter(&ty, depth + 1).then_some(ty))
    }

    /// Whether `ty` is a lunar argument adapter or a reference, which an alias passes on.
    fn adapter(&self, ty: &Ty, depth: usize) -> bool {
        match ty {
            Ty::Ref(_) => true,
            Ty::Path { segments, args } => match self.kind(segments, args, depth) {
                Ok(Kind::Option(inner)) => matches!(inner, Ty::Ref(_)),
                Ok(Kind::C(_)) | Err(_) => false,
                Ok(_) => true,
            },
            _ => false,
        }
    }

    /// The C type of the Rust type `rust` (tokens joined by spaces).
    pub fn c_of(&self, rust: &str) -> Result<String> {
        if rust.is_empty() {
            return Ok("void".into());
        }
        let words: Vec<String> = rust.split(' ').map(str::to_string).collect();
        self.c(&Ty::parse(&words)?, 0).with_context(|| {
            format!("cannot derive the C type of {rust}; write #[c_type = \"..\"] (#[c_return] for the return type)")
        })
    }

    fn c(&self, ty: &Ty, depth: usize) -> Result<String> {
        ensure!(depth < 16, "type alias loop");
        match ty {
            Ty::Unit => Ok("void".into()),
            Ty::Fn => bail!("a function pointer has no C type name"),
            Ty::Ptr { constant, to } => pointer(&self.c(to, depth + 1)?, *constant),
            Ty::Ref(to) => {
                let Ty::Path { segments, args } = to.as_ref() else {
                    bail!("a reference to a non-path type");
                };
                match self.kind(segments, args, depth + 1)? {
                    Kind::Task => Ok("struct task_struct *".into()),
                    Kind::Object(inner) | Kind::Shared(inner) => {
                        pointer(&self.c(&inner, depth + 1)?, false)
                    }
                    Kind::Alias(rhs) => self.c(&Ty::Ref(Box::new(rhs)), depth + 1),
                    _ => bail!("references are &Task, &Object<T> and &Shared<T>"),
                }
            }
            Ty::Path { segments, args } => match self.kind(segments, args, depth + 1)? {
                Kind::C(c) => Ok(c),
                Kind::OpaqueRef(inner) => pointer(&self.c(&inner, depth + 1)?, false),
                Kind::ConstRef(inner) => pointer(&self.c(&inner, depth + 1)?, true),
                Kind::Option(inner) => match &inner {
                    Ty::Ref(_) => self.c(&inner, depth + 1),
                    _ => bail!(
                        "an Option has a C type only around a reference; name a nullable callback by its C typedef alias"
                    ),
                },
                Kind::Alias(rhs) => self.c(&rhs, depth + 1),
                Kind::Task | Kind::Object(_) | Kind::Shared(_) => {
                    bail!("a Task, Object or Shared argument is passed by reference")
                }
            },
        }
    }

    /// What the path `segments` with the generic type arguments `args` names.
    fn kind(&self, segments: &[String], args: &[Ty], depth: usize) -> Result<Kind> {
        ensure!(depth < 16, "type alias loop");
        let last = segments.last().context("empty path")?.as_str();
        let plain = || -> Result<()> {
            ensure!(args.is_empty(), "{last} takes no generic arguments");
            Ok(())
        };
        let one = || -> Result<Ty> {
            match args {
                [only] => Ok(only.clone()),
                _ => bail!("{last} takes one type argument"),
            }
        };
        let builtin = |name: &str| -> Result<Option<Kind>> {
            if let Some((_, c)) = SCALARS.iter().find(|(rust, _)| *rust == name) {
                plain()?;
                return Ok(Some(Kind::C((*c).into())));
            }
            Ok(Some(match name {
                "Task" => {
                    plain()?;
                    Kind::Task
                }
                "Object" => Kind::Object(one()?),
                "Shared" => Kind::Shared(one()?),
                "OpaqueRef" => Kind::OpaqueRef(one()?),
                "ConstRef" => Kind::ConstRef(one()?),
                "Option" => Kind::Option(one()?),
                _ => return Ok(None),
            }))
        };
        let bindings = match segments {
            [.., module, _] if matches!(module.as_str(), "bindings" | "b") => Some(module),
            _ => None,
        };
        if let Some(module) = bindings {
            plain()?;
            ensure!(
                !last.ends_with("_t"),
                "{module}::{last} looks like a C typedef, which bindings::X does not name"
            );
            return Ok(Kind::C(format!("struct {last}")));
        }
        if let [only] = segments {
            if SCALARS.iter().any(|(rust, _)| rust == only) {
                return Ok(builtin(only)?.expect("a scalar"));
            }
            if let Some(kind) = self.feature(only, args, depth)? {
                return Ok(kind);
            }
            if let Some(paths) = self.uses.get(only.as_str()) {
                let mut kinds = BTreeSet::new();
                for path in paths {
                    ensure!(path.as_slice() != segments, "{only} imports itself");
                    kinds.insert(format!("{:?}", self.kind(path, args, depth + 1)?));
                }
                ensure!(
                    kinds.len() == 1,
                    "{only} is imported from several paths; write #[c_type]"
                );
                let path = paths.iter().next().expect("one import");
                return self.kind(path, args, depth + 1);
            }
            if let Some(kind) = builtin(only)? {
                return Ok(kind);
            }
            bail!("unknown Rust type {only}");
        }
        let first = segments[0].as_str();
        if CRATES.contains(&first) {
            return builtin(last)?
                .with_context(|| format!("{} has no default C type", segments.join("::")));
        }
        let imported = match self.uses.get(first) {
            Some(paths) if !matches!(first, "crate" | "self" | "super") => {
                match paths.iter().collect::<Vec<_>>()[..] {
                    [path] if path.as_slice() != &segments[..1] => Some(path),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(path) = imported {
            let mut full = path.clone();
            full.extend(segments[1..].iter().cloned());
            return self.kind(&full, args, depth + 1);
        }
        self.feature(last, args, depth)?
            .with_context(|| format!("unknown Rust type {}", segments.join("::")))
    }

    /// What the name `name` of the feature names, if the root defines it.
    fn feature(&self, name: &str, args: &[Ty], depth: usize) -> Result<Option<Kind>> {
        let is_struct = self.is_struct(name);
        let is_alias = self.aliases.contains_key(name);
        ensure!(
            !(is_struct && is_alias),
            "{name} is both a struct and an alias in the Rust root; write #[c_type]"
        );
        if is_struct {
            ensure!(args.is_empty(), "{name} takes no generic arguments");
            return Ok(Some(Kind::C(format!("struct {name}"))));
        }
        if !is_alias {
            return Ok(None);
        }
        Ok(Some(match self.alias(name, depth)? {
            Some(rhs) => {
                ensure!(
                    args.is_empty(),
                    "the alias {name} takes no generic type arguments"
                );
                Kind::Alias(rhs)
            }
            None => {
                ensure!(args.is_empty(), "{name} takes no generic arguments");
                Kind::C(name.to_string())
            }
        }))
    }

    /// The Rust type of the C type `c` (normalized by [`c_text`]) in the generated ABI
    /// assertion. This is deliberately a table, not a C parser: the scalars and typedefs
    /// audited on both supported arm64 kernels, any struct tag (the feature's own as
    /// `crate::ffi::X`, a kernel one as `lunar::bindings::X`) and the feature's own typedef
    /// names (`crate::ffi::X`). Pointer identity is never erased; unknown types are errors.
    pub fn rust_of(&self, c: &str) -> Result<String> {
        let stars = c
            .chars()
            .rev()
            .take_while(|ch| matches!(ch, '*' | ' '))
            .filter(|ch| *ch == '*')
            .count();
        let base = c.trim_end_matches(['*', ' ']);
        let (constant, base) = match base.strip_prefix("const ") {
            Some(base) => (true, base),
            None => (false, base),
        };
        let mut rust = self.rust_base(base)?;
        ensure!(
            !constant || stars > 0,
            "const {base} is a const value, not a type of an export"
        );
        for level in 0..stars {
            let qualifier = if constant && level == 0 {
                "const"
            } else {
                "mut"
            };
            rust = format!("*{qualifier} {rust}");
        }
        Ok(rust)
    }

    fn rust_base(&self, c: &str) -> Result<String> {
        Ok(match c {
            "void" => "core::ffi::c_void".into(),
            "bool" => "bool".into(),
            "int" | "s32" => "i32".into(),
            "unsigned int" | "u32" => "u32".into(),
            "u8" => "u8".into(),
            "s8" => "i8".into(),
            "char" => "kernel::ffi::c_char".into(),
            "u16" => "u16".into(),
            "s16" => "i16".into(),
            "u64" | "unsigned long long" => "u64".into(),
            "s64" | "long long" => "i64".into(),
            "long" => "kernel::ffi::c_long".into(),
            "unsigned long" => "kernel::ffi::c_ulong".into(),
            "cpumask_t" => "lunar::bindings::cpumask".into(),
            c => {
                if let Some(tag) = c.strip_prefix("struct ").filter(|tag| is_ident(tag)) {
                    if KERNEL_STRUCTS.contains(&tag) || !self.is_struct(tag) {
                        format!("lunar::bindings::{tag}")
                    } else {
                        format!("crate::ffi::{tag}")
                    }
                } else if is_ident(c) && self.is_typedef(c) {
                    format!("crate::ffi::{c}")
                } else {
                    bail!("native export: unknown C type {c:?}")
                }
            }
        })
    }
}

/// The kernel structs whose tag always means the kernel's, even if a feature names one.
const KERNEL_STRUCTS: &[&str] = &[
    "task_struct",
    "sched_entity",
    "cpumask",
    "rq",
    "walt_related_thread_group",
    "cpufreq_policy",
    "cgroup_subsys_state",
    "notifier_block",
    "mutex",
    "list_head",
    "hrtimer",
    "workqueue_struct",
];

/// The index of the bracket that closes the one at `open`.
fn close(t: &[String], open: usize) -> usize {
    let mut depth = 0usize;
    for (at, word) in t.iter().enumerate().skip(open) {
        match word.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    t.len()
}

/// The index of the `;` that ends the statement from `from`, outside brackets.
fn statement_end(t: &[String], from: usize) -> usize {
    let mut i = from;
    while i < t.len() {
        match t[i].as_str() {
            ";" => return i,
            "(" | "[" | "{" => i = close(t, i),
            _ => {}
        }
        i += 1;
    }
    t.len()
}

/// The comma-separated items of `t`, outside brackets.
fn split_commas(t: &[String]) -> Vec<&[String]> {
    let mut items = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < t.len() {
        match t[i].as_str() {
            "," => {
                items.push(&t[start..i]);
                start = i + 1;
            }
            "(" | "[" | "{" => i = close(t, i),
            _ => {}
        }
        i += 1;
    }
    if start < t.len() {
        items.push(&t[start..]);
    }
    items
}

fn join(dir: &str, rest: &str) -> String {
    match (dir.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_string(),
        (_, true) => dir.to_string(),
        _ => format!("{dir}/{rest}"),
    }
}

/// `path` with `.` and `..` resolved; `None` when it leaves the feature directory.
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}
