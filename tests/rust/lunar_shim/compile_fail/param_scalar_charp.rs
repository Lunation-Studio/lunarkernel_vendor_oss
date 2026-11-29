// SPDX-License-Identifier: GPL-2.0

lunar::module_param! {
    /// Intentionally mismatched C storage type.
    pub static BAD: charp = shim_bad_storage;
}
