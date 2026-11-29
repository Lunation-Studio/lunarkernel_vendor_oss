/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Late binding of another module's export (GPL, or a listed EXPORT_SYMBOL
 * one for built-in code) for C features (installed as
 * include/lunar/late_symbol.h by the vendor feature rust/lunar). The C
 * counterpart of the lunar crate's symbol slot.
 *
 * The provider may become live after the caller starts, so the symbol is
 * looked up at start and again from a module notifier at MODULE_STATE_LIVE.
 * The first successful lookup is published once and its module reference is
 * kept until stop, which pins the provider like a module dependency does.
 * Readers of a plain slot take one acquire load inside an RCU read-side
 * section; stop waits for them before it drops the reference.
 *
 * The slot stores the address untyped. The caller casts it to the exact
 * prototype of the export, which is the type kCFI checks at the call.
 *
 * A legacy slot binds an EXPORT_SYMBOL export listed with
 * LUNAR_SYMBOL_GET_ALLOW() through lunar_symbol_get_legacy(); it is built-in
 * only and keeps its reference for the life of the kernel, which needs
 * CONFIG_MODULE_FORCE_UNLOAD=n.
 */
#ifndef _LUNAR_LATE_SYMBOL_H
#define _LUNAR_LATE_SYMBOL_H

#include <linux/build_bug.h>
#include <linux/bug.h>
#include <linux/container_of.h>
#include <linux/kconfig.h>
#include <linux/module.h>
#include <linux/notifier.h>
#include <linux/rcupdate.h>
#include <lunar/symbol_get.h>

struct lunar_late_symbol {
	const char *name;
	void *addr;
	struct notifier_block nb;
	/* Bound through lunar_symbol_get_legacy(); built-in, never stopped. */
	bool legacy;
};

static inline void *lunar_late_symbol_lookup(struct lunar_late_symbol *slot)
{
#ifndef MODULE
	if (slot->legacy)
		return lunar_symbol_get_legacy(slot->name);
#endif
	return __symbol_get(slot->name);
}

static inline void lunar_late_symbol_resolve(struct lunar_late_symbol *slot)
{
	void *addr;

	/* Pairs with the release below; a published symbol needs no lookup. */
	if (smp_load_acquire(&slot->addr))
		return;
	addr = lunar_late_symbol_lookup(slot);
	if (!addr)
		return;
	/* A concurrent lookup won: drop the second reference. */
	if (cmpxchg_release(&slot->addr, NULL, addr))
		__symbol_put(slot->name);
}

static inline int lunar_late_symbol_event(struct notifier_block *nb,
					  unsigned long event, void *data)
{
	if (event == MODULE_STATE_LIVE)
		lunar_late_symbol_resolve(
			container_of(nb, struct lunar_late_symbol, nb));
	return NOTIFY_DONE;
}

/* A static slot for the export named sym, a string literal. */
#define LUNAR_LATE_SYMBOL(var, sym)                                 \
	struct lunar_late_symbol var = {                            \
		.name = sym,                                        \
		.nb = { .notifier_call = lunar_late_symbol_event }, \
	}

/*
 * A static slot for sym, a declared identifier: an EXPORT_SYMBOL export of
 * the module named mod, a string literal, that this built-in object lists
 * for lunar_symbol_get_legacy(). Read it with
 * lunar_late_symbol_get_pinned(); it is never stopped.
 */
#define LUNAR_LATE_SYMBOL_LEGACY(var, sym, mod)                     \
	struct lunar_late_symbol var = {                            \
		.name = #sym,                                       \
		.nb = { .notifier_call = lunar_late_symbol_event }, \
		.legacy = true,                                     \
	};                                                          \
	LUNAR_SYMBOL_GET_ALLOW(sym, mod);                           \
	static_assert(!IS_ENABLED(CONFIG_MODULE_FORCE_UNLOAD),      \
		      "legacy slots pin their provider")

/*
 * Starts watching for the provider and looks it up once. Call once, in
 * process context, before any reader. Returns 0 or a negative errno.
 */
static inline int lunar_late_symbol_start(struct lunar_late_symbol *slot)
{
	int ret = register_module_notifier(&slot->nb);

	if (ret)
		return ret;
	lunar_late_symbol_resolve(slot);
	return 0;
}

/*
 * Stops watching, unpublishes the symbol and drops its reference after all
 * readers have finished. Call once, after a successful start. May sleep.
 */
static inline void lunar_late_symbol_stop(struct lunar_late_symbol *slot)
{
	void *addr;

	/* Callers of lunar_late_symbol_get_pinned() rely on the reference. */
	if (WARN_ON_ONCE(slot->legacy))
		return;
	/* Removal waits for running callbacks, so no lookup races the release. */
	unregister_module_notifier(&slot->nb);
	addr = xchg(&slot->addr, NULL);
	if (!addr)
		return;
	/* Readers call the provider inside RCU; let them finish first. */
	synchronize_rcu();
	__symbol_put(slot->name);
}

/*
 * The published address, or NULL while the provider is absent. Call inside
 * rcu_read_lock() and finish every use of the address before unlocking.
 */
static inline void *lunar_late_symbol_get_rcu(struct lunar_late_symbol *slot)
{
	RCU_LOCKDEP_WARN(!rcu_read_lock_held(),
			 "late symbol read outside rcu_read_lock()");
	/* Pairs with the cmpxchg_release that published the address. */
	return smp_load_acquire(&slot->addr);
}

/*
 * The published address of a legacy slot, or NULL while the provider is
 * absent. Legacy slots are built-in only and never stopped, and the kernel
 * cannot force a module out (CONFIG_MODULE_FORCE_UNLOAD=n), so the module
 * reference lasts as long as the kernel: the address may be called outside
 * RCU, also from code that sleeps. NULL for any other slot.
 */
static inline void *lunar_late_symbol_get_pinned(struct lunar_late_symbol *slot)
{
	if (WARN_ON_ONCE(!slot->legacy))
		return NULL;
	/* Pairs with the cmpxchg_release that published the address. */
	return smp_load_acquire(&slot->addr);
}

#endif /* _LUNAR_LATE_SYMBOL_H */
