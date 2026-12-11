// SPDX-License-Identifier: GPL-2.0-only

//! Own the class registration, locked UFS host, and powered SCSI LUN handles.

#![allow(unsafe_code)]

use core::marker::PhantomData;

use core::ptr::NonNull;

use lunar::error::to_result;

use lunar::prelude::*;

use generated::{
    mi_memory_ddr,
    mi_memory_errors,
    mi_memory_hba_get,
    mi_memory_hba_put,
    mi_memory_hba_stats,
    mi_memory_lun_get,
    mi_memory_lun_info,
    mi_memory_lun_put,
    mi_memory_query,
    mi_memory_read_param,
    mi_memory_register,
    mi_memory_scsi,
    mi_memory_unregister,
    scsi_device,
    ufs_hba, //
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

    use lunar::bindings::*;

    pub(super) type mi_memory_hba_stats = super::HbaStats;
    pub(super) type ufs_data = super::Errors;

    #[repr(C)]
    pub(super) struct scsi_device {
        _opaque: [u8; 0],
    }

    #[repr(C)]
    pub(super) struct ufs_hba {
        _opaque: [u8; 0],
    }

    include!("ffi_bindings.rs");
}

pub(crate) const DESC_MAX: usize = 255;

#[repr(C)]
#[derive(Default)]
pub(crate) struct HbaStats {
    pub(crate) state: [u32; 18],
    pub(crate) events: [u32; 13],
    pub(crate) pa: [u32; 8],
    pub(crate) dl: [u32; 8],
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Errors {
    pub(crate) count: u64,
    pub(crate) reason: [[u8; 32]; 10],
}

pub(crate) struct Registration;

impl Registration {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: Module initialization calls this once, before creating an owner.
        to_result(unsafe { mi_memory_register() })?;
        Ok(Self)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: This owner exists only after successful registration.
        unsafe { mi_memory_unregister() };
    }
}

pub(crate) struct Host(NonNull<ufs_hba>);

impl Host {
    pub(crate) fn get() -> Result<Self> {
        // SAFETY: The shim returns null or a host reference with its device locked.
        let ptr = unsafe { mi_memory_hba_get() };
        NonNull::new(ptr).map(Self).ok_or(ENODEV)
    }

    pub(crate) fn query(&self, id: u8, index: u8, data: &mut [u8; DESC_MAX]) -> Result<usize> {
        let mut len = DESC_MAX as i32;
        // SAFETY: The host is locked and data has the requested capacity for this call.
        command_result(unsafe {
            mi_memory_query(self.0.as_ptr(), id, index, data.as_mut_ptr(), &mut len)
        })?;
        usize::try_from(len).map_err(|_| EIO)
    }

    pub(crate) fn read_param(&self, id: u8, offset: u8, data: &mut [u8]) -> Result {
        let len = u8::try_from(data.len()).map_err(|_| EINVAL)?;
        // SAFETY: The host is locked and data is exclusively borrowed for len bytes.
        command_result(unsafe {
            mi_memory_read_param(self.0.as_ptr(), id, 0, offset, data.as_mut_ptr(), len)
        })
    }

    pub(crate) fn stats(&self) -> HbaStats {
        let mut stats = HbaStats::default();
        // SAFETY: The host is locked and stats has the native snapshot layout.
        unsafe { mi_memory_hba_stats(self.0.as_ptr(), &mut stats) };
        stats
    }

    pub(crate) fn lun(&self) -> Result<Lun<'_>> {
        // SAFETY: The locked host can look up and power a referenced LUN.
        let ptr = unsafe { mi_memory_lun_get(self.0.as_ptr()) };
        NonNull::new(ptr)
            .map(|ptr| Lun(ptr, PhantomData))
            .ok_or(ENODEV)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // SAFETY: This owner releases the acquired host reference and device lock once.
        unsafe { mi_memory_hba_put(self.0.as_ptr()) };
    }
}

pub(crate) struct Lun<'a>(NonNull<scsi_device>, PhantomData<&'a Host>);

impl Lun<'_> {
    pub(crate) fn info(&self) -> ([u8; 8], u16, u32) {
        let mut vendor = [0; 8];
        let mut spec = 0;
        let mut version = 0;
        // SAFETY: The powered LUN is live and the outputs match the native sizes.
        unsafe {
            mi_memory_lun_info(
                self.0.as_ptr(),
                vendor.as_mut_ptr(),
                &mut spec,
                &mut version,
            )
        };
        (vendor, spec, version)
    }

    pub(crate) fn execute(&self, cdb: &[u8; 16], data: &mut [u8], write: bool) -> Result {
        // SAFETY: The LUN is powered and the CDB and data slice live through execution.
        command_result(unsafe {
            mi_memory_scsi(
                self.0.as_ptr(),
                cdb.as_ptr(),
                data.as_mut_ptr(),
                data.len(),
                write,
            )
        })
    }
}

impl Drop for Lun<'_> {
    fn drop(&mut self) {
        // SAFETY: The host outlives this owner, which balances its LUN and PM references.
        unsafe { mi_memory_lun_put(self.0.as_ptr()) };
    }
}

pub(crate) fn ddr() -> [u32; 3] {
    let mut fields = [0; 3];
    // SAFETY: The synchronous lookup can write three initialized words.
    unsafe { mi_memory_ddr(fields.as_mut_ptr()) };
    fields
}

pub(crate) fn errors() -> Errors {
    let mut errors = Errors::default();
    // SAFETY: The repr(C) snapshot has the C layout and lives through the call.
    unsafe { mi_memory_errors(&mut errors) };
    errors
}

fn command_result(status: i32) -> Result {
    if status > 0 {
        Err(EIO)
    } else {
        to_result(status)
    }
}

#[no_mangle]
extern "C" fn mi_memory_show(attr: u32, buf: *mut u8, len: usize) -> isize {
    // SAFETY: The sysfs show shim lends an exclusive writable page for this call.
    let output = unsafe { core::slice::from_raw_parts_mut(buf, len) };
    match super::show(attr, output) {
        Ok(written) => written as isize,
        Err(err) => err.to_errno() as isize,
    }
}
