# backport/mm/mglru_reclaim_loop

Mainline 7.2 MGLRU series, 15 commits from [0491e9f75c15](https://git.kernel.org/torvalds/c/0491e9f75c15) "mm/mglru: consolidate common code for retrieving evictable size" to [39376b9cac1](https://git.kernel.org/torvalds/c/39376b9cac1) "mm/vmscan: unify writeback reclaim statistic and throttling", for android16-6.12 (r73) and android17-6.18 (r66), preceded by its mainline 7.1 prerequisite [19999e479c2a](https://git.kernel.org/torvalds/c/19999e479c2a) "mm: remove '!root_reclaim' checking in should_abort_scan()". One patch per upstream commit (16), all in `mm/vmscan.c`. Patch only, no object.<br>
<sub>主线 7.2 的 MGLRU 系列包含 15 个提交，从 [0491e9f75c15](https://git.kernel.org/torvalds/c/0491e9f75c15)「mm/mglru: consolidate common code for retrieving evictable size」到 [39376b9cac1](https://git.kernel.org/torvalds/c/39376b9cac1)「mm/vmscan: unify writeback reclaim statistic and throttling」，适用于 android16-6.12（r73）和 android17-6.18（r66）。先应用主线 7.1 的前置提交 [19999e479c2a](https://git.kernel.org/torvalds/c/19999e479c2a)「mm: remove '!root_reclaim' checking in should_abort_scan()」。每个上游提交对应一个补丁（共 16 个），全部改动都在 `mm/vmscan.c` 中。仅提供补丁，无目标文件。</sub>

What it does: `try_to_shrink_lruvec()` sizes the scan once, then ages and evicts in `MIN_LRU_BATCH` batches with exact folio counts. It no longer aborts the scan right after aging. Dirty and writeback folios go through the common reclaim routine, which wakes the flusher and throttles once per batch.<br>
<sub>`try_to_shrink_lruvec()` 只计算一次扫描量，随后按 `MIN_LRU_BATCH` 分批老化和驱逐，精确统计 folio 数量。老化后不再立即终止扫描。脏 folio 和正在回写的 folio 走通用回收流程，每批唤醒一次回写线程并执行一次限流。</sub>

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line. The main changes:<br>
<sub>补丁如有超出上下文适配的改动，都会带有一行 `[lunar: …]`。主要改动如下。</sub>

- **Vendor hooks.** Every `trace_android_(r)vh_*` call in `mm/vmscan.c` stays: 53 on 6.12, 57 on 6.18.<br>
  <sub>**厂商钩子。** 保留 `mm/vmscan.c` 中所有 `trace_android_(r)vh_*` 调用，6.12 有 53 处，6.18 有 57 处。</sub>
  - `mglru_aging_bypass` moves from `get_nr_to_scan()` into `try_to_shrink_lruvec()`, because upstream moved the aging decision there.<br>
    <sub>上游把老化判断移到了 `try_to_shrink_lruvec()`，因此 `mglru_aging_bypass` 也从 `get_nr_to_scan()` 移到那里。</sub>
  - When a vendor sets `bypass`, scanning still stops, and `young` still asks for a memcg rotation, as in ACK.<br>
    <sub>与 ACK 一样，厂商设置 `bypass` 时扫描仍会停止，`young` 仍会请求轮换 memcg。</sub>
  - `mglru_should_abort_scan(_ex)` and `evict_folios_bypass` stay at the same decision points.<br>
    <sub>`mglru_should_abort_scan(_ex)` 和 `evict_folios_bypass` 保留在原有判断点。</sub>
  - On 6.18, `rvh_mglru_shrink_spec_lru` and `rvh_shrink_spec_lru` stay in place.<br>
    <sub>在 6.18 上，`rvh_mglru_shrink_spec_lru` 和 `rvh_shrink_spec_lru` 保留在原处。</sub>
- **Scan budget threading (patch 4).** ACK's private scan, isolate and evict helpers had no scan-budget argument, so one was threaded through them. ACK's VM event accounting is kept.<br>
  <sub>**传递扫描预算（补丁 4）。** ACK 的私有扫描、隔离和驱逐辅助函数原先没有扫描预算参数，因此补上该参数并逐层传递。保留 ACK 的 VM 事件统计。</sub>
- **Memory protection helper (patch 5).** It uses ACK's four-argument `mem_cgroup_protection()` together with `mem_cgroup_size()`.<br>
  <sub>**内存保护辅助函数（补丁 5）。** 配合使用 ACK 的四参数版 `mem_cgroup_protection()` 和 `mem_cgroup_size()`。</sub>
- **Min-seq helper (patch 6).** ACK's older helper is converted, without the `seq_inc_flag` optimization, which ACK lacks.<br>
  <sub>**最小序列号辅助函数（补丁 6）。** 改造 ACK 中较旧的辅助函数。ACK 没有 `seq_inc_flag` 优化，因此这里也未采用。</sub>
- **`sc->file_taken` and `sc->unqueued_dirty` stay (patches 14 and 15).** ACK's classic-LRU `shrink_node()` still compares them to set `PGDAT_DIRTY`. Those two patches document that dependency, and their runtime behaviour is unchanged. Patch 16 keeps both accumulations.<br>
  <sub>**保留 `sc->file_taken` 和 `sc->unqueued_dirty`（补丁 14 和 15）。** ACK 的经典 LRU 路径中，`shrink_node()` 仍会比较两者来设置 `PGDAT_DIRTY`。这两个补丁记录了这项依赖，运行时行为不变。补丁 16 保留两者的累加逻辑。</sub>
- **Prerequisite added (patch 1).** 12316f7902f8 (patch 9) stops ending the scan right after aging and relies on `should_abort_scan()` checking `nr_to_reclaim` for memcg reclaim too; ACK still had the older `!root_reclaim(sc)` early return there, so memcg reclaim (e.g. `memory.reclaim`) could have run through its whole scan budget. The ACK form of that check also honoured the vendor `bypass`; with it gone, the bypass still forces the kswapd/watermark test below, as before.<br>
  <sub>**补充前置补丁（补丁 1）。** 12316f7902f8（补丁 9）不再在老化后立即结束扫描，依赖 `should_abort_scan()` 在 memcg 回收时也检查 `nr_to_reclaim`。ACK 在这里仍保留旧的 `!root_reclaim(sc)` 提前返回逻辑，因此 memcg 回收（例如 `memory.reclaim`）可能耗尽整个扫描预算。ACK 原先的检查也会遵循厂商设置的 `bypass`。移除该检查后，`bypass` 仍会像以前一样强制执行后续的 kswapd 水位检查。</sub>
- **No header, export or hook prototype change.** ACK's exported `isolate_folio()` keeps its signature and its now-unused `sc` argument.<br>
  <sub>**头文件、导出和钩子原型均无改动。** ACK 导出的 `isolate_folio()` 保留原有签名，也保留已不再使用的 `sc` 参数。</sub>

## Known differences and risks · 已知差异与风险

- The aging hook now fires in every loop iteration where aging is due. That includes `DEF_PRIORITY` when eviction is no longer possible. ACK called it at most once per lruvec scan, and never at `DEF_PRIORITY`. A vendor module may see it more often.<br>
  <sub>现在，循环每次迭代只要需要老化，就会触发老化钩子。这也包括在 `DEF_PRIORITY` 下已无法继续驱逐的情况。ACK 每次扫描 lruvec 最多调用一次该钩子，在 `DEF_PRIORITY` 下从不调用。厂商模块可能更频繁地收到该钩子调用。</sub>
- Writeback throttling now runs per batch instead of after the whole scan. This needs measuring on slow storage.<br>
  <sub>回写限流从整轮扫描结束后执行改为每批执行一次。需要在慢速存储设备上实测。</sub>
- Inherited from upstream, not changed here: with patch 10 (no swap-constrained check at isolation), `GFP_NOIO` reclaim can keep isolating anon folios it cannot swap out, and successful isolation stops the fallback to file folios. Mainline 74d9aa0d8e98 addresses the same overhead for the classic LRU only. On Android `GFP_NOIO` reclaim is rare (block and filesystem paths); left as upstream has it.<br>
  <sub>以下行为沿用上游。应用补丁 10 后（隔离时不检查交换限制），`GFP_NOIO` 回收可能反复隔离无法换出的匿名 folio，而隔离成功后就不会回退到文件 folio。主线 74d9aa0d8e98 仅解决了经典 LRU 中的同类开销。Android 上很少发生 `GFP_NOIO` 回收（块设备和文件系统路径），这里保持上游行为。</sub>
