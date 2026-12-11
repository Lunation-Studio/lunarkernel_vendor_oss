# core/ctx: task and process context of the lunar core · lunar core 的任务与进程上下文

Facts about every thread and process that other features base their decisions on, render-chain
hints that other features set on threads, the processes that are visible now, and a reference
tier derived from them. Read-only:
remove any line of this feature and the phone behaves the same; only the data goes away.<br>
<sub>其他特性据以决策的每个线程、每个进程的事实，其他特性在线程上设的渲染链提示，此刻可见的进程，以及由此推出的参考分级。只读层：删掉本特性任何一行，手机行为不变，只少了数据。</sub>

Built in only, off by default. Requires `core/ext` (the facts live in its extension areas) and
`core/stats`; with `core/state` selected it is the `top_app` source there (provider `cgroup`)
and follows the display state for the Recent tier, and without it builds and keeps the tables
alone.<br>
<sub>只内建，默认关。依赖 `core/ext`（事实存在它的扩展区里）和 `core/stats`；选了 `core/state` 时作为那里的 `top_app` 来源（提供方 `cgroup`），并跟随显示状态用于 Recent 分级；不选时照样能编，表只留在本特性里。</sub>

## Facts · 事实

| Fact<br><sub>事实</sub> | Kept in<br><sub>存放</sub> | Written by<br><sub>写入点</sub> |
| --- | --- | --- |
| thread group<br><sub>线程分组</sub> | task area, bits 0-3<br><sub>task 区 bit0-3</sub> | `android_vh_cgroup_attach` (cpuset on the v1 hierarchy), `task_newtask` for new tasks<br><sub>`android_vh_cgroup_attach`（v1 层级上的 cpuset），新任务由 `task_newtask` 补</sub> |
| process group<br><sub>进程分组</sub> | process area<br><sub>signal 区</sub> | attach, by the leader or, when the leader is exiting, by any thread of the process; `task_newtask` for a new process<br><sub>attach，由组长写；组长退出中时由本进程任一线程写；新进程由 `task_newtask` 补</sub> |
| entered / left top-app<br><sub>进入 / 离开 top-app</sub> | process area<br><sub>signal 区</sub> | attach only: entering by migration; leaving only after an entry<br><sub>只由 attach 写：经迁移进入；离开只在记过进入时记</sub> |
| left top-app asleep (raw and stable, or raw only), display wake count then<br><sub>灭屏离开 top-app（原始值和稳定值都灭，或只有原始值灭）、当时的亮屏计数</sub> | process area, bits 4, 5 and 8-31 of the group word<br><sub>signal 区，分组字 bit4、bit5 和 bit8-31</sub> | attach, when the process leaves top-app; cleared when it enters again<br><sub>attach，在进程离开 top-app 时写；再次进入时清掉</sub> |
| frozen since<br><sub>冻结起始</sub> | process area<br><sub>signal 区</sub> | `cgroup_notify_frozen` |
| frozen now<br><sub>此刻是否冻结</sub> | not kept<br><sub>不存</sub> | read: `CGRP_FREEZE` or `CGRP_FROZEN` on the default-hierarchy cgroup; system sleep (PM freezing) does not count; false for kernel threads<br><sub>读时看默认层级 cgroup 的 `CGRP_FREEZE` 或 `CGRP_FROZEN`；系统休眠（PM 冻结）不算；内核线程恒 false</sub> |
| name marks RenderThread, surfaceflinger<br><sub>名字位 RenderThread、surfaceflinger</sub> | task area, bits 4-5<br><sub>task 区 bit4-5</sub> | `task_newtask` (`comm` of the new task), `task_rename` (the new name, also on exec)<br><sub>`task_newtask`（新任务的 `comm`）、`task_rename`（新名字，含 exec）</sub> |
| hints scene, keytask, game<br><sub>提示 scene、keytask、game</sub> | task area, bits 6-8 (bit 9 kept for a later source)<br><sub>task 区 bit6-8（bit9 留给以后的来源）</sub> | `lunar_ctx_hint_set()` of the source feature, one source per hint<br><sub>来源特性调 `lunar_ctx_hint_set()`，每个提示一个来源</sub> |
| uid | not kept<br><sub>不存</sub> | read<br><sub>读时取</sub> |

