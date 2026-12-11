// SPDX-License-Identifier: GPL-2.0

use crate::block::{
    self,
    brace,
    bracket,
    code,
    error,
    field,
    paren,
    Item,
    Result, //
};
use proc_macro::{
    Delimiter,
    TokenStream,
    TokenTree, //
};
use std::collections::{
    BTreeMap,
    BTreeSet, //
};

struct Keys<'a> {
    owner: &'a Item,
    values: BTreeMap<String, Item>,
}

impl<'a> Keys<'a> {
    fn new(owner: &'a Item) -> Self {
        Self {
            owner,
            values: BTreeMap::new(),
        }
    }

    fn read(owner: &'a Item, allowed: &str) -> Result<Self> {
        let mut keys = Self::new(owner);
        for item in owner.block()? {
            keys.insert(item, allowed)?;
        }
        Ok(keys)
    }

    fn insert(&mut self, item: Item, allowed: &str) -> Result<()> {
        item.plain()?;
        let key = item.key();
        if !allowed.split(", ").any(|name| name == key) {
            return Err(block::unknown(&item, &self.owner.key(), allowed));
        }
        item.value()?;
        if self.values.contains_key(&key) {
            return error(item.span(), format!("`{key}` is given twice"));
        }
        self.values.insert(key, item);
        Ok(())
    }

    fn get(&self, key: &str) -> Option<&Item> {
        self.values.get(key)
    }

    fn required(&self, key: &str) -> Result<&Item> {
        self.get(key).ok_or_else(|| block::Error {
            span: self.owner.span(),
            message: format!("`{}` needs `{key}: ...`", self.owner.name),
        })
    }

    fn value(&self, key: &str, fallback: &str) -> Result<TokenStream> {
        self.get(key)
            .map_or_else(|| Ok(code(fallback)), Item::value)
    }

    fn flag(&self, key: &str) -> Result<TokenStream> {
        if let Some(item) = self.get(key) {
            let token = item.token()?;
            if !matches!(&token, TokenTree::Ident(ident) if ident.to_string() == "true") {
                return error(
                    token.span(),
                    format!("`{key}` takes `true`; omit it for `false`"),
                );
            }
            Ok(token.into())
        } else {
            Ok(code("false"))
        }
    }

    fn perm(&self, fallback: TokenTree) -> Result<TokenTree> {
        self.get("perm").map_or(Ok(fallback), block::perm)
    }
}

fn name(item: &Item) -> TokenTree {
    TokenTree::Ident(item.name.clone())
}

fn text_name(text: &str) -> TokenTree {
    block::string(text.strip_prefix("r#").unwrap_or(text))
}

fn attrs(item: &Item) -> TokenTree {
    bracket(item.attrs.iter().cloned().collect())
}

fn header(item: &Item, out: &mut TokenStream) {
    field(out, "attrs", attrs(item));
    let mut visibility = item.vis.clone();
    visibility.extend([block::punct(',')]);
    field(out, "vis", bracket(visibility));
    field(out, "name", name(item));
}

fn ensure_type(item: &Item, allowed: bool) -> Result<()> {
    if item.colon && (!allowed || item.ty().is_none()) {
        return error(
            item.span(),
            if allowed {
                "expected a type after `:`"
            } else {
                "this block does not take a type"
            },
        );
    }
    Ok(())
}

fn type_or(item: &Item, fallback: &str) -> Result<TokenStream> {
    ensure_type(item, true)?;
    Ok(item.ty().unwrap_or_else(|| code(fallback)))
}

fn unique(seen: &mut BTreeSet<String>, item: &Item) -> Result<()> {
    if !seen.insert(item.key()) {
        return error(item.span(), format!("`{}` is declared twice", item.name));
    }
    Ok(())
}

fn push(out: &mut TokenStream, item: TokenStream) {
    out.extend([brace(item), block::punct(',')]);
}

