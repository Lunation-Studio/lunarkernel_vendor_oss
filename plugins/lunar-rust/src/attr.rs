// SPDX-License-Identifier: GPL-2.0

//! The attribute front ends of the lunar crate, read from source tokens:
//! `#[lunar::hook(..)]`, `#[lunar::export(..)]`, `#[lunar::c_fn(..)]` and
//! `#[lunar::ioctl_handler(..)]` on a function.
//!
//! Each attribute expands to a declaration of a hidden lunar macro. [`Attributed::declaration`]
//! rewrites the attributed function to that declaration in the grammar of the hidden backend
//! macro (`__export!`, `__vendor_hook!`, `__restricted_vendor_hook!`, `__ioctl_handler!`; for
//! `c_fn`, whose backend `__c_fn!` takes the function itself, `c_name => target;`), so the build
//! reads the declaration the way the compiler sees it.

use crate::lexer::Token;

/// The attribute front ends.
pub const KINDS: &[&str] = &["hook", "export", "c_fn", "ioctl_handler"];

/// A function under one `#[lunar::<kind>(..)]` attribute.
#[derive(Debug, Clone)]
pub struct Attributed<'a> {
    /// One of [`KINDS`].
    pub kind: &'static str,
    /// The index of the first `#` of the item's attributes.
    pub start: usize,
    /// The index of the `#` of the lunar attribute.
    pub attr: usize,
    /// The index of the function's name.
    pub name_at: usize,
    /// The index after the function's body.
    pub end: usize,
    /// The line of the lunar attribute.
    pub line: usize,
    /// The comma-separated options of the attribute.
    pub options: Vec<&'a [Token]>,
    /// The other outer attributes of the function, each `# [ .. ]`, in order.
    pub attrs: Vec<&'a [Token]>,
    pub vis: &'a [Token],
    pub unsafety: bool,
    pub name: &'a str,
    /// The parameters, each with its attributes.
    pub params: Vec<Param<'a>>,
    /// The return type after `->`; empty for none.
    pub ret: &'a [Token],
    /// The body, braces included.
    pub body: &'a [Token],
}

/// A parameter of an attributed function.
#[derive(Debug, Clone)]
pub struct Param<'a> {
    /// Its attributes, each `# [ .. ]`.
    pub attrs: Vec<&'a [Token]>,
    pub pat: &'a [Token],
    pub ty: &'a [Token],
}

impl Param<'_> {
    /// The parameter's name when its pattern is one identifier other than `_`.
    pub fn name(&self) -> Option<&str> {
        // `ref`, `mut` or both bind the same name: the C declaration does not see them.
        let mut pat = self.pat;
        for binding in ["ref", "mut"] {
            match pat {
                [(word, _), rest @ ..] if word == binding => pat = rest,
                _ => {}
            }
        }
        match pat {
            [(name, _)] if name != "_" && ident(name) => Some(name),
            _ => None,
        }
    }
}

pub fn ident(word: &str) -> bool {
    let mut chars = word.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// The index of the token that closes the group opened at `open`.
pub fn closing(t: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, (token, _)) in t.iter().enumerate().skip(open) {
        match token.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ if i == open => return None,
            _ => {}
        }
    }
    None
}

