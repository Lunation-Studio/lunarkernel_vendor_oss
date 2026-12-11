# core/state: state center of the lunar core · lunar core 的状态中心

Six system-wide state items in one place, fed by providers of different priorities, read in any
context (`top_app` not in NMI), and announced to subscribers once stable. Read-only: remove any line of this feature and
the phone behaves the same; only the data goes away.<br>
<sub>六个全系统状态项集中一处，由不同优先级的提供方供值，任何上下文可读（`top_app` 不能在 NMI 里读），稳定后通知订阅者。只读层：删掉本特性任何一行，手机行为不变，只少了数据。</sub>

Built in only, off by default. Requires `core/stats`.<br>
<sub>只内建，默认关。依赖 `core/stats`。</sub>

## Items · 状态项

| Item<br><sub>项</sub> | Values<br><sub>取值</sub> | Source in this feature<br><sub>本特性里的来源</sub> | Debounce<br><sub>去抖</sub> |
| --- | --- | --- | --- |
| `display` | `unknown`, `off`, `doze`, `on`<br><sub>`unknown`、`off`、`doze`、`on`</sub> | none (a provider such as a panel driver reports it)<br><sub>无（由面板驱动等提供方报）</sub> | `settle_ms`, default 500<br><sub>`settle_ms`，默认 500</sub> |
| `charging` | `<kind> <charging>`, kind `unknown`, `none`, `wired`, `wireless`<br><sub>`<kind> <charging>`，kind 为 `unknown`、`none`、`wired`、`wireless`</sub> | the `power_supply` notifier (`power_supply`)<br><sub>`power_supply` 通知链（`power_supply`）</sub> | none<br><sub>无</sub> |
| `thermal` | `unknown` or a level<br><sub>`unknown` 或档位</sub> | none<br><sub>无</sub> | none<br><sub>无</sub> |
| `top_app` | `unknown`, `none`, `<tgid> <uid> <since_ms>`<br><sub>`unknown`、`none`、`<tgid> <uid> <since_ms>`</sub> | `core/ctx` (`cgroup`)<br><sub>`core/ctx`（`cgroup`）</sub> | none<br><sub>无</sub> |
| `category` | `unknown`, `game`, `video`, `camera`, `navigation`, `other` (known to be none of the others)<br><sub>`unknown`、`game`、`video`、`camera`、`navigation`、`other`（已知不是前面几种）</sub> | none<br><sub>无</sub> | none<br><sub>无</sub> |
| `power_mode` | The power mode the user chooses for the focused app. The kernel accepts `unknown`, `powersave`, `balance` and `performance`.<br><sub>用户给焦点应用选的电源档位。内核接受 `unknown`、`powersave`、`balance` 和 `performance`。</sub> | none (the daemon reports it through `core/userd`)<br><sub>无（daemon 经 `core/userd` 报）</sub> | none<br><sub>无</sub> |

An item without any source stays `unknown`.<br>
<sub>没有任何来源的项保持 `unknown`。</sub>

## Interface · 接口

| Path<br><sub>路径</sub> | Mode<br><sub>权限</sub> | Content<br><sub>内容</sub> |
| --- | --- | --- |
| `/sys/kernel/lunar/core/state/<item>/value`<br><sub>`/sys/kernel/lunar/core/state/<项>/value`</sub> | 0400 | the stable value, as above<br><sub>稳定值，格式见上</sub> |
| `/sys/kernel/lunar/core/state/<item>/source`<br><sub>`/sys/kernel/lunar/core/state/<项>/source`</sub> | 0400 | the provider the value comes from, or `none`<br><sub>值来自哪个提供方，没有则 `none`</sub> |
| `/sys/kernel/lunar/core/state/<item>/transitions`<br><sub>`/sys/kernel/lunar/core/state/<项>/transitions`</sub> | 0400 | stable changes since boot<br><sub>开机以来稳定值变化次数</sub> |
| `/sys/kernel/lunar/core/state/<item>/providers`<br><sub>`/sys/kernel/lunar/core/state/<项>/providers`</sub> | 0400 | one line per provider in order of registration: `<name> <priority> <value> <masked>`, `value` the last raw report in decimal (0 when none or unknown), `masked` 1 when `provider_mask` leaves it out<br><sub>按登记顺序每个提供方一行：`<name> <priority> <value> <masked>`，`value` 是最近一次报的原始值（十进制，没报过或 unknown 为 0），`masked` 为 1 表示被 `provider_mask` 屏蔽</sub> |
| `/sys/kernel/lunar/core/state/stats` | 0400 | counters, see below<br><sub>计数，见下</sub> |
| `/proc/sys/lunar/core/state/display/settle_ms` | 0644 | 0 to 10000 (EINVAL otherwise), default 500<br><sub>0～10000（超出 EINVAL），默认 500</sub> |
| `/proc/sys/lunar/core/state/<item>/provider_mask`<br><sub>`/proc/sys/lunar/core/state/<项>/provider_mask`</sub> | 0644 | the provider classes that take part, 0 to 15 (EINVAL otherwise), default 15; see below<br><sub>参与的提供方档，0～15（超出 EINVAL），默认 15，见下</sub> |

