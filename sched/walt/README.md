# Qualcomm WALT

Qualcomm Window Assisted Load Tracking (WALT) tracks CPU and task demand over
rolling time windows. This feature integrates CodeLinaro WALT with the GKI
scheduler hooks, Android task vendor data, and the LunarKernel build system.
It registers the WALT frequency governor and provides the scheduler tunables
under `/proc/sys/walt` and per-policy and per-CPU sysfs attributes.<br>
<sub>Qualcomm Window Assisted Load Tracking（WALT）在滚动时间窗口内跟踪 CPU 和任务的负载需求。此特性把 CodeLinaro WALT 接入 GKI 调度钩子、Android 任务预留数据区和 LunarKernel 构建系统。它注册 WALT 调频器，并通过 `/proc/sys/walt` 和各调频策略及 CPU 的 sysfs 属性提供调度调节项。</sub>

## GKI integration · GKI 集成

Select `sched/walt` in built-in or module mode on `android16-6.12` or
`android17-6.18`. Both forms use the `sched_walt` object and the `rust/lunar`
dependency. In built-in mode, the module blocklist intercepts the first
`sched_walt` load and runs WALT's module entry point. In module mode, loading
`sched_walt.ko` invokes that entry point directly. The entry point checks the
available vendor data where required. It schedules initialization once the
CPU topology and frequency policies are ready.<br>
<sub>在 `android16-6.12` 或 `android17-6.18` 中以内建或模块模式选择 `sched/walt`。两种形态均使用 `sched_walt` 对象和 `rust/lunar` 依赖。内建形态由模块阻止列表拦截首次 `sched_walt` 加载请求并运行 WALT 的模块入口。模块形态由 `sched_walt.ko` 加载过程直接调用该入口。入口在需要时校验预留数据区的容量，在 CPU 拓扑和调频策略就绪后调度初始化工作。</sub>

`abi/expected-exports.symvers` and the source-specific baseline record the native
interfaces checked during the build. The `gki-android16-6.12-walt-public`
profile exercises the built-in host and its shared dependencies.<br>
<sub>`abi/expected-exports.symvers` 和对应源码分支的基线记录构建时校验的原生接口。`gki-android16-6.12-walt-public` profile 验证内建宿主和它的通用依赖。</sub>

## SoC name · SoC 名字

WALT selects its tuning (frequency tables, smart frequency settings, SoC
feature bits) by the SoC name. The module form calls
`socinfo_get_id_string()` of the platform `socinfo` module, which it
imports. The built-in form reads the name from the SoC bus instead:
`soc_device_match()` over `walt_socs` in `walt.c`, which lists, with family
`Snapdragon`, every name that `config/policy.rs` and `smart_freq/policy.rs` match. The
`socinfo` module registers a SoC device (`/sys/bus/soc/devices/soc<N>`, not
always `soc0`: the SMCCC SoC ID device can come first) with that family and,
as machine, the name that the function returns, so both forms get the same
name; the built-in form looks up no module symbol and holds no module
reference. It reads the name where the module form calls the function, each
time `walt_config()` or `early_walt_config()` runs, so a `socinfo` probe that
was deferred past the start still counts. The start logs the name it finds
then, `sched_walt: SoC <name>`, or `sched_walt: no known SoC device yet; SoC
defaults unless one registers before WALT initializes`. Without a device of a
SoC in the table (`socinfo` not probed, or a SoC that WALT does not know)
WALT uses the defaults, as the module form does for a NULL name.<br>
<sub>WALT 按 SoC 名字选调参（频率表、smart freq 设置、SoC 特性位）。模块形态调用平台 `socinfo` 模块的 `socinfo_get_id_string()`，直接导入。内建形态改从 SoC 总线读名字：对 `walt.c` 里的 `walt_socs` 调 `soc_device_match()`，表里以 family `Snapdragon` 列出 `config/policy.rs` 和 `smart_freq/policy.rs` 匹配的每个名字。`socinfo` 模块注册 SoC 设备（`/sys/bus/soc/devices/soc<N>`，不一定是 `soc0`：SMCCC SoC ID 设备可能排在前面）时 family 就是它，machine 就是那个函数返回的名字，所以两种形态拿到同一个名字；内建形态不查任何模块符号，也不拿模块引用。名字在模块形态调用那个函数的同一处读，即每次 `walt_config()`、`early_walt_config()` 运行时，所以 `socinfo` 的 probe 被推迟到启动之后也照样算数。启动时打印当时找到的名字 `sched_walt: SoC <名字>`，找不到时打印 `sched_walt: no known SoC device yet; SoC defaults unless one registers before WALT initializes`。没有表里 SoC 的设备（`socinfo` 没 probe，或 WALT 不认识这颗 SoC）时用默认值，和模块形态拿到 NULL 时一样。</sub>