/// `t` split at its top-level commas; a trailing comma adds no empty part. `<` and `>` nest,
/// except the `>` of `->`.
pub fn split_commas(t: &[Token]) -> Vec<&[Token]> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0isize, 0);
    for (i, (token, _)) in t.iter().enumerate() {
        match token.as_str() {
            "(" | "[" | "{" | "<" => depth += 1,
            ">" if i > 0 && t[i - 1].0 == "-" => {}
            ")" | "]" | "}" | ">" => depth -= 1,
            "," if depth == 0 => {
                parts.push(&t[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < t.len() {
        parts.push(&t[start..]);
    }
    parts
}

/// The attribute `# [ .. ]` at `at`: its end (exclusive).
fn attribute_end(t: &[Token], at: usize) -> Option<usize> {
    (t.get(at)?.0 == "#" && t.get(at + 1)?.0 == "[")
        .then(|| closing(t, at + 1))
        .flatten()
        .map(|close| close + 1)
}

/// The front end that the attribute `attr` (`# [ .. ]`) names: `lunar::<kind>` or
/// `::lunar::<kind>`, with or without options.
fn front_end(attr: &[Token]) -> Option<&'static str> {
    let words: Vec<&str> = attr.iter().map(|t| t.0.as_str()).collect();
    let path = match words.as_slice() {
        ["#", "[", ":", ":", "lunar", ":", ":", rest @ ..] => rest,
        ["#", "[", "lunar", ":", ":", rest @ ..] => rest,
        _ => return None,
    };
    let kind = KINDS.iter().find(|kind| path.first() == Some(*kind))?;
    matches!(path.get(1), Some(&"(") | Some(&"]")).then_some(*kind)
}

/// A front end that the attribute `attr` (`# [ .. ]`) applies without the build reading it: one
/// written `lunar::r#<kind>`, one with brackets or braces around its options, or one inside
/// `cfg_attr` (whose predicate cannot hold a path).
fn hidden_front_end(attr: &[Token]) -> Option<&'static str> {
    // A raw identifier (`r#cfg_attr`, `r#lunar`) names the same item: read it without `r#`.
    let mut words: Vec<&str> = Vec::with_capacity(attr.len());
    let mut i = 0;
    while i < attr.len() {
        if attr[i].0 == "r"
            && attr.get(i + 1).is_some_and(|t| t.0 == "#")
            && attr.get(i + 2).is_some_and(|t| ident(&t.0))
        {
            i += 2;
            continue;
        }
        words.push(&attr[i].0);
        i += 1;
    }
    let inner = match words.as_slice() {
        ["#", "[", ":", ":", rest @ ..] | ["#", "[", rest @ ..] => rest,
        _ => return None,
    };
    if let Some(kind) = path_kind(inner) {
        return Some(kind);
    }
    (inner.first() == Some(&"cfg_attr"))
        .then(|| (0..inner.len()).find_map(|i| path_kind(&inner[i..])))
        .flatten()
}

/// The front end whose path `words` (raw identifiers already read without `r#`) start with.
fn path_kind(words: &[&str]) -> Option<&'static str> {
    let ["lunar", ":", ":", rest @ ..] = words else {
        return None;
    };
    KINDS
        .iter()
        .find(|kind| rest.first() == Some(*kind))
        .copied()
}

/// Every function of `t` under a lunar attribute front end, in source order. An item that does
/// not parse as a plain function is skipped: the attribute itself reports it at compile time.
pub fn find(t: &[Token]) -> Vec<Attributed<'_>> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let Some(mut end) = attribute_end(t, i) else {
            i += 1;
            continue;
        };
        // The run of outer attributes from `i`.
        let start = i;
        let mut attrs = vec![(i, end)];
        while let Some(next) = attribute_end(t, end) {
            attrs.push((end, next));
            end = next;
        }
        let lunar: Vec<_> = attrs
            .iter()
            .filter_map(|&(a, b)| front_end(&t[a..b]).map(|kind| (kind, a, b)))
            .collect();
        let item = match lunar[..] {
            [(kind, a, b)] => function(t, start, end, kind, a, b, &attrs),
            _ => None,
        };
        if let Some(item) = item {
            i = item.end;
            found.push(item);
            continue;
        }
        i = end;
    }
    found
}

/// The front-end attributes of `t` that the build cannot read, as (kind, line): one on
/// something other than a plain function without generics, next to a second front end, or
/// with an option it cannot read or that is given twice. The compiler rejects most of them
/// too; the build must not skip one silently.
pub fn unread(t: &[Token]) -> Vec<(&'static str, usize)> {
    let found = find(t);
    let mut result = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if let Some(end) = attribute_end(t, i) {
            if let Some(kind) = front_end(&t[i..end]) {
                if !found
                    .iter()
                    .any(|item| item.attr == i && item.declaration().is_some())
                {
                    result.push((kind, t[i].1));
                }
            } else if let Some(kind) = hidden_front_end(&t[i..end]) {
                result.push((kind, t[i].1));
            }
            i = end;
        } else {
            i += 1;
        }
    }
    result
}

