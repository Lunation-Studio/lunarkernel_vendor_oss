// SPDX-License-Identifier: GPL-2.0

//! The shared parser of lunar's declaration blocks.
//!
//! A block is a comma-separated list of items. An item is either a key with a value
//! (`perm: group_rw`) or an entry, which may carry attributes, a visibility, a type and a
//! nested block (`pub(crate) DEBUG: u32 { default: 10 }`). The parser only splits the tokens;
//! each macro decides which names are keys and what their values mean.

use proc_macro::{
    Delimiter,
    Group,
    Ident,
    Literal,
    Punct,
    Spacing,
    Span,
    TokenStream,
    TokenTree, //
};

/// An error at a source position.
pub(crate) struct Error {
    pub(crate) span: Span,
    pub(crate) message: String,
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// Builds an error at `span`.
pub(crate) fn error<T>(span: Span, message: impl Into<String>) -> Result<T> {
    Err(Error {
        span,
        message: message.into(),
    })
}

impl Error {
    /// `compile_error!("...")` at the error's position.
    pub(crate) fn into_tokens(self) -> TokenStream {
        let mut ident = Ident::new("compile_error", self.span);
        ident.set_span(self.span);
        let mut bang = Punct::new('!', Spacing::Alone);
        bang.set_span(self.span);
        let mut message = Literal::string(&self.message);
        message.set_span(self.span);
        let mut group = Group::new(Delimiter::Brace, TokenTree::Literal(message).into());
        group.set_span(self.span);
        TokenStream::from_iter([
            TokenTree::Ident(ident),
            TokenTree::Punct(bang),
            TokenTree::Group(group),
        ])
    }
}

/// One item of a block.
pub(crate) struct Item {
    /// Outer attributes, each as `# [ ... ]`.
    pub(crate) attrs: Vec<TokenStream>,
    /// `pub`, `pub(crate)` or nothing.
    pub(crate) vis: TokenStream,
    pub(crate) name: Ident,
    /// Whether a `:` followed the name.
    pub(crate) colon: bool,
    /// The tokens after the `:`, without a trailing brace group.
    pub(crate) head: Vec<TokenTree>,
    /// A trailing brace group.
    pub(crate) body: Option<Group>,
}

impl Item {
    /// The span of the item's name.
    pub(crate) fn span(&self) -> Span {
        self.name.span()
    }

    /// The name as text.
    pub(crate) fn key(&self) -> String {
        self.name.to_string()
    }

    /// The whole value of a key: everything after the `:`.
    pub(crate) fn value(&self) -> Result<TokenStream> {
        if !self.colon {
            return error(
                self.span(),
                format!("`{}` needs a value: `{}: ...`", self.name, self.name),
            );
        }
        let mut tokens = TokenStream::from_iter(self.head.iter().cloned());
        tokens.extend(self.body.iter().cloned().map(TokenTree::Group));
        if tokens.is_empty() {
            return error(self.span(), format!("`{}` needs a value", self.name));
        }
        Ok(tokens)
    }

    /// Rejects attributes and visibility on a key.
    pub(crate) fn plain(&self) -> Result<()> {
        if !self.attrs.is_empty() || !self.vis.is_empty() {
            return error(
                self.span(),
                format!("`{}` cannot have attributes or a visibility", self.name),
            );
        }
        Ok(())
    }

    /// The value as a single token.
    pub(crate) fn token(&self) -> Result<TokenTree> {
        let value = self.value()?;
        let mut tokens = value.into_iter();
        match (tokens.next(), tokens.next()) {
            (Some(token), None) => Ok(token),
            _ => error(self.span(), format!("`{}` takes a single value", self.name)),
        }
    }

    /// The value as an identifier.
    pub(crate) fn ident(&self) -> Result<Ident> {
        match self.token()? {
            TokenTree::Ident(ident) => Ok(ident),
            other => error(other.span(), format!("`{}` takes a name", self.name)),
        }
    }

    /// The value as a plain string literal (no escapes), with its text.
    pub(crate) fn string(&self) -> Result<(Literal, String)> {
        match self.token()? {
            TokenTree::Literal(literal) => match plain_string(&literal) {
                Some(text) => Ok((literal, text)),
                None => error(
                    literal.span(),
                    format!(
                        "`{}` takes a plain string literal without escapes",
                        self.name
                    ),
                ),
            },
            other => error(
                other.span(),
                format!("`{}` takes a string literal", self.name),
            ),
        }
    }

    /// The nested block of an entry.
    pub(crate) fn block(&self) -> Result<Vec<Item>> {
        match &self.body {
            Some(group) => parse(group.stream()),
            None => error(
                self.span(),
                format!("`{}` needs a block: `{} {{ ... }}`", self.name, self.name),
            ),
        }
    }

    /// The type of an entry (`NAME: TYPE { .. }`), if any.
    pub(crate) fn ty(&self) -> Option<TokenStream> {
        if self.colon && !self.head.is_empty() {
            Some(TokenStream::from_iter(self.head.iter().cloned()))
        } else {
            None
        }
    }
}

/// The text of a plain `"..."` literal without escapes.
pub(crate) fn plain_string(literal: &Literal) -> Option<String> {
    let text = literal.to_string();
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    if inner.contains('\\') || inner.contains('"') {
        return None;
    }
    Some(inner.to_owned())
}

fn is_punct(token: Option<&TokenTree>, ch: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == ch)
}

