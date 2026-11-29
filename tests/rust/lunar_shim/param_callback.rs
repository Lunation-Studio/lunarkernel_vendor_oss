// SPDX-License-Identifier: GPL-2.0

//! Identical callback behavior for the native and legacy parameter comparison modules.

use core::sync::atomic::{
    AtomicU32,
    Ordering, //
};
use kernel::{
    prelude::*,
    str::CStr, //
};
use lunar::{
    module_param::ParamCb,
    sysfs::SysfsBuf, //
};

static VALUE: AtomicU32 = AtomicU32::new(7);

pub(crate) struct Callback;

impl ParamCb for Callback {
    fn set(value: &CStr) -> Result {
        VALUE.store(lunar::parse::kstrtouint(value, 0)?, Ordering::Relaxed);
        Ok(())
    }

    fn get(buf: &mut SysfsBuf<'_>) -> Result<usize> {
        buf.write_fmt(format_args!("{}\n", VALUE.load(Ordering::Relaxed)))
    }
}
