// SPDX-License-Identifier: GPL-2.0

//! The attribute macros on functions: `#[lunar::hook]`, `#[lunar::export]`, `#[lunar::c_fn]`
//! and `#[lunar::ioctl_handler]`.
//!
//! Each front end reads only its own options and the function's signature, then hands the
//! tokens to the `macro_rules!` backend with their spans intact. The front ends leave the
//! body unparsed and emit no `unsafe` of their own. The `#[lunar::c_fn]` front end repeats
//! the caller's `unsafe fn` at the caller's span so `unsafe_code` can report it there.
//!

use crate::block::{
    bracket,
    code,
    error,
    ident,
    paren,
    punct,
    Error,
    Result, //
};
use proc_macro::{
    Delimiter,
    Group,
    Ident,
    Literal,
    Spacing,
    Span,
    TokenStream,
    TokenTree, //
};

fn is_punct(token: Option<&TokenTree>, ch: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == ch)
}

fn is_ident(token: Option<&TokenTree>, name: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if ident.to_string() == name)
}

/// One option of an attribute: `name` or `name = value`.
struct Opt {
    name: Ident,
    value: Option<Vec<TokenTree>>,
}

impl Opt {
    fn key(&self) -> String {
        self.name.to_string()
    }

    fn flag(&self) -> Result<()> {
        match &self.value {
            None => Ok(()),
            Some(_) => error(self.name.span(), format!("`{}` takes no value", self.name)),
        }
    }

    fn token(&self) -> Result<TokenTree> {
        match self.value.as_deref() {
            Some([token]) => Ok(token.clone()),
            _ => error(
                self.name.span(),
                format!("`{}` needs one value: `{} = ...`", self.name, self.name),
            ),
        }
    }

    fn ident(&self) -> Result<Ident> {
        match self.token()? {
            TokenTree::Ident(ident) => Ok(ident),
            other => error(other.span(), format!("`{}` takes a name", self.name)),
        }
    }

    fn string(&self) -> Result<Literal> {
        match self.token()? {
            TokenTree::Literal(literal) if crate::block::plain_string(&literal).is_some() => {
                Ok(literal)
            }
            other => error(
                other.span(),
                format!("`{}` takes a plain string literal", self.name),
            ),
        }
    }
}

/// Splits `a, b = c, ..` into options; a leading bare name may be positional (`hook(NAME)`).
fn options(tokens: TokenStream) -> Result<Vec<Opt>> {
    let mut input = tokens.into_iter().peekable();
    let mut out = Vec::new();
    while input.peek().is_some() {
        let name = match input.next() {
            Some(TokenTree::Ident(ident)) => ident,
            Some(other) => return error(other.span(), "expected an option name"),
            None => unreachable!(),
        };
        let mut value = None;
        if is_punct(input.peek(), '=') {
            input.next();
            let mut tokens = Vec::new();
            while input.peek().is_some() && !is_punct(input.peek(), ',') {
                tokens.push(input.next().unwrap());
            }
            if tokens.is_empty() {
                return error(name.span(), format!("`{name}` needs a value after `=`"));
            }
            value = Some(tokens);
        }
        match input.next() {
            None => (),
            Some(TokenTree::Punct(punct)) if punct.as_char() == ',' => (),
            Some(other) => return error(other.span(), "expected `,` between options"),
        }
        if out.iter().any(|opt: &Opt| opt.key() == name.to_string()) {
            return error(name.span(), format!("`{name}` is given twice"));
        }
        out.push(Opt { name, value });
    }
    Ok(out)
}

/// One parameter of a function.
struct Param {
    /// `#[c_type = ".."]` and the like, each as `# [ .. ]`, with the attribute's name.
    attrs: Vec<(String, TokenStream)>,
    /// The pattern tokens before the `:`.
    pat: Vec<TokenTree>,
    /// The type tokens after the `:`.
    ty: TokenStream,
}

impl Param {
    /// The name when the pattern is a plain identifier, with or without `ref` and `mut`: a C
    /// declaration made from the parameter does not see them.
    fn name(&self) -> Option<&Ident> {
        let mut pat = self.pat.as_slice();
        for binding in ["ref", "mut"] {
            match pat {
                [TokenTree::Ident(word), rest @ ..] if word.to_string() == binding => pat = rest,
                _ => {}
            }
        }
        match pat {
            [TokenTree::Ident(ident)] if ident.to_string() != "_" => Some(ident),
            _ => None,
        }
    }