The tracepoint `lunar:lunar_state_change` (`topic stable value prev source`) fires when the raw
value changes (`stable=0`) and when the stable value changes, right before the subscribers run
(`stable=1`). Values use the encoding of `<lunar/state.h>`.<br>
<sub>tracepoint `lunar:lunar_state_change`（`topic stable value prev source`）在原始值变化时（`stable=0`）和稳定值变化、通知订阅者之前（`stable=1`）各发一次。值用 `<lunar/state.h>` 的编码。</sub>

Counters, in this order: `reports`, `raw_changes`, `stable_changes`, `notify_runs`,
`settle_rearms`, `provider_adds`, `provider_removes`, `supply_events`, `supply_queries`,
`supply_errors`, `supply_ns`, `supply_timed`, `notify_ns`, `notify_timed`, `supply_gone`,
`settle_runs`, `mask_changes`. `supply_events` counts notifications (also of uncached supply types),
`supply_queries` property reads, `supply_errors` a full cache or a failed read, `supply_gone`
cached supplies found unregistered, `settle_rearms` restarts of the display debounce window,
`settle_runs` runs of the work items, `mask_changes` writes of a `provider_mask` that changed it.<br>
<sub>计数按此顺序：`reports`、`raw_changes`、`stable_changes`、`notify_runs`、`settle_rearms`、`provider_adds`、`provider_removes`、`supply_events`、`supply_queries`、`supply_errors`、`supply_ns`、`supply_timed`、`notify_ns`、`notify_timed`、`supply_gone`、`settle_runs`、`mask_changes`。`supply_events` 是收到的通知数（含不缓存的类型），`supply_queries` 是读属性次数，`supply_errors` 是缓存满或读失败，`supply_gone` 是发现已注销的缓存 supply，`settle_rearms` 是 display 去抖窗口被重排的次数，`settle_runs` 是 work 实际执行次数，`mask_changes` 是改变了 `provider_mask` 的写入次数。</sub>

## Providers and subscribers · 提供方与订阅者

- Up to four providers per item, priorities `GENERIC` 0, `SOC` 10, `OEM` 20, `TEST` 30. The
  `GENERIC` class (0-9) holds the sources that are not vendor-specific: generic kernel sources
  at 0, the user-space state daemon (`LUNAR_STATE_PRIO_USERSPACE`, `core/userd`) at 5. The raw
  value is the value of the highest-priority provider that has reported a known value; on a tie
  the earlier one. Removing a provider recomputes the value, so it falls back to the next one.<br>
  <sub>每项最多 4 个提供方，优先级 `GENERIC` 0、`SOC` 10、`OEM` 20、`TEST` 30。`GENERIC` 档（0～9）是与厂商无关的来源：内核通用来源 0，用户态状态 daemon（`LUNAR_STATE_PRIO_USERSPACE`，`core/userd`）5。原始值 = 报过已知值的提供方里优先级最高者的值，同优先级先登记者优先。注销提供方时重算，所以会回退到下一个。</sub>
- `provider_mask` chooses which providers take part, by class: bit 0 `GENERIC` (priority 0-9),
  bit 1 `SOC` (10-19), bit 2 `OEM` (20-29), bit 3 `TEST` (30 and above). The class only decides
  masking; among the providers it lets through, the priority still chooses. A masked provider's
  reports are kept (they show in `providers`) but not chosen; with mask 0 the item is `unknown`
  and `source` is `none`. A write recomputes the value at once and, when it changed, queues the
  work as a report does, so display keeps its `settle_ms`. Use it to compare two sources
  without reflashing, for example `11` falls back from an OEM source to a SoC one.<br>
  <sub>`provider_mask` 按档选哪些提供方参与：bit 0 `GENERIC`（优先级 0～9）、bit 1 `SOC`（10～19）、bit 2 `OEM`（20～29）、bit 3 `TEST`（30 及以上）。档只决定屏蔽；放行的提供方之间仍按优先级选。被屏蔽的提供方报的值照样记下（`providers` 里看得到），只是不参选；mask 为 0 时该项为 `unknown`、`source` 为 `none`。写入后立即重算，值变了就像报值一样排 work，所以 display 仍按 `settle_ms` 去抖。用来不刷机对比两个来源，例如写 `11` 从 OEM 来源回退到 SoC 来源。</sub>
- Provider names are `[a-z0-9_]{1,15}` and copied at registration, so a module provider may be
  unloaded right after it is removed.<br>
  <sub>提供方名字是 `[a-z0-9_]{1,15}`，登记时拷贝，所以模块提供方注销后可以立刻卸载。</sub>
