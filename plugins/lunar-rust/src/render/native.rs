// SPDX-License-Identifier: GPL-2.0

//! Native exports: the C definitions of the exports of an object and the Rust types of their
//! ABI assertion, appended to the object's Rust root, and the C storage of the object's
//! `lunar::export_var!` entries.

use crate::generate_protocol::{
    ExportVar,
    GenerateObject,
    NativeRequest, //
};

/// The generated C file of a feature with one object.
const GENERATED: &str = "lunar_exports.gen.c";

/// The C declaration of `ty` named `name`: `int n`, `struct task_struct *p`.
fn c_declaration(ty: &str, name: &str) -> String {
    if ty.ends_with('*') {
        format!("{ty}{name}")
    } else {
        format!("{ty} {name}")
    }
}

/// The generated C file that defines the native exports of `object`: the historical name
/// in a feature with one object, a name per object otherwise.
pub fn native_leaf(objects: &[GenerateObject], object: &str) -> String {
    leaf_of(objects.len(), object)
}

/// [`native_leaf`] of `object` in a feature with `objects` objects.
pub fn leaf_of(objects: usize, object: &str) -> String {
    if objects == 1 {
        GENERATED.into()
    } else {
        format!("{object}_exports.gen.c")
    }
}

/// The C initializer of `var`: its `default`, or zero. The minimum of `int` and `long` is
/// written as an expression: its magnitude is no constant of the type, and C negates the
/// constant, so `-9223372036854775808` would be an unsigned constant that `-Werror` refuses.
fn initializer(var: &ExportVar) -> String {
    match (&var.default, var.c.as_str()) {
        (None, "bool") => "false".into(),
        (None, _) => "0".into(),
        (Some(value), "uint") => format!("{value}U"),
        (Some(value), "ulong") => format!("{value}UL"),
        (Some(value), "int") if *value == i32::MIN.to_string() => "(-2147483647 - 1)".into(),
        (Some(value), "long") if *value == i64::MIN.to_string() => {
            "(-9223372036854775807L - 1)".into()
        }
        (Some(value), _) => value.clone(),
    }
}

/// The C storage and export of `var`, and its CRC pin.
fn render_var(var: &ExportVar) -> String {
    let kind = format!(
        "LUNAR_RUST_EXPORT_VAR{}{}",
        if var.gpl { "_GPL" } else { "" },
        if var.namespace.is_empty() { "" } else { "_NS" }
    );
    let namespace = if var.namespace.is_empty() {
        String::new()
    } else {
        format!(", {}", var.namespace)
    };
    let mut c = format!(
        "{kind}({}, {}, {}{namespace});\n",
        var.c,
        var.symbol,
        initializer(var)
    );
    if !var.pin.is_empty() {
        c.push_str(&format!(
            "ANDROID_KABI_CRC_PIN({}, {});\n",
            var.symbol, var.pin
        ));
    }
    c
}

