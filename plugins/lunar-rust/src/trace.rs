// SPDX-License-Identifier: GPL-2.0

//! The source rules of declared trace events (`trace_system!` and `#[trace_event]`): the
//! declarations of a file parse as lunar generates its trace events from them. lunar generates
//! the C; the unsafe gate reports a declaration that does not parse.

use std::collections::BTreeSet;

use crate::error::{
    Context,
    Result, //
};
use crate::facts::{
    TraceArgument,
    TraceDecls,
    TraceEvent,
    TraceField,
    TraceFieldKind,
    TraceFile,
    TraceParse,
    TraceSystem, //
};
use crate::lexer::{
    matching,
    path_literal,
    tokens, //
};
use crate::unit::{
    self,
    Source, //
};

#[derive(Clone, Debug)]
pub struct Argument {
    pub name: String,
    pub rust: String,
    pub c: String,
    pub raw: String,
    pub readers: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Scalar(String),
    Array(String, usize),
    String,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub source: String,
    pub kind: Kind,
}

#[derive(Debug)]
pub struct Event {
    pub name: String,
    pub args: Vec<Argument>,
    pub fields: Vec<Field>,
    pub print: String,
}

#[derive(Debug)]
pub struct System {
    pub name: String,
    pub headers: Vec<String>,
    pub events: Vec<Event>,
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && !s.as_bytes()[0].is_ascii_digit()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn scalar(s: &str) -> Result<(&'static str, &'static str)> {
    Ok(match s {
        "bool" => ("bool", "bool"),
        "s8" => ("i8", "signed char"),
        "u8" => ("u8", "unsigned char"),
        "s16" | "short" => ("i16", "short"),
        "u16" | "unsigned short" => ("u16", "unsigned short"),
        "pid_t" | "int" | "s32" => ("i32", "int"),
        "u32" | "unsigned int" => ("u32", "unsigned int"),
        "long" => ("isize", "long"),
        "unsigned long" => ("usize", "unsigned long"),
        "u64" | "unsigned long long" => ("u64", "unsigned long long"),
        "s64" | "long long" => ("i64", "long long"),
        _ => bail!("trace event: unsupported C field type {s:?}"),
    })
}

/// Whether the Rust type `rust` borrows a `lunar::cpumask::Cpumask`: `Some(true)` for an
/// `Option` of the borrow, which passes `None` as NULL.
fn cpumask(rust: &str) -> Option<bool> {
    let (inner, nullable) = match rust
        .strip_prefix("Option<")
        .and_then(|inner| inner.strip_suffix('>'))
    {
        Some(inner) => (inner, true),
        None => (rust, false),
    };
    matches!(
        inner.strip_prefix('&')?,
        "Cpumask" | "cpumask::Cpumask" | "lunar::cpumask::Cpumask"
    )
    .then_some(nullable)
}

type Compatibility = (String, String, String);

#[derive(Clone, Copy)]
struct Parser<'a> {
    tokens: &'a [(String, usize)],
    i: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [(String, usize)]) -> Self {
        Self { tokens, i: 0 }
    }

    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.i).map(|token| token.0.as_str())
    }

    fn at(&self, words: &[&str]) -> bool {
        self.tokens
            .get(self.i..self.i + words.len())
            .is_some_and(|tokens| {
                tokens
                    .iter()
                    .zip(words)
                    .all(|(token, word)| token.0 == *word)
            })
    }

    fn take(&mut self) -> Result<&'a str> {
        let token = self.peek().context("incomplete trace declaration")?;
        self.i += 1;
        Ok(token)
    }

    fn eat(&mut self, word: &str) -> bool {
        if self.peek() == Some(word) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, word: &str) -> Result<()> {
        let got = self.take()?;
        ensure!(
            got == word,
            "trace declaration: expected {word:?}, got {got:?}"
        );
        Ok(())
    }

    fn name(&mut self) -> Result<String> {
        let name = self.take()?;
        ensure!(
            ident(name),
            "trace declaration: expected identifier, got {name:?}"
        );
        Ok(name.into())
    }

    fn literal(&mut self) -> Result<String> {
        path_literal(self.take()?)
    }

    fn group(&mut self, open: &str, close: &str) -> Result<Self> {
        self.expect(open)?;
        let end = matching(self.tokens, self.i - 1);
        ensure!(
            self.tokens.get(end).is_some_and(|token| token.0 == close),
            "trace declaration: missing {close}"
        );
        let group = Self::new(&self.tokens[self.i..end]);
        self.i = end + 1;
        Ok(group)
    }

    fn end(&self) -> Result<()> {
        ensure!(
            self.peek().is_none(),
            "unexpected tokens in trace declaration"
        );
        Ok(())
    }

    fn lunar_name(&mut self, name: &str) -> bool {
        for path in [
            &[":", ":", "lunar", ":", ":", name][..],
            &["lunar", ":", ":", name],
            &[name],
        ] {
            if self.at(path) {
                self.i += path.len();
                return true;
            }
        }
        false
    }

    fn rust_type(&mut self) -> Result<String> {
        let start = self.i;
        let mut angles = 0usize;
        while let Some(token) = self.peek() {
            match token {
                "," if angles == 0 => break,
                "<" => angles += 1,
                ">" if angles != 0 && self.tokens[self.i - 1].0 != "-" => angles -= 1,
                "(" | "[" | "{" => {
                    let end = matching(self.tokens, self.i);
                    ensure!(
                        end < self.tokens.len(),
                        "unclosed group in trace parameter type"
                    );
                    self.i = end + 1;
                    continue;
                }
                _ => {}
            }
            self.i += 1;
        }
        ensure!(
            self.i != start && angles == 0,
            "trace argument needs a Rust type"
        );
        Ok(self.tokens[start..self.i]
            .iter()
            .map(|token| token.0.as_str())
            .collect())
    }

    fn reader(&mut self) -> Result<(Field, String, String)> {
        let name = self.name()?;
        self.expect(":")?;
        let ty = self.literal()?;
        scalar(&ty)?;
        self.expect("=")?;
        let reader = self.name()?;
        self.expect("(")?;
        let arg = self.name()?;
        let mut path = Vec::new();
        while self.eat(",") {
            path.push(self.name()?);
        }
        self.expect(")")?;
        self.end()?;
        let source = match (reader.as_str(), path.as_slice()) {
            ("member", [field]) => format!("{arg}->{field}"),
            ("bits", []) => format!("{arg}->bits[0]"),
            ("bits", [field]) => format!("{arg}->{field}->bits[0]"),
            ("nullable", [leaf]) => format!("{arg} ? {arg}->{leaf} : -1"),
            ("nullable", [field, leaf]) => format!("{arg}->{field} ? {arg}->{field}->{leaf} : -1"),
            _ => bail!(
                "trace reader requires member(arg, field), bits(arg[, field]) or nullable(arg[, field], leaf)"
            ),
        };
        let proof = std::iter::once(reader)
            .chain(path)
            .collect::<Vec<_>>()
            .join(":");
        Ok((
            Field {
                name,
                source,
                kind: Kind::Scalar(ty),
            },
            arg,
            proof,
        ))
    }

    fn parameter(
        &mut self,
        fields: &mut Vec<Field>,
        compat: &mut Vec<Compatibility>,
    ) -> Result<Argument> {
        let (mut c_type, mut fmt, mut rename) = (None, None, None);
        let mut readers = Vec::new();
        while self.eat("#") {
            let mut attr = self.group("[", "]")?;
            let key = attr.take()?;
            match key {
                "c_type" if c_type.is_none() => {
                    attr.expect("=")?;
                    c_type = Some(attr.literal()?);
                }
                "fmt" if fmt.is_none() => {
                    attr.expect("=")?;
                    fmt = Some(attr.literal()?);
                }
                "field" if rename.is_none() && attr.eat("=") => {
                    rename = Some(attr.literal()?);
                }
                "field" if rename.is_none() => readers.push(attr.group("(", ")")?.reader()?),
                _ => bail!("unknown or duplicate trace parameter attribute {key:?}"),
            }
            attr.end()?;
        }
        let name = self.name()?;
        self.expect(":")?;
        let rust = self.rust_type()?;
        if !readers.is_empty() {
            ensure!(
                rename.is_none() && fmt.is_none(),
                "trace reader parameters cannot use a rename or fmt attribute"
            );
            let c = c_type.context("trace reader parameters require #[c_type = \"...\"]")?;
            let base = c.strip_prefix("const ").unwrap_or(&c);
            ensure!(
                base.strip_prefix("struct ")
                    .and_then(|tag| tag.strip_suffix(" *"))
                    .is_some_and(ident),
                "trace pointer type must be [const] struct <tag> *"
            );
            let raw = format!(
                "<{} as lunar::trace::Argument>::Raw",
                rust.replace("'_", "'static")
            );
            let mut proofs = Vec::new();
            for (field, arg, proof) in readers {
                ensure!(
                    arg == name,
                    "trace reader must use the parameter it annotates"
                );
                fields.push(field);
                proofs.push(proof);
            }
            return Ok(Argument {
                name,
                rust,
                c,
                raw,
                readers: proofs,
            });
        }

        let field = rename.unwrap_or_else(|| name.clone());
        ensure!(ident(&field), "invalid trace field name {field:?}");
        if let Some(nullable) = cpumask(&rust) {
            // The record keeps the first word of the mask, as `cpumask_bits(mask)[0]` in C.
            let ty = c_type.unwrap_or_else(|| "unsigned long".into());
            ensure!(
                matches!(ty.as_str(), "unsigned long" | "unsigned int"),
                "trace cpumask {name} records unsigned long or unsigned int, not {ty:?}"
            );
            ensure!(fmt.is_none(), "unsupported printk compatibility exception");
            let source = if nullable {
                format!("{name} ? cpumask_bits({name})[0] : 0")
            } else {
                format!("cpumask_bits({name})[0]")
            };
            fields.push(Field {
                name: field,
                source,
                kind: Kind::Scalar(ty),
            });
            return Ok(Argument {
                name,
                rust,
                c: "const struct cpumask *".into(),
                raw: "*const lunar::bindings::cpumask".into(),
                readers: Vec::new(),
            });
        }
        if let Some((element, length)) = rust
            .strip_prefix("&[")
            .and_then(|ty| ty.strip_suffix(']'))
            .and_then(|ty| ty.split_once(';'))
            .filter(|(element, _)| *element != "u8")
        {
            let length: usize = length
                .parse()
                .context("trace array length must be a decimal integer")?;
            ensure!(
                (1..=4096).contains(&length),
                "trace arrays require [{element}; 1..4096]"
            );
            let ty = match c_type {
                Some(ty) => ty,
                None => match element {
                    "u16" => "u16",
                    "i16" => "s16",
                    "u32" => "u32",
                    "i32" => "int",
                    "u64" => "u64",
                    "i64" => "s64",
                    "usize" => "unsigned long",
                    "isize" => "long",
                    _ => bail!("trace parameter {name}: unsupported array element {element}"),
                }
                .into(),
            };
            let (required, c) = scalar(&ty)?;
            ensure!(
                element == required,
                "trace {name}: C element type requires {required}, got {element}"
            );
            ensure!(fmt.is_none(), "unsupported printk compatibility exception");
            fields.push(Field {
                name: field,
                source: name.clone(),
                kind: Kind::Array(ty, length),
            });
            return Ok(Argument {
                name,
                rust,
                c: format!("const {c} *"),
                raw: format!("*const {required}"),
                readers: Vec::new(),
            });
        }
        let kind = if let Some(ty) = c_type {
            Kind::Scalar(ty)
        } else if let Some(length) = rust
            .strip_prefix("&[u8;")
            .and_then(|ty| ty.strip_suffix(']'))
        {
            let length: usize = length
                .parse()
                .context("trace array length must be a decimal integer")?;
            ensure!(
                (1..=4096).contains(&length),
                "trace arrays require char[1..4096]"
            );
            Kind::Array("char".into(), length)
        } else if rust == "&core::ffi::CStr" {
            Kind::String
        } else {
            let ty = match rust.as_str() {
                "bool" => "bool",
                "i32" => "int",
                "u32" => "u32",
                "u64" => "u64",
                "usize" => "unsigned long",
                "i64" => "long long",
                _ => bail!(
                    "trace parameter {name} has no default C type for {rust}; add #[c_type = \"...\"]"
                ),
            };
            Kind::Scalar(ty.into())
        };
        let (c, raw) = match &kind {
            Kind::Scalar(ty) => {
                let (required, c) = scalar(ty)?;
                ensure!(
                    rust == required,
                    "trace {name}: C field requires {required}, got {rust}"
                );
                (c, required)
            }
            Kind::Array(..) | Kind::String => ("const char *", "*const lunar::ffi::c_char"),
        };
        if let Some(fmt) = fmt {
            let ty = match &kind {
                Kind::Scalar(ty) => ty,
                _ => bail!("unsupported printk compatibility exception"),
            };
            ensure!(
                matches!(
                    (rust.as_str(), fmt.as_str()),
                    ("i32", "%x" | "%u") | ("u32", "%d") | ("bool", "%u")
                ),
                "unsupported printk compatibility exception"
            );
            compat.push((field.clone(), ty.clone(), fmt));
        }
        fields.push(Field {
            name: field,
            source: name.clone(),
            kind,
        });
        Ok(Argument {
            name,
            rust,
            c: c.into(),
            raw: raw.into(),
            readers: Vec::new(),
        })
    }

    /// The events of one `#[trace_event]` function: itself, or with `events(..)` the events of
    /// its class, which share its prototype, record and print.
    fn event(&mut self, mut attr: Self) -> Result<Vec<Event>> {
        let (mut print, mut order, mut events) = (None, None, None);
        if attr.eat("(") {
            while !attr.eat(")") {
                match attr.take()? {
                    "fields" if order.is_none() => {
                        let mut names = attr.group("(", ")")?;
                        order = Some(names.list(Self::name)?);
                    }
                    "events" if events.is_none() => {
                        let mut names = attr.group("(", ")")?;
                        events = Some(names.list(Self::name)?);
                    }
                    "print" if print.is_none() => {
                        attr.expect("=")?;
                        print = Some(attr.literal()?);
                    }
                    option => bail!("unknown or duplicate trace_event option {option:?}"),
                }
                if !attr.eat(",") {
                    attr.expect(")")?;
                    break;
                }
            }
        }
        attr.end()?;
        if self.eat("pub") {
            self.expect("(")?;
            self.expect("crate")?;
            self.expect(")")?;
        }
        self.expect("fn")?;
        let name = self.name()?;
        let mut params = self.group("(", ")")?;
        let mut compat = Vec::new();
        let mut fields = Vec::new();
        let args = params.list(|param| param.parameter(&mut fields, &mut compat))?;
        let mut body = self.group("{", "}")?;

        let mut seen = BTreeSet::new();
        ensure!(
            args.iter().all(|arg| seen.insert(&arg.name)),
            "duplicate trace argument in {name}"
        );
        seen.clear();
        ensure!(!fields.is_empty(), "trace events need fields");
        ensure!(
            fields.iter().all(|field| seen.insert(&field.name)),
            "duplicate trace field in {name}"
        );
        if let Some(order) = order {
            ensure!(
                order.len() == fields.len() && order.iter().all(|name| seen.remove(name)),
                "trace_event fields() must be a permutation of the record fields"
            );
            fields.sort_by_key(|field| order.iter().position(|name| name == &field.name));
        }
        let print = if let Some(print) = print {
            ensure!(
                body.peek().is_none(),
                "trace_event print override requires an empty body"
            );
            print
        } else {
            let mut print = format!("{:?}", body.literal()?);
            body.end()?;
            for field in &fields {
                if matches!(field.kind, Kind::String) {
                    print.push_str(&format!(", __get_str({})", field.name));
                } else {
                    print.push_str(&format!(", __entry->{}", field.name));
                }
            }
            print
        };
        validate_print(&print, &fields, &compat)?;
        let Some(events) = events else {
            return Ok(vec![Event {
                name,
                args,
                fields,
                print,
            }]);
        };
        let mut distinct = BTreeSet::new();
        ensure!(
            !events.is_empty() && events.iter().all(|event| distinct.insert(event)),
            "trace_event events() of class {name} must list distinct events"
        );
        Ok(events
            .into_iter()
            .map(|event| Event {
                name: event,
                args: args.clone(),
                fields: fields.clone(),
                print: print.clone(),
            })
            .collect())
    }

    fn list<T>(&mut self, mut parse: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let mut values = Vec::new();
        while self.peek().is_some() {
            values.push(parse(self)?);
            if self.peek().is_some() {
                self.expect(",")?;
            }
        }
        Ok(values)
    }

    /// `trace_system! { name: <system>, headers: ["a.h", ..], }`; `headers` is optional.
    fn system(&mut self) -> Result<System> {
        self.expect("!")?;
        let mut input = self.group("{", "}")?;
        let (mut name, mut headers) = (None, None);
        while input.peek().is_some() {
            let key = input.name()?;
            input.expect(":")?;
            match key.as_str() {
                "name" if name.is_none() => name = Some(input.name()?),
                "headers" if headers.is_none() => {
                    headers = Some(input.group("[", "]")?.list(Self::literal)?)
                }
                "name" | "headers" => bail!("trace_system! gives `{key}` twice"),
                _ => bail!("unknown trace_system! key `{key}`; the keys are name and headers"),
            }
            if !input.eat(",") {
                break;
            }
        }
        input.end()?;
        let name = name.context("trace_system! needs `name: <system>`")?;
        let headers = headers.unwrap_or_default();
        for header in &headers {
            ensure!(
                !header.is_empty()
                    && !header.starts_with('/')
                    && header
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_/-.".contains(&byte))
                    && !header.split('/').any(|part| part == ".."),
                "invalid trace header path"
            );
        }
        Ok(System {
            name,
            headers,
            events: Vec::new(),
        })
    }
}

