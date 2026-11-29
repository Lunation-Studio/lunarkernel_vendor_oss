/* SPDX-License-Identifier: GPL-2.0 */
/*
 * C side of lunar::vendor_hook: lets a Rust module attach to Android vendor
 * hooks (installed as include/linux/lunar_rust_vh.h by the vendor feature
 * rust/lunar).
 *
 * register_trace_<hook>() is a static inline in the hook header, so Rust cannot
 * call it, and a probe written in Rust would have to repeat the exact C
 * prototype for kCFI by hand. Instead the module carries a small C file:
 *
 *	#include <trace/hooks/mm.h>
 *	#include <linux/lunar_rust_vh.h>
 *
 *	LUNAR_RUST_VH(android_vh_meminfo_proc_show,
 *		      TP_PROTO(void *data, struct seq_file *m), TP_ARGS(data, m));
 *	LUNAR_RUST_RVH(android_rvh_meminfo_proc_show,
 *		       TP_PROTO(void *data, struct seq_file *m), TP_ARGS(data, m));
 *
 * proto is the hook's TP_PROTO with "void *data" in front, args its TP_ARGS
 * with "data" in front. Each line defines a C probe with that prototype (the
 * tracepoint calls it indirectly, so clang computes its kCFI type from the
 * real prototype) that calls lunar_rust_vh_<hook>() directly, which the Rust
 * side defines with lunar::vendor_hook! or lunar::restricted_vendor_hook!.
 * The Rust types must match proto. The build repository's object-DWARF
 * signature check verifies the pair before stripping; see docs/design.md,
 * module static checks. Rust c_void pointees produce a wildcard note.
 *
 * LUNAR_RUST_VH also defines lunar_rust_vh_<hook>_register(void *data) and
 * lunar_rust_vh_<hook>_unregister(void *data); unregister waits until no CPU
 * can still be inside the probe.
 *
 * The global symbols are named after the hook, so two pieces of code that can
 * be built into the same vmlinux (two features in builtin mode) cannot both
 * use LUNAR_RUST_VH for one hook. LUNAR_RUST_VH_AS(id, hook, proto, args) and
 * LUNAR_RUST_RVH_AS name them lunar_rust_vh_<id>* instead; the Rust side then
 * writes "android_vh_foo as id" (see lunar::vendor_hook!).
 *
 * LUNAR_RUST_RVH (restricted hooks, android_rvh_*) only defines
 * lunar_rust_vh_<hook>_register(void *data): a restricted hook cannot be
 * unregistered. ACK android16-6.12-2026-03_r73 kernel/tracepoint.c:839-861
 * permits at most two probes; include/trace/hooks/vendor_hooks.h:38-49 calls
 * both in registration order, so later probes may overwrite earlier outputs.
 * Late registrations must use NULL data (kernel/tracepoint.c:897-898).
 * After a successful registration the module takes a
 * reference on itself and can no longer be unloaded. That reference does not
 * help when the module's init fails afterwards, because a failed init frees
 * the module regardless and the hook would then call freed code: registering
 * a restricted hook must be the last step of init that can fail.
 */

#ifndef _LINUX_LUNAR_RUST_VH_H
#define _LINUX_LUNAR_RUST_VH_H

#include <linux/module.h>
#include <linux/tracepoint.h>

#define LUNAR_RUST_VH_AS(id, name, proto, args)                               \
	void lunar_rust_vh_##id(proto);                                       \
	int lunar_rust_vh_##id##_register(void *data);                        \
	void lunar_rust_vh_##id##_unregister(void *data);                     \
	static void lunar_rust_vh_probe_##id(proto)                           \
	{                                                                     \
		lunar_rust_vh_##id(args);                                     \
	}                                                                     \
	int lunar_rust_vh_##id##_register(void *data)                         \
	{                                                                     \
		return register_trace_##name(lunar_rust_vh_probe_##id, data); \
	}                                                                     \
	void lunar_rust_vh_##id##_unregister(void *data)                      \
	{                                                                     \
		unregister_trace_##name(lunar_rust_vh_probe_##id, data);      \
		tracepoint_synchronize_unregister();                          \
	}

/* Exact C prototype is required by musttail. The probe retains its stock kCFI
 * entry but has no live frame at the Rust call site, even with sibling calls
 * otherwise disabled by the kernel. Use only where stack capture needs it.
 */
#define LUNAR_RUST_VH_TAIL_AS(id, name, proto, args)                       \
	void lunar_rust_vh_##id(proto);                                    \
	static void lunar_rust_vh_probe_##id(proto)                        \
	{                                                                  \
		__attribute__((musttail)) return lunar_rust_vh_##id(args); \
	}

#define LUNAR_RUST_RVH_AS(id, name, proto, args)                               \
	void lunar_rust_vh_##id(proto);                                        \
	int lunar_rust_vh_##id##_register(void *data);                         \
	static void lunar_rust_vh_probe_##id(proto)                            \
	{                                                                      \
		lunar_rust_vh_##id(args);                                      \
	}                                                                      \
	int lunar_rust_vh_##id##_register(void *data)                          \
	{                                                                      \
		int ret =                                                      \
			register_trace_##name(lunar_rust_vh_probe_##id, data); \
		if (!ret)                                                      \
			__module_get(THIS_MODULE);                             \
		return ret;                                                    \
	}

#define LUNAR_RUST_VH(name, proto, args) \
	LUNAR_RUST_VH_AS(name, name, PARAMS(proto), PARAMS(args))

#define LUNAR_RUST_RVH(name, proto, args) \
	LUNAR_RUST_RVH_AS(name, name, PARAMS(proto), PARAMS(args))

#endif /* _LINUX_LUNAR_RUST_VH_H */
