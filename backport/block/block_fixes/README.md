# backport/block/block_fixes

Mainline block layer fixes (blk-mq, blk-throttle, blk-cgroup, BFQ, WBT, iolatency, iocost, flush, GPT partitions, block device reads). For android16-6.12 (r73) and android17-6.18 (r66). Off by default (`[preset] enable = false`): a profile turns it on by listing it and setting `CONFIG_LUNAR_BACKPORT_BLOCK_BLOCK_FIXES=y`. One patch per upstream commit, patch only, no object.<br>
<sub>主线块层修复（blk-mq、blk-throttle、blk-cgroup、BFQ、WBT、iolatency、iocost、flush、GPT 分区、块设备读取）。适用于 android16-6.12（r73）和 android17-6.18（r66）。默认关闭（`[preset] enable = false`）。在 profile 中列出此特性并设置 `CONFIG_LUNAR_BACKPORT_BLOCK_BLOCK_FIXES=y` 即可启用。每个上游提交对应一个补丁，仅应用补丁，不生成目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>提交标题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [919b5139bd1d](https://git.kernel.org/torvalds/c/919b5139bd1d) | block: flush all throttled bios when deleting the cgroup | yes<br><sub>是</sub> | — |
| [6eb09685885a](https://git.kernel.org/torvalds/c/6eb09685885a) | block: Handle bio_split() errors in bio_submit_split() | yes<br><sub>是</sub> | — |
| [dcbb598e689e](https://git.kernel.org/torvalds/c/dcbb598e689e) | block: blk-mq: fix uninit-value in blk_rq_prep_clone and refactor | yes<br><sub>是</sub> | — |
| [29cb95593430](https://git.kernel.org/torvalds/c/29cb95593430) | blk-throttle: fix lower bps rate by throtl_trim_slice() | yes<br><sub>是</sub> | — |
| [bd9fd5be6bc0](https://git.kernel.org/torvalds/c/bd9fd5be6bc0) | blk-throttle: fix access race during throttle policy activation | yes<br><sub>是</sub> | — |
| [336aec7b06be](https://git.kernel.org/torvalds/c/336aec7b06be) | blk-throttle: fix throtl_data leak during disk release | yes<br><sub>是</sub> | — |
| [3c17a346ffc6](https://git.kernel.org/torvalds/c/3c17a346ffc6) | blk-rq-qos: fix possible debugfs_mutex deadlock | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [41afaeeda509](https://git.kernel.org/torvalds/c/41afaeeda509) | blk-wbt: fix possible deadlock to nest pcpu_alloc_mutex under q_usage_counter | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [dfe48ea17973](https://git.kernel.org/torvalds/c/dfe48ea17973) | blk-mq: use NOIO context to prevent deadlock during debugfs creation | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [dc278e9bf2b9](https://git.kernel.org/torvalds/c/dc278e9bf2b9) | blk-mq: pop cached request if it is usable | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [b051bb6bf0a2](https://git.kernel.org/torvalds/c/b051bb6bf0a2) | blk-mq: reinsert cached request to the list | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [6235ea3f8b8f](https://git.kernel.org/torvalds/c/6235ea3f8b8f) | blk-throttle: schedule parent dispatch in tg_flush_bios() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [6636e16e60e9](https://git.kernel.org/torvalds/c/6636e16e60e9) | block, bfq: release cgroup stats with bfq_group | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [17b2d950a3c0](https://git.kernel.org/torvalds/c/17b2d950a3c0) | block, bfq: protect async queue reset with blkcg locks | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3ed9b4779a4a](https://git.kernel.org/torvalds/c/3ed9b4779a4a) | blk-cgroup: defer blkcg css_put until blkg is unlinked from queue | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [25656304dabd](https://git.kernel.org/torvalds/c/25656304dabd) | blk-cgroup: protect iterating blkgs with blkcg->lock in blkcg_print_stat() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [1e56f30a73f3](https://git.kernel.org/torvalds/c/1e56f30a73f3) | block: Make WBT latency writes honor enable state | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [dbbca2076438](https://git.kernel.org/torvalds/c/dbbca2076438) | blk-cgroup: fix leaks and online flag on radix_tree_insert failure | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [9d617828cfc4](https://git.kernel.org/torvalds/c/9d617828cfc4) | block/blk-stat: drain per-cpu callback stats over possible CPUs | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [e0698304bd4a](https://git.kernel.org/torvalds/c/e0698304bd4a) | block/blk-iolatency: account per-cpu latency stats over possible CPUs | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [8935bf22c0a0](https://git.kernel.org/torvalds/c/8935bf22c0a0) | blk-iolatency: clear delay state when freeing policy data | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [97cb95d21488](https://git.kernel.org/torvalds/c/97cb95d21488) | blk-iocost: clear delay state when freeing policy data | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [1207dbb91c11](https://git.kernel.org/torvalds/c/1207dbb91c11) | blk-mq: add missing call to srcu_barrier() in blk_mq_free_tag_set() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [d16519a561f4](https://git.kernel.org/torvalds/c/d16519a561f4) | block: honor IOCB_NOWAIT in the block device buffered read path | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [020f61242d6e](https://git.kernel.org/torvalds/c/020f61242d6e) | blk-iolatency: flush enable_work after going offline | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [045cbfc369f5](https://git.kernel.org/torvalds/c/045cbfc369f5) | block: don't enter reclaim under rq_qos_mutex | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [587edb931fdd](https://git.kernel.org/torvalds/c/587edb931fdd) | blk-throttle: pass the I/O counts of a dead group on | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [7d96874ba80b](https://git.kernel.org/torvalds/c/7d96874ba80b) | blk-throttle: don't truncate the cgroup v1 iops limits | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [67c43ceaa29e](https://git.kernel.org/torvalds/c/67c43ceaa29e) | block: don't lose the status of a failed flush request | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [cebb1c2331c2](https://git.kernel.org/torvalds/c/cebb1c2331c2) | block: fix use-after-free of the disk in sync_bdevs() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [0db9f8968a89](https://git.kernel.org/torvalds/c/0db9f8968a89) | blk-mq: don't forget a timer the driver has restarted | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [24974185999f](https://git.kernel.org/torvalds/c/24974185999f) | blk-mq: don't trust the cookie in blk_mq_poll() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [89a2381482d8](https://git.kernel.org/torvalds/c/89a2381482d8) | blk-mq: exit the hctxs of a queue under tag_list_lock | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [9531230ee1fc](https://git.kernel.org/torvalds/c/9531230ee1fc) | blk-mq: don't bring back flags of a completed request | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [0150554a3f38](https://git.kernel.org/torvalds/c/0150554a3f38) | blk-iocost: publish hweights as one atomic value | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3a9892bca4dd](https://git.kernel.org/torvalds/c/3a9892bca4dd) | blk-mq: reset queue state on scheduler teardown | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [7e3801d12eba](https://git.kernel.org/torvalds/c/7e3801d12eba) | block: partitions: reject GPT entries with starting_lba > ending_lba | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [e9b004ff8306](https://git.kernel.org/torvalds/c/e9b004ff8306) | blk-wbt: remove WARN_ON_ONCE from wbt_init_enable_default() | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡改动超出单纯上下文调整的补丁，都带有一行 `[lunar: …]` 标注：</sub>

- 6eb09685885a (6.12): Handle the ACK bio_split() NULL failure as -ENOMEM without changing its exported return contract.<br>
  <sub>6eb09685885a（6.12），将 ACK 中 bio_split() 返回 NULL 的失败情况按 -ENOMEM 处理，保持该导出接口的返回值约定。</sub>
- 3c17a346ffc6 (6.12): Use a private NOIO scope for ACK rq-qos registration because its WBT initialization and outer sysfs freeze differ, preventing reclaim into the frozen queue without changing registration timing.<br>
  <sub>3c17a346ffc6（6.12），由于 ACK 的 WBT 初始化和外层 sysfs 冻结有差异，注册 rq-qos 时使用私有 NOIO 作用域，防止内存回收进入已冻结的队列，同时保持注册时机。</sub>
- 3c17a346ffc6 (6.18): Delay registration at ACK WBT initialization and the existing blk-sysfs.c write handler because ACK lacks the newer WBT helpers.<br>
  <sub>3c17a346ffc6（6.18），由于 ACK 缺少较新的 WBT 辅助函数，在 ACK 的 WBT 初始化和现有 blk-sysfs.c 写入处理函数中推迟注册。</sub>
- 41afaeeda509 (6.12): Keep ACK WBT interfaces and allocate through wbt_init before the outer sysfs freeze, moving that freeze into queue_wb_lat_store around the latency update in block/blk-sysfs.c.<br>
  <sub>41afaeeda509（6.12），保留 ACK 的 WBT 接口，在外层 sysfs 冻结之前通过 wbt_init 分配，并将冻结移到 block/blk-sysfs.c 的 queue_wb_lat_store 中，使其覆盖延迟更新操作。</sub>
- 41afaeeda509 (6.18): Move ACK latency updates into a private WBT helper declared in blk-wbt.h and called from blk-sysfs.c so allocation precedes queue freezing while preserving ACK state locking.<br>
  <sub>41afaeeda509（6.18），将 ACK 的延迟更新移入私有 WBT 辅助函数。该函数在 blk-wbt.h 中声明，由 blk-sysfs.c 调用，使分配先于队列冻结，并保留 ACK 的状态加锁机制。</sub>
- dfe48ea17973 (6.12): Adapt NOIO scopes to ACK scheduler registration and legacy blktrace setup/ioctl paths, retaining the existing hctx locking scheme and rq-qos scope from the preceding fix.<br>
  <sub>dfe48ea17973（6.12），使 NOIO 作用域适配 ACK 调度器注册和旧版 blktrace 的 setup/ioctl 路径，保留现有 hctx 加锁方式和上一项修复中的 rq-qos 作用域。</sub>
- dfe48ea17973 (6.18): Use ACK rqos registration and legacy blktrace setup paths without adding the absent setup2 ABI, retain its debugfs helper, and include sched/mm.h for the private NOIO helpers.<br>
  <sub>dfe48ea17973（6.18），沿用 ACK 的 rqos 注册路径及旧版 blktrace 初始化路径，不引入 ACK 缺少的 setup2 ABI。保留 ACK 的 debugfs 辅助函数，并包含 sched/mm.h 以使用私有 NOIO 辅助函数。</sub>
- dc278e9bf2b9 (6.12): Retain ACK request timestamp initialization and allocation interface while popping the cached request before blocking operations and preserving all submit hooks.<br>
  <sub>dc278e9bf2b9（6.12），保留 ACK 的请求时间戳初始化和分配接口，在阻塞操作之前取出缓存的请求，并保留所有提交钩子。</sub>
- 3ed9b4779a4a (6.12): Retain ACK per-CPU rstat flushing in __blkg_release and its allocation warning flags while extending css ownership through unlink and every alloc/free path.<br>
  <sub>3ed9b4779a4a（6.12），保留 ACK 在 __blkg_release 中对每 CPU rstat 的刷新和分配告警标志，使 css 引用的持有覆盖解除链接操作和所有分配、释放路径。</sub>
- 3ed9b4779a4a (6.18): Retain ACK per-CPU rstat flushing in __blkg_release while deferring the css reference release until queue unlink.<br>
  <sub>3ed9b4779a4a（6.18），保留 ACK 在 __blkg_release 中对每 CPU rstat 的刷新，在从队列解除链接后再释放 css 引用。</sub>
- 25656304dabd (6.12): Use explicit IRQ-safe spin lock/unlock around the ACK statistics walk while preserving its cgroup_rstat_flush call.<br>
  <sub>25656304dabd（6.12），遍历 ACK 统计数据时显式使用 IRQ 安全的自旋锁加锁和解锁，保留原有 cgroup_rstat_flush 调用。</sub>
- 1e56f30a73f3 (6.12): Apply the enabled-state comparison in ACK queue_wb_lat_store in block/blk-sysfs.c using existing wbt_disabled under sysfs serialization and the queue freeze, without adding a public mutex.<br>
  <sub>1e56f30a73f3（6.12），在 sysfs 串行化且队列冻结的情况下，使用现有 wbt_disabled 在 block/blk-sysfs.c 中 ACK 的 queue_wb_lat_store 里比较启用状态，无需新增公共互斥锁。</sub>
- 8935bf22c0a0 (6.12): Clear blkg delay before ACK immediate policy-data free, retaining its existing lifetime instead of adding the KMI-changing RCU policy-data conversion.<br>
  <sub>8935bf22c0a0（6.12），在 ACK 立即释放策略数据前清除 blkg 的延迟状态，沿用现有策略数据生命周期，避免引入会改变 KMI 的策略数据 RCU 转换。</sub>
- 8935bf22c0a0 (6.18): Clear the delay before ACK direct policy-data freeing without introducing the upstream RCU teardown conversion.<br>
  <sub>8935bf22c0a0（6.18），在 ACK 直接释放策略数据前清除延迟状态，沿用 ACK 的清理机制，无需引入上游改用 RCU 的改动。</sub>
- 97cb95d21488 (6.12): Clear delay after timer cancellation and before ACK immediate free, retaining its existing policy-data lifetime without adding RCU fields.<br>
  <sub>97cb95d21488（6.12），在取消定时器之后、ACK 立即释放策略数据之前清除延迟状态，保留现有策略数据生命周期，无需新增 RCU 字段。</sub>
- 97cb95d21488 (6.18): Clear the delay after timer cancellation and before ACK direct policy-data freeing without introducing RCU teardown.<br>
  <sub>97cb95d21488（6.18），在取消定时器之后、ACK 直接释放策略数据之前清除延迟状态，无需引入 RCU 清理机制。</sub>
- 045cbfc369f5 (6.12): Use ACK kzalloc and alloc_percpu_gfp APIs with GFP_NOIO, retaining its existing policy initialization interfaces.<br>
  <sub>045cbfc369f5（6.12），为 ACK 的 kzalloc 和 alloc_percpu_gfp API 传入 GFP_NOIO，保留现有策略初始化接口。</sub>
- 045cbfc369f5 (6.18): Use GFP_NOIO with ACK kzalloc and alloc_percpu_gfp rather than the absent kzalloc_obj API.<br>
  <sub>045cbfc369f5（6.18），ACK 缺少 kzalloc_obj API，因此为其现有的 kzalloc 和 alloc_percpu_gfp 传入 GFP_NOIO。</sub>
- 24974185999f (6.12): Use the ACK hctx_table xarray and reject missing entries as well as out-of-range cookies and non-poll contexts.<br>
  <sub>24974185999f（6.12），使用 ACK 的 hctx_table xarray，拒绝缺失条目、越界 cookie 和非轮询上下文。</sub>
- 24974185999f (6.18): Validate the ACK hctx_table xarray lookup for NULL and HCTX_TYPE_POLL instead of indexing the absent queue_hw_ctx array.<br>
  <sub>24974185999f（6.18），ACK 缺少 queue_hw_ctx 数组，因此查询其 hctx_table xarray，检查结果是否为 NULL，以及类型是否为 HCTX_TYPE_POLL。</sub>
- 0150554a3f38 (6.12): Place the cache helpers before ACK trace definitions; the required include/trace/events/iocost.h assignment bodies decode the private cache while all tracepoint prototypes and record layouts stay unchanged.<br>
  <sub>0150554a3f38（6.12），将缓存辅助函数放在 ACK 跟踪定义之前。按需修改 include/trace/events/iocost.h 中的赋值代码来解码私有缓存，所有跟踪点原型和记录布局保持不变。</sub>
- 0150554a3f38 (6.18): Retain ACK iocg locking helpers and update include trace assignment bodies to decode the private atomic cache while preserving tracepoint prototypes and record layouts.<br>
  <sub>0150554a3f38（6.18），保留 ACK 的 iocg 加锁辅助函数，更新头文件中的跟踪赋值代码来解码私有原子缓存，保留跟踪点原型和记录布局。</sub>
- 3a9892bca4dd (6.12): Reset only existing ACK queue fields, including early shared-tag allocation failure; both teardown callers still have a live tagset, and ACK has no async_depth member.<br>
  <sub>3a9892bca4dd（6.12），仅重置 ACK 已有的队列字段，也覆盖共享 tag 分配在早期失败的情况。两个清理调用方仍持有有效的 tag set，ACK 没有 async_depth 成员。</sub>
- 3a9892bca4dd (6.18): Omit the absent ACK async_depth field and reset existing state at common teardown whose ACK callers still hold a live tag set.<br>
  <sub>3a9892bca4dd（6.18），略过 ACK 中不存在的 async_depth 字段，在公共清理路径中重置现有状态，此时 ACK 的调用方仍持有有效的 tag set。</sub>

## Checked and left out · 已检查但未纳入

- None.<br>
  <sub>无。</sub>

## Known differences · 已知差异

- 6.12: 6e51a1279cd6 is in `backport/block/sysfs_limits_lock` (conflicts with the Xiaomi `oems/xiaomi/block/sfi_tag_limit`).<br>
  <sub>6.12 中的 6e51a1279cd6 位于 `backport/block/sysfs_limits_lock`（与小米的 `oems/xiaomi/block/sfi_tag_limit` 冲突）。</sub>
- 0150554a3f38 (blk-iocost hweights) changes the assignment bodies in `include/trace/events/iocost.h`; the tracepoint prototypes and record layouts stay the same.<br>
  <sub>0150554a3f38（blk-iocost hweights）修改 `include/trace/events/iocost.h` 中的赋值代码，跟踪点原型和记录布局保持不变。</sub>
- Results change in corner cases (all upstream behaviour): rewriting an unchanged WBT latency re-enables WBT if it was off; cgroup v1 iops limits above `UINT_MAX` become unlimited instead of wrapping; `RWF_NOWAIT` buffered block device reads return `-EAGAIN` instead of waiting on the inode lock; scheduler teardown resets `nr_requests` to the hardware depth; a failed flush reaches `fsync()`; GPT entries with start > end are ignored; queued throttled bios complete with `-EIO` when the device goes away.<br>
  <sub>边界情况下的结果有变化（均为上游行为）。重新写入相同的 WBT 延迟值时，如果 WBT 已关闭，则会重新启用。cgroup v1 的 iops 上限超过 `UINT_MAX` 时会变为无限制，不再回绕。使用 `RWF_NOWAIT` 对块设备执行缓冲读取时会返回 `-EAGAIN`，不再等待 inode 锁。卸载调度器时会将 `nr_requests` 重置为硬件队列深度。flush 失败会传递到 `fsync()`。忽略起始位置大于结束位置的 GPT 条目。设备移除时，队列中受限速的 bio 以 `-EIO` 完成。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change; no on-disk format change.<br>
<sub>改动涉及的文件均保留了厂商钩子调用点。结构体、导出符号、钩子原型和磁盘格式均未变化。</sub>