// C does not have Rust's nested comments or string escape rules. Tokenize the
// exact emitted text, rejecting comments, preprocessing and line splicing before
// parsing expressions. Strings allow only escapes with identical C/Rust meaning.
fn print_tokens(text: &str) -> Result<Vec<String>> {
    ensure!(!text.contains("??"), "printk trigraphs are forbidden");
    let b = text.as_bytes();
    let mut result = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        match b[i] {
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'"' => {
                i += 1;
                loop {
                    ensure!(i < b.len(), "unterminated printk literal");
                    match b[i] {
                        b'"' => {
                            i += 1;
                            break;
                        }
                        b'\\' => {
                            i += 1;
                            ensure!(
                                i < b.len() && matches!(b[i], b'\\' | b'"' | b'n' | b'r' | b't'),
                                "unsupported printk escape or line continuation"
                            );
                            i += 1;
                        }
                        b'\n' | b'\r' | 0 => bail!("newline/NUL in printk literal"),
                        _ => i += 1,
                    }
                }
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            }
            b'-' => {
                ensure!(b.get(i + 1) == Some(&b'>'), "invalid printk arrow token");
                i += 1;
            }
            // A decimal array index; the expression grammar admits it only inside `[..]`.
            c if c.is_ascii_digit() => {
                while i < b.len() && b[i].is_ascii_alphanumeric() {
                    i += 1;
                }
            }
            b',' | b'>' | b'(' | b')' | b'?' | b':' | b'[' | b']' => i += 1,
            _ => bail!("unsupported printk token (comments and line continuations are forbidden)"),
        }
        result.push(text[start..i].to_owned());
    }
    Ok(result)
}

