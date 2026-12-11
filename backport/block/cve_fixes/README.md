# backport/block/cve_fixes

Fixes for high-severity CVEs in user space vector validation in bio page extraction that the android17-6.18 (r66, 6.18.21) bases do not carry. No struct layout, export, syscall or sysctl change. Off by default (`[preset] enable = false`), like the other block layer backports: a profile turns it on by listing it and setting `CONFIG_LUNAR_BACKPORT_BLOCK_CVE_FIXES=y`. One patch per upstream commit, patch only, no object. A patch is the stable backport for that branch with the mainline commit message where it applies cleanly; otherwise it is hand-ported and carries a `[lunar: …]` line.<br>
<sub>bio 取页时对用户态向量的校验中高危 CVE 的修复，android17-6.18（r66，6.18.21）的基线都没有带。结构体布局、导出符号、系统调用和 sysctl 均无变更。和其他块层回移一样默认关闭（`[preset] enable = false`），要启用需在 profile 中列出并设置 `CONFIG_LUNAR_BACKPORT_BLOCK_CVE_FIXES=y`。每笔上游提交对应一个补丁，仅提供补丁，不生成目标文件。能干净打上的用该分支的 stable 回移、提交说明用主线原文；打不上的手工移植，带 `[lunar: …]` 说明。</sub>

## Commits · 提交

| CVE | Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|---|
| [CVE-2026-89584](https://www.cve.org/CVERecord?id=CVE-2026-89584) | [14b007e17881](https://git.kernel.org/torvalds/c/14b007e17881) | block: validate user space vectors during extraction | — | hand port<br><sub>手工移植</sub> |

A dash means the tree is not affected (the bug came in after that base).<br>
<sub>「—」表示该树不受影响（问题在该基线之后才引入）。</sub>

## Changes against upstream · 与上游的差异

- block: validate user space vectors during extraction (6.18): This tree predates iov_iter_extract_bvecs() and the bounce-read path, so the user-vector alignment check is done in __bio_iov_iter_get_pages() before iov_iter_extract_pages(), the pinned-page release on -EINVAL happens after the extraction loop, and the lib/iov_iter.c and uio.h hunks are dropped (bio_iov_iter_get_pages() is not exported here, so the KMI is unchanged).<br>
  <sub>block: validate user space vectors during extraction（6.18）：This tree predates iov_iter_extract_bvecs() and the bounce-read path, so the user-vector alignment check is done in __bio_iov_iter_get_pages() before iov_iter_extract_pages(), the pinned-page release on -EINVAL happens after the extraction loop, and the lib/iov_iter.c and uio.h hunks are dropped (bio_iov_iter_get_pages() is not exported here, so the KMI is unchanged).</sub>

## Checks · 检查

Build check results are in the PR.<br>
<sub>构建检查结果见 PR。</sub>
