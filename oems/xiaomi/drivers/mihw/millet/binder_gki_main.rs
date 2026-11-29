// SPDX-License-Identifier: GPL-2.0
//! Five Binder hooks, consistent OEM callbacks, UID busy query, native reset.
#![deny(unsafe_code)]

#[path = "ffi/binder.rs"]
mod boundary;
mod ffi;

use lunar::prelude::*;

lunar::module! {
    type: BinderGki,
    name: "binder_gki",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi Binder vendor hooks, OEM events and busy queries, in Rust",
    license: "GPL",
}

struct BinderGki {
    _hooks: boundary::Registrations,
}

impl kernel::Module for BinderGki {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter init_binder_gki func!\n");
        Ok(Self {
            _hooks: boundary::Registrations::new()?,
        })
    }
}