`tests/sched/walt_start/qemu/soc_names.py` checks that `walt_socs` matches
the comparisons. `tests/sched/walt_start/qemu/run.sh` boots a build of
`test/gki-android16-6.12-walt-start` or `test/gki-android17-6.18-walt-start` (QEMU
test profiles without a package) in QEMU once per case, with the `socinfo`
stand-in `tests/platform/socinfo`, and checks the name that the start finds.
QEMU has no CPU frequency policies, so WALT never initializes there: the
configuration and the tuning that follows from the name are not exercised.<br>
<sub>`tests/sched/walt_start/qemu/soc_names.py` 检查 `walt_socs` 和这些比较是否一致。`tests/sched/walt_start/qemu/run.sh` 在 QEMU 里按用例逐次启动 `test/gki-android16-6.12-walt-start` 或 `test/gki-android17-6.18-walt-start` 的构建（只给 QEMU 用，不出刷机包），配 `socinfo` 替身 `tests/platform/socinfo`，检查启动时找到的名字。QEMU 没有 CPU 调频策略，WALT 在里面不会完成初始化，配置和由名字决定的调参都没有被执行到。</sub>

## OEM hooks · OEM 钩子

The `oem_hooks` option enables an optional contribution to the same
`sched_walt` object. The host defines the hooks in `walt_oem_hooks.h` in terms
of scheduler policy. An active contributor supplies `walt_oem_impl.h` for
inline hooks and compiles out-of-line hooks into the object. With the option
off, the host uses its own policy. The optional task and group extension
areas default to zero bytes.<br>
<sub>`oem_hooks` 选项可启用同一 `sched_walt` 对象中的扩展贡献。宿主在 `walt_oem_hooks.h` 中以调度策略术语定义钩子。启用的贡献者通过 `walt_oem_impl.h` 提供内联钩子，并在对象中编译其余钩子。选项关闭时宿主使用自身策略。任务和任务组的可选扩展区域默认为零字节。</sub>

## Headers · 头文件

WALT installs headers for the features that build against its layouts, such
as OEM extensions and their tests: `<lunar/walt/api.h>` (the public interface,
`include/linux/sched/walt.h` here), `<lunar/walt/walt.h>` (the internal layouts)
and `<lunar/walt/trace.h>` (the trace events). These headers include `voter.h`
and `walt_oem_hooks.h` by file name, so both are installed next to them. Vendor
kernels keep the public interface at `<linux/sched/walt.h>`. This tree does not
install it there, because that would also reach the module group sources that
include that name. Inside WALT, `walt.h` includes the public interface by its
installed name. `<lunar/walt/policy.h>` (the policy table below) stands alone:
it includes only `<linux/types.h>`.<br>
<sub>WALT 给按它的布局编译的特性（OEM 扩展和它们的测试）装头：`<lunar/walt/api.h>`（公开接口，即本目录的 `include/linux/sched/walt.h`）、`<lunar/walt/walt.h>`（内部布局）、`<lunar/walt/trace.h>`（trace 事件）。这几个头按文件名引用 `voter.h` 和 `walt_oem_hooks.h`，所以这两个也装在旁边。厂商内核把公开接口放在 `<linux/sched/walt.h>`；本树不装到那里，因为那样也会波及按这个名字 include 的模块组源码。WALT 内部的 `walt.h` 也按装后的名字引用公开接口。`<lunar/walt/policy.h>`（下面的策略表）不依赖其他头：只包含 `<linux/types.h>`。</sub>

## Boost accounting · 提权记账

When `core/boost` is selected and WALT is built in, `walt_lunar_boost.h`
reports three boosts to it: a task holds `mvp` from its insertion into an
MVP list in `walt_cfs_enqueue_task()` until `walt_cfs_deactivate_mvp_task()`
(the reason is `mvp_prio`, with `0x200` set when the OEM enqueue hook changed
it); `sched_boost` is held while the effective boost type is not 0 (the
reason is the type); `input` is held from an input boost whose highest
per-CPU floor is above 0 until the reset worker runs (the reason is that floor
in kHz). The input floor is the requested one: the frequency QoS update gives
WALT no result to check. A WALT module reports nothing, because `core/boost`
exports no symbols.<br>
<sub>选了 `core/boost` 且 WALT 内建时，`walt_lunar_boost.h` 向它报告三种提权：任务从 `walt_cfs_enqueue_task()` 插入 MVP 链表起持有 `mvp`，到 `walt_cfs_deactivate_mvp_task()` 为止（reason 为 `mvp_prio`，OEM 入队钩子改过它时置 `0x200`）；生效的 boost 类型非 0 期间持有 `sched_boost`（reason 为类型）；最高的每 CPU 下限大于 0 的输入提权从应用起持有 `input`，到复位 worker 运行为止（reason 为该下限，单位 kHz）。输入下限是请求值：频率 QoS 更新不给 WALT 返回可检查的结果。WALT 模块不报告，因为 `core/boost` 不导出符号。</sub>

## Policy table · 策略表

