# sched/proxy_exec_on

Turns ACK proxy execution on by default on android16-6.12 (r73). The feature is off by default (`[preset] enable = false`) and appears only in the 6.12 backport test profile.<br>
<sub>让 android16-6.12（r73）默认开启 ACK 代理执行。此特性默认关闭（`[preset] enable = false`），仅列在 6.12 回移测试 profile 中。</sub>

## Why · 原因

ACK 6.12 r73 builds proxy execution (`CONFIG_SCHED_PROXY_EXEC=y`, mutex only) but its static key is `DEFINE_STATIC_KEY_FALSE(__sched_proxy_exec)` (`kernel/sched/core.c:139`). Without this feature it is enabled only by the `sched_proxy_exec=1` boot argument or by writing `/sys/kernel/sched_proxy_exec/enable` (one-way until reboot). android17-6.18 r66 defaults the key on (`DEFINE_STATIC_KEY_TRUE`) and also covers rwsem, so this feature does not support 6.18.<br>
<sub>ACK 6.12 r73 编入了代理执行（`CONFIG_SCHED_PROXY_EXEC=y`，仅支持互斥锁），但静态键定义为 `DEFINE_STATIC_KEY_FALSE(__sched_proxy_exec)`（`kernel/sched/core.c:139`）。未启用此特性时，只能通过启动参数 `sched_proxy_exec=1` 或写入 `/sys/kernel/sched_proxy_exec/enable` 开启代理执行（开启后只能重启才能关闭）。android17-6.18 r66 默认开启该键（`DEFINE_STATIC_KEY_TRUE`），代理执行也支持 rwsem，因此此特性不支持 6.18。</sub>

## What the patch does · 补丁行为

- Records whether `sched_proxy_exec=` was on the command line.<br>
  <sub>记录命令行中是否带有 `sched_proxy_exec=`。</sub>
- With `CONFIG_LUNAR_SCHED_PROXY_EXEC_ON=y`, an `early_initcall` (before SMP bring-up) enables the key unless the boot argument was given. `sched_proxy_exec=0` therefore still keeps it off, and the sysfs toggle is unchanged.<br>
  <sub>设置 `CONFIG_LUNAR_SCHED_PROXY_EXEC_ON=y` 后，`early_initcall` 会在 SMP 启动前检查是否传入该启动参数，未传入时开启该键。因此，`sched_proxy_exec=0` 仍会让它保持关闭，sysfs 开关的行为保持不变。</sub>
- The exported key keeps its type (`static_key_false`), so no exported symbol or CRC changes. Enabling it at this point is the same operation the stock sysfs toggle does at run time.<br>
  <sub>导出键的类型仍为 `static_key_false`，因此导出符号和 CRC 均不变。此时开启该键与原厂 sysfs 开关在运行时执行的操作相同。</sub>

## Known differences and risks · 已知差异与风险

- Proxy execution changes how mutex waiters donate their scheduling context to the lock owner. The feature conflicts with `sched/walt` because proxy migration bypasses WALT's accounting path. The tested stock modules do not reference `__sched_proxy_exec`.<br>
  <sub>代理执行改变了互斥锁等待者向持锁者让渡调度上下文的方式。代理迁移会绕过 WALT 的记账路径，因此此特性与 `sched/walt` 互斥。测试用的原厂模块不引用 `__sched_proxy_exec`。</sub>
- Effect on battery, heat and app launch is unmeasured. Measure on device-bench with on/off before it enters a daily profile.<br>
  <sub>对耗电、发热和应用启动的影响尚未实测。纳入日用 profile 前，用 device-bench 在真机上对比开启和关闭两种状态。</sub>
