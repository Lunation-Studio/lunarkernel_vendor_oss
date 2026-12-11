# platform/panel_state: display state from the Qualcomm panel notifier · 从高通面板通知取屏幕状态

Reports whether the display is on, in doze or off to `core/state` as the display provider
`qcom_panel` (priority `LUNAR_STATE_PRIO_SOC`). The data comes from the stock Qualcomm
`panel_event_notifier` module, which the display driver calls for every panel event. Read-only:
remove any line of this feature and the phone behaves the same; only the display data goes away.<br>
<sub>把屏幕亮、AOD（doze）、灭作为 display 提供方 `qcom_panel`（优先级 `LUNAR_STATE_PRIO_SOC`）报给 `core/state`。数据来自原厂高通 `panel_event_notifier` 模块，display 驱动每次面板事件都调它。只读：删掉本特性任何一行，手机行为不变，只少了 display 数据。</sub>

Built in only, off by default. Requires `core/state`, `core/stats` and `rust/lunar`, and the
kernel options `DRM_PANEL` and `OF`, with `MODULE_FORCE_UNLOAD` off.<br>
<sub>只能内建，默认关。依赖 `core/state`、`core/stats`、`rust/lunar`，内核选项 `DRM_PANEL`、`OF`，且 `MODULE_FORCE_UNLOAD` 关。</sub>

## How it works · 怎么做的

