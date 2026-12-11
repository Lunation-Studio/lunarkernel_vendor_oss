// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

use lunar::{
    ffi::c_void,
    prelude::*, //
};

use generated::{
    lunar_blkio_keys,
    lunar_blkio_keys_add,
    lunar_blkio_keys_put, //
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

    use lunar::bindings::s32;

    include!("ffi_bindings.rs");
}

/// The keyring and test keys added by the C half; dropping it revokes them.
pub(super) struct Keys {
    ring: *mut c_void,
    /// The v2 (identifier) fscrypt-provisioning key.
    pub(super) v2: i32,
    /// The v1 (descriptor) fscrypt-provisioning key.
    pub(super) v1: i32,
    /// A "user" key with the bytes of the v2 key.
    pub(super) user: i32,
}

impl Keys {
    pub(super) fn add() -> Result<Self> {
        let mut keys = lunar_blkio_keys {
            v2: 0,
            v1: 0,
            user: 0,
        };
        // SAFETY: an FFI call that fills `keys` and returns a handle or an ERR_PTR.
        let ring = lunar::error::from_err_ptr(unsafe { lunar_blkio_keys_add(&mut keys) })?;
        Ok(Keys {
            ring,
            v2: keys.v2,
            v1: keys.v1,
            user: keys.user,
        })
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // SAFETY: `self.ring` came from `lunar_blkio_keys_add` and is put only here.
        unsafe { lunar_blkio_keys_put(self.ring) };
    }
}