The group is the name of the level-1 ancestor of the cpuset: `top-app`, `foreground`,
`background`, `system-background`, `restricted`, `foreground_window` (visible freeform windows
that are not top-app, Android 16); anything else (the root and vendor groups such as
`audio-app` included) is `other`, and a task never written is `unknown`. Seven values fill the
3 bits of the task area; another group needs the private bit layout of the task area
rearranged. A cpuset on the v2 hierarchy is skipped and counted
(`attach_v2_skipped`). A name mark is set when the first 15 bytes of the name equal
`RenderThread` or `surfaceflinger` exactly.<br>
<sub>分组取 cpuset 一级祖先的名字：`top-app`、`foreground`、`background`、`system-background`、`restricted`、`foreground_window`（安卓 16 里不是 top-app 的可见小窗）；其他（含根，以及 `audio-app` 这类厂商组）为 `other`，从没写过为 `unknown`。7 个值占满 task 区的 3 位，再加分组要重排 task 区的私有位布局。v2 层级上的 cpuset 跳过并计数（`attach_v2_skipped`）。名字的前 15 字节与 `RenderThread` 或 `surfaceflinger` 整串相等才置名字位。</sub>

`task_newtask` runs after the new task is in its cgroups and before it first runs. It only fills
a group that attach has not written yet, and for a new process it writes the group without the
top-app times, so attach and newtask end with the value of the migration whichever comes first.
A process forked inside top-app therefore has its main thread counted as Critical, but it has no
top-app entry time and is not a `top_app` candidate; leaving does not make it Recent.<br>
<sub>`task_newtask` 在新任务进了 cgroup 之后、第一次运行之前触发。它只补 attach 还没写过的分组；新进程的分组写入不带 top-app 时间，所以 attach 和 newtask 不论谁先，最后都是迁移后的值。因此在 top-app 里 fork 出的进程，主线程算 Critical，但没有进入 top-app 的时间、不是 `top_app` 候选，离开后也不会变成 Recent。</sub>

Times are boot time in ms (suspend included) truncated to 32 bits; 0 means never. Compare them by
wrapping subtraction. A process that left top-app more than 49.7 days ago may be taken for Recent
once.<br>
<sub>时间是开机毫秒（含休眠），截成 32 位；0 表示从未。比较一律用回绕减法。离开 top-app 超过 49.7 天的进程可能被误判一次 Recent。</sub>

## Hints · 提示

A hint marks a thread that a source feature knows to be on the render chain: `scene` for the
threads of the scene list that user space writes, `keytask` for the frame-producing key tasks of
the performance HAL, `game` for the render threads of the game that the game scheduler drives.
Each hint has its own bit and one source; a source changes only its own bit,
so attach, rename and the other hint never overwrite it. A hint is not inherited: the task area
of a new task starts at zero.<br>
<sub>提示标记来源特性知道在渲染链上的线程：`scene` 是用户态写的场景列表里的线程，`keytask` 是性能 HAL 里产帧的关键任务，`game` 是游戏调度器驱动的游戏渲染线程。每个提示一位、一个来源；来源只改自己那一位，所以 attach、改名和另一个提示都不会覆盖它。提示不继承：新任务的 task 区从零开始。</sub>

- `lunar_ctx_hint_claim(h, owner)` takes the claim of `h` for `owner`, an address that
  identifies the source (such as one of its statics); `-EBUSY` while another owner holds it or
  it is being released. Process context.<br>
  <sub>`lunar_ctx_hint_claim(h, owner)` 为 `owner` 占用 `h`；`owner` 是标识来源的地址（例如来源的一个 static）。别的 owner 占着或正在释放时返回 `-EBUSY`。进程上下文。</sub>
- `lunar_ctx_hint_set(p, h, owner, on)` works in any context; the caller holds a reference to `p`
  or is in an RCU read-side section. It does nothing unless `owner` holds the claim of `h`.
  `lunar_ctx_hints(p)` returns bit `h` set while hint `h` is on.<br>
  <sub>`lunar_ctx_hint_set(p, h, owner, on)` 任何上下文可调；调用者持 `p` 的引用或在 RCU 读侧临界区里。`owner` 没占用 `h` 时什么都不做。`lunar_ctx_hints(p)` 在提示 `h` 开着时置 bit `h`。</sub>
