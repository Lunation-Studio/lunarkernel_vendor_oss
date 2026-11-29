/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Cgroup queries of the lunar crate for C callers (installed as
 * include/lunar/rust_cgroup.h by the vendor feature rust/lunar).
 */
#ifndef _LUNAR_RUST_CGROUP_H
#define _LUNAR_RUST_CGROUP_H

#include <linux/types.h>

/*
 * Whether the last component of the current task's cpuset cgroup path equals
 * name, or starts with it when prefix is true. Returns 1 or 0 from a lockless
 * cache, or -EAGAIN when the cache cannot answer: the cgroup is nested below a
 * top-level cpuset, name is empty or at least 24 bytes long, or the kernel is
 * 6.15 or later. The caller then reads the name itself. The root cpuset has an
 * empty last component. Any context, no caller-held lock; does not sleep.
 */
int lunar_rust_helper_shim_cpuset_name_match(const char *name, bool prefix);

#endif /* _LUNAR_RUST_CGROUP_H */
