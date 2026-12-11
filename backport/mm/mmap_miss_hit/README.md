# backport/mm/mmap_miss_hit

Mainline 7.2 series "mm/filemap: tighten mmap_miss hit accounting", for android16-6.12 (r73) and android17-6.18 (r66). Patch only, no object.<br>
<sub>主线 7.2 补丁系列“mm/filemap: tighten mmap_miss hit accounting”适用于 android16-6.12（r73）和 android17-6.18（r66）。仅提供补丁，不含目标文件。</sub>

1. [0b9c0aeba938](https://git.kernel.org/torvalds/c/0b9c0aeba938) "count only the faulting address as a mmap hit": `filemap_map_pages()` decreases `mmap_miss` by one for each folio that maps the faulting address (`VM_FAULT_NOPAGE`, not workingset), instead of by one for every page that fault-around maps.<br>
   <sub>[0b9c0aeba938](https://git.kernel.org/torvalds/c/0b9c0aeba938) “count only the faulting address as a mmap hit”。`filemap_map_pages()` 原先对 fault-around 映射的每个页将 `mmap_miss` 减一，现在仅对映射了触发缺页的地址的 folio（`VM_FAULT_NOPAGE`，且没有 workingset 标记）减一。</sub>
2. [9b0fcac3cfe7](https://git.kernel.org/torvalds/c/9b0fcac3cfe7) "do not count FAULT_FLAG_TRIED retries as mmap hits".<br>
   <sub>[9b0fcac3cfe7](https://git.kernel.org/torvalds/c/9b0fcac3cfe7) “do not count FAULT_FLAG_TRIED retries as mmap hits”。</sub>

## Changes against upstream · 与上游的差异

- 6.12: ACK packs the readahead order into `mmap_miss` (`struct file_ra_state_mmap_miss`, `DEFINE_RA_MMAP_MISS`, `include/linux/fs.h`) to keep `struct file_ra_state` unchanged, so the decrement goes through `ra_mmap_miss->mmap_miss`. 6.12 `filemap_map_folio_range()` has no `file_end` argument.<br>
  <sub>在 6.12 中，ACK 将预读阶数编码到 `mmap_miss` 中（`struct file_ra_state_mmap_miss`、`DEFINE_RA_MMAP_MISS`、`include/linux/fs.h`），以保持 `struct file_ra_state` 不变，因此通过 `ra_mmap_miss->mmap_miss` 执行递减。6.12 的 `filemap_map_folio_range()` 没有 `file_end` 参数。</sub>
- Vendor hooks `filemap_pages`, `filemap_folio_mapped`, `filemap_map_pages` (6.12) and `map_order0_folio` (6.18) stay in place with the same arguments.<br>
  <sub>厂商钩子 `filemap_pages`、`filemap_folio_mapped`、`filemap_map_pages`（6.12）和 `map_order0_folio`（6.18）均保留，参数不变。</sub>

## Known differences · 已知差异

- `vh_filemap_map_pages` still gets the same `ret`; `mmap_miss` is now updated inside the loop rather than after `rcu_read_unlock()`, so a module reading `f_ra.mmap_miss` from that hook sees the final value, as before.<br>
  <sub>`vh_filemap_map_pages` 仍收到相同的 `ret`。`mmap_miss` 的更新从 `rcu_read_unlock()` 之后移到循环内，因此模块通过该钩子读取 `f_ra.mmap_miss` 时，仍和以前一样读到最终值。</sub>
- KMI: no header, export or hook prototype change.<br>
  <sub>KMI 相关的头文件、导出符号和钩子原型均保持不变。</sub>
