// SPDX-License-Identifier: GPL-2.0

//! Trace events: the `TRACE_EVENT` header of each trace system, the C file that creates their
//! trace points, and the Rust types of the ABI assertion of each system, appended to the file
//! that declares it.

use crate::facts::{
    TraceEvent,
    TraceFieldKind,
    TraceSystem, //
};

/// The generated C file that creates the trace points.
pub const GENERATED: &str = "lunar_traces.gen.c";

/// The generated header of the trace system `system`.
pub fn header_name(system: &TraceSystem) -> String {
    format!("{}.gen.h", system.name)
}

/// The `TRACE_EVENT` header of `system`.
pub fn header(marker: &str, system: &TraceSystem) -> String {
    let guard = format!("_LUNAR_TRACE_{}_GEN_H", system.name.to_ascii_uppercase());
    let mut h = format!(
        "/* {marker} */\n#undef TRACE_SYSTEM\n#define TRACE_SYSTEM {}\n#if !defined({guard}) || defined(TRACE_HEADER_MULTI_READ)\n#define {guard}\n#include <linux/tracepoint.h>\n",
        system.name
    );
    for header in &system.headers {
        h.push_str(&format!("#include \"{header}\"\n"));
    }
    // A run of adjacent events with one prototype, record and print shares one event class.
    let mut events = system.events.as_slice();
    while let Some(event) = events.first() {
        let run = events
            .iter()
            .take_while(|other| {
                other.args == event.args
                    && other.fields == event.fields
                    && other.print == event.print
            })
            .count();
        let (proto, args) = prototype(event);
        if run == 1 {
            h.push_str(&format!("TRACE_EVENT({},\n", event.name));
            h.push_str(&body(event, &proto, &args));
        } else {
            h.push_str(&format!("DECLARE_EVENT_CLASS({},\n", event.name));
            h.push_str(&body(event, &proto, &args));
            for member in &events[..run] {
                h.push_str(&format!(
                    "DEFINE_EVENT({}, {},\n TP_PROTO({proto}),\n TP_ARGS({args}));\n",
                    event.name, member.name
                ));
            }
        }
        events = &events[run..];
    }
    h.push_str(&format!("#endif\n#undef TRACE_INCLUDE_PATH\n#define TRACE_INCLUDE_PATH .\n#undef TRACE_INCLUDE_FILE\n#define TRACE_INCLUDE_FILE {}.gen\n#include <trace/define_trace.h>\n", system.name));
    h
}

/// The `TP_PROTO` and `TP_ARGS` contents of `event`.
fn prototype(event: &TraceEvent) -> (String, String) {
    let proto = event
        .args
        .iter()
        .map(|a| format!("{} {}", a.c, a.name))
        .collect::<Vec<_>>()
        .join(", ");
    let args = event
        .args
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    (proto, args)
}

/// The arguments of `TRACE_EVENT` or `DECLARE_EVENT_CLASS` after the name, with the closing `);`.
fn body(event: &TraceEvent, proto: &str, args: &str) -> String {
    let mut h = format!(" TP_PROTO({proto}),\n TP_ARGS({args}),\n TP_STRUCT__entry(\n");
    for f in &event.fields {
        h.push_str(&match &f.kind {
            TraceFieldKind::Scalar { ty } => format!("  __field({ty}, {})\n", f.name),
            TraceFieldKind::Array { ty, len } => {
                format!("  __array({ty}, {}, {len})\n", f.name)
            }
            TraceFieldKind::String => format!("  __string({}, {})\n", f.name, f.source),
        });
    }
    h.push_str(" ),\n TP_fast_assign(\n");
    for f in &event.fields {
        h.push_str(&match &f.kind {
            TraceFieldKind::Scalar { .. } => {
                format!("  __entry->{} = {};\n", f.name, f.source)
            }
            // A char array copies its length in bytes; other elements copy the whole field.
            TraceFieldKind::Array { ty, len } if ty == "char" => {
                format!("  memcpy(__entry->{}, {}, {len});\n", f.name, f.source)
            }
            TraceFieldKind::Array { .. } => format!(
                "  memcpy(__entry->{0}, {1}, sizeof(__entry->{0}));\n",
                f.name, f.source
            ),
            TraceFieldKind::String => format!("  __assign_str({});\n", f.name),
        });
    }
    h.push_str(&format!(" ),\n TP_printk({})\n);\n", event.print));
    h
}

