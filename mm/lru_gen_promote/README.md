# mm/lru_gen_promote

Opt-in access-time promotion for MGLRU on android16-6.12 (r73). Off at boot and off by default in profiles (`[preset] enable = false`).<br>
<sub>android16-6.12（r73）上可选的 MGLRU 访问时提升。开机时关闭，profile 默认也不启用（`[preset] enable = false`）。</sub>

## Why · 原因

MGLRU treats the two kinds of access differently (see the table above `lru_gen_folio_seq()` in `include/linux/mm_inline.h`):<br>
<sub>MGLRU 对两种访问的处理不同（见 `include/linux/mm_inline.h` 中 `lru_gen_folio_seq()` 上方的表格）：</sub>

- A folio found young through the page tables is promoted to the youngest generation (`folio_update_gen()`, or `folio_activate()` from the rmap walk).<br>
  <sub>通过页表发现被访问过的 folio，会被提升到最新的代（`folio_update_gen()`，或反向映射遍历中的 `folio_activate()`）。</sub>
- A folio accessed through a file descriptor (`read()`, `write()`, buffer heads) only has its reference count raised in `lru_gen_inc_refs()`. It stays in its generation and is protected at eviction only if `sort_folio()` finds its tier above the refault rate the PID controller tracks.<br>
  <sub>通过文件描述符访问的 folio（`read()`、`write()`、buffer head），只在 `lru_gen_inc_refs()` 中增加引用计数。它留在原来的代里，只有回收时 `sort_folio()` 发现它所在层级的保护优先级高于 PID 控制器统计的回填率，才会被保护。</sub>

The frequency-guided promotion work on mainline MGLRU (RFC, not merged) promotes such folios at access time once their count shows they are hot, and reports fewer refaults on page-cache heavy workloads. That series changes `struct lru_gen_folio`, memcg LRU counters and the page flag layout, which would break the 6.12 KMI. This feature takes only the access-time promotion and builds it from parts 6.12 already has.<br>
<sub>主线 MGLRU 的按频率提升工作（RFC，尚未合入）会在这类 folio 的计数表明它很热时，在访问时就提升它，并报告在页缓存密集的负载下回填更少。该系列改动了 `struct lru_gen_folio`、memcg 的 LRU 计数和页标志位布局，会破坏 6.12 的 KMI。此特性只取访问时提升这一点，并且只用 6.12 已有的机制实现。</sub>

## What the patch does · 补丁行为

- `lru_gen_inc_refs()` (static, `mm/swap.c`): after a successful increment, if the new count equals the threshold, the folio is on an MGLRU list and not already in the youngest generation, clear the count, set `PG_workingset` and call `folio_activate()`. This is the transition `lru_gen_set_refs()` makes for mapped folios; `lru_gen_folio_seq()` then places the folio in the youngest generation. Clearing the count means the next promotion of the same folio needs a new run of accesses.<br>
  <sub>`lru_gen_inc_refs()`（`mm/swap.c` 中的静态函数）：计数成功加一后，如果新计数等于阈值、folio 在 MGLRU 链表上且不在最新的代，就清掉计数、设置 `PG_workingset` 并调用 `folio_activate()`。这与 `lru_gen_set_refs()` 对已映射 folio 的处理相同，之后 `lru_gen_folio_seq()` 会把它放进最新的代。计数被清零，所以同一个 folio 要再次提升，需要重新积累访问次数。</sub>
- The call is behind a static key that is off until the threshold is set, so the stock path costs one patched-out branch.<br>
  <sub>调用点由静态键控制，阈值设置前静态键关闭，原有路径只多一个被打补丁跳过的分支。</sub>
- `/proc/sys/lunar/vm/lru_gen_promote/`:<br>
  <sub>`/proc/sys/lunar/vm/lru_gen_promote/`：</sub>
  - `threshold` (0644): `0` = off (default), or `2` to `BIT(LRU_REFS_WIDTH)` (4 with the usual 2-bit field). `1` is rejected: the first access only sets `PG_referenced`.<br>
    <sub>`threshold`（0644）：`0` 表示关闭（默认），或 `2` 到 `BIT(LRU_REFS_WIDTH)`（常见的 2 位字段为 4）。写 `1` 会被拒绝，因为第一次访问只设置 `PG_referenced`。</sub>
  - `promoted` (0444): folios queued for promotion since boot, summed over CPUs.<br>
    <sub>`promoted`（0444）：开机以来排队提升的 folio 数，按 CPU 求和。</sub>
- No structure, exported symbol, CRC or vendor hook changes.<br>
  <sub>不改结构体、导出符号、CRC 或 vendor hook。</sub>

## Classic LRU · 经典 LRU

`folio_mark_accessed()` calls `lru_gen_inc_refs()` only when MGLRU is enabled, so with MGLRU off nothing changes: the classic LRU already activates a folio on its second access. Turning MGLRU on or off at run time needs no action here.<br>
<sub>`folio_mark_accessed()` 只在 MGLRU 开启时调用 `lru_gen_inc_refs()`，因此 MGLRU 关闭时没有任何变化：经典 LRU 本来就在第二次访问时激活 folio。运行时开关 MGLRU，此特性无需任何处理。</sub>

## Known differences and risks · 已知差异与风险

- Promoting more folios means more `lru_activate` batches under the LRU lock and can keep more page cache in the young generations, which may push reclaim toward anon pages. Measure refaults, kswapd scanning, zram traffic and app retention with and without it before it goes into a daily profile.<br>
  <sub>提升的 folio 变多，意味着在 LRU 锁下处理的 `lru_activate` 批次变多，年轻代里也会留下更多页缓存，可能使回收更偏向匿名页。纳入日用 profile 前，要对比开启和关闭时的回填、kswapd 扫描量、zram 读写和应用留存。</sub>
- `promoted` counts calls to `folio_activate()`; a folio that leaves the LRU before the batch drains is counted but not moved.<br>
  <sub>`promoted` 统计的是 `folio_activate()` 的调用次数。批次排空前离开 LRU 的 folio 会被计入，但不会被移动。</sub>
- Setting `PG_workingset` makes a later refault of the folio count as a workingset refault (PSI memstall), as it does for mapped folios today.<br>
  <sub>设置 `PG_workingset` 后，这个 folio 之后的回填会被算作工作集回填（PSI memstall），与现在已映射 folio 的处理一致。</sub>
- Only android16-6.12 is supported. android17-6.18 has the same `lru_gen_inc_refs()`; a port waits until the 6.12 results are in.<br>
  <sub>只支持 android16-6.12。android17-6.18 的 `lru_gen_inc_refs()` 相同，等 6.12 有结果再移植。</sub>

## Checks · 检查

See the pull request for the build, KMI and QEMU results.<br>
<sub>构建、KMI 和 QEMU 结果见 PR。</sub>