- `lunar_ctx_hint_release(h, owner)` releases the claim, in process context: later sets of
  `owner` do nothing, it waits for an RCU grace period so that the sets that already passed the
  check finish, walks the threads under `tasklist_lock` to clear `h`, and only then lets `h` be
  claimed again. A source releases its claim before it unloads.<br>
  <sub>`lunar_ctx_hint_release(h, owner)` 在进程上下文里释放占用：之后 `owner` 的设置都不生效；先等一个 RCU 宽限期，让已经过了检查的设置做完，再在 `tasklist_lock` 下遍历线程清掉 `h`，最后才允许重新占用。来源卸载前要释放占用。</sub>
- `lunar_ctx_render()` is true for the RenderThread name mark or any hint, and the Critical tier
  counts a hint like the RenderThread mark, inside the top-app process only.<br>
  <sub>`lunar_ctx_render()` 对 RenderThread 名字位或任一提示为真；Critical 分级把提示当作 RenderThread 名字位，只在 top-app 进程里算。</sub>
- Rust sources use `lunar_core::ctx::HintSource` in a static: `claim()` returns a `HintClaim`
  that releases the claim when dropped, and `set()` passes the static as the owner.<br>
  <sub>Rust 来源把 `lunar_core::ctx::HintSource` 放在 static 里：`claim()` 返回 `HintClaim`，析构时释放占用；`set()` 用这个 static 当 owner。</sub>

## Reference tier · 参考分级

The first rule that holds, top to bottom (`appId` is `uid % 100000`):<br>
<sub>自上而下第一个成立的（`appId` = `uid % 100000`）：</sub>

| Tier<br><sub>分级</sub> | Rule<br><sub>规则</sub> |
| --- | --- |
| Critical | process group top-app and (main thread or RenderThread mark or any hint); or main thread with the surfaceflinger mark and `appId < 10000`<br><sub>进程分组为 top-app 且（主线程或有 RenderThread 名字位或带任一提示）；或主线程有 surfaceflinger 名字位且 `appId < 10000`</sub> |
| Foreground | thread group top-app, foreground or foreground_window<br><sub>线程分组为 top-app、foreground 或 foreground_window</sub> |
| Recent | process group not top-app and left top-app at most 300 s ago, or left it asleep (below)<br><sub>进程分组不是 top-app，且离开 top-app 不超过 300 秒，或灭屏离开（见下）</sub> |
| System | kernel threads<br><sub>内核线程</sub> |
| Frozen | frozen now<br><sub>此刻已冻结</sub> |
| Background | `appId >= 10000` |
| System | everything else (system daemons)<br><sub>其余（系统守护进程）</sub> |

The tier follows "is in the top-app cpuset now", inherited at fork included; the top-app times
and `top_app` follow "was migrated into top-app".<br>
<sub>分级看的是「此刻在不在 top-app cpuset」（含 fork 继承来的）；top-app 时间和 `top_app` 看的是「被迁进 top-app」。</sub>

When the display goes off, Android moves the top app to the background cpuset (`top-sleeping`)
while it stays the app that returns on wake-up. With `core/state` selected and the display state
known, a process **left top-app asleep** when the display was off or dozing at the leave (raw
and stable value), or the first stable off after the leave came at most 3 s after it (Android
may move the app before the panel reports), or at most 13 s after it when the raw value was off
or dozing at the leave (the longest debounce, 10 s, plus the 3 s; a raw off that goes back
before its debounce therefore does not count). Such a process is Recent while the display has
not gone on since the leave, and after the display next goes on, for 300 s from then, also when
it goes off again in that time. Later display cycles do not count. core/ctx counts how often the
stable display went on and records the count at each leave, so an old leave never becomes recent
again; a change through `unknown` (a provider gone, a mask written) counts only when the known
value before and after differ. The debounced times are taken on the core/ctx clock. Without
`core/state` or with the display state unknown, only the 300 s rule holds.<br>
<sub>灭屏时安卓把顶层应用移到 background cpuset（`top-sleeping`），但亮屏后回来的还是它。选了 `core/state` 且显示状态已知时，进程在离开时显示是灭屏或 doze（原始值和稳定值都是），或者离开后第一次稳定灭屏在 3 秒内（安卓可能先于面板上报就迁走应用），或者离开时原始值已是灭屏或 doze、第一次稳定灭屏在 13 秒内（最长去抖 10 秒加 3 秒；原始值在去抖结束前又变回亮屏就不算），就算**灭屏离开 top-app**。这样的进程在离开后还没亮过屏时算 Recent；之后第一次亮屏起再算 300 秒，这期间又灭屏也照算。更晚的亮灭屏周期不算。core/ctx 数稳定显示亮了几次，在每次离开时记下这个计数，所以旧的离开不会再变成 Recent；经过 `unknown` 的变化（提供者没了、改了掩码）只在前后两个已知值不同时才算。去抖后的时刻换算到 core/ctx 的时钟。没选 `core/state` 或显示状态未知时只用 300 秒那条。</sub>

