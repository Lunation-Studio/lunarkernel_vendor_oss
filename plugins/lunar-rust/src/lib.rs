// SPDX-License-Identifier: GPL-2.0

//! The `scan` hook of the lunar crate's source checks. lunar copies the sources of the features
//! that use the lunar crate into its sandbox, and this plugin reports what the checks need to
//! know about them: the unsafe sites, the paths the Rust sources name, the macro style
//! violations and the findings of the source rules, of item order, of `lunar_` prefixes, of
//! file layout and of entry names.
//! lunar keeps every judgment (budgets, allow entries, levels and the codes it computes).
//!
//! The plugin opens only the files that each unit of the context lists, below the input
//! directory, and lists no directory.
//!
//! The `generate` hook renders the files that staging generates (native export wrappers, object
//! glue, trace headers and the extension layout) from the requests lunar judged; it reads no
//! file, and lunar checks and writes what it renders.
//!
//! The `inspect` hook reads copies of the objects that a build compiled for the features in
//! scope, and of the image, and reports their kCFI checks, slot records, by-value aggregates,
//! export records and markers, glue kCFI readings, legacy export list and the findings of the
//! kCFI and signature checks, and checks the objects of the glue; lunar judges the rest.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use serde::{
    Deserialize,
    Serialize, //
};

// `bail!` and `ensure!` of `error` are in scope in the modules declared after it.
#[macro_use]
mod error;

pub mod abi;
mod attr;
mod blank;
mod blocks;
pub mod bridge;
pub mod c_data;
mod declarations;
mod entry_names;
pub mod export_derive;
pub mod exports;
pub mod facade;
pub mod facts;
mod file_layout;
pub mod generate;
pub mod generate_protocol;
pub mod glue;
pub mod hook_sites;
pub mod imports;
pub mod inspect;
pub mod inspect_protocol;
mod kernel_imports;
mod lexer;
mod literal;
mod lunar_prefix;
mod macro_style;
pub mod modinfo;
pub mod params;
pub mod path_attrs;
pub mod protocol;
pub mod render;
mod rust_order;
pub mod scan;
pub mod trace;
pub mod type_roots;
pub mod unit;
mod unsafe_source;

// The hook types of lunar's plugin protocol that the scan and generate contexts name (build
// repository, crates/plugin-api/src/lib.rs), so that `protocol` and `generate_protocol` stay
// verbatim copies.

/// The glue of an object, which the requests of [`generate_protocol`] and the contexts of
/// [`inspect_protocol`] carry.
pub use generate_protocol::ObjectGlue;
/// The Rust runtime as the provider declares it, which the contexts of [`protocol`],
/// [`generate_protocol`] and [`inspect_protocol`] carry.
pub use protocol::ScanRuntime;
/// A fact with its completion and a gate's failure, which the results of [`protocol`] and
/// [`inspect_protocol`] carry.
pub use protocol::{
    Fact,
    Failure,
    FailureKind, //
};

/// A build hook: when during feature resolution lunar runs it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// Before the features are planned: the hook may select features.
    #[default]
    Plan,
    /// After planning: the hook may set options of planned features and
    /// say what the build expects.
    Configure,
    /// After staging, before a kernel build pass: a vendor's plugin writes
    /// the `generated` files of selected builtin features of its vendor
    /// and names the blobs lunar writes for them.
    Embed,
    /// The Rust runtime provider's plugin reports facts and findings about
    /// copies of feature sources ([`protocol`]).
    Scan,
    /// The Rust runtime provider's plugin renders the files that staging
    /// generates from requests lunar judged ([`generate_protocol`]).
    Generate,
    /// The Rust runtime provider's plugin reports facts and findings about
    /// copies of the objects a build compiled ([`inspect_protocol`]).
    Inspect,
}

impl Stage {
    /// The stages of the build hook engine; [`Stage::Scan`],
    /// [`Stage::Generate`] and [`Stage::Inspect`] have their own runners.
    pub const ALL: [Stage; 3] = [Stage::Plan, Stage::Configure, Stage::Embed];

    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Plan => "plan",
            Stage::Configure => "configure",
            Stage::Embed => "embed",
            Stage::Scan => "scan",
            Stage::Generate => "generate",
            Stage::Inspect => "inspect",
        }
    }
}

impl std::fmt::Display for Stage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HookPlugin {
    pub name: String,
    pub version: String,
    /// The plugin directory inside the sandbox.
    pub dir: PathBuf,
    /// The vendor that brings the plugin; `None` for the project's own.
    pub vendor: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HookRun {
    /// The run directory, the only writable directory; removed afterwards.
    pub dir: PathBuf,
}
