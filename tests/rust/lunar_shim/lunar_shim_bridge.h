/* SPDX-License-Identifier: GPL-2.0 */
/* Declarations for the local C and Rust boundary. */
#ifndef LUNAR_TESTS_RUST_LUNAR_SHIM_LUNAR_SHIM_BRIDGE_H
#define LUNAR_TESTS_RUST_LUNAR_SHIM_LUNAR_SHIM_BRIDGE_H

struct folio;
struct mem_cgroup;

int lunar_shim_read_int(const int *value);
struct folio *lunar_shim_anon_get(unsigned long *address);
void lunar_shim_anon_put(struct folio *folio, unsigned long address);
struct mem_cgroup *lunar_shim_memcg_get(void);
void lunar_shim_memcg_put(struct mem_cgroup *memcg);

#endif
