# Xiaomi SLA statistics · 小米 SLA 统计

`sla` publishes the stock control, endpoint, and per-interface statistics files
under `/proc/sla`. `iface=<name>` adds the interface. `enable=1` starts collection,
and `enable=0` stops collection and removes its files.<br>
<sub>`sla` 在 `/proc/sla` 下发布原厂的控制、端点和各接口统计文件。`iface=<name>` 添加接口。`enable=1` 开始采集，`enable=0` 停止采集并移除其文件。</sub>

The native ABI is a 16-byte header followed by 1279 16-byte entries. The Rust
collector owns the cursor and previous sample. The native adapter maps dedicated
zeroed pages and retains page references while any userspace mapping exists.<br>
<sub>原生 ABI 是 16 字节头，后接 1279 个 16 字节条目。Rust 采集器持有游标和上一次样本。原生适配层映射专用的清零页，并在存在任何用户态映射期间保留页引用。</sub>
