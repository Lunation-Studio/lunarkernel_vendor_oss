// SPDX-License-Identifier: GPL-2.0
/* Isolate new complete header types from legacy helpers' DWARF and export CRCs. */
#include <linux/export.h>
#include <linux/fs.h>
#include <linux/pagemap.h>
#include <linux/tracepoint.h>
#include <linux/version.h>

#include "hooks.h"

void lunar_rust_helper_tracepoint_synchronize_unregister(void)
{
	tracepoint_synchronize_unregister();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_tracepoint_synchronize_unregister);

void lunar_rust_helper_hook_warn_null(const char *hook)
{
	WARN_ONCE(1, "lunar: NULL required argument in %s\n", hook);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_hook_warn_null);

void lunar_rust_helper_ra_store_readaround(unsigned long *start,
					   unsigned int *size,
					   unsigned int *async_size,
					   unsigned long s, unsigned int n,
					   unsigned int a)
{
	*start = s;
	*size = n;
	*async_size = a;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ra_store_readaround);

void lunar_rust_helper_ra_clear_order(struct file_ra_state *ra)
{
#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
	DEFINE_RA_MMAP_MISS(ra);

	ra_mmap_miss->order = 0;
#else
	ra->order = 0;
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ra_clear_order);
