# Xiaomi two-group CPQ · 小米双组 CPQ

| Stock reference<br><sub>原厂参考</sub> | Feature<br><sub>特性</sub> | Kernel<br><sub>内核</sub> | Stock policy<br><sub>原厂策略</sub> |
| --- | --- | --- | --- |
| Xiaomi 14 Ultra (SM8650)<br><sub>小米 14 Ultra（SM8650）</sub> | `oems/xiaomi/block/cpq_two_group` | `android17-6.18` | Foreground/background UFS cost budgets, three I/O priorities per group<br><sub>前台 / 后台 UFS 成本预算，每组三个 I/O 优先级</sub> |
| Xiaomi 17 Pro Max<br><sub>小米 17 Pro Max</sub> | `oems/xiaomi/block/cpq` | `android16-6.12` | Five blkio levels with per-level budgets and depths<br><sub>五级 blkio，每级有预算和深度</sub> |

Both features provide `cpq.ko`, register the `cpq` elevator and advertise `cpq-iosched`. Select one in the device profile. On the two-group firmware, stock init selects `cpq` on `sda` at boot when `persist.sys.stability.smartfocusio=on`. The `off` action selects `mq-deadline`. Loading the module makes the scheduler available for selection.<br>
<sub>两个特性都提供 `cpq.ko`，注册 `cpq` 电梯并声明 `cpq-iosched`。在设备 profile 里二选一。在采用双组策略的固件上，原厂 init 在开机时若见到 `persist.sys.stability.smartfocusio=on`，就给 `sda` 选 `cpq`。`off` 动作选 `mq-deadline`。加载模块后即可选择该调度器。</sub>

The behavioral reference is `vendor_boot/cpq.ko` from stock OS3.0.305.0.WNACNXM. The source reference is MiCode `bixi-v-oss/block/cpq/cpq.c`. `fore_timeout` and `back_timeout` count estimated UFS service cost. `slice_idle` is in milliseconds. In the stock check, only the inserting task's exact cpuset basename `background` selects the background group (see `bg_source` below). The feature registers twelve read/write elevator attributes and zero module parameters, exports or cgroup files.<br>
<sub>行为参考是原厂 OS3.0.305.0.WNACNXM 的 `vendor_boot/cpq.ko`。源码参考是 MiCode `bixi-v-oss/block/cpq/cpq.c`。`fore_timeout` 和 `back_timeout` 按估算的 UFS 服务成本计数。`slice_idle` 单位为毫秒。在原厂判断里，只有插入任务的 cpuset 基本名恰为 `background` 才选后台组（见下面的 `bg_source`）。本特性注册十二个可读写的电梯属性，没有模块参数、导出或 cgroup 文件。</sub>

The Lunar elevator context holds one pinned state per request queue. Insert and dispatch allocate no request wrappers or list nodes. Requests use their existing FIFO links, RB node and private slots. A queue-wide IRQ-saving spinlock covers selection, intrusive operations, timer state and completion accounting. Synchronous merge callbacks share the existing acquisition. The r66 block core handles zoned write plugging. The low-level cpuset comparison holds RCU through the name comparison so no borrowed name escapes a concurrent rename or migration.<br>
<sub>Lunar 电梯上下文为每个请求队列保存一份固定状态。插入和派发不分配请求包装或链表节点；请求使用已有的 FIFO 链接、RB 节点和私有槽位。队列级的关中断自旋锁覆盖选择、侵入式操作、定时器状态和完成计账。同步合并回调共用已有的这次加锁。r66 块核心处理分区写入的 plug。底层 cpuset 比较在整个名字比较期间持有 RCU，所以借用的名字不会逃出并发的改名或迁移。</sub>

With core/ctx, `/proc/sys/lunar/block/cpq/bg_source` selects stock (0), core (1: the core/ctx group, whose `background` is the top-level cpuset name; the stock check while the group is unknown), or shadow (2, default: the stock answer, counting where core/ctx disagrees); `/sys/kernel/lunar/block/cpq/stats` reports checks and disagreements.<br>
<sub>配合 core/ctx 时，`/proc/sys/lunar/block/cpq/bg_source` 选择 stock（0）、core（1：用 core/ctx 的分组，其 `background` 是顶层 cpuset 名；分组未知时用原厂判断）或 shadow（2，默认：给出原厂答案，并统计 core/ctx 与之不一致的次数）；`/sys/kernel/lunar/block/cpq/stats` 报告检查次数和不一致次数。</sub>

## Interface · 接口

- `/sys/block/<disk>/queue/scheduler`
