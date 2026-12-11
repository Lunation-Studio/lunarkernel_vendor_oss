// SPDX-License-Identifier: GPL-2.0
//! The C callback types that the native export prototypes name.

use lunar::ffi::{
    c_int,
    c_void, //
};

/// C `PERF_ACTUATOR_FUNC`: a nullable ioctl handler of the performance registry.
#[expect(
    non_camel_case_types,
    reason = "the C typedef name of the export prototypes"
)]
pub(crate) type PERF_ACTUATOR_FUNC = Option<unsafe extern "C" fn(*mut c_void) -> c_int>;

/// C `XR_FBT_FUNC`: a nullable ioctl handler of the FBT registry.
#[expect(
    non_camel_case_types,
    reason = "the C typedef name of the export prototypes"
)]
pub(crate) type XR_FBT_FUNC = Option<unsafe extern "C" fn(*mut c_void) -> c_int>;