fn split_rows<'a>(owner: &'a Item, allowed: &str) -> Result<(Keys<'a>, Vec<Item>)> {
    let mut keys = Keys::new(owner);
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for item in owner.block()? {
        if item.body.is_none() || allowed.split(", ").any(|key| key == item.key()) {
            keys.insert(item, allowed)?;
        } else {
            unique(&mut seen, &item)?;
            rows.push(item);
        }
    }
    Ok((keys, rows))
}

fn c_text(item: &Item) -> Result<TokenTree> {
    c_literal(item.token()?)
}

fn c_literal(token: TokenTree) -> Result<TokenTree> {
    match token {
        TokenTree::Literal(literal) => {
            let text = literal.to_string();
            let inner = text.strip_prefix('c').unwrap_or(&text);
            match inner
                .strip_prefix('"')
                .and_then(|text| text.strip_suffix('"'))
            {
                Some(text) if !text.contains('\\') => Ok(block::string(text)),
                _ => error(literal.span(), "expected a string literal without escapes"),
            }
        }
        other => error(other.span(), "expected a string literal"),
    }
}

fn node_name(item: &Item) -> Result<TokenTree> {
    match item.token()? {
        TokenTree::Ident(ident) => Ok(text_name(&ident.to_string())),
        _ => c_text(item),
    }
}

fn optional(value: Option<TokenStream>) -> TokenTree {
    bracket(value.unwrap_or_default())
}

fn optional_value(keys: &Keys<'_>, key: &str) -> Result<TokenTree> {
    Ok(optional(keys.get(key).map(Item::value).transpose()?))
}

fn sysfs(item: &Item, out: &mut TokenStream) -> Result<()> {
    let ty = type_or(item, "()")?;
    let (keys, rows) = split_rows(item, "dir, show, store, pinned, report_length_verbatim")?;
    let mut entries = TokenStream::new();
    for row in rows {
        row.plain()?;
        ensure_type(&row, false)?;
        let options = Keys::read(&row, "index, perm, show, store")?;
        let index = optional_value(&options, "index")?;
        let mut entry = TokenStream::new();
        field(&mut entry, "name", text_name(&row.key()));
        field(&mut entry, "perm", options.perm(block::default_perm())?);
        field(&mut entry, "index", index);
        for op in ["show", "store"] {
            let callback = options
                .get(op)
                .or_else(|| keys.get(op))
                .map(Item::value)
                .transpose()?;
            let callback = callback.filter(|tokens| tokens.to_string() != "none");
            field(&mut entry, op, optional(callback));
        }
        push(&mut entries, entry);
    }
    field(out, "ty", paren(ty));
    field(
        out,
        "dir",
        bracket(
            keys.get("dir")
                .map(node_name)
                .transpose()?
                .into_iter()
                .collect(),
        ),
    );
    field(out, "pinned", optional_value(&keys, "pinned")?);
    field(out, "verbatim", paren(keys.flag("report_length_verbatim")?));
    field(out, "entries", bracket(entries));
    Ok(())
}

fn bound(keys: &Keys<'_>, key: &str) -> Result<TokenTree> {
    let Some(item) = keys.get(key) else {
        return Ok(bracket(TokenStream::new()));
    };
    let value = item.value()?;
    let kind = match value.to_string().as_str() {
        "zero" => code("shared Zero"),
        "one" => code("shared One"),
        "int_max" => code("shared IntMax"),
        _ if matches!(value.clone().into_iter().next(), Some(TokenTree::Punct(punct)) if punct.as_char() == '&') =>
        {
            let mut kind = code("address");
            kind.extend([paren(value)]);
            kind
        }
        _ => {
            let mut kind = code("value");
            kind.extend([paren(value)]);
            kind
        }
    };
    Ok(bracket(kind))
}