## top_app

A table of up to four processes that entered top-app by migration, in order of entry. An entry
leaves the table when its process group leaves top-app or the process dies; when the table is
full, the earliest entry is evicted (`top_app_evicted`). Whenever the last entry changes, it is
reported to `core/state` as `<tgid> <uid>`, or `none` when the table is empty. Not debounced:
when the user switches apps, subscribers may briefly see `none` or the previous app.<br>
<sub>一张最多 4 项、按进入先后排的表，记经迁移进入 top-app 的进程。进程分组离开 top-app 或进程死亡时删项；表满时挤掉最早进入的那项（`top_app_evicted`）。每当最后一项变化，就以 `<tgid> <uid>` 报给 `core/state`，表空时报 `none`。不去抖：切应用时订阅者可能短暂看到 `none` 或上一个应用。</sub>

## Visible processes · 可见进程

A second table of up to eight processes whose process group is top-app (`TOP`) or
foreground_window (`WINDOW`), filled by attach like `top_app`. An entry joins when the process
group moves into one of the two groups, moves to the tail when it moves between them (keeping
the time it became visible), and leaves when the process group moves to any other group or the
process dies. When the table is full, the least recently changed entry that is not `TOP` is
evicted, or else the oldest one (`visible_evicted`). The display of an entry is unknown until a
provider can tell it. The table does not feed `top_app`, which keeps its own four-entry table.<br>
<sub>另一张最多 8 项的表，记进程分组为 top-app（`TOP`）或 foreground_window（`WINDOW`）的进程，和 `top_app` 一样由 attach 填。进程分组迁入两者之一时进表，在两者之间互转时挪到表尾（保留开始可见的时间），迁到别的分组或进程死亡时出表。表满时挤掉最久没变化的非 `TOP` 项，没有就挤最老的（`visible_evicted`）。项的屏幕在提供方能告诉之前为未知。这张表不参与 `top_app`，后者仍用自己的 4 项表。</sub>

- `lunar_ctx_visible(out, max)` copies the newest `min(max, count)` entries, least recently
  changed first, and returns the count; `struct lunar_ctx_visible` has `tgid`, `uid`,
  `since_ms`, `flags` (`LUNAR_CTX_VISIBLE_TOP`, `LUNAR_CTX_VISIBLE_WINDOW`; bits 2-7 kept for
  providers) and `display` (`LUNAR_CTX_DISPLAY_UNKNOWN`). Any context but NMI, also under a
  runqueue lock or a `pi_lock`: the table has its own lock, under which nothing else is called.<br>
  <sub>`lunar_ctx_visible(out, max)` 拷出最新的 `min(max, 项数)` 项，最久没变化的在前，返回项数；`struct lunar_ctx_visible` 有 `tgid`、`uid`、`since_ms`、`flags`（`LUNAR_CTX_VISIBLE_TOP`、`LUNAR_CTX_VISIBLE_WINDOW`；bit2-7 留给提供方）和 `display`（`LUNAR_CTX_DISPLAY_UNKNOWN`）。NMI 以外任何上下文可调，持运行队列锁或 `pi_lock` 也行：表有自己的锁，锁内不调别的。</sub>
- Rust: `lunar_core::ctx::visible()` returns a `Visible`, whose `iter()` gives `VisibleEntry`.<br>
  <sub>Rust：`lunar_core::ctx::visible()` 返回 `Visible`，`iter()` 给出 `VisibleEntry`。</sub>

## Interface · 接口