/// The Rust types of the events of `system`, with a check of each argument's readers.
pub fn types(system: &TraceSystem) -> String {
    let mut types = String::from(
        "\n#[allow(non_camel_case_types, dead_code)]\nmod __lunar_trace_types {\n#[allow(unused_imports)] use super::*;\n",
    );
    for e in &system.events {
        for a in &e.args {
            for reader in &a.readers {
                types.push_str(&format!(
                    "const _: () = lunar::trace::check_reader::<{}>({reader:?});\n",
                    a.rust.replace("'_", "'static")
                ));
            }
        }
        types.push_str(&format!(
            "pub(crate) type {} = unsafe extern \"C\" fn({});\n",
            e.name,
            e.args
                .iter()
                .map(|a| a.raw.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    types.push_str("}\n");
    types
}

/// The C file that creates the trace points of `systems`, which includes their headers.
pub fn c(marker: &str, systems: &[&TraceSystem]) -> String {
    let mut c =
        format!("/* {marker} */\n#define CREATE_TRACE_POINTS\n#define CREATE_RUST_TRACE_POINTS\n");
    for system in systems {
        c.push_str(&format!("#include \"{}\"\n", header_name(system)));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::{
        TraceArgument,
        TraceEvent,
        TraceField, //
    };

    const MARKER: &str = "@generated by lunar. Do not edit; run \"lunar build\" to regenerate.";

    fn argument(name: &str, rust: &str, c: &str, raw: &str, readers: &[&str]) -> TraceArgument {
        TraceArgument {
            name: name.into(),
            rust: rust.into(),
            c: c.into(),
            raw: raw.into(),
            readers: readers.iter().map(|r| r.to_string()).collect(),
        }
    }

    fn field(name: &str, source: &str, kind: TraceFieldKind) -> TraceField {
        TraceField {
            name: name.into(),
            source: source.into(),
            kind,
        }
    }

    fn scalar(ty: &str) -> TraceFieldKind {
        TraceFieldKind::Scalar { ty: ty.into() }
    }

    /// The system `name` of one event `tick(pid: i32, comm: &[u8; 16], msg: &CStr)`
    /// whose pid has the C type `pid_t`.
    fn event_system(name: &str) -> TraceSystem {
        const CHAR_POINTER: &str = "*const lunar::ffi::c_char";
        TraceSystem {
            name: name.into(),
            headers: Vec::new(),
            events: vec![TraceEvent {
                name: "tick".into(),
                args: vec![
                    argument("pid", "i32", "int", "i32", &[]),
                    argument("comm", "&[u8;16]", "const char *", CHAR_POINTER, &[]),
                    argument("msg", "&core::ffi::CStr", "const char *", CHAR_POINTER, &[]),
                ],
                fields: vec![
                    field("pid", "pid", scalar("pid_t")),
                    field(
                        "comm",
                        "comm",
                        TraceFieldKind::Array {
                            ty: "char".into(),
                            len: 16,
                        },
                    ),
                    field("msg", "msg", TraceFieldKind::String),
                ],
                print: r#""pid=%d comm=%s msg=%s", __entry->pid, __entry->comm, __get_str(msg)"#
                    .into(),
            }],
        }
    }

    /// The system `demo` of one event `sample(view: Option<View<'_>>, value: u32)` that
    /// records the pid of a nullable view.
    fn pointer_system() -> TraceSystem {
        const RAW: &str = "<Option<View<'static>> as lunar::trace::Argument>::Raw";
        TraceSystem {
            name: "demo".into(),
            headers: Vec::new(),
            events: vec![TraceEvent {
                name: "sample".into(),
                args: vec![
                    argument(
                        "view",
                        "Option<View<'_>>",
                        "struct sample *",
                        RAW,
                        &["nullable:pid"],
                    ),
                    argument("value", "u32", "unsigned int", "u32", &[]),
                ],
                fields: vec![
                    field("pid", "view ? view->pid : -1", scalar("pid_t")),
                    field("value", "value", scalar("u32")),
                ],
                print: r#""pid=%d value=%u", __entry->pid, __entry->value"#.into(),
            }],
        }
    }

    #[test]
    fn default_fields_and_dynamic_strings_preserve_schema() {
        let header = header(MARKER, &event_system("demo"));
        assert!(header.starts_with(&format!(
            "/* {MARKER} */\n#undef TRACE_SYSTEM\n#define TRACE_SYSTEM demo\n#if !defined(_LUNAR_TRACE_DEMO_GEN_H) || defined(TRACE_HEADER_MULTI_READ)\n"
        )));
        assert!(header.contains("TP_PROTO(int pid, const char * comm, const char * msg)"));
        assert!(header.contains("__field(pid_t, pid)"));
        assert!(header.contains("__array(char, comm, 16)"));
        assert!(header.contains("__string(msg, msg)"));
        assert!(header.contains("memcpy(__entry->comm, comm, 16);"));
        assert!(header.contains("__assign_str(msg);"));
        assert!(header.contains(
            r#"TP_printk("pid=%d comm=%s msg=%s", __entry->pid, __entry->comm, __get_str(msg))"#
        ));
        let tail = "#define TRACE_INCLUDE_FILE demo.gen\n#include <trace/define_trace.h>\n";
        assert!(header.ends_with(tail), "{header}");
    }

    #[test]
    fn argument_record_and_print_orders_are_independent() {
        const RAW: &str = "<Option<View<'static,(u32,u64)>> as lunar::trace::Argument>::Raw";
        let system = TraceSystem {
            name: "demo".into(),
            headers: vec!["demo.h".into()],
            events: vec![TraceEvent {
                name: "sample".into(),
                args: vec![
                    argument("active", "bool", "bool", "bool", &[]),
                    argument(
                        "view",
                        "Option<View<'_,(u32,u64)>>",
                        "const struct sample *",
                        RAW,
                        &["member:cpu", "bits:mask"],
                    ),
                    argument("tail", "u64", "unsigned long long", "u64", &[]),
                ],
                fields: vec![
                    field("second", "view->mask->bits[0]", scalar("u32")),
                    field("tail", "tail", scalar("u64")),
                    field("first", "view->cpu", scalar("int")),
                    field("async", "active", scalar("bool")),
                ],
                print: r#""a=%u b=%d", __entry->second, __entry->first"#.into(),
            }],
        };
        let generated = header(MARKER, &system);
        assert!(generated.contains("#include \"demo.h\""));
        assert!(generated.contains(
            "TP_PROTO(bool active, const struct sample * view, unsigned long long tail)"
        ));
        assert!(generated.contains("TP_ARGS(active, view, tail)"));
        assert!(generated.contains("__field(u32, second)\n  __field(u64, tail)\n  __field(int, first)\n  __field(bool, async)"));
        assert!(generated.contains("__entry->second = view->mask->bits[0];"));
        assert!(generated.contains("__entry->async = active;"));
        assert!(generated.contains(r#"TP_printk("a=%u b=%d", __entry->second, __entry->first)"#));
    }

    #[test]
    fn scalar_arrays_copy_the_whole_field_and_cpumasks_their_first_word() {
        let system = TraceSystem {
            name: "demo".into(),
            headers: Vec::new(),
            events: vec![TraceEvent {
                name: "sample".into(),
                args: vec![
                    argument(
                        "mask",
                        "&Cpumask",
                        "const struct cpumask *",
                        "*const c",
                        &[],
                    ),
                    argument(
                        "hist",
                        "&[u32;5]",
                        "const unsigned int *",
                        "*const u32",
                        &[],
                    ),
                ],
                fields: vec![
                    field("mask", "cpumask_bits(mask)[0]", scalar("unsigned long")),
                    field(
                        "hist",
                        "hist",
                        TraceFieldKind::Array {
                            ty: "u32".into(),
                            len: 5,
                        },
                    ),
                ],
                print: r#""mask=%lx hist=%u", __entry->mask, __entry->hist[0]"#.into(),
            }],
        };
        let header = header(MARKER, &system);
        let proto = "TP_PROTO(const struct cpumask * mask, const unsigned int * hist)";
        assert!(header.contains(proto));
        assert!(header.contains("  __field(unsigned long, mask)\n  __array(u32, hist, 5)\n"));
        assert!(header.contains("  __entry->mask = cpumask_bits(mask)[0];\n"));
        assert!(header.contains("  memcpy(__entry->hist, hist, sizeof(__entry->hist));\n"));
    }

    #[test]
    fn adjacent_events_with_one_record_share_a_class() {
        let mut system = event_system("demo");
        let tick = system.events[0].clone();
        for name in ["tock", "tack"] {
            system.events.push(TraceEvent {
                name: name.into(),
                ..tick.clone()
            });
        }
        let mut other = tick.clone();
        other.name = "other".into();
        other.print = r#""pid=%d", __entry->pid"#.into();
        system.events.push(other);
        let header = header(MARKER, &system);
        let proto =
            "TP_PROTO(int pid, const char * comm, const char * msg),\n TP_ARGS(pid, comm, msg)";
        assert!(header.contains(&format!(
            "DECLARE_EVENT_CLASS(tick,\n {proto},\n TP_STRUCT__entry(\n"
        )));
        assert!(header.contains(&format!(
            "DEFINE_EVENT(tick, tick,\n {proto});\nDEFINE_EVENT(tick, tock,\n {proto});\nDEFINE_EVENT(tick, tack,\n {proto});\nTRACE_EVENT(other,\n"
        )));
        assert_eq!(header.matches("TRACE_EVENT(").count(), 1);
    }

    #[test]
    fn generation_attaches_each_abi_proof_to_its_system_module() {
        let pointer = types(&pointer_system());
        assert!(pointer.starts_with("\n#[allow(non_camel_case_types, dead_code)]\nmod __lunar_trace_types {\n#[allow(unused_imports)] use super::*;\n"));
        assert!(pointer.contains("pub(crate) type sample = unsafe extern \"C\" fn(<Option<View<'static>> as lunar::trace::Argument>::Raw, u32);"));
        assert!(pointer.contains("check_reader::<Option<View<'static>>>(\"nullable:pid\")"));
        assert!(pointer.ends_with(");\n}\n"));
        let strings = types(&event_system("strings"));
        assert!(strings.contains("type tick = unsafe extern \"C\" fn(i32, *const lunar::ffi::c_char, *const lunar::ffi::c_char)"));
        let (strings, demo) = (event_system("strings"), pointer_system());
        assert_eq!(
            c(MARKER, &[&strings, &demo]),
            format!(
                "/* {MARKER} */\n#define CREATE_TRACE_POINTS\n#define CREATE_RUST_TRACE_POINTS\n#include \"strings.gen.h\"\n#include \"demo.gen.h\"\n"
            ),
        );
        assert_eq!(header_name(&demo), "demo.gen.h");
    }
}
