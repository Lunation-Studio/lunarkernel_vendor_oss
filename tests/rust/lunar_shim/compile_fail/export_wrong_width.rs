// SPDX-License-Identifier: GPL-2.0

lunar::export_var! {
    /// Intentionally mismatched C storage type.
    pub BAD: usize = shim_bad_public as shim_bad_storage;
}
