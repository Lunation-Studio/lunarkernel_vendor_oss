// SPDX-License-Identifier: GPL-2.0-only

//! Resident CPU sysfs dispatch and kernel numeric parsers.
#![allow(unsafe_code)]

use super::{
    b,
    CLUSTERS,
    CLUSTER_CPUS, //
};
use crate::core_ctl::{
    sysfs,
    Mask, //
};
use core::{
    ffi::CStr,
    ptr,
    sync::atomic::{
        AtomicU64,
        Ordering::Relaxed, //
    }, //
};
use lunar::{
    prelude::*,
    sysfs::{
        cpu::{
            AttributeList,
            Directory,
            Group,
            Groups,
            Kind, //
        },
        SysfsBuf, //
    }, //
};

#[no_mangle]
static temp_bitmap: AtomicU64 = AtomicU64::new(0);

static DIRECTORIES: [Directory; CLUSTERS] = [const { Directory::new() }; CLUSTERS];
static ATTR_LIST: AttributeList<{ sysfs::ATTR_COUNT + 1 }> = AttributeList::new(&sysfs::ATTRIBUTES);
static GROUP: Group = Group::new(&ATTR_LIST);
static GROUPS: Groups = Groups::new(&GROUP);

static OPS: b::sysfs_ops = b::sysfs_ops {
    show: Some(walt_core_ctl_show),
    store: Some(walt_core_ctl_store),
};

static KIND: Kind = Kind::new(&GROUPS, &OPS);

pub(crate) fn attach(cpu: u32, index: usize) -> Result {
    let directory = DIRECTORIES.get(index).ok_or(EINVAL)?;
    // SAFETY: The permanent CPU device is still registered during WALT init. CPU hotplug
    // does not unregister these devices. Each slot is initialized once. WALT is resident
    // through kobject release, including a delayed release after a failed add.
    unsafe {
        let device = ptr::NonNull::new(b::get_cpu_device(cpu)).ok_or(ENODEV)?;
        directory.add(
            ptr::addr_of_mut!((*device.as_ptr()).kobj),
            &KIND,
            c"core_ctl",
        )
    }
}

fn lookup(kobj: *mut b::kobject, attr: *mut b::attribute) -> Result<(usize, usize)> {
    let index = DIRECTORIES
        .iter()
        .position(|entry| ptr::eq(entry.as_ptr(), kobj))
        .ok_or(EIO)?;
    let attribute = sysfs::ATTRIBUTES
        .iter()
        .position(|entry| ptr::eq(entry.as_ptr(), attr))
        .ok_or(EIO)?;
    Ok((index, attribute))
}

#[no_mangle]
unsafe extern "C" fn walt_core_ctl_show(
    kobj: *mut b::kobject,
    attr: *mut b::attribute,
    output: *mut lunar::ffi::c_char,
) -> isize {
    let result = lookup(kobj, attr).and_then(|(index, attribute)| {
        // SAFETY: Kernfs supplies an exclusive page for its sysfs show callback.
        sysfs::show(index, attribute, &mut unsafe { SysfsBuf::from_raw(output) })
    });
    result.map_or_else(|error| error.to_errno() as isize, |count| count as isize)
}

#[no_mangle]
unsafe extern "C" fn walt_core_ctl_store(
    kobj: *mut b::kobject,
    attr: *mut b::attribute,
    input: *const lunar::ffi::c_char,
    count: usize,
) -> isize {
    let result = lookup(kobj, attr).and_then(|(index, attribute)| {
        // SAFETY: Kernfs gives the store callback count bytes followed by a NUL, valid for
        // the duration of this call. The C parsers stop at its first NUL.
        sysfs::store(index, attribute, unsafe { CStr::from_ptr(input.cast()) })
    });
    result.map_or_else(|error| error.to_errno() as isize, |()| count as isize)
}

pub(crate) fn parse_value(input: &CStr) -> Result<u32> {
    let mut value = 0;
    // SAFETY: The format takes one writable unsigned int and input is NUL-terminated.
    let ret = unsafe {
        b::sscanf(
            input.as_ptr().cast(),
            c"%u\n".as_ptr().cast(),
            &mut value as *mut u32,
        )
    };
    if ret == 1 {
        Ok(value)
    } else {
        Err(EINVAL)
    }
}

pub(crate) fn parse_list(input: &CStr, values: &mut [u32; CLUSTER_CPUS]) -> i32 {
    let [first, second, third, fourth, fifth, sixth] = values;
    // SAFETY: The six outputs are distinct unsigned ints and input is NUL-terminated.
    unsafe {
        b::sscanf(
            input.as_ptr().cast(),
            c"%u %u %u %u %u %u\n".as_ptr().cast(),
            first as *mut u32,
            second as *mut u32,
            third as *mut u32,
            fourth as *mut u32,
            fifth as *mut u32,
            sixth as *mut u32,
        )
    }
}

pub(crate) fn parse_mask(input: &CStr) -> Result {
    let mut value = 0;
    // SAFETY: On ARM64 unsigned long and unsigned long long have the same width;
    // kstrtoul calls this parser. The output is exclusive and input is NUL-terminated.
    kernel::error::to_result(unsafe { b::kstrtoull(input.as_ptr().cast(), 0, &mut value) })?;
    temp_bitmap.store(value, Relaxed);
    Ok(())
}

pub(crate) fn mask_scratch() -> Mask {
    Mask(temp_bitmap.load(Relaxed))
}
