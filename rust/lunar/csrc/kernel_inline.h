/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Kernel macros and static inline functions behind lunar interfaces that
 * replaced per-feature generated wrappers, built on both branches. A separate
 * translation unit, so that the DWARF and CRCs of the other helper exports
 * stay as they are. Every function is exported GPL-only as
 * lunar_rust_helper_<name>; bindgen strips the prefix. Each helper runs
 * exactly the kernel primitive that its comment names.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_KERNEL_INLINE_H
#define LUNAR_RUST_LUNAR_CSRC_KERNEL_INLINE_H

#include <linux/types.h>

struct cgroup_subsys_state;
struct cpumask;
struct file;
struct task_struct;

/* linux/preempt.h: preempt_disable() and preempt_enable(). */
void lunar_rust_helper_preempt_guard_disable(void);
void lunar_rust_helper_preempt_guard_enable(void);

/* linux/fs.h: file_count(). The caller keeps the file open. */
unsigned long lunar_rust_helper_file_count(struct file *file);

/*
 * linux/cgroup.h: task_css(). The caller holds the RCU read lock, which keeps
 * the css alive.
 */
struct cgroup_subsys_state *lunar_rust_helper_task_css(struct task_struct *task,
						       int subsys_id);

/* linux/kmemleak.h: kmemleak_not_leak(). */
void lunar_rust_helper_not_leak(const void *ptr);

/* linux/cpumask.h: cpumask_intersects(). */
bool lunar_rust_helper_shim_cpumask_intersects(const struct cpumask *src1,
					       const struct cpumask *src2);

/*
 * linux/cpumask.h: the operations of lunar's Cpumask, each the C function or
 * macro of the same name after "shim_". Each takes full masks that stay valid
 * for the call; the bounds (nr_cpu_ids or small NR_CPUS) are the C ones.
 */
unsigned int lunar_rust_helper_shim_cpumask_first(const struct cpumask *srcp);
unsigned int lunar_rust_helper_shim_cpumask_next(int n,
						 const struct cpumask *srcp);
unsigned int lunar_rust_helper_shim_cpumask_last(const struct cpumask *srcp);
bool lunar_rust_helper_shim_cpumask_and(struct cpumask *dstp,
					const struct cpumask *src1p,
					const struct cpumask *src2p);
void lunar_rust_helper_shim_cpumask_or(struct cpumask *dstp,
				       const struct cpumask *src1p,
				       const struct cpumask *src2p);
bool lunar_rust_helper_shim_cpumask_andnot(struct cpumask *dstp,
					   const struct cpumask *src1p,
					   const struct cpumask *src2p);
void lunar_rust_helper_shim_cpumask_xor(struct cpumask *dstp,
					const struct cpumask *src1p,
					const struct cpumask *src2p);
bool lunar_rust_helper_shim_cpumask_subset(const struct cpumask *src1p,
					   const struct cpumask *src2p);
bool lunar_rust_helper_shim_cpumask_equal(const struct cpumask *src1p,
					  const struct cpumask *src2p);
void lunar_rust_helper_shim_cpumask_clear_all(struct cpumask *dstp);
/* cpumask_set_cpu() and cpumask_clear_cpu(): atomic bit operations. */
void lunar_rust_helper_shim_cpumask_set_atomic(unsigned int cpu,
					       struct cpumask *dstp);
void lunar_rust_helper_shim_cpumask_clear_atomic(unsigned int cpu,
						 struct cpumask *dstp);

#endif /* LUNAR_RUST_LUNAR_CSRC_KERNEL_INLINE_H */
