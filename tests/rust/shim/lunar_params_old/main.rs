// SPDX-License-Identifier: GPL-2.0

//! C macro reference for the native parameter sample.

use lunar::prelude::*;

lunar::module! {
    type: Parameters,
    name: "lunar_params_old",
    description: "Legacy module parameter comparison",
}

struct Parameters;

impl lunar::Module for Parameters {
    fn init(_: &'static ThisModule) -> Result<Self> {
        Ok(Self)
    }
}