// A bounded grammar of record fields, __get_str, literals and conditional strings.
// Signedness is checked after C integer promotion, before emitting unchanged C.
fn validate_print(print: &str, fields: &[Field], compat: &[Compatibility]) -> Result<()> {
    let t = print_tokens(print)?;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Value {
        Int(bool),
        Long(bool),
        LongLong(bool),
        String,
    }
    fn scalar_value(ty: &str) -> Result<Value> {
        Ok(match scalar(ty)?.0 {
            "isize" => Value::Long(true),
            "usize" => Value::Long(false),
            "i64" => Value::LongLong(true),
            "u64" => Value::LongLong(false),
            "u32" => Value::Int(false),
            // All bool/char/short values fit in C int on these kernels.
            _ => Value::Int(true),
        })
    }
    fn value(t: &[String], i: &mut usize, fields: &[Field]) -> Result<Value> {
        let kind = match t.get(*i).map(String::as_str) {
            Some("__entry") => {
                ensure!(
                    t.get(*i + 1).is_some_and(|s| s == "-")
                        && t.get(*i + 2).is_some_and(|s| s == ">"),
                    "invalid printk record expression"
                );
                let name = t.get(*i + 3).context("missing printk field")?;
                let field = fields
                    .iter()
                    .find(|f| f.name == *name)
                    .with_context(|| format!("unknown print field {name}"))?;
                *i += 4;
                let index = if t.get(*i).is_some_and(|s| s == "[") {
                    let index = t.get(*i + 1).context("missing printk array index")?;
                    ensure!(
                        index.bytes().all(|b| b.is_ascii_digit())
                            && (index == "0" || !index.starts_with('0'))
                            && t.get(*i + 2).is_some_and(|s| s == "]"),
                        "a printk array index is a decimal integer in brackets"
                    );
                    *i += 3;
                    Some(index.parse::<usize>().context("printk array index")?)
                } else {
                    None
                };
                match (&field.kind, index) {
                    (Kind::Array(ty, _), None) if ty == "char" => Value::String,
                    (Kind::Array(..), None) => {
                        bail!("print the elements of array {name} with an index")
                    }
                    (Kind::Array(ty, len), Some(index)) => {
                        ensure!(
                            index < *len,
                            "printk index {index} is outside {name}[{len}]"
                        );
                        if ty == "char" {
                            Value::Int(true)
                        } else {
                            scalar_value(ty)?
                        }
                    }
                    (Kind::String, _) => bail!("dynamic strings require __get_str"),
                    (Kind::Scalar(_), Some(_)) => bail!("only array fields take an index"),
                    (Kind::Scalar(ty), None) => scalar_value(ty)?,
                }
            }
            Some("__get_str") => {
                ensure!(
                    t.get(*i + 1).is_some_and(|s| s == "(")
                        && t.get(*i + 3).is_some_and(|s| s == ")"),
                    "invalid printk string expression"
                );
                let name = t.get(*i + 2).context("missing printk string field")?;
                ensure!(
                    fields
                        .iter()
                        .any(|f| f.name == *name && matches!(f.kind, Kind::String)),
                    "__get_str requires a string field"
                );
                *i += 4;
                Value::String
            }
            Some(s) if s.starts_with('"') => {
                ensure!(!path_literal(s)?.contains('\0'), "NUL in printk literal");
                *i += 1;
                Value::String
            }
            _ => bail!("unsupported TP_printk value; use a record field, __get_str or a literal"),
        };
        if t.get(*i).is_some_and(|s| s == "?") {
            ensure!(kind != Value::String, "printk condition must be a scalar");
            *i += 1;
            let yes = value(t, i, fields)?;
            ensure!(
                t.get(*i).is_some_and(|s| s == ":"),
                "printk conditional needs colon"
            );
            *i += 1;
            ensure!(
                yes == value(t, i, fields)? && yes == Value::String,
                "printk conditionals require string arms"
            );
            return Ok(yes);
        }
        Ok(kind)
    }
    ensure!(
        t.first().is_some_and(|s| s.starts_with('"')),
        "TP_printk must start with a C format literal"
    );
    let format = path_literal(&t[0])?;
    ensure!(!format.contains('\0'), "NUL in printk format");
    let mut specs = Vec::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        if chars.next_if_eq(&'%').is_some() {
            continue;
        }
        while chars.next_if(|c| "-+ #0".contains(*c)).is_some() {}
        while chars.next_if(char::is_ascii_digit).is_some() {}
        if chars.next_if_eq(&'.').is_some() {
            while chars.next_if(char::is_ascii_digit).is_some() {}
        }
        let mut length = String::new();
        while let Some(c) = chars.next_if(|c| "hlzt".contains(*c)) {
            length.push(c);
        }
        let spec = chars.next().context("incomplete printk conversion")?;
        let signed = matches!(spec, 'd' | 'i');
        let kind = match (length.as_str(), spec) {
            ("", 's') => Value::String,
            ("", 'c') => Value::Int(true),
            ("", 'd' | 'i' | 'u' | 'x' | 'X' | 'o') => Value::Int(signed),
            // Narrow conversions consume a promoted int, even for %hhu/%hu.
            ("h" | "hh", 'd' | 'i' | 'u' | 'x' | 'X' | 'o') => Value::Int(true),
            ("l" | "z" | "t", 'd' | 'i' | 'u' | 'x' | 'X' | 'o') => Value::Long(signed),
            ("ll", 'd' | 'i' | 'u' | 'x' | 'X' | 'o') => Value::LongLong(signed),
            _ => bail!("unsupported printk conversion %{length}{spec}"),
        };
        specs.push((kind, format!("%{length}{spec}")));
    }
    let mut i = 1;
    let mut used_compat = BTreeSet::new();
    for (expected, conversion) in specs {
        ensure!(
            t.get(i).is_some_and(|s| s == ","),
            "missing TP_printk value"
        );
        i += 1;
        let start = i;
        let actual = value(&t, &mut i, fields)?;
        if expected != actual {
            let field = (i == start + 4 && t[start] == "__entry").then(|| &t[start + 3]);
            let exception = compat.iter().find(|(name, ty, spec)| {
                field == Some(name)
                    && spec == &conversion
                    && fields
                        .iter()
                        .any(|f| &f.name == name && matches!(&f.kind, Kind::Scalar(c) if c == ty))
            });
            ensure!(
                exception.is_some(),
                "printk conversion {conversion} ({expected:?}) does not match {actual:?}"
            );
            used_compat.insert(exception.unwrap().0.as_str());
        }
    }
    ensure!(i == t.len(), "extra or unsupported TP_printk expression");
    ensure!(
        used_compat.len() == compat.len(),
        "unused printk compatibility exception"
    );
    Ok(())
}

