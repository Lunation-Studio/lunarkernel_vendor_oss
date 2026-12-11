# Lunar Rust debugfs and timer sample · Lunar Rust debugfs 和定时器示例

Rust module on the lunar crate: lunar::debugfs read-write and write-only files
(fops owner keeps the module loaded while a file is open) and a periodic
lunar::time::hrtimer that fires five times<br>
<sub>基于 lunar crate 的 Rust 模块，提供 `lunar::debugfs` 的可读写和只写文件（文件打开期间由 fops owner 保持模块加载），以及会触发五次的周期性 `lunar::time::hrtimer`。</sub>
