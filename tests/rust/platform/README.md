# Lunar Rust platform driver sample · Lunar Rust 平台驱动示例

Rust platform driver on the lunar crate: reads QEMU fw_cfg through lunar::io,
requests GIC SPI 100 on a software device through lunar::irq, and shows the
drvdata/devres release order<br>
<sub>基于 lunar crate 的 Rust 平台驱动，通过 `lunar::io` 读取 QEMU `fw_cfg`，通过 `lunar::irq` 在软件设备上申请 GIC SPI 100，并展示 `drvdata` 和 `devres` 的释放顺序。</sub>
