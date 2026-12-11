// SPDX-License-Identifier: GPL-2.0
//! Five Binder hooks, consistent OEM callbacks, UID busy query, native reset.
#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;

mod binder;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: BinderGki,
    name: "binder_gki",
    description: "Xiaomi Binder vendor hooks, OEM events and busy queries, in Rust",
}

struct BinderGki {
    _hooks: binder::Registrations,
}

impl lunar::Module for BinderGki {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter init_binder_gki func!\n");
        Ok(Self {
            _hooks: binder::Registrations::new()?,
        })
    }
}
