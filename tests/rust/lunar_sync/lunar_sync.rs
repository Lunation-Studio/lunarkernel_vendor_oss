// SPDX-License-Identifier: GPL-2.0

//! Smallest module on the `lunar` crate.
//!
//! At load time it takes and drops an RCU read guard, completes a [`Completion`] and waits for
//! it (which returns at once), then prints one line that the tests look for:
//! `lunar_sync: rcu ok, completion ok`.

use lunar::prelude::*;
use lunar::sync::{
    rcu,
    Completion, //
};

lunar::module! {
    type: LunarSync,
    name: "lunar_sync",
    authors: ["LunarKernel Developers"],
    description: "Smallest Rust module on the lunar crate",
    license: "GPL",
}

struct LunarSync {
    _done: Pin<KBox<Completion>>,
}

impl kernel::Module for LunarSync {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        {
            let _guard = rcu::read_lock();
        }

        let done = KBox::pin_init(Completion::new(), GFP_KERNEL)?;
        done.complete_all();
        done.wait_for_completion();

        pr_info!("rcu ok, completion ok\n");
        Ok(LunarSync { _done: done })
    }
}

impl Drop for LunarSync {
    fn drop(&mut self) {
        pr_info!("unloaded\n");
    }
}
