/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Tracepoint of core/state: lunar:lunar_state_change, emitted when the raw
 * value of a topic changes (stable=0) and when the stable value changes,
 * right before the subscribers run (stable=1).
 */
#undef TRACE_SYSTEM
#define TRACE_SYSTEM lunar

#if !defined(_LUNAR_STATE_TRACE_H) || defined(TRACE_HEADER_MULTI_READ)
#define _LUNAR_STATE_TRACE_H

#include <linux/string.h>
#include <linux/tracepoint.h>

// clang-format off: the trace macros read as a table; clang-format would flatten them
TRACE_EVENT(lunar_state_change,
	    TP_PROTO(u32 topic, u32 stable, u64 value, u64 prev, const char *source),

	TP_ARGS(topic, stable, value, prev, source),

	TP_STRUCT__entry(
		__field(u32, topic)
		__field(u32, stable)
		__field(u64, value)
		__field(u64, prev)
		__array(char, source, 16)
	),

	TP_fast_assign(
		__entry->topic = topic;
		__entry->stable = stable;
		__entry->value = value;
		__entry->prev = prev;
		strscpy(__entry->source, source, sizeof(__entry->source));
	),

	TP_printk("topic=%u stable=%u value=%llu prev=%llu source=%s",
		  __entry->topic, __entry->stable, __entry->value,
		  __entry->prev, __entry->source)
);
// clang-format on

#endif /* _LUNAR_STATE_TRACE_H */

#undef TRACE_INCLUDE_PATH
#define TRACE_INCLUDE_PATH .
#undef TRACE_INCLUDE_FILE
#define TRACE_INCLUDE_FILE lunar_state_trace

#include <trace/define_trace.h>
