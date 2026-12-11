# oems/xiaomi/power/mi_thermal_interface: Xiaomi thermal interface (Rust) · 小米温控接口（Rust）

All 37 `thermal_message` and two `power_save` attributes keep stock modes,
formats, defaults, C-string semantics, CPU index selection, XPU substring
matching, panel event numbers and USB notification behavior. Duplicate policy
requests, cache-before-QoS-update, reused get_max_state output, upper below
lower and the stock panel retry rules remain intentional compatibility quirks;
changing them alters observable behavior.<br>
<sub>37 个 `thermal_message` 属性和两个 `power_save` 属性均保留原厂的权限、格式、默认值、C 字符串语义、CPU 索引选择、XPU 子串匹配、面板事件编号和 USB 通知行为。重复的策略请求、先更新缓存再更新 QoS、复用 `get_max_state` 的输出、上限低于下限以及原厂的面板重试规则，都是为兼容有意保留的细节，改动它们会改变可观察的行为。</sub>

Panel and MCA symbols are resolved at the stock call sites: built in with the
listed legacy lookup of rust/lunar, as a module (QEMU) with symbol_get. Both MCA
functions return void: absent providers cannot report a stock error, so mailbox
state is saved and the call is skipped with a once-only log. Missing panel
providers produce ENODEV and take the stock registration failure path. A live
panel registration holds both provider symbols through unregister; MCA
references cover each synchronous call. Stock panel unregister does not quiesce
callbacks already copied by trigger, so a non-error panel registration
(including NULL) permanently pins this module too; absent-provider and ERR_PTR
failure paths still unload. Builtin production code has permanent lifetime. The
provider kCFI hashes are listed in vendor_api.h. These four stock exports are
not GPL-only, which symbol_get requires, so the built-in form lists their exact
names with their stock modules for lunar_symbol_get_legacy() (build_abi.h; a
provider of another module, a proprietary one or one not yet live is refused);
module references, the provider prototypes and kCFI stay enforced. The QEMU
fixture exports its stand-ins GPL-only for the module form.<br>
<sub>面板和 MCA 符号在原厂的调用点解析：内建时用 rust/lunar 列出的旧式查找，模块形式（QEMU）用 symbol_get。两个 MCA 函数都返回 void：提供方不在时无法报告原厂错误，所以保存邮箱状态、跳过调用并只记一次日志。缺面板提供方时返回 ENODEV，走原厂的注册失败路径。存活的面板注册一直持有两个提供方符号直到注销；MCA 引用覆盖每次同步调用。原厂的面板注销不会让 trigger 已经拷贝的回调停下，所以一次非错误的面板注册（包括 NULL）也会把本模块永久钉住；提供方不在和 ERR_PTR 的失败路径仍可卸载。内建的生产代码生命周期是永久的。提供方的 kCFI 哈希列在 vendor_api.h。这四个原厂导出不是 GPL-only，而 symbol_get 要求 GPL-only，所以内建形式把它们的确切名字和所属原厂模块列给 lunar_symbol_get_legacy()（build_abi.h；别的模块提供的、专有的或尚未存活的提供方会被拒绝）；模块引用、提供方原型和 kCFI 仍然强制检查。QEMU 夹具为模块形式把替身导出成 GPL-only。</sub>

Safety deviations: literal string copies remove format-string corruption;
overlong XPU tokens return EINVAL; device ERR_PTRs are rejected and failed
groups are rolled back; USB notifier/work and cpufreq references, DT references,
requests and exact device pointers are cleaned up. Mutexes protect mailboxes/CPU
commands and serialize screen notifications and a missing thermal device is
checked. XPU iteration holds zone/cdev locks and a zone reference acquired under
the thermal list lock by one new GPL accessor (own patch; existing KMI is
unchanged). Builtin CPU/device readiness is retried at 1250 jiffies, up to 120
times (about 10 minutes, where stock retries forever); if it is still not ready,
an error is logged and the two sysfs nodes and the pending CPU limits stay
inactive. Built in, the screen check also retries a missing panel DT node and an
absent panel notifier provider, up to 120 times (the display stack loads as
vendor modules later); module initialization keeps the stock
partial-availability behavior.<br>
<sub>安全上的差异：用字面字符串拷贝消除格式串破坏；过长的 XPU 记号返回 EINVAL；拒绝设备 ERR_PTR，失败的属性组会回滚；USB notifier/work 和 cpufreq 引用、DT 引用、请求和确切的设备指针都会清理。互斥锁保护邮箱和 CPU 命令并串行屏幕通知，缺 thermal 设备时会检查。XPU 遍历持有 zone/cdev 锁，以及由一个新的 GPL 访问函数（自有补丁；现有 KMI 不变）在 thermal 列表锁下取得的 zone 引用。内建时 CPU 和设备就绪最多重试 120 次、每次间隔 1250 jiffies（约 10 分钟，原厂无限重试）；仍未就绪则记一条错误，两个 sysfs 节点和待处理的 CPU 限制保持不生效。内建时屏幕检查也会重试缺失的面板 DT 节点和不在的面板 notifier 提供方，最多 120 次（显示栈之后才以 vendor 模块加载）；模块初始化保留原厂的部分可用行为。</sub>

