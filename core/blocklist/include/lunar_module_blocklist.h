/* SPDX-License-Identifier: GPL-2.0 */
#ifndef _LINUX_LUNAR_MODULE_BLOCKLIST_H
#define _LINUX_LUNAR_MODULE_BLOCKLIST_H

#include <linux/completion.h>
#include <linux/types.h>

/*
 * Builtin replacements register before userspace starts loading modules.
 * The record, name and callback must remain alive forever (no __init storage
 * or callback). No unregister: these are builtin-only, unexported interfaces.
 * The callback may sleep. It must not load its own blocked name recursively,
 * or form a load cycle with another callback.
 *
 * Private fields below init are owned by the blocklist after registration.
 */
struct lunar_module_blocklist_init {
	const char *name;
	int (*init)(void);
	struct lunar_module_blocklist_init *next;
	struct completion done;
	bool started;
};

bool lunar_module_blocked(const char *name);
int lunar_module_blocklist_register(struct lunar_module_blocklist_init *entry);
/* Called only for a blocked module, in sleepable module-loader context.
 * All concurrent callers wait for the first callback, including on failure.
 * Its return value is logged; the loader still reports success, without retry.
 */
void lunar_module_blocklist_run_init(const char *name);

#endif /* _LINUX_LUNAR_MODULE_BLOCKLIST_H */
