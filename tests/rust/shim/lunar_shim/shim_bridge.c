// SPDX-License-Identifier: GPL-2.0
/* Only module-local declarations and the anonymous-page test fixture live here. */
#include <linux/mm.h>
#include <linux/mman.h>
#include <linux/memcontrol.h>
#include <linux/rcupdate.h>
#include <lunar/rust/export.h>
#include "shim_bridge.h"

LUNAR_RUST_EXPORT_GPL_AS(int, lunar_shim_add, shim_add,
			 LUNAR_RUST_PROTO(int a, int b), LUNAR_RUST_ARGS(a, b));
LUNAR_RUST_EXPORT_GPL(int, lunar_shim_apply,
		      LUNAR_RUST_PROTO(lunar_shim_fn callback, int value),
		      LUNAR_RUST_ARGS(callback, value));

/* A module export uses the sample's prefix; lunar_rust_helper_* belongs to vmlinux. */
int lunar_shim_read_int(const int *value)
{
	return READ_ONCE(*value);
}
EXPORT_SYMBOL_GPL(lunar_shim_read_int);

/* Process context with a userspace mm. Returns one referenced, mapped anonymous folio. */
struct folio *lunar_shim_anon_get(unsigned long *address)
{
	struct page *page;
	unsigned long addr;
	long ret;

	addr = vm_mmap(NULL, 0, PAGE_SIZE, PROT_READ | PROT_WRITE,
		       MAP_PRIVATE | MAP_ANONYMOUS, 0);
	if (IS_ERR_VALUE(addr))
		return NULL;
	ret = get_user_pages_unlocked(addr, 1, &page, FOLL_WRITE);
	if (ret != 1) {
		vm_munmap(addr, PAGE_SIZE);
		return NULL;
	}
	*address = addr;
	return page_folio(page);
}

/* Same process/mm as anon_get; caller owns the folio reference and mapping. */
void lunar_shim_anon_put(struct folio *folio, unsigned long address)
{
	vm_munmap(address, PAGE_SIZE);
	folio_put(folio);
}

/* Current process context under RCU; take the reference before leaving that protection. */
struct mem_cgroup *lunar_shim_memcg_get(void)
{
	struct mem_cgroup *memcg;

	rcu_read_lock();
	memcg = mem_cgroup_from_task(current);
	if (memcg)
		css_get(&memcg->css);
	rcu_read_unlock();
	return memcg;
}

/* Caller releases exactly the fixture reference above, after its Rust references are gone. */
void lunar_shim_memcg_put(struct mem_cgroup *memcg)
{
	if (memcg)
		css_put(&memcg->css);
}
