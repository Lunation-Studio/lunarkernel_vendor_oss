// SPDX-License-Identifier: GPL-2.0

//! C macro reference for the native parameter sample.
use lunar::prelude::*;

mod param_callback;

lunar::module! {
    type: Parameters,
    name: "lunar_params_old",
    authors: ["LunarKernel Developers"],
    description: "Legacy module parameter comparison",
    license: "GPL",
}

lunar::module_param_cb! { params_old_callback: param_callback::Callback }

struct Parameters;

impl kernel::Module for Parameters {
    fn init(_: &'static ThisModule) -> Result<Self> {
        Ok(Self)
    }
}
