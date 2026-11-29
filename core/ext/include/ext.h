/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Extension areas: per-task, per-process and per-CPU state of LunarKernel
 * features, kept next to the kernel objects.
 *
 * A feature declares the areas it needs in the [ext] section of its
 * manifest.toml. The build lays them out and generates <lunar/ext_layout.h>;
 * it also defines LUNAR_EXT_SELF to the feature's name when compiling the
 * feature, so that the accessors below reach only the feature's own area:
 *
 *	struct my_task_state { atomic_t wakeups; };
 *	atomic_inc(&lunar_task_ext(p, struct my_task_state)->wakeups);
 *
 * Every area is zero when its object is created. A module's areas are also
 * zeroed in all live tasks, processes and CPUs before the module's init
 * runs and after its exit, so a reloaded module starts from zero as well.
 * Tasks that have already been reaped but are still referenced may keep
 * the values of an earlier load of the module.
 *
 * Lifetimes: the task area lives as long as the task_struct, the process
 * area as long as the task's signal_struct (which outlives every task that
 * points to it), the run-queue area forever. Concurrent access is the
 * feature's business: use atomics or a lock.
 *
 * Callbacks (built-in features only) are named by LUNAR_EXT_CALLBACK():
 *
 *	void LUNAR_EXT_CALLBACK(task_fork)(struct task_struct *child,
 *					   struct task_struct *parent,
 *					   u64 clone_flags);
 *
 * task_fork runs in copy_process() right after the task structure is
 * copied: the child's other fields, including ->signal, are not set up yet.
 * It also runs for the idle tasks and kernel threads created before the
 * feature's initcall, so it must touch nothing but the areas. task_free and
 * signal_free may run in any context, hard interrupts and scheduler locks
 * included, so they may only do atomic operations. None of them may sleep.
 */
#ifndef _LUNAR_EXT_H
#define _LUNAR_EXT_H

#include <linux/align.h>
#include <linux/build_bug.h>
#include <linux/percpu.h>
#include <linux/sched/signal.h>
#include <linux/sched/task.h>
#include <linux/types.h>

#include <lunar/ext_layout.h>

/* Offset of the task area from the start of a task_struct. */
extern unsigned long lunar_ext_task_off;

/* The task area of init_task, which does not come from the slab. */
extern u8 lunar_ext_init_task_area[];

struct lunar_ext_rq_block {
	u8 data[LUNAR_EXT_RQ_SIZE ?: 1];
} __aligned(LUNAR_EXT_RQ_ALIGN);

DECLARE_PER_CPU_ALIGNED(struct lunar_ext_rq_block, lunar_ext_rq);

/* Offset of the process area from the start of a signal_struct. */
#define LUNAR_EXT_SIGNAL_BASE \
	ALIGN(sizeof(struct signal_struct), LUNAR_EXT_SIGNAL_ALIGN)

static inline void *lunar_ext_task_base(const struct task_struct *p)
{
	if (unlikely(p == &init_task))
		return lunar_ext_init_task_area;
	return (void *)p + lunar_ext_task_off;
}

static inline void *lunar_ext_signal_base(const struct signal_struct *sig)
{
	return (void *)sig + LUNAR_EXT_SIGNAL_BASE;
}

/* Out-of-line accessors for the lunar Rust crate. */
void *lunar_ext_task_area(const struct task_struct *p);
void *lunar_ext_signal_area(const struct signal_struct *sig);
void *lunar_ext_task_signal_area(const struct task_struct *p);
void *lunar_ext_rq_area(unsigned int cpu);

#define __LUNAR_EXT_PASTE(a, b) a##b
#define __LUNAR_EXT_CAT(a, b) __LUNAR_EXT_PASTE(a, b)
#define __LUNAR_EXT_SELF(prefix) __LUNAR_EXT_CAT(prefix, LUNAR_EXT_SELF)

/* The name of this feature's callback of the given kind, e.g. task_fork. */
#define LUNAR_EXT_CALLBACK(kind)                      \
	__LUNAR_EXT_CAT(__LUNAR_EXT_SELF(lunar_ext_), \
			__LUNAR_EXT_PASTE(_, kind))

#define __lunar_ext_get(base, area, type)                                  \
	({                                                                 \
		BUILD_BUG_ON(sizeof(type) >                                \
			     __LUNAR_EXT_SELF(LUNAR_EXT_##area##_SIZE_));  \
		BUILD_BUG_ON(__alignof__(type) >                           \
			     __LUNAR_EXT_SELF(LUNAR_EXT_##area##_ALIGN_)); \
		(type *)((void *)(base) +                                  \
			 __LUNAR_EXT_SELF(LUNAR_EXT_##area##_OFF_));       \
	})

/* This feature's state of task p. */
#define lunar_task_ext(p, type) \
	__lunar_ext_get(lunar_ext_task_base(p), TASK, type)

/* This feature's state of the process whose signal_struct is sig. */
#define lunar_signal_ext(sig, type) \
	__lunar_ext_get(lunar_ext_signal_base(sig), SIGNAL, type)

/* This feature's state of task p's process. */
#define lunar_proc_ext(p, type) lunar_signal_ext((p)->signal, type)

/* This feature's state of a CPU; cpu must be a possible CPU. */
#define lunar_rq_ext(cpu, type) \
	__lunar_ext_get(per_cpu_ptr(&lunar_ext_rq, cpu)->data, RQ, type)

#if defined(MODULE) && defined(LUNAR_EXT_SELF)
#include <linux/module.h>
/* Refuse to load into a kernel built with another layout. */
MODULE_INFO(lunar_ext, LUNAR_EXT_HASH);
#endif

/* Entry points for the kernel patches of core/ext. */
unsigned int lunar_ext_task_cache_size(unsigned int arch_size);
unsigned int lunar_ext_signal_cache_size(void);
void lunar_ext_task_init(struct task_struct *p);
void lunar_ext_task_fork(struct task_struct *child, struct task_struct *parent,
			 u64 clone_flags);
void lunar_ext_task_free(struct task_struct *p);
void lunar_ext_signal_fork(struct signal_struct *sig,
			   struct signal_struct *parent, u64 clone_flags);
void lunar_ext_signal_free(struct signal_struct *sig);
void lunar_ext_exec(struct task_struct *p);
int lunar_ext_check_modinfo(const char *name, const char *hash);

#endif /* _LUNAR_EXT_H */