    fn tokens(&self, with_attrs: bool) -> TokenStream {
        let mut out = TokenStream::new();
        if with_attrs {
            for (_, attr) in &self.attrs {
                out.extend(attr.clone());
            }
        }
        out.extend(self.pat.iter().cloned());
        out.extend([punct(':')]);
        out.extend(self.ty.clone());
        out
    }
}

/// A function as written: `#[attrs] vis [unsafe] [extern "C"] fn name(params) [-> R] { .. }`.
struct Function {
    attrs: Vec<TokenStream>,
    vis: TokenStream,
    unsafety: Option<Ident>,
    abi: Option<TokenStream>,
    fn_token: Ident,
    name: Ident,
    params: Vec<Param>,
    params_span: Span,
    ret: Option<TokenStream>,
    body: Group,
}

/// Splits a parenthesized parameter list at its top-level commas.
fn params(group: &Group) -> Result<Vec<Param>> {
    let mut input = group.stream().into_iter().peekable();
    let mut out = Vec::new();
    while input.peek().is_some() {
        let mut attrs = Vec::new();
        while is_punct(input.peek(), '#') {
            let hash = input.next().unwrap();
            match input.next() {
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
                    let name = match group.stream().into_iter().next() {
                        Some(TokenTree::Ident(ident)) => ident.to_string(),
                        _ => String::new(),
                    };
                    attrs.push((
                        name,
                        TokenStream::from_iter([hash, TokenTree::Group(group)]),
                    ));
                }
                _ => return error(hash.span(), "expected `#[...]`"),
            }
        }
        let mut pat = Vec::new();
        loop {
            match input.next() {
                Some(TokenTree::Punct(punct))
                    if punct.as_char() == ':' && punct.spacing() == Spacing::Alone =>
                {
                    break
                }
                Some(TokenTree::Punct(punct))
                    if punct.as_char() == ':' && is_punct(input.peek(), ':') =>
                {
                    pat.push(TokenTree::Punct(punct));
                    pat.push(input.next().unwrap());
                }
                Some(token) => pat.push(token),
                None => return error(group.span(), "expected `pattern: Type` in the parameters"),
            }
        }
        let mut ty = TokenStream::new();
        let mut angles = 0usize;
        let mut previous: Option<char> = None;
        while let Some(token) = input.peek() {
            if let TokenTree::Punct(punct) = token {
                let ch = punct.as_char();
                match ch {
                    ',' if angles == 0 => break,
                    '<' => angles += 1,
                    '>' if angles > 0 && previous != Some('-') => angles -= 1,
                    _ => (),
                }
                previous = Some(ch);
            } else {
                previous = None;
            }
            ty.extend(input.next());
        }
        if pat.is_empty() || ty.is_empty() {
            return error(group.span(), "expected `pattern: Type` in the parameters");
        }
        input.next();
        out.push(Param { attrs, pat, ty });
    }
    Ok(out)
}

