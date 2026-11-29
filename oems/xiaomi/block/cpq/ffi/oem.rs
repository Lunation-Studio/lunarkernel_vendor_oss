// SPDX-License-Identifier: GPL-2.0
//! The optional extension hooks of cpq_oem_hooks.h.

#[cfg(CONFIG_LUNAR_XIAOMI_CPQ_OEM_HOOKS)]
use super::layout::{
    cpq_oem_start,
    cpq_oem_stop,
    cpq_oem_task_level, //
};
#[cfg(CONFIG_LUNAR_XIAOMI_CPQ_OEM_HOOKS)]
use crate::LEVELS;
use kernel::prelude::*;

/// A started extension, stopped when dropped.
pub(crate) struct Extension(());

impl Extension {
    pub(crate) fn start() -> Result<Self> {
        #[cfg(CONFIG_LUNAR_XIAOMI_CPQ_OEM_HOOKS)]
        // SAFETY: module init calls this once, before any queue or policy callback.
        kernel::error::to_result(unsafe { cpq_oem_start() })?;
        Ok(Self(()))
    }
}

impl Drop for Extension {
    fn drop(&mut self) {
        #[cfg(CONFIG_LUNAR_XIAOMI_CPQ_OEM_HOOKS)]
        // SAFETY: start succeeded once, and the elevator and policy are unregistered.
        unsafe {
            cpq_oem_stop()
        };
    }
}

/// The level the extension gives the current task, in atomic context.
#[inline]
pub(super) fn task_level() -> Option<usize> {
    #[cfg(CONFIG_LUNAR_XIAOMI_CPQ_OEM_HOOKS)]
    {
        // SAFETY: the hook reads the live current task synchronously.
        let level = unsafe { cpq_oem_task_level(kernel::current!().as_ptr()) };
        if let Ok(level) = usize::try_from(level) {
            if level < LEVELS {
                return Some(level);
            }
        }
    }
    None
}
