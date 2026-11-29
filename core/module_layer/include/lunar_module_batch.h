/* SPDX-License-Identifier: GPL-2.0 */
/*
 * LunarKernel module layer: the in-kernel batch loader (lunar/core/module_layer).
 */
#ifndef _LINUX_LUNAR_MODULE_BATCH_H
#define _LINUX_LUNAR_MODULE_BATCH_H

struct file;

/* kernel/module/main.c: finit_module() without flags, parameters as a kernel string */
int lunar_module_load_file(struct file *f, const char *kargs);

/*
 * Load every module named in /lib/modules/lunar_batch.load, in order, once per boot. Failures are
 * logged and skipped. Returns the number of modules that failed, or a negative errno when the list
 * could not be read or the batch already ran.
 */
int lunar_module_batch_run(void);

/*
 * kernel/module/main.c asks this before the version checks of a load: true means a name that is
 * already loaded returns -EEXIST before the checks (lunar_module_batch.dup_first, default on).
 */
bool lunar_module_dup_first(void);

#endif /* _LINUX_LUNAR_MODULE_BATCH_H */
