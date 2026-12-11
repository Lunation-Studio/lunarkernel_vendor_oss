# core/boost: boost accounting of the lunar core · lunar core 的提权记账

Which mechanism boosts which task, which system-wide boost is held, for how long, and how often
several of them hold at once. Source features report where a boost takes effect and where it
ends; core/boost only counts and traces. Read-only: remove this feature and every call to it,
and the phone behaves the same; only the data goes away. Nothing may read
`lunar_boost_kinds()` or `lunar_boost_globals()` to change a decision.<br>
<sub>哪种机制在给哪个任务提权，哪种全局提权正持有，持续多久，几种同时持有有多频繁。来源特性在提权生效和结束的地方报告；core/boost 只计数和发 trace。只读层：删掉本特性和对它的每一处调用，手机行为不变，只少了数据。任何代码都不得读 `lunar_boost_kinds()` 或 `lunar_boost_globals()` 来改决定。</sub>

Built in only, off by default. Requires `core/ext` (one 8-byte word in the task area) and
`core/stats`. No sysctl: a source reports only while this feature is built in.<br>
<sub>只内建，默认关。依赖 `core/ext`（task 区一个 8 字节的字）和 `core/stats`。没有 sysctl：本特性编进内核时来源才报告。</sub>

## Kinds · 种类

Kinds are named by the mechanism that takes effect, not by who asked for it: QoS inheritance,
speedlock, mi_game and metis all reach the same vip_sched priority, and counting them apart would
report one boost as stacked. The requester goes into the trace reason where the source knows it.<br>
<sub>种类按生效的机制分，不按请求方分：QoS 继承、speedlock、mi_game、metis 最终都落到 vip_sched 的同一个优先级上，分开记会把同一次提权记成叠加。来源知道请求方时写进 trace 的 reason。</sub>

| Kind<br><sub>种类</sub> | Number<br><sub>编号</sub> | Held while<br><sub>持有期间</sub> | reason |
| --- | --- | --- | --- |
| `mvp` | task 0<br><sub>任务 0</sub> | the task is on a WALT MVP list<br><sub>任务在 WALT MVP 链表上</sub> | `mvp_prio`; `0x100` promoted by perf_helper, `0x200` the OEM enqueue hook changed `mvp_prio`<br><sub>`mvp_prio`；`0x100` 表示 perf_helper 提升，`0x200` 表示 OEM 入队钩子改过 `mvp_prio`</sub> |
| `vip` | task 1<br><sub>任务 1</sub> | the task is on a vip_sched VIP list<br><sub>任务在 vip_sched VIP 链表上</sub> | the VIP priority (s32 as u32)<br><sub>VIP 优先级（s32 按 u32）</sub> |
| `rt` | task 2<br><sub>任务 2</sub> | os_cpu_qs set an RT policy<br><sub>os_cpu_qs 设了 RT 策略</sub> | QS event `<< 8` \| RT priority<br><sub>QS 事件 `<< 8` \| RT 优先级</sub> |
| `sched_boost` | global 0<br><sub>全局 0</sub> | the WALT effective sched_boost type is not 0<br><sub>WALT 生效的 sched_boost 类型不为 0</sub> | the type<br><sub>类型</sub> |
| `input` | global 1<br><sub>全局 1</sub> | a WALT input boost floor is applied<br><sub>WALT input boost 下限已应用</sub> | the highest floor in kHz<br><sub>最高下限，kHz</sub> |
| `powersave` | global 2<br><sub>全局 2</sub> | powersave boost mode has lifted the frequency caps<br><sub>powersave 提权模式解除了频率上限</sub> | 1 |
| `game_floor` | global 3<br><sub>全局 3</sub> | a mi_game MIGT CPU frequency floor is set<br><sub>mi_game MIGT 设了 CPU 频率下限</sub> | the highest floor in kHz<br><sub>最高下限，kHz</sub> |

The numbers appear in the trace and never change; new kinds are appended.<br>
<sub>编号进 trace，永不改变；新种类往后加。</sub>

## Interface · 接口

C, `<lunar/boost.h>`; the functions are not exported. Built-in C calls them directly; modules go
through the lunar crate.<br>
<sub>C，`<lunar/boost.h>`；函数不导出。内建 C 直接调，模块经 lunar crate。</sub>

