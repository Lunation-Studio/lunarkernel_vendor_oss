/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * The policy table's C entries. policy.c includes this header too: it holds
 * nothing that defines task_struct or cpumask, so the export CRCs stay
 * independent of the kernel tree.
 */
#ifndef LUNAR_SCHED_WALT_POLICY_H
#define LUNAR_SCHED_WALT_POLICY_H

#include <lunar/walt/policy.h>

typedef int (*walt_policy_select_t)(const struct walt_policy_ctx *ctx);

/* The bodies of the two exports, in Rust. */
int walt_policy_register_rust(struct walt_policy *policy);
void walt_policy_unregister_rust(struct walt_policy *policy);

/*
 * Calls a policy's select_cpu: the indirect call is C's, so it carries the
 * kCFI type of the C function pointer.
 */
int walt_policy_call(walt_policy_select_t select_cpu,
		     const struct walt_policy_ctx *ctx);

#endif
