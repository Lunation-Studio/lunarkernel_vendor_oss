/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Link-time list of the module exports that built-in code may bind although
 * they are EXPORT_SYMBOL, not EXPORT_SYMBOL_GPL (installed as
 * include/lunar/symbol_get.h by the vendor feature rust/lunar, whose kernel
 * patch adds lunar_symbol_get_legacy()). Each entry names the symbol and the
 * module that must export it, is a reviewed exception, and is declared in
 * the feature's manifest; the build compares the section with those
 * declarations.
 */
#ifndef _LUNAR_SYMBOL_GET_H
#define _LUNAR_SYMBOL_GET_H

#include <linux/build_bug.h>
#include <linux/compiler.h>

struct lunar_symbol_get_allow {
	const char *name;
	const char *module;
};

#ifndef MODULE
/*
 * Lists sym, a declared identifier, as an export of the module named mod, a
 * string literal. Built-in code only.
 */
// clang-format off: one attribute per line reads better than the wrapped call
#define LUNAR_SYMBOL_GET_ALLOW(sym, mod)					\
	/* checkpatch: allow SIZEOF_ADDRESS: it only requires a declaration */	\
	static_assert(sizeof(&(sym)) != 0, #sym " must be declared");		\
	static const struct lunar_symbol_get_allow				\
		__lunar_symbol_get_allow_##sym __used				\
		__aligned(sizeof(void *))					\
		__section(".lunar_symbol_get_allow") = {			\
			.name = #sym,						\
			.module = "" mod "",					\
		}
// clang-format on

/*
 * Like symbol_get(), and also returns an EXPORT_SYMBOL export of a module
 * when a built-in object listed the name for that module with
 * LUNAR_SYMBOL_GET_ALLOW(). A listed EXPORT_SYMBOL_GPL export of that
 * module is returned too. Every name that is not listed returns NULL, GPL
 * exports included, and so do exports of the kernel itself, of another
 * module and of a proprietary module. Takes a module reference; release it with
 * __symbol_put(). Process context.
 */
void *lunar_symbol_get_legacy(const char *symbol);
#else
/* checkpatch: allow MACRO_ARG_UNUSED: a module build fails on every use */
#define LUNAR_SYMBOL_GET_ALLOW(sym, mod) \
	static_assert(0, "LUNAR_SYMBOL_GET_ALLOW is for built-in code only")
#endif

#endif /* _LUNAR_SYMBOL_GET_H */
