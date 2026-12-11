# core/userd: user-space node of the lunar core · lunar core 的用户态节点

The LunarKernel daemon communicates with the kernel through `/dev/lunar`. The STATE commands
let one root daemon report the foreground `category`, the `thermal` level and the user's
`power_mode` for the focused app to `core/state`. The daemon can also report visible processes
and system apps. See the [command definitions](uapi/lunar.h). On Xiaomi devices, `mi_game` and
`mi_cam` report the category at OEM priority. The daemon reports as `userd` at priority 5
(`LUNAR_STATE_PRIO_USERSPACE`, generic class). A SoC or OEM provider wins when it reports a
known value. Otherwise the daemon's value applies. Bit 0 of an item's `provider_mask` masks
the daemon for that item.<br>
<sub>LunarKernel daemon 通过 `/dev/lunar` 与内核通信。STATE 命令允许一个 root daemon 向 `core/state` 上报前台用途 `category`、温控档 `thermal` 和用户给焦点应用选的电源档位 `power_mode`。daemon 也可上报可见进程和系统应用。见 [命令定义](uapi/lunar.h)。小米设备上，`mi_game` 和 `mi_cam` 以 OEM 优先级上报 `category`。daemon 以 `userd` 的名字上报，优先级为 5（`LUNAR_STATE_PRIO_USERSPACE`，GENERIC 档）。SoC 或 OEM 提供方报出已知值时优先，否则采用 daemon 的值。该项 `provider_mask` 的 bit 0 可屏蔽 daemon 对该项的上报。</sub>

The daemon also hands in what only the framework knows: the visible tasks of every logical
display, with their window mode and focus, and which apps are system apps. The node keeps both
as whole tables, but no other feature reads them yet: with `core/ctx` selected, every
visible-task table is compared, when it comes in, with the visible processes that `core/ctx`
derives from the cpusets and with the top app, and the agreement is counted in the stats file.
That data decides later whether, and how, features read the daemon's tables.<br>
<sub>daemon 还交进来只有框架知道的两样：每块逻辑屏上的可见任务（带窗口模式和焦点），以及哪些应用是系统应用。节点把两者都按整表存下，但暂时没有别的特性读：选了 `core/ctx` 时，每张可见任务表进来时都和 `core/ctx` 从 cpuset 推出的可见进程、top app 比一次，结果计进统计文件。以后特性读不读、怎么读 daemon 的表，看这些数据再定。</sub>

Built in only, off by default, written in Rust with the lunar facades only. Requires
`core/state`, `core/stats` and `rust/lunar`; `core/ctx` is optional and only feeds the
comparison.<br>
<sub>只内建，默认关，用 Rust 写，只走 lunar 门面。依赖 `core/state`、`core/stats`、`rust/lunar`；`core/ctx` 可选，只给比对用。</sub>

## Node and open · 节点和打开

| Path<br><sub>路径</sub> | Mode<br><sub>权限</sub> | Content<br><sub>内容</sub> |
| --- | --- | --- |
| `/dev/lunar` | 0600 root:root, misc `lunar`, dynamic minor<br><sub>0600 root:root，misc `lunar`，动态次设备号</sub> | ioctl only, no `read` or `write`<br><sub>只有 ioctl，没有 `read`、`write`</sub> |
| `/sys/kernel/lunar/core/userd/stats` | 0400 | counters, see below<br><sub>计数，见下</sub> |

`open` checks, in this order:<br>
<sub>`open` 依次检查：</sub>

1. `CAP_SYS_ADMIN` in the initial user namespace (root in a container does not pass): otherwise
   `EPERM`, counted in `denied`.<br>
   <sub>初始用户命名空间里的 `CAP_SYS_ADMIN`（容器里的 root 过不了）：没有就 `EPERM`，计入 `denied`。</sub>