fn declarations(source: &str) -> Result<Option<System>> {
    if !source.contains("trace_event") && !source.contains("trace_system") {
        return Ok(None);
    }
    let tokens = tokens(source);
    if let Some((_, line)) = tokens.iter().find(|(word, _)| word == "__trace_event") {
        bail!("line {line}: __trace_event! is internal; declare events with #[trace_event]");
    }
    let mut input = Parser::new(&tokens);
    let mut system: Option<System> = None;
    let mut depth = 0usize;
    while let Some(token) = input.peek() {
        let start = input.i;
        let line = tokens[start].1;
        let mut event_attr = None;
        let mut other_attrs = Vec::new();
        while input.at(&["#", "["]) {
            input.expect("#")?;
            let mut attr = input.group("[", "]")?;
            if attr.lunar_name("trace_event") {
                ensure!(
                    event_attr.replace(attr).is_none(),
                    "line {line}: duplicate trace_event attribute"
                );
            } else if let Some(name) = attr.peek() {
                ensure!(
                    name != "cfg_attr"
                        || !attr.tokens.iter().any(|(word, _)| word == "trace_event"),
                    "line {line}: #[cfg_attr] cannot declare a trace event"
                );
                other_attrs.push(name);
            }
        }
        if let Some(attr) = event_attr {
            ensure!(
                depth == 0,
                "line {line}: trace events must be at file scope"
            );
            if let Some(name) = other_attrs.first() {
                bail!("line {line}: unsupported attribute #[{name}] on trace event");
            }
            let system = system.as_mut().with_context(|| {
                format!("line {line}: trace event needs a preceding trace_system!")
            })?;
            system.events.extend(
                input
                    .event(attr)
                    .with_context(|| format!("trace event at line {line}"))?,
            );
        } else {
            let mut invocation = input;
            if invocation.lunar_name("trace_system") && invocation.at(&["!"]) {
                ensure!(
                    depth == 0 && other_attrs.is_empty(),
                    "line {line}: trace_system! must be unconditional and at file scope"
                );
                ensure!(
                    system.is_none(),
                    "line {line}: only one trace_system! is allowed per file"
                );
                system = Some(
                    invocation
                        .system()
                        .with_context(|| format!("trace system at line {line}"))?,
                );
                input = invocation;
            } else if input.i == start {
                match token {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth = depth.saturating_sub(1),
                    _ => {}
                }
                input.i += 1;
            }
        }
    }
    if let Some(system) = &system {
        ensure!(
            !system.events.is_empty(),
            "trace system {} needs events",
            system.name
        );
    }
    Ok(system)
}

