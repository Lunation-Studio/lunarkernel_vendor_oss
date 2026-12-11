# backport/mm/reclaim_fixes

Mainline fixes in reclaim, shrinkers, KSM, madvise and DAMON. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>回收、shrinker、KSM、madvise 和 DAMON 的主线修复，适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅提供补丁，无目标文件。</sub>

## Commits · 提交

Requires `backport/mm/mglru_reclaim_loop`: the isolated-folio accounting fix
uses the `isolated`/`type_scanned` locals and `isolate_folios()` arguments
introduced by that series. The relation also fixes patch order on both branches.<br>
<sub>依赖 `backport/mm/mglru_reclaim_loop`。隔离 folio 的计数修复使用该系列引入的 `isolated` 和 `type_scanned` 局部变量以及 `isolate_folios()` 的参数。此依赖也确定了两个分支上的补丁应用顺序。</sub>

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [8e1c4961f44b](https://git.kernel.org/torvalds/c/8e1c4961f44b) | mm/damon/core: avoid destroyed target reference from DAMOS quota | yes<br><sub>是</sub> | — |
| [737e40d5eb2f](https://git.kernel.org/torvalds/c/737e40d5eb2f) | mm/damon/reclaim: reset enabled when DAMON start failed | yes<br><sub>是</sub> | — |
| [fed48693bdfe](https://git.kernel.org/torvalds/c/fed48693bdfe) | mm/damon/reclaim: use parameter context correctly | yes<br><sub>是</sub> | — |
| [ac93e87c66fd](https://git.kernel.org/torvalds/c/ac93e87c66fd) | mm/damon/core: set effective quota on first charge window | yes<br><sub>是</sub> | — |
| [a6a8c087dce0](https://git.kernel.org/torvalds/c/a6a8c087dce0) | mm/mglru: fix cgroup OOM during MGLRU state switching | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [d14514c66cb9](https://git.kernel.org/torvalds/c/d14514c66cb9) | mm/vmscan: prevent MGLRU reclaim from pinning address space | yes<br><sub>是</sub> | — |
| [62b21c6f1d88](https://git.kernel.org/torvalds/c/62b21c6f1d88) | mm/shrinker: avoid out-of-bounds read in set_shrinker_bit() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3c37cac718fa](https://git.kernel.org/torvalds/c/3c37cac718fa) | mm/ksm: avoid missing ksmd wakeups in ksm_enter | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [fb90e5c2fddf](https://git.kernel.org/torvalds/c/fb90e5c2fddf) | mm/mglru: preserve inactive placement when enabling MGLRU | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [766f584cb627](https://git.kernel.org/torvalds/c/766f584cb627) | mm/mglru: fix potential generation folio number leak | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [306170e7ea66](https://git.kernel.org/torvalds/c/306170e7ea66) | mm: mglru: clear the reference counter for rejected folios | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [00a51d09912a](https://git.kernel.org/torvalds/c/00a51d09912a) | mm/vmscan: fix missing NR_ISOLATED counter update in MGLRU reclaim path | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [dc37771a43d4](https://git.kernel.org/torvalds/c/dc37771a43d4) | mm: vmscan: abort proactive reclaim early when freezing for suspend | — | yes<br><sub>是</sub> |
| [e26f7a91de5c](https://git.kernel.org/torvalds/c/e26f7a91de5c) | mm/vmscan: fix anon-only reclaim evicting file pages when swappiness=max | — | yes<br><sub>是</sub> |
| [430e4cdcc600](https://git.kernel.org/torvalds/c/430e4cdcc600) | mm/mglru: fix anon-only reclaim evicting file pages when swappiness=max | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动不限于调整上下文的补丁，均包含一行 `[lunar: …]` 注记。</sub>

- a6a8c087dce0 (6.12): Keep the switching helper private in mm/internal.h and adapt the older rmap and reclaim paths while preserving ACK hook calls and bypass checks.<br>
  <sub>a6a8c087dce0（6.12）将切换辅助函数保留为 mm/internal.h 中的私有函数，适配旧版 rmap 和回收路径，并保留 ACK 钩子调用和旁路检查。</sub>
- a6a8c087dce0 (6.18): Keep the ACK look-around hook under its original enabled/PTE condition and use the existing single-PTE aging path during switching.<br>
  <sub>a6a8c087dce0（6.18）保留 ACK 周边扫描钩子原有的启用状态和 PTE 判断条件，切换时走现有的单 PTE 老化路径。</sub>
- 766f584cb627 (6.12): Read PG_swapbacked directly from the successful CAS snapshot in mm/vmscan.c using the ACK flags API, avoiding a new public-header helper and unrelated VMA API changes.<br>
  <sub>766f584cb627（6.12）在 mm/vmscan.c 中使用 ACK 标志位 API，从 CAS 成功时的快照直接读取 PG_swapbacked，避免在公共头文件中新增辅助函数，也避免引入无关的 VMA API 改动。</sub>
- 766f584cb627 (6.18): Derive the anon/file type directly from the successful CAS old_flags in mm/vmscan.c using ACK folio->flags.f, without adding the upstream public inline helper or VMA flags refactors.<br>
  <sub>766f584cb627（6.18）在 mm/vmscan.c 中使用 ACK 的 folio->flags.f，从 CAS 成功时的 old_flags 直接判断是匿名页还是文件页，无需引入上游的公共内联辅助函数或 VMA 标志位重构。</sub>
- 306170e7ea66 (6.12): Use ACK set_mask_bits() to clear LRU_REFS_FLAGS before choosing the rejected folio generation, preserving PG_active and the vendor bypass.<br>
  <sub>306170e7ea66（6.12）在为被拒绝的 folio 选择所属代之前，使用 ACK 的 set_mask_bits() 清除 LRU_REFS_FLAGS，保留 PG_active 和厂商旁路。</sub>
- 306170e7ea66 (6.18): Use ACK set_mask_bits on folio->flags.f to clear LRU_REFS_FLAGS before deciding whether to set PG_active, preserving vendor bypasses and existing putback locking.<br>
  <sub>306170e7ea66（6.18）在决定是否设置 PG_active 之前，使用 ACK 的 set_mask_bits 对 folio->flags.f 操作，清除 LRU_REFS_FLAGS，并保留厂商旁路及现有的放回加锁逻辑。</sub>
- 00a51d09912a (6.12): Snapshot the existing isolated page count in a private local so NR_ISOLATED is decremented once after all clean-folio retries without importing rotation-statistics changes.<br>
  <sub>00a51d09912a（6.12）用私有局部变量保存当前的隔离页数，在所有干净 folio 的重试完成后仅扣减一次 NR_ISOLATED，无需引入轮转统计改动。</sub>
- 00a51d09912a (6.18): Save the existing ACK isolated page count before clean retries reset it, then balance NR_ISOLATED accounting after all retry passes without importing unrelated reclaim statistics.<br>
  <sub>00a51d09912a（6.18）在干净 folio 的重试重置 ACK 现有的隔离页计数前先保存该计数，等所有轮次的重试结束后补齐 NR_ISOLATED 的计数，无需引入无关的回收统计改动。</sub>
- dc37771a43d4 (6.18): Check signals after both ACK abort hooks and retain the existing -EINTR interface semantics instead of introducing syscall restart behavior.<br>
  <sub>dc37771a43d4（6.18）在两个 ACK 中止钩子均执行后检查信号，沿用现有的 -EINTR 接口语义，无需引入系统调用重启行为。</sub>
- e26f7a91de5c (6.18): Keep both ACK tuning hooks at their original decision points and honor vendor scan overrides while suppressing unavailable anon-only scans.<br>
  <sub>e26f7a91de5c（6.18）将两个 ACK 调优钩子保留在原有的判断点，遵循厂商对扫描决策的覆盖设置，同时跳过无法执行的仅匿名页扫描。</sub>
- 430e4cdcc600 (6.18): Preserve the ACK swappiness hook after its original eligibility checks and honor its tuned result while carrying unavailable anon-only requests to the scan guard.<br>
  <sub>430e4cdcc600（6.18）将 ACK 的 swappiness 钩子保留在原有的适用条件检查之后，采用其调优结果，并将无法执行的仅匿名页请求交由扫描检查处理。</sub>

## Checked and left out · 核查后未纳入

- af827e090489 mm: vmscan: apply proportional reclaim pressure for memcg when MGLRU is enabled (r73, skipped-present): Equivalent already present: MGLRU proportional protection and bounded scan/explicit eviction are implemented by the earlier backports; classic LRU retains its equivalent inline calculation. Evidence: mm/vmscan.c:4993, :5<br>
  <sub>af827e090489 mm: vmscan: apply proportional reclaim pressure for memcg when MGLRU is enabled（r73，skipped-present）。已有等效实现。此前回移的补丁已实现 MGLRU 的按比例保护、有限扫描和显式逐出，经典 LRU 保留了等效的内联计算。依据见 mm/vmscan.c:4993、:5。</sub>
- 13b6b6209104 mm: vmscan: fix dirty folios throttling on cgroup v1 for MGLRU (r73, skipped-present): Equivalent cgroup-v1 flusher wakeup and VMSCAN_THROTTLE_WRITEBACK wait already run via handle_reclaim_writeback() from evict_folios(); retain the existing per-batch accounting and clean-retry guard. Evidence: mm/vmscan.c<br>
  <sub>13b6b6209104 mm: vmscan: fix dirty folios throttling on cgroup v1 for MGLRU（r73，skipped-present）。evict_folios() 已通过 handle_reclaim_writeback() 执行等效的 cgroup-v1 回写线程唤醒和 VMSCAN_THROTTLE_WRITEBACK 等待，因此保留现有的逐批计数和干净 folio 重试检查。依据见 mm/vmscan.c。</sub>
- dc37771a43d4 mm: vmscan: abort proactive reclaim early when freezing for suspend (r73, skipped-present): Both parts are already present: proactive signal check precedes early-return/fairness decisions in should_abort_scan(), and memory_reclaim() already returns -ERESTARTSYS with the upstream explanation. Evidence: mm/vmscan<br>
  <sub>dc37771a43d4 mm: vmscan: abort proactive reclaim early when freezing for suspend（r73，skipped-present）。两部分均已存在。should_abort_scan() 在判断提前返回和公平性之前检查主动回收的信号，memory_reclaim() 已返回 -ERESTARTSYS，并附有上游的说明。依据见 mm/vmscan。</sub>
- 13b6b6209104 mm: vmscan: fix dirty folios throttling on cgroup v1 for MGLRU (r66, skipped-present): Equivalent newer shared writeback handling was already present at start via ACK commit e75beee7789bdd5acec2a43ee3832c7232b3ff83 (upstream 39376b9cac1cef505e1fa9a0a6105cf0de7c6734). MGLRU evict_folios() invokes handle_rec<br>
  <sub>13b6b6209104 mm: vmscan: fix dirty folios throttling on cgroup v1 for MGLRU（r66，skipped-present）。基线已通过 ACK 提交 e75beee7789bdd5acec2a43ee3832c7232b3ff83（上游 39376b9cac1cef505e1fa9a0a6105cf0de7c6734）包含较新的等效共用回写处理。MGLRU 的 evict_folios() 调用 handle_rec</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动涉及的文件中没有遗漏厂商钩子调用点，结构体、导出符号和钩子原型均无变化。</sub>