fn function<'a>(
    t: &'a [Token],
    start: usize,
    mut at: usize,
    kind: &'static str,
    attr: usize,
    attr_end: usize,
    attrs: &[(usize, usize)],
) -> Option<Attributed<'a>> {
    let word = |i: usize| t.get(i).map(|t| t.0.as_str()).unwrap_or("");
    let options = if word(attr_end - 2) == ")" {
        let open = (attr..attr_end).find(|&i| word(i) == "(")?;
        split_commas(&t[open + 1..attr_end - 2])
    } else {
        Vec::new()
    };
    let vis_start = at;
    if word(at) == "pub" {
        at += 1;
        if word(at) == "(" {
            at = closing(t, at)? + 1;
        }
    }
    let vis = &t[vis_start..at];
    let unsafety = word(at) == "unsafe";
    if unsafety {
        at += 1;
    }
    // `extern "C"`, which every front end rejects at compile time.
    if word(at) == "extern" {
        at += 1;
        if word(at).starts_with('"') {
            at += 1;
        }
    }
    if word(at) != "fn" || !ident(word(at + 1)) || word(at + 2) != "(" {
        return None;
    }
    let name_at = at + 1;
    let close = closing(t, at + 2)?;
    let params = split_commas(&t[at + 3..close])
        .into_iter()
        .map(param)
        .collect::<Option<Vec<_>>>()?;
    at = close + 1;
    let ret_start = if word(at) == "-" && word(at + 1) == ">" {
        at += 2;
        at
    } else {
        at
    };
    while at < t.len() && word(at) != "{" && word(at) != ";" {
        at += 1;
    }
    let ret = &t[ret_start..at];
    if word(at) != "{" {
        return None;
    }
    let body_end = closing(t, at)? + 1;
    Some(Attributed {
        kind,
        start,
        attr,
        name_at,
        end: body_end,
        line: t[attr].1,
        options,
        attrs: attrs
            .iter()
            .filter(|&&(a, _)| a != attr)
            .map(|&(a, b)| &t[a..b])
            .collect(),
        vis,
        unsafety,
        name: &t[name_at].0,
        params,
        ret,
        body: &t[at..body_end],
    })
}

fn param(t: &[Token]) -> Option<Param<'_>> {
    let mut at = 0;
    let mut attrs = Vec::new();
    while let Some(end) = attribute_end(t, at) {
        attrs.push(&t[at..end]);
        at = end;
    }
    // The separator is the first `:` at depth 0 that starts an odd run of colons: `::` comes
    // in pairs, so `a: ::x::T` is `a`, `:`, `::x::T`.
    let mut depth = 0isize;
    let colon = (at..t.len()).find(|&i| {
        match t[i].0.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
        let run = t[i..].iter().take_while(|n| n.0 == ":").count();
        depth == 0 && run % 2 == 1 && (i == 0 || t[i - 1].0 != ":")
    })?;
    Some(Param {
        attrs,
        pat: &t[at..colon],
        ty: &t[colon + 1..],
    })
}

/// An option of the attribute: its key and, for `key = value`, the value's token.
pub fn option(option: &[Token]) -> Option<(&str, Option<&str>)> {
    match option {
        [(key, _)] => Some((key, None)),
        [(key, _), (eq, _), (value, _)] if eq == "=" => Some((key, Some(value))),
        _ => None,
    }
}

