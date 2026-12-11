// SPDX-License-Identifier: GPL-2.0

//! Audited binder hooks. All entries support r73, r75 and r66 (r66 lines equal r75).
//!
//! The arguments are the views of [`crate::binder`]; each entry states what keeps them alive and
//! which locks the caller holds. An entry that lends a transaction must also meet the lender rule
//! on [`crate::binder::Transaction`]: only the target side pops it and drops its sender.
//! Every entry is also a permanent hook (vendor_hook::Permanent).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_binder {
    // r73 drivers/android/binder.c:6401, r75 :6378, in binder_open(), before Binder adds proc to
    // the list and without the list's mutex held. No other task can reach proc yet, and
    // binder_open() keeps it until it returns. The list is binder.c's static binder_procs with
    // binder_procs_lock; None if a caller passes NULL for either. binder_open() never passes a
    // NULL proc; a caller that does gets no probe call, list included.
    (android_vh_binder_preset, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $list:ident, $proc:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_preset as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_preset; tracepoint: __tracepoint_android_vh_binder_preset;
            raw: (head: *mut $crate::bindings::hlist_head, mutex: *mut $crate::bindings::mutex, $proc: *mut $crate::bindings::binder_proc);
            safe: ($list: Option<$crate::binder::ProcList>, $proc: &$crate::binder::Proc);
            valid: !$proc.is_null();
            convert: ($crate::binder::ProcList::from_raw(head, mutex), $crate::binder::Proc::from_raw($proc)); body: $body
        }
    };
    // r73 binder.c:3540, r75 :3338, in binder_transaction() on the sender, before Binder queues
    // the new transaction: no other task can reach it yet. r75 calls the hook right after the
    // allocation, before it sets flags, code, is_async and is_reply; r73 calls it after flags
    // and code. So the hook lends a Fresh, which reaches only the vendor word.
    (android_vh_binder_transaction_init, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $t:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_transaction_init as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_transaction_init; tracepoint: __tracepoint_android_vh_binder_transaction_init;
            raw: ($t: *mut $crate::bindings::binder_transaction);
            safe: ($t: &$crate::binder::Fresh);
            valid: !$t.is_null();
            convert: ($crate::binder::Fresh::from_raw($t)); body: $body
        }
    };
    // r73 binder.c:866, r75 :876, at the end of binder_transaction_priority(), after Binder set
    // the target thread's priority for t. task is thread->task, which the binder_thread pins.
    // Two callers: binder_proc_transaction() (r73 :3084, r75 :3093) with the target's inner
    // lock and the node lock held, and binder_thread_read() (r73 and r75 :5304) with no lock.
    // In both, the target thread owns t (on its stack or about to be), so t stays allocated, and
    // t is not delivered yet (allow_user_free is set later, r73 :5405, r75 :5403), so it is lent
    // as Pending. A probe may take t->lock (it ranks below the inner lock), never an inner lock.
    (android_vh_binder_set_priority, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $t:ident, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_set_priority as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_set_priority; tracepoint: __tracepoint_android_vh_binder_set_priority;
            raw: ($t: *mut $crate::bindings::binder_transaction, $task: *mut $crate::bindings::task_struct);
            safe: ($t: &$crate::binder::Pending, $task: &$crate::task::Task);
            valid: !$t.is_null() && !$task.is_null();
            convert: ($crate::binder::Pending::from_raw($t), $crate::task::Task::from_raw($task)); body: $body
        }
    };
    // r73 binder.c:4006 and :4151, r75 :4005 and :4150, in binder_transaction() on the replying
    // thread, for the transaction it answers (in_reply_to), with no lock held. The replier
    // popped in_reply_to from its own stack (r73 :3371, r75 :3380) and frees it right after the
    // hook (binder_free_transaction() or binder_send_failed_reply()), so t stays allocated. It
    // was delivered, so it is lent as Transaction. r73 also calls the hook in
    // binder_thread_read() (:5021) with t NULL, before a looper thread waits for process work;
    // that call lends None. r73 passes current as a second argument, which r75 dropped; the
    // entry does not lend it.
    (android_vh_binder_restore_priority, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $t:ident $(,)?), $body:tt) => {
        $crate::branch! {
            android16_6_12 => {
                $crate::__lunar_hook_binder! {
                    @restore [$($meta),*] $vis struct $name as $id $(@$permanent)?;
                    ($data: &$data_ty, $t), $body;
                    raw: ($t: *mut $crate::bindings::binder_transaction, task: *mut $crate::bindings::task_struct);
                    valid: { let _ = task; true };
                }
            }
            android17_6_18 => {
                $crate::__lunar_hook_binder! {
                    @restore [$($meta),*] $vis struct $name as $id $(@$permanent)?;
                    ($data: &$data_ty, $t), $body;
                    raw: ($t: *mut $crate::bindings::binder_transaction);
                    valid: true;
                }
            }
        }
    };
    // The branch's prototype of android_vh_binder_restore_priority (above).
    (@restore [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $t:ident), $body:tt;
     raw: ($($raw:ident : $raw_ty:ty),*); valid: $valid:expr;) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_restore_priority as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_restore_priority; tracepoint: __tracepoint_android_vh_binder_restore_priority;
            raw: ($($raw: $raw_ty),*);
            safe: ($t: Option<&$crate::binder::Transaction>);
            valid: $valid;
            convert: (if $t.is_null() { None } else { Some($crate::binder::Transaction::from_raw($t)) }); body: $body
        }
    };
    // r73 binder.c:1855, r75 :1864, in binder_free_transaction(), just before Binder frees t,
    // with no lock held. Every caller is the side that owns t at its end (the replier after the
    // reply, the reader of a reply or of a one-way transaction (r73 :5413, r75 :5411), the
    // cleanup of an undelivered one, or binder_send_failed_reply()), and it has popped t or t's
    // sender is gone, so t stays allocated for the call. t->from is NULL at every call: t was
    // popped (binder_pop_transaction_ilocked(), r73 :1689, r75 :1699), or it is a reply or
    // one-way and never had one. t may have been delivered, so it is lent as Transaction.
    (android_vh_free_oem_binder_struct, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $t:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_free_oem_binder_struct as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_free_oem_binder_struct; tracepoint: __tracepoint_android_vh_free_oem_binder_struct;
            raw: ($t: *mut $crate::bindings::binder_transaction);
            safe: ($t: &$crate::binder::Transaction);
            valid: !$t.is_null();
            convert: ($crate::binder::Transaction::from_raw($t)); body: $body
        }
    };
    // r73 binder.c:4362, r75 :4362, in binder_free_buf() before Binder releases the buffer's
    // objects and frees it, with no lock held. proc and thread are the running task's own.
    // buffer belongs to proc and the running task took it for itself: BC_FREE_BUFFER through
    // binder_alloc_prepare_to_free() (r73 and r75 :4546), or a failed delivery in
    // binder_thread_read() (r73 and r75 :5338). Binder has already detached it from its
    // transaction; detached says whether it was attached. No caller passes NULL.
    (android_vh_binder_buffer_release, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $proc:ident, $thread:ident, $buffer:ident, $detached:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_buffer_release as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_buffer_release; tracepoint: __tracepoint_android_vh_binder_buffer_release;
            raw: ($proc: *mut $crate::bindings::binder_proc, $thread: *mut $crate::bindings::binder_thread, $buffer: *mut $crate::bindings::binder_buffer, $detached: bool);
            safe: ($proc: &$crate::binder::Proc, $thread: &$crate::binder::Thread, $buffer: &$crate::binder::Buffer, $detached: bool);
            valid: !$proc.is_null() && !$thread.is_null() && !$buffer.is_null();
            convert: ($crate::binder::Proc::from_raw($proc), $crate::binder::Thread::from_raw($thread), $crate::binder::Buffer::from_raw($buffer), $detached); body: $body
        }
    };
    // r73 binder.c:4913, r75 :4913, in binder_wait_for_work() on the Binder thread itself, with
    // proc's inner lock held, just before the thread sleeps. thread belongs to proc and is
    // running, so it stays allocated; proc is lent as ProcLocked, which has no lock(). Use
    // ProcLocked::thread() to reach the thread's locked fields. The task is already
    // TASK_INTERRUPTIBLE (prepare_to_wait()) under a spinlock: a probe must not sleep, so no
    // ProcList::lock() here.
    (android_vh_binder_wait_for_work, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $proc_work:ident, $thread:ident, $proc:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_wait_for_work as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_wait_for_work; tracepoint: __tracepoint_android_vh_binder_wait_for_work;
            raw: ($proc_work: bool, $thread: *mut $crate::bindings::binder_thread, $proc: *mut $crate::bindings::binder_proc);
            safe: ($proc_work: bool, $thread: &$crate::binder::Thread, $proc: &$crate::binder::ProcLocked);
            valid: !$thread.is_null() && !$proc.is_null();
            convert: ($proc_work, $crate::binder::Thread::from_raw($thread), $crate::binder::ProcLocked::from_raw($proc)); body: $body
        }
    };
    // r73 binder_alloc.c:535, r75 :530, in binder_alloc_new_buf_locked() for the running task's
    // transaction or reply, with the allocator's mutex held (r73: the wrapper's, alloc_to_wrap()).
    // The C argument &alloc->free_async_space is lent as the allocator. A one-way allocation
    // also lends the allocator's process, the transaction's target: binder_transaction() always
    // allocates in &target_proc->alloc (r73 binder.c:3611, r75 :3612), and the allocator tests
    // (r73 binder_alloc_selftest.c:126, r75 tests/binder_alloc_kunit.c:173), whose allocators
    // may belong to no process, only allocate synchronously. fail is the caller's local
    // should_fail, false on entry: set it to fail the allocation with -EPERM. Binder takes
    // binder_procs_lock before an allocator's mutex (the debugfs state dump), so the body must
    // not call ProcList::lock().
    (android_vh_binder_alloc_new_buf_locked, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $size:ident, $alloc:ident, $target:ident, $fail:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_alloc_new_buf_locked as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_alloc_new_buf_locked; tracepoint: __tracepoint_android_vh_binder_alloc_new_buf_locked;
            raw: ($size: usize, $alloc: *mut usize, $target: $crate::ffi::c_int, $fail: *mut bool);
            safe: ($size: usize, $alloc: &$crate::binder::Alloc, $target: Option<&$crate::binder::Proc>, $fail: &mut bool);
            valid: !$alloc.is_null() && !$fail.is_null();
            convert: (
                $size,
                $crate::binder::Alloc::from_free_async_space($alloc),
                if $target != 0 {
                    // The allocator is &target_proc->alloc (above).
                    Some($crate::binder::Proc::from_raw(
                        $alloc
                            .cast::<u8>()
                            .sub(::core::mem::offset_of!(
                                $crate::bindings::binder_alloc,
                                free_async_space
                            ))
                            .sub(::core::mem::offset_of!($crate::bindings::binder_proc, alloc))
                            .cast(),
                    ))
                } else {
                    None
                },
                &mut *$fail
            ); body: $body
        }
    };
    // r73 binder.c:3400, r75 :3409, in binder_transaction() on the replying thread, with no lock
    // held. target_proc is the process of the thread that waits for the reply; Binder took a
    // temporary reference to it just before (target_proc->tmp_ref) and drops it when
    // binder_transaction() returns. proc and thread are the replier's own, and tr is its kernel
    // copy of the user's binder_transaction_data.
    (android_vh_binder_reply, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $target:ident, $proc:ident, $thread:ident, $tr:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_reply as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_reply; tracepoint: __tracepoint_android_vh_binder_reply;
            raw: ($target: *mut $crate::bindings::binder_proc, $proc: *mut $crate::bindings::binder_proc, $thread: *mut $crate::bindings::binder_thread, $tr: *mut $crate::bindings::binder_transaction_data);
            safe: ($target: &$crate::binder::Proc, $proc: &$crate::binder::Proc, $thread: &$crate::binder::Thread, $tr: &$crate::binder::TransactionData);
            valid: !$target.is_null() && !$proc.is_null() && !$thread.is_null() && !$tr.is_null();
            convert: ($crate::binder::Proc::from_raw($target), $crate::binder::Proc::from_raw($proc), $crate::binder::Thread::from_raw($thread), $crate::binder::TransactionData::from_raw($tr)); body: $body
        }
    };
    // r73 binder.c:3463, r75 :3470, in binder_transaction() on the sender, for a new transaction
    // (not a reply), with no lock held. target_proc holds a temporary reference from
    // binder_get_node_refs_for_txn() until binder_transaction() returns; proc and thread are the
    // sender's own, and tr is its kernel copy of the user's binder_transaction_data.
    (android_vh_binder_trans, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $target:ident, $proc:ident, $thread:ident, $tr:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_trans as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_trans; tracepoint: __tracepoint_android_vh_binder_trans;
            raw: ($target: *mut $crate::bindings::binder_proc, $proc: *mut $crate::bindings::binder_proc, $thread: *mut $crate::bindings::binder_thread, $tr: *mut $crate::bindings::binder_transaction_data);
            safe: ($target: &$crate::binder::Proc, $proc: &$crate::binder::Proc, $thread: &$crate::binder::Thread, $tr: &$crate::binder::TransactionData);
            valid: !$target.is_null() && !$proc.is_null() && !$thread.is_null() && !$tr.is_null();
            convert: ($crate::binder::Proc::from_raw($target), $crate::binder::Proc::from_raw($proc), $crate::binder::Thread::from_raw($thread), $crate::binder::TransactionData::from_raw($tr)); body: $body
        }
    };
    // r73 binder.c:3079, r75 :3088, in binder_proc_transaction(), which only the sender's
    // binder_transaction() calls (r73 :4024/:4043, r75 :4022/:4041), with the target's inner lock
    // and the node lock held. caller is current; receiver is proc->tsk, which the proc pins;
    // thread is the chosen target thread's task (pinned by its binder_thread), NULL when the
    // transaction goes to the process's todo list.
    (android_vh_binder_proc_transaction, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $caller:ident, $receiver:ident, $thread:ident, $node:ident, $t:ident, $pending:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_proc_transaction as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_proc_transaction; tracepoint: __tracepoint_android_vh_binder_proc_transaction;
            raw: ($caller: *mut $crate::bindings::task_struct, $receiver: *mut $crate::bindings::task_struct, $thread: *mut $crate::bindings::task_struct, $node: $crate::ffi::c_int, $t: *mut $crate::bindings::binder_transaction, $pending: bool);
            safe: ($caller: &$crate::task::Task, $receiver: &$crate::task::Task, $thread: Option<&$crate::task::Task>, $node: $crate::ffi::c_int, $t: &$crate::binder::Outgoing, $pending: bool);
            valid: !$caller.is_null() && !$receiver.is_null() && !$t.is_null();
            convert: ($crate::task::Task::from_raw($caller), $crate::task::Task::from_raw($receiver), if $thread.is_null() { None } else { Some($crate::task::Task::from_raw($thread)) }, $node, $crate::binder::Outgoing::from_raw($t), $pending); body: $body
        }
    };
    // r73 binder.c:3109, r75 :3118, later in the same binder_proc_transaction() call, after
    // Binder queued t, with proc's inner lock and the node lock still held. thread is as in
    // android_vh_binder_proc_transaction; sync is !oneway. proc is lent as ProcLocked, which has
    // no lock().
    (android_vh_binder_proc_transaction_finish, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $proc:ident, $t:ident, $thread:ident, $pending:ident, $sync:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_proc_transaction_finish as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_proc_transaction_finish; tracepoint: __tracepoint_android_vh_binder_proc_transaction_finish;
            raw: ($proc: *mut $crate::bindings::binder_proc, $t: *mut $crate::bindings::binder_transaction, $thread: *mut $crate::bindings::task_struct, $pending: bool, $sync: bool);
            safe: ($proc: &$crate::binder::ProcLocked, $t: &$crate::binder::Outgoing, $thread: Option<&$crate::task::Task>, $pending: bool, $sync: bool);
            valid: !$proc.is_null() && !$t.is_null();
            convert: ($crate::binder::ProcLocked::from_raw($proc), $crate::binder::Outgoing::from_raw($t), if $thread.is_null() { None } else { Some($crate::task::Task::from_raw($thread)) }, $pending, $sync); body: $body
        }
    };
}
