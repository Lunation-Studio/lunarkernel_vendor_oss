/* SPDX-License-Identifier: GPL-2.0 */

/*
 * LunarKernel vendor hooks. Hooks are append-only: never change the name or
 * the prototype of a released hook, and raise LUNAR_HOOKS_API with every batch
 * of new hooks.
 *
 * Like the Android hook headers, this file has no include guard of its own:
 * trace headers are read twice when CREATE_TRACE_POINTS is defined.
 */

#undef TRACE_SYSTEM
#define TRACE_SYSTEM lunar

#undef TRACE_INCLUDE_PATH
// clang-format off: the include path is used as written; clang-format would space out the slash
/* checkpatch: allow SPACING: Trace macros stringify this path. */
#define TRACE_INCLUDE_PATH trace/hooks
// clang-format on

#if !defined(_TRACE_HOOK_LUNAR_H) || defined(TRACE_HEADER_MULTI_READ)
#define _TRACE_HOOK_LUNAR_H

#include <trace/hooks/vendor_hooks.h>

#define LUNAR_HOOKS_API 1

#endif

#include <trace/define_trace.h>
