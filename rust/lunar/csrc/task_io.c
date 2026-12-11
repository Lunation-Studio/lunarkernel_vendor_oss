// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/compiler.h>
#include <linux/export.h>
#include <linux/sched.h>
#include <linux/sched/signal.h>
#include <linux/seqlock.h>
#include <linux/string.h>

#include "task_io.h"

static void task_io_add(struct task_io_accounting *out,
			const struct task_io_accounting *acct)
{
#ifdef CONFIG_TASK_XACCT
	out->rchar += READ_ONCE(acct->rchar);
	out->wchar += READ_ONCE(acct->wchar);
	out->syscr += READ_ONCE(acct->syscr);
	out->syscw += READ_ONCE(acct->syscw);
#endif
#ifdef CONFIG_TASK_IO_ACCOUNTING
	out->read_bytes += READ_ONCE(acct->read_bytes);
	out->write_bytes += READ_ONCE(acct->write_bytes);
	out->cancelled_write_bytes += READ_ONCE(acct->cancelled_write_bytes);
#endif
}

void lunar_rust_helper_task_io(struct task_struct *p,
			       struct task_io_accounting *out)
{
	struct signal_struct *signal = p->signal;
	struct task_struct *thread;
	unsigned long flags;
	int seq = 1;

	do {
		seq++;
		flags = read_seqbegin_or_lock_irqsave(&signal->stats_lock,
						      &seq);
		memset(out, 0, sizeof(*out));
		task_io_add(out, &signal->ioac);
		__for_each_thread(signal, thread)
			task_io_add(out, &thread->ioac);
	} while (need_seqretry(&signal->stats_lock, seq));
	done_seqretry_irqrestore(&signal->stats_lock, seq, flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_io);

char lunar_rust_helper_task_state_char(struct task_struct *p)
{
	return task_state_to_char(p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_state_char);
