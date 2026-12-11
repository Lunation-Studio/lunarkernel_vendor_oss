# tests/power/cpufreq_mode: QEMU test of power/cpufreq_mode · power/cpufreq_mode 的 QEMU 测试

`lunar_cpufreq_fake.ko` (this directory) is a fake CPUFreq driver: two policies, the first and
the second half of the possible CPUs, with a different frequency table each. QEMU has no
frequency driver of its own, so the module's policies are the only ones. The section
`qemu/cpufreq-mode-section.sh` reports power modes through the `test` provider of
tests/core/coord and checks:<br>
<sub>`lunar_cpufreq_fake.ko`（本目录）是假 CPUFreq 驱动：两个策略，分别是 possible CPU 的前一半和后一半，各用一张不同的频率表。QEMU 自己没有调频驱动，所以只有本模块的策略。QEMU 脚本 `qemu/cpufreq-mode-section.sh` 通过 tests/core/coord 的 `test` 提供者报功耗模式，检查：</sub>

- the defaults (`mode` 1, `powersave_cap_pct` as `CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT` when
  `/proc/config.gz` exists), the file modes and the `stats` line names;<br>
  <sub>默认值（`mode` 为 1；有 `/proc/config.gz` 时 `powersave_cap_pct` 等于 `CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT`）、文件权限和 `stats` 各行名字；</sub>
- `EINVAL` for `mode` 3, -1 and `abc` and for `powersave_cap_pct` 101 and -1, with both values
  kept;<br>
  <sub>`mode` 写 3、-1、`abc`，`powersave_cap_pct` 写 101、-1 返回 `EINVAL`，两个值都不变；</sub>
- loading the driver makes two policies (one with a single CPU) and attaches both (`policies`,
  the `policy<N>` files and their table);<br>
  <sub>加载驱动后出现两个策略（只有一个 CPU 时一个），全部接管（`policies`、`policy<N>` 文件及其频率表）；</sub>
- shadow mode in `powersave`: no cap, the time at the current frequency grows, nothing else does;<br>
  <sub>`powersave` 下影子模式：不封顶，当前频率的时间增长，其他频率不变；</sub>
- enforce mode: `cap_khz` and `scaling_max_freq` follow the cap rule for 50, 10, 100 and 0
  percent, the performance governor runs at the cap and no time is added above it;<br>
  <sub>生效模式：50、10、100、0 百分比下 `cap_khz` 和 `scaling_max_freq` 符合封顶规则，performance 调速器跑在封顶频率，封顶以上不再计时；</sub>
- `balance`, `performance` and `unknown` remove the cap and close the accounting window;<br>
  <sub>`balance`、`performance`、`unknown` 去掉封顶并关闭统计窗口；</sub>
- mode 0 removes the cap and stops the accounting; mode 2 brings both back;<br>
  <sub>mode 0 去掉封顶、停止统计；mode 2 两者恢复；</sub>
- unloading the driver detaches every policy without hanging, and loading it again attaches them
  with the cap in place;<br>
  <sub>卸载驱动后放掉所有策略且不卡住，再加载后带着封顶重新接管；</sub>
- two loads and unloads with `mode` writes running in the background: no hang, every policy
  detached.<br>
  <sub>后台反复写 `mode` 的同时加载、卸载驱动两次：不卡住，策略全部放掉。</sub>

## Running it · 运行

Build a profile with `power/cpufreq_mode`, `tests/core/coord` and this fixture as a module
(`{ name = "tests/power/cpufreq_mode", mode = "module" }`), then:<br>
<sub>用含 `power/cpufreq_mode`、`tests/core/coord` 和本夹具（模块：`{ name = "tests/power/cpufreq_mode", mode = "module" }`）的 profile 编一次，然后：</sub>

```sh
tests/power/cpufreq_mode/run.sh <build id> <output directory>
```

It prints the `CFM` lines other than passed checks and succeeds when the section ends with
`CFM done checks=<n> failures=0`. The serial log is `<output directory>/qemu/qemu.log`.<br>
<sub>它打印通过以外的 `CFM` 行，脚本以 `CFM done checks=<n> failures=0` 结束时成功。串口日志在 `<输出目录>/qemu/qemu.log`。</sub>

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `cpufreq_fake.c` | the fake CPUFreq driver module<br><sub>假 CPUFreq 驱动模块</sub> |
| `qemu/cpufreq-mode-section.sh` | the QEMU section<br><sub>QEMU 脚本</sub> |
| `run.sh` | runs the section on a build<br><sub>在一次构建上跑脚本</sub> |
