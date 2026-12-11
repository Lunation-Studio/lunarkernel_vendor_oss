# backport/mm/cve_fixes

Fixes for high-severity CVEs in THP huge zero page, rmap anon_vma publication and page cache insertion that the android16-6.12 (r73, 6.12.69) and android17-6.18 (r66, 6.18.21) bases do not carry. No struct layout, export, syscall or sysctl change. On by default (`[preset] enable = true`): a profile turns it on by listing it. One patch per upstream commit, patch only, no object. A patch is the stable backport for that branch with the mainline commit message where it applies cleanly; otherwise it is hand-ported and carries a `[lunar: …]` line.<br>
<sub>THP 大零页、rmap 的 anon_vma 发布和页缓存插入中高危 CVE 的修复，android16-6.12（r73，6.12.69）和android17-6.18（r66，6.18.21）的基线都没有带。结构体布局、导出符号、系统调用和 sysctl 均无变更。默认开启（`[preset] enable = true`），profile 里列出即生效。每笔上游提交对应一个补丁，仅提供补丁，不生成目标文件。能干净打上的用该分支的 stable 回移、提交说明用主线原文；打不上的手工移植，带 `[lunar: …]` 说明。</sub>

## Commits · 提交

| CVE | Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|---|
| [CVE-2026-74591](https://www.cve.org/CVERecord?id=CVE-2026-74591) | [86da3f7e1e60](https://git.kernel.org/torvalds/c/86da3f7e1e60) | mm/filemap: __filemap_add_folio() restore index before retrying | — | [4917e3ebcab5](https://git.kernel.org/stable/c/4917e3ebcab5) |
| [CVE-2026-74632](https://www.cve.org/CVERecord?id=CVE-2026-74632) | [33192a26cdde](https://git.kernel.org/torvalds/c/33192a26cdde) | mm/huge_memory: fix huge_zero_pfn race | [6024f6d0d9b9](https://git.kernel.org/stable/c/6024f6d0d9b9) | [105d04edbec8](https://git.kernel.org/stable/c/105d04edbec8) |
| [CVE-2026-98507](https://www.cve.org/CVERecord?id=CVE-2026-98507) | [b6ac0b3f6013](https://git.kernel.org/torvalds/c/b6ac0b3f6013) | mm/rmap: fix missing barrier between anon_vma init and vma->anon_vma publish | hand port<br><sub>手工移植</sub> | hand port<br><sub>手工移植</sub> |

A dash means the tree is not affected (the bug came in after that base).<br>
<sub>「—」表示该树不受影响（问题在该基线之后才引入）。</sub>

## Changes against upstream · 与上游的差异

- mm/rmap: fix missing barrier between anon_vma init and vma->anon_vma publish (6.12): Context-only adaptation: ACK still links the new chain with anon_vma_chain_link() instead of the later anon_vma_chain_assign()/anon_rmap_tree_insert() split, so only the store to vma->anon_vma is converted to smp_store_release() ahead of that unchanged call.<br>
  <sub>mm/rmap: fix missing barrier between anon_vma init and vma->anon_vma publish（6.12）：Context-only adaptation: ACK still links the new chain with anon_vma_chain_link() instead of the later anon_vma_chain_assign()/anon_rmap_tree_insert() split, so only the store to vma->anon_vma is converted to smp_store_release() ahead of that unchanged call.</sub>
- mm/rmap: fix missing barrier between anon_vma init and vma->anon_vma publish (6.18): Context-only adaptation: ACK still links the new chain with anon_vma_chain_link() instead of the later anon_vma_chain_assign()/anon_rmap_tree_insert() split, so only the store to vma->anon_vma is converted to smp_store_release() ahead of that unchanged call.<br>
  <sub>mm/rmap: fix missing barrier between anon_vma init and vma->anon_vma publish（6.18）：Context-only adaptation: ACK still links the new chain with anon_vma_chain_link() instead of the later anon_vma_chain_assign()/anon_rmap_tree_insert() split, so only the store to vma->anon_vma is converted to smp_store_release() ahead of that unchanged call.</sub>

## Checks · 检查

Build check results are in the PR.<br>
<sub>构建检查结果见 PR。</sub>
