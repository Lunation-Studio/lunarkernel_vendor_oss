# backport/mm/large_folio_young

Mainline batched young-flag checks for large folios in rmap, MGLRU and the arm64 contpte helpers. Ported with nakixii's memcomp 6.12 backport as a reference. `contpte_ptep_test_and_clear_young` and `contpte_ptep_clear_flush_young` stay exported for the stock mi_damon module. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>回移主线中 rmap、MGLRU 和 arm64 contpte 辅助函数对大 folio 的 young 标志批量检查。回移时参考了 nakixii 的 memcomp 6.12 回移版本。为原厂 mi_damon 模块保留 `contpte_ptep_test_and_clear_young` 和 `contpte_ptep_clear_flush_young` 的导出。适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅提供补丁，不含目标文件。</sub>

## Commits · 提交

Requires `backport/mm/reclaim_fixes`: the MGLRU look-around changes retain
the `lru_gen_switching()` protection that series adds to
`folio_referenced_one()`. Its loop-series prerequisite is inherited transitively.<br>
<sub>依赖 `backport/mm/reclaim_fixes`。MGLRU 的邻近扫描改动保留了该系列为 `folio_referenced_one()` 加入的 `lru_gen_switching()` 保护。该系列依赖的循环补丁系列也是本次回移的间接依赖。</sub>

