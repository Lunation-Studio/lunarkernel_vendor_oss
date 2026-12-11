// SPDX-License-Identifier: GPL-2.0

//! The extension layout of a build: the C header of the kernel tree and the Rust module of the
//! runtime provider, from the layout lunar placed and hashed.

use crate::generate_protocol::{
    ExtArea,
    ExtFeature,
    ExtTotal,
    GenerateMode,
    RuntimeRequest, //
};

/// The kinds of extension areas, in layout order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Task,
    Signal,
    Rq,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Task, Kind::Signal, Kind::Rq];

    fn key(self) -> &'static str {
        match self {
            Kind::Task => "task",
            Kind::Signal => "signal",
            Kind::Rq => "rq",
        }
    }

    fn upper(self) -> &'static str {
        match self {
            Kind::Task => "TASK",
            Kind::Signal => "SIGNAL",
            Kind::Rq => "RQ",
        }
    }
}

/// When an area's callback runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Callback {
    Fork,
    Exec,
    Free,
}

impl Callback {
    const ALL: [Callback; 3] = [Callback::Fork, Callback::Exec, Callback::Free];

    fn key(self) -> &'static str {
        match self {
            Callback::Fork => "fork",
            Callback::Exec => "exec",
            Callback::Free => "free",
        }
    }
}

/// Whether the area `area` has the callback `callback`.
fn has(area: &ExtArea, callback: Callback) -> bool {
    match callback {
        Callback::Fork => area.fork,
        Callback::Exec => area.exec,
        Callback::Free => area.free,
    }
}

/// The placed area of `kind` of `feature`.
fn slot(feature: &ExtFeature, kind: Kind) -> Option<ExtArea> {
    match kind {
        Kind::Task => feature.task,
        Kind::Signal => feature.signal,
        Kind::Rq => feature.rq,
    }
}

/// The size and alignment of the whole area of `kind`.
fn total(layout: &RuntimeRequest, kind: Kind) -> ExtTotal {
    match kind {
        Kind::Task => layout.totals.task,
        Kind::Signal => layout.totals.signal,
        Kind::Rq => layout.totals.rq,
    }
}

/// The C header (`include/lunar/ext_layout.h`).
pub fn header(marker: &str, layout: &RuntimeRequest) -> String {
    let hash = &layout.hash;
    let mut text = format!(
        "/* SPDX-License-Identifier: GPL-2.0 */\n/* {marker} */\n#ifndef _LUNAR_EXT_LAYOUT_H\n#define _LUNAR_EXT_LAYOUT_H\n\n#define LUNAR_EXT_HASH \"{hash}\"\n\n"
    );
    for kind in Kind::ALL {
        let total = total(layout, kind);
        let upper = kind.upper();
        text.push_str(&format!(
            "#define LUNAR_EXT_{upper}_SIZE {}\n#define LUNAR_EXT_{upper}_ALIGN {}\n",
            total.size, total.align
        ));
    }
    let mut slots = String::new();
    for feature in &layout.features {
        for kind in Kind::ALL {
            if let Some(slot) = slot(feature, kind) {
                let (upper, name) = (kind.upper(), &feature.c_name);
                slots.push_str(&format!(
                    "#define LUNAR_EXT_{upper}_OFF_{name} {}\n#define LUNAR_EXT_{upper}_SIZE_{name} {}\n#define LUNAR_EXT_{upper}_ALIGN_{name} {}\n",
                    slot.off, slot.size, slot.align
                ));
            }
        }
    }
    if !slots.is_empty() {
        text.push('\n');
        text.push_str(&slots);
    }
    text.push_str("\nstruct task_struct;\nstruct signal_struct;\n\n");
    let mut prototypes = String::new();
    let mut calls = String::new();
    for kind in [Kind::Task, Kind::Signal] {
        for callback in Callback::ALL {
            let (_, arguments) = signature(kind, callback);
            let mut called = Vec::new();
            for feature in layout
                .features
                .iter()
                .filter(|f| f.mode == GenerateMode::Builtin)
            {
                if slot(feature, kind).is_some_and(|a| has(&a, callback)) {
                    let call = format!(
                        "{}({arguments});",
                        function(&feature.c_name, kind, callback)
                    );
                    called.push(match &feature.enable {
                        Some(symbol) => format!("if (IS_ENABLED(CONFIG_{symbol})) {call}"),
                        None => call,
                    });
                }
            }
            let body = if called.is_empty() {
                String::new()
            } else {
                format!("{} ", called.join(" "))
            };
            calls.push_str(&format!(
                "#define LUNAR_EXT_{}_{}_CALLS({arguments}) do {{ {body}}} while (0)\n",
                kind.upper(),
                callback.key().to_ascii_uppercase()
            ));
        }
    }
    for feature in layout
        .features
        .iter()
        .filter(|f| f.mode == GenerateMode::Builtin)
    {
        for kind in [Kind::Task, Kind::Signal] {
            for callback in Callback::ALL {
                if slot(feature, kind).is_some_and(|a| has(&a, callback)) {
                    let (parameters, _) = signature(kind, callback);
                    prototypes.push_str(&format!(
                        "void {}({parameters});\n",
                        function(&feature.c_name, kind, callback)
                    ));
                }
            }
        }
    }
    if !prototypes.is_empty() {
        text.push_str(&prototypes);
        text.push('\n');
    }
    text.push_str(&calls);
    text.push_str(
        "\n/* X(module name, task off, task size, signal off, signal size, rq off, rq size, owned) */\n#define LUNAR_EXT_MODULES(X)",
    );
    for feature in layout
        .features
        .iter()
        .filter(|f| f.mode == GenerateMode::Module)
    {
        let pair = |kind| slot(feature, kind).map_or((0, 0), |slot: ExtArea| (slot.off, slot.size));
        let (task, signal, rq) = (pair(Kind::Task), pair(Kind::Signal), pair(Kind::Rq));
        let owned = u8::from(feature.task.is_some_and(|area| area.owned));
        for module in &feature.modules {
            text.push_str(&format!(
                " \\\n\tX(\"{module}\", {}, {}, {}, {}, {}, {}, {owned})",
                task.0, task.1, signal.0, signal.1, rq.0, rq.1
            ));
        }
    }
    text.push_str("\n\n#endif /* _LUNAR_EXT_LAYOUT_H */\n");
    text
}