/// Splits a block into items.
pub(crate) fn parse(tokens: TokenStream) -> Result<Vec<Item>> {
    let mut input = tokens.into_iter().peekable();
    let mut items = Vec::new();
    while input.peek().is_some() {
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
        if matches!(input.peek(), Some(TokenTree::Ident(ident)) if ident.to_string() == "pub") {
            vis.extend(input.next());
            if let Some(TokenTree::Group(group)) = input.peek() {
                if group.delimiter() == Delimiter::Parenthesis {
                    vis.extend(input.next());
                }
            }
        }
        let name = match input.next() {
            Some(TokenTree::Ident(ident)) => ident,
            Some(other) => return error(other.span(), "expected a name"),
            None => return error(Span::call_site(), "expected a name"),
        };
        let mut colon = false;
        let mut head = Vec::new();
        if is_punct(input.peek(), ':') {
            colon = true;
            input.next();
            let mut angles = 0usize;
            let mut previous: Option<char> = None;
            while let Some(token) = input.peek() {
                if let TokenTree::Punct(punct) = token {
                    let ch = punct.as_char();
                    match ch {
                        ',' if angles == 0 => break,
                        '<' => angles += 1,
                        '>' if angles > 0 && previous != Some('-') && previous != Some('=') => {
                            angles -= 1
                        }
                        _ => (),
                    }
                    previous = Some(ch);
                } else {
                    previous = None;
                }
                head.push(input.next().unwrap());
            }
        }
        let mut body = None;
        if !colon {
            if let Some(TokenTree::Group(group)) = input.peek() {
                if group.delimiter() == Delimiter::Brace {
                    let Some(TokenTree::Group(group)) = input.next() else {
                        unreachable!()
                    };
                    body = Some(group);
                }
            }
        } else if let Some(TokenTree::Group(group)) = head.last() {
            if group.delimiter() == Delimiter::Brace {
                let Some(TokenTree::Group(group)) = head.pop() else {
                    unreachable!()
                };
                body = Some(group);
            }
        }
        match input.next() {
            None => (),
            Some(TokenTree::Punct(punct)) if punct.as_char() == ',' => (),
            Some(other) => return error(other.span(), "expected `,` after an item"),
        }
        items.push(Item {
            attrs,
            vis,
            name,
            colon,
            head,
            body,
        });
    }
    Ok(items)
}

/// Rejects a key that appears twice.
pub(crate) fn once<T>(slot: &mut Option<T>, item: &Item, value: T) -> Result<()> {
    if slot.is_some() {
        return error(item.span(), format!("`{}` is given twice", item.name));
    }
    *slot = Some(value);
    Ok(())
}

/// Parses Rust source text into tokens; for fixed text only.
pub(crate) fn code(text: &str) -> TokenStream {
    text.parse().expect("lunar_macros: fixed code must parse")
}

/// A group of tokens with the given delimiter.
pub(crate) fn group(delimiter: Delimiter, tokens: TokenStream) -> TokenTree {
    TokenTree::Group(Group::new(delimiter, tokens))
}

/// `[tokens]`.
pub(crate) fn bracket(tokens: TokenStream) -> TokenTree {
    group(Delimiter::Bracket, tokens)
}

/// `(tokens)`.
pub(crate) fn paren(tokens: TokenStream) -> TokenTree {
    group(Delimiter::Parenthesis, tokens)
}

/// `{tokens}`.
pub(crate) fn brace(tokens: TokenStream) -> TokenTree {
    group(Delimiter::Brace, tokens)
}

/// A string literal.
pub(crate) fn string(text: &str) -> TokenTree {
    TokenTree::Literal(Literal::string(text))
}

/// An identifier at the call site.
pub(crate) fn ident(text: &str) -> TokenTree {
    TokenTree::Ident(Ident::new(text, Span::call_site()))
}

/// Appends `key: value,`.
pub(crate) fn field(out: &mut TokenStream, key: &str, value: TokenTree) {
    out.extend([ident(key), punct(':'), value, punct(',')]);
}

/// A lone punctuation token.
pub(crate) fn punct(ch: char) -> TokenTree {
    TokenTree::Punct(Punct::new(ch, Spacing::Alone))
}

/// The permission named in a block, as an octal literal.
///
/// The names are `read_only` (0o444), `root_only` (0o600), `root_read` (0o400), `root_write`
/// (0o200), `group_rw` (0o660) and `group_read` (0o640); any other mode is an octal literal.
pub(crate) fn perm(item: &Item) -> Result<TokenTree> {
    let token = item.token()?;
    let mode = match &token {
        TokenTree::Ident(ident) => match ident.to_string().as_str() {
            "read_only" => "0o444",
            "root_only" => "0o600",
            "root_read" => "0o400",
            "root_write" => "0o200",
            "group_rw" => "0o660",
            "group_read" => "0o640",
            other => {
                return error(
                    ident.span(),
                    format!(
                        "unknown permission `{other}`: use read_only, root_only, root_read, \
                         root_write, group_rw, group_read or an octal literal such as 0o664 \
                         (leave `perm` out for 0o644)"
                    ),
                )
            }
        },
        TokenTree::Literal(literal) if literal.to_string().starts_with("0o") => return Ok(token),
        other => {
            return error(
                other.span(),
                "`perm` takes a permission name or an octal literal such as 0o664",
            )
        }
    };
    let mut literal: Literal = mode.parse().unwrap();
    literal.set_span(token.span());
    Ok(TokenTree::Literal(literal))
}

/// The default permission, 0o644.
pub(crate) fn default_perm() -> TokenTree {
    TokenTree::Literal("0o644".parse().unwrap())
}

/// The error for a key that a block does not take.
pub(crate) fn unknown(item: &Item, what: &str, keys: &str) -> Error {
    Error {
        span: item.span(),
        message: format!("unknown {what} key `{}`; the keys are {keys}", item.name),
    }
}
