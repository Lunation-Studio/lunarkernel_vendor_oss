# backport/fs/cve_fixes

Fixes for high-severity CVEs in pipe, exec and coredump that the android16-6.12 (r73, 6.12.69) and android17-6.18 (r66, 6.18.21) bases do not carry. No struct layout, export, syscall or sysctl change. On by default (`[preset] enable = true`): a profile turns it on by listing it. One patch per upstream commit, patch only, no object. A patch is the stable backport for that branch with the mainline commit message where it applies cleanly; otherwise it is hand-ported and carries a `[lunar: …]` line.<br>
<sub>pipe、exec 和 coredump中高危 CVE 的修复，android16-6.12（r73，6.12.69）和android17-6.18（r66，6.18.21）的基线都没有带。结构体布局、导出符号、系统调用和 sysctl 均无变更。默认开启（`[preset] enable = true`），profile 里列出即生效。每笔上游提交对应一个补丁，仅提供补丁，不生成目标文件。能干净打上的用该分支的 stable 回移、提交说明用主线原文；打不上的手工移植，带 `[lunar: …]` 说明。</sub>

## Commits · 提交

| CVE | Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|---|
| [CVE-2026-98260](https://www.cve.org/CVERecord?id=CVE-2026-98260) | [acb03d388181](https://git.kernel.org/torvalds/c/acb03d388181) | exec: Cleanup POSIX timers right after de_thread() | hand port<br><sub>手工移植</sub> | hand port<br><sub>手工移植</sub> |
| [CVE-2026-99203](https://www.cve.org/CVERecord?id=CVE-2026-99203) | [40bb03d3ea6f](https://git.kernel.org/torvalds/c/40bb03d3ea6f) | pipe: preserve existing fasync readers on writer setup failure | [9b0aa2a1d8df](https://git.kernel.org/stable/c/9b0aa2a1d8df) | [4c42ce499ce4](https://git.kernel.org/stable/c/4c42ce499ce4) |
| [CVE-2026-99218](https://www.cve.org/CVERecord?id=CVE-2026-99218) | [61d58591aa01](https://git.kernel.org/torvalds/c/61d58591aa01) | coredump: hold RCU while releasing parked threads | [0fce73efee40](https://git.kernel.org/stable/c/0fce73efee40) | [16e94ed90b1b](https://git.kernel.org/stable/c/16e94ed90b1b) |

A dash means the tree is not affected (the bug came in after that base).<br>
<sub>「—」表示该树不受影响（问题在该基线之后才引入）。</sub>

## Changes against upstream · 与上游的差异

- exec: Cleanup POSIX timers right after de_thread() (6.12): Context-only adaptation: the new posixtimer_exec() helper is placed after the ACK trace_android_rvh_set_task_comm() hook and EXPORT_SYMBOL_GPL(__set_task_comm) that follow __set_task_comm() in this tree; the code change is identical to upstream.<br>
  <sub>exec: Cleanup POSIX timers right after de_thread()（6.12）：Context-only adaptation: the new posixtimer_exec() helper is placed after the ACK trace_android_rvh_set_task_comm() hook and EXPORT_SYMBOL_GPL(__set_task_comm) that follow __set_task_comm() in this tree; the code change is identical to upstream.</sub>
- exec: Cleanup POSIX timers right after de_thread() (6.18): Context-only adaptation: the new posixtimer_exec() helper is placed after the ACK trace_android_rvh_set_task_comm() hook and EXPORT_SYMBOL_GPL(__set_task_comm) that follow __set_task_comm() in this tree; the code change is identical to upstream.<br>
  <sub>exec: Cleanup POSIX timers right after de_thread()（6.18）：Context-only adaptation: the new posixtimer_exec() helper is placed after the ACK trace_android_rvh_set_task_comm() hook and EXPORT_SYMBOL_GPL(__set_task_comm) that follow __set_task_comm() in this tree; the code change is identical to upstream.</sub>

## Checks · 检查

Build check results are in the PR.<br>
<sub>构建检查结果见 PR。</sub>