fn function(item: TokenStream, what: &str) -> Result<Function> {
    let mut input = item.into_iter().peekable();
    let mut attrs = Vec::new();
    while is_punct(input.peek(), '#') {
        let hash = input.next().unwrap();
        match input.next() {
            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
                attrs.push(TokenStream::from_iter([hash, TokenTree::Group(group)]));
            }
            _ => return error(hash.span(), "expected `#[...]`"),
        }
    }
    let mut vis = TokenStream::new();
    if is_ident(input.peek(), "pub") {
        vis.extend(input.next());
        if let Some(TokenTree::Group(group)) = input.peek() {
            if group.delimiter() == Delimiter::Parenthesis {
                vis.extend(input.next());
            }
        }
    }
    let mut unsafety = None;
    let mut abi = None;
    loop {
        match input.peek() {
            Some(TokenTree::Ident(ident))
                if ident.to_string() == "unsafe" && unsafety.is_none() =>
            {
                let Some(TokenTree::Ident(ident)) = input.next() else {
                    unreachable!()
                };
                unsafety = Some(ident);
            }
            Some(TokenTree::Ident(ident)) if ident.to_string() == "extern" && abi.is_none() => {
                let mut tokens = TokenStream::from_iter(input.next());
                if let Some(TokenTree::Literal(_)) = input.peek() {
                    tokens.extend(input.next());
                }
                abi = Some(tokens);
            }
            _ => break,
        }
    }
    let fn_token = match input.next() {
        Some(TokenTree::Ident(ident)) if ident.to_string() == "fn" => ident,
        Some(other) => {
            return error(
                other.span(),
                format!("{what} goes on a function: `fn name(..) {{ .. }}`"),
            )
        }
        None => return error(Span::call_site(), format!("{what} goes on a function")),
    };
    let name = match input.next() {
        Some(TokenTree::Ident(ident)) => ident,
        Some(other) => return error(other.span(), "expected the function's name"),
        None => return error(fn_token.span(), "expected the function's name"),
    };
    if is_punct(input.peek(), '<') {
        return error(
            name.span(),
            format!("{what} needs a concrete function; write one function per type instead of a generic one"),
        );
    }
    let group = match input.next() {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => group,
        Some(other) => return error(other.span(), "expected the parameters"),
        None => return error(name.span(), "expected the parameters"),
    };
    let params = params(&group)?;
    let mut ret = None;
    if is_punct(input.peek(), '-') {
        let mut tokens = TokenStream::new();
        input.next();
        if !is_punct(input.peek(), '>') {
            return error(name.span(), "expected `->`");
        }
        input.next();
        while let Some(token) = input.peek() {
            if matches!(token, TokenTree::Group(group) if group.delimiter() == Delimiter::Brace) {
                break;
            }
            if is_ident(Some(token), "where") {
                return error(token.span(), format!("{what} takes no `where` clause"));
            }
            tokens.extend(input.next());
        }
        ret = Some(tokens);
    }
    if is_ident(input.peek(), "where") {
        return error(
            input.peek().unwrap().span(),
            format!("{what} takes no `where` clause"),
        );
    }
    let body = match input.next() {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => group,
        Some(other) => return error(other.span(), "expected the function's body"),
        None => return error(name.span(), "expected the function's body"),
    };
    if let Some(extra) = input.next() {
        return error(extra.span(), "unexpected tokens after the function");
    }
    Ok(Function {
        attrs,
        vis,
        unsafety,
        abi,
        fn_token,
        name,
        params,
        params_span: group.span(),
        ret,
        body,
    })
}

impl Function {
    fn param_list(&self, with_attrs: bool) -> TokenTree {
        let mut list = TokenStream::new();
        for param in &self.params {
            list.extend(param.tokens(with_attrs));
            list.extend([punct(',')]);
        }
        let mut group = Group::new(Delimiter::Parenthesis, list);
        group.set_span(self.params_span);
        TokenTree::Group(group)
    }

    fn arrow_ret(&self) -> TokenStream {
        let mut out = TokenStream::new();
        if let Some(ret) = &self.ret {
            out.extend([
                TokenTree::Punct(proc_macro::Punct::new('-', Spacing::Joint)),
                punct('>'),
            ]);
            out.extend(ret.clone());
        }
        out
    }

    /// The function itself, as written, without the given parameter attributes.
    fn plain(&self, drop_param_attrs: &[&str]) -> TokenStream {
        let mut out = TokenStream::new();
        for attr in &self.attrs {
            out.extend(attr.clone());
        }
        out.extend(self.vis.clone());
        out.extend(self.unsafety.clone().map(TokenTree::Ident));
        out.extend(self.abi.clone().unwrap_or_default());
        out.extend([
            TokenTree::Ident(self.fn_token.clone()),
            TokenTree::Ident(self.name.clone()),
        ]);
        let mut list = TokenStream::new();
        for param in &self.params {
            for (name, attr) in &param.attrs {
                if !drop_param_attrs.contains(&name.as_str()) {
                    list.extend(attr.clone());
                }
            }
            list.extend(param.tokens(false));
            list.extend([punct(',')]);
        }
        let mut group = Group::new(Delimiter::Parenthesis, list);
        group.set_span(self.params_span);
        out.extend([TokenTree::Group(group)]);
        out.extend(self.arrow_ret());
        out.extend([TokenTree::Group(self.body.clone())]);
        out
    }

    fn reject_param_attrs(&self, what: &str, allowed: &[&str]) -> Result<()> {
        for param in &self.params {
            for (name, attr) in &param.attrs {
                if !allowed.contains(&name.as_str()) {
                    let span = attr.clone().into_iter().next().unwrap().span();
                    return error(
                        span,
                        format!("{what} takes no parameter attribute `{name}`"),
                    );
                }
            }
        }
        Ok(())
    }