A kernel feature can choose the CPU of a CFS task that wakes, forks or execs
through WALT's policy table. It includes `<lunar/walt/policy.h>`, declares `requires =
["sched/walt"]`, fills a `struct walt_policy` with a name and a
`select_cpu` callback and passes it to `walt_policy_register()`. The CFS
placement asks the registered policies once its own search has picked the
candidate CPUs, before its shortcuts and its energy comparison. It asks them
in registration order and places the task on the first answer that is an
active CPU of `ctx->candidates`; after -1 (any negative value) it asks the
next policy, and keeps its own choice when no policy places the task. The table holds 8 policies: registration returns -EINVAL without a
name or callback, -EEXIST for a policy that is registered already and
-EBUSY when the table is full. With no policy registered, the check costs
one static branch. The tick's misfit check reuses the search but asks no
policy.<br>
<sub>内核特性可以通过 WALT 的策略表为唤醒、fork 或 exec 的 CFS 任务选 CPU。它包含 `<lunar/walt/policy.h>`，声明 `requires = ["sched/walt"]`，在 `struct walt_policy` 里填好名字和回调 `select_cpu`，交给 `walt_policy_register()`。CFS 选核在自己的搜索选出候选 CPU 之后、走捷径和比较能耗之前询问已注册的策略：按注册顺序问，任务放到第一个属于 `ctx->candidates` 的活动 CPU 上；回答 -1（任何负值）就问下一个策略，没有策略给出 CPU 时保留 WALT 自己的选择。表里最多 8 个策略：没有名字或回调时注册返回 -EINVAL，策略已注册返回 -EEXIST，表满返回 -EBUSY。没有注册任何策略时，这次检查只花一个静态分支。tick 的 misfit 检查复用这次搜索，但不询问策略。</sub>

`select_cpu` runs in `select_task_rq_fair` with `p->pi_lock` held,
interrupts off and the RCU read lock held: it must not sleep, take a runqueue lock, print or
allocate. An answer that is neither negative nor an active CPU of the
candidates is an error, and so is, in kernels with lockdep, a call longer
than 50 µs. After 3 errors within 10 s WALT stops asking the policy until it
is unregistered and prints `sched_walt: policy <name> disabled after 3
errors in 10 s` once. The struct, its name and the callback's code must stay
valid and unchanged until `walt_policy_unregister()` returns. That call
removes the policy and waits until no CPU is inside the callback, so a
provider frees the struct or lets its module unload only after it. Both
calls may sleep and take the CPU hotplug lock, so neither may run in a
hotplug callback or under `cpus_read_lock()`.<br>
<sub>`select_cpu` 在 `select_task_rq_fair` 里运行，此时持有 `p->pi_lock`、关中断并处于 RCU 读侧：不能睡眠、拿运行队列锁、打印或分配内存。既非负值、也不是候选里的活动 CPU 的回答算一次错误；开了 lockdep 的内核里，一次调用超过 50 µs 也算。10 s 内错 3 次后，WALT 不再询问这个策略，直到它注销，并打印一次 `sched_walt: policy <name> disabled after 3 errors in 10 s`。结构体、名字和回调的代码在 `walt_policy_unregister()` 返回之前必须有效且不变。这个调用移除策略，并等到没有 CPU 还在回调里，所以提供方要等它返回后才能释放结构体或让模块卸载。两个调用都可能睡眠，并会拿 CPU 热插拔锁，所以都不能在热插拔回调里或持有 `cpus_read_lock()` 时调用。</sub>

A C provider writes the callback as an ordinary function. A Rust provider
declares it in its own header, as `int my_select(const struct
walt_policy_ctx *ctx);`, and implements it with `#[lunar::c_fn(my_select)]`
in an object with `glue = true`, so that its entry carries the kCFI type of
the C function pointer, which WALT's call checks. It calls the two functions
through its bindgen input, which includes `<lunar/walt/policy.h>`: the
exports are C functions of WALT (`ffi/policy.c`), not Rust exports for
`lunar::import!`. That unit sees only the header's forward declarations of
`task_struct` and `cpumask`, so the CRCs of the two exports do not depend on
the kernel tree.<br>
<sub>C 提供方把回调写成普通函数。Rust 提供方在自己的头文件里声明它，如 `int my_select(const struct walt_policy_ctx *ctx);`，在 `glue = true` 的对象里用 `#[lunar::c_fn(my_select)]` 实现，这样入口带的是 C 函数指针的 kCFI 类型，WALT 的调用会检查它。两个函数通过它的 bindgen 输入调用，输入里包含 `<lunar/walt/policy.h>`：这两个导出是 WALT 的 C 函数（`ffi/policy.c`），不是供 `lunar::import!` 用的 Rust 导出。这个编译单元只看到头文件对 `task_struct` 和 `cpumask` 的前置声明，所以两个导出的 CRC 不随内核源码树变化。</sub>

## Interface · 接口

- `/sys/module/sched_walt/parameters/midpoint_freq`
- `/sys/module/sched_walt/parameters/qos_timeout_ms`
