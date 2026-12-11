# backport/kernel/cve_fixes

Fixes for high-severity CVEs in futex, signal/exit, POSIX CPU timers and arm64 ptrace that the android16-6.12 (r73, 6.12.69) and android17-6.18 (r66, 6.18.21) bases do not carry. No struct layout, export, syscall or sysctl change. On by default (`[preset] enable = true`): a profile turns it on by listing it. One patch per upstream commit, patch only, no object. A patch is the stable backport for that branch with the mainline commit message where it applies cleanly; otherwise it is hand-ported and carries a `[lunar: …]` line.<br>
<sub>futex、signal/exit、POSIX CPU 定时器和 arm64 ptrace中高危 CVE 的修复，android16-6.12（r73，6.12.69）和android17-6.18（r66，6.18.21）的基线都没有带。结构体布局、导出符号、系统调用和 sysctl 均无变更。默认开启（`[preset] enable = true`），profile 里列出即生效。每笔上游提交对应一个补丁，仅提供补丁，不生成目标文件。能干净打上的用该分支的 stable 回移、提交说明用主线原文；打不上的手工移植，带 `[lunar: …]` 说明。</sub>

## Commits · 提交

| CVE | Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|---|
| [CVE-2026-90003](https://www.cve.org/CVERecord?id=CVE-2026-90003) | [a3b8d46fe401](https://git.kernel.org/torvalds/c/a3b8d46fe401) | futex: Prevent rcuwait use-after-free during requeue PI | [244f301759fd](https://git.kernel.org/stable/c/244f301759fd) | [7d1559126d86](https://git.kernel.org/stable/c/7d1559126d86) |
| [CVE-2026-90347](https://www.cve.org/CVERecord?id=CVE-2026-90347) | [88b839ce497c](https://git.kernel.org/torvalds/c/88b839ce497c) | arm64: ptrace: Keep 'orig_x0' in-sync with x0 on syscall entry | [ce17c651a90e](https://git.kernel.org/stable/c/ce17c651a90e) | [e9e2854fcff5](https://git.kernel.org/stable/c/e9e2854fcff5) |
| [CVE-2026-97903](https://www.cve.org/CVERecord?id=CVE-2026-97903) | [cdd812d0683d](https://git.kernel.org/torvalds/c/cdd812d0683d) | exit: hold a reference to thread_pid across proc_flush_pid | — | [bcb0936862f2](https://git.kernel.org/stable/c/bcb0936862f2) |
| [CVE-2026-98256](https://www.cve.org/CVERecord?id=CVE-2026-98256) | [d2710c8d938a](https://git.kernel.org/torvalds/c/d2710c8d938a) | signal: Prevent exec() race | — | hand port<br><sub>手工移植</sub> |
| [CVE-2026-98258](https://www.cve.org/CVERecord?id=CVE-2026-98258) | [c21eaa72f02f](https://git.kernel.org/torvalds/c/c21eaa72f02f) | posix-cpu-timers: Prevent freeing a timer which is queued on the expiry list | — | [9971dac1a778](https://git.kernel.org/stable/c/9971dac1a778) |

A dash means the tree is not affected (the bug came in after that base).<br>
<sub>「—」表示该树不受影响（问题在该基线之后才引入）。</sub>

## Changes against upstream · 与上游的差异

- signal: Prevent exec() race (6.18): ACK 6.18 still calls sched_mm_cid_exit_signals() before setting PF_EXITING in exit_signals(), so that call is kept and moved into the new siglock-protected section, which matches the lock order already used by the old slow path.<br>
  <sub>signal: Prevent exec() race（6.18）：ACK 6.18 still calls sched_mm_cid_exit_signals() before setting PF_EXITING in exit_signals(), so that call is kept and moved into the new siglock-protected section, which matches the lock order already used by the old slow path.</sub>

## Checks · 检查

Build check results are in the PR.<br>
<sub>构建检查结果见 PR。</sub>