impl Attributed<'_> {
    /// The value of the option `key`, when it is `key = value`.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.options
            .iter()
            .filter_map(|o| option(o))
            .find_map(|(k, v)| (k == key).then_some(v).flatten())
    }

    /// Whether the flag option `key` is present.
    pub fn flag(&self, key: &str) -> bool {
        self.options
            .iter()
            .filter_map(|o| option(o))
            .any(|(k, v)| k == key && v.is_none())
    }

    /// For a hook, its name: the attribute's first option.
    pub fn hook(&self) -> Option<&str> {
        match self.options.first().map(|o| option(o)) {
            Some(Some((hook, None))) if self.kind == "hook" => Some(hook),
            _ => None,
        }
    }

    /// The old public macro that the attribute declares and the declaration's body (the
    /// tokens inside its braces), as the attribute expands it; `None` for a malformed
    /// attribute, which the compiler reports.
    pub fn declaration(&self) -> Option<(&'static str, Vec<Token>)> {
        // The attribute refuses an option given twice.
        let mut keys: Vec<&str> = self
            .options
            .iter()
            .map(|o| option(o).map(|(key, _)| key))
            .collect::<Option<_>>()?;
        keys.sort_unstable();
        if keys.windows(2).any(|pair| pair[0] == pair[1]) {
            return None;
        }
        let mut out = Out {
            tokens: Vec::new(),
            line: self.line,
        };
        let name = match self.kind {
            "export" => {
                self.export(&mut out);
                "export"
            }
            "hook" => self.hook_declaration(&mut out)?,
            "c_fn" => {
                let [c_name] = self.options[..] else {
                    return None;
                };
                let [(c_name, _)] = c_name else {
                    return None;
                };
                out.words(&[c_name, "=", ">", self.name, ";"]);
                "c_fn"
            }
            _ => {
                out.tokens
                    .extend(self.attrs.iter().flat_map(|a| a.iter().cloned()));
                out.tokens.extend(self.vis.iter().cloned());
                out.words(&["fn", self.name]);
                if let Some(entry) = self.value("entry") {
                    out.words(&["as", entry]);
                }
                out.word("(");
                for param in &self.params {
                    out.tokens.extend(param.pat.iter().cloned());
                }
                out.word(")");
                out.tokens.extend(self.body.iter().cloned());
                "ioctl_handler"
            }
        };
        Some((name, out.tokens))
    }

    fn export(&self, out: &mut Out) {
        let symbol = self.value("symbol");
        if self.flag("c_header") {
            out.words(&["#", "[", "c_header", "]"]);
        }
        for each in &self.options {
            match option(each) {
                Some(("gpl", None)) => out.words(&["#", "[", "gpl", "]"]),
                Some((key @ ("namespace" | "crc_pin" | "c_return"), Some(value))) => {
                    out.words(&["#", "[", key, "=", value, "]"])
                }
                _ => {}
            }
        }
        if symbol.is_none() {
            out.tokens
                .extend(self.attrs.iter().flat_map(|a| a.iter().cloned()));
        }
        if let Some(context) = self.value("context") {
            out.words(&["context", ":", context, ","]);
        }
        out.tokens.extend(self.vis.iter().cloned());
        if self.unsafety {
            out.word("unsafe");
        }
        out.words(&["fn", symbol.unwrap_or(self.name)]);
        if let Some(id) = self.value("id") {
            out.words(&["as", id]);
        }
        out.word("(");
        for (index, param) in self.params.iter().enumerate() {
            out.tokens
                .extend(param.attrs.iter().flat_map(|a| a.iter().cloned()));
            match (symbol, param.name()) {
                (None, _) => out.tokens.extend(param.pat.iter().cloned()),
                (Some(_), Some(name)) => out.word(name),
                (Some(_), None) => out.word(&format!("__lunar_arg{index}")),
            }
            out.word(":");
            out.tokens.extend(param.ty.iter().cloned());
            out.word(",");
        }
        out.word(")");
        if !self.ret.is_empty() {
            out.words(&["-", ">"]);
            out.tokens.extend(self.ret.iter().cloned());
        }
        match symbol {
            None => out.tokens.extend(self.body.iter().cloned()),
            Some(_) => out.words(&["=", ">", self.name, ";"]),
        }
    }

    fn hook_declaration(&self, out: &mut Out) -> Option<&'static str> {
        let hook = self.hook()?;
        let id = self.value("symbol").unwrap_or(hook);
        let form = self.options[1..]
            .iter()
            .filter_map(|o| option(o))
            .find_map(|(k, v)| {
                (v.is_none() && matches!(k, "permanent" | "abi" | "bridge")).then_some(k)
            });
        out.tokens.extend(self.vis.iter().cloned());
        match form {
            Some("permanent") => out.words(&["permanent", "struct"]),
            Some("bridge") => out.word("bridge"),
            _ => out.word("struct"),
        }
        let marker = format!("__LunarHook_{}", self.name);
        out.words(&[&marker, ":", hook, "as", id, "("]);
        let params = match form {
            // The catalogue forms name the arguments after the data borrow; the hook table
            // gives their types.
            None | Some("permanent") => {
                let (data, rest) = self.params.split_first()?;
                out.word("__lunar_data");
                out.word(":");
                out.tokens.extend(data.ty.iter().cloned());
                for index in 0..rest.len() {
                    out.words(&[",", &format!("__lunar_arg{index}")]);
                }
                None
            }
            _ => Some(&self.params),
        };
        for (index, param) in params.into_iter().flatten().enumerate() {
            let fresh = match index {
                0 if form == Some("abi") => "__lunar_data".to_string(),
                _ if form == Some("abi") => format!("__lunar_arg{}", index - 1),
                _ => format!("__lunar_arg{index}"),
            };
            if index > 0 {
                out.word(",");
            }
            out.words(&[&fresh, ":"]);
            out.tokens.extend(param.ty.iter().cloned());
        }
        out.words(&[")", "=", ">", self.name, ";"]);
        let restricted = hook.starts_with("android_rvh_") || hook.starts_with("lunar_rvh_");
        Some(if restricted {
            "restricted_vendor_hook"
        } else {
            "vendor_hook"
        })
    }
}

