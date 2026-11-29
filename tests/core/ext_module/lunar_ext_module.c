// SPDX-License-Identifier: GPL-2.0
/*
 * Test fixture for the extension areas of a module. At load time it visits
 * init_task and every live thread (idle_task() is not exported to modules),
 * counts the task and process areas of this module that are not zero, does
 * the same for the area of every possible CPU, and fills every area with a
 * pattern. It prints
 * "lunar_ext_module: tasks <n> nonzero <m> signals nonzero <s> cpus <c> nonzero <r>".
 * Loading, unloading and loading it again must print 0 for every nonzero
 * count both times: core/ext zeroes a module's areas before its init and
 * after its exit.
 */

#define pr_fmt(fmt) KBUILD_MODNAME ": " fmt

#include <linux/cpumask.h>
#include <linux/module.h>
#include <linux/printk.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/sched/signal.h>
#include <lunar/ext.h>

#define LUNAR_EXT_TEST_MAGIC 0x4c554e41524d4f44ULL

struct lunar_ext_test_word {
	u64 word;
};

struct lunar_ext_test_counts {
	unsigned long tasks, nonzero, signals_nonzero, cpus, cpus_nonzero;
};

/* Report whether the word was not zero and fill it with a pattern. */
static bool lunar_ext_test_mark(struct lunar_ext_test_word *area)
{
	bool dirty = READ_ONCE(area->word) != 0;

	WRITE_ONCE(area->word, (unsigned long)area ^ LUNAR_EXT_TEST_MAGIC);
	return dirty;
}

static void lunar_ext_test_visit(struct task_struct *t,
				 struct lunar_ext_test_counts *c)
{
	c->tasks++;
	if (lunar_ext_test_mark(lunar_task_ext(t, struct lunar_ext_test_word)))
		c->nonzero++;
}

static int __init lunar_ext_test_init(void)
{
	struct lunar_ext_test_counts c = {};
	struct task_struct *g, *t;
	int cpu;

	lunar_ext_test_visit(&init_task, &c);
	if (lunar_ext_test_mark(
		    lunar_proc_ext(&init_task, struct lunar_ext_test_word)))
		c.signals_nonzero++;
	for_each_possible_cpu(cpu) {
		c.cpus++;
		if (lunar_ext_test_mark(
			    lunar_rq_ext(cpu, struct lunar_ext_test_word)))
			c.cpus_nonzero++;
	}
	rcu_read_lock();
	for_each_process_thread(g, t) {
		lunar_ext_test_visit(t, &c);
		/* Only the group leader looks at the shared process area. */
		if (t == g && lunar_ext_test_mark(lunar_proc_ext(
				      t, struct lunar_ext_test_word)))
			c.signals_nonzero++;
	}
	rcu_read_unlock();
	pr_info("tasks %lu nonzero %lu signals nonzero %lu cpus %lu nonzero %lu\n",
		c.tasks, c.nonzero, c.signals_nonzero, c.cpus, c.cpus_nonzero);
	return 0;
}

static void __exit lunar_ext_test_exit(void)
{
}

module_init(lunar_ext_test_init);
module_exit(lunar_ext_test_exit);