/// The Rust module of the extension layout in the runtime provider's crate.
pub fn rust(marker: &str, layout: &RuntimeRequest) -> String {
    let hash = &layout.hash;
    let modinfo = format!("lunar_ext={hash}");
    let mut text = format!(
        "// SPDX-License-Identifier: GPL-2.0\n// {marker}\n\n//! Extension area layout of this build.\n\n"
    );
    text.push_str(&format!(
        "pub const HASH: &str = \"{hash}\";\npub const MODINFO: [u8; {}] = *b\"{modinfo}\\0\";\n",
        modinfo.len() + 1
    ));
    for kind in Kind::ALL {
        let total = total(layout, kind);
        let upper = kind.upper();
        text.push_str(&format!(
            "pub const {upper}_SIZE: usize = {};\npub const {upper}_ALIGN: usize = {};\n",
            total.size, total.align
        ));
    }
    for feature in &layout.features {
        text.push_str(&format!(
            "\npub mod {} {{\n    use crate::ext::Slot;\n\n",
            feature.c_name
        ));
        for kind in Kind::ALL {
            let value = match slot(feature, kind) {
                Some(slot) => format!(
                    "Some(Slot::new({}, {}, {}))",
                    slot.off, slot.size, slot.align
                ),
                None => "None".to_string(),
            };
            text.push_str(&format!(
                "    pub const {}: Option<Slot> = {value};\n",
                kind.upper()
            ));
        }
        text.push_str(&format!(
            "    pub const TASK_OWNED: bool = {};\n}}\n",
            feature.task.is_some_and(|area| area.owned)
        ));
    }
    text.push_str(
        "\n#[doc(hidden)]\n#[macro_export]\nmacro_rules! __lunar_ext_self {\n    ($cb:ident $(, $args:tt)*) => {\n",
    );
    for feature in &layout.features {
        text.push_str(&format!(
            "        #[cfg(lunar_feature = \"{0}\")]\n        $crate::$cb!({0} $(, $args)*);\n",
            feature.c_name
        ));
    }
    let any = layout
        .features
        .iter()
        .map(|f| format!("lunar_feature = \"{}\"", f.c_name))
        .collect::<Vec<_>>()
        .join(", ");
    text.push_str(&format!(
        "        #[cfg(not(any({any})))]\n        ::core::compile_error!(\"this feature declares no [ext] in its manifest.toml\");\n    }};\n}}\n"
    ));
    text
}