    fn reject_attr(&self, name: &str, message: &str) -> Result<()> {
        for attr in &self.attrs {
            let mut tokens = attr.clone().into_iter();
            tokens.next();
            if let Some(TokenTree::Group(group)) = tokens.next() {
                if is_ident(group.stream().into_iter().next().as_ref(), name) {
                    return error(group.span(), message);
                }
            }
        }
        Ok(())
    }
}

/// The visibility that items inside a module `NAME` next to the function need to be seen
/// exactly where the function is seen.
fn inner_vis(vis: &TokenStream) -> Result<TokenStream> {
    let tokens: Vec<TokenTree> = vis.clone().into_iter().collect();
    Ok(match tokens.as_slice() {
        [] => code("pub(super)"),
        [TokenTree::Ident(_)] => code("pub"),
        [TokenTree::Ident(_), TokenTree::Group(group)] => {
            let inner: Vec<String> = group.stream().into_iter().map(|t| t.to_string()).collect();
            match inner
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice()
            {
                ["crate"] => code("pub(crate)"),
                ["self"] => code("pub(super)"),
                ["super"] => code("pub(in super::super)"),
                ["in", "crate", ..] => vis.clone(),
                _ => return error(group.span(), "use pub, pub(crate) or pub(super) here"),
            }
        }
        _ => return error(Span::call_site(), "unexpected visibility"),
    })
}

fn compile_error(result: Result<TokenStream>) -> TokenStream {
    result.unwrap_or_else(Error::into_tokens)
}

fn fresh(text: &str) -> TokenTree {
    ident(text)
}

// ---------------------------------------------------------------------------------------------
// #[lunar::hook]

enum HookKind {
    Catalogue,
    Permanent,
    Abi,
    Bridge,
}

