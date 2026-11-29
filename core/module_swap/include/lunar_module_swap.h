/* SPDX-License-Identifier: GPL-2.0 */
#ifndef _LINUX_LUNAR_MODULE_SWAP_H
#define _LINUX_LUNAR_MODULE_SWAP_H

#include <linux/types.h>

bool lunar_module_swap_has(const char *name);
void *lunar_module_swap(const char *name, const void *image, unsigned long len,
			int flags, unsigned long *swap_len);

#endif /* _LINUX_LUNAR_MODULE_SWAP_H */
