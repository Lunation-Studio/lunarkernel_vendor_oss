// SPDX-License-Identifier: GPL-2.0

//! The renderers of the `generate` hook: the text of each file that staging generates, from the
//! requests lunar judged. They decide nothing that lunar checks; a request they cannot render
//! is an error of the unit.

pub mod ext;
pub mod glue;
pub mod native;
pub mod trace;
