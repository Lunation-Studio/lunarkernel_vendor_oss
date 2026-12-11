# backport/kernel/sched_fixes

Mainline scheduler fixes: EEVDF lag clamping during delayed dequeue, wakeup preemption with delayed entities, forked-entity `rel_deadline`, `cpu_util()` runnable boost, PELT period count, deadline timer expiry and dl_server bandwidth, hrtick on the donor, `migrate_disable_switch()` locking. No struct layout, export, hook prototype, sysctl, `sched_feat` or tracepoint change. For android16-6.12 (r73) and android17-6.18 (r66). Off by default (`[preset] enable = false`): a profile turns it on by listing it and setting `CONFIG_LUNAR_BACKPORT_KERNEL_SCHED_FIXES=y`. One patch per upstream commit, patch only, no object.<br>
<sub>主线调度器修复涵盖 EEVDF 延迟出队时的滞后量限幅、涉及延迟实体的唤醒抢占、fork 创建的实体的 `rel_deadline`、`cpu_util()` 的可运行负载加成、PELT 周期计数、deadline 定时器到期和 dl_server 带宽、供体任务上的 hrtick，以及 `migrate_disable_switch()` 的加锁。结构体布局、导出符号、钩子原型、sysctl、`sched_feat` 和跟踪点均无改动。适用于 android16-6.12（r73）和 android17-6.18（r66）。默认关闭（`[preset] enable = false`）。profile 列出此项并设置 `CONFIG_LUNAR_BACKPORT_KERNEL_SCHED_FIXES=y` 即可启用。每个上游提交对应一个补丁，仅提供补丁，无独立目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>标题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [41d4200b7103](https://git.kernel.org/torvalds/c/41d4200b7103) | sched/deadline: Restore dl_server bandwidth on non-destructive root domain changes | yes<br><sub>是</sub> | — |
| [942b8db96500](https://git.kernel.org/torvalds/c/942b8db96500) | sched: Fix migrate_disable_switch() locking | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [e38e5299747b](https://git.kernel.org/torvalds/c/e38e5299747b) | sched/hrtick: Fix hrtick() vs. scheduling context | yes<br><sub>是</sub> | — |
| [94894c9c477e](https://git.kernel.org/torvalds/c/94894c9c477e) | sched/rt: Skip currently executing CPU in rto_next_cpu() | yes<br><sub>是</sub> | — |
| [059258b0d424](https://git.kernel.org/torvalds/c/059258b0d424) | sched/fair: Prevent negative lag increase during delayed dequeue | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [c5cd6fd75b6a](https://git.kernel.org/torvalds/c/c5cd6fd75b6a) | sched/fair: Fix the negative lag increase fix | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3da56dc063cd](https://git.kernel.org/torvalds/c/3da56dc063cd) | sched/fair: Clear rel_deadline when initializing forked entities | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [ac8e69e69363](https://git.kernel.org/torvalds/c/ac8e69e69363) | sched/fair: Fix wakeup_preempt_fair() vs delayed dequeue | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [9f6d929ee2c6](https://git.kernel.org/torvalds/c/9f6d929ee2c6) | sched/fair: Fix wakeup_preempt_fair() for not waking up task | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [29922fdfc2a4](https://git.kernel.org/torvalds/c/29922fdfc2a4) | sched/fair: Fix cpu_util runnable_avg arithmetic | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [f549101187c8](https://git.kernel.org/torvalds/c/f549101187c8) | sched/deadline: check start_dl_timer expiry with ktime_before() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [a0c755e574e3](https://git.kernel.org/torvalds/c/a0c755e574e3) | sched/pelt: Fix u32 truncation of the PELT period count | yes<br><sub>是</sub> | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出补丁上下文调整的补丁，都带有一行 `[lunar: …]` 说明。</sub>

- 059258b0d424 (6.12): Use ACK entity_lag(avruntime, se) and nr_running accounting while retaining its delayed-dequeue vendor veto.<br>
  <sub>059258b0d424（6.12）使用 ACK 的 `entity_lag(avruntime, se)` 和 `nr_running` 计数，保留厂商对延迟出队的否决逻辑。</sub>
- c5cd6fd75b6a (6.12): Use ACK entity_lag(avruntime, se) when comparing the adjusted lag against the current vruntime.<br>
  <sub>c5cd6fd75b6a（6.12）比较调整后的滞后量与当前 `vruntime` 时，使用 ACK 的 `entity_lag(avruntime, se)`。</sub>
- ac8e69e69363 (6.12): Share delayed EEVDF cleanup through a private helper while retaining ACK PICK_BUDDY selection, boolean short-preemption logic and vendor bypasses.<br>
  <sub>ac8e69e69363（6.12）通过内部辅助函数共用 EEVDF 延迟实体清理逻辑，保留 ACK 的 `PICK_BUDDY` 选择、布尔型短任务抢占逻辑和厂商旁路。</sub>
- ac8e69e69363 (6.18): Adapt to ACK check_preempt_wakeup_fair() and do_preempt_short. The wakeup check uses a private pick_next_eevdf() helper (EEVDF pick plus delayed-entity dequeue) so that the ACK PICK_BUDDY shortcut in pick_next_entity() stays out of the preemption decision; pick_next_entity() keeps its signature and buddy selection.<br>
  <sub>ac8e69e69363（6.18）适配 ACK 的 `check_preempt_wakeup_fair()` 和 `do_preempt_short`。唤醒检查使用内部辅助函数 `pick_next_eevdf()`（执行 EEVDF 选择并将延迟实体出队），使 `pick_next_entity()` 中 ACK 的 `PICK_BUDDY` 快捷路径不参与抢占决策。`pick_next_entity()` 保留原有签名和 buddy 选择逻辑。</sub>
- 9f6d929ee2c6 (6.12): Test ACK nr_running before retrying delayed cleanup in check_preempt_wakeup_fair().<br>
  <sub>9f6d929ee2c6（6.12）在 `check_preempt_wakeup_fair()` 中重试清理延迟实体前，先检查 ACK 的 `nr_running`。</sub>

## Checked and left out · 已检查但未纳入

- abfc01077df6 sched: Fix do_set_cpus_allowed() locking, and its fix af13e5e437dc (both trees): `do_set_cpus_allowed()` would take the rq lock itself. WALT's `migrate_tasks()` (CPU halt drain, `sched/walt/walt_halt.c`, also in the stock `sched-walt.ko`) calls the exported `select_fallback_rq()` with the rq lock and `pi_lock` held, the same pattern upstream fixed in `__balance_push_cpu_stop()` with af13e5e437dc; when the fallback reaches the cpuset or possible-mask step it would take the held rq lock again and lock up the CPU. Left out; the old pi_lock-only path stays.<br>
  <sub>abfc01077df6 sched: Fix do_set_cpus_allowed() locking 及其修复 af13e5e437dc（两棵源码树）。应用后，`do_set_cpus_allowed()` 会自行获取 `rq` 锁。WALT 的 `migrate_tasks()`（CPU 停止时迁出任务，位于 `sched/walt/walt_halt.c`，原厂 `sched-walt.ko` 中也有）会在持有 `rq` 锁和 `pi_lock` 的情况下调用导出的 `select_fallback_rq()`。上游通过 af13e5e437dc 在 `__balance_push_cpu_stop()` 中修复了同样的加锁问题。回退流程走到 `cpuset` 或可能 CPU 掩码这一步时，会再次获取已持有的 `rq` 锁，导致 CPU 卡死。因此未纳入，保留原先仅持有 `pi_lock` 的路径。</sub>
- dae5c0292080 sched/rt,dl: Skip migrate-disabled tasks when picking a push candidate (both trees): upstream drops pinned tasks from the push pick because its `push_cpu_stop()` fallback (push the running task away so the pinned one can run) always fails a re-pick check. In ACK that fallback works (6.12 revalidation has no re-pick; with proxy execution on, the local stopper path skips it), and the filter would make `push_rt_task()` return before reaching it, so a pinned lower-priority RT task could wait behind the running one. Left out.<br>
  <sub>dae5c0292080 sched/rt,dl: Skip migrate-disabled tasks when picking a push candidate（两棵源码树）。上游在选择推出候选任务时排除固定在当前 CPU 上的任务，因为其 `push_cpu_stop()` 回退路径（把正在运行的任务迁走，让固定在当前 CPU 上的任务运行）总是无法通过重新选择时的检查。该回退路径在 ACK 中有效（6.12 的复查无需重新选择，启用代理执行时，本地 stopper 路径会跳过重新选择）。加上这项过滤会让 `push_rt_task()` 在进入回退路径前返回，导致固定在当前 CPU 上的较低优先级 RT 任务可能需要等当前任务运行完。未纳入。</sub>
- 94894c9c477e sched/rt: Skip currently executing CPU in rto_next_cpu() (6.18): r66 already has it.<br>
  <sub>94894c9c477e sched/rt: Skip currently executing CPU in rto_next_cpu()（6.18）。r66 已包含此提交。</sub>

## Known differences · 已知差异

- 942b8db96500: `migrate_disable_switch()` now runs at the start of `__schedule()` (after the `android_vh_lock_delay_schedule` skip), under `task_rq_lock()`, on every schedule of a migrate-disabled task instead of only on a real switch. Affinity, enqueue and dequeue hooks (WALT) see the pinned `prev` earlier; the hook calls and their arguments are unchanged.<br>
  <sub>942b8db96500 的 `migrate_disable_switch()` 现于 `__schedule()` 开头执行（在 `android_vh_lock_delay_schedule` 的跳过判断之后），并由 `task_rq_lock()` 加锁。每次调度禁用迁移的任务时都会执行，包括未实际切换任务的情况。WALT 的亲和性、入队和出队钩子更早看到已固定在当前 CPU 上的 `prev`，钩子调用及其参数保持不变。</sub>
- 059258b0d424 / c5cd6fd75b6a: a delayed entity's negative lag can no longer grow while it waits, and re-placing it now also happens when negative lag was clamped, so the existing `__dequeue_entity`, `place_entity` and `__enqueue_entity` hooks run in that case too.<br>
  <sub>059258b0d424 / c5cd6fd75b6a 使延迟实体的负滞后量在等待期间不会继续变负。负滞后量被限幅时，现在也会重新放置该实体，因此这种情况下也会调用现有的 `__dequeue_entity`、`place_entity` 和 `__enqueue_entity` 钩子。</sub>
- Wakeup preemption (two commits): when EEVDF would pick a delayed entity during the wakeup check, it is dequeued there, which can call the dequeue hooks from `check_preempt_wakeup_fair()`. The vendor `check_preempt_wakeup_fair` and `ignore` hooks still decide first; the retry does not call them again.<br>
  <sub>唤醒抢占（两个提交）。如果 EEVDF 在唤醒检查中选中延迟实体，就会就地将其出队，因此可能从 `check_preempt_wakeup_fair()` 调用出队钩子。仍由厂商的 `check_preempt_wakeup_fair` 和 `ignore` 钩子先作判断，重试时不会再次调用它们。</sub>
- `rto_next_cpu()` rejects the current CPU after the `android_rvh_rto_next_cpu` hook (6.12), so a vendor-chosen self CPU is skipped.<br>
  <sub>`rto_next_cpu()` 在 `android_rvh_rto_next_cpu` 钩子之后排除当前 CPU（6.12），因此即使厂商选中了当前 CPU，也会跳过它。</sub>
- `cpu_util()` with boost now adds or removes the task's `runnable_avg` with its `util_avg`, so runnable-boosted estimates for a migrating task change (fair EAS path; WALT does its own placement).<br>
  <sub>启用加成时，`cpu_util()` 现在会在加上或减去任务的 `util_avg` 时，同步加上或减去其 `runnable_avg`。因此，迁移任务计入可运行负载加成后的估算值会变化（fair EAS 路径，WALT 自行选择 CPU）。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动涉及的文件中，厂商钩子的调用点均保留。结构体、导出符号和钩子原型均无改动。</sub>
