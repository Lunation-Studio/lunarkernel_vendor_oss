/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Tracepoint of core/ctx: lunar:lunar_ctx_change, emitted when a fact of a
 * task or process changes. kind: 1 thread group, 2 process group, 3 entered
 * top-app, 4 left top-app, 5 frozen, 6 thawed, 7 name marks, 8 hints.
 */
#undef TRACE_SYSTEM
#define TRACE_SYSTEM lunar

#if !defined(_LUNAR_CTX_TRACE_H) || defined(TRACE_HEADER_MULTI_READ)
#define _LUNAR_CTX_TRACE_H

#include <linux/sched.h>
#include <linux/string.h>
#include <linux/tracepoint.h>

// clang-format off: the trace macros read as a table; clang-format would flatten them
TRACE_EVENT(lunar_ctx_change,
	    TP_PROTO(const struct task_struct *p, u32 kind, u32 old, u32 new),

	TP_ARGS(p, kind, old, new),

	TP_STRUCT__entry(
		__field(s32, pid)
		__field(s32, tgid)
		__field(u32, kind)
		__field(u32, old)
		__field(u32, new)
		__array(char, comm, 16)
	),

	TP_fast_assign(
		__entry->pid = p->pid;
		__entry->tgid = p->tgid;
		__entry->kind = kind;
		__entry->old = old;
		__entry->new = new;
		strscpy(__entry->comm, p->comm, sizeof(__entry->comm));
	),

	TP_printk("pid=%d tgid=%d kind=%u old=%u new=%u comm=%s",
		  __entry->pid, __entry->tgid, __entry->kind, __entry->old,
		  __entry->new, __entry->comm)
);
// clang-format on

#endif /* _LUNAR_CTX_TRACE_H */

#undef TRACE_INCLUDE_PATH
#define TRACE_INCLUDE_PATH .
#undef TRACE_INCLUDE_FILE
#define TRACE_INCLUDE_FILE lunar_ctx_trace

#include <trace/define_trace.h>
