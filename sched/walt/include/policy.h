/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * WALT's CPU placement policy table, installed as <lunar/walt/policy.h>.
 *
 * A kernel feature registers a policy, and WALT's placement of a CFS task in
 * the scheduler's select_task_rq_fair (a wakeup, a fork or an exec) asks the
 * registered policies in registration order after its own search has picked
 * the candidate CPUs. The first policy that answers with a valid CPU places
 * the task there; after a negative answer WALT asks the next policy, and
 * keeps its own choice when none places the task. The tick's misfit
 * check, which reuses the search, asks no policy. WALT holds up to 8
 * policies.
 *
 * The header declares task_struct and cpumask only, so the CRCs of the two
 * exports do not depend on the kernel tree.
 */
#ifndef LUNAR_WALT_POLICY_H
#define LUNAR_WALT_POLICY_H

#include <linux/types.h>

struct cpumask;
struct task_struct;

/* What WALT knows about one placement when it asks a policy. */
struct walt_policy_ctx {
	/* The task to place. */
	struct task_struct *task;
	/* The CPUs where WALT's own search ended; never empty. */
	const struct cpumask *candidates;
	/* The CPU the task last ran on. */
	int prev_cpu;
	/* The CPU that places the task: the waker's at a wakeup. */
	int this_cpu;
	/* A sync wakeup: the waker is about to sleep. */
	bool sync;
	/* task_util(p): the task's WALT demand, scaled to capacity. */
	unsigned long util;
	/* uclamp_task_util(p): the demand clamped by the task's uclamp. */
	unsigned long min_util;
};

struct walt_policy {
	/* Printed when WALT turns the policy off. */
	const char *name;
	/*
	 * Returns a CPU of ctx->candidates, or -1 (any negative value) to leave
	 * the task to the next policy and WALT. It runs in select_task_rq_fair,
	 * with p->pi_lock held, interrupts off and in an RCU read-side section:
	 * it must not sleep, take a runqueue lock, print or allocate. ctx is
	 * valid only during the call.
	 *
	 * WALT counts an error when the answer is not negative and not an active
	 * CPU of ctx->candidates, and, in kernels with lockdep, when the call
	 * takes longer than 50 us. After 3 errors within 10 s WALT stops asking
	 * the policy until it is unregistered, and prints one warning.
	 */
	int (*select_cpu)(const struct walt_policy_ctx *ctx);
};

/*
 * Adds policy at the end of the table. Returns 0, -EINVAL without a name or
 * select_cpu, -EEXIST when policy is registered already, or -EBUSY when all
 * 8 places are taken. The struct, its name and select_cpu's code must stay
 * valid and unchanged until walt_policy_unregister() returns. May sleep, and
 * takes the CPU hotplug lock: not from a hotplug callback or under
 * cpus_read_lock().
 */
int walt_policy_register(struct walt_policy *policy);

/*
 * Removes policy from the table and waits until no CPU is inside its
 * select_cpu, so the caller may free it or unload its module afterwards.
 * Does nothing for a policy that is not registered. May sleep, and takes the
 * CPU hotplug lock, as walt_policy_register() does.
 */
void walt_policy_unregister(struct walt_policy *policy);

#endif /* LUNAR_WALT_POLICY_H */