| Upstream<br><sub>上游</sub> | Subject<br><sub>标题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [67d59bddfc26](https://git.kernel.org/torvalds/c/67d59bddfc26) | arm64: mm: factor out the address and ptep alignment into a new helper | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [52e054f71840](https://git.kernel.org/torvalds/c/52e054f71840) | mm: rmap: support batched checks of the references for large folios | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [6f0e1142173a](https://git.kernel.org/torvalds/c/6f0e1142173a) | arm64: mm: support batch clearing of the young flag for large folios | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [07f440c23a19](https://git.kernel.org/torvalds/c/07f440c23a19) | arm64: mm: implement the architecture-specific clear_flush_young_ptes() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [6d7237dda44f](https://git.kernel.org/torvalds/c/6d7237dda44f) | mm: add a batched helper to clear the young flag for large folios | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [9970a9a27ffc](https://git.kernel.org/torvalds/c/9970a9a27ffc) | arm64: mm: implement the architecture-specific test_and_clear_young_ptes() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [56e5b60b2114](https://git.kernel.org/torvalds/c/56e5b60b2114) | mm: support batched checking of the young flag for MGLRU | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [508537753b5c](https://git.kernel.org/torvalds/c/508537753b5c) | mm/mglru: fix young counter undercount for large folios | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [f166586f74dd](https://git.kernel.org/torvalds/c/f166586f74dd) | mm/damon/ops-common: use a page-aligned address in damon_ptep_mkold() | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出单纯上下文调整的补丁，都带有一行 `[lunar: …]` 标记。</sub>

- 52e054f71840 (6.12): Use the 6.12 folio_pte_batch API, retain the old notifier macro, and disable rmap batching when the look-around hook is enabled while retaining the full ACK traversal to preserve its per-PTE arguments and call frequency.<br>
  <sub>52e054f71840（6.12）使用 6.12 的 folio_pte_batch API，保留旧通知器宏。启用邻近扫描钩子时禁用 rmap 批处理，并保留 ACK 的完整遍历，以维持逐 PTE 调用的参数和频率。</sub>
- 52e054f71840 (6.18): Retain the existing single-PTE notifier API and ACK MGLRU switching and per-PTE look-around hook semantics while batching only present classic-LRU PTEs because ACK also walks device-private/exclusive swap PTEs.<br>
  <sub>52e054f71840（6.18）保留现有单 PTE 通知器 API，以及 ACK 的 MGLRU 切换语义和邻近扫描钩子的逐 PTE 调用语义。由于 ACK 还会遍历设备私有或独占的交换 PTE，因此仅批处理传统 LRU 中在场的 PTE。</sub>
- 6f0e1142173a (6.12): Retain the exact legacy young-helper implementations, exports, prototypes and single-PTE inlines for mi_damon ABI and unaligned-address safety, add separate non-exported batch helpers, and use the 6.12 VMA TLB-flush API.<br>
  <sub>6f0e1142173a（6.12）原样保留旧版 young 辅助函数的实现、导出、原型和单 PTE 内联函数，以维持 mi_damon 的 ABI 并安全处理未对齐地址。另加不导出的批处理辅助函数，并使用 6.12 的 VMA TLB 刷新 API。</sub>
- 6f0e1142173a (6.18): Add non-exported batch helpers alongside the unchanged exported single-block implementations and inline callers to preserve vendor ABI and unaligned-address behavior.<br>
  <sub>6f0e1142173a（6.18）在原样保留的单块导出实现和内联调用方之外，新增不导出的批处理辅助函数，以维持厂商 ABI 和未对齐地址的处理行为。</sub>
- 6d7237dda44f (6.12): Add the batched notifier wrapper beside the existing ACK wrappers in include/linux/mmu_notifier.h and retain the legacy notifier names because 6.12 has not moved them to mm/internal.h.<br>
  <sub>6d7237dda44f（6.12）在 include/linux/mmu_notifier.h 中与现有 ACK 封装一起加入批量通知器封装。6.12 尚未将旧通知器移至 mm/internal.h，因此保留旧名称。</sub>
- 6d7237dda44f (6.18): Add the batched notifier helper privately in mm/internal.h with its required include, retaining ACK single-PTE notifier macros without pulling in the upstream notifier refactor.<br>
  <sub>6d7237dda44f（6.18）在 mm/internal.h 中加入仅供内部使用的批量通知器辅助函数和所需的头文件，保留 ACK 的单 PTE 通知器宏，不引入上游的通知器重构。</sub>
- 9970a9a27ffc (6.12): Add the arm64 batched inline without rewriting the existing single-PTE inline so vendor callers and DAMON retain the legacy helper semantics and unaligned-address safety.<br>
  <sub>9970a9a27ffc（6.12）新增 arm64 批处理内联函数，保留现有单 PTE 内联函数，使厂商调用方和 DAMON 继续沿用旧辅助函数的语义，并能安全处理未对齐地址。</sub>
- 9970a9a27ffc (6.18): Add the architecture batch helper with the ACK validity check while retaining the existing single-PTE inline body and exported implementation for vendor compatibility including swap PTEs.<br>
  <sub>9970a9a27ffc（6.18）新增带 ACK 有效性检查的架构专用批处理辅助函数，保留现有单 PTE 内联函数体及其导出实现，以兼容厂商调用方，包括处理交换 PTE 的场景。</sub>
- 56e5b60b2114 (6.12): Use the 6.12 batch API with explicit dirty aggregation and lazy-MMU calls, keep ACK hook frequency and LRU-switch handling, and add a non-exported batch entry in mm/internal.h while preserving the public lru_gen_look_around prototype and avoiding unnecessary public inline changes.<br>
  <sub>56e5b60b2114（6.12）使用 6.12 的批处理 API，显式汇总脏状态并调用 lazy-MMU 接口。保留 ACK 的钩子调用频率和 LRU 切换处理，在 mm/internal.h 中添加不导出的批处理入口，同时保留公开的 lru_gen_look_around 原型，避免不必要的公开内联函数改动。</sub>
- 56e5b60b2114 (6.18): Keep ACK rmap look-around hook arguments and per-PTE cadence with nr=1 and the switching fallback, batch only internal MGLRU scans, and use the ACK notifier names and lazy-MMU API.<br>
  <sub>56e5b60b2114（6.18）以 nr=1 保留 ACK rmap 邻近扫描钩子的参数和逐 PTE 调用频率，并保留切换时的回退逻辑。仅对 MGLRU 内部扫描做批处理，沿用 ACK 的通知器名称和 lazy-MMU API。</sub>
- 07f440c23a19 (6.18): Use the ACK single-PTE validity check in the new inline to preserve device-private/exclusive swap-PTE behavior.<br>
  <sub>07f440c23a19（6.18）新内联函数使用 ACK 的单 PTE 有效性检查，以保留设备私有或独占的交换 PTE 的处理行为。</sub>

## Checked and left out · 已核查未纳入

- 093ae7a033cf arm64/mm: Optimize loop to reduce redundant operations of contpte_ptep_get (r73, skipped-present): Already present: `arch/arm64/mm/contpte.c:175`, `arch/arm64/mm/contpte.c:223` and `arch/arm64/mm/contpte.c:232` contain the early-termination loops and consistency checks. Reverse-apply --check succeeds on both r73 and r<br>
  <sub>093ae7a033cf arm64/mm: Optimize loop to reduce redundant operations of contpte_ptep_get（r73，skipped-present）已存在。`arch/arm64/mm/contpte.c:175`、`arch/arm64/mm/contpte.c:223` 和 `arch/arm64/mm/contpte.c:232` 包含提前退出的循环和一致性检查。反向应用的 --check 检查在以下两处均通过：r73 和 r</sub>
- f166586f74dd mm/damon/ops-common: use a page-aligned address in damon_ptep_mkold() (r73, skipped-absent): The buggy call path introduced upstream is absent in this port: `mm/damon/ops-common.c:47` still uses the legacy macro, `arch/arm64/include/asm/pgtable.h:1739` still calls the old export, and `arch/arm64/mm/contpte.c:374<br>
  <sub>f166586f74dd mm/damon/ops-common: use a page-aligned address in damon_ptep_mkold()（r73，skipped-absent）本次回移没有上游引入的有缺陷的调用路径。`mm/damon/ops-common.c:47` 仍使用旧宏，`arch/arm64/include/asm/pgtable.h:1739` 仍调用旧的导出函数，而 `arch/arm64/mm/contpte.c:374</sub>
- 093ae7a033cf arm64/mm: Optimize loop to reduce redundant operations of contpte_ptep_get (r66, skipped-present): Equivalent optimization already in starting HEAD: arch/arm64/mm/contpte.c:312 has the early-termination loops; :360 has contpte_is_consistent; :369 has the optimized lockless variant. Reverse-apply check of the input pat<br>
  <sub>093ae7a033cf arm64/mm: Optimize loop to reduce redundant operations of contpte_ptep_get（r66，skipped-present）起始 HEAD 中已有等效优化。arch/arm64/mm/contpte.c:312 有提前退出的循环，:360 有 contpte_is_consistent，:369 有优化后的无锁版本。对输入 pat 的反向应用检查</sub>

## Known differences · 已知差异

- `android_vh_look_around` runs once per PTE. On 6.12, `folio_referenced_one()` batches only when the hook has no probes. On 6.18, the MGLRU branch of `folio_referenced_one()` handles one PTE per call. The MGLRU page-table walk and look-around scan use batches.<br>
  <sub>`android_vh_look_around` 逐 PTE 调用。在 6.12 上，只有钩子没有探针时，`folio_referenced_one()` 才批量处理。在 6.18 上，`folio_referenced_one()` 的 MGLRU 分支每次调用只处理一个 PTE。MGLRU 的页表遍历和邻近扫描采用批处理。</sub>
- On 6.12, `folio_referenced_one()` batches only present PTEs (device-private/exclusive entries stay at one per call, as on 6.18), and the new single-entry fast paths in `arch/arm64/include/asm/pgtable.h` use `pte_valid_cont()` like ACK's own helpers.<br>
  <sub>在 6.12 上，`folio_referenced_one()` 仅批处理在场的 PTE（设备私有或独占条目与 6.18 一样，仍每次调用处理一个），且 `arch/arm64/include/asm/pgtable.h` 中新增的单条目快路径与 ACK 自带的辅助函数一样使用 `pte_valid_cont()`。</sub>
- New static inline helpers in `include/linux/pgtable.h`, `include/linux/mmu_notifier.h` and `arch/arm64/include/asm/pgtable.h`; on 6.18 the non-exported `lru_gen_look_around()` in `include/linux/mmzone.h` gains an `nr` argument; it is visible to Rust bindgen, but no Rust code calls it and the KMI gate (official STG plus the stock baseline with Rust exports) shows 0 changes. No struct, enum or export change.<br>
  <sub>在 `include/linux/pgtable.h`、`include/linux/mmu_notifier.h` 和 `arch/arm64/include/asm/pgtable.h` 中新增静态内联辅助函数。在 6.18 上，`include/linux/mmzone.h` 中未导出的 `lru_gen_look_around()` 新增 `nr` 参数。该函数对 Rust bindgen 可见，但没有 Rust 代码调用它，KMI 关卡（官方 STG 加上含 Rust 导出的原厂基线）显示 0 处改动。结构体、枚举和导出均无改动。</sub>
- f166586f74dd (DAMON page-aligned address) only on 6.18; the code it fixes is absent on 6.12.<br>
  <sub>f166586f74dd（DAMON 页对齐地址）仅用于 6.18，其修复的代码在 6.12 上不存在。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动涉及的文件中没有丢失厂商钩子调用位置，结构体、导出和钩子原型均无改动。</sub>
