// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

#[allow(
    unused_imports,
    reason = "the two fixture objects use different functions"
)]
pub(crate) use generated::{
    lunar_shim_add,
    lunar_shim_anon_get,
    lunar_shim_anon_put,
    lunar_shim_apply,
    lunar_shim_memcg_get,
    lunar_shim_memcg_put,
    lunar_shim_read_int,
    lunar_shim_value, //
};

mod generated {
    #![allow(
        dead_code,
        improper_ctypes,
        non_camel_case_types,
        non_upper_case_globals,
        unreachable_pub,
        unused_imports,
        reason = "the bindings mirror the C declarations and vary with the kernel configuration"
    )]

    use lunar::bindings::{
        folio,
        mem_cgroup, //
    };

    include!("ffi_bindings.rs");
}
