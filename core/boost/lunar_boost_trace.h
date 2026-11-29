/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Tracepoints of core/boost: lunar:lunar_boost_grant on every grant (also
 * of a kind already held, whose reason may have changed) and
 * lunar:lunar_boost_drop when a held kind ends. kind is enum
 * lunar_boost_kind, or enum lunar_boost_global with global=1; old and new
 * are the kinds held before and after. A global boost has pid=-1,
 * tgid=-1 and an empty comm.
 */
#undef TRACE_SYSTEM
#define TRACE_SYSTEM lunar

#if !defined(_LUNAR_BOOST_TRACE_H) || defined(TRACE_HEADER_MULTI_READ)
#define _LUNAR_BOOST_TRACE_H

#include <linux/sched.h>
#include <linux/string.h>
#include <linux/tracepoint.h>

// clang-format off: the trace macros read as a table; clang-format would flatten them
TRACE_EVENT(lunar_boost_grant,
	    TP_PROTO(const struct task_struct *p, u32 kind, u32 reason,
		     u32 old, u32 new),

	TP_ARGS(p, kind, reason, old, new),

	TP_STRUCT__entry(
		__field(u8, global)
		__field(s32, pid)
		__field(s32, tgid)
		__field(u32, kind)
		__field(u32, reason)
		__field(u32, old)
		__field(u32, new)
		__array(char, comm, 16)
	),

	TP_fast_assign(
		__entry->global = !p;
		__entry->pid = p ? p->pid : -1;
		__entry->tgid = p ? p->tgid : -1;
		__entry->kind = kind;
		__entry->reason = reason;
		__entry->old = old;
		__entry->new = new;
		if (p)
			strscpy(__entry->comm, p->comm, sizeof(__entry->comm));
		else
			memset(__entry->comm, 0, sizeof(__entry->comm));
	),

	TP_printk("global=%u pid=%d tgid=%d kind=%u reason=%u old=%u new=%u comm=%s",
		  __entry->global, __entry->pid, __entry->tgid, __entry->kind,
		  __entry->reason, __entry->old, __entry->new, __entry->comm)
);

TRACE_EVENT(lunar_boost_drop,
	    TP_PROTO(const struct task_struct *p, u32 kind, u32 old, u32 new),

	TP_ARGS(p, kind, old, new),

	TP_STRUCT__entry(
		__field(u8, global)
		__field(s32, pid)
		__field(s32, tgid)
		__field(u32, kind)
		__field(u32, old)
		__field(u32, new)
		__array(char, comm, 16)
	),

	TP_fast_assign(
		__entry->global = !p;
		__entry->pid = p ? p->pid : -1;
		__entry->tgid = p ? p->tgid : -1;
		__entry->kind = kind;
		__entry->old = old;
		__entry->new = new;
		if (p)
			strscpy(__entry->comm, p->comm, sizeof(__entry->comm));
		else
			memset(__entry->comm, 0, sizeof(__entry->comm));
	),

	TP_printk("global=%u pid=%d tgid=%d kind=%u old=%u new=%u comm=%s",
		  __entry->global, __entry->pid, __entry->tgid, __entry->kind,
		  __entry->old, __entry->new, __entry->comm)
);
// clang-format on

#endif /* _LUNAR_BOOST_TRACE_H */

#undef TRACE_INCLUDE_PATH
#define TRACE_INCLUDE_PATH .
#undef TRACE_INCLUDE_FILE
#define TRACE_INCLUDE_FILE lunar_boost_trace

#include <trace/define_trace.h>
