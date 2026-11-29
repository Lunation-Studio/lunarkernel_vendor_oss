/* SPDX-License-Identifier: GPL-2.0 */
/* Public symbols and CRCs come from C; the implementation is a direct Rust call. */
#ifndef _LINUX_LUNAR_RUST_EXPORT_H
#define _LINUX_LUNAR_RUST_EXPORT_H

#include <linux/export.h>
#include <linux/version.h>

/* Protect comma-containing prototypes/arguments while forwarding through macros. */
#define LUNAR_RUST_PROTO(...) __VA_ARGS__
#define LUNAR_RUST_ARGS(...) __VA_ARGS__
#define __LUNAR_EXPORT_PARAMS(...) __VA_ARGS__

/* The used, local pointer preserves the wrapper/id pairing in object DWARF, including AS. */
#define __LUNAR_RUST_EXPORT(ret, name, id, proto, args)      \
	ret lunar_rust_export_##id(proto);                   \
	ret name(proto);                                     \
	ret name(proto)                                      \
	{                                                    \
		return lunar_rust_export_##id(args);         \
	}                                                    \
	typedef typeof(&name) lunar_rust_export_type_##name; \
	static lunar_rust_export_type_##name const __used    \
		lunar_rust_export_pair_##id = &name

#define LUNAR_RUST_EXPORT_AS(ret, name, id, proto, args)                 \
	__LUNAR_RUST_EXPORT(ret, name, id, __LUNAR_EXPORT_PARAMS(proto), \
			    __LUNAR_EXPORT_PARAMS(args));                \
	EXPORT_SYMBOL(name)
#define LUNAR_RUST_EXPORT_GPL_AS(ret, name, id, proto, args)             \
	__LUNAR_RUST_EXPORT(ret, name, id, __LUNAR_EXPORT_PARAMS(proto), \
			    __LUNAR_EXPORT_PARAMS(args));                \
	EXPORT_SYMBOL_GPL(name)
#define LUNAR_RUST_EXPORT(ret, name, proto, args)                           \
	LUNAR_RUST_EXPORT_AS(ret, name, name, __LUNAR_EXPORT_PARAMS(proto), \
			     __LUNAR_EXPORT_PARAMS(args))
#define LUNAR_RUST_EXPORT_GPL(ret, name, proto, args)          \
	LUNAR_RUST_EXPORT_GPL_AS(ret, name, name,              \
				 __LUNAR_EXPORT_PARAMS(proto), \
				 __LUNAR_EXPORT_PARAMS(args))

/* Namespace is an identifier on both branches; 6.18's kernel macro needs a string. */
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
#define __LUNAR_EXPORT_NS(name, ns) EXPORT_SYMBOL_NS(name, #ns)
#define __LUNAR_EXPORT_GPL_NS(name, ns) EXPORT_SYMBOL_NS_GPL(name, #ns)
#else
#define __LUNAR_EXPORT_NS(name, ns) EXPORT_SYMBOL_NS(name, ns)
#define __LUNAR_EXPORT_GPL_NS(name, ns) EXPORT_SYMBOL_NS_GPL(name, ns)
#endif
#define LUNAR_RUST_EXPORT_NS_AS(ret, name, id, proto, args, ns)          \
	__LUNAR_RUST_EXPORT(ret, name, id, __LUNAR_EXPORT_PARAMS(proto), \
			    __LUNAR_EXPORT_PARAMS(args));                \
	__LUNAR_EXPORT_NS(name, ns)
#define LUNAR_RUST_EXPORT_GPL_NS_AS(ret, name, id, proto, args, ns)      \
	__LUNAR_RUST_EXPORT(ret, name, id, __LUNAR_EXPORT_PARAMS(proto), \
			    __LUNAR_EXPORT_PARAMS(args));                \
	__LUNAR_EXPORT_GPL_NS(name, ns)
#define LUNAR_RUST_EXPORT_NS(ret, name, proto, args, ns)                       \
	LUNAR_RUST_EXPORT_NS_AS(ret, name, name, __LUNAR_EXPORT_PARAMS(proto), \
				__LUNAR_EXPORT_PARAMS(args), ns)
#define LUNAR_RUST_EXPORT_GPL_NS(ret, name, proto, args, ns)      \
	LUNAR_RUST_EXPORT_GPL_NS_AS(ret, name, name,              \
				    __LUNAR_EXPORT_PARAMS(proto), \
				    __LUNAR_EXPORT_PARAMS(args), ns)

/* Only scalar tokens with a matching Rust accessor are accepted (no pointers/typedefs). */
#define __LUNAR_EXPORT_VAR_TYPE_bool bool
#define __LUNAR_EXPORT_VAR_TYPE_int int
#define __LUNAR_EXPORT_VAR_TYPE_uint unsigned int
#define __LUNAR_EXPORT_VAR_TYPE_long long
#define __LUNAR_EXPORT_VAR_TYPE_ulong unsigned long

#define __LUNAR_RUST_EXPORT_VAR(type, name, id, value)           \
	__LUNAR_EXPORT_VAR_TYPE_##type name = value;             \
	const char lunar_rust_export_var_##id##__##type __asm__( \
		"lunar_rust_export_var." #id "." #type) = 0;     \
	extern typeof(name) lunar_rust_export_var_##id __alias(name)
#define LUNAR_RUST_EXPORT_VAR_AS(type, name, id, value) \
	__LUNAR_RUST_EXPORT_VAR(type, name, id, value); \
	EXPORT_SYMBOL(name)
#define LUNAR_RUST_EXPORT_VAR_GPL_AS(type, name, id, value) \
	__LUNAR_RUST_EXPORT_VAR(type, name, id, value);     \
	EXPORT_SYMBOL_GPL(name)
#define LUNAR_RUST_EXPORT_VAR(type, name, value) \
	LUNAR_RUST_EXPORT_VAR_AS(type, name, name, value)
#define LUNAR_RUST_EXPORT_VAR_GPL(type, name, value) \
	LUNAR_RUST_EXPORT_VAR_GPL_AS(type, name, name, value)
#define LUNAR_RUST_EXPORT_VAR_NS_AS(type, name, id, value, ns) \
	__LUNAR_RUST_EXPORT_VAR(type, name, id, value);        \
	__LUNAR_EXPORT_NS(name, ns)
#define LUNAR_RUST_EXPORT_VAR_GPL_NS_AS(type, name, id, value, ns) \
	__LUNAR_RUST_EXPORT_VAR(type, name, id, value);            \
	__LUNAR_EXPORT_GPL_NS(name, ns)
#define LUNAR_RUST_EXPORT_VAR_NS(type, name, value, ns) \
	LUNAR_RUST_EXPORT_VAR_NS_AS(type, name, name, value, ns)
#define LUNAR_RUST_EXPORT_VAR_GPL_NS(type, name, value, ns) \
	LUNAR_RUST_EXPORT_VAR_GPL_NS_AS(type, name, name, value, ns)

#endif /* _LINUX_LUNAR_RUST_EXPORT_H */