fn sysctl(item: &Item, out: &mut TokenStream) -> Result<()> {
    ensure_type(item, false)?;
    let (keys, rows) = split_rows(item, "path")?;
    let path = keys.required("path")?.token()?;
    let path = match path {
        TokenTree::Group(group) if group.delimiter() == Delimiter::Parenthesis => {
            let mut parts = group.stream().into_iter();
            let subsystem = parts.next();
            let separator = parts.next();
            let feature = parts.next();
            let trailing_comma = match parts.next() {
                None => true,
                Some(TokenTree::Punct(comma)) if comma.as_char() == ',' => parts.next().is_none(),
                _ => false,
            };
            match (subsystem, separator, feature) {
                (Some(subsystem), Some(TokenTree::Punct(comma)), Some(feature))
                    if comma.as_char() == ',' && trailing_comma =>
                {
                    bracket(
                        [c_literal(subsystem)?, c_literal(feature)?]
                            .into_iter()
                            .collect(),
                    )
                }
                _ => return error(group.span(), "expected `(subsystem, feature)`"),
            }
        }
        other => bracket(c_literal(other)?.into()),
    };
    field(out, "path", path);
    let mut entries = TokenStream::new();
    for row in rows {
        row.plain()?;
        let options = Keys::read(&row, "default, min, max, perm, handler, data")?;
        if options.get("data").is_some() {
            if let Some(default) = options.get("default") {
                return error(
                    default.span(),
                    "an entry with `data` cannot specify a default",
                );
            }
        }
        let ty = type_or(&row, "")?;
        let mut tokens = ty.clone().into_iter();
        let (kind, size, fallback) = match (tokens.next(), tokens.next()) {
            (Some(TokenTree::Ident(ident)), None) if ident.to_string() == "u32" => {
                ("uint", None, "0")
            }
            (Some(TokenTree::Ident(ident)), None) if ident.to_string() == "i32" => {
                ("int", None, "0")
            }
            (Some(TokenTree::Group(group)), None) if group.delimiter() == Delimiter::Bracket => {
                let mut parts = group.stream().into_iter();
                let element = parts.next();
                let separator = parts.next();
                let size: TokenStream = parts.collect();
                let kind = match (element, separator) {
                    (Some(TokenTree::Ident(ident)), Some(TokenTree::Punct(punct)))
                        if punct.as_char() == ';' && !size.is_empty() =>
                    {
                        match ident.to_string().as_str() {
                            "i32" => "int_array",
                            "u32" => "uint_array",
                            "u8" => "string",
                            _ => {
                                return error(
                                    ident.span(),
                                    "expected i32, u32 or u8 array elements",
                                )
                            }
                        }
                    }
                    _ => return error(group.span(), "expected `[TYPE; SIZE]`"),
                };
                (kind, Some(size), "")
            }
            _ => {
                return error(
                    row.span(),
                    "expected i32, u32, [i32; N], [u32; N] or [u8; N]",
                )
            }
        };
        if let Some(handler) = options.get("handler") {
            if kind != "uint" {
                return error(handler.span(), "custom handlers take a u32 entry");
            }
        }
        if kind == "string" {
            if let Some(item) = options.get("min").or_else(|| options.get("max")) {
                return error(item.span(), "string entries do not take numeric bounds");
            }
        }
        let default = match (&size, options.get("default")) {
            (_, Some(default)) => default.value()?,
            (Some(size), None) => {
                let mut array = code("0;");
                array.extend(size.clone());
                bracket(array).into()
            }
            _ => code(fallback),
        };
        let mut entry = TokenStream::new();
        field(&mut entry, "name", name(&row));
        field(&mut entry, "file", text_name(&row.key()));
        field(&mut entry, "kind", block::ident(kind));
        field(&mut entry, "size", optional(size));
        field(&mut entry, "default", paren(default));
        field(&mut entry, "data", optional_value(&options, "data")?);
        field(&mut entry, "perm", options.perm(block::default_perm())?);
        field(&mut entry, "min", bound(&options, "min")?);
        field(&mut entry, "max", bound(&options, "max")?);
        field(&mut entry, "handler", optional_value(&options, "handler")?);
        push(&mut entries, entry);
    }
    field(out, "entries", bracket(entries));
    Ok(())
}

