# sched/proxy_exec_off

Turns ACK proxy execution off by default on android17-6.18 (r66). On by default (`[preset] enable = true`) for the profiles that list it.<br>
<sub>在 android17-6.18（r66）上默认关闭 ACK 代理执行。列出本特性的 profile 默认启用本特性（`[preset] enable = true`）。</sub>

## Why · 原因

r66 builds proxy execution (`CONFIG_SCHED_PROXY_EXEC=y`, mutex and rwsem) with the static key on (`DEFINE_STATIC_KEY_TRUE(__sched_proxy_exec)`). In tests with an SM8650 boot-only 6.18 image, every reboot with proxy execution enabled hung.<br>
<sub>r66 编入代理执行（`CONFIG_SCHED_PROXY_EXEC=y`，适用于 mutex 和 rwsem），静态键默认开启（`DEFINE_STATIC_KEY_TRUE(__sched_proxy_exec)`）。用 SM8650 的 6.18 镜像只刷 boot 测试时，开启代理执行后每次重启都卡住。</sub>

- The affected CPU stalled at `__schedule+0xdfc`, the first instruction after `msr DAIFClr` on the path where the idle task picks itself again (`prev == next`). Three NMI backtraces taken 20 s apart hit the same instruction. The CPU kept looping through `schedule_idle`, choosing idle and requesting another reschedule.<br>
  <sub>出现问题的 CPU 停在 `__schedule+0xdfc`，即空闲任务再次选中自身（`prev == next`）的路径上紧跟 `msr DAIFClr` 的第一条指令。间隔 20 秒采集的 3 次 NMI 回溯都落在同一条指令。CPU 反复进入 `schedule_idle`、选中空闲任务并请求再次调度。</sub>
- A runnable kworker on that CPU was never picked. In r66 only proxy execution deliberately picks idle and re-arms a reschedule while a task is runnable: `find_proxy_task()` returns `proxy_resched_idle(rq)` when the donor's lock owner is migrating, is the donor itself, or sits on another CPU while current is in the chain. A condition that never changes becomes this livelock.<br>
  <sub>该 CPU 上有一个可运行的 kworker 始终未被选中。在 r66 中，只有代理执行会在有任务可运行时刻意选中空闲任务，再次请求重新调度。当捐赠者所等待的锁的持有者正在迁移、就是捐赠者自身，或位于另一颗 CPU 上且 current 在链中时，`find_proxy_task()` 返回 `proxy_resched_idle(rq)`。如果触发条件一直成立，就会陷入这种活锁。</sub>
- The SRCU callbacks queued on that CPU never ran, so fsnotify mark destruction, dm teardown and logd's inotify release waited forever and init's reboot stopped after swapoff until its own 5-minute sysrq crash.<br>
  <sub>在该 CPU 上排队的 SRCU 回调始终未执行，导致 fsnotify 标记销毁、dm 拆除和 logd 的 inotify 释放一直等待。init 的重启流程在 swapoff 之后停滞，直到 init 自己在 5 分钟超时后通过 sysrq 触发崩溃。</sub>

With `sched_proxy_exec=0` on the command line, the same image completed a reboot in 29 s.<br>
<sub>在命令行加上 `sched_proxy_exec=0` 后，同一镜像在 29 秒内完成重启。</sub>

## What the patch does · 补丁作用

- Records whether `sched_proxy_exec=` was on the command line.<br>
  <sub>记录命令行中是否有 `sched_proxy_exec=`。</sub>
- With `CONFIG_LUNAR_SCHED_PROXY_EXEC_OFF=y`, `sched_init()` turns the key off first thing, unless the boot argument was given. The boot arguments are parsed before `sched_init()`, so `sched_proxy_exec=1` still turns it on, and `sched_proxy_exec=0` acts at the same point as before.<br>
  <sub>启用 `CONFIG_LUNAR_SCHED_PROXY_EXEC_OFF=y` 时，若未提供该启动参数，`sched_init()` 一开始就关闭静态键。启动参数在 `sched_init()` 之前解析，因此 `sched_proxy_exec=1` 仍会开启静态键，`sched_proxy_exec=0` 仍在原来的时机生效。</sub>
- The sysfs one-way toggle (`/sys/kernel/sched_proxy_exec/enable`) is unchanged.<br>
  <sub>sysfs 单向开关（`/sys/kernel/sched_proxy_exec/enable`）沿用原有行为。</sub>
- The exported key keeps its type (`static_key_true`), so no exported symbol or CRC changes.<br>
  <sub>导出的静态键仍为 `static_key_true` 类型，因此保留原有的导出符号和 CRC。</sub>

## Known differences and risks · 已知差异与风险

- Mutex and rwsem waiters no longer donate their scheduling context to the owner: the behaviour of 6.12 and older kernels, and of WALT-based vendor kernels.<br>
  <sub>等待 mutex 和 rwsem 的任务不再向锁持有者捐赠调度上下文，这与 6.12 及更早版本的内核和基于 WALT 的厂商内核行为一致。</sub>
- Proxy execution skips WALT's `android_rvh_set_task_cpu` accounting fixup when it migrates a donor. Keep proxy execution off on builds that use WALT.<br>
  <sub>代理执行在迁移捐赠者时会跳过 WALT 的 `android_rvh_set_task_cpu` 记账修正。使用 WALT 的构建应关闭代理执行。</sub>
