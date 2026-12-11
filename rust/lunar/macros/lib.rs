// SPDX-License-Identifier: GPL-2.0

//! Attribute macros for the lunar crate.

extern crate proc_macro;

mod attrs;
mod block;
mod declarations;
mod items;
mod module;
mod params;

/// Declares typed sysfs groups. Put shared indexed callbacks on the group and use
/// `store: none` on rows that suppress the shared store. Omitted permissions are `0o644`.
///
/// ```ignore
/// lunar::sysfs! {
///     Values: State {
///         dir: values,
///         current {
///             perm: read_only,
///             show: State::show,
///         },
///     },
/// }
/// ```
#[proc_macro]
pub fn sysfs(input: TokenStream) -> TokenStream {
    declarations::declaration("sysfs", input)
}

/// Declares a sysctl table, its named values and a registration method.
/// Use `zero`, `one` or `int_max` to select the kernel's shared bound pointers.
/// A `data:` entry uses a static storage reference in place of an initializer.
/// A `path: (subsystem, feature)` pair builds the `/proc/sys/lunar` path during registration.
///
/// ```ignore
/// lunar::sysctl! {
///     LIMITS {
///         path: c"kernel/demo",
///         limit: u32 {
///             default: 2,
///             min: zero,
///             max: 4,
///             perm: group_read,
///         },
///     },
/// }
/// let reg = LIMITS.register()?;
/// let limit = LIMITS.limit.get();
/// ```
#[proc_macro]
pub fn sysctl(input: TokenStream) -> TokenStream {
    declarations::declaration("sysctl", input)
}

/// Declares proc files that register and are removed as a group.
/// Use a unit struct implementing `ProcFile`, or specify `data:` with the `file:` type.
///
/// ```ignore
/// lunar::proc! {
///     NODES {
///         dir: demo,
///         stats {
///             file: Stats,
///             perm: read_only,
///         },
///     },
/// }
/// ```
#[proc_macro]
pub fn proc(input: TokenStream) -> TokenStream {
    declarations::declaration("proc", input)
}

/// Declares debugfs files that register and are removed as a group.
/// Each file's type implements `debugfs::ReadBytes`.
///
/// ```ignore
/// lunar::debugfs! {
///     NODES {
///         dir: demo,
///         stats {
///             file: Stats,
///             perm: read_only,
///         },
///     },
/// }
/// ```
#[proc_macro]
pub fn debugfs(input: TokenStream) -> TokenStream {
    declarations::declaration("debugfs", input)
}

/// Declares cgroup v1 files of one controller (`<controller>.<prefix>.<file>`, or
/// `<controller>.<file>` without a prefix) that register and are removed as a group.
/// `controller` is `memory` (handlers get `&MemCgroup`) or `cpu` (handlers get the cpu
/// controller's `&Css`). Each file names its handlers by their C field; the cgroup core derives
/// the mode from them. `root_only: true` and `not_on_root: true` are C's `CFTYPE_ONLY_ON_ROOT`
/// and `CFTYPE_NOT_ON_ROOT`. A file may carry `#[cfg(..)]`.
///
/// ```ignore
/// lunar::cgroup! {
///     MCTRL_FILES {
///         controller: memory,
///         prefix: mctrl,
///         score {
///             read_u64: score_read,
///             write_u64: score_write,
///         },
///         group_param {
///             root_only: true,
///             show: group_param_show,
///             write: group_param_write,
///         },
///     },
/// }
/// let files = MCTRL_FILES.register()?;
/// ```
///
/// See `lunar::cgroup::files` for the handler signatures.
#[proc_macro]
pub fn cgroup(input: TokenStream) -> TokenStream {
    declarations::declaration("cgroup", input)
}

/// Declares a misc device and its module-owned operations table. An omitted `perm`
/// leaves the devnode mode to the kernel. Open and release default to no-ops.
/// `open` takes `fn() -> Result`, `release` takes `fn()`, and `ioctl` takes
/// `fn(u32, UserArg) -> Result<c_long>`. Write and poll use safe `extern "C"` functions with
/// the types of their VFS operation slots, as `read` does without `file`.
/// `file: T` keeps a [`File`](crate::miscdevice::File) state `T` per open file, which gives
/// open, release and read; it excludes the `open`, `release`, `read` and `write` keys.
/// `fasync: LIST` names a static [`Fasync`](crate::miscdevice::Fasync), the listeners that
/// `fasync(2)` adds and the last close removes.
///
/// ```ignore
/// lunar::miscdevice! {
///     DEVICE {
///         name: demo,
///         perm: root_only,
///         ioctl: demo_ioctl,
///     },
/// }
/// let reg = DEVICE.register()?;
/// ```
#[proc_macro]
pub fn miscdevice(input: TokenStream) -> TokenStream {
    declarations::declaration("miscdevice", input)
}

