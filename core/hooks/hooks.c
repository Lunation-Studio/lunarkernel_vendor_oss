// SPDX-License-Identifier: GPL-2.0
/*
 * Defines the tracepoints of include/trace/hooks/lunar.h.
 * Add EXPORT_TRACEPOINT_SYMBOL_GPL(<hook>) for every hook that features built
 * as modules have to attach to.
 */

#define CREATE_TRACE_POINTS
#include <trace/hooks/vendor_hooks.h>
#include <linux/tracepoint.h>

#include <trace/hooks/lunar.h>