fn hook(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let opts = options(attr)?;
    let Some((first, rest)) = opts.split_first() else {
        return error(
            Span::call_site(),
            "#[lunar::hook] needs the hook's name: #[lunar::hook(android_vh_..)]",
        );
    };
    if first.value.is_some() {
        return error(
            first.name.span(),
            "the hook's name comes first: #[lunar::hook(android_vh_.., ..)]",
        );
    }
    let hook = first.name.clone();
    let mut kind = HookKind::Catalogue;
    let mut symbol = None;
    let mut late = None;
    for opt in rest {
        match opt.key().as_str() {
            "symbol" => symbol = Some(opt.ident()?),
            "late" => {
                opt.flag()?;
                late = Some(opt.name.span());
            }
            key @ ("permanent" | "abi" | "bridge") => {
                opt.flag()?;
                if !matches!(kind, HookKind::Catalogue) {
                    return error(opt.name.span(), "a hook is one of permanent, abi or bridge");
                }
                kind = match key {
                    "permanent" => HookKind::Permanent,
                    "abi" => HookKind::Abi,
                    _ => HookKind::Bridge,
                };
            }
            other => {
                return error(
                    opt.name.span(),
                    format!("unknown hook option `{other}`; the options are symbol = .., late, permanent, abi and bridge"),
                )
            }
        }
    }
    let function = function(item, "#[lunar::hook]")?;
    function.reject_param_attrs("#[lunar::hook]", &[])?;
    if function.abi.is_some() {
        return error(
            function.fn_token.span(),
            "a hook handler is a plain Rust function; leave out `extern`",
        );
    }
    if function.ret.is_some() {
        return error(
            function.name.span(),
            "a hook handler returns nothing; it writes its outputs through its parameters",
        );
    }
    if function.unsafety.is_some() {
        return error(function.name.span(), "a hook handler is a safe function");
    }
    let hook_name = hook.to_string();
    let restricted = hook_name.starts_with("android_rvh_") || hook_name.starts_with("lunar_rvh_");
    if let Some(span) = late {
        if restricted || matches!(kind, HookKind::Abi | HookKind::Bridge) {
            return error(
                span,
                "only a catalogue hook or a permanent one runs late; restricted, abi and bridge hooks have no order",
            );
        }
    }
    let name = function.name.clone();
    let id = symbol.unwrap_or_else(|| hook.clone());
    let marker_text = format!("__LunarHook_{name}");
    let marker = fresh(&marker_text);
    let vis = function.vis.clone();
    let inner = inner_vis(&vis)?;
    let metas = code("doc(hidden), allow(non_camel_case_types, dead_code)");

    let mut out = function.plain(&[]);
    let mut decl = TokenStream::new();
    match kind {
        HookKind::Catalogue | HookKind::Permanent => {
            let Some((data, others)) = function.params.split_first() else {
                return error(
                    function.params_span,
                    "a hook handler takes its data first: `data: &T`",
                );
            };
            if !is_punct(data.ty.clone().into_iter().next().as_ref(), '&') {
                return error(
                    function.params_span,
                    "a hook handler takes its data first: `data: &T`",
                );
            }
            if others.is_empty() {
                return error(
                    function.params_span,
                    "a hook handler takes the hook's arguments after its data",
                );
            }
            // __lunar_hook_table!(HOOK, [metas] VIS struct MARKER as ID [@permanent] [@late];
            //     (__data: &T, __a0, ..), [NAME]);
            decl.extend(TokenStream::from_iter([
                TokenTree::Ident(hook.clone()),
                punct(','),
            ]));
            decl.extend([bracket(metas)]);
            decl.extend(vis.clone());
            decl.extend([
                ident("struct"),
                marker.clone(),
                ident("as"),
                TokenTree::Ident(id),
            ]);
            if matches!(kind, HookKind::Permanent) {
                if restricted {
                    return error(
                        hook.span(),
                        "a restricted hook cannot be permanent; module! registers it",
                    );
                }
                decl.extend([punct('@'), ident("permanent")]);
            }
            if late.is_some() {
                decl.extend([punct('@'), ident("late")]);
            }
            decl.extend([punct(';')]);
            let mut args = TokenStream::from_iter([fresh("__lunar_data"), punct(':')]);
            args.extend(data.ty.clone());
            for index in 0..others.len() {
                args.extend([punct(','), fresh(&format!("__lunar_arg{index}"))]);
            }
            decl.extend([paren(args), punct(',')]);
            decl.extend([bracket(TokenStream::from_iter([TokenTree::Ident(
                name.clone(),
            )]))]);
            out.extend(code("::lunar::__lunar_hook_table!"));
            out.extend([paren(decl), punct(';')]);
        }
        HookKind::Abi | HookKind::Bridge => {
            // __vendor_hook! { [metas] VIS [bridge|struct] MARKER: HOOK as ID (..) => NAME; }
            let mut list = TokenStream::new();
            let params: &[Param] = if matches!(kind, HookKind::Abi) {
                let Some((data, others)) = function.params.split_first() else {
                    return error(
                        function.params_span,
                        "an abi hook handler takes its data first: `data: &T`",
                    );
                };
                if !is_punct(data.ty.clone().into_iter().next().as_ref(), '&') {
                    return error(
                        function.params_span,
                        "an abi hook handler takes its data first: `data: &T`",
                    );
                }
                list.extend([fresh("__lunar_data"), punct(':')]);
                list.extend(data.ty.clone());
                list.extend([punct(',')]);
                others
            } else {
                &function.params
            };
            for (index, param) in params.iter().enumerate() {
                list.extend([fresh(&format!("__lunar_arg{index}")), punct(':')]);
                list.extend(param.ty.clone());
                list.extend([punct(',')]);
            }
            for meta in ["doc(hidden)", "allow(non_camel_case_types, dead_code)"] {
                decl.extend([punct('#'), bracket(code(meta))]);
            }
            decl.extend(vis.clone());
            decl.extend([
                ident(if matches!(kind, HookKind::Bridge) {
                    "bridge"
                } else {
                    "struct"
                }),
                marker.clone(),
                punct(':'),
                TokenTree::Ident(hook.clone()),
                ident("as"),
                TokenTree::Ident(id),
                paren(list),
                TokenTree::Punct(proc_macro::Punct::new('=', Spacing::Joint)),
                punct('>'),
                TokenTree::Ident(name.clone()),
                punct(';'),
            ]);
            out.extend(code(if restricted {
                "::lunar::__restricted_vendor_hook!"
            } else {
                "::lunar::__vendor_hook!"
            }));
            out.extend([crate::block::brace(decl)]);
        }
    }

    // The module next to the function: the marker as `Hook` and the registration entries.
    let mut items = TokenStream::new();
    items.extend(code("#[doc = \" The hook marker of this handler.\"]"));
    items.extend(inner.clone());
    items.extend(code("type Hook ="));
    items.extend(code("super::"));
    items.extend([marker]);
    items.extend([punct(';')]);
    let normal = !restricted && matches!(kind, HookKind::Catalogue | HookKind::Abi);
    if normal {
        items.extend(code("#[doc = \" Attaches the hook with static data; dropping the result detaches it.\"] #[inline(always)]"));
        items.extend(inner.clone());
        items.extend(code(
            "fn register(data: &'static <Hook as ::lunar::vendor_hook::VendorHook>::Data) \
             -> ::lunar::error::Result<::lunar::vendor_hook::Registration<Hook>> { \
             ::lunar::vendor_hook::Registration::new_static(data) }",
        ));
        items.extend(code(
            "#[doc = \" Allocates the data and attaches the hook with it.\"] #[inline(always)]",
        ));
        items.extend(inner.clone());
        items.extend(code(
            "fn register_owned(data: <Hook as ::lunar::vendor_hook::VendorHook>::Data) \
             -> ::lunar::error::Result<::lunar::vendor_hook::Registration<Hook>> { \
             ::lunar::vendor_hook::Registration::new(data, ::lunar::alloc::flags::GFP_KERNEL) }",
        ));
    }
    if matches!(kind, HookKind::Permanent) {
        items.extend(code(
            "#[doc = \" Attaches the hook for a permanent module.\"] #[inline(always)]",
        ));
        items.extend(inner.clone());
        items.extend(code(
            "fn register_permanent(data: &'static <Hook as ::lunar::vendor_hook::PermanentHook>::Data, \
             forever: ::lunar::module::Forever) \
             -> ::lunar::error::Result<::lunar::vendor_hook::Permanent<Hook>> { \
             ::lunar::vendor_hook::Permanent::register(data, forever) }",
        ));
    }
    out.extend(code("#[doc(hidden)] #[allow(dead_code)]"));
    out.extend(vis);
    out.extend([ident("mod"), TokenTree::Ident(name)]);
    out.extend([crate::block::brace(items)]);
    Ok(out)
}

