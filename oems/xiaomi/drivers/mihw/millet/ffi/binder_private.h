/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_MILLET_BINDER_PRIVATE_H
#define LUNAR_MILLET_BINDER_PRIVATE_H
#include <linux/version.h>

#include <../drivers/android/binder_internal.h>

enum millet_kernel_abi {
	MILLET_ABI_KERNEL_6_18 = LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0),
};

/*
 * Check the configured ACK layouts used by the private Binder views. The
 * bindings access fields by name on both supported kernel branches.
 */
static_assert(offsetof(struct binder_proc, proc_node) == 0);
static_assert(offsetof(struct binder_proc, threads) == 0x10);
static_assert(offsetof(struct binder_proc, pid) == 0x40);
static_assert(offsetof(struct binder_proc, tsk) == 0x48);
static_assert(offsetof(struct binder_proc, is_frozen) == 0x71);
static_assert(offsetof(struct binder_proc, todo) == 0xa0);
static_assert(offsetof(struct binder_thread, rb_node) == 8);
static_assert(offsetof(struct binder_thread, pid) == 0x30);
static_assert(offsetof(struct binder_thread, transaction_stack) == 0x40);
static_assert(offsetof(struct binder_thread, todo) == 0x48);
static_assert(offsetof(struct binder_thread, is_dead) == 0x1d0);
static_assert(offsetof(struct binder_thread, task) == 0x1d8);
static_assert(offsetof(struct binder_transaction, work) == 8);
static_assert(offsetof(struct binder_transaction, to_proc) == 0x40);
static_assert(offsetof(struct binder_transaction, to_thread) == 0x48);
/* need_reply is a bitfield; offsetof cannot be applied to it. It is read
 * through its field name, not by the spec's raw byte offset 0x58.
 */
static_assert(offsetof(struct binder_transaction, code) == 0x68);
static_assert(offsetof(struct binder_transaction, flags) == 0x6c);
static_assert(offsetof(struct binder_transaction, lock) == 0xa8);
static_assert(sizeof(struct binder_buffer) == 104);
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
static_assert(offsetof(struct binder_proc, inner_lock) == 0x288);
static_assert(offsetof(struct binder_proc, alloc) +
		      offsetof(struct binder_alloc, free_async_space) -
		      offsetof(struct binder_proc, tsk) ==
	      0x1f8);
#else
static_assert(offsetof(struct binder_proc, inner_lock) == 0x268);
static_assert(offsetof(struct binder_proc, alloc) +
		      offsetof(struct binder_alloc, free_async_space) -
		      offsetof(struct binder_proc, tsk) ==
	      0x1e0);
#endif
#endif