- The stock module exports `panel_event_notifier_register` and `_unregister` with
  `EXPORT_SYMBOL`, so built-in code binds them through two listed legacy late slots of
  `<lunar/late_symbol.h>` (`[abi] legacy_symbol_get` of this feature; see "Legacy exports for
  built-in code" in `rust/lunar/README.md`). The slots pin the module, which the stock firmware
  never unloads anyway.<br>
  <sub>原厂模块用 `EXPORT_SYMBOL` 导出 `panel_event_notifier_register` 和 `_unregister`，所以内建代码经 `<lunar/late_symbol.h>` 的两个旧式晚绑定槽绑定它们（本特性的 `[abi] legacy_symbol_get`；见 `rust/lunar/README.md` 的「内建代码用的旧式导出」）。槽会钉住这个模块，原厂固件本来也从不卸载它。</sub>
- Panels are the device tree nodes with `qcom,mdss-dsi-panel-name` for which a `drm_panel` is
  registered (`of_drm_find_panel`), at most four, named by the node's name (with `@unit`).<br>
  <sub>面板是设备树里带 `qcom,mdss-dsi-panel-name`、且已登记了 `drm_panel`（`of_drm_find_panel`）的节点，最多四个，按节点名（含 `@unit`）称呼。</sub>
- The lookup runs only on events, never on a timer: once at `late_initcall`, when the module
  `panel_event_notifier` goes live (that watcher is removed once both functions are bound), and
  each time a platform device with `compatible = "qcom,dsi-display"` binds its driver, which is
  where the stock display driver adds its panels, or unbinds it (`display_bound` counts the
  binds). Each lookup checks the registered slots again:
  a panel whose object changed (a deferred probe adds a new one) is unregistered and registered
  again, a panel that is gone is unregistered and its slot goes back to `unknown`.<br>
  <sub>查找只由事件触发，没有定时器：`late_initcall` 时一次；模块 `panel_event_notifier` LIVE 时（两个函数都绑上后这个监听就注销）；每次 `compatible = "qcom,dsi-display"` 的 platform 设备绑定驱动时（原厂 display 驱动就在这里登记面板）或解绑驱动时（`display_bound` 只计绑定）。每次查找都复查已注册的槽：面板对象变了（probe 推迟会换新对象）就注销再注册，面板没了就注销、本槽回到 `unknown`。</sub>
- Two slots: the primary panel (tag `PRIMARY`) and the secondary panel (tag `SECONDARY`, off by
  default). The primary slot takes the panel named by `primary_panel`. Without a name it takes
  the only registered panel besides the secondary one, but only once every available
  `qcom,dsi-display` device has bound its driver: each one adds its own panels when it binds, so
  until then the only panel so far may be the secondary one, and the lookup waits (counted in
  `provider_waits`). With more than one panel it registers nothing and says so once
  (`found N panels, set lunar_panel_state.primary_panel`). The automatic choice is for devices
  with one panel; a device with two panels sets `primary_panel` and the secondary parameters.<br>
  <sub>两个槽：主屏（tag `PRIMARY`）和副屏（tag `SECONDARY`，默认关）。主屏用 `primary_panel` 指定的面板。没给名字时，用除副屏那块以外唯一一块已登记的面板，但要等所有可用的 `qcom,dsi-display` 设备都绑定了驱动才选：每个设备在自己绑定时登记自己的面板，在那之前唯一的一块可能是副屏，所以这次查找先等着（计入 `provider_waits`）。多于一块时不注册，并打一次日志（`found N panels, set lunar_panel_state.primary_panel`）。自动选择只适合单屏机；双屏机要设 `primary_panel` 和副屏的两个参数。</sub>
- A refused registration (the client is taken, `-EEXIST`, or any other error) is logged once and
  not retried: the stock module never gives a taken client up.<br>
  <sub>注册被拒（client 被占 `-EEXIST`，或其他错误）只打一次日志、不重试：原厂模块从不让出已占的 client。</sub>
- Events: only the call after the commit (`early_trigger` false) counts; type 1 is off, 2 on,
  3 doze (low power); frame rate changes (4) and vendor extensions are ignored, and so is a call
  for a panel object the slot no longer has. The display value is the highest of the slots (on
  over doze over off over unknown); a report goes to `core/state` only when it changes, and
  `core/state` debounces it (`settle_ms`).<br>
  <sub>事件：只认提交之后那次（`early_trigger` 为假）；type 1 灭、2 亮、3 doze（低功耗）；帧率变化（4）和 vendor extensions 忽略，带着本槽已不再持有的面板对象的调用也忽略。display 值取各槽最大（亮 > doze > 灭 > unknown）；值变了才报给 `core/state`，由 `core/state` 去抖（`settle_ms`）。</sub>
- Until the first event after boot the display is `unknown`: the stock module has no query.<br>
  <sub>开机后第一次事件之前 display 是 `unknown`：原厂模块没有查询接口。</sub>

## Boot parameters · 启动参数

The built-in object is `lunar_panel_state`; none of the parameters has a file under
`/sys/module/`. The values in effect are in the init line of the kernel log.<br>
<sub>内建对象名 `lunar_panel_state`；参数都不在 `/sys/module/` 下出文件。生效值见内核日志里初始化那一行。</sub>

| Parameter<br><sub>参数</sub> | Type<br><sub>类型</sub> | Default<br><sub>默认</sub> | Meaning<br><sub>含义</sub> |
| --- | --- | --- | --- |
| `lunar_panel_state.primary_client` | uint | 7 | client slot of the primary panel, 0 to 8; another value turns it off<br><sub>主屏的 client 槽，0～8；别的值让主屏关</sub> |
| `lunar_panel_state.primary_panel` | charp | empty<br><sub>空</sub> | DT node name of the primary panel; empty: the only registered one<br><sub>主屏的 DT 节点名；空 = 唯一一块已登记的面板</sub> |
| `lunar_panel_state.secondary_client` | int | -1 | client slot of the secondary panel; -1: off; the primary's client turns it off<br><sub>副屏的 client 槽；-1 = 关；和主屏同号也关</sub> |
| `lunar_panel_state.secondary_panel` | charp | empty<br><sub>空</sub> | DT node name of the secondary panel, required when it is on<br><sub>副屏的 DT 节点名，副屏开时必须给</sub> |

The client numbers are assigned per stock build; a board configuration sets them per device and
firmware.<br>
<sub>client 号每个原厂构建各自分配；由板级配置按机型和固件版本设。</sub>

## Interface · 接口

| Path<br><sub>路径</sub> | Mode<br><sub>权限</sub> | Content<br><sub>内容</sub> |
| --- | --- | --- |
| `/sys/kernel/lunar/display/panel_state/stats` | 0400 | counters, one `name value` line each<br><sub>计数，每行 `name value`</sub> |
| `/sys/kernel/lunar/core/state/display/source` | 0400 | `qcom_panel` while this feature's value is the display value<br><sub>本特性的值就是 display 值时为 `qcom_panel`</sub> |

Counters, in this order: `scans` (lookups with both functions bound), `provider_waits` (lookups
before that, and lookups in which the primary slot without a name waited for a display device to
bind), `provider_live`, `display_bound`, `panel_absent` (nodes without a registered
panel, per lookup), `panel_ambiguous`, `register_ok` (registrations of a slot that had none: the
first one, or the first after its panel was lost), `register_busy`, `register_errors`,
`reregisters` (registrations again after the panel object was replaced, not counted in
`register_ok`), `panel_lost`, `events` (all callback calls), `early_ignored`, `type_ignored`,
`stale_ignored`, `reports`, `event_ns`, `event_timed` (the callback, while
`/proc/sys/lunar/core/stats/overhead` is 1).<br>
<sub>计数，按此顺序：`scans`（两个函数都绑上后的查找）、`provider_waits`（在那之前的查找，以及没给名字的主屏在等 display 设备绑定的查找）、`provider_live`、`display_bound`、`panel_absent`（每次查找里没有已登记面板的节点数）、`panel_ambiguous`、`register_ok`（槽在没有注册时的注册：首次注册，或面板丢失之后的第一次）、`register_busy`、`register_errors`、`reregisters`（面板对象换了之后的重新注册，不计入 `register_ok`）、`panel_lost`、`events`（回调的全部调用）、`early_ignored`、`type_ignored`、`stale_ignored`、`reports`、`event_ns`、`event_timed`（整个回调，只在 `/proc/sys/lunar/core/stats/overhead` 为 1 时累加）。</sub>

## Context and locking · 上下文与锁

The callback runs in the display driver's commit path, possibly with DRM locks held: it only
compares two pointers, adds a per-CPU counter and, for an on, doze or off event, takes a spinlock
under which it compares the panel again and, when the value changes, calls
`lunar_state_report()`, so reports keep the order of the values. A lookup clears a lost panel and
its value under the same spinlock, so a late call cannot leave a value behind. Lookups,
registrations and unregistrations run in one work item under a mutex. Panel pointers are never
dereferenced.<br>
<sub>回调跑在 display 驱动的提交路径里，可能持有 DRM 锁：它只比较两个指针、加一个每 CPU 计数；遇到亮、doze、灭事件时拿一把自旋锁，在锁内再比一次面板，值变了就调 `lunar_state_report()`，所以上报顺序就是值的顺序。查找在同一把锁里清掉丢失的面板和它的值，迟到的调用不会留下一个值。查找、注册、注销都在一个 work 里、持一个 mutex 做。面板指针从不解引用。</sub>

## Known limits · 已知边界

- While `panel_event_notifier` never loads, the module watcher stays registered and compares one
  module name at every module load, and the late slots repeat a silent lookup; there is no log.<br>
  <sub>`panel_event_notifier` 一直不加载时，模块监听一直挂着，每次有模块加载比较一次模块名，晚绑定槽也静默地再查一次；没有日志。</sub>
- The platform bus watcher stays registered and compares one `compatible` at every platform
  driver bind and unbind.<br>
  <sub>platform 总线监听常驻，每次有 platform 驱动绑定或解绑比较一次 `compatible`。</sub>
- A device whose display driver is not `qcom,dsi-display`, or that registers panels elsewhere,
  stays `unknown` (the counters `provider_live` and `display_bound` show it).<br>
  <sub>display 驱动不是 `qcom,dsi-display`、或在别处登记面板的机型，停在 `unknown`（`provider_live`、`display_bound` 计数能看出来）。</sub>
- Another header declares the same stock types; the two must not be included in one compilation
  unit.<br>
  <sub>另有一份声明同一组原厂类型的头文件，不能和本头进同一个编译单元。</sub>

## Files · 文件

| File<br><sub>文件</sub> | Purpose<br><sub>用途</sub> |
| --- | --- |
| `panel_state.c` | slots, lookup, events, stats, boot parameters<br><sub>槽、查找、事件、计数、启动参数</sub> |
| `include/panel_state.h` | the stock module's interface, installed as `<lunar/panel_state.h>`<br><sub>原厂模块的接口，安装为 `<lunar/panel_state.h>`</sub> |
| `include/panel_state_test.h` | the test hook, installed as `<lunar/panel_state_test.h>`<br><sub>测试钩子，安装为 `<lunar/panel_state_test.h>`</sub> |
| `manifest.toml`, `config.toml`, `build.toml`<br><sub>`manifest.toml`、`config.toml`、`build.toml`</sub> | the feature definition; `LUNAR_PLATFORM_PANEL_STATE_TEST_HOOKS` is for test fixtures only<br><sub>特性定义；`LUNAR_PLATFORM_PANEL_STATE_TEST_HOOKS` 只给测试夹具用</sub> |