With core/state, the primary-panel events also report the display state
(provider mi_thermal, OEM priority): 1 off, 2 on, 3 low power (doze); invalid,
early and other-tag events report nothing. It reports events in order while
holding the screen lock. Stock nodes and notifications keep their behavior. The
subscribed panel is the first resolvable panel of the thermal-screen node, not
necessarily the main one. A failed provider registration only logs.<br>
<sub>有 core/state 时，主屏事件还会上报显示状态（提供方 mi_thermal，OEM 优先级）：1 灭屏、2 亮屏、3 低功耗（doze）；无效、过早和其他标签的事件不上报。持屏幕锁时按事件顺序上报。原厂节点和通知不变。订阅的面板是 thermal-screen 节点里第一个能解析的面板，不一定是主屏。提供方注册失败只记日志。</sub>

The `stock_os3` option (HyperOS 3 on android17-6.18, module only)
keeps the 29 stock thermal_message attributes in stock order and the two
power_save ones, with the same modes, defaults and formats; there is no XPU
control. The panel callback registers as client 15 with up to 10 requeues, as
stock. The module imports panel_event_notifier_register/unregister and
charger_notifier_call_chain directly (CRCs pinned in
abi/external-imports.symvers, modinfo depends as stock): sconfig sends event 1
with the saved scene and board_sensor_temp event 0 with the input divided by 100
toward zero, after the mailbox lock is dropped; a nonzero board-temperature
result is logged. The charger sends the MCA_SMARTCHG_SCENE uevent itself, so
this module sends none. The thermal class comes from the first thermal zone that
the core registered for an available child of the device-tree node thermal-zones
(stock follows kernfs into the private class); the lookup returns the zone
unreferenced and only its class pointer, which the built-in core never frees, is
read at once. If no zone is registered yet, the two devices are retried at 1250
jiffies, up to 120 times, logging once while no zone is registered; stock has no
retry.<br>
<sub>`stock_os3` 选项（android17-6.18 上的 HyperOS 3，仅模块模式）保留 29 个原厂 thermal_message 属性（原厂顺序）和两个 power_save 属性，模式、默认值和格式相同；没有 XPU 控制。面板回调以 client 15 注册，最多重新排队 10 次，同原厂。模块直接导入 panel_event_notifier_register/unregister 和 charger_notifier_call_chain（CRC 钉在 abi/external-imports.symvers，modinfo depends 同原厂）：sconfig 在放掉邮箱锁后发事件 1 带保存的场景，board_sensor_temp 发事件 0 带输入除以 100（向零取整）；板温结果非零时记日志。充电器自己发 MCA_SMARTCHG_SCENE uevent，所以本模块不发。thermal class 取自核心为设备树节点 thermal-zones 的可用子节点注册的第一个 thermal zone（原厂顺着 kernfs 进入私有 class）；查找返回不带引用的 zone，只立即读它的 class 指针，而内建核心从不释放它。还没有注册 zone 时，两个设备最多重试 120 次、间隔 1250 jiffies，没有 zone 期间只记一次日志；原厂不重试。</sub>

## Interface · 接口

- `/sys/class/thermal/thermal_message/temp_state`
- `/sys/class/thermal/thermal_message/cpu_limits`
- `/sys/class/thermal/thermal_message/xpu_upper_level_limit`
- `/sys/class/thermal/thermal_message/sconfig`
- `/sys/class/thermal/thermal_message/screen_state`
- `/sys/class/thermal/thermal_message/boost`
- `/sys/class/thermal/thermal_message/board_sensor`
- `/sys/class/thermal/thermal_message/board_sensor_temp`
- `/sys/class/thermal/thermal_message/board_sensor_second_temp`
- `/sys/class/thermal/thermal_message/board_sensor_other_temp`
- `/sys/class/thermal/thermal_message/balance_mode`
- `/sys/class/thermal/thermal_message/modem_limit`
- `/sys/class/thermal/thermal_message/wifi_limit`
- `/sys/class/thermal/thermal_message/flash_state`
- `/sys/class/thermal/thermal_message/torch_level`
- `/sys/class/thermal/thermal_message/torch_real_level`
- `/sys/class/thermal/thermal_message/thermal_max_brightness`
- `/sys/class/thermal/thermal_message/display_therm_temp`
- `/sys/class/thermal/thermal_message/voice_limit`
- `/sys/class/thermal/thermal_message/super_hdr`
- `/sys/class/thermal/thermal_message/cloud_game`
- `/sys/class/thermal/thermal_message/dynamic_tj`
- `/sys/class/thermal/thermal_message/market_download_limit`
- `/sys/class/thermal/thermal_message/board_sensor_temp_comp`
- `/sys/class/thermal/thermal_message/poor_modem_limit`
- `/sys/class/thermal/thermal_message/cpu_nolimit_temp`
- `/sys/class/thermal/thermal_message/ntn_limit`
- `/sys/class/thermal/thermal_message/modem_level`
- `/sys/class/thermal/thermal_message/special_cpu_limit`
- `/sys/class/thermal/thermal_message/temp_aware`
- `/sys/class/thermal/thermal_message/ambient_sensor`
- `/sys/class/thermal/thermal_message/ambient_sensor_temp`
- `/sys/class/thermal/thermal_message/boot_complete`
- `/sys/class/thermal/thermal_message/board_sensor_charge_temp`
- `/sys/class/thermal/thermal_message/charger_temp`
- `/sys/class/thermal/thermal_message/usb_online`
- `/sys/class/thermal/thermal_message/mi_thermal_qos_level`
- `/sys/class/thermal/power_save/powersave_mode`
- `/sys/class/thermal/power_save/power_level`