- `/sys/kernel/lunar/core/ctx/stats` (0400): `attach_calls`, `attach_tasks`,
  `attach_v2_skipped`, `group_changes` (thread groups changed by attach), `top_enter`,
  `top_leave`, `newtask_calls`, `newtask_slow` (cgroup id not in the 8-entry cache),
  `rename_calls`, `name_changes`, `frozen_calls`, `frozen_resolved`, `frozen_unresolved` (a
  `pid_<N>` path without such a process in that cgroup), `exit_calls`, `top_app_changes`, the
  timing pairs `attach`, `newtask`, `rename`, `frozen`, `exit`, `frozen_skipped` (the last path
  component is not `pid_<N>`, such as a frozen `uid_<U>` ancestor; normal),
  `top_app_evicted`, `hint_calls` (calls of `lunar_ctx_hint_set()` by the owner of the
  claim), `hint_sets` (a hint bit turned on), `hint_clears` (a hint bit turned off, by a set or a
  release), `hint_clear_alls` (claims released by `lunar_ctx_hint_release()`), `visible_enter`,
  `visible_leave`, `visible_evicted`, `top_leave_asleep` (leaves of top-app marked asleep).<br>
  <sub>`/sys/kernel/lunar/core/ctx/stats`（0400）：`attach_calls`、`attach_tasks`、`attach_v2_skipped`、`group_changes`（attach 改变的线程分组数）、`top_enter`、`top_leave`、`newtask_calls`、`newtask_slow`（cgroup id 不在 8 项缓存里）、`rename_calls`、`name_changes`、`frozen_calls`、`frozen_resolved`、`frozen_unresolved`（路径是 `pid_<N>` 但该 cgroup 里没有这个进程）、`exit_calls`、`top_app_changes`、计时对 `attach`、`newtask`、`rename`、`frozen`、`exit`、`frozen_skipped`（末段不是 `pid_<N>`，例如被冻结的祖先 `uid_<U>`，正常）、`top_app_evicted`、`hint_calls`（占用者调 `lunar_ctx_hint_set()` 的次数）、`hint_sets`（提示位由 0 变 1）、`hint_clears`（提示位由 1 变 0，含释放时的清除）、`hint_clear_alls`（`lunar_ctx_hint_release()` 释放占用的次数）、`visible_enter`、`visible_leave`、`visible_evicted`、`top_leave_asleep`（标为灭屏离开的次数）。</sub>
  - `proc_retry_exhausted` counts reads that find no consistent process snapshot in 64 tries. Reads wait for writes to finish.<br>
    <sub>`proc_retry_exhausted` 统计尝试 64 次仍未读到一致进程快照的次数。读取会等写入结束。</sub>
- `/sys/kernel/lunar/core/ctx/visible` (0400): one line per visible process, least recently
  changed first, `<display> <tgid> <uid> <flags> <since_ms>`, with `-` for an unknown display and
  `flags` in decimal (1 top-app, 2 foreground_window); empty when no process is visible.<br>
  <sub>`/sys/kernel/lunar/core/ctx/visible`（0400）：每个可见进程一行，最久没变化的在前，`<display> <tgid> <uid> <flags> <since_ms>`；屏幕未知写 `-`，`flags` 十进制（1 top-app，2 foreground_window）；没有可见进程时为空。</sub>
- The tracepoint `lunar:lunar_ctx_change` (`pid tgid kind old new comm`): kind 1 thread group,
  2 process group, 3 entered top-app, 4 left top-app, 5 frozen, 6 thawed, 7 name marks (bit 0
  RenderThread, bit 1 surfaceflinger), 8 hints (bit 0 scene, bit 1 keytask, bit 2 game). Only on
  changes. For kinds 1, 2, 7 and 8, `old` and `new` are the values before and after; kinds 3 and
  5 have `old=0` and `new` the time; kind 4 has `old` 1 when the leave was marked asleep (display off, raw and stable), else 0,
  and `new` the time; kind 6 has `old` the time it was frozen and `new=0`.<br>
  <sub>tracepoint `lunar:lunar_ctx_change`（`pid tgid kind old new comm`）：kind 1 线程分组、2 进程分组、3 进入 top-app、4 离开 top-app、5 冻结、6 解冻、7 名字位（bit0 RenderThread，bit1 surfaceflinger）、8 提示（bit0 scene，bit1 keytask，bit2 game）。只在变化时发。kind 1、2、7、8 的 `old`、`new` 是变化前后的值；kind 3、5 是 `old=0`、`new` 为时刻；kind 4 是 `old` 为 1（标为灭屏离开：原始值和稳定值都灭屏）或 0、`new` 为时刻；kind 6 是 `old` 为冻结时刻、`new=0`。</sub>
