// SPDX-License-Identifier: GPL-2.0
/*
 * Boost half of the core coordination test: drives <lunar/boost.h> on a
 * kernel thread of its own, lunar_coord_bst, through /proc/lunar_coord_boost,
 * and moves the boost clock with the test hook of core/boost.
 *
 * Commands, one per write:
 *
 *  - "start": start a new test thread (and release the previous one);
 *  - "fifo 0|1": make the test thread SCHED_NORMAL or SCHED_FIFO;
 *  - "grant <kind> <reason>", "drop <kind>": on the test thread, kind is
 *    mvp, vip or rt;
 *  - "ggrant <global> <reason>", "gdrop <global>": global is sched_boost,
 *    input, powersave or game_floor;
 *  - "clear <kind>": lunar_boost_clear_all();
 *  - "advance <us>": lunar_boost_test_advance_us();
 *  - "exit": stop the test thread and wait until it has passed
 *    sched_process_exit; the thread stays referenced, so later grants and
 *    drops reach it.
 *
 * Reads give "tid", "kinds" (of the test thread) and "globals", one per
 * line; tid and kinds are 0 before the first start.
 */

#define pr_fmt(fmt) "lunar_coord_test: " fmt

#include <linux/delay.h>
#include <linux/err.h>
#include <linux/kthread.h>
#include <linux/mutex.h>
#include <linux/proc_fs.h>
#include <linux/sched.h>
#include <linux/sched/task.h>
#include <linux/seq_file.h>
#include <linux/string.h>
#include <linux/uaccess.h>
#include <lunar/boost.h>
#include <lunar/boost_test.h>

#include "coord_boost.h"

#define COORD_BOOST_PROC "lunar_coord_boost"
/* Polls of 1-2 ms for the exit of the test thread. */
#define COORD_BOOST_EXIT_POLLS 5000

static const char *const coord_boost_kinds[LUNAR_BOOST_NR_KINDS] = {
	"mvp",
	"vip",
	"rt",
};

static const char *const coord_boost_globals[LUNAR_BOOST_NR_GLOBALS] = {
	"sched_boost",
	"input",
	"powersave",
	"game_floor",
};

/* Serializes the commands; protects coord_boost_task. */
static DEFINE_MUTEX(coord_boost_lock);
static struct task_struct *coord_boost_task;
static bool coord_boost_running;

static int coord_boost_thread(void *data)
{
	set_current_state(TASK_INTERRUPTIBLE);
	while (!kthread_should_stop()) {
		schedule();
		set_current_state(TASK_INTERRUPTIBLE);
	}
	__set_current_state(TASK_RUNNING);
	return 0;
}

/* Stops the test thread and waits for its exit probe; lock held. */
static int coord_boost_stop(void)
{
	struct task_struct *p = coord_boost_task;
	int i;

	if (!p || !coord_boost_running)
		return -ESRCH;
	kthread_stop(p);
	coord_boost_running = false;
	/* kthread_stop() returns before sched_process_exit; exit_state is later. */
	for (i = 0; i < COORD_BOOST_EXIT_POLLS && !READ_ONCE(p->exit_state);
	     i++)
		usleep_range(1000, 2000);
	return READ_ONCE(p->exit_state) ? 0 : -ETIMEDOUT;
}

/* Starts a new test thread; lock held. */
static int coord_boost_start(void)
{
	struct task_struct *p;

	if (coord_boost_running)
		coord_boost_stop();
	if (coord_boost_task) {
		put_task_struct(coord_boost_task);
		coord_boost_task = NULL;
	}
	p = kthread_run(coord_boost_thread, NULL, "lunar_coord_bst");
	if (IS_ERR(p))
		return PTR_ERR(p);
	get_task_struct(p);
	coord_boost_task = p;
	coord_boost_running = true;
	return 0;
}

/* Runs one command; lock held. */
static int coord_boost_command(const char *line)
{
	struct task_struct *p = coord_boost_task;
	char cmd[16], name[16];
	u32 value = 0;
	int i, n;

	n = sscanf(line, "%15s %15s %u", cmd, name, &value);
	if (n == 1 && !strcmp(cmd, "start"))
		return coord_boost_start();
	if (n == 1 && !strcmp(cmd, "exit"))
		return coord_boost_stop();
	if (sscanf(line, "%15s %u", cmd, &value) == 2) {
		if (!strcmp(cmd, "advance")) {
			lunar_boost_test_advance_us(value);
			return 0;
		}
		if (!strcmp(cmd, "fifo")) {
			if (!p || !coord_boost_running)
				return -ESRCH;
			if (value)
				sched_set_fifo_low(p);
			else
				sched_set_normal(p, 0);
			return 0;
		}
	}
	if (n < 2)
		return -EINVAL;

	if (!strcmp(cmd, "ggrant") || !strcmp(cmd, "gdrop")) {
		i = match_string(coord_boost_globals, LUNAR_BOOST_NR_GLOBALS,
				 name);
		if (i < 0)
			return i;
		if (!strcmp(cmd, "ggrant") && n == 3)
			lunar_boost_global_grant(i, value);
		else if (!strcmp(cmd, "gdrop") && n == 2)
			lunar_boost_global_drop(i);
		else
			return -EINVAL;
		return 0;
	}

	i = match_string(coord_boost_kinds, LUNAR_BOOST_NR_KINDS, name);
	if (i < 0)
		return i;
	if (!strcmp(cmd, "clear") && n == 2) {
		lunar_boost_clear_all(i);
		return 0;
	}
	if (!p)
		return -ESRCH;
	if (!strcmp(cmd, "grant") && n == 3)
		lunar_boost_grant(p, i, value);
	else if (!strcmp(cmd, "drop") && n == 2)
		lunar_boost_drop(p, i);
	else
		return -EINVAL;
	return 0;
}

static ssize_t coord_boost_write(struct file *file, const char __user *ubuf,
				 size_t len, loff_t *pos)
{
	char line[64];
	int ret;

	if (!len || len >= sizeof(line))
		return -EINVAL;
	if (copy_from_user(line, ubuf, len))
		return -EFAULT;
	line[len] = '\0';
	mutex_lock(&coord_boost_lock);
	ret = coord_boost_command(line);
	mutex_unlock(&coord_boost_lock);
	return ret ? ret : len;
}

static int coord_boost_show(struct seq_file *m, void *v)
{
	struct task_struct *p;

	mutex_lock(&coord_boost_lock);
	p = coord_boost_task;
	seq_printf(m, "tid %d\n", p ? p->pid : 0);
	seq_printf(m, "kinds %u\n", p ? lunar_boost_kinds(p) : 0);
	seq_printf(m, "globals %u\n", lunar_boost_globals());
	mutex_unlock(&coord_boost_lock);
	return 0;
}

static int coord_boost_open(struct inode *inode, struct file *file)
{
	return single_open(file, coord_boost_show, NULL);
}

static const struct proc_ops coord_boost_proc_ops = {
	.proc_open = coord_boost_open,
	.proc_read = seq_read,
	.proc_write = coord_boost_write,
	.proc_lseek = seq_lseek,
	.proc_release = single_release,
};

int lunar_coord_boost_init(void)
{
	if (!proc_create(COORD_BOOST_PROC, 0600, NULL, &coord_boost_proc_ops))
		return -ENOMEM;
	return 0;
}
