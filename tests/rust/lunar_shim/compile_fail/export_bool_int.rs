// SPDX-License-Identifier: GPL-2.0

lunar::export_var! {
    /// Intentionally mismatched C storage type.
    pub BAD: i32 = shim_bad_public as shim_bad_storage;
}
