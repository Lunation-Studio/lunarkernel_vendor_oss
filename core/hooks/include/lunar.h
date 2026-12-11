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

#define LUNAR_HOOKS_API 2

struct block_device;
struct folio;

/*
 * API 2. swap_writepage_bdev_sync() (mm/page_io.c), for a synchronous swap
 * device: the folio is under writeback and unlocked, its stack bio is set up
 * and not submitted; sector is the bio's sector plus get_start_sect(bdev), as
 * for android_rvh_swap_read_folio_bdev_sync. A handler that stores the folio
 * itself sets *handled and *err (0 or a negative errno); the bio is then not
 * submitted, and a nonzero *err fails the write as a bio error would. A
 * handler that leaves *handled false leaves *err alone, and a handler that
 * finds *handled already set (another probe took the write) leaves the call
 * alone. May sleep.
 */
DECLARE_RESTRICTED_HOOK(lunar_rvh_swap_write_direct,
			TP_PROTO(struct block_device *bdev, sector_t sector,
				 struct folio *folio, int *err, bool *handled),
			TP_ARGS(bdev, sector, folio, err, handled), 1);

#endif

#include <trace/define_trace.h>