/// Declares CPU hotplug states (C `cpuhp_setup_state(CPUHP_AP_ONLINE_DYN, ...)`).
/// `online` takes `fn(u32) -> Result` and `offline` takes `fn(u32)` (a teardown cannot fail);
/// `nocalls: true` skips the calls on the CPUs that are online when the state is installed or
/// removed (the `_nocalls` C variants).
///
/// ```ignore
/// lunar::cpuhp! {
///     TP {
///         name: c"walt/tp:online",
///         online: tp_online,
///         offline: tp_offline,
///     },
/// }
/// let reg = TP.register()?;
/// ```
#[proc_macro]
pub fn cpuhp(input: TokenStream) -> TokenStream {
    declarations::declaration("cpuhp", input)
}

/// Declares an input handler: its name, its event function (`fn(u32, u32, i32)`: type, code
/// and value, called in atomic context) and one id row per kind of device it matches, which
/// lists the codes of each bitmap the device must have (`evbit`, `keybit`, `relbit`, `absbit`,
/// `mscbit`, `ledbit`, `sndbit`, `ffbit`, `swbit`, `propbit`). The rows can name the codes of
/// `lunar::input::codes` without an import. lunar connects and disconnects the devices; the
/// optional `handle:` names the handles (C `handle->name`, the `Handlers=` entry of
/// `/proc/bus/input/devices`), which are named after the handler without it.
///
/// ```ignore
/// lunar::input_handler! {
///     BOOST {
///         name: c"input-boost",
///         handle: c"cpufreq",
///         event: boost_event,
///         touchscreen {
///             evbit: [EV_ABS],
///             absbit: [ABS_MT_POSITION_X, ABS_MT_POSITION_Y],
///         },
///     },
/// }
/// let registration = BOOST.register()?;
/// ```
#[proc_macro]
pub fn input_handler(input: TokenStream) -> TokenStream {
    declarations::declaration("input_handler", input)
}

/// Declares a netlink endpoint. Opening it still requires the `Endpoint::open` safety contract.
///
/// ```ignore
/// lunar::netlink! {
///     ENDPOINT {
///         protocol: 31,
///         receive: receive,
///     },
/// }
/// ```
#[proc_macro]
pub fn netlink(input: TokenStream) -> TokenStream {
    declarations::declaration("netlink", input)
}

/// Declares a native elevator sysfs table and its export symbol (by default the table name).
///
/// ```ignore
/// lunar::elevator_attrs! {
///     ATTRS: Scheduler {
///         symbol: demo_attrs,
///         quantum {
///             index: 0,
///         },
///     },
/// }
/// ```
#[proc_macro]
pub fn elevator_attrs(input: TokenStream) -> TokenStream {
    declarations::declaration("elevator_attrs", input)
}

/// Declares a character device operations table. Only write `true` for enabled operations.
///
/// ```ignore
/// lunar::chrdev_ops! {
///     OPS: State {
///         ioctl: true,
///     },
/// }
/// ```
#[proc_macro]
pub fn chrdev_ops(input: TokenStream) -> TokenStream {
    declarations::declaration("chrdev_ops", input)
}

/// Emits module version metadata and the built-in version attribute.
///
/// ```ignore
/// lunar::module_version! {
///     demo {
///         version: c"1.0",
///     },
/// }
/// ```
#[proc_macro]
pub fn module_version(input: TokenStream) -> TokenStream {
    declarations::declaration("module_version", input)
}

/// Declares an OF device ID table and its modpost alias table.
///
/// ```ignore
/// lunar::of_device_table! {
///     IDS {
///         module_table: MODULE_IDS,
///         entries: [(of::device_id(c"vendor,demo"), ())],
///     },
/// }
/// ```
#[proc_macro]
pub fn of_device_table(input: TokenStream) -> TokenStream {
    declarations::declaration("of_device_table", input)
}

/// Declares an I2C device ID table and its modpost alias table.
///
/// ```ignore
/// lunar::i2c_device_table! {
///     IDS {
///         module_table: MODULE_IDS,
///         entries: [(i2c::DeviceId::new(c"demo"), ())],
///     },
/// }
/// ```
#[proc_macro]
pub fn i2c_device_table(input: TokenStream) -> TokenStream {
    declarations::declaration("i2c_device_table", input)
}