- `lunar_state_report()` works in any context except NMI, and not with a runqueue lock or a
  task's `pi_lock` held (scheduler hooks): a change of the raw value queues the item's work
  (after `settle_ms` for display, at once otherwise), which may wake a worker. The work makes it the stable value and runs
  the SRCU notifier chain of the item. Subscribers run in process context, may sleep, never run
  under a provider's locks, and see only the latest value of back-to-back changes.<br>
  <sub>`lunar_state_report()` 除 NMI 外任何上下文可调，但不能在持 runqueue 锁或任务 `pi_lock` 时调（调度器钩子）：原始值变化时排该项的 work（display 等 `settle_ms`，其他立即），可能唤醒 worker。work 把它变成稳定值并跑该项的 SRCU 通知链。订阅者在进程上下文、可睡，不会在提供方的锁里被调，连续变化只看到最新值。</sub>
- Unsubscribing waits for running callbacks, so a callback must not unsubscribe a block of its
  own topic.<br>
  <sub>退订会等正在跑的回调结束，所以回调里不能退订本项的通知块。</sub>
- Reads: `lunar_state_get()`, `lunar_state_get_raw()` and `lunar_state_since_ms()` work in any
  context; `lunar_state_top_app()` in any context but NMI, because it retries a sequence count
  that the work writes with interrupts off.<br>
  <sub>读取：`lunar_state_get()`、`lunar_state_get_raw()`、`lunar_state_since_ms()` 任何上下文可用；`lunar_state_top_app()` 除 NMI 外任何上下文可用，因为它要重试 work 在关中断下写的序列计数。</sub>
- `lunar_state_provider_add()` returns `-EINVAL` for a bad name and `-ENOSPC` when the item has
  four providers already.<br>
  <sub>`lunar_state_provider_add()` 名字不合法返回 `-EINVAL`，该项已有 4 个提供方时返回 `-ENOSPC`。</sub>
- `top_app` is not debounced. When the user switches apps, "A leaves" and "B enters" come in
  either order, so subscribers may briefly see `none` or the previous app. Users that need a
  stable value debounce it themselves. Its `since_ms` is the time of the last stable change, so
  when the top app falls back to an earlier one, it is the time of the fallback.<br>
  <sub>`top_app` 不去抖。切应用时「A 出」「B 进」先后不定，订阅者可能短暂看到 `none` 或上一个应用；要稳定值的使用方自己去抖。它的 `since_ms` 是最近一次稳定变化的时刻，所以表头回退到较早进入者时，记的是回退时刻。</sub>

## Charging · 充电

- Supplies are cached by name, at most 8: wired (`Mains`, the `USB` types, `BrickID`), wireless
  and battery. Other types are only counted.<br>
  <sub>supply 按名字缓存，最多 8 个：有线（`Mains`、各 `USB` 类型、`BrickID`）、无线、电池。其他类型只计数。</sub>
- Each event queries one property of the notifying supply only: `online` of an external supply;
  `status` of a battery, and only while an external supply is online. Plugging in queries each
  cached battery once; unplugging marks them not charging without a query. Unplugged, battery
  events cost nothing but a counter.<br>
  <sub>每次事件只查发通知的那个 supply 的一个属性：外部电源查 `online`；电池查 `status`，且只在有外部电源在线时查。插电时对缓存里每个电池补查一次；拔电时直接把电池标为未充电，不查。不插电时电池事件只计数。</sub>
- `power_supply_unregister()` sends no event, so each event also looks up the other online
  external supplies by name and drops the ones that are gone. Between the removal of an online
  supply and the next event of any supply, charging keeps the old value. A new supply that finds
  the cache full first drops every cached supply that is gone, offline ones and batteries
  included, so supplies that register under a new name each time do not fill it.<br>
  <sub>`power_supply_unregister()` 不发事件，所以每次事件还会按名字复核其他在线的外部电源，删掉已注销的。在线 supply 注销之后、下一次任何 supply 事件之前，charging 仍报旧值。新 supply 遇到缓存已满时，先删掉缓存里所有已注销的 supply（含离线的和电池），所以每次换新名字注册的 supply 不会把缓存占满。</sub>
- The kind is `wireless` when a wireless supply is online, otherwise `wired` when a wired one is,
  otherwise `none`; `unknown` while no supply is cached. The charging bit is set when the kind is
  not `none` and a battery reports `Charging`.<br>
  <sub>有无线在线时 kind 为 `wireless`，否则有有线在线时为 `wired`，否则 `none`；缓存为空时 `unknown`。kind 不是 `none` 且有电池报 `Charging` 时置充电位。</sub>

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `include/state.h` | installed as `<lunar/state.h>`: topics, encodings, reads, subscriptions, providers<br><sub>装成 `<lunar/state.h>`：状态项、编码、读取、订阅、提供方</sub> |
| `state.c` | items, providers, debounce, notification, sysfs, sysctl<br><sub>状态项、提供方、去抖、通知、sysfs、sysctl</sub> |
| `state_supply.c` | the `power_supply` source of charging<br><sub>charging 的 `power_supply` 来源</sub> |
| `state_internal.h` | the counters shared by the two objects<br><sub>两个对象共用的计数</sub> |
| `state_trace.h` | `lunar:lunar_state_change` |
