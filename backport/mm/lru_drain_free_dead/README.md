# backport/mm/lru_drain_free_dead

Mainline 7.2 [9669b87065a6](https://git.kernel.org/torvalds/c/9669b87065a6) "mm/lruvec: preemptively free dead folios during lru_add drain", for android16-6.12 (r73) and android17-6.18 (r66). Patch only, no object.<br>
<sub>回移主线 7.2 提交 [9669b87065a6](https://git.kernel.org/torvalds/c/9669b87065a6)“mm/lruvec: preemptively free dead folios during lru_add drain”，适用于 android16-6.12（r73）和 android17-6.18（r66）。仅含补丁，不生成目标文件。</sub>

When `folio_batch_move_lru()` drains an lru_add batch, folios whose only reference is the batch (`folio_ref_freeze(folio, 1)`) are freed with `free_unref_folios()` instead of being added to the LRU and removed again in `folios_put_refs()`.<br>
<sub>`folio_batch_move_lru()` 清空 lru_add 批次时，如果某个 folio 仅被该批次引用（`folio_ref_freeze(folio, 1)`），就用 `free_unref_folios()` 直接释放，省去加入 LRU 后再由 `folios_put_refs()` 移除的步骤。</sub>

## Changes against upstream · 与上游的差异

- ACK spells the unlock `unlock_page_lruvec_irqrestore()`.<br>
  <sub>ACK 的解锁函数名为 `unlock_page_lruvec_irqrestore()`。</sub>
- The fast path runs only while none of these vendor hooks has a probe (`trace_android_vh_<name>_enabled()`):<br>
  <sub>仅当以下厂商钩子均未挂接探针时才走快速路径（通过 `trace_android_vh_<name>_enabled()` 检查）。</sub>
  - free hooks in `folios_put_refs()`: 6.12 `folios_put_refs_direct_free`, `folios_put_refs_direct_free_extent`; 6.18 `folios_put_direct_free`;<br>
    <sub>`folios_put_refs()` 中的释放钩子包括 6.12 的 `folios_put_refs_direct_free` 和 `folios_put_refs_direct_free_extent`，以及 6.18 的 `folios_put_direct_free`。</sub>
  - lru add and del hooks in `include/linux/mm_inline.h`: `lru_gen_add_folio_skip`, `lruvec_add_folio`, `lru_gen_del_folio_skip`, `lruvec_del_folio`.<br>
    <sub>`include/linux/mm_inline.h` 中用于加入和移出 LRU 的钩子包括 `lru_gen_add_folio_skip`、`lruvec_add_folio`、`lru_gen_del_folio_skip` 和 `lruvec_del_folio`。</sub>

  A dead folio on the fast path is neither added to the LRU, nor removed from it in `__page_cache_release()`, nor passed through `folios_put_refs()`, so a module hooked there would miss it. With a probe attached, the drain behaves exactly as in ACK. The drain checks each folio. A probe registered during a drain sees only folios processed after registration, as with any tracepoint.<br>
<sub>走快速路径时，待释放的 folio 不会加入 LRU，不会在 `__page_cache_release()` 中从 LRU 移除，也不会经过 `folios_put_refs()`，因此挂接在这些位置的模块看不到该 folio。挂接探针后，清空批次的行为与 ACK 完全一致。清空批次时逐个检查 folio。跟其他跟踪点一样，探针只能看到注册后处理的 folio。</sub>
- The `if (!folio) continue;` that upstream adds to `folios_put_refs()` sits before every hook call there.<br>
  <sub>上游在 `folios_put_refs()` 中新增的 `if (!folio) continue;` 放在该函数内所有钩子调用之前。</sub>

## Known differences · 已知差异

- Stock `mi_extent_pool.ko` attaches `folios_put_refs_direct_free_extent` and stock zram attaches the LRU removal hooks. These probes disable the fast path.<br>
  <sub>原厂 `mi_extent_pool.ko` 挂接 `folios_put_refs_direct_free_extent`，原厂 zram 挂接移出 LRU 的钩子。这些探针会禁用快速路径。</sub>
- KMI: no header, export or hook prototype change.<br>
  <sub>KMI 的头文件、导出符号和钩子原型均无变化。</sub>