/// The C name of a feature's callback.
fn function(name: &str, kind: Kind, callback: Callback) -> String {
    format!("lunar_ext_{name}_{}_{}", kind.key(), callback.key())
}

/// The prototype parameters of a callback, and the arguments it is called
/// with, which are also the dispatch macro's parameters.
fn signature(kind: Kind, callback: Callback) -> (&'static str, &'static str) {
    match (kind, callback) {
        (Kind::Task, Callback::Fork) => (
            "struct task_struct *child, struct task_struct *parent, u64 clone_flags",
            "child, parent, flags",
        ),
        (Kind::Task, _) => ("struct task_struct *task", "task"),
        (Kind::Signal, Callback::Fork) => (
            "struct signal_struct *sig, struct signal_struct *parent, u64 clone_flags",
            "sig, parent, flags",
        ),
        (Kind::Signal, _) => ("struct signal_struct *sig", "sig"),
        (Kind::Rq, _) => unreachable!("rq areas have no callbacks"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate_protocol::ExtTotals;

    const MARKER: &str = "@generated by lunar. Do not edit; run \"lunar build\" to regenerate.";

    fn area(off: u64, size: u64, callbacks: &[Callback]) -> ExtArea {
        ExtArea {
            off,
            size,
            align: 8,
            fork: callbacks.contains(&Callback::Fork),
            exec: callbacks.contains(&Callback::Exec),
            free: callbacks.contains(&Callback::Free),
            owned: false,
        }
    }

    fn feature(id: &str, mode: GenerateMode, modules: &[&str]) -> ExtFeature {
        let c_name = id.replace(['/', '-', '.'], "_");
        ExtFeature {
            id: id.to_string(),
            enable: Some(c_name.to_ascii_uppercase()),
            c_name,
            mode,
            modules: modules.iter().map(ToString::to_string).collect(),
            ..ExtFeature::default()
        }
    }

    fn total(size: u64) -> ExtTotal {
        ExtTotal { size, align: 8 }
    }

    /// The example of the format, as lunar places it: a builtin feature with all three areas
    /// and a module feature with a task area.
    fn example() -> RuntimeRequest {
        RuntimeRequest {
            hash: "a0567548012e06ae".to_string(),
            totals: ExtTotals {
                task: total(24),
                signal: total(8),
                rq: total(8),
            },
            features: vec![
                ExtFeature {
                    task: Some(area(0, 16, &[Callback::Fork, Callback::Free])),
                    signal: Some(area(0, 8, &[Callback::Exec])),
                    rq: Some(area(0, 8, &[])),
                    ..feature("tests/core/ext_builtin", GenerateMode::Builtin, &[])
                },
                ExtFeature {
                    task: Some(area(16, 8, &[])),
                    ..feature(
                        "tests/core/ext_module",
                        GenerateMode::Module,
                        &["lunar_ext_module"],
                    )
                },
            ],
            provider_builtin: true,
        }
    }

    const EXAMPLE_HEADER: &str = r#"/* SPDX-License-Identifier: GPL-2.0 */
/* @generated by lunar. Do not edit; run "lunar build" to regenerate. */
#ifndef _LUNAR_EXT_LAYOUT_H
#define _LUNAR_EXT_LAYOUT_H

#define LUNAR_EXT_HASH "@HASH@"

#define LUNAR_EXT_TASK_SIZE 24
#define LUNAR_EXT_TASK_ALIGN 8
#define LUNAR_EXT_SIGNAL_SIZE 8
#define LUNAR_EXT_SIGNAL_ALIGN 8
#define LUNAR_EXT_RQ_SIZE 8
#define LUNAR_EXT_RQ_ALIGN 8

#define LUNAR_EXT_TASK_OFF_tests_core_ext_builtin 0
#define LUNAR_EXT_TASK_SIZE_tests_core_ext_builtin 16
#define LUNAR_EXT_TASK_ALIGN_tests_core_ext_builtin 8
#define LUNAR_EXT_SIGNAL_OFF_tests_core_ext_builtin 0
#define LUNAR_EXT_SIGNAL_SIZE_tests_core_ext_builtin 8
#define LUNAR_EXT_SIGNAL_ALIGN_tests_core_ext_builtin 8
#define LUNAR_EXT_RQ_OFF_tests_core_ext_builtin 0
#define LUNAR_EXT_RQ_SIZE_tests_core_ext_builtin 8
#define LUNAR_EXT_RQ_ALIGN_tests_core_ext_builtin 8
#define LUNAR_EXT_TASK_OFF_tests_core_ext_module 16
#define LUNAR_EXT_TASK_SIZE_tests_core_ext_module 8
#define LUNAR_EXT_TASK_ALIGN_tests_core_ext_module 8

struct task_struct;
struct signal_struct;

void lunar_ext_tests_core_ext_builtin_task_fork(struct task_struct *child, struct task_struct *parent, u64 clone_flags);
void lunar_ext_tests_core_ext_builtin_task_free(struct task_struct *task);
void lunar_ext_tests_core_ext_builtin_signal_exec(struct signal_struct *sig);

#define LUNAR_EXT_TASK_FORK_CALLS(child, parent, flags) do { if (IS_ENABLED(CONFIG_TESTS_CORE_EXT_BUILTIN)) lunar_ext_tests_core_ext_builtin_task_fork(child, parent, flags); } while (0)
#define LUNAR_EXT_TASK_EXEC_CALLS(task) do { } while (0)
#define LUNAR_EXT_TASK_FREE_CALLS(task) do { if (IS_ENABLED(CONFIG_TESTS_CORE_EXT_BUILTIN)) lunar_ext_tests_core_ext_builtin_task_free(task); } while (0)
#define LUNAR_EXT_SIGNAL_FORK_CALLS(sig, parent, flags) do { } while (0)
#define LUNAR_EXT_SIGNAL_EXEC_CALLS(sig) do { if (IS_ENABLED(CONFIG_TESTS_CORE_EXT_BUILTIN)) lunar_ext_tests_core_ext_builtin_signal_exec(sig); } while (0)
#define LUNAR_EXT_SIGNAL_FREE_CALLS(sig) do { } while (0)

/* X(module name, task off, task size, signal off, signal size, rq off, rq size, owned) */
#define LUNAR_EXT_MODULES(X) \
	X("lunar_ext_module", 16, 8, 0, 0, 0, 0, 0)

#endif /* _LUNAR_EXT_LAYOUT_H */
"#;

    const EXAMPLE_RUST: &str = r#"// SPDX-License-Identifier: GPL-2.0
// @generated by lunar. Do not edit; run "lunar build" to regenerate.

//! Extension area layout of this build.

pub const HASH: &str = "@HASH@";
pub const MODINFO: [u8; 27] = *b"lunar_ext=@HASH@\0";
pub const TASK_SIZE: usize = 24;
pub const TASK_ALIGN: usize = 8;
pub const SIGNAL_SIZE: usize = 8;
pub const SIGNAL_ALIGN: usize = 8;
pub const RQ_SIZE: usize = 8;
pub const RQ_ALIGN: usize = 8;

pub mod tests_core_ext_builtin {
    use crate::ext::Slot;

    pub const TASK: Option<Slot> = Some(Slot::new(0, 16, 8));
    pub const SIGNAL: Option<Slot> = Some(Slot::new(0, 8, 8));
    pub const RQ: Option<Slot> = Some(Slot::new(0, 8, 8));
    pub const TASK_OWNED: bool = false;
}

pub mod tests_core_ext_module {
    use crate::ext::Slot;

    pub const TASK: Option<Slot> = Some(Slot::new(16, 8, 8));
    pub const SIGNAL: Option<Slot> = None;
    pub const RQ: Option<Slot> = None;
    pub const TASK_OWNED: bool = false;
}

#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_ext_self {
    ($cb:ident $(, $args:tt)*) => {
        #[cfg(lunar_feature = "tests_core_ext_builtin")]
        $crate::$cb!(tests_core_ext_builtin $(, $args)*);
        #[cfg(lunar_feature = "tests_core_ext_module")]
        $crate::$cb!(tests_core_ext_module $(, $args)*);
        #[cfg(not(any(lunar_feature = "tests_core_ext_builtin", lunar_feature = "tests_core_ext_module")))]
        ::core::compile_error!("this feature declares no [ext] in its manifest.toml");
    };
}
"#;

    const EMPTY_HEADER: &str = r#"/* SPDX-License-Identifier: GPL-2.0 */
/* @generated by lunar. Do not edit; run "lunar build" to regenerate. */
#ifndef _LUNAR_EXT_LAYOUT_H
#define _LUNAR_EXT_LAYOUT_H

#define LUNAR_EXT_HASH "e3b0c44298fc1c14"

#define LUNAR_EXT_TASK_SIZE 0
#define LUNAR_EXT_TASK_ALIGN 8
#define LUNAR_EXT_SIGNAL_SIZE 0
#define LUNAR_EXT_SIGNAL_ALIGN 8
#define LUNAR_EXT_RQ_SIZE 0
#define LUNAR_EXT_RQ_ALIGN 8

struct task_struct;
struct signal_struct;

#define LUNAR_EXT_TASK_FORK_CALLS(child, parent, flags) do { } while (0)
#define LUNAR_EXT_TASK_EXEC_CALLS(task) do { } while (0)
#define LUNAR_EXT_TASK_FREE_CALLS(task) do { } while (0)
#define LUNAR_EXT_SIGNAL_FORK_CALLS(sig, parent, flags) do { } while (0)
#define LUNAR_EXT_SIGNAL_EXEC_CALLS(sig) do { } while (0)
#define LUNAR_EXT_SIGNAL_FREE_CALLS(sig) do { } while (0)

/* X(module name, task off, task size, signal off, signal size, rq off, rq size, owned) */
#define LUNAR_EXT_MODULES(X)

#endif /* _LUNAR_EXT_LAYOUT_H */
"#;

    const EMPTY_RUST: &str = r#"// SPDX-License-Identifier: GPL-2.0
// @generated by lunar. Do not edit; run "lunar build" to regenerate.

//! Extension area layout of this build.

pub const HASH: &str = "e3b0c44298fc1c14";
pub const MODINFO: [u8; 27] = *b"lunar_ext=e3b0c44298fc1c14\0";
pub const TASK_SIZE: usize = 0;
pub const TASK_ALIGN: usize = 8;
pub const SIGNAL_SIZE: usize = 0;
pub const SIGNAL_ALIGN: usize = 8;
pub const RQ_SIZE: usize = 0;
pub const RQ_ALIGN: usize = 8;

#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_ext_self {
    ($cb:ident $(, $args:tt)*) => {
        #[cfg(not(any()))]
        ::core::compile_error!("this feature declares no [ext] in its manifest.toml");
    };
}
"#;

    #[test]
    fn example_files_match_the_format() {
        let layout = example();
        assert_eq!(
            header(MARKER, &layout),
            EXAMPLE_HEADER.replace("@HASH@", &layout.hash)
        );
        assert_eq!(
            rust(MARKER, &layout),
            EXAMPLE_RUST.replace("@HASH@", &layout.hash)
        );
    }

    #[test]
    fn empty_layout_still_has_both_files() {
        let layout = RuntimeRequest {
            hash: "e3b0c44298fc1c14".to_string(),
            totals: ExtTotals {
                task: total(0),
                signal: total(0),
                rq: total(0),
            },
            features: Vec::new(),
            provider_builtin: true,
        };
        assert_eq!(header(MARKER, &layout), EMPTY_HEADER);
        assert_eq!(rust(MARKER, &layout), EMPTY_RUST);
    }

    #[test]
    fn an_owned_task_value_is_recorded() {
        let mut task = area(0, 8, &[]);
        task.owned = true;
        let layout = RuntimeRequest {
            hash: "0000000000000000".to_string(),
            totals: ExtTotals {
                task: total(8),
                signal: total(0),
                rq: total(0),
            },
            features: vec![ExtFeature {
                task: Some(task),
                ..feature("m", GenerateMode::Module, &["m_one"])
            }],
            provider_builtin: false,
        };
        assert!(header(MARKER, &layout).contains("X(\"m_one\", 0, 8, 0, 0, 0, 0, 1)"));
        assert!(rust(MARKER, &layout).contains("    pub const TASK_OWNED: bool = true;\n"));
    }
}