fn files(item: &Item, out: &mut TokenStream, procfs: bool) -> Result<()> {
    ensure_type(item, false)?;
    let mut keys = Keys::new(item);
    let mut seen = BTreeSet::new();
    let mut entries = TokenStream::new();
    for row in item.block()? {
        if row.key() == "dir" && row.body.is_none() {
            keys.insert(row, "dir")?;
            continue;
        }
        row.plain()?;
        unique(&mut seen, &row)?;
        let (ty, perm, data) = if row.body.is_some() {
            ensure_type(&row, false)?;
            let options = Keys::read(
                &row,
                if procfs {
                    "file, perm, data"
                } else {
                    "file, perm"
                },
            )?;
            let ty = options.required("file")?.value()?;
            (
                ty,
                options.perm(block::default_perm())?,
                optional_value(&options, "data")?,
            )
        } else {
            (
                row.value()?,
                block::default_perm(),
                bracket(TokenStream::new()),
            )
        };
        let mut entry = TokenStream::new();
        field(&mut entry, "name", text_name(&row.key()));
        field(&mut entry, "ty", paren(ty.clone()));
        if procfs {
            field(&mut entry, "unit", bracket(ty));
            field(&mut entry, "data", data);
        }
        field(&mut entry, "perm", perm);
        push(&mut entries, entry);
    }
    field(
        out,
        "dir",
        bracket(
            keys.get("dir")
                .map(node_name)
                .transpose()?
                .into_iter()
                .collect(),
        ),
    );
    field(out, "entries", bracket(entries));
    Ok(())
}

const CGROUP_HANDLERS: [&str; 6] = [
    "read_u64",
    "write_u64",
    "read_s64",
    "write_s64",
    "show",
    "write",
];

/// The controllers that `cgroup!` adds files to, with the marker type of each in
/// `lunar::cgroup::files`.
const CGROUP_CONTROLLERS: [(&str, &str); 2] = [("memory", "Memory"), ("cpu", "Cpu")];

fn cgroup(item: &Item, out: &mut TokenStream) -> Result<()> {
    ensure_type(item, false)?;
    let (keys, rows) = split_rows(item, "controller, prefix")?;
    let controller = keys.required("controller")?;
    let name = controller.ident()?;
    let Some((_, marker)) = CGROUP_CONTROLLERS
        .iter()
        .find(|(key, _)| name.to_string() == *key)
    else {
        return error(
            name.span(),
            format!("`controller` is `memory` or `cpu`, not `{name}`"),
        );
    };
    let prefix = keys.get("prefix").map(Item::ident).transpose()?;
    let mut entries = TokenStream::new();
    for row in rows {
        if !row.vis.is_empty() {
            return error(
                row.span(),
                format!("`{}` cannot have a visibility", row.name),
            );
        }
        for attr in &row.attrs {
            let text = attr.to_string();
            let inner = text
                .trim_start_matches('#')
                .trim_start()
                .trim_start_matches('[');
            if !inner.trim_start().starts_with("cfg") {
                return error(
                    row.span(),
                    "a cgroup file takes only `#[cfg(..)]` attributes",
                );
            }
        }
        ensure_type(&row, false)?;
        let options = Keys::read(
            &row,
            "read_u64, write_u64, read_s64, write_s64, show, write, root_only, not_on_root",
        )?;
        if CGROUP_HANDLERS.iter().all(|key| options.get(key).is_none()) {
            return error(
                row.span(),
                format!(
                    "`{}` needs a handler: one of {}",
                    row.name,
                    CGROUP_HANDLERS.join(", ")
                ),
            );
        }
        let leaf = row.key();
        let leaf = leaf.strip_prefix("r#").unwrap_or(&leaf);
        let file = match &prefix {
            Some(prefix) => format!("{prefix}.{leaf}"),
            None => leaf.to_string(),
        };
        if file.len() >= 64 {
            return error(row.span(), format!("`{file}` is longer than 63 bytes"));
        }
        let mut entry = TokenStream::new();
        field(&mut entry, "attrs", attrs(&row));
        field(
            &mut entry,
            "ty",
            block::ident(&format!("__lunar_cgroup_file_{leaf}")),
        );
        field(&mut entry, "name", block::string(&file));
        field(&mut entry, "root_only", paren(options.flag("root_only")?));
        field(
            &mut entry,
            "not_on_root",
            paren(options.flag("not_on_root")?),
        );
        for key in CGROUP_HANDLERS {
            field(&mut entry, key, optional_value(&options, key)?);
        }
        push(&mut entries, entry);
    }
    field(out, "controller", block::ident(marker));
    field(out, "entries", bracket(entries));
    Ok(())
}

