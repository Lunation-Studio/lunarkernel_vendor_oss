// SPDX-License-Identifier: GPL-2.0

//! A thread group's I/O accounting, a task's real parent, start time and state letter.

use super::Task;
use crate::{
    bindings,
    sync::{
        rcu::Guard,
        read_once, //
    }, //
};
use core::mem::offset_of;

/// The I/O counters of a whole thread group (`struct task_io_accounting`), as
/// `/proc/<pid>/io` shows them; [`Task::io`] reads them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Io {
    /// Bytes passed to `read(2)` and the like (`rchar`).
    pub rchar: u64,
    /// Bytes passed to `write(2)` and the like (`wchar`).
    pub wchar: u64,
    /// Read system calls (`syscr`).
    pub syscr: u64,
    /// Write system calls (`syscw`).
    pub syscw: u64,
    /// Bytes fetched from storage (`read_bytes`).
    pub read_bytes: u64,
    /// Bytes sent, or to be sent, to storage (`write_bytes`).
    pub write_bytes: u64,
    /// Bytes of `write_bytes` that a truncation dropped (`cancelled_write_bytes`).
    pub cancelled_write_bytes: u64,
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Task {
    /// The I/O accounting of the task's whole thread group: the counters of its exited threads
    /// plus each live thread's, summed under `signal->stats_lock` as `/proc/<pid>/io` sums them.
    ///
    /// The RCU read lock that `rcu` proves keeps the thread list allocated. With interrupts
    /// saved and disabled for the retry under the lock; not in NMI context.
    #[cfg(all(CONFIG_TASK_XACCT, CONFIG_TASK_IO_ACCOUNTING))]
    pub fn io(&self, _rcu: &Guard) -> Io {
        let mut acct = bindings::task_io_accounting::default();
        // SAFETY: the borrow keeps the task allocated and its signal_struct with it; the read
        // lock keeps the thread list walkable; the helper writes only the output record.
        unsafe { bindings::task_io(self.as_ptr(), &mut acct) };
        Io {
            rchar: acct.rchar,
            wchar: acct.wchar,
            syscr: acct.syscr,
            syscw: acct.syscw,
            read_bytes: acct.read_bytes,
            write_bytes: acct.write_bytes,
            cancelled_write_bytes: acct.cancelled_write_bytes,
        }
    }

    /// The task's real parent (`task->real_parent`, read with `rcu_dereference()`); `None` once
    /// the task has been reaped.
    ///
    /// The RCU read lock that `rcu` proves keeps the parent allocated, even if it exits and the
    /// task is reparented meanwhile. A reaped task's parent pointer may be stale (C
    /// `pid_alive()`), so it is not followed; the running task is never reaped.
    #[inline]
    pub fn real_parent<'g>(&'g self, _rcu: &'g Guard) -> Option<&'g Task> {
        const THREAD_PID: usize = offset_of!(bindings::task_struct, thread_pid);
        const REAL_PARENT: usize = offset_of!(bindings::task_struct, real_parent);
        let task = self.as_ptr().cast::<u8>();
        // SAFETY: the borrow keeps the task allocated, and both fields are aligned pointers.
        // thread_pid is cleared when the task is reaped; until then exit reparents it before its
        // parent can be released, and the parent is freed only after an RCU grace period.
        unsafe {
            if read_once::read_word::<THREAD_PID>(task) == 0 {
                return None;
            }
            let parent = read_once::read_word::<REAL_PARENT>(task) as *mut bindings::task_struct;
            core::ptr::NonNull::new(parent).map(|parent| Task::from_raw(parent.as_ptr()))
        }
    }

    /// When the task was created, in boot-time nanoseconds (`task->start_boottime`), fixed at
    /// fork.
    #[inline]
    pub fn start_boottime(&self) -> u64 {
        // SAFETY: the borrow keeps the task allocated; fork set the field before publishing it.
        unsafe { (*self.as_ptr()).start_boottime }
    }

    /// The task's state as the letter that `ps` shows (C `task_state_to_char()`): `R`, `S`,
    /// `D`, `T`, `t`, `X`, `Z`, `P` or `I`. Racy, as in C.
    #[inline]
    pub fn state_char(&self) -> u8 {
        // SAFETY: the borrow keeps the task allocated; the helper only reads its state words.
        unsafe { bindings::task_state_char(self.as_ptr()) as u8 }
    }
}
