# backport/mm/memcg_fixes

Mainline memory cgroup fixes. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>主线内存 cgroup 修复，适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，只提供补丁，不含目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [a75ffa26122b](https://git.kernel.org/torvalds/c/a75ffa26122b) | memcg, oom: do not bypass oom killer for dying tasks | yes<br><sub>是</sub> | — |
| [6b0d1083364f](https://git.kernel.org/torvalds/c/6b0d1083364f) | memcg: bypass the reclaim and oom killer for dying tasks once oom_reaper is done | yes<br><sub>是</sub> | — |
| [915a4022b591](https://git.kernel.org/torvalds/c/915a4022b591) | mm/mglru: update MG-LRU proactive reclaim statistics only to memcg | yes<br><sub>是</sub> | — |
| [260d70819c37](https://git.kernel.org/torvalds/c/260d70819c37) | mm/shrinker: fix refcount leak in shrink_slab_memcg() | yes<br><sub>是</sub> | — |
| [d885a076d7a7](https://git.kernel.org/torvalds/c/d885a076d7a7) | mm/memcontrol: fix reclaim_options leak in try_charge_memcg() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [8817005efbdf](https://git.kernel.org/torvalds/c/8817005efbdf) | cgroup/rstat: validate cpu before css_rstat_cpu() access | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [74183a956dec](https://git.kernel.org/torvalds/c/74183a956dec) | mm: memcg: reset oom_group in css_reset | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [0beeaf14e7b9](https://git.kernel.org/torvalds/c/0beeaf14e7b9) | memcg: bail out memory.high when memcg is dying | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [e13f634f50d5](https://git.kernel.org/torvalds/c/e13f634f50d5) | memcg: bail out memory.max when memcg is dying | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [10228e0a5123](https://git.kernel.org/torvalds/c/10228e0a5123) | memcg-v1: bail out reclaim when memcg is dying | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [757dd8193f6c](https://git.kernel.org/torvalds/c/757dd8193f6c) | memcg: bail out proactive reclaim when memcg is dying | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [466dd08cdc93](https://git.kernel.org/torvalds/c/466dd08cdc93) | mm: memcg-v1: account vmpressure event allocations | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [48863da10ba1](https://git.kernel.org/torvalds/c/48863da10ba1) | mm: memcg: release the css reference when a stock slot empties | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [30a397468e10](https://git.kernel.org/torvalds/c/30a397468e10) | mm/memcontrol: publish null pointer before dropping css reference | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3307103acd47](https://git.kernel.org/torvalds/c/3307103acd47) | memcg: acquire peaks_lock when reading memory.peak | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [8e7caac55a6f](https://git.kernel.org/torvalds/c/8e7caac55a6f) | mm, memcg: fix memory.peak reset clobbering other fds' watermark | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [79a031583ca5](https://git.kernel.org/torvalds/c/79a031583ca5) | mm: list_lru: fix set_shrinker_bit() call during race with cgroup deletion | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出补丁上下文调整的补丁，都带有一行 `[lunar: …]` 标注。</sub>

- 6b0d1083364f (6.12): Use ACK test_bit() on oom_mm->flags because mm_flags_test() is unavailable, preserving the existing charge and accounting paths.<br>
  <sub>6b0d1083364f（6.12）因 `mm_flags_test()` 不可用，对 `oom_mm->flags` 使用 ACK 的 `test_bit()`，沿用现有的内存计费和统计路径。</sub>
- 8817005efbdf (6.12): Validate CPU arguments directly in ACK cgroup_rstat_updated() for all callers to preserve the existing API and locking without importing the newer css-rstat implementation.<br>
  <sub>8817005efbdf（6.12）在 ACK 的 `cgroup_rstat_updated()` 中直接校验所有调用方传入的 CPU 参数，沿用现有 API 和加锁机制，无需引入新版 `css-rstat` 实现。</sub>
- 0beeaf14e7b9 (6.12): Use css_is_dying(&memcg->css) because ACK lacks memcg_is_dying() and this file writer always has a non-NULL memcg.<br>
  <sub>0beeaf14e7b9（6.12）使用 `css_is_dying(&memcg->css)`，因为 ACK 缺少 `memcg_is_dying()`，且该文件的写入处理函数始终持有非 `NULL` 的 `memcg`。</sub>
- 0beeaf14e7b9 (6.18): Use css_is_dying() because ACK lacks memcg_is_dying(), keeping public headers unchanged.<br>
  <sub>0beeaf14e7b9（6.18）因 ACK 缺少 `memcg_is_dying()`，使用 `css_is_dying()`，保留现有的公共头文件。</sub>
- e13f634f50d5 (6.12): Use css_is_dying(&memcg->css) because ACK lacks memcg_is_dying() and this file writer always has a non-NULL memcg.<br>
  <sub>e13f634f50d5（6.12）使用 `css_is_dying(&memcg->css)`，因为 ACK 缺少 `memcg_is_dying()`，且该文件的写入处理函数始终持有非 `NULL` 的 `memcg`。</sub>
- e13f634f50d5 (6.18): Use css_is_dying() because ACK lacks memcg_is_dying(), keeping public headers unchanged.<br>
  <sub>e13f634f50d5（6.18）因 ACK 缺少 `memcg_is_dying()`，使用 `css_is_dying()`，保留现有的公共头文件。</sub>
- 10228e0a5123 (6.12): Use css_is_dying(&memcg->css) in the two v1 loops because ACK lacks memcg_is_dying() and both callers supply a non-NULL memcg.<br>
  <sub>10228e0a5123（6.12）在两个 v1 循环中使用 `css_is_dying(&memcg->css)`，因为 ACK 缺少 `memcg_is_dying()`，且两个调用方都传入非 `NULL` 的 `memcg`。</sub>
- 10228e0a5123 (6.18): Use css_is_dying() because ACK lacks memcg_is_dying(), keeping public headers unchanged.<br>
  <sub>10228e0a5123（6.18）因 ACK 缺少 `memcg_is_dying()`，使用 `css_is_dying()`，保留现有的公共头文件。</sub>
- 757dd8193f6c (6.12): Apply the equivalent guard in ACK mm/memcontrol.c memory_reclaim() using css_is_dying(), since user_proactive_reclaim() is absent and this writer always has a non-NULL memcg.<br>
  <sub>757dd8193f6c（6.12）在 ACK 的 `mm/memcontrol.c` 中用 `css_is_dying()` 为 `memory_reclaim()` 加上等效检查，因为没有 `user_proactive_reclaim()`，且该写入处理函数始终持有非 `NULL` 的 `memcg`。</sub>
- 757dd8193f6c (6.18): Use css_is_dying() under CONFIG_MEMCG because ACK lacks memcg_is_dying(), preserving the node-reclaim path and existing -EINTR signal result.<br>
  <sub>757dd8193f6c（6.18）因 ACK 缺少 `memcg_is_dying()`，在 `CONFIG_MEMCG` 下使用 `css_is_dying()`，沿用节点回收路径和收到信号时返回 `-EINTR` 的行为。</sub>
- 466dd08cdc93 (6.12): Use kzalloc(sizeof(*ev), GFP_KERNEL_ACCOUNT) in ACK mm/vmpressure.c because the event implementation has not moved to memcontrol-v1.c and kzalloc_obj() is unavailable.<br>
  <sub>466dd08cdc93（6.12）在 ACK 的 `mm/vmpressure.c` 中使用 `kzalloc(sizeof(*ev), GFP_KERNEL_ACCOUNT)`，因为事件实现尚未移至 `memcontrol-v1.c`，且 `kzalloc_obj()` 不可用。</sub>
- 466dd08cdc93 (6.18): Apply GFP_KERNEL_ACCOUNT to vmpressure_register_event() in mm/vmpressure.c using ACK kzalloc(), where the equivalent allocation still lives.<br>
  <sub>466dd08cdc93（6.18）在 `mm/vmpressure.c` 的 `vmpressure_register_event()` 中为 ACK 的 `kzalloc()` 指定 `GFP_KERNEL_ACCOUNT`，对应的内存分配仍在此处。</sub>
- 48863da10ba1 (6.12): Apply the empty-stock reference release to ACK single-slot cached and nr_pages fields under the existing local_lock without importing the multi-slot layout.<br>
  <sub>48863da10ba1（6.12）在现有 `local_lock` 的保护下，根据 ACK 单槽的 `cached` 和 `nr_pages` 字段在缓存槽清空时释放引用，无需引入多槽布局。</sub>
- 30a397468e10 (6.12): Apply both publication-order fixes to ACK single-slot stock fields while retaining its existing local_lock and RCU drain implementation.<br>
  <sub>30a397468e10（6.12）将两处发布顺序修复应用到 ACK 的单槽缓存字段，沿用现有的 `local_lock` 和 RCU 排空实现。</sub>

## Checked and left out · 已检查但未纳入

- 72797d218b43 mm/memcg: v1: account event registrations and drop world-writable cgroup.event_control (r73): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>72797d218b43 mm/memcg: v1: account event registrations and drop world-writable cgroup.event_control（r73）会改变用户可见的结果，因此回移至 `backport/mm/uabi_fixes`（默认关闭）。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>修改涉及的文件没有丢失任何厂商钩子调用点，结构体、导出符号和钩子原型均无变化。</sub>