fn elevator(item: &Item, out: &mut TokenStream) -> Result<()> {
    let ty = item.ty().ok_or_else(|| block::Error {
        span: item.span(),
        message: "expected `TABLE: Type { ... }`".into(),
    })?;
    let (keys, rows) = split_rows(item, "symbol")?;
    let mut entries = TokenStream::new();
    for row in rows {
        row.plain()?;
        ensure_type(&row, false)?;
        let options = Keys::read(&row, "index, perm")?;
        let mut entry = TokenStream::new();
        field(&mut entry, "name", name(&row));
        field(&mut entry, "file", text_name(&row.key()));
        field(
            &mut entry,
            "index",
            paren(options.required("index")?.value()?),
        );
        field(&mut entry, "perm", options.perm(block::default_perm())?);
        push(&mut entries, entry);
    }
    field(out, "ty", paren(ty));
    field(
        out,
        "symbol",
        keys.get("symbol")
            .map(node_name)
            .transpose()?
            .unwrap_or_else(|| text_name(&item.key())),
    );
    field(out, "entries", bracket(entries));
    Ok(())
}

/// The bitmaps that an id row of `input_handler!` can match on.
const INPUT_BITMAPS: &str =
    "evbit, keybit, relbit, absbit, mscbit, ledbit, sndbit, ffbit, swbit, propbit";

fn input_handler(item: &Item, out: &mut TokenStream) -> Result<()> {
    ensure_type(item, false)?;
    let (keys, rows) = split_rows(item, "name, handle, event")?;
    let device = node_name(keys.required("name")?)?;
    let handle = match keys.get("handle") {
        Some(handle) => node_name(handle)?,
        None => device.clone(),
    };
    field(out, "device", device);
    field(out, "handle", handle);
    field(out, "event", paren(keys.required("event")?.value()?));
    if rows.is_empty() {
        return error(
            item.span(),
            format!(
                "`{}` needs an id row: `name {{ evbit: [...], }}`",
                item.name
            ),
        );
    }
    let mut ids = TokenStream::new();
    for row in rows {
        row.plain()?;
        ensure_type(&row, false)?;
        let bitmaps = Keys::read(&row, INPUT_BITMAPS)?;
        if bitmaps.values.is_empty() {
            return error(row.span(), format!("`{}` matches nothing", row.name));
        }
        let mut entry = TokenStream::new();
        for (key, bitmap) in &bitmaps.values {
            let codes = bitmap.token()?;
            let listed = matches!(&codes, TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket);
            if !listed {
                return error(codes.span(), format!("`{key}` takes a list: `[CODE, ...]`"));
            }
            field(&mut entry, key, codes);
        }
        ids.extend([brace(entry), block::punct(',')]);
    }
    field(out, "ids", bracket(ids));
    Ok(())
}

