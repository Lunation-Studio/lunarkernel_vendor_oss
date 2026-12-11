// SPDX-License-Identifier: GPL-2.0-only
/*
 * The exports of WALT's policy table. This unit includes no header that
 * defines task_struct or cpumask, so their CRCs do not depend on the kernel
 * tree. The bodies are Rust (policy.rs).
 */

#include <linux/export.h>

#include "policy.h"

int walt_policy_register(struct walt_policy *policy)
{
	return walt_policy_register_rust(policy);
}
EXPORT_SYMBOL_GPL(walt_policy_register);

void walt_policy_unregister(struct walt_policy *policy)
{
	walt_policy_unregister_rust(policy);
}
EXPORT_SYMBOL_GPL(walt_policy_unregister);