| Function<br><sub>函数</sub> | Context<br><sub>上下文</sub> | What<br><sub>作用</sub> |
| --- | --- | --- |
| `lunar_boost_grant(p, k, reason)` | any; the caller holds a reference to `p`, an RCU read-side section in which `p` is valid, or `p`'s run-queue lock<br><sub>任意；调用方持有 `p` 的引用、处在 `p` 有效的 RCU 读侧区间里，或持有 `p` 的运行队列锁</sub> | `k` takes effect on `p`; granting a held kind again records the new reason<br><sub>`k` 在 `p` 上生效；再次授予已持有的种类只记下新的 reason</sub> |
| `lunar_boost_drop(p, k)` | as above<br><sub>同上</sub> | `k` ends on `p`<br><sub>`k` 在 `p` 上结束</sub> |
| `lunar_boost_kinds(p)` | any<br><sub>任意</sub> | bit `k` set while `k` holds `p`<br><sub>`k` 持有 `p` 期间第 `k` 位为 1</sub> |
| `lunar_boost_global_grant(g, reason)`, `lunar_boost_global_drop(g)`<br><sub>`lunar_boost_global_grant(g, reason)`、`lunar_boost_global_drop(g)`</sub> | any<br><sub>任意</sub> | the same for a global boost<br><sub>全局提权的同样操作</sub> |
| `lunar_boost_globals()` | any<br><sub>任意</sub> | bit `g` set while `g` is held<br><sub>`g` 持有期间第 `g` 位为 1</sub> |
| `lunar_boost_clear_all(k)` | process context, may sleep<br><sub>进程上下文，会睡眠</sub> | drops `k` on every task: waits for an RCU grace period, then walks the threads under `tasklist_lock`; the source must have stopped granting `k`<br><sub>在所有任务上撤销 `k`：先等一个 RCU 宽限期，再持 `tasklist_lock` 遍历线程；来源必须已停止授予 `k`</sub> |

`/sys/kernel/lunar/core/boost/stats` (0400), in this order:<br>
<sub>`/sys/kernel/lunar/core/boost/stats`（0400），按此顺序：</sub>

| Counter<br><sub>计数</sub> | What<br><sub>含义</sub> |
| --- | --- |
| `grant_calls`, `drop_calls`<br><sub>`grant_calls`、`drop_calls`</sub> | calls of the grant and drop functions, task and global, except calls after exit<br><sub>授予、撤销函数的调用次数，任务和全局都算，退出后的调用不算</sub> |
| `regrants` | grants of a kind already held<br><sub>授予已持有的种类</sub> |
| `drops_unheld` | drops of a kind not held (no event)<br><sub>撤销未持有的种类（不发事件）</sub> |
| `calls_after_exit` | grants and drops on a task after its `sched_process_exit`; they change nothing<br><sub>任务过了 `sched_process_exit` 之后对它的授予和撤销；什么都不改</sub> |
| `exits_boosted` | tasks that held a kind when they exited<br><sub>退出时还持有种类的任务数</sub> |
| `clear_alls` | calls of `lunar_boost_clear_all()`<br><sub>`lunar_boost_clear_all()` 的调用次数</sub> |
| `flushes` | reads of this file, each of which closed the open periods first<br><sub>读本文件的次数，每次读前先结掉开着的时段</sub> |
| `boosted_us` | task-µs with at least one kind held<br><sub>至少持有一种的任务·µs</sub> |
| `stacked_us` | task-µs with two kinds or more held<br><sub>持有两种及以上的任务·µs</sub> |
| `mvp_grants`, `mvp_us`, `mvp_stacked_us`, the same for `vip` and `rt`<br><sub>`mvp_grants`、`mvp_us`、`mvp_stacked_us`，`vip`、`rt` 同</sub> | per kind: grants of the kind while not held, task-µs held, task-µs held together with another kind<br><sub>每个种类：未持有时的授予次数、持有的任务·µs、和其他种类同时持有的任务·µs</sub> |
| `mvp_vip_us`, `mvp_rt_us`, `vip_rt_us`, `mvp_vip_rt_us`<br><sub>`mvp_vip_us`、`mvp_rt_us`、`vip_rt_us`、`mvp_vip_rt_us`</sub> | task-µs in which exactly these kinds were held<br><sub>正好持有这几种的任务·µs</sub> |
| `rt_reconciled` | `rt` dropped because the task was no longer an RT task (see the rules)<br><sub>任务已不是 RT 任务而撤掉的 `rt`（见规则）</sub> |
| `global_boosted_us`, `global_stacked_us`<br><sub>`global_boosted_us`、`global_stacked_us`</sub> | µs with at least one, two or more global boosts held<br><sub>至少一种、两种及以上全局提权持有的 µs</sub> |
| `sched_boost_grants`, `sched_boost_us`, the same for `input`, `powersave` and `game_floor`<br><sub>`sched_boost_grants`、`sched_boost_us`，`input`、`powersave`、`game_floor` 同</sub> | per global boost: grants while not held, µs held<br><sub>每个全局提权：未持有时的授予次数、持有的 µs</sub> |
| the timing pairs `call`, `flush`, `exit`<br><sub>计时对 `call`、`flush`、`exit`</sub> | every grant and drop call, the flush of a read, the exit probe<br><sub>每次授予和撤销调用、读时的 flush、退出探针</sub> |

