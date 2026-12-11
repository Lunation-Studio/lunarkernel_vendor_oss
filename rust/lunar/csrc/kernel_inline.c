// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/cgroup.h>
#include <linux/cpumask.h>
#include <linux/export.h>
#include <linux/fs.h>
#include <linux/kmemleak.h>
#include <linux/preempt.h>

#include "kernel_inline.h"

void lunar_rust_helper_preempt_guard_disable(void)
{
	preempt_disable();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_preempt_guard_disable);

void lunar_rust_helper_preempt_guard_enable(void)
{
	preempt_enable();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_preempt_guard_enable);

unsigned long lunar_rust_helper_file_count(struct file *file)
{
	return file_count(file);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_file_count);

struct cgroup_subsys_state *lunar_rust_helper_task_css(struct task_struct *task,
						       int subsys_id)
{
	return task_css(task, subsys_id);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_css);

void lunar_rust_helper_not_leak(const void *ptr)
{
	kmemleak_not_leak(ptr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_not_leak);

bool lunar_rust_helper_shim_cpumask_intersects(const struct cpumask *src1,
					       const struct cpumask *src2)
{
	return cpumask_intersects(src1, src2);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_intersects);

unsigned int lunar_rust_helper_shim_cpumask_first(const struct cpumask *srcp)
{
	return cpumask_first(srcp);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_first);

unsigned int lunar_rust_helper_shim_cpumask_next(int n,
						 const struct cpumask *srcp)
{
	return cpumask_next(n, srcp);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_next);

unsigned int lunar_rust_helper_shim_cpumask_last(const struct cpumask *srcp)
{
	return cpumask_last(srcp);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_last);

bool lunar_rust_helper_shim_cpumask_and(struct cpumask *dstp,
					const struct cpumask *src1p,
					const struct cpumask *src2p)
{
	return cpumask_and(dstp, src1p, src2p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_and);

void lunar_rust_helper_shim_cpumask_or(struct cpumask *dstp,
				       const struct cpumask *src1p,
				       const struct cpumask *src2p)
{
	cpumask_or(dstp, src1p, src2p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_or);

bool lunar_rust_helper_shim_cpumask_andnot(struct cpumask *dstp,
					   const struct cpumask *src1p,
					   const struct cpumask *src2p)
{
	return cpumask_andnot(dstp, src1p, src2p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_andnot);

void lunar_rust_helper_shim_cpumask_xor(struct cpumask *dstp,
					const struct cpumask *src1p,
					const struct cpumask *src2p)
{
	cpumask_xor(dstp, src1p, src2p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_xor);

bool lunar_rust_helper_shim_cpumask_subset(const struct cpumask *src1p,
					   const struct cpumask *src2p)
{
	return cpumask_subset(src1p, src2p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_subset);

bool lunar_rust_helper_shim_cpumask_equal(const struct cpumask *src1p,
					  const struct cpumask *src2p)
{
	return cpumask_equal(src1p, src2p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_equal);

void lunar_rust_helper_shim_cpumask_clear_all(struct cpumask *dstp)
{
	cpumask_clear(dstp);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_clear_all);

void lunar_rust_helper_shim_cpumask_set_atomic(unsigned int cpu,
					       struct cpumask *dstp)
{
	cpumask_set_cpu(cpu, dstp);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_set_atomic);

void lunar_rust_helper_shim_cpumask_clear_atomic(unsigned int cpu,
						 struct cpumask *dstp)
{
	cpumask_clear_cpu(cpu, dstp);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_clear_atomic);
