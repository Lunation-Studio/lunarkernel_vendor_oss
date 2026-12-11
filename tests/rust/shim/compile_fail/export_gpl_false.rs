// SPDX-License-Identifier: GPL-2.0

lunar::export_var! {
    /// A flag takes `true` only; leaving it out exports with EXPORT_SYMBOL.
    pub NOT_GPL: i32 {
        symbol: shim_not_gpl,
        gpl: false,
    },
}