/// The trace declarations of every Rust file of `sources` outside `patches/`, as lunar
/// generates the trace events from them: the files that declare a trace system or fail to, in
/// unit order.
pub fn trace_decls(sources: &[Source]) -> TraceDecls {
    let files = unit::rust_sources(sources)
        .filter_map(|source| {
            let parsed = match declarations(&source.text).transpose()? {
                Ok(system) => TraceParse::System {
                    system: trace_system(system),
                },
                Err(err) => TraceParse::Error {
                    chain: err.chain().to_vec(),
                },
            };
            Some(TraceFile {
                path: source.path.clone(),
                parsed,
            })
        })
        .collect();
    TraceDecls { files }
}

/// The trace system `system` as the protocol writes it.
fn trace_system(system: System) -> TraceSystem {
    TraceSystem {
        name: system.name,
        headers: system.headers,
        events: system
            .events
            .into_iter()
            .map(|event| TraceEvent {
                name: event.name,
                args: event
                    .args
                    .into_iter()
                    .map(|arg| TraceArgument {
                        name: arg.name,
                        rust: arg.rust,
                        c: arg.c,
                        raw: arg.raw,
                        readers: arg.readers,
                    })
                    .collect(),
                fields: event
                    .fields
                    .into_iter()
                    .map(|field| TraceField {
                        name: field.name,
                        source: field.source,
                        kind: match field.kind {
                            Kind::Scalar(ty) => TraceFieldKind::Scalar { ty },
                            Kind::Array(ty, len) => TraceFieldKind::Array {
                                ty,
                                len: u64::try_from(len).unwrap_or(u64::MAX),
                            },
                            Kind::String => TraceFieldKind::String,
                        },
                    })
                    .collect(),
                print: event.print,
            })
            .collect(),
    }
}

