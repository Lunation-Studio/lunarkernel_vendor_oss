// SPDX-License-Identifier: GPL-2.0

//! The input of the source readers for one unit: the copied files of a feature, its Rust roots
//! and the type names that its `[rust.bindgen]` generates.

use std::collections::BTreeMap;

use crate::error::Result;
use crate::facts::Parsed;

/// One copied file of a unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The path relative to the feature directory.
    pub path: String,
    /// The text, read lossily.
    pub text: String,
}

/// A Rust root of a unit: a `.rs` source of one of its objects, each once, in object order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// The path relative to the feature directory.
    pub path: String,
    /// Whether the root is the Rust leaf of an object with `glue = true`.
    pub glue: bool,
}

/// What the readers of one unit read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unit {
    /// The copied files, in the unit's file order.
    pub files: Vec<Source>,
    /// The Rust roots, in object order.
    pub roots: Vec<Root>,
    /// The struct tags that `[rust.bindgen]` generates: the kernel types and the types of the
    /// feature's own headers.
    pub bindgen: Vec<String>,
}

impl Unit {
    /// The copied Rust files, in file order.
    pub fn rust(&self) -> impl Iterator<Item = &Source> {
        self.files
            .iter()
            .filter(|source| source.path.ends_with(".rs"))
    }

    /// The text of each copied file, by path.
    pub fn texts(&self) -> BTreeMap<&str, &str> {
        self.files
            .iter()
            .map(|source| (source.path.as_str(), source.text.as_str()))
            .collect()
    }
}

/// The files outside `patches/` whose path ends with `.rs`, in unit order.
pub fn rust_sources(sources: &[Source]) -> impl Iterator<Item = &Source> {
    sources
        .iter()
        .filter(|source| source.path.ends_with(".rs") && !source.path.starts_with("patches/"))
}

/// `line`, a line that counts from 1, as the protocol writes lines.
pub fn line_number(line: usize) -> u32 {
    u32::try_from(line).unwrap_or(u32::MAX)
}

/// `result` as a fact of one construct: its value, or its error with the causes (`{:#}`).
pub fn parsed<T>(result: Result<T>) -> Parsed<T> {
    match result {
        Ok(value) => Parsed::Ok { value },
        Err(err) => Parsed::Error {
            message: format!("{err:#}"),
        },
    }
}
