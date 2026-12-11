# backport/mm/classic_lru

Mainline reclaim changes for the classic active/inactive LRU. They apply when MGLRU is off at runtime. Stock xring zram is incompatible with MGLRU. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>主线针对经典活跃／非活跃 LRU 的回收改动，在运行时关闭 MGLRU 时生效。原厂 xring zram 与 MGLRU 不兼容。适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅含补丁，无目标文件。</sub>

## Commits · 提交

Requires `backport/mm/mglru_reclaim_loop`: the 6.12 cost-accounting patch
expects `handle_reclaim_writeback()` in `shrink_inactive_list()`. That context
comes from the loop series. Both existing backport profiles include it.<br>
<sub>依赖 `backport/mm/mglru_reclaim_loop`。6.12 的回收成本统计补丁要求 `shrink_inactive_list()` 中有 `handle_reclaim_writeback()`。这段上下文由回收循环补丁系列提供。现有的两个回移 profile 均包含该系列。</sub>

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [1c7b17cf0594](https://git.kernel.org/torvalds/c/1c7b17cf0594) | mm/vmscan: fix hard LOCKUP in function isolate_lru_folios | yes<br><sub>是</sub> | — |
| [3865301dc58a](https://git.kernel.org/torvalds/c/3865301dc58a) | mm: optimize lru_note_cost() by adding lru_note_cost_unlock_irq() | yes<br><sub>是</sub> | — |
| [4bd22a7ae574](https://git.kernel.org/torvalds/c/4bd22a7ae574) | mm: fix duplicate accounting of free pages in should_reclaim_retry() | yes<br><sub>是</sub> | — |
| [b33939383b64](https://git.kernel.org/torvalds/c/b33939383b64) | mm: lru_add_drain_all() do local lru_add_drain() first | yes<br><sub>是</sub> | — |
| [3cf41edc2067](https://git.kernel.org/torvalds/c/3cf41edc2067) | mm/vmscan: skip increasing kswapd_failures when reclaim was boosted | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [25f52e812168](https://git.kernel.org/torvalds/c/25f52e812168) | mm/vmscan: report RCU-tasks quiescent states in shrink_lruvec() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [74d9aa0d8e98](https://git.kernel.org/torvalds/c/74d9aa0d8e98) | mm: vmscan: avoid anon scanning for GFP_NOIO with low swapcache | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [984c0700854e](https://git.kernel.org/torvalds/c/984c0700854e) | mm/rmap: don't discard lazyfree THPs at PMD level | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3f8968e9cbf9](https://git.kernel.org/torvalds/c/3f8968e9cbf9) | mm/rmap: initialize nr_pages to 1 at loop start in try_to_unmap_one | — | yes<br><sub>是</sub> |

## Changes against upstream · 相对上游的改动

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是有超出上下文调整的改动，补丁中都有一行 `[lunar: …]` 说明。</sub>

- 1c7b17cf0594 (6.12): Keep the skip cap private and preserve CMA rejection and its hook only for zone-eligible folios.<br>
  <sub>1c7b17cf0594（6.12），跳过次数上限仍仅供内部使用，且仅对符合内存区条件的 folio 保留 CMA 拒绝逻辑及其钩子。</sub>
- 3865301dc58a (6.12): Declare the new helper in mm/internal.h and retain the public lru_note_cost entry point as a locking wrapper to preserve the ACK interface.<br>
  <sub>3865301dc58a（6.12），在 mm/internal.h 中声明新的辅助函数，并将公开入口 lru_note_cost 保留为加锁封装，以维持 ACK 接口。</sub>
- 3cf41edc2067 (6.12): Keep ACK's integer kswapd_failures increment and apply only the boosted-reclaim guard to avoid changing pglist_data layout.<br>
  <sub>3cf41edc2067（6.12），保留 ACK 对整数 kswapd_failures 的递增逻辑，仅增加针对增强回收的判断，避免改变 pglist_data 布局。</sub>
- 74d9aa0d8e98 (6.12): Preserve the ACK anon-reclaim hook and its skip-to-demotion path before the new swapcache checks.<br>
  <sub>74d9aa0d8e98（6.12），在新增的 swapcache 检查之前，保留 ACK 的匿名页回收钩子及其直接跳到内存降级的路径。</sub>
- 984c0700854e (6.12): Remove ACK's older unconditional PMD-discard helper call because it only handles lazyfree anon folios, retaining the existing PMD-split fallback and unused helper.<br>
  <sub>984c0700854e（6.12），移除 ACK 原先无条件调用的 PMD 丢弃辅助函数调用，因为该函数只处理 lazyfree 匿名 folio。保留现有的 PMD 拆分回退路径和不再调用的辅助函数。</sub>
- 984c0700854e (6.18): Remove the ACK lazyfree predicate using anon and non-swapbacked tests instead of introducing the newer folio_test_lazyfree helper.<br>
  <sub>984c0700854e（6.18），移除 ACK 的 lazyfree 判定，改为检查是否为匿名 folio 且无交换后备，不引入较新的 folio_test_lazyfree 辅助函数。</sub>

## Checked and left out · 核查后未纳入的改动

- None.<br>
  <sub>无。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>涉及的文件均保留了所有厂商钩子调用点。结构体、导出符号和钩子原型均未改动。</sub>