The `*_us` counters of task kinds are task-µs, summed over tasks, so they can exceed wall time.<br>
<sub>任务种类的 `*_us` 是任务·µs，按任务累加，可以超过墙钟时间。</sub>

Tracepoints:<br>
<sub>Tracepoint：</sub>

- `lunar:lunar_boost_grant` (`global pid tgid kind reason old new comm`): every grant, also of a
  kind already held, whose reason may have changed.<br>
  <sub>`lunar:lunar_boost_grant`（`global pid tgid kind reason old new comm`）：每次授予，含已持有的种类（reason 可能变了）。</sub>
- `lunar:lunar_boost_drop` (`global pid tgid kind old new comm`): a held kind ended, by a drop,
  `lunar_boost_clear_all()` or the RT reconciliation.<br>
  <sub>`lunar:lunar_boost_drop`（`global pid tgid kind old new comm`）：持有的种类结束，来自撤销、`lunar_boost_clear_all()` 或 RT 校正。</sub>

`old` and `new` are the kinds held before and after. A global boost has `global=1`, `pid=-1`,
`tgid=-1` and an empty `comm`. The end of a task's kinds at exit has no event; the trace has
`sched:sched_process_exit`.<br>
<sub>`old` 和 `new` 是前后持有的种类。全局提权 `global=1`、`pid=-1`、`tgid=-1`、`comm` 为空。任务退出时种类结束不发事件；trace 里有 `sched:sched_process_exit`。</sub>

## Rules · 规则

