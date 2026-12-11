# backport/kernel/lock_fixes

Mainline locking fixes: `osq_lock` unlink and ordering, SRCU work queueing and cleanup warning, lazy RCU shrinker budget, `rcu_read_unlock()` softirq deadloop (6.12) and the deferred-QS pending flag, futex private hash resize use-after-free and races (6.18). No struct layout, export, syscall or sysctl change. For android16-6.12 (r73) and android17-6.18 (r66). Off by default (`[preset] enable = false`): a profile turns it on by listing it and setting `CONFIG_LUNAR_BACKPORT_KERNEL_LOCK_FIXES=y`. One patch per upstream commit, patch only, no object.<br>
<sub>主线锁相关修复涵盖 `osq_lock` 的摘链和操作顺序、SRCU 工作入队和清理时的告警、延迟 RCU 的 shrinker 预算、`rcu_read_unlock()` 中的 softirq 死循环（6.12）和延迟 QS 待处理标志，以及 futex 私有哈希调整大小时的释放后使用和竞态（6.18）。结构体布局、导出符号、系统调用和 sysctl 均无变更。适用于 android16-6.12（r73）和 android17-6.18（r66）。默认关闭（`[preset] enable = false`）。要启用此特性，需在 profile 中列出它并设置 `CONFIG_LUNAR_BACKPORT_KERNEL_LOCK_FIXES=y`。每笔上游提交对应一个补丁，仅提供补丁，不生成目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [d41e37f26b31](https://git.kernel.org/torvalds/c/d41e37f26b31) | rcu: Fix rcu_read_unlock() deadloop due to softirq | yes<br><sub>是</sub> | — |
| [78a38cbf6f20](https://git.kernel.org/torvalds/c/78a38cbf6f20) | srcu: Queue sdp->work when the delay timer is successfully deleted | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [26f90559a77c](https://git.kernel.org/torvalds/c/26f90559a77c) | srcu: Fix WARN_ON() for rcu_segcblist_n_cbs() in cleanup_srcu_struct() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [4c714f015d9e](https://git.kernel.org/torvalds/c/4c714f015d9e) | rcu: fix shrink budget underflow in lazy_rcu_shrink_scan | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [1b9e01fcc47a](https://git.kernel.org/torvalds/c/1b9e01fcc47a) | locking/osq: Switch osq_wait_next()/atomic_cmpxchg() ordering | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [408b129aac48](https://git.kernel.org/torvalds/c/408b129aac48) | locking/osq: Fix unlink queue corruption | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [67913259057e](https://git.kernel.org/torvalds/c/67913259057e) | rcu: introduce rcu_defer_qs_clear() helper | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [d972d106965f](https://git.kernel.org/torvalds/c/d972d106965f) | rcu: clear defer_qs_pending in deferred-QS bail when nesting > 0 | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [f35e3b578422](https://git.kernel.org/torvalds/c/f35e3b578422) | futex: Fix private hash use-after-free on resize | — | yes<br><sub>是</sub> |
| [1c7efabfbaf7](https://git.kernel.org/torvalds/c/1c7efabfbaf7) | futex: Avoid private hash use-after-free on final put | — | yes<br><sub>是</sub> |
| [8e7ff730dd96](https://git.kernel.org/torvalds/c/8e7ff730dd96) | futex: Fix race in futex_pivot_pending() during private hash resize | — | yes<br><sub>是</sub> |
| [bde023808364](https://git.kernel.org/torvalds/c/bde023808364) | futex: Fix race on the initial mm->futex.phash.ref allocation | — | yes<br><sub>是</sub> |
| [d8aa5dd97944](https://git.kernel.org/torvalds/c/d8aa5dd97944) | futex: Fix might_sleep() warning in futex_pivot_pending() | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出补丁上下文调整的补丁，都带有一行 `[lunar: …]` 说明。</sub>

- 78a38cbf6f20 (6.12): Use ACK del_timer_sync() in place of the renamed upstream timer_delete_sync().<br>
  <sub>78a38cbf6f20（6.12）使用 ACK 的 del_timer_sync()，替代上游重命名后的 timer_delete_sync()。</sub>
- 4c714f015d9e (6.18): Retain ACK's wake_nocb_gp(rdp, false) call while applying the cumulative shrink-budget check.<br>
  <sub>4c714f015d9e（6.18）加入累计回收预算检查，同时保留 ACK 中的 wake_nocb_gp(rdp, false) 调用。</sub>
- f35e3b578422 (6.18): Use ACK's mm->futex_phash and mm->futex_batches fields instead of the upstream mmph fields to preserve the frozen mm_struct layout.<br>
  <sub>f35e3b578422（6.18）用 ACK 的 mm->futex_phash 和 mm->futex_batches 字段替代上游的 mmph 字段，保留已冻结的 mm_struct 布局。</sub>
- 8e7ff730dd96 (6.18): Use ACK's existing futex_hash_lock and futex_phash fields to serialize the snapshot without changing mm_struct.<br>
  <sub>8e7ff730dd96（6.18）用 ACK 现有的 futex_hash_lock 和 futex_phash 字段串行化快照读取，保持 mm_struct 不变。</sub>
- bde023808364 (6.18): Publish the counter through ACK's existing mm->futex_ref field to preserve the frozen mm_struct layout.<br>
  <sub>bde023808364（6.18）通过 ACK 现有的 mm->futex_ref 字段发布计数器，保留已冻结的 mm_struct 布局。</sub>
- d8aa5dd97944 (6.18): Keep the new wait helpers unexported for built-in futex use and map the wait loop onto ACK's existing private-hash code without altering existing wait APIs.<br>
  <sub>d8aa5dd97944（6.18）新增的等待辅助函数仅供内建 futex 使用，不导出。等待循环适配 ACK 现有的私有哈希代码，现有等待 API 不变。</sub>

## Checked and left out · 核查后未纳入

- 19f94b390586 futex: Require sys_futex_requeue() to have identical flags: r66 already has the check; on 6.12 it would add a new `-EINVAL` to `futex_requeue()` (syscall behaviour change) and the private-hash use-after-free it guards against needs the 6.18 private hash, which r73 lacks. Left out.<br>
  <sub>19f94b390586 futex: Require sys_futex_requeue() to have identical flags。r66 已有这项检查。在 6.12 上，这笔提交会给 `futex_requeue()` 新增一种返回 `-EINVAL` 的情况（改变系统调用行为）。它防范的释放后使用问题依赖 6.18 的私有哈希，而 r73 没有私有哈希，因此未纳入。</sub>

## Known differences · 已知差异

- 6.18 futex private hash: the four upstream follow-ups of the resize code (final-put use-after-free, initial counter race, pivot race, its might_sleep fix) are carried; `[lunar]` maps them onto ACK's existing `mm->futex_*` fields (mm_struct unchanged). d8aa5dd97944 adds `woken_wake_bit_function()` and `__var_wake_key()` without exporting them (upstream exports the first).<br>
  <sub>6.18 的 futex 私有哈希纳入了调整大小逻辑的 4 笔上游后续修复（最后一次 put 时的释放后使用、初始计数器竞态、pivot 竞态及其 might_sleep 修复）。`[lunar]` 将这些修复适配到 ACK 现有的 `mm->futex_*` 字段（mm_struct 不变）。d8aa5dd97944 新增 `woken_wake_bit_function()` 和 `__var_wake_key()`，两者均不导出（上游导出前者）。</sub>
- RCU deferred quiescent state (both trees): d972d106965f clears the new `defer_qs_pending` flag when deferred processing bails out inside a reader, so a consumed softirq does not leave it stuck; it has no Fixes tag.<br>
  <sub>两棵源码树的 RCU 延迟静止状态处理均纳入 d972d106965f。延迟处理在读端临界区内提前退出时，该提交会清除新增的 `defer_qs_pending` 标志，避免 softirq 处理完后标志仍保持置位。该提交没有 Fixes 标签。</sub>
- 6.12 private `struct rcu_data` (`kernel/rcu/tree.h`) renames `defer_qs_iw_pending` to `defer_qs_pending`; same type and offset, not exported.<br>
  <sub>6.12 的私有 `struct rcu_data`（`kernel/rcu/tree.h`）将 `defer_qs_iw_pending` 重命名为 `defer_qs_pending`，字段类型和偏移不变，也不导出。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动涉及的文件中没有丢失任何厂商钩子调用点。结构体、导出符号和钩子原型均无变更。</sub>
