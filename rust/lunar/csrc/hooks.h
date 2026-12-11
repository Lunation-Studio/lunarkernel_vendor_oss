/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_HOOKS_H
#define LUNAR_RUST_LUNAR_CSRC_HOOKS_H

struct file_ra_state;

/* Process context after unregister; use this branch's own RCU/SRCU protocol. */
void lunar_rust_helper_tracepoint_synchronize_unregister(void);
/* Any hook context; hook is a permanent terminated name. Reports once globally. */
void lunar_rust_helper_hook_warn_null(const char *hook);
/* Live shared f_ra fields: C stores, with no Rust references or new locking. */
void lunar_rust_helper_ra_store_readaround(unsigned long *start,
					   unsigned int *size,
					   unsigned int *async_size,
					   unsigned long s, unsigned int n,
					   unsigned int a);
/* Live shared file_ra_state; preserves this branch's order-field representation. */
void lunar_rust_helper_ra_clear_order(struct file_ra_state *ra);

#endif
