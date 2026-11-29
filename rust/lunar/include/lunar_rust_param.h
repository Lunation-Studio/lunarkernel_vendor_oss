/* SPDX-License-Identifier: GPL-2.0 */
/* Module-local parameter bridges. IDs must include the feature prefix for builtins. */
#ifndef _LINUX_LUNAR_RUST_PARAM_H
#define _LINUX_LUNAR_RUST_PARAM_H

#include <linux/moduleparam.h>

#define __LUNAR_PARAM_TYPE_bool bool
#define __LUNAR_PARAM_TYPE_int int
#define __LUNAR_PARAM_TYPE_uint unsigned int
#define __LUNAR_PARAM_TYPE_long long
#define __LUNAR_PARAM_TYPE_ulong unsigned long
#define __LUNAR_PARAM_TYPE_charp char *

/* Descriptions remain separate MODULE_PARM_DESC lines, preserving modinfo exactly. */
/* Unexported dotted asm labels cannot be supplied by ordinary C identifiers. */
#define LUNAR_RUST_PARAM(type, name, id, value, perm)       \
	__LUNAR_PARAM_TYPE_##type id = value;               \
	const char lunar_rust_param_##id##__##type __asm__( \
		"lunar_rust_param." #id "." #type) = 0;     \
	module_param_named(name, id, type, perm)

/* Kernel parameter code supplies the lock, the terminated input, and the output page. */
#define LUNAR_RUST_PARAM_CB(id, name, perm)                                  \
	int lunar_rust_param_##id##_set(const char *value);                  \
	int lunar_rust_param_##id##_get(char *buf);                          \
	static int lunar_rust_param_##id##_c_set(                            \
		const char *value, const struct kernel_param *kp)            \
	{                                                                    \
		return lunar_rust_param_##id##_set(value);                   \
	}                                                                    \
	static int lunar_rust_param_##id##_c_get(                            \
		char *buf, const struct kernel_param *kp)                    \
	{                                                                    \
		return lunar_rust_param_##id##_get(buf);                     \
	}                                                                    \
	static const struct kernel_param_ops lunar_rust_param_##id##_ops = { \
		.set = lunar_rust_param_##id##_c_set,                        \
		.get = lunar_rust_param_##id##_c_get,                        \
	};                                                                   \
	module_param_cb(name, &lunar_rust_param_##id##_ops, NULL, perm)

#endif /* _LINUX_LUNAR_RUST_PARAM_H */
