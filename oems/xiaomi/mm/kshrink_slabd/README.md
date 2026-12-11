# Xiaomi asynchronous slab shrinking (Rust) · 小米异步 slab 收缩（Rust）

Rust rewrite of Xiaomi kshrink_slabd on the lunar crate. The first slab shrink
after a quiet interval goes to a kernel thread. The default rule skips slab
shrinking for foreground direct reclaim. The optional `policy_affinity` rule
sets affinity from CPU frequency policies.<br>
<sub>基于 lunar crate 对小米 kshrink_slabd 的 Rust 实现。空闲一段时间后的第一次 slab 收缩交给内核线程。默认规则在前台直接回收时跳过 slab 收缩。可选的 `policy_affinity` 规则按 CPU 频率策略设置亲和性。</sub>