- No per-task file.<br>
  <sub>没有按任务的文件。</sub>

## Assumptions and limits · 前提与边界

- Android's layout: the cpusets on the v1 hierarchy (`/dev/cpuset`), the freezer on cgroup v2
  as `/uid_<U>/pid_<P>`. With another layout the data is `unknown` or missing and the counters
  above show it.<br>
  <sub>安卓的布局：cpuset 在 v1 层级（`/dev/cpuset`），冻结在 cgroup v2 的 `/uid_<U>/pid_<P>`。布局不同时数据为 `unknown` 或缺失，上面的计数能看出来。</sub>
- When `task_newtask` reads the name of a new task while another task renames it through
  `/proc/<tid>/comm`, the mark may stay on the old name until the next rename.<br>
  <sub>`task_newtask` 读新任务名字的同时，别的任务经 `/proc/<tid>/comm` 改了它的名字，名字位可能停在旧名字上，直到下一次改名。</sub>
- Probes: attach runs under `cgroup_mutex`, the freezer probe under a spinlock with interrupts
  off, all of them with preemption off. They take only spinlocks and write atomics, never sleep,
  and never call subscribers; attach and exit take the top-app table lock, and a change of the
  table head is reported to `core/state`, which queues its work. They also take the lock of the
  visible table, a leaf lock. Reads work in any context; `lunar_ctx_visible()` not in NMI.<br>
  <sub>探针：attach 在 `cgroup_mutex` 下跑，冻结探针在关中断的自旋锁下跑，全都关抢占。探针只拿自旋锁、写原子量，从不睡眠，也不调订阅者；attach 和 exit 会拿 top-app 表的锁，表头变化时报给 `core/state`，后者排它的 work；还会拿可见表的锁，那是叶子锁。读取任何上下文可用；`lunar_ctx_visible()` 不在 NMI 里。</sub>
- The display state comes from a `core/state` subscription, so it lags the stable value by the
  work item; the raw value read at a leave does not.<br>
  <sub>显示状态来自 `core/state` 订阅，比稳定值晚一个 work 的时间；离开时读的原始值不晚。</sub>
- `frozen_ms` of the process copy is set only while the process is frozen now. A frozen process
  moved out of its frozen cgroup gets no thaw notification, so when it is frozen again later, its
  time is still that of the first freeze.<br>
  <sub>进程快照的 `frozen_ms` 只在进程此刻冻结时才有值。冻结的进程被迁出冻结 cgroup 时收不到解冻通知，所以它之后再次被冻结时，时间仍是第一次冻结的时刻。</sub>
- `CONFIG_LUNAR_CORE_CTX_TEST_HOOKS` (testing only, selected only by test fixtures) adds
  `lunar_ctx_test_seed()` and `lunar_ctx_test_advance_ms()` from `<lunar/ctx_test.h>`. It has no
  run-time interface and must be off in a product kernel.<br>
  <sub>`CONFIG_LUNAR_CORE_CTX_TEST_HOOKS`（只测试用，只由测试夹具 select）提供 `<lunar/ctx_test.h>` 里的 `lunar_ctx_test_seed()` 和 `lunar_ctx_test_advance_ms()`。没有运行时接口，产品内核里必须关。</sub>

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `include/ctx.h` | installed as `<lunar/ctx.h>`: groups, tiers, hints, reads<br><sub>装成 `<lunar/ctx.h>`：分组、分级、提示、读取</sub> |
| `include/ctx_test.h` | installed as `<lunar/ctx_test.h>`: the test hooks<br><sub>装成 `<lunar/ctx_test.h>`：测试注入点</sub> |
| `ctx.c` | the probes, the top_app and visible tables, the display follower, the hints, the reads<br><sub>探针、top_app 表和可见表、显示跟随、提示、读取</sub> |
| `ctx_trace.h` | `lunar:lunar_ctx_change` |
