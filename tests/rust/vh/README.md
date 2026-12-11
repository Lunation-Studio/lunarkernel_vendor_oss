# Lunar Rust vendor hook samples · Lunar Rust vendor hook 示例

Rust vendor hook samples on the lunar crate: lunar_vh.ko (normal meminfo hook and the plain
`sched_switch` tracepoint, unloads) and lunar_rvh.ko (restricted cpuinfo hook and, on 6.12, the restricted
`android_rvh_tick_entry` with a `&RqLocked` runqueue; stays loaded)<br>
<sub>基于 lunar crate 的 Rust vendor hook 示例，包括 `lunar_vh.ko`（普通 meminfo 钩子和普通 tracepoint `sched_switch`，可以卸载）和 `lunar_rvh.ko`（受限 cpuinfo 钩子，6.12 上还有取 `&RqLocked` 运行队列的受限钩子 `android_rvh_tick_entry`，保持加载）。</sub>