struct Out {
    tokens: Vec<Token>,
    line: usize,
}

impl Out {
    fn word(&mut self, word: &str) {
        self.tokens.push((word.to_string(), self.line));
    }

    fn words(&mut self, words: &[&str]) {
        for word in words {
            self.word(word);
        }
    }
}

/// The lunar declarations of `t` that the attribute front ends write: the old public macro
/// name, the line of the attribute and the declaration body.
#[cfg(test)]
pub fn declarations(t: &[Token]) -> Vec<(&'static str, usize, Vec<Token>)> {
    find(t)
        .iter()
        .filter_map(|item| {
            item.declaration()
                .map(|(name, body)| (name, item.line, body))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokens;

    fn declared(source: &str) -> Vec<(&'static str, String)> {
        declarations(&tokens(source))
            .into_iter()
            .map(|(name, _, body)| {
                let words: Vec<String> = body.into_iter().map(|t| t.0).collect();
                (name, words.join(" "))
            })
            .collect()
    }

    #[test]
    fn hook_forms_read_as_their_declarations() {
        assert_eq!(
            declared(
                "/// Doc.\n#[lunar::hook(android_vh_x)]\npub(crate) fn on_x(data: &Data, a: *mut T, b: &mut bool) {}\n"
            ),
            [(
                "vendor_hook",
                "pub ( crate ) struct __LunarHook_on_x : android_vh_x as android_vh_x ( __lunar_data : & Data , __lunar_arg0 , __lunar_arg1 ) = > on_x ;"
                    .to_string()
            )]
        );
        assert_eq!(
            declared("#[lunar::hook(android_vh_x, symbol = x, permanent)]\nfn on_x(_: &u8) {}\n"),
            [(
                "vendor_hook",
                "permanent struct __LunarHook_on_x : android_vh_x as x ( __lunar_data : & u8 ) = > on_x ;"
                    .to_string()
            )]
        );
        assert_eq!(
            declared("#[lunar::hook(android_vh_x, symbol = x, abi)]\nfn on_x(d: &D, p: *mut T) {}\n"),
            [(
                "vendor_hook",
                "struct __LunarHook_on_x : android_vh_x as x ( __lunar_data : & D , __lunar_arg0 : * mut T ) = > on_x ;"
                    .to_string()
            )]
        );
        assert_eq!(
            declared("#[lunar::hook(android_rvh_x, symbol = x, bridge)]\nfn on_x(rq: *mut rq) {}\n"),
            [(
                "restricted_vendor_hook",
                "bridge __LunarHook_on_x : android_rvh_x as x ( __lunar_arg0 : * mut rq ) = > on_x ;"
                    .to_string()
            )]
        );
        assert_eq!(
            declared("#[lunar::hook(lunar_rvh_x)]
fn x(_: &(), done: &mut bool) {}
"),
            [(
                "restricted_vendor_hook",
                "struct __LunarHook_x : lunar_rvh_x as lunar_rvh_x ( __lunar_data : & ( ) , __lunar_arg0 ) = > x ;"
                    .to_string()
            )]
        );
    }

    #[test]
    fn export_forms_read_as_their_declarations() {
        assert_eq!(
            declared(
                "#[lunar::export(gpl, crc_pin = \"0x1\")]\n#[doc = \"\"]\npub fn x_level(#[c_type = \"u32\"] v: u32) -> i32 { 0 }\n"
            ),
            [(
                "export",
                "# [ gpl ] # [ crc_pin = \"0x1\" ] # [ doc = \"\" ] pub fn x_level ( # [ c_type = \"u32\" ] v : u32 , ) - > i32 { 0 }"
                    .to_string()
            )]
        );
        assert_eq!(
            declared("#[lunar::export(gpl, symbol = demo)]\nfn on_demo(_: u32, x: i32) {}\n"),
            [(
                "export",
                "# [ gpl ] fn demo ( __lunar_arg0 : u32 , x : i32 , ) = > on_demo ;".to_string()
            )]
        );
        // `mut` does not change the name the C declaration (and its CRC) sees.
        assert_eq!(
            declared("#[lunar::export(symbol = demo)]\nfn on_demo(mut x: i32) {}\n"),
            [("export", "fn demo ( x : i32 , ) = > on_demo ;".to_string())]
        );
        assert_eq!(
            declared("#[lunar::export(symbol = demo)]\nfn on_demo(ref mut x: i32) {}\n"),
            [("export", "fn demo ( x : i32 , ) = > on_demo ;".to_string())]
        );
        assert_eq!(
            declared("#[lunar::export(c_header, id = y)]\nunsafe fn x() {}\n"),
            [(
                "export",
                "# [ c_header ] unsafe fn x as y ( ) { }".to_string()
            )]
        );
        assert_eq!(
            declared("#[lunar::export]\nfn x() {}\n"),
            [("export", "fn x ( ) { }".to_string())]
        );
        // A parameter type that starts with `::`.
        assert_eq!(
            declared("#[lunar::export]\nfn x(a: ::lunar::ffi::c_ulong, b: &::T) {}\n"),
            [(
                "export",
                "fn x ( a : : : lunar : : ffi : : c_ulong , b : & : : T , ) { }".to_string()
            )]
        );
    }

    #[test]
    fn c_fn_and_ioctl_forms_read_as_their_declarations() {
        assert_eq!(
            declared("#[lunar::c_fn(ms_send)]\nunsafe fn ms_send_rust(t: *mut T) -> c_int { 0 }\n"),
            [("c_fn", "ms_send = > ms_send_rust ;".to_string())]
        );
        assert_eq!(
            declared(
                "#[lunar::ioctl_handler(entry = set_entry)]\nfn SET(arg: UserArg) -> i32 { set(arg) }\n"
            ),
            [(
                "ioctl_handler",
                "fn SET as set_entry ( arg ) { set ( arg ) }".to_string()
            )]
        );
    }

    #[test]
    fn an_option_given_twice_declares_nothing() {
        assert!(declared("#[lunar::export(gpl, gpl)] fn f() {}").is_empty());
        assert!(declared("#[lunar::export(c_header, c_header)] fn f() {}").is_empty());
    }

    #[test]
    fn other_attributes_and_items_are_not_front_ends() {
        assert!(
            declared("#[lunar::trace_event]\nfn x() {}\n#[other::hook(x)]\nfn y(_: &()) {}\n")
                .is_empty()
        );
        assert!(declared("#[lunar::hook(android_vh_x)]\nstruct S;\n").is_empty());
        // Attributes after the front end belong to the same item.
        assert_eq!(
            declared("#[doc = \"\"]\n#[lunar::export]\n#[inline]\nfn x() {}\n"),
            [(
                "export",
                "# [ doc = \"\" ] # [ inline ] fn x ( ) { }".to_string()
            )]
        );
    }
}
