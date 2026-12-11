# backport/mm/swap_fixes

Mainline swap, swapfile and shmem swap fixes, including the full-cluster worker reschedule point on 6.18. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>主线的交换、交换文件及 shmem 换出修复，包括 6.18 上满簇工作线程的重新调度点。适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅提供补丁，不含目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [3f778ab1b524](https://git.kernel.org/torvalds/c/3f778ab1b524) | mm/shmem: fix potential dead loop in shmem_unuse() | yes<br><sub>是</sub> | — |
| [de55be42379c](https://git.kernel.org/torvalds/c/de55be42379c) | mm/shmem, swap: fix major fault counting | yes<br><sub>是</sub> | — |
| [3518b931df0c](https://git.kernel.org/torvalds/c/3518b931df0c) | mm, swap: check page poison flag after locking it | yes<br><sub>是</sub> | — |
| [fae859550531](https://git.kernel.org/torvalds/c/fae859550531) | mm, swap: avoid reclaiming irrelevant swap cache | yes<br><sub>是</sub> | — |
| [a733d8de7f1c](https://git.kernel.org/torvalds/c/a733d8de7f1c) | mm, swap: fix swap cache index error when retrying reclaim | yes<br><sub>是</sub> | — |
| [ae38eb210590](https://git.kernel.org/torvalds/c/ae38eb210590) | mm, swap: always lock and check the swap cache folio before use | yes<br><sub>是</sub> | — |
| [cb65082a0ab4](https://git.kernel.org/torvalds/c/cb65082a0ab4) | mm, swap: fix memory leak in setup_clusters() error path | — | yes<br><sub>是</sub> |
| [f9e82f99b377](https://git.kernel.org/torvalds/c/f9e82f99b377) | mm/swapfile: fix list iteration when next node is removed during discard | — | yes<br><sub>是</sub> |
| [66366d291f66](https://git.kernel.org/torvalds/c/66366d291f66) | mm/swap: add cond_resched() in swap_reclaim_full_clusters to prevent softlockup | — | yes<br><sub>是</sub> |
| [4f93f0956f44](https://git.kernel.org/torvalds/c/4f93f0956f44) | mm/swap: clarify unreachable cond_resched() in swap_reclaim_full_clusters | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出上下文调整的补丁，都带有一行 `[lunar: …]` 标记。</sub>

- de55be42379c (6.12): Move accounting after ACK large-entry splitting and shmem_swapin_cluster succeed, retaining the existing swapin path and vendor hooks.<br>
  <sub>de55be42379c（6.12）将计数移到 ACK 大条目拆分和 shmem_swapin_cluster 均成功之后，保留现有换入路径和厂商钩子。</sub>
- 3518b931df0c (6.12): Retain ACK swap_cache_get_folio with its integrated readahead accounting and direct-swapin vendor branches while moving page selection and poison validation under the folio lock.<br>
  <sub>3518b931df0c（6.12）保留 ACK 的 swap_cache_get_folio 及其内置的预读计数和直接换入的厂商分支，将选页和中毒状态检查移到持有 folio 锁期间执行。</sub>
- a733d8de7f1c (6.12): Keep an immutable lookup_entry for retries and a separate validated folio-base entry for ACK TTRS_DIRECT cache deletion and slot freeing.<br>
  <sub>a733d8de7f1c（6.12）保留一个不可变的 lookup_entry 供重试使用，另用一个经过校验的 folio 起始条目供 ACK TTRS_DIRECT 删除缓存和释放槽位。</sub>
- ae38eb210590 (6.12): Validate reclaim against immutable lookup_entry while retaining ACK direct freeing and older lookup accounting, and adapt the lookup comments to the existing API.<br>
  <sub>ae38eb210590（6.12）用不可变的 lookup_entry 校验回收，保留 ACK 的直接释放和旧版查找计数，并按现有 API 调整查找相关注释。</sub>
- f9e82f99b377 (6.18): Replace ACK NUMA availability-list iteration with the existing global active list and remove the unused nid variable to preserve upstream discard restart semantics.<br>
  <sub>f9e82f99b377（6.18）改用现有的全局活跃链表，替代对 ACK NUMA 可用链表的遍历，并移除未使用的 nid 变量，以保留上游 discard 的重启语义。</sub>

## Checked and left out · 已检查但未纳入

- None.<br>
  <sub>无。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动涉及的文件保留了所有厂商钩子调用点。结构体、导出符号和钩子原型均未改动。</sub>