2. No other file of the node is open: otherwise `EBUSY`, counted in `busy`.<br>
   <sub>节点没有别的文件开着：否则 `EBUSY`，计入 `busy`。</sub>
3. It registers the `userd` providers of `category`, `thermal` and then `power_mode`. Each item
   holds at most four providers; when one is full, `open` fails with `ENOSPC` (`ENOMEM` when out
   of memory), removes the providers it already registered and leaves the node free for the next
   `open`.<br>
   <sub>依次注册 `category`、`thermal`、`power_mode` 的 `userd` 提供方。每项最多 4 个提供方；有一项满了，`open` 回 `ENOSPC`（内存不够时 `ENOMEM`），放掉已注册的，节点留给下一次 `open`。</sub>
4. It resets the session (no handshake, empty rate window), records the opener's thread group
   in `owner_tgid` and the boot time in ms in `opened_ms`, and counts `opens`.<br>
   <sub>会话复位（没握手、限速窗口清空），`owner_tgid` 记打开者的线程组，`opened_ms` 记开机毫秒数，`opens` 加 1。</sub>

The capability is checked at `open` only. A descriptor that `dup(2)`, `fork(2)` or descriptor
passing gives to another process works there too, as for every character device. So the daemon
opens the node with `O_CLOEXEC` and never hands the descriptor to another process: a descriptor
that another process holds keeps the session and its values alive after the daemon dies, which
defeats the fallback below, and a restarted daemon gets `EBUSY`.<br>
<sub>权限只在 `open` 时查。fd 经 `dup(2)`、`fork(2)` 或传递给别的进程后，在那边照样能用，所有字符设备都是这样。所以 daemon 用 `O_CLOEXEC` 打开节点，绝不把 fd 交给别的进程：别的进程拿着 fd 时，daemon 死了会话和它报的值也还在，下面的回退不会发生，重启的 daemon 拿到 `EBUSY`。</sub>

## Commands · 命令

The header `uapi/lunar.h` defines them, magic `'Y'` (0x59), grouped by number:<br>
<sub>头文件 `uapi/lunar.h` 定义，magic `'Y'`（0x59），按号段分组：</sub>

| Numbers<br><sub>号段</sub> | Group<br><sub>组</sub> | Now<br><sub>现在</sub> |
| --- | --- | --- |
| 0x01-0x0f<br><sub>0x01～0x0f</sub> | the node<br><sub>节点本身</sub> | `LUNAR_HELLO` |
| 0x10-0x1f<br><sub>0x10～0x1f</sub> | STATE: the system state that the daemon reports<br><sub>STATE：daemon 报的系统状态</sub> | `LUNAR_STATE_SET_CATEGORY`, `LUNAR_STATE_SET_THERMAL`, `LUNAR_STATE_SET_VISIBLE`, `LUNAR_STATE_SET_SYSAPP`, `LUNAR_STATE_SET_POWER_MODE`<br><sub>`LUNAR_STATE_SET_CATEGORY`、`LUNAR_STATE_SET_THERMAL`、`LUNAR_STATE_SET_VISIBLE`、`LUNAR_STATE_SET_SYSAPP`、`LUNAR_STATE_SET_POWER_MODE`</sub> |
| 0x20-0x2f<br><sub>0x20～0x2f</sub> | PROFILE: per-app profiles<br><sub>PROFILE：按应用的配置</sub> | reserved, nothing defined<br><sub>保留，没有定义</sub> |

The structures use `__u32` fields only, so 32-bit callers use the same layout through
`compat_ptr_ioctl`. Later structures must keep to `__u32` and `__u64` fields with no implicit
padding and pass pointers as `__u64`.<br>
<sub>结构只用 `__u32` 字段，所以 32 位调用者经 `compat_ptr_ioctl` 用同一布局。以后的结构也只能用 `__u32`、`__u64` 字段、不留隐式填充，指针按 `__u64` 传。</sub>