/// Declares a guard for a foreign ioctl registry.
///
/// # Safety
/// `unsafe: true` certifies that the symbols implement the registry's C ABI,
/// unregister drains readers, and each command remains owned by the guard until drop.
///
/// ```ignore
/// lunar::ioctl_registrations! {
///     Handlers {
///         unsafe: true,
///         register: register_handler,
///         unregister: unregister_handler,
///     },
/// }
/// ```
#[proc_macro]
pub fn ioctl_registrations(input: TokenStream) -> TokenStream {
    declarations::declaration("ioctl_registrations", input)
}

/// Declares an indirect call route for type checking and stock comparison. A typed route
/// checks the local `function:` against the C reference. `glue: true` declares an object
/// glue caller whose optional `args:` and `targets:` lists are read by the build tool.
///
/// ```ignore
/// lunar::indirect_call! {
///     ROUTE {
///         caller: c"demo_call",
///         reference: c"demo_target",
///         logical: c"stock_target",
///     },
/// }
/// ```
#[proc_macro]
pub fn indirect_call(input: TokenStream) -> TokenStream {
    declarations::declaration("indirect_call", input)
}

/// Implements `HasHrTimer` for the block's type. Defaults to the `timer` field,
/// `Self` as the timer type, and relative monotonic mode.
///
/// ```ignore
/// lunar::impl_has_hr_timer! {
///     State {
///         field: timeout,
///     },
/// }
/// ```
#[proc_macro]
pub fn impl_has_hr_timer(input: TokenStream) -> TokenStream {
    declarations::declaration("impl_has_hr_timer", input)
}

/// Declares per-CPU variables that Rust defines (C `DEFINE_PER_CPU()`), each a
/// `lunar::cpu::PerCpuVar<T>` handle of a template in `.data..percpu`. `init` is a constant
/// expression of a `lunar::cpu::Plain` type, copied byte by byte to every possible CPU; left out,
/// the copies start zeroed (`T: Zeroable`).
///
/// ```ignore
/// lunar::per_cpu! {
///     HITS {
///         type: AtomicU64,
///         init: AtomicU64::new(0),
///     },
/// }
/// ```
#[proc_macro]
pub fn per_cpu(input: TokenStream) -> TokenStream {
    declarations::declaration("per_cpu", input)
}

/// Implements `lunar::cpu::Plain` for a struct without generics whose fields are all plain, so
/// that it can initialize a `lunar::per_cpu!` variable. A field that is not plain fails to
/// compile. A tuple struct may have at most 16 fields. Derive it only for a struct with no
/// invariant of its own beyond its fields'.
///
/// ```ignore
/// #[derive(lunar::cpu::Plain)]
/// struct Samples {
///     count: u64,
///     last: AtomicU64,
/// }
/// ```
#[proc_macro_derive(Plain)]
pub fn derive_plain(input: TokenStream) -> TokenStream {
    let mut out = block::code("::lunar::__plain!");
    out.extend([TokenTree::Group(Group::new(Delimiter::Brace, input))]);
    out
}

/// Declares static keys that Rust defines (C `DEFINE_STATIC_KEY_FALSE()` or
/// `DEFINE_STATIC_KEY_TRUE()`), with the patched branches `likely()` and `unlikely()` and the
/// methods of `lunar::jump_label::StaticKey`. `default` is `false` when left out.
///
/// ```ignore
/// lunar::static_key! {
///     FAST {
///         default: true,
///     },
/// }
/// ```
#[proc_macro]
pub fn static_key(input: TokenStream) -> TokenStream {
    declarations::declaration("static_key", input)
}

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

type Result<T> = std::result::Result<T, String>;

struct Input(std::iter::Peekable<proc_macro::token_stream::IntoIter>);

impl Input {
    fn new(tokens: TokenStream) -> Self {
        Self(tokens.into_iter().peekable())
    }