- State: one 64-bit word per task: bits 0-14 the kinds held, bit 15 exited, bits 16-63 when the
  kinds last changed, the low 48 bits of `local_clock()` in µs. The global boosts have one such
  word. Every change is one compare-and-exchange loop that reads the clock again on each try; the
  CPU whose exchange succeeds attributes the time since the old stamp to the old kinds, so
  concurrent calls neither lose nor double-count a period. A period that would be negative
  (another CPU's clock was ahead) counts 0.<br>
  <sub>状态：每个任务一个 64 位字：bit0-14 持有的种类，bit15 已退出，bit16-63 种类上次变化的时刻，取 `local_clock()` 的 µs 值的低 48 位。全局提权也有一个这样的字。每次变化是一个 compare-and-exchange 循环，每次重试都重读时钟；交换成功的那个 CPU 把从旧时间戳到现在的时长记给旧种类，所以并发调用不会漏记也不会重记。为负的时段（另一个 CPU 的时钟快）记 0。</sub>
- No locks, no sleeping, any context, except `lunar_boost_clear_all()`.<br>
  <sub>不加锁、不睡眠、任何上下文可调，`lunar_boost_clear_all()` 除外。</sub>
- Exit: the `sched_process_exit` probe closes the last period, drops every kind and sets the
  exited bit. Later calls, such as WALT taking the task off its MVP list in its last
  `schedule()`, only count `calls_after_exit`. The task area of a new task starts at zero, so
  nothing is inherited at fork.<br>
  <sub>退出：`sched_process_exit` 探针结掉最后一段、撤掉所有种类、置已退出位。之后的调用（比如 WALT 在任务最后一次 `schedule()` 里把它移出 MVP 链表）只计 `calls_after_exit`。新任务的 task 区从零开始，fork 时什么都不继承。</sub>
- Flush: before every read of the stats file, the periods of every thread that holds a kind,
  and of the global word, are closed (the kinds stay), so a boost held across two reads, such as
  a game thread's VIP for a whole session, shows up in both.<br>
  <sub>flush：每次读 stats 文件前，持有种类的每个线程和全局字的时段都结一次（种类不变），所以跨两次读一直持有的提权（比如游戏线程一整局的 VIP）在两次读里都看得到。</sub>
- RT reconciliation: in the flush and on every `mvp` grant, a task that holds `rt` but is no
  longer an RT task loses `rt` and `rt_reconciled` grows. A task on an MVP list is a fair task.<br>
  <sub>RT 校正：flush 时和每次 `mvp` 授予时，持有 `rt` 但已不是 RT 任务的任务会被撤掉 `rt`，`rt_reconciled` 加一。在 MVP 链表上的任务是公平调度类任务。</sub>

## Limits · 限制

- The time is the wall time that a kind held a task while the system was awake: `local_clock()`
  stops in suspend. It includes time the task slept for `rt`; `mvp` and `vip` hold only while
  the task is runnable, because the sources report the list entry and exit. Intersect with
  running time through the Perfetto sched tracks.<br>
  <sub>时长是系统醒着时种类持有任务的墙钟时间：`local_clock()` 在休眠时停。`rt` 包括任务睡着的时间；`mvp` 和 `vip` 只在任务可运行时持有，因为来源报告的是入链和出链。要和运行时间求交，用 Perfetto 的 sched 轨道。</sub>
- `rt` may stay set after another party reverted the policy (the binder preset,
  `sched_setscheduler()` from user space) until the next flush or `mvp` grant reconciles it.<br>
  <sub>别处把策略改回去之后（binder 预设、用户态 `sched_setscheduler()`），`rt` 可能还留着，直到下一次 flush 或 `mvp` 授予把它校正掉。</sub>
- The flush is best effort: a thread that the RCU walk misses, during an exec that swaps the
  leader, is closed at its next change. Repeated flushes are idempotent.<br>
  <sub>flush 尽力而为：RCU 遍历漏掉的线程（exec 换组长期间）在它下一次变化时结算。重复 flush 结果不变。</sub>
- The calls are cheap but not free, and WALT and vip_sched make them under the run-queue lock.
  Measure the cost of one accounting call on QEMU and on the device before comparing kernels:
  with `/proc/sys/lunar/core/stats/overhead` at `1`, `call_ns` / `call_timed` is the mean time of
  one grant or drop.<br>
  <sub>调用开销小但不为零，WALT 和 vip_sched 在持 run-queue 锁时调用。比较内核前，先在 QEMU 和真机上量一次记账调用的开销：`/proc/sys/lunar/core/stats/overhead` 为 `1` 时，`call_ns` / `call_timed` 是一次授予或撤销的平均耗时。</sub>
- The counters measure what the sources report; a source that misses an end leaves the kind set
  until the task exits or the source calls `lunar_boost_clear_all()`.<br>
  <sub>计数反映来源报告的内容；来源漏报结束时，种类会一直留到任务退出或来源调 `lunar_boost_clear_all()`。</sub>
- The criterion for every call site: remove this feature and the phone behaves the same.<br>
  <sub>每个调用点的判据：删掉本特性，手机行为不变。</sub>
- `CONFIG_LUNAR_CORE_BOOST_TEST_HOOKS` (testing only, selected only by test fixtures) adds
  `lunar_boost_test_advance_us()` from `<lunar/boost_test.h>`, which moves the clock of every
  later change forward. It has no run-time interface and must be off in a product kernel.<br>
  <sub>`CONFIG_LUNAR_CORE_BOOST_TEST_HOOKS`（只供测试，只由测试夹具选）从 `<lunar/boost_test.h>` 加 `lunar_boost_test_advance_us()`，把之后每次变化的时钟往前拨。它没有运行时接口，产品内核里必须关。</sub>

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `include/boost.h` | installed as `<lunar/boost.h>`: kinds, grants, drops, reads<br><sub>装成 `<lunar/boost.h>`：种类、授予、撤销、读取</sub> |
| `include/boost_test.h` | installed as `<lunar/boost_test.h>`: the test hook<br><sub>装成 `<lunar/boost_test.h>`：测试钩子</sub> |
| `boost.c` | the state words, the counters, the flush, the exit probe<br><sub>状态字、计数、flush、退出探针</sub> |
| `boost_trace.h` | `lunar:lunar_boost_grant`, `lunar:lunar_boost_drop`<br><sub>`lunar:lunar_boost_grant`、`lunar:lunar_boost_drop`</sub> |