/// See `lunar::hook`.
pub(crate) fn hook_attribute(attr: TokenStream, item: TokenStream) -> TokenStream {
    compile_error(hook(attr, item))
}

// ---------------------------------------------------------------------------------------------
// #[lunar::export]

fn export(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let opts = options(attr)?;
    let mut metas = TokenStream::new();
    let mut header = false;
    let mut symbol = None;
    let mut id = None;
    let mut context = None;
    let mut native_only = None;
    for opt in &opts {
        let key = opt.key();
        match key.as_str() {
            "c_header" => {
                opt.flag()?;
                header = true;
            }
            "gpl" => {
                opt.flag()?;
                metas.extend([punct('#'), bracket(code("gpl"))]);
                native_only.get_or_insert(opt.name.clone());
            }
            "namespace" | "crc_pin" | "c_return" => {
                let value = opt.string()?;
                let mut inner = TokenStream::from_iter([ident(&key), punct('=')]);
                inner.extend([TokenTree::Literal(value)]);
                metas.extend([punct('#'), bracket(inner)]);
                native_only.get_or_insert(opt.name.clone());
            }
            "context" => {
                context = Some(opt.ident()?);
                native_only.get_or_insert(opt.name.clone());
            }
            "symbol" => symbol = Some(opt.ident()?),
            "id" => id = Some(opt.ident()?),
            other => {
                return error(
                    opt.name.span(),
                    format!(
                        "unknown export option `{other}`; the options are gpl, namespace, crc_pin, \
                         c_return, context, symbol, id and c_header"
                    ),
                )
            }
        }
    }
    let function = function(item, "#[lunar::export]")?;
    if function.abi.is_some() {
        return error(
            function.fn_token.span(),
            "an export is a plain Rust function; lunar writes the C bridge",
        );
    }
    if header {
        if let Some(name) = native_only {
            return error(
                name.span(),
                format!("a c_header bridge takes no `{name}`; its C wrapper declares the export"),
            );
        }
        function.reject_param_attrs("a c_header bridge", &[])?;
    } else {
        if let Some(id) = &id {
            return error(id.span(), "only a c_header bridge takes `id`");
        }
        function.reject_param_attrs("#[lunar::export]", &["c_type"])?;
    }
    function.reject_attr(
        "export_name",
        "lunar names the export; leave out #[export_name]",
    )?;
    function.reject_attr(
        "no_mangle",
        "lunar names the export; leave out #[no_mangle]",
    )?;

    let mut out = TokenStream::new();
    let mut decl = TokenStream::new();
    if header {
        decl.extend([punct('#'), bracket(code("c_header"))]);
    }
    decl.extend(metas);
    match &symbol {
        None => {
            for attr in &function.attrs {
                decl.extend(attr.clone());
            }
        }
        Some(_) => out.extend(function.plain(&["c_type"])),
    }
    if let Some(context) = context {
        decl.extend([
            ident("context"),
            punct(':'),
            TokenTree::Ident(context),
            punct(','),
        ]);
    }
    decl.extend(function.vis.clone());
    decl.extend(function.unsafety.clone().map(TokenTree::Ident));
    decl.extend([TokenTree::Ident(function.fn_token.clone())]);
    match &symbol {
        None => decl.extend([TokenTree::Ident(function.name.clone())]),
        Some(symbol) => decl.extend([TokenTree::Ident(symbol.clone())]),
    }
    if let Some(id) = id {
        decl.extend([ident("as"), TokenTree::Ident(id)]);
    }
    match &symbol {
        None => {
            decl.extend([function.param_list(true)]);
            decl.extend(function.arrow_ret());
            decl.extend([TokenTree::Group(function.body.clone())]);
        }
        Some(_) => {
            // The forwarding form needs a name for every parameter.
            let mut list = TokenStream::new();
            for (index, param) in function.params.iter().enumerate() {
                for (_, attr) in &param.attrs {
                    list.extend(attr.clone());
                }
                match param.name() {
                    Some(name) => list.extend([TokenTree::Ident(name.clone())]),
                    None => list.extend([fresh(&format!("__lunar_arg{index}"))]),
                }
                list.extend([punct(':')]);
                list.extend(param.ty.clone());
                list.extend([punct(',')]);
            }
            let mut group = Group::new(Delimiter::Parenthesis, list);
            group.set_span(function.params_span);
            decl.extend([TokenTree::Group(group)]);
            decl.extend(function.arrow_ret());
            decl.extend([
                TokenTree::Punct(proc_macro::Punct::new('=', Spacing::Joint)),
                punct('>'),
                TokenTree::Ident(function.name.clone()),
                punct(';'),
            ]);
        }
    }
    out.extend(code("::lunar::__export!"));
    out.extend([crate::block::brace(decl)]);
    Ok(out)
}

