# backport/mm/thp_fixes

Mainline transparent huge page and mTHP fixes. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>主线透明大页和 mTHP 修复。适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅提供补丁，不含目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [34d7cf637c43](https://git.kernel.org/torvalds/c/34d7cf637c43) | mm: don't try THP alignment for FS without get_unmapped_area | yes<br><sub>是</sub> | — |
| [62e72d2cf702](https://git.kernel.org/torvalds/c/62e72d2cf702) | mm, madvise: fix potential workingset node list_lru leaks | yes<br><sub>是</sub> | — |
| [fa493f50df3a](https://git.kernel.org/torvalds/c/fa493f50df3a) | mm: huge_memory: fix the check for allowed huge orders in shmem | yes<br><sub>是</sub> | — |
| [f8a01513f574](https://git.kernel.org/torvalds/c/f8a01513f574) | mm/khugepaged: do not fail collapse_pte_mapped_thp() on SCAN_PMD_NULL | yes<br><sub>是</sub> | — |
| [074f027d15c1](https://git.kernel.org/torvalds/c/074f027d15c1) | mm/khugepaged: guard is_zero_pfn() calls with pte_present() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [a9920428f194](https://git.kernel.org/torvalds/c/a9920428f194) | mm/khugepaged: fix inconsistent MMF_VM_HUGEPAGE flag due to allocation failure order | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [b89a64105622](https://git.kernel.org/torvalds/c/b89a64105622) | mm/khugepaged: avoid underflow in madvise_collapse for sub-PMD MADV_COLLAPSE | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [20dab9d72acd](https://git.kernel.org/torvalds/c/20dab9d72acd) | mm: huge_memory: fix kobject cleanup in thpsize_create error | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [1bdcfcbeaddd](https://git.kernel.org/torvalds/c/1bdcfcbeaddd) | mm/huge_memory: fix rejection of swap cache folios with a mapping | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出补丁上下文调整的补丁，都有一行 `[lunar: …]` 说明。</sub>

- f8a01513f574 (6.12): Use ACK’s page-based set_huge_pmd()/do_set_pmd() APIs and retain its PageTransHuge check while adding missing page-table allocation.<br>
  <sub>f8a01513f574（6.12）使用 ACK 基于页的 set_huge_pmd()/do_set_pmd() API，保留 ACK 的 PageTransHuge 检查，并补上缺失的页表分配。</sub>
- a9920428f194 (6.12): Use ACK’s test_and_set_bit() flag API and free the allocated khugepaged_mm_slot object to match its existing slot allocation and teardown.<br>
  <sub>a9920428f194（6.12）使用 ACK 的 test_and_set_bit() 标志位 API，并释放已分配的 khugepaged_mm_slot 对象，与现有的槽位分配和清理流程保持一致。</sub>
- b89a64105622 (6.12): Keep ACK’s prev initialization, eligibility check and alignment expressions. The early return preserves the caller and vendor-hook contracts.<br>
  <sub>b89a64105622（6.12）保留 ACK 对 prev 的初始化、适用条件检查和对齐表达式。提前返回仍符合调用方和厂商钩子的约定。</sub>
- 1bdcfcbeaddd (6.18): Reject mapped non-anon swapcache folios in ACK's __folio_split() after vendor bypass hooks but before unmapping or freezing, using existing cleanup and avoiding the upstream split refactor.<br>
  <sub>1bdcfcbeaddd（6.18）在 ACK 的 __folio_split() 中，于厂商旁路钩子之后、解除映射或冻结之前，拒绝交换缓存中已映射的非匿名 folio，复用现有清理流程，避开上游的拆分逻辑重构。</sub>

## Checked and left out · 已检查但未纳入

- None.<br>
  <sub>无。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动文件中的厂商钩子调用点均已保留，结构体、导出符号和钩子原型均未改动。</sub>
