// SPDX-License-Identifier: GPL-2.0
//! r73-only private workqueue flags and arm64 kprobe argument registers.
#![allow(unsafe_code)]

use kernel::c_str;

use kernel::prelude::*;

use lunar::{
    bindings,
    workqueue::Workqueue, //
};

#[repr(C)]
struct WorkqueuePrefix {
    pwqs: bindings::list_head,
    list: bindings::list_head,
    mutex: bindings::mutex,
    work_color: i32,
    flush_color: i32,
    nr_pwqs_to_flush: bindings::atomic_t,
    first_flusher: *mut lunar::ffi::c_void,
    flusher_queue: bindings::list_head,
    flusher_overflow: bindings::list_head,
    maydays: bindings::list_head,
    rescuer: *mut lunar::ffi::c_void,
    nr_drainers: i32,
    max_active: i32,
    min_active: i32,
    saved_max_active: i32,
    saved_min_active: i32,
    unbound_attrs: *mut bindings::workqueue_attrs,
    dfl_pwq: *mut lunar::ffi::c_void,
    #[cfg(CONFIG_SYSFS)]
    wq_dev: *mut lunar::ffi::c_void,
    #[cfg(CONFIG_LOCKDEP)]
    lock_name: *mut u8,
    #[cfg(CONFIG_LOCKDEP)]
    key: bindings::lock_class_key,
    #[cfg(CONFIG_LOCKDEP)]
    map: bindings::lockdep_map,
    #[cfg(CONFIG_LOCKDEP)]
    map_ptr: *mut bindings::lockdep_map,
    name: [u8; 24],
    rcu: bindings::callback_head,
}

const FLAGS_OFFSET: usize = (core::mem::size_of::<WorkqueuePrefix>() + 63) & !63;

// r73 GKI's default SYSFS, non-LOCKDEP layout is independently checked by mihw_harness.
#[cfg(all(CONFIG_SYSFS, not(CONFIG_LOCKDEP)))]
const _: () = assert!(FLAGS_OFFSET == 256);

/// Samples the private workqueue flags word.
pub(super) fn flags(queue: &Workqueue) -> u32 {
    // SAFETY: r73's private layout has flags after this exact prefix, aligned to its 64-byte
    // SMP cache line. The hook retains the workqueue during allocation; this is a shared load.
    unsafe { bindings::shim_read_uint(queue.as_ptr().cast::<u8>().add(FLAGS_OFFSET).cast()) }
}

/// Owns the workqueue allocation kprobe.
pub(super) struct AllocProbe {
    probe: KBox<bindings::kprobe>,
}

// SAFETY: moving ownership never moves the boxed registered probe; core kprobe locks serialize it.
unsafe impl Send for AllocProbe {}

// SAFETY: no mutation is exposed; unregister drains callbacks before the allocation is freed.
unsafe impl Sync for AllocProbe {}

impl AllocProbe {
    /// Constructs the alloc probe adapter.
    pub(super) fn new() -> Result<Self> {
        let mut probe = KBox::new(
            // SAFETY: An unregistered `kprobe` contains only zero-valid integer, pointer, list
            // and architecture bookkeeping fields, including nullable callback pointers. Its
            // required symbol and handler are set below before registration initializes it.
            unsafe { core::mem::zeroed::<bindings::kprobe>() },
            GFP_KERNEL,
        )?;
        probe.symbol_name = c_str!("alloc_workqueue").as_char_ptr();
        probe.pre_handler = Some(pre);
        // SAFETY: the box's address remains fixed until matching unregister in Drop.
        kernel::error::to_result(unsafe { bindings::register_kprobe(&mut *probe) })?;
        Ok(Self { probe })
    }
}

impl Drop for AllocProbe {
    fn drop(&mut self) {
        // SAFETY: registration succeeded; unregister synchronizes before releasing the box.
        unsafe { bindings::unregister_kprobe(&mut *self.probe) };
    }
}

unsafe extern "C" fn pre(_: *mut bindings::kprobe, regs: *mut bindings::pt_regs) -> i32 {
    // SAFETY: kprobes passes the current arm64 register frame. alloc_workqueue's first
    // argument is a live terminated kernel string (or NULL), second is the full flags register.
    // No register-frame reference or format-string borrow escapes this synchronous callback.
    unsafe {
        let registers = core::ptr::addr_of_mut!((*regs).__bindgen_anon_1.user_regs.regs);
        let format = (*registers)[0] as *const lunar::ffi::c_char;
        if !format.is_null() {
            let name = kernel::str::CStr::from_char_ptr(format);
            (*registers)[1] = super::probe_flags(name.as_bytes(), (*registers)[1]);
        }
    }
    0
}