    fn eat(&mut self, punct: char) -> bool {
        if matches!(self.0.peek(), Some(TokenTree::Punct(token)) if token.as_char() == punct) {
            self.0.next();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, punct: char) -> Result<()> {
        if self.eat(punct) {
            Ok(())
        } else {
            Err(format!("expected `{punct}` in trace event"))
        }
    }

    fn ident(&mut self) -> Result<Ident> {
        match self.0.next() {
            Some(TokenTree::Ident(ident)) => Ok(ident),
            _ => Err("expected an identifier in trace event".into()),
        }
    }

    fn group(&mut self, delimiter: Delimiter) -> Result<Self> {
        match self.0.next() {
            Some(TokenTree::Group(group)) if group.delimiter() == delimiter => {
                Ok(Self::new(group.stream()))
            }
            _ => Err(format!("expected a {delimiter:?} group in trace event")),
        }
    }

    fn string(&mut self) -> Result<Literal> {
        if let Some(TokenTree::Literal(literal)) = self.0.next() {
            let text = literal.to_string();
            if text.starts_with('"') && text.ends_with('"')
                || text.strip_prefix('r').is_some_and(|raw| {
                    raw.split_once('"').is_some_and(|(hashes, rest)| {
                        hashes.bytes().all(|byte| byte == b'#')
                            && rest
                                .strip_suffix(hashes)
                                .is_some_and(|body| body.ends_with('"'))
                    })
                })
            {
                return Ok(literal);
            }
        }
        Err("expected a string literal in trace event".into())
    }

    fn done(&mut self) -> bool {
        self.0.peek().is_none()
    }

    fn end(&mut self) -> Result<()> {
        if self.done() {
            Ok(())
        } else {
            Err("unexpected tokens in trace event".into())
        }
    }

    fn ty(&mut self) -> Result<TokenStream> {
        let mut tokens = TokenStream::new();
        let mut angles = 0;
        let mut arrow = false;
        while let Some(token) = self.0.peek() {
            let punct = match token {
                TokenTree::Punct(punct) => Some(punct.as_char()),
                _ => None,
            };
            match punct {
                Some(',') if angles == 0 => break,
                Some('<') => angles += 1,
                Some('>') if !arrow && angles > 0 => angles -= 1,
                _ => (),
            }
            arrow = matches!(token, TokenTree::Punct(punct)
                if punct.as_char() == '-' && punct.spacing() == Spacing::Joint);
            tokens.extend(self.0.next());
        }
        if tokens.is_empty() || angles != 0 {
            return Err("trace parameter needs a Rust type".into());
        }
        Ok(tokens)
    }
}

/// Whether the options override the print, and the events of a class (`events(..)`).
fn options(options: TokenStream) -> Result<(bool, Option<Vec<Ident>>)> {
    let mut input = Input::new(options);
    let (mut print, mut fields, mut events) = (false, false, None);
    while !input.done() {
        match input.ident()?.to_string().as_str() {
            "print" if !print => {
                input.expect('=')?;
                input.string()?;
                print = true;
            }
            "fields" if !fields => {
                let mut order = input.group(Delimiter::Parenthesis)?;
                while !order.done() {
                    order.ident()?;
                    if !order.done() {
                        order.expect(',')?;
                    }
                }
                fields = true;
            }
            "events" if events.is_none() => {
                let mut list = input.group(Delimiter::Parenthesis)?;
                let mut names: Vec<Ident> = Vec::new();
                while !list.done() {
                    let name = list.ident()?;
                    if names
                        .iter()
                        .any(|seen| seen.to_string() == name.to_string())
                    {
                        return Err(format!("trace class lists event `{name}` twice"));
                    }
                    names.push(name);
                    if !list.done() {
                        list.expect(',')?;
                    }
                }
                if names.is_empty() {
                    return Err("trace class needs events(..) with at least one event".into());
                }
                events = Some(names);
            }
            _ => return Err("unknown or duplicate trace_event option".into()),
        }
        if !input.done() {
            input.expect(',')?;
        }
    }
    Ok((print, events))
}

fn reader(mut input: Input) -> Result<Ident> {
    input.ident()?;
    input.expect(':')?;
    input.string()?;
    input.expect('=')?;
    let reader = input.ident()?.to_string();
    let mut path = input.group(Delimiter::Parenthesis)?;
    let param = path.ident()?;
    let mut count = 0;
    while path.eat(',') {
        path.ident()?;
        count += 1;
    }
    path.end()?;
    input.end()?;
    match (reader.as_str(), count) {
        ("member", 1) | ("bits", 0 | 1) | ("nullable", 1 | 2) => Ok(param),
        _ => Err(
            "expected member(arg, field), bits(arg[, field]) or nullable(arg[, field], leaf)"
                .into(),
        ),
    }
}

fn punct(ch: char, spacing: Spacing) -> TokenTree {
    TokenTree::Punct(Punct::new(ch, spacing))
}

fn parameter(input: &mut Input, output: &mut TokenStream) -> Result<()> {
    let mut c_type = None;
    let (mut fmt, mut rename) = (false, false);
    let mut readers = Vec::new();
    while input.eat('#') {
        let mut attr = input.group(Delimiter::Bracket)?;
        let name = attr.ident()?.to_string();
        match name.as_str() {
            "c_type" if c_type.is_none() => {
                attr.expect('=')?;
                c_type = Some(attr.string()?);
            }
            "fmt" if !fmt => {
                attr.expect('=')?;
                attr.string()?;
                fmt = true;
            }
            "field" if !rename && attr.eat('=') => {
                attr.string()?;
                rename = true;
            }
            "field" if !rename => readers.push(reader(attr.group(Delimiter::Parenthesis)?)?),
            _ => {
                return Err(format!(
                    "unknown or duplicate trace parameter attribute `{name}`"
                ))
            }
        }
        attr.end()?;
    }
    let name = input.ident()?;
    input.expect(':')?;
    let ty = input.ty()?;
    if readers
        .iter()
        .any(|param| param.to_string() != name.to_string())
    {
        return Err("trace reader must use the parameter it annotates".into());
    }
    output.extend([
        TokenTree::Ident(name),
        punct(':', Spacing::Alone),
        TokenTree::Group(Group::new(Delimiter::Parenthesis, ty)),
    ]);
    if !readers.is_empty() {
        if rename || fmt {
            return Err("trace reader parameters cannot use a rename or fmt attribute".into());
        }
        let c_type = c_type.ok_or("trace reader parameters require #[c_type = \"...\"]")?;
        output.extend([
            punct('=', Spacing::Joint),
            punct('>', Spacing::Alone),
            TokenTree::Literal(c_type),
        ]);
    }
    output.extend([punct(',', Spacing::Alone)]);
    if !input.done() {
        input.expect(',')?;
    }
    Ok(())
}

fn event(attribute: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let (print, events) = options(attribute)?;
    let mut input = Input::new(item);
    if input.eat('#') {
        let name = input.group(Delimiter::Bracket)?.ident()?;
        return Err(format!("unsupported attribute `{name}` on trace event"));
    }
    let mut keyword = input.ident()?;
    if keyword.to_string() == "pub" {
        let mut vis = input.group(Delimiter::Parenthesis)?;
        if vis.ident()?.to_string() != "crate" || !vis.done() {
            return Err("trace events have pub(crate) visibility".into());
        }
        keyword = input.ident()?;
    }
    if keyword.to_string() != "fn" {
        return Err("trace_event requires `fn name(parameters) { \"format\" }`".into());
    }
    let name = input.ident()?;
    let mut params = input.group(Delimiter::Parenthesis)?;
    let mut body = input.group(Delimiter::Brace)?;
    input.end()?;
    if print {
        if !body.done() {
            return Err("trace_event print override requires an empty body".into());
        }
    } else {
        body.string()?;
        body.end()?;
    }

    let mut args = TokenStream::new();
    while !params.done() {
        parameter(&mut params, &mut args)?;
    }
    // A class (the function) defines no event of its own: each listed event shares its
    // prototype, record and print.
    let span = Span::call_site();
    let mut output = TokenStream::new();
    for name in events.unwrap_or_else(|| vec![name]) {
        let mut event =
            TokenStream::from_iter([TokenTree::Ident(name), punct(';', Spacing::Alone)]);
        event.extend(args.clone());
        output.extend([
            punct(':', Spacing::Joint),
            punct(':', Spacing::Alone),
            TokenTree::Ident(Ident::new("lunar", span)),
            punct(':', Spacing::Joint),
            punct(':', Spacing::Alone),
            TokenTree::Ident(Ident::new("__trace_event", span)),
            punct('!', Spacing::Alone),
            TokenTree::Group(Group::new(Delimiter::Brace, event)),
        ]);
    }
    Ok(output)
}

/// The `__tracepoint_<event>` name of the bridge call that ends the `unsafe` block of
/// `lunar::c_trace!`, with the block itself.
fn c_trace_call(input: TokenStream) -> Result<TokenStream> {
    let mut input = Input::new(input);
    let keyword = match input.0.next() {
        Some(TokenTree::Ident(word)) if word.to_string() == "unsafe" => word,
        _ => return Err("c_trace! takes `unsafe { .. rust_do_trace_<event>(..) }`".into()),
    };
    let block = match input.0.next() {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => group,
        _ => return Err("c_trace! takes `unsafe { .. rust_do_trace_<event>(..) }`".into()),
    };
    input.end()?;
    // The tail expression: the tokens after the last top-level `;`.
    let tokens: Vec<TokenTree> = block.stream().into_iter().collect();
    let start = tokens
        .iter()
        .rposition(|token| matches!(token, TokenTree::Punct(p) if p.as_char() == ';'))
        .map_or(0, |i| i + 1);
    let tail = &tokens[start..];
    let path = match tail.split_last() {
        Some((TokenTree::Group(args), path)) if args.delimiter() == Delimiter::Parenthesis => path,
        _ => return Err("the c_trace! block must end in a rust_do_trace_<event>(..) call".into()),
    };
    let path_ok = !path.is_empty()
        && path.iter().all(|token| match token {
            TokenTree::Ident(_) => true,
            TokenTree::Punct(p) => p.as_char() == ':',
            _ => false,
        });
    let last = match path.last() {
        Some(TokenTree::Ident(last)) if path_ok => last,
        _ => return Err("the c_trace! bridge must be a plain path".into()),
    };
    let event = last
        .to_string()
        .strip_prefix("rust_do_trace_")
        .filter(|event| !event.is_empty())
        .map(str::to_owned)
        .ok_or("the c_trace! block must end in a rust_do_trace_<event>(..) call")?;
    let mut key = TokenStream::from_iter([TokenTree::Ident(Ident::new(
        &format!("__tracepoint_{event}"),
        last.span(),
    ))]);
    key.extend([punct(';', Spacing::Alone)]);
    key.extend([TokenTree::Ident(keyword), TokenTree::Group(block)]);
    let span = Span::call_site();
    Ok(TokenStream::from_iter([
        punct(':', Spacing::Joint),
        punct(':', Spacing::Alone),
        TokenTree::Ident(Ident::new("lunar", span)),
        punct(':', Spacing::Joint),
        punct(':', Spacing::Alone),
        TokenTree::Ident(Ident::new("__c_trace", span)),
        punct('!', Spacing::Alone),
        TokenTree::Group(Group::new(Delimiter::Brace, key)),
    ]))
}

/// Emits a trace event that the feature's C trace header defines, through its generated
/// `rust_do_trace_<event>` bridge, only when the event is enabled.
///
/// ```c
/// trace_sched_set_boost(boost);
/// ```
///
/// ```ignore
/// // SAFETY: trace.c defines this event, which copies the scalars synchronously.
/// lunar::c_trace!(unsafe { generated::rust_do_trace_sched_set_boost(boost) });
/// ```
///
/// The block ends in the bridge call; statements before it run only when the event is
/// enabled. The feature header declares the bridge; the macro declares the event's
/// `__tracepoint_<event>`, which the C trace header defines in the same module. A disabled
/// event costs one static branch, as the C `trace_<event>()`; with `CONFIG_LOCKDEP` the bridge
/// is always called so that C keeps its RCU checks.
#[proc_macro]
pub fn c_trace(input: TokenStream) -> TokenStream {
    c_trace_call(input).unwrap_or_else(|message| {
        TokenStream::from_iter([
            TokenTree::Ident(Ident::new("compile_error", Span::call_site())),
            punct('!', Spacing::Alone),
            TokenTree::Group(Group::new(
                Delimiter::Brace,
                TokenTree::Literal(Literal::string(&message)).into(),
            )),
        ])
    })
}

/// Declares module parameters, one block per parameter.
///
/// ```ignore
/// lunar::params! {
///     DEBUG: u32 {
///         name: millet_debug,
///         default: 10,
///         perm: group_rw,
///         symbol: true,
///         description: "Debug level.",
///     },
///     TEXT: &CStr {
///         default: c"hello",
///     },
///     MIGT_FREQ: Callback<0> {
///         description: "Target frequency.",
///     },
///     THRESH: [u32; 4] {
///         default: [150, 150, 150, 150],
///     },
/// }
/// ```
///
/// Every key is optional. `name` defaults to the static's name in lower case, `default` to 0,
/// false or `c""`, and `perm` to 0o644 (read for all, write for root). Other permissions are
/// `read_only`, `root_only`, `root_read`, `root_write`, `group_rw`, `group_read`, or an octal
/// literal. The scalar types are `bool`, `i32`, `u32`, `isize` and `usize` (C `bool`, `int`,
/// `uint`, `long`, `ulong`); `&CStr` is a C `charp`; any other type is a callback handler
/// that implements [`ParamCb`](crate::module_param::ParamCb). A scalar can keep a C linker name
/// for its storage with `symbol: true` (the parameter name) or `symbol: "name"`; a
/// block-level `symbol_prefix: "..."` (anywhere in the block) goes in front of every symbol.
/// `prefix: sched_walt` names a built-in parameter `sched_walt.<name>` instead of
/// `<module>.<name>`. `[T; N]` with a scalar `T` and a literal `N` is an array
/// ([`ParamArray`](crate::module_param::ParamArray), C `module_param_array()` without a count);
/// its default is every element 0 or false. Write an array's default in `[params]` of the
/// manifest as well, as for a C array.
///
/// One block emits the parameters' `.modinfo` records in the order written. A module has at
/// most one `params!` block. Scalars are read with `get()` and written with `set()`, array
/// elements with `get(index)` and `set(index, value)`; a charp's
/// contents are read under `lock()`. Callbacks run under the parameter lock and must not take
/// it again.
#[proc_macro]
pub fn params(input: TokenStream) -> TokenStream {
    params::params(input)
}

/// Declares a kernel module on both supported branches.
///
/// ```ignore
/// lunar::module! {
///     type: Foo,
///     name: "foo",
///     description: "Foo",
/// }
/// ```
///
/// The keys may come in any order. `authors` defaults to `["LunarKernel Developers"]` and
/// `license` to `"GPL"`; write them only for other values. A module without state gives
/// `init: || { .. }` instead of `type`.
///
/// `log_prefix` sets what `pr_err!` and the other printing macros put before a message:
/// leave it out for the module name (`foo: message`), write `log_prefix: "qs"` for another
/// prefix, or `log_prefix: none` for none, when the messages carry their own prefixes.
///
/// The other keys are those of the type form: `restricted_hooks: [..]` with
/// `restricted_failure: disable`, `permanent: true` (with optional `alias: [..]` and
/// `firmware: [..]`), and `modinfo: [softdep = "..", built_with = ".."]`; see
/// `lunar::module`.
#[proc_macro]
pub fn module(input: TokenStream) -> TokenStream {
    module::module(input)
}

/// Declares a trace event whose C metadata is generated from the source by lunar.
///
/// ```ignore
/// #[lunar::trace_event]
/// fn sample(mask: &Cpumask, #[c_type = "pid_t"] pid: i32, comm: &[u8; 16]) {
///     "mask=%lx pid=%d comm=%s"
/// }
///
/// #[lunar::trace_event(events(mvp_pick_next, mvp_preempt))]
/// fn mvp_task(#[c_type = "pid_t"] pid: i32, hist: &[u32; 2]) {
///     "pid=%d" // or print = r#""pid=%d h=%u", __entry->pid, __entry->hist[0]"#
/// }
/// ```
///
/// The first is the C `TRACE_EVENT(sample, ..)` with `__field(unsigned long, mask)` assigned
/// `cpumask_bits(mask)[0]`; the second a `DECLARE_EVENT_CLASS` and one `DEFINE_EVENT` per
/// listed event. Options: `print = ".."` (the whole `TP_printk`, with an empty body),
/// `fields(..)` (the record order) and `events(..)` (a class). See the crate README.
#[proc_macro_attribute]
pub fn trace_event(attribute: TokenStream, item: TokenStream) -> TokenStream {
    event(attribute, item).unwrap_or_else(|message| {
        TokenStream::from_iter([
            TokenTree::Ident(Ident::new("compile_error", Span::call_site())),
            punct('!', Spacing::Alone),
            TokenTree::Group(Group::new(
                Delimiter::Brace,
                TokenTree::Literal(Literal::string(&message)).into(),
            )),
        ])
    })
}

/// Attaches a function to an Android vendor hook.
///
/// ```ignore
/// #[lunar::hook(android_vh_ra_tuning_max_page)]
/// fn on_ra_tuning_max_page(state: &State, ractl: &ReadaheadControl, max_page: &mut c_ulong) {
///     // ...
/// }
///
/// let registration = on_ra_tuning_max_page::register(&STATE)?;
/// ```
///
/// The first parameter is the hook's data, `&T`; the audited hook catalogue gives the types of
/// the others, and a signature that does not match it fails to compile. The attribute keeps the
/// function and adds a module of the same name with `Hook`, the hook's marker type, and:
///
/// - for a normal hook (`android_vh_*`, `lunar_vh_*`), `register(&'static T)` and `register_owned(T)`, which
///   return a [`Registration`](crate::vendor_hook::Registration) that detaches the hook when
///   dropped;
/// - for a restricted hook (`android_rvh_*`, `lunar_rvh_*`), nothing more: name the function in the module's
///   `restricted_hooks: [on_fork => &FORKS]`;
/// - with `permanent`, `register_permanent(&'static T, forever)` for a permanent module.
///
/// `late` runs the function after the probes at the default priority (C
/// `register_trace_prio_*(fn, data, TRACEPOINT_DEFAULT_PRIO - 1)`), so it sees and can override
/// what they wrote; a restricted hook has no order and refuses it. Only catalogue entries that
/// pass options on take it (the mm and vmscan entries of the zram layer, `tune_swappiness` and
/// `mem_cgroup_css_offline`); another entry fails with "no rules expected".
///
/// `symbol = name` names the generated symbols when two features attach the same hook. `abi`
/// declares a legacy bridge whose C half (`LUNAR_RUST_VH`) gives the prototype: its parameters
/// after the data keep their raw C types. `bridge` declares a function that C registers itself:
/// its parameters are the raw hook arguments without data, and no registration is generated.
#[proc_macro_attribute]
pub fn hook(attribute: TokenStream, item: TokenStream) -> TokenStream {
    attrs::hook_attribute(attribute, item)
}

/// Exports a Rust function to C.
///
/// ```ignore
/// #[lunar::export(gpl, namespace = "X", crc_pin = "0x1234", context = Cmd)]
/// pub fn query_binder_app_stat(uid: i32) -> u32 {
///     // ...
/// }
/// ```
///
/// The build derives the C prototype from the Rust signature; a parameter whose C type it cannot
/// name takes `#[c_type = ".."]`, the return type `c_return = ".."`. The options are `gpl`,
/// `namespace`, `crc_pin`, `c_return`, `context` and `symbol = c_name`, the C name when it is not
/// the function's own: the function then stays an ordinary Rust function. A legacy bridge, whose
/// C wrapper the feature writes with `LUNAR_RUST_EXPORT`, takes `c_header` (with `symbol` and
/// `id` only) and may be an `unsafe fn` whose preconditions the C caller meets.
#[proc_macro_attribute]
pub fn export(attribute: TokenStream, item: TokenStream) -> TokenStream {
    attrs::export_attribute(attribute, item)
}

/// Makes a Rust function the body of a C function that the generated object glue defines.
///
/// ```ignore
/// #[lunar::c_fn(walt_cpufreq_transition)]
/// fn walt_cpufreq_transition_rust(cpu: c_int) {
///     // ...
/// }
/// ```
///
/// The glue defines `walt_cpufreq_transition` with the prototype that a feature header declares,
/// and calls this function, which the attribute makes `#[no_mangle] extern "C"`. kCFI then hashes
/// the C prototype, so C can call the C name through a function pointer.
#[proc_macro_attribute]
pub fn c_fn(attribute: TokenStream, item: TokenStream) -> TokenStream {
    attrs::c_fn_attribute(attribute, item)
}

/// Defines a safe userspace ioctl handler and its checked `int (void *)` C entry.
///
/// ```ignore
/// #[lunar::ioctl_handler]
/// fn input(arg: UserArg) -> i32 {
///     // ...
/// }
/// ```
///
/// The function becomes a static [`Handler`](crate::miscdevice::Handler) of the same name, for
/// a [`Registry`](crate::miscdevice::Registry). `entry = name` also defines the C entry as
/// `name`, for direct calls.
#[proc_macro_attribute]
pub fn ioctl_handler(attribute: TokenStream, item: TokenStream) -> TokenStream {
    attrs::ioctl_handler_attribute(attribute, item)
}

/// Names the trace system and its C headers for the trace events in this file.
///
/// ```ignore
/// lunar::trace_system! {
///     name: demo,
///     headers: ["linux/sched.h"],
/// }
///
/// #[lunar::trace_event]
/// fn count(#[c_type = "pid_t"] pid: i32, count: u64) {
///     "pid=%d count=%llu"
/// }
/// ```
///
/// The build reads this declaration with the file's `#[lunar::trace_event]` functions to
/// generate the trace metadata. Each file declares one system; `headers` is optional.
#[proc_macro]
pub fn trace_system(input: TokenStream) -> TokenStream {
    items::trace_system_macro(input)
}

/// Declares exported C variables and READ_ONCE/WRITE_ONCE access to them.
///
/// ```ignore
/// lunar::export_var! {
///     /// Whether ART runs a GC; stock vendor modules read it.
///     IS_DOING_GC: i32 {
///         symbol: is_doing_gc,
///         gpl: true,
///         crc_pin: "0x2182515b",
///     },
/// }
/// ```
///
/// The build writes the C half: the storage, its export and its CRC pin, in the generated
/// export unit of the object whose Rust root reaches the declaration. `symbol` is the C name.
/// `gpl: true` exports it with `EXPORT_SYMBOL_GPL` (omit it for `EXPORT_SYMBOL`), `namespace`
/// names a symbol namespace, `crc_pin` keeps a stock CRC that a `crc-pin` entry of the vendor's
/// `allow/` approves, and `default` is the C initializer (omitted, the storage starts at zero).
/// The types are the [`params!`](crate::params!) scalars `bool`, `i32`, `u32`, `isize` and
/// `usize` (C `bool`, `int`, `unsigned int`, `long`, `unsigned long`). The variable is a row of
/// the feature's committed `abi/expected-exports.symvers`, like a native export. This creates
/// no second storage; a type that does not match the C storage leaves an undefined type marker
/// at link time.
#[proc_macro]
pub fn export_var(input: TokenStream) -> TokenStream {
    items::export_var_macro(input)
}