fn simple(kind: &str, item: &Item, out: &mut TokenStream) -> Result<()> {
    if !matches!(kind, "chrdev_ops" | "impl_has_hr_timer" | "indirect_call") {
        ensure_type(item, false)?;
    }
    match kind {
        "miscdevice" => {
            let keys = Keys::read(
                item,
                "name, perm, file, open, release, read, write, poll, ioctl, fasync, compat_ptr",
            )?;
            field(out, "device", node_name(keys.required("name")?)?);
            field(
                out,
                "perm",
                keys.perm(code("0o0").into_iter().next().unwrap())?,
            );
            if let Some(file) = keys.get("file") {
                for op in ["open", "release", "read", "write"] {
                    if let Some(other) = keys.get(op) {
                        return error(
                            other.span(),
                            format!("`{op}` comes from the `file` type's `miscdevice::File`"),
                        );
                    }
                }
                file.value()?;
            }
            field(out, "file", optional_value(&keys, "file")?);
            for op in [
                "open", "release", "read", "write", "poll", "ioctl", "fasync",
            ] {
                field(out, op, optional_value(&keys, op)?);
            }
            if keys.get("compat_ptr").is_some() {
                keys.required("ioctl")?;
            }
            field(out, "compat_ptr", paren(keys.flag("compat_ptr")?));
        }
        "cpuhp" => {
            let keys = Keys::read(item, "name, online, offline, nocalls")?;
            field(out, "state", c_text(keys.required("name")?)?);
            for key in ["online", "offline"] {
                field(out, key, optional_value(&keys, key)?);
            }
            field(out, "nocalls", paren(keys.flag("nocalls")?));
        }
        "netlink" => {
            let keys = Keys::read(item, "protocol, receive")?;
            for key in ["protocol", "receive"] {
                field(out, key, paren(keys.required(key)?.value()?));
            }
        }
        "chrdev_ops" => {
            let keys = Keys::read(item, "ioctl, compat_ptr, fasync, poll")?;
            let ty = item.ty().ok_or_else(|| block::Error {
                span: item.span(),
                message: "expected `TABLE: Type { ... }`".into(),
            })?;
            field(out, "ty", paren(ty));
            for key in ["ioctl", "compat_ptr", "fasync", "poll"] {
                field(out, key, paren(keys.flag(key)?));
            }
        }
        "module_version" => {
            let keys = Keys::read(item, "version")?;
            field(out, "module", text_name(&item.key()));
            field(out, "version", c_text(keys.required("version")?)?);
        }
        "of_device_table" | "i2c_device_table" => {
            let keys = Keys::read(item, "module_table, info, entries")?;
            field(
                out,
                "module_table",
                TokenTree::Ident(keys.required("module_table")?.ident()?),
            );
            field(out, "info", paren(keys.value("info", "()")?));
            field(out, "entries", paren(keys.required("entries")?.value()?));
        }
        "ioctl_registrations" => {
            let keys = Keys::read(item, "unsafe, register, unregister")?;
            if keys.get("unsafe").is_none() {
                return error(
                    item.span(),
                    "ioctl_registrations! requires an unsafe declaration (`unsafe: true`)",
                );
            }
            field(out, "unsafe", paren(keys.flag("unsafe")?));
            for key in ["register", "unregister"] {
                field(out, key, TokenTree::Ident(keys.required(key)?.ident()?));
            }
        }
        "per_cpu" => {
            let keys = Keys::read(item, "type, init")?;
            field(out, "ty", paren(keys.required("type")?.value()?));
            field(out, "init", optional_value(&keys, "init")?);
        }
        "static_key" => {
            let keys = Keys::read(item, "default")?;
            let default = match keys.get("default") {
                None => block::ident("false"),
                Some(item) => match item.token()? {
                    TokenTree::Ident(ident)
                        if matches!(ident.to_string().as_str(), "true" | "false") =>
                    {
                        TokenTree::Ident(ident)
                    }
                    other => return error(other.span(), "`default` takes `true` or `false`"),
                },
            };
            let name = item.key();
            let ty = proc_macro::Ident::new(
                &format!(
                    "__LunarStaticKey_{}",
                    name.strip_prefix("r#").unwrap_or(&name)
                ),
                item.name.span(),
            );
            field(out, "ty", TokenTree::Ident(ty));
            field(out, "default", default);
        }
        "impl_has_hr_timer" => {
            let keys = Keys::read(item, "timer, mode, field, generics")?;
            field(out, "ty", paren(type_or(item, &item.key())?));
            field(out, "timer", paren(keys.value("timer", "Self")?));
            field(
                out,
                "mode",
                paren(keys.value(
                    "mode",
                    "::lunar::time::hrtimer::RelativeMode<::lunar::time::Monotonic>",
                )?),
            );
            field(
                out,
                "field",
                keys.get("field")
                    .map(Item::ident)
                    .transpose()?
                    .map_or_else(|| block::ident("timer"), TokenTree::Ident),
            );
            let generics = match keys.get("generics").map(Item::token).transpose()? {
                None => TokenStream::new(),
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
                    group.stream()
                }
                Some(other) => return error(other.span(), "write `generics: [T: Bound, ...]`"),
            };
            field(out, "generics", bracket(generics));
        }
        "indirect_call" => {
            let keys = Keys::read(
                item,
                "caller, reference, logical, function, glue, args, targets",
            )?;
            if keys.get("glue").is_some() {
                keys.flag("glue")?;
                ensure_type(item, false)?;
                for key in ["caller", "reference", "logical", "function"] {
                    if let Some(item) = keys.get(key) {
                        return error(item.span(), format!("`{key}` is unavailable for glue"));
                    }
                }
                for key in ["args", "targets"] {
                    if let Some(item) = keys.get(key) {
                        let token = item.token()?;
                        if !matches!(&token, TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket)
                        {
                            return error(token.span(), format!("`{key}` takes a bracketed list"));
                        }
                    }
                }
                field(out, "glue", bracket(TokenStream::new()));
            } else {
                for key in ["args", "targets"] {
                    if let Some(item) = keys.get(key) {
                        return error(item.span(), format!("`{key}` requires `glue: true`"));
                    }
                }
                for key in ["caller", "reference", "logical"] {
                    field(out, key, c_text(keys.required(key)?)?);
                }
                match (item.ty(), keys.get("function")) {
                    (Some(ty), Some(function)) => {
                        field(out, "ty", paren(ty));
                        field(out, "function", paren(function.value()?));
                    }
                    (None, None) if !item.colon => (),
                    _ => {
                        return error(
                            item.span(),
                            "a local route needs both a type and `function: ...`",
                        )
                    }
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn expand(kind: &str, input: TokenStream) -> Result<TokenStream> {
    let mut seen = BTreeSet::new();
    let mut entries = TokenStream::new();
    for item in block::parse(input)? {
        unique(&mut seen, &item)?;
        let mut entry = TokenStream::new();
        header(&item, &mut entry);
        match kind {
            "sysfs" => sysfs(&item, &mut entry)?,
            "sysctl" => sysctl(&item, &mut entry)?,
            "proc" | "debugfs" => files(&item, &mut entry, kind == "proc")?,
            "cgroup" => cgroup(&item, &mut entry)?,
            "elevator_attrs" => elevator(&item, &mut entry)?,
            "input_handler" => input_handler(&item, &mut entry)?,
            _ => simple(kind, &item, &mut entry)?,
        }
        push(&mut entries, entry);
    }
    let mut out = code(&format!("::lunar::__{kind}!"));
    out.extend([brace(entries)]);
    Ok(out)
}

pub(crate) fn declaration(kind: &str, input: TokenStream) -> TokenStream {
    expand(kind, input).unwrap_or_else(block::Error::into_tokens)
}
