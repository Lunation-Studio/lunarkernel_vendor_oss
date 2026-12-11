# backport/mm/anon_reuse_no_drain

Mainline 7.3 [8d596d8b81ef](https://git.kernel.org/torvalds/c/8d596d8b81ef) "mm: avoid unnecessary lru drain for wp_can_reuse_anon_folio()", for android16-6.12 (r73) and android17-6.18 (r66). Patch only, no object.<br>
<sub>主线 7.3 提交 [8d596d8b81ef](https://git.kernel.org/torvalds/c/8d596d8b81ef)“mm: avoid unnecessary lru drain for wp_can_reuse_anon_folio()”，适用于 android16-6.12（r73）和 android17-6.18（r66）。仅提供补丁，无目标文件。</sub>

The early refcount check in `wp_can_reuse_anon_folio()` counts the possible reference from a per-CPU lru_add cache, so a folio that cannot be reused anyway no longer triggers `lru_add_drain()`.<br>
<sub>`wp_can_reuse_anon_folio()` 提前检查引用计数时，会计入每 CPU 的 lru_add 缓存可能持有的引用，因此本就无法复用的 folio 不再触发 `lru_add_drain()`。</sub>

## Changes against upstream · 与上游的差异

- 6.12 has no large-folio reuse path (`__wp_can_reuse_large_anon_folio()`), so the two flags are read before the early `folio_test_large()` return.<br>
  <sub>6.12 没有大 folio 的复用路径（`__wp_can_reuse_large_anon_folio()`），因此在 `folio_test_large()` 检查触发提前返回前读取这两个标志。</sub>

## Not included · 未纳入的补丁

Patches 2 to 4 of the series (`do_swap_page()`) depend on the swap table rework (mainline 7.0 "swap table phase II"), which is not backported.<br>
<sub>该系列的第 2 至第 4 个补丁（`do_swap_page()`）依赖交换表重构（主线 7.0 的“swap table phase II”），这项重构未回移。</sub>

KMI: no header, export or hook prototype change.<br>
<sub>KMI 涉及的头文件、导出符号和钩子原型均无变更。</sub>
