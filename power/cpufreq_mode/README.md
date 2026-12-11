# power/cpufreq_mode: CPU frequency cap for the powersave power mode · 省电模式下封 CPU 频率

core/state's `power_mode` item holds the mode that the user chose for the app in front:
`unknown`, `powersave`, `balance` or `performance`. While it is `powersave`, this feature can cap
the maximum frequency of every CPUFreq policy. In the default shadow mode it changes no frequency
and only records how long each policy stays at each frequency while the mode is `powersave`, so
that a day in shadow mode shows what a cap would have cut.<br>
<sub>core/state 的 `power_mode` 项是用户给前台应用选的模式：`unknown`、`powersave`、`balance` 或 `performance`。为 `powersave` 时，本特性可以给每个 CPUFreq 策略封最高频率。默认的影子模式不改任何频率，只记录模式为 `powersave` 期间每个策略在各频率停留多久，用影子模式跑一天就能看出封频会砍掉什么。</sub>

Built in only. Requires `core/state` and `core/stats` and a kernel with `CONFIG_CPU_FREQ`.<br>
<sub>只内建。依赖 `core/state`、`core/stats`，内核要开 `CONFIG_CPU_FREQ`。</sub>

## Interface · 接口

| Path<br><sub>路径</sub> | Mode<br><sub>权限</sub> | Content<br><sub>内容</sub> |
| --- | --- | --- |
| `/proc/sys/lunar/power/cpufreq_mode/mode` | 0644 | `0` off, `1` shadow (default), `2` enforce; any other value is `EINVAL`<br><sub>`0` 关，`1` 影子（默认），`2` 生效；其他值返回 `EINVAL`</sub> |
| `/proc/sys/lunar/power/cpufreq_mode/powersave_cap_pct` | 0644 | `0` to `100`, `0` caps nothing; the boot value is `CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT` (default `0`)<br><sub>`0` 到 `100`，`0` 不封；开机值是 `CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT`（默认 `0`）</sub> |
| `/sys/kernel/lunar/power/cpufreq_mode/stats` | 0400 | one `<name> <value>` line each: `powersave_entries`, `powersave_ms`, `qos_updates`, `qos_errors`, `policies`<br><sub>每项一行 `<名字> <值>`：`powersave_entries`、`powersave_ms`、`qos_updates`、`qos_errors`、`policies`</sub> |
| `/sys/kernel/lunar/power/cpufreq_mode/policy<N>/cap_khz` | 0400 | the cap now applied to the policy, `0` for none<br><sub>策略当前生效的封顶，`0` 表示没封</sub> |
| `/sys/kernel/lunar/power/cpufreq_mode/policy<N>/powersave_time_in_state` | 0400 | one `<kHz> <ms>` line per table frequency, in table order<br><sub>频率表每个频率一行 `<kHz> <ms>`，按表顺序</sub> |

`N` is the lowest CPU of the policy (of its related CPUs). It matches
`/sys/devices/system/cpu/cpufreq/policy<N>` unless CPUFreq created the policy while that CPU was
offline, in which case CPUFreq names it after the CPU that created it.<br>
<sub>`N` 是策略（相关 CPU 里）编号最小的 CPU。通常和 `/sys/devices/system/cpu/cpufreq/policy<N>` 一致；只有 CPUFreq 在这个 CPU 离线时建的策略不同，那时 CPUFreq 按建策略的那个 CPU 命名。</sub>

- `powersave_entries` counts how often the accounting window opened. The window is open while
  the power mode is `powersave` and `mode` is not 0. `powersave_ms` is the total time that the
  window was open.<br>
  <sub>`powersave_entries` 是统计窗口打开的次数。功耗模式为 `powersave` 且 `mode` 不为 0 时窗口打开。`powersave_ms` 是窗口打开的总时长。</sub>
- `powersave_time_in_state` is the time that the policy spent at each frequency while the window
  was open. Time at a frequency that is not in the table is not counted.<br>
  <sub>`powersave_time_in_state` 是窗口打开期间策略在各频率停留的时间。不在频率表里的频率不计时。</sub>
- `qos_updates` counts the cap changes that CPUFreq accepted, and `qos_errors` the requests that
  failed.<br>
  <sub>`qos_updates` 是 CPUFreq 接受的封顶变更次数，`qos_errors` 是失败的请求数。</sub>
- `policies` is the number of attached policies.<br>
  <sub>`policies` 是已接管的策略数。</sub>

Times use the monotonic clock, so they leave out suspend. A read of `stats` or of a
`powersave_time_in_state` file counts the time up to the read.<br>
<sub>时间用单调时钟，不含休眠。读 `stats` 或 `powersave_time_in_state` 会把时间算到读的那一刻。</sub>

## The cap · 封顶

The cap applies only while `mode` is 2, the power mode is `powersave` and `powersave_cap_pct` is
above 0. It is the highest table frequency of the policy that is at most
`cpuinfo_max_freq * powersave_cap_pct / 100`, or the lowest table frequency when none is. The
feature holds one maximum frequency QoS request per policy; it sets the request to the cap and,
when the cap ends, back to the QoS default, which caps nothing. Other maximum requests, such as
`scaling_max_freq` or thermal limits, still apply: the policy runs at the lowest of them.<br>
<sub>只在 `mode` 为 2、功耗模式为 `powersave`、`powersave_cap_pct` 大于 0 时封。封顶取策略频率表中不超过 `cpuinfo_max_freq * powersave_cap_pct / 100` 的最高频率，没有就取表中最低频率。每个策略持有一个最高频率 QoS 请求；封顶时设为封顶值，不封时设回 QoS 默认值（不封）。其他最高频率请求（如 `scaling_max_freq`、温控）照常生效，策略按其中最低的跑。</sub>

`mode` and `powersave_cap_pct` apply at once when written, and a change of the power mode
applies as soon as core/state reports it. Mode 0 removes the cap, stops the accounting and
detaches the `cpu_frequency` trace probe that the accounting uses.<br>
<sub>写 `mode`、`powersave_cap_pct` 立即生效；功耗模式一变，core/state 一通知就生效。mode 0 去掉封顶、停止统计，并卸下统计用的 `cpu_frequency` trace 探针。</sub>

## Limits · 限制

- A policy without a frequency table is skipped.<br>
  <sub>没有频率表的策略跳过。</sub>
- A policy is attached when the feature starts and each time CPUFreq creates one. A policy whose
  CPUs were all offline when the feature started is attached only when CPUFreq creates it again.<br>
  <sub>特性启动时和 CPUFreq 每次建策略时接管策略。特性启动时所有 CPU 都离线的策略，要等 CPUFreq 重建它才接管。</sub>
- The cap uses the table and `cpuinfo_max_freq` read when the policy was attached.<br>
  <sub>封顶用接管时读到的频率表和 `cpuinfo_max_freq`。</sub>

## Kconfig

| Symbol<br><sub>符号</sub> | Default<br><sub>默认</sub> | What<br><sub>作用</sub> |
| --- | --- | --- |
| `LUNAR_POWER_CPUFREQ_MODE` | n | the feature<br><sub>本特性</sub> |
| `LUNAR_POWER_CPUFREQ_MODE_CAP_PCT` | 0 | boot value of `powersave_cap_pct`; a device profile sets its own<br><sub>`powersave_cap_pct` 的开机值；机型 profile 自己设</sub> |

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `main.rs` | the feature<br><sub>特性本体</sub> |
| `ffi/mod.rs` | the Kconfig values that the feature reads<br><sub>特性读取的 Kconfig 值</sub> |