/// See `lunar::export`.
pub(crate) fn export_attribute(attr: TokenStream, item: TokenStream) -> TokenStream {
    compile_error(export(attr, item))
}

// ---------------------------------------------------------------------------------------------
// #[lunar::c_fn]

fn c_fn(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let mut tokens = attr.into_iter();
    match (tokens.next(), tokens.next()) {
        (Some(TokenTree::Ident(_)), None) => (),
        _ => {
            return error(
                Span::call_site(),
                "#[lunar::c_fn] takes the C function's name: #[lunar::c_fn(c_name)]",
            )
        }
    }
    let function = function(item, "#[lunar::c_fn]")?;
    function.reject_param_attrs("#[lunar::c_fn]", &[])?;
    function.reject_attr(
        "no_mangle",
        "#[lunar::c_fn] adds #[no_mangle]; leave it out",
    )?;
    if let Some(abi) = &function.abi {
        let span = abi.clone().into_iter().next().unwrap().span();
        return error(
            span,
            "#[lunar::c_fn] makes the function extern \"C\"; leave out `extern`",
        );
    }
    // `lunar::__c_fn!` adds `#[no_mangle]` and `extern "C"`. It allows the unsafe attribute, so
    // the function may stand in a crate that denies or forbids unsafe code.
    let mut decl = TokenStream::new();
    let unsafety = function.unsafety.clone().map(TokenTree::Ident);
    decl.extend([bracket(unsafety.into_iter().collect())]);
    for attr in &function.attrs {
        decl.extend(attr.clone());
    }
    decl.extend(function.vis.clone());
    decl.extend([
        TokenTree::Ident(function.fn_token.clone()),
        TokenTree::Ident(function.name.clone()),
    ]);
    decl.extend([function.param_list(false)]);
    decl.extend(function.arrow_ret());
    decl.extend([TokenTree::Group(function.body.clone())]);
    let mut out = code("::lunar::__c_fn!");
    out.extend([crate::block::brace(decl)]);
    if let Some(unsafety) = &function.unsafety {
        out.extend(unsafe_fn_marker(unsafety.span()));
    }
    Ok(out)
}