/// The native exports of one object: the name of its generated C file, the C file and the
/// text to append to its Rust root; no text without a native function export.
pub fn render(
    marker: &str,
    objects: &[GenerateObject],
    request: &NativeRequest,
) -> (String, String, String) {
    let mut c = format!(
        "/* {marker} */\n#include <linux/android_kabi.h>\n#include <lunar/rust/export.h>\n"
    );
    for h in &request.headers {
        c.push_str(&format!("#include <{h}>\n"));
    }
    let mut types = String::from(
        "\n// Generated from the C prototypes derived from the Rust signatures; unknown C types fail closed.\n#[allow(non_camel_case_types, dead_code)]\nmod __lunar_export_types {\n",
    );
    for native in &request.exports {
        let e = &native.export;
        c.push_str(&format!(
            "#define lunar_rust_export_{0} __lunar_rs_{0}\n",
            e.name
        ));
        let kind = format!(
            "LUNAR_RUST_EXPORT{}{}",
            if e.gpl { "_GPL" } else { "" },
            if e.namespace.is_empty() { "" } else { "_NS" }
        );
        let args = &native.args;
        let params = if e.params.is_empty() {
            "void".to_string()
        } else {
            e.params
                .iter()
                .zip(args)
                .map(|(ty, arg)| c_declaration(ty, arg))
                .collect::<Vec<_>>()
                .join(", ")
        };
        c.push_str(&format!(
            "{kind}({}, {}, LUNAR_RUST_PROTO({params}), LUNAR_RUST_ARGS({}){});\n",
            e.ret,
            e.name,
            args.join(", "),
            if e.namespace.is_empty() {
                String::new()
            } else {
                format!(", {}", e.namespace)
            }
        ));
        if !e.pin.is_empty() {
            c.push_str(&format!("ANDROID_KABI_CRC_PIN({}, {});\n", e.name, e.pin));
        }
        types.push_str(&format!(
            "pub(crate) type {} = extern \"C\" fn({}) -> {};\n",
            e.name,
            e.rust_args.join(", "),
            e.rust_ret
        ));
    }
    types.push_str("}\n");
    if !request.vars.is_empty() {
        // `bool`, `true` and `false` of the storage types and initializers.
        c.push_str("#include <linux/stddef.h>\n#include <linux/types.h>\n");
    }
    for var in &request.vars {
        c.push_str(&render_var(var));
    }
    if request.exports.is_empty() {
        types.clear();
    }
    (native_leaf(objects, &request.object), c, types)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::{
        Export,
        ExportSignature, //
    };
    use crate::generate_protocol::NativeExport;

    const MARKER: &str = "@generated by lunar. Do not edit; run \"lunar build\" to regenerate.";

    fn export(name: &str, params: &[&str], ret: &str, rust: (&[&str], &str)) -> Export {
        Export {
            name: name.to_string(),
            gpl: true,
            namespace: String::new(),
            pin: String::new(),
            signature: ExportSignature::default(),
            ret: ret.to_string(),
            params: params.iter().map(ToString::to_string).collect(),
            rust_args: rust.0.iter().map(ToString::to_string).collect(),
            rust_ret: rust.1.to_string(),
        }
    }

    fn object(name: &str, sources: &[&str]) -> GenerateObject {
        GenerateObject {
            name: name.to_string(),
            sources: sources.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn the_exports_of_an_object_get_c_definitions_and_rust_types() {
        let objects = [
            object("arch", &["arch/arch_main.rs"]),
            object("policy", &["policy/policy_main.rs"]),
        ];
        let mut read = export(
            "demo_read",
            &["unsigned int", "u64 *"],
            "int",
            (&["u32", "*mut u64"], "i32"),
        );
        read.gpl = false;
        read.namespace = "DEMO".to_string();
        read.pin = "0x12345678".to_string();
        let request = NativeRequest {
            object: "arch".to_string(),
            root: "arch/arch_main.rs".to_string(),
            headers: vec!["linux/sched.h".to_string()],
            exports: vec![
                NativeExport {
                    export: read,
                    args: vec!["partid".to_string(), "out".to_string()],
                },
                NativeExport {
                    export: export("demo_write", &[], "void", (&[], "()")),
                    args: Vec::new(),
                },
            ],
            vars: Vec::new(),
        };
        let (leaf, c, types) = render(MARKER, &objects, &request);
        assert_eq!(leaf, "arch_exports.gen.c");
        assert_eq!(
            c,
            format!(
                "/* {MARKER} */\n#include <linux/android_kabi.h>\n#include <lunar/rust/export.h>\n#include <linux/sched.h>\n#define lunar_rust_export_demo_read __lunar_rs_demo_read\nLUNAR_RUST_EXPORT_NS(int, demo_read, LUNAR_RUST_PROTO(unsigned int partid, u64 *out), LUNAR_RUST_ARGS(partid, out), DEMO);\nANDROID_KABI_CRC_PIN(demo_read, 0x12345678);\n#define lunar_rust_export_demo_write __lunar_rs_demo_write\nLUNAR_RUST_EXPORT_GPL(void, demo_write, LUNAR_RUST_PROTO(void), LUNAR_RUST_ARGS());\n"
            )
        );
        assert_eq!(
            types,
            "\n// Generated from the C prototypes derived from the Rust signatures; unknown C types fail closed.\n#[allow(non_camel_case_types, dead_code)]\nmod __lunar_export_types {\npub(crate) type demo_read = extern \"C\" fn(u32, *mut u64) -> i32;\npub(crate) type demo_write = extern \"C\" fn() -> ();\n}\n"
        );
        assert_eq!(native_leaf(&objects[..1], "arch"), "lunar_exports.gen.c");
    }

    fn var(symbol: &str, rust: &str, c: &str) -> ExportVar {
        ExportVar {
            symbol: symbol.to_string(),
            rust: rust.to_string(),
            c: c.to_string(),
            ..ExportVar::default()
        }
    }

    #[test]
    fn the_variables_of_an_object_get_c_storage_exports_and_pins() {
        let objects = [object("game", &["game_main.rs"])];
        let mut gc = var("is_doing_gc", "i32", "int");
        gc.gpl = true;
        gc.pin = "0x2182515b".to_string();
        let mut ready = var("demo_ready", "bool", "bool");
        ready.namespace = "DEMO".to_string();
        ready.default = Some("true".to_string());
        let mut limit = var("demo_limit", "usize", "ulong");
        limit.gpl = true;
        limit.namespace = "DEMO".to_string();
        limit.default = Some("41".to_string());
        let request = NativeRequest {
            object: "game".to_string(),
            root: "game_main.rs".to_string(),
            headers: Vec::new(),
            exports: Vec::new(),
            vars: vec![limit, ready, gc, var("demo_count", "u32", "uint")],
        };
        let (leaf, c, types) = render(MARKER, &objects, &request);
        assert_eq!(leaf, "lunar_exports.gen.c");
        assert_eq!(
            c,
            format!(
                "/* {MARKER} */\n#include <linux/android_kabi.h>\n#include <lunar/rust/export.h>\n#include <linux/stddef.h>\n#include <linux/types.h>\nLUNAR_RUST_EXPORT_VAR_GPL_NS(ulong, demo_limit, 41UL, DEMO);\nLUNAR_RUST_EXPORT_VAR_NS(bool, demo_ready, true, DEMO);\nLUNAR_RUST_EXPORT_VAR_GPL(int, is_doing_gc, 0);\nANDROID_KABI_CRC_PIN(is_doing_gc, 0x2182515b);\nLUNAR_RUST_EXPORT_VAR(uint, demo_count, 0);\n"
            )
        );
        assert_eq!(types, "", "variables append no Rust types");
    }

    #[test]
    fn the_minimum_defaults_are_c_constant_expressions() {
        let with = |rust: &str, c: &str, default: &str| {
            let mut v = var("demo_low", rust, c);
            v.default = Some(default.to_string());
            initializer(&v)
        };
        assert_eq!(with("i32", "int", "-2147483648"), "(-2147483647 - 1)");
        assert_eq!(with("i32", "int", "-2147483647"), "-2147483647");
        assert_eq!(
            with("isize", "long", "-9223372036854775808"),
            "(-9223372036854775807L - 1)"
        );
        assert_eq!(
            with("isize", "long", "-9223372036854775807"),
            "-9223372036854775807"
        );
        assert_eq!(with("isize", "long", "-2"), "-2");
        assert_eq!(
            with("usize", "ulong", "18446744073709551615"),
            "18446744073709551615UL"
        );
        assert_eq!(with("u32", "uint", "4294967295"), "4294967295U");
        let mut low = var("demo_low", "isize", "long");
        low.default = Some(i64::MIN.to_string());
        assert_eq!(
            render_var(&low),
            "LUNAR_RUST_EXPORT_VAR(long, demo_low, (-9223372036854775807L - 1));\n"
        );
    }
}