| Name<br><sub>名字</sub> | Definition<br><sub>定义</sub> | Value<br><sub>值</sub> | Argument<br><sub>参数</sub> |
| --- | --- | --- | --- |
| `LUNAR_HELLO` | `_IOWR('Y', 0x01, struct lunar_hello)` | `0xc0185901` | in: `abi` (1), `flags` (0); out: `kabi` 1, `features` 31 (category, thermal, visible, sysapp, power_mode), `max_displays` 4, `max_entries` 32<br><sub>入：`abi`（1）、`flags`（0）；出：`kabi` 1、`features` 31（category、thermal、visible、sysapp、power_mode）、`max_displays` 4、`max_entries` 32</sub> |
| `LUNAR_STATE_SET_CATEGORY` | `_IOW('Y', 0x10, __u32)` | `0x40045910` | 0 unknown, 1 game, 2 video, 3 camera, 4 navigation, 5 other<br><sub>0 未知、1 game、2 video、3 camera、4 navigation、5 other</sub> |
| `LUNAR_STATE_SET_THERMAL` | `_IOW('Y', 0x11, __u32)` | `0x40045911` | 0 unknown, 1 to 7 for the levels 0 to 6<br><sub>0 未知，1～7 对应档 0～6</sub> |
| `LUNAR_STATE_SET_VISIBLE` | `_IOW('Y', 0x12, struct lunar_state_visible)` | `0x42885912` | 648 bytes: `nr` (0 to 32), `reserved` (0), 32 entries of `display`, `tgid`, `uid`, `mode`, `flags`<br><sub>648 字节：`nr`（0～32）、`reserved`（0）、32 项 `display`、`tgid`、`uid`、`mode`、`flags`</sub> |
| `LUNAR_STATE_SET_SYSAPP` | `_IOW('Y', 0x13, struct lunar_state_sysapp)` | `0x44e85913` | 1256 bytes: `reserved` (0), 313 words of bits, bit i for appId 10000 + i<br><sub>1256 字节：`reserved`（0）、313 个字的位图，第 i 位是 appId 10000 + i</sub> |
| `LUNAR_STATE_SET_POWER_MODE` | `_IOW('Y', 0x14, __u32)` | `0x40045914` | 0 unknown, 1 powersave, 2 balance, 3 performance (reserved for later)<br><sub>0 未知、1 powersave、2 balance、3 performance（留给以后）</sub> |

Every number not in the table, reserved ones included, fails with `ENOTTY`.<br>
<sub>表里没有的号（含保留号）都回 `ENOTTY`。</sub>

A visible-task entry is one task (an activity stack) that is visible on a logical display:<br>
<sub>可见任务表的一项是某块逻辑屏上可见的一个任务（一个 activity 栈）：</sub>