/// Whether the trace declarations of `source` parse.
pub fn check_source(source: &str) -> Result<()> {
    declarations(source).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT: &str = r#"
        lunar::trace_system! { name: demo }
        #[lunar::trace_event]
        fn tick(#[c_type = "pid_t"] pid: i32, comm: &[u8; 16], msg: &core::ffi::CStr) {
            "pid=%d comm=%s msg=%s"
        }
    "#;

    const PRINT_OVERRIDE: &str = r##"
        trace_system! { name: demo }
        #[trace_event(print = r#""pid=%d", __entry->pid"#)]
        fn tick(pid: i32) {}
    "##;

    fn rejects(source: &str, diagnostic: &str) {
        let err = declarations(source).unwrap_err();
        assert!(format!("{err:#}").contains(diagnostic), "{err:#}\n{source}");
    }

    const POINTER_EVENT: &str = r##"
        lunar::trace_system! { name: demo }
        #[trace_event]
        fn sample(
            #[c_type = "struct sample *"]
            #[field(pid: "pid_t" = nullable(view, pid))]
            view: Option<View<'_>>,
            value: u32,
        ) { "pid=%d value=%u" }
    "##;

    #[test]
    fn readers_are_bounded_and_attached_to_their_pointer() {
        let system = declarations(POINTER_EVENT).unwrap().unwrap();
        assert_eq!(system.events[0].args[0].readers, ["nullable:pid"]);
        for text in [
            POINTER_EVENT.replace("nullable(view, pid)", "nullable(view)"),
            POINTER_EVENT.replace("nullable(view, pid)", "nullable(view, task, group, pid)"),
            POINTER_EVENT.replace("nullable(view, pid)", "nullable(view, pid + 1)"),
            POINTER_EVENT.replace("nullable(view, pid)", "nullable(value, pid)"),
            POINTER_EVENT.replace("nullable(view, pid)", "call(view, pid)"),
            POINTER_EVENT.replace("struct sample *", "struct sample *); execute("),
            POINTER_EVENT.replace("#[c_type = \"struct sample *\"]", ""),
            POINTER_EVENT.replace("\"pid_t\"", "\"char\""),
        ] {
            assert!(declarations(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn rejects_abi_mismatch_and_missing_default() {
        rejects(
            &EVENT.replace("pid: i32", "pid: u32"),
            "C field requires i32",
        );
        rejects(&EVENT.replace("[u8; 16]", "[u8; 0]"), "char[1..4096]");
        rejects(
            &EVENT.replace("&core::ffi::CStr", "&Other"),
            "has no default C type",
        );
        rejects(
            &EVENT.replace("\"pid_t\"", "\"struct sample *\""),
            "unsupported C field type",
        );
    }

    #[test]
    fn rejects_unknown_or_duplicate_attributes() {
        rejects(
            &EVENT.replace("#[c_type", "#[unknown"),
            "unknown or duplicate trace parameter attribute",
        );
        rejects(
            &EVENT.replace("#[lunar::trace_event]", "#[lunar::trace_event(unknown)]"),
            "unknown or duplicate trace_event option",
        );
        rejects(
            &EVENT.replace("fn tick", "#[inline]\nfn tick"),
            "unsupported attribute #[inline]",
        );
        rejects(
            &EVENT.replace("fn tick", "#[trace_event]\nfn tick"),
            "duplicate trace_event attribute",
        );
    }

    #[test]
    fn field_order_override_must_be_a_permutation() {
        for order in [
            "",
            "pid, comm",
            "pid, comm, comm",
            "pid, comm, other",
            "pid, comm, msg, other",
        ] {
            rejects(
                &EVENT.replace(
                    "#[lunar::trace_event]",
                    &format!("#[trace_event(fields({order}))]"),
                ),
                "must be a permutation",
            );
        }
    }

    #[test]
    fn print_override_requires_empty_body_and_is_validated() {
        rejects(
            &PRINT_OVERRIDE.replace("{}", "{ \"%d\" }"),
            "print override requires an empty body",
        );
        rejects(
            &PRINT_OVERRIDE.replace("__entry->pid", "__entry->missing"),
            "unknown print field missing",
        );
        rejects(
            &PRINT_OVERRIDE.replace("pid=%d", "pid=%u"),
            "does not match",
        );
        rejects(&EVENT.replace("pid=%d", "pid=%s"), "does not match");
        rejects(
            &EVENT.replace("pid=%d", "pid=%*d"),
            "unsupported printk conversion",
        );
        rejects(
            &EVENT.replace("pid=%d", "pid=%n"),
            "unsupported printk conversion",
        );
        assert!(declarations(PRINT_OVERRIDE).is_ok());
    }

    #[test]
    fn event_must_be_unconditional() {
        rejects(
            &EVENT.replace("#[lunar::trace_event]", "#[cfg(test)] #[trace_event]"),
            "unsupported attribute #[cfg]",
        );
        rejects(
            &EVENT.replace("fn tick", "#[cfg(test)] fn tick"),
            "unsupported attribute #[cfg]",
        );
        rejects(
            &EVENT.replace("#[lunar::trace_event]", "#[cfg_attr(test, trace_event)]"),
            "#[cfg_attr] cannot declare a trace event",
        );
    }

    #[test]
    fn direct_helper_calls_are_rejected_by_the_rust_source_check() {
        let source = "lunar::__trace_event! { tick; pid: (i32) }";
        rejects(source, "__trace_event! is internal");
        rejects(
            "use lunar::__trace_event as trace;",
            "__trace_event! is internal",
        );
        let error = check_source(source).unwrap_err();
        assert!(format!("{error:#}").contains("__trace_event! is internal"));
    }

    #[test]
    fn systems_are_unconditional_unique_and_precede_events() {
        rejects(
            &EVENT.replace("lunar::trace_system! { name: demo }", ""),
            "needs a preceding trace_system!",
        );
        rejects(
            &format!("trace_system! {{ name: first }}\n{EVENT}"),
            "only one trace_system! is allowed",
        );
        rejects(
            &EVENT.replace("lunar::trace_system!", "#[cfg(test)] lunar::trace_system!"),
            "must be unconditional",
        );
        rejects(
            &format!("mod nested {{ {EVENT} }}"),
            "must be unconditional and at file scope",
        );
        rejects(
            &EVENT.replace("name: demo", "name: demo, headers: [\"../outside.h\"]"),
            "invalid trace header path",
        );
    }

    #[test]
    fn ignores_comments_and_literals() {
        let source = format!("/* {EVENT} */\nconst TEXT: &str = r##\"{EVENT} __trace_event!\"##;");
        assert!(declarations(&source).unwrap().is_none());
    }

    #[test]
    fn c_lexer_rejects_comments_splices_and_unchecked_operators() {
        for expression in [
            "__entry->pid /* /* */ + *(volatile int *)0 /* */",
            "__entry->pid */",
            "__entry->pid // hidden",
            "__entry->pid + 1",
            "__entry- >pid",
            "__entry->pid \\\n",
            "__entry->pid \\\r\n",
            "__entry->pid; hidden()",
        ] {
            assert!(
                declarations(&PRINT_OVERRIDE.replace("__entry->pid", expression)).is_err(),
                "{expression}"
            );
        }
        assert!(declarations(&EVENT.replace("pid=%d", "/* // */ pid=%d")).is_ok());
        assert!(print_tokens(r#""bad=\x25d", __entry->pid"#).is_err());
        assert!(print_tokens(r#""bad=??/n", __entry->pid"#).is_err());
        assert!(print_tokens("\"bad=\\\n\"").is_err());
    }

    #[test]
    fn signedness_and_integer_promotion_are_checked() {
        let event = r#"
            trace_system! { name: demo }
            #[trace_event]
            fn sample(#[c_type = "CTYPE"] value: RUST) { "%SPEC" }
        "#;
        for (rust, c, spec, accepted) in [
            ("i32", "int", "d", true),
            ("i32", "int", "u", false),
            ("u32", "u32", "x", true),
            ("u32", "u32", "d", false),
            ("u64", "u64", "llu", true),
            ("u64", "u64", "lld", false),
            ("i64", "s64", "llu", false),
            ("usize", "unsigned long", "ld", false),
            ("u8", "u8", "d", true),
            ("u8", "u8", "u", false),
            ("u16", "u16", "hu", true),
            ("bool", "bool", "d", true),
            ("bool", "bool", "u", false),
        ] {
            let text = event
                .replace("RUST", rust)
                .replace("CTYPE", c)
                .replace("SPEC", spec);
            assert_eq!(declarations(&text).is_ok(), accepted, "{text}");
        }
    }

    #[test]
    fn fmt_exception_is_exact_used_and_bounded() {
        let source = r#"
            trace_system! { name: demo }
            #[trace_event]
            fn tick(#[fmt = "%d"] value: u32) { "%05d" }
        "#;
        assert!(declarations(source).is_ok());
        rejects(
            &source.replace("value: u32", "value: u64"),
            "unsupported printk compatibility exception",
        );
        rejects(
            &source.replace("fmt = \"%d\"", "fmt = \"%x\""),
            "unsupported printk compatibility exception",
        );
        rejects(
            &source.replace("%05d", "%u"),
            "unused printk compatibility exception",
        );
    }

    #[test]
    fn cpumask_records_its_first_word() {
        let source = r#"
            trace_system! { name: demo }
            #[trace_event]
            fn mask(mask: &Cpumask, #[c_type = "unsigned int"] low: Option<&lunar::cpumask::Cpumask>) {
                "mask=%lx low=%x"
            }
        "#;
        let system = declarations(source).unwrap().unwrap();
        let event = &system.events[0];
        assert_eq!(event.args[0].c, "const struct cpumask *");
        assert_eq!(event.args[1].raw, "*const lunar::bindings::cpumask");
        assert_eq!(event.fields[0].source, "cpumask_bits(mask)[0]");
        assert!(matches!(&event.fields[0].kind, Kind::Scalar(ty) if ty == "unsigned long"));
        assert_eq!(event.fields[1].source, "low ? cpumask_bits(low)[0] : 0");
        assert!(matches!(&event.fields[1].kind, Kind::Scalar(ty) if ty == "unsigned int"));
        rejects(&source.replace("mask=%lx", "mask=%x"), "does not match");
        rejects(
            &source.replace("unsigned int", "u64"),
            "records unsigned long or unsigned int",
        );
    }

    #[test]
    fn scalar_arrays_print_indexed_elements() {
        let source = r##"
            trace_system! { name: demo }
            #[trace_event(print = r#""hist=%u %u vote=%d", __entry->hist[0], __entry->hist[4], __entry->vote[1]"#)]
            fn hist(hist: &[u32; 5], #[c_type = "int"] vote: &[i32; 2]) {}
        "##;
        let system = declarations(source).unwrap().unwrap();
        let event = &system.events[0];
        assert_eq!(event.args[0].c, "const unsigned int *");
        assert_eq!(event.args[0].raw, "*const u32");
        assert_eq!(event.args[1].c, "const int *");
        assert!(matches!(&event.fields[0].kind, Kind::Array(ty, 5) if ty == "u32"));
        rejects(&source.replace("hist[4]", "hist[5]"), "outside hist[5]");
        rejects(&source.replace("hist[4]", "hist[04]"), "decimal integer");
        rejects(
            &source.replace(", __entry->hist[4]", ", __entry->hist"),
            "with an index",
        );
        rejects(
            &source.replace("hist=%u %u", "hist=%u %d"),
            "does not match",
        );
        rejects(&source.replace("[u32; 5]", "[u64; 5]"), "does not match");
        rejects(
            &source.replace("\"int\"", "\"u32\""),
            "C element type requires u32",
        );
        rejects(&source.replace("[u32; 5]", "[u32; 0]"), "[u32; 1..4096]");
    }

    #[test]
    fn a_class_lists_events_that_share_its_record() {
        let source = r#"
            trace_system! { name: demo }
            #[trace_event(events(pick, preempt))]
            fn mvp(#[c_type = "pid_t"] pid: i32) { "pid=%d" }
            #[trace_event]
            fn other(#[c_type = "pid_t"] pid: i32) { "pid=%d" }
        "#;
        let system = declarations(source).unwrap().unwrap();
        let names: Vec<&str> = system.events.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["pick", "preempt", "other"]);
        assert_eq!(system.events[1].print, system.events[0].print);
        rejects(
            &source.replace("events(pick, preempt)", "events()"),
            "distinct events",
        );
        rejects(
            &source.replace("events(pick, preempt)", "events(pick, pick)"),
            "distinct events",
        );
    }

    #[test]
    fn unit_files_give_their_systems_or_their_errors() {
        let source = |path: &str, text: &str| Source {
            path: path.to_string(),
            text: text.to_string(),
        };
        let found = trace_decls(&[
            source("main.rs", "fn trace_event_free() {}\n"),
            source("trace.rs", EVENT),
            source("bad.rs", "lunar::trace_system! { name: demo }\n"),
            source("plain.rs", "fn f() {}\n"),
            source("patches/trace.rs", EVENT),
        ]);
        let paths: Vec<&str> = found.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["trace.rs", "bad.rs"]);
        let TraceParse::System { system } = &found.files[0].parsed else {
            panic!("trace.rs declares a system");
        };
        assert_eq!(system.name, "demo");
        assert_eq!(system.events[0].name, "tick");
        assert_eq!(
            found.files[1].parsed,
            TraceParse::Error {
                chain: vec!["trace system demo needs events".to_string()],
            }
        );
    }
}
