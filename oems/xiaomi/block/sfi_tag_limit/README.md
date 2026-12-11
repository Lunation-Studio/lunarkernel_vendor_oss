# Xiaomi SFI tag limit · 小米 SFI tag 限制

This builtin feature restores the Xiaomi block queue SFI tag limit on
android16-6.12. Its manifest declares a conflict with
`backport/block/sysfs_limits_lock`: both patches edit the same
`max_discard_segments` attribute in `block/blk-sysfs.c`. The relation rejects
either selection order with `E-REL`; the generic backport has no dependency on
this brand feature.<br>
<sub>这个内建特性在 android16-6.12 上恢复小米块队列的 SFI tag 限制。其 manifest 声明与 `backport/block/sysfs_limits_lock` 冲突：两个补丁改的是 `block/blk-sysfs.c` 里同一个 `max_discard_segments` 属性。该关系无论以哪种顺序选择都会以 `E-REL` 拒绝；通用 backport 不依赖这个品牌特性。</sub>

The check is written in Rust (`main.rs`): the generated glue defines `lunar_sfi_background_task()`, which `block/blk.h` declares for `blk_mq_get_tag()`, and calls the Rust body. The lunar crate's lockless name cache answers for top-level cpusets; otherwise the check copies the cpuset's name under the kernfs rename lock and compares its first 10 bytes with `background`.<br>
<sub>检查用 Rust 写（`main.rs`）：生成的胶水定义 `lunar_sfi_background_task()`（`block/blk.h` 为 `blk_mq_get_tag()` 声明它）并调用 Rust 实现。顶层 cpuset 由 lunar crate 的无锁名称缓存回答；其余情况在 kernfs 改名锁下复制 cpuset 名称，再比较前 10 个字节是否为 `background`。</sub>

With core/ctx, `/proc/sys/lunar/block/sfi_tag_limit/bg_source` selects stock (0), core (1), or shadow (2, default); `/sys/kernel/lunar/block/sfi_tag_limit/stats` reports checks and disagreements.<br>
<sub>配合 core/ctx 时，`/proc/sys/lunar/block/sfi_tag_limit/bg_source` 选择 stock（0）、core（1）或 shadow（2，默认）；`/sys/kernel/lunar/block/sfi_tag_limit/stats` 报告检查次数和不一致次数。</sub>

The feature initialises at device level, the same level as `core/info` and `core/stats`. The `optional` entries in the manifest put those features earlier in the link order, so their directories exist when this feature creates `stats`; keep them if the relations change.<br>
<sub>这个特性在 device 级别初始化，与 `core/info`、`core/stats` 同级。manifest 里的 `optional` 条目让这些特性在链接顺序中排在前面，所以本特性创建 `stats` 时它们的目录已经存在；改关系时要保留这些条目。</sub>