| Field<br><sub>字段</sub> | Values<br><sub>取值</sub> |
| --- | --- |
| `display` | the logical display ID; any value but `0xffffffff` (Android's invalid display)<br><sub>逻辑屏幕号；除 `0xffffffff`（安卓的无效屏幕）外都行</sub> |
| `tgid` | the process of its top activity, in the caller's PID namespace; 0 when only the uid is known<br><sub>栈顶 activity 所在进程，调用者 pid 命名空间里的号；只知道 uid 时填 0</sub> |
| `uid` | the real uid of the process (the app's uid), the kernel uid with no user-namespace mapping; any value but `0xffffffff`<br><sub>该进程的 real uid（即应用的 uid），内核 uid，不经用户命名空间映射；除 `0xffffffff` 外都行</sub> |
| `mode` | 0 unknown, 1 fullscreen, 2 split screen, 3 freeform window, 4 picture-in-picture<br><sub>0 未知、1 全屏、2 分屏、3 小窗、4 画中画</sub> |
| `flags` | bit 0 `FOCUS`: the focused task of its display; bit 1 `FOCUS_GLOBAL`: the focused task of the system, only with bit 0<br><sub>位 0 `FOCUS`：本屏的焦点任务；位 1 `FOCUS_GLOBAL`：全系统的焦点任务，必须同时有位 0</sub> |

A table holds the tasks of all displays at once and replaces the previous one; there are no
partial updates, so a daemon that restarts or misses an event never leaves stale entries. Two
entries may name the same process (one app with tasks on two displays or in both halves of a
split screen). The system-app bitmap covers appIds (`uid % 100000`) 10000 to 19999 and likewise
replaces the previous one; bit `i % 32` of word `i / 32` stands for appId `10000 + i`.<br>
<sub>一张表一次给出所有屏的任务，替换上一张；没有增量更新，daemon 重启或丢一次事件都不会留下过时的项。两项可以指同一个进程（一个应用在两块屏上都有任务，或分屏两半都是它）。系统应用位图管 appId（`uid % 100000`）10000～19999，同样整张替换；第 `i / 32` 个字的第 `i % 32` 位代表 appId `10000 + i`。</sub>

Every command runs in process context under the node's mutex, in this order:<br>
<sub>每条命令在进程上下文、持节点的互斥锁执行，顺序：</sub>

1. Counts `ioctls`.<br>
   <sub>`ioctls` 加 1。</sub>
2. Rate limit: from the 65th command within one second (a jiffies window that the first command
   after the previous window opens), `EAGAIN`, counted in `throttled` only.<br>
   <sub>限速：一秒内（jiffies 窗口，上一个窗口过后的第一条命令开新窗口）第 65 条起回 `EAGAIN`，只计入 `throttled`。</sub>
3. Any other number: `ENOTTY`.<br>
   <sub>别的号：`ENOTTY`。</sub>
4. A STATE command before a successful HELLO on this file: `EPROTO`.<br>
   <sub>本文件 HELLO 成功前的 STATE 命令：`EPROTO`。</sub>
5. Copies the whole argument into the kernel once and reads only that copy: `EFAULT` when the
   copy fails.<br>
   <sub>把整个参数一次复制进内核，之后只读这份副本：复制失败回 `EFAULT`。</sub>
6. HELLO: `flags` other than 0 is `EINVAL`. Otherwise it writes the output fields back (`EFAULT`
   when that fails) and, when `abi` is 1, completes the handshake; another `abi` is
   `EPROTONOSUPPORT` after the output was written, so a daemon can read `kabi`. A HELLO that
   fails from step 3 on leaves the file without a handshake; a throttled one (step 2) changes
   nothing.<br>
   <sub>HELLO：`flags` 不是 0 回 `EINVAL`。否则写回输出字段（失败回 `EFAULT`），`abi` 是 1 就完成握手；别的 `abi` 在写回输出之后回 `EPROTONOSUPPORT`，daemon 能读到 `kabi`。第 3 步起失败的 HELLO 都让本文件回到没握手的状态；被限速（第 2 步）的什么都不改。</sub>
7. `SET_CATEGORY` above 5, `SET_THERMAL` above 7 and `SET_POWER_MODE` above 3 are `EINVAL`.
   Otherwise the value goes to the item through the `userd` provider; 0 reports unknown, which
   gives the item back to the other providers.<br>
   <sub>`SET_CATEGORY` 大于 5、`SET_THERMAL` 大于 7、`SET_POWER_MODE` 大于 3 回 `EINVAL`。否则经 `userd` 提供方报给该项；0 报未知，把该项让回给别的提供方。</sub>
8. `SET_VISIBLE` checks the whole table before it changes anything; the first rule it breaks is
   `EINVAL`, and the stored table stays as it was: `reserved` other than 0, `nr` above 32, and,
   in the first `nr` entries (the others are not read), a `display` or `uid` of `0xffffffff`, a
   `mode` above 4, a `flags` bit other than 0 and 1, `FOCUS_GLOBAL` without `FOCUS`, two `FOCUS`
   entries on one display, two `FOCUS_GLOBAL` entries, or more than four displays.<br>
   <sub>`SET_VISIBLE` 先查整张表，什么都不改；碰到第一条不合的规则回 `EINVAL`，已存的表不变：`reserved` 不是 0、`nr` 大于 32，以及前 `nr` 项里（后面的项不读）`display` 或 `uid` 是 `0xffffffff`、`mode` 大于 4、`flags` 有位 0、1 以外的位、有 `FOCUS_GLOBAL` 没有 `FOCUS`、同一块屏两项 `FOCUS`、两项 `FOCUS_GLOBAL`、超过 4 块屏。</sub>
9. `SET_VISIBLE` then looks up the process of every entry with a `tgid`: the thread with that ID
   in the caller's PID namespace must exist (a zombie that its parent has not reaped yet counts,
   as its ID is not reused before), be the leader of its thread group and have the entry's real
   uid. An entry that fails this is dropped and counted in `visible_dropped`; the others, and the
   entries with only a uid, replace the stored table, which holds a reference to each process
   until the next table or the release. The command succeeds also when it dropped entries.<br>
   <sub>接着为每个带 `tgid` 的项找进程：调用者 pid 命名空间里这个号的线程必须存在（父进程还没回收的僵尸也算，号在回收前不会被复用）、是线程组长、真实 uid 等于该项的 `uid`。不满足的项丢掉，计入 `visible_dropped`；其余的项连同只有 uid 的项替换已存的表，表里对每个进程持一个引用，直到下一张表或文件释放。丢了项命令也算成功。</sub>
10. With `core/ctx` selected, `SET_VISIBLE` then compares the table with the visible processes of
    `core/ctx` and with the top app (see the stats below).<br>
    <sub>选了 `core/ctx` 时，`SET_VISIBLE` 再把这张表和 `core/ctx` 的可见进程、top app 比一次（见下面的统计）。</sub>
11. `SET_SYSAPP` with `reserved` other than 0, or with a bit set from appId 20000 on (bits 16 to
    31 of the last word), is `EINVAL`, and the stored bitmap stays as it was. Otherwise the
    bitmap replaces the stored one.<br>
    <sub>`SET_SYSAPP` 的 `reserved` 不是 0，或 appId 20000 起有位是 1（最后一个字的第 16～31 位），回 `EINVAL`，已存的位图不变。否则替换已存的位图。</sub>

Every failure from step 3 on is counted in `rejected`. None is logged.<br>
<sub>第 3 步起的每次失败都计入 `rejected`，都不打日志。</sub>

## Fallback · 回退

The release of the file, when the last descriptor of it closes (process exit included), removes
the three providers. `core/state` recomputes each item, which falls back to the next provider or to
`unknown`. The visible-task table, with its process references, and the system-app bitmap are
emptied; `owner_tgid`, `opened_ms`, `visible_entries`, `visible_focus_tgid` and `sysapp_count`
return to 0 and the node is free again. There is no heartbeat: a daemon that hangs without
exiting keeps its last values.<br>
<sub>文件释放时（最后一个 fd 关掉，进程退出也算）注销三个提供方。`core/state` 重算每一项，回落到下一个提供方或 `unknown`。可见任务表（连同进程引用）和系统应用位图清空；`owner_tgid`、`opened_ms`、`visible_entries`、`visible_focus_tgid`、`sysapp_count` 归 0，节点又能打开。没有心跳：卡住不退出的 daemon 保留最后报的值。</sub>

## Stats · 统计

`/sys/kernel/lunar/core/userd/stats`, one `name value` per line, in this order:<br>
<sub>`/sys/kernel/lunar/core/userd/stats`，每行「名字 值」，顺序如下：</sub>

| Line<br><sub>行</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `opens`, `busy`, `denied`, `ioctls`, `rejected`, `throttled`<br><sub>`opens`、`busy`、`denied`、`ioctls`、`rejected`、`throttled`</sub> | counts since boot, see above<br><sub>开机以来的计数，见上</sub> |
| `visible_dropped` | visible-task entries dropped because they named no thread group leader with their real uid (a zombie still counts)<br><sub>因为找不到 real uid 对得上的线程组组长而丢掉的可见任务项（还没回收的僵尸照算）</sub> |
| `owner_tgid`, `opened_ms`<br><sub>`owner_tgid`、`opened_ms`</sub> | now: the opener's thread group and its open time; 0 while the node is closed<br><sub>当前值：打开者的线程组和打开时间；节点关着时为 0</sub> |
| `features` | now: the `features` bits of HELLO<br><sub>当前值：HELLO 的 `features` 位</sub> |
| `visible_sets` | visible-task tables taken<br><sub>收下的可见任务表</sub> |
| `visible_entries`, `visible_focus_tgid`<br><sub>`visible_entries`、`visible_focus_tgid`</sub> | now: the entries of the stored table, and the thread group of its `FOCUS_GLOBAL` entry (0 when there is none or it has no process)<br><sub>当前值：已存表的项数，及其 `FOCUS_GLOBAL` 项的线程组（没有或该项没有进程时为 0）</sub> |
| `visible_compares` | tables compared with `core/ctx`<br><sub>和 `core/ctx` 比过的表</sub> |
| `visible_match`, `visible_userd_only`, `visible_cgroup_only`<br><sub>`visible_match`、`visible_userd_only`、`visible_cgroup_only`</sub> | per comparison, the processes in both, only in the daemon's table, only in the visible processes of `core/ctx`<br><sub>每次比对里两边都有、只在 daemon 表里、只在 `core/ctx` 可见进程里的进程数</sub> |
| `visible_focus_same`, `visible_focus_differ`<br><sub>`visible_focus_same`、`visible_focus_differ`</sub> | per comparison with a `FOCUS_GLOBAL` process and a known top app: whether they are the same process<br><sub>有 `FOCUS_GLOBAL` 进程且 top app 已知的比对里，两者是不是同一个进程</sub> |
| `sysapp_sets` | system-app bitmaps taken<br><sub>收下的系统应用位图</sub> |
| `sysapp_count` | now: the bits set in the stored bitmap<br><sub>当前值：已存位图里置位的个数</sub> |

Thread groups are the IDs in the initial PID namespace. `opened_ms` is the boot time
(`CLOCK_BOOTTIME`) in ms truncated to 32 bits, the clock and unit of the `since_ms` values of
`core/state`, so it wraps after about 49.7 days.<br>
<sub>线程组都是初始 pid 命名空间里的号。`opened_ms` 是开机时间（`CLOCK_BOOTTIME`）的毫秒数截成 32 位，和 `core/state` 的 `since_ms` 同一时钟同一单位，约 49.7 天回绕一次。</sub>

The comparison runs once per table, when it comes in; it compares processes, so entries with only
a uid take no part. The cpusets move a little before or after the framework calls the daemon, so
some disagreement is normal around app switches. `core/ctx` keeps at most eight visible
processes, so with more than eight `visible_userd_only` counts the ones it evicted. The top app
of `core/state` is the process that entered top-app last, not the framework's focus. Without
`core/ctx` the comparison lines stay 0.<br>
<sub>每张表进来时比一次；比的是进程，只有 uid 的项不参与。cpuset 迁移和框架回调 daemon 有先后，切应用前后有些分歧是正常的。`core/ctx` 最多记 8 个可见进程，超过 8 个时 `visible_userd_only` 会算上被它挤掉的。`core/state` 的 top app 是最后进入 top-app 的进程，不是框架的焦点。没选 `core/ctx` 时比对各行恒为 0。</sub>

## Security boundary · 安全边界

- Who can open: a process with `CAP_SYS_ADMIN` in the initial user namespace, through a node
  that is 0600 root:root, one file at a time. The node keeps the default SELinux type of `/dev`
  (`device`), which ordinary domains cannot open.<br>
  <sub>谁能打开：初始用户命名空间里有 `CAP_SYS_ADMIN` 的进程，经 0600 root:root 的节点，同一时间一个文件。节点保持 `/dev` 默认的 SELinux 类型（`device`），普通域打不开。</sub>
- What the kernel guarantees: every input is a fixed-size structure, copied into the kernel once (the
  two tables into a buffer of the session) and checked before use; no allocation, no logging and no pointer reads from the
  input; at most 64 commands per second. A root process can still report wrong values: those
  only change what the users of `core/state` read, which treat `userd` as one more provider, and
  the comparison counters.<br>
  <sub>内核保证：输入全是定长结构，只复制进内核一次（两张表复制进会话的缓冲区）、检查后才用；不分配内存、不打日志、不读输入里的指针；每秒最多 64 条命令。root 进程仍能谎报：只影响 `core/state` 的使用方读到的值（它们把 `userd` 当成又一个提供方）和比对计数。</sub>
- A visible-task table holds a reference to at most 32 processes. That keeps their task
  structures, and what a task structure holds after its exit (the credentials, the cgroup set,
  the signal structure), allocated until the next table or the release, but not their IDs. A
  caller names processes in its own PID namespace, so it cannot name one it does not see; GKI
  kernels have a single PID namespace.<br>
  <sub>一张可见任务表最多对 32 个进程持引用，让它们的 task 结构，以及 task 结构在进程退出后还挂着的东西（凭据、cgroup 集合、信号结构），留到下一张表或文件释放，但号不留。调用者在自己的 pid 命名空间里点名进程，点不到看不见的进程；GKI 内核只有一个 pid 命名空间。</sub>
- The uid check is the only check against a reused ID: when a process ID is freed and taken
  again by a process with the same real uid between the daemon reading it and the command, the
  entry names the new process. A check per entry (a start time or a pidfd) needs a new layout,
  which gets a new command number and feature bit.<br>
  <sub>号被复用只靠 uid 检查挡：daemon 读到号之后、命令进来之前，这个号被释放又被同一 real uid 的进程拿去，表项就指向新进程。逐项检查（启动时间或 pidfd）要换新布局，新布局用新命令号和新特性位。</sub>
- The node's mutex stays held across the copies from and to user space. Any process that holds
  a descriptor of the file, the opener or one it handed the descriptor to, can stall a copy (for
  example on a userfaultfd- or FUSE-backed buffer) and with it the other holders' commands; that
  needs root, so it stays inside the root trust boundary.<br>
  <sub>节点的互斥锁在和用户态之间复制时一直持有。拿着该文件 fd 的任何进程（打开者，或它把 fd 交出去的进程）都能卡住一次复制（例如用 userfaultfd 或 FUSE 支撑的缓冲区），连带卡住其他持有者的命令；这要 root，所以仍在 root 的信任边界内。</sub>
- What this feature does not do: no heartbeat, no SELinux policy, no interface through which
  other features read the visible-task table or the system-app bitmap, no comparison of the
  system-app bitmap, no file that shows the tables, no profile commands, and no user-space
  daemon.<br>
  <sub>本特性不做：心跳、SELinux 策略、给别的特性读可见任务表或系统应用位图的接口、系统应用位图的比对、展示两张表的文件、配置命令，也不含用户态 daemon。</sub>

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `main.rs` | the node, the commands, the providers, the two tables, the comparison and the stats file<br><sub>节点、命令、提供方、两张表、比对和统计文件</sub> |
| `uapi/lunar.h` | the user-space header; the kernel does not include it and checks the same values at compile time<br><sub>用户态头文件；内核不 include，编译时核对同样的数值</sub> |

The QEMU client is in `tests/core/userd`.<br>
<sub>QEMU 客户端在 `tests/core/userd`。</sub>