/// An unused `unsafe fn` written at the caller's `unsafe`, so that `unsafe_code` still judges an
/// `unsafe fn` that `lunar::__c_fn!` writes out.
///
/// The function that `lunar::__c_fn!` writes takes the macro's span, which allows unsafe code. A
/// token from the attribute's own output counts as an external macro's, and rustc does not report
/// `unsafe_code` there either. This copy carries the caller's span on every token.
fn unsafe_fn_marker(span: Span) -> TokenStream {
    fn respan(stream: TokenStream, span: Span) -> TokenStream {
        stream
            .into_iter()
            .map(|token| match token {
                TokenTree::Group(group) => {
                    let mut new = Group::new(group.delimiter(), respan(group.stream(), span));
                    new.set_span(span);
                    TokenTree::Group(new)
                }
                mut other => {
                    other.set_span(span);
                    other
                }
            })
            .collect()
    }
    respan(
        code("const _: () = { #[allow(dead_code)] unsafe fn __lunar_c_fn_unsafe() {} };"),
        span,
    )
}

/// See `lunar::c_fn`.
pub(crate) fn c_fn_attribute(attr: TokenStream, item: TokenStream) -> TokenStream {
    compile_error(c_fn(attr, item))
}

// ---------------------------------------------------------------------------------------------
// #[lunar::ioctl_handler]

fn ioctl_handler(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let mut entry = None;
    for opt in options(attr)? {
        match opt.key().as_str() {
            "entry" => entry = Some(opt.ident()?),
            other => {
                return error(
                    opt.name.span(),
                    format!("unknown ioctl_handler option `{other}`; the option is entry = name"),
                )
            }
        }
    }
    let function = function(item, "#[lunar::ioctl_handler]")?;
    function.reject_param_attrs("#[lunar::ioctl_handler]", &[])?;
    if function.unsafety.is_some() || function.abi.is_some() {
        return error(
            function.name.span(),
            "an ioctl handler is a safe Rust function",
        );
    }
    let signature = "an ioctl handler is `fn name(arg: UserArg) -> i32 { .. }`";
    let [param] = function.params.as_slice() else {
        return error(function.params_span, signature);
    };
    let ty: Vec<String> = param
        .ty
        .clone()
        .into_iter()
        .map(|t| t.to_string())
        .collect();
    let ret: Vec<String> = function
        .ret
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.to_string())
        .collect();
    if ty.last().map(String::as_str) != Some("UserArg")
        || ty.first().map(String::as_str) == Some("impl")
        || ret != ["i32"]
    {
        return error(function.params_span, signature);
    }
    // The backend binds the argument by its name alone (no `mut`).
    let Some(arg) = param.name().filter(|_| param.pat.len() == 1) else {
        return error(function.params_span, "name the ioctl handler's argument");
    };
    let mut decl = TokenStream::new();
    for attr in &function.attrs {
        decl.extend(attr.clone());
    }
    decl.extend(function.vis.clone());
    decl.extend([
        TokenTree::Ident(function.fn_token.clone()),
        TokenTree::Ident(function.name.clone()),
    ]);
    if let Some(entry) = entry {
        decl.extend([ident("as"), TokenTree::Ident(entry)]);
    }
    decl.extend([paren(TokenStream::from_iter([TokenTree::Ident(
        arg.clone(),
    )]))]);
    decl.extend([TokenTree::Group(function.body.clone())]);
    let mut out = code("::lunar::__ioctl_handler!");
    out.extend([crate::block::brace(decl)]);
    // The backend takes the argument as `UserArg` whatever the signature says: make the
    // compiler resolve the written type and check that it is that type.
    let mut check = code("fn __lunar_ioctl_arg");
    check.extend([paren({
        let mut list = code("_ :");
        list.extend(param.ty.clone());
        list
    })]);
    check.extend(code(
        "{} let _: fn(::lunar::miscdevice::UserArg) = __lunar_ioctl_arg;",
    ));
    out.extend(code("const _: () ="));
    out.extend([crate::block::brace(check)]);
    out.extend([punct(';')]);
    Ok(out)
}

/// See `lunar::ioctl_handler`.
pub(crate) fn ioctl_handler_attribute(attr: TokenStream, item: TokenStream) -> TokenStream {
    compile_error(ioctl_handler(attr, item))
}
