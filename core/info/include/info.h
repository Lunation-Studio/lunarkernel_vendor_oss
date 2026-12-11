/* SPDX-License-Identifier: GPL-2.0 */
/*
 * /sys/kernel/lunar, created by core/info. Features that add directories
 * below it take the kobject from here instead of creating their own.
 */
#ifndef LUNAR_INFO_H
#define LUNAR_INFO_H

struct kobject;

/*
 * The /sys/kernel/lunar kobject, or NULL before core/info's init or when
 * it failed. Built-in callers only; the reference stays with core/info.
 */
struct kobject *lunar_info_kobj(void);

#endif /* LUNAR_INFO_H */
