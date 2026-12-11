# Xiaomi memory information · 小米内存信息

`mi_memory` provides the Xiaomi DDR inventory and UFS diagnostics on ACK
android17-6.18. It has no module parameters, ioctls, or exported symbols.<br>
<sub>`mi_memory` 在 ACK android17-6.18 上提供小米 DDR 清单和 UFS 诊断。它没有模块参数、ioctl 或导出符号。</sub>

- `/proc/mv` reports DDR manufacturer and size, then UFS manufacturer, capacity
  bucket, model, and revision.<br>
  <sub>`/proc/mv` 先报告 DDR 厂商和容量，再报告 UFS 厂商、容量档位、型号和版本。</sub>
- The `mi_memory` class exposes the `ddr` and `ufshcd0` attribute groups under
  `/sys/class/mi_memory/mi_memory_device`. Debugfs links `ufshcd0` to the UFS group.<br>
  <sub>`mi_memory` 类在 `/sys/class/mi_memory/mi_memory_device` 下提供 `ddr` 和 `ufshcd0` 两个属性组。Debugfs 把 `ufshcd0` 链接到 UFS 属性组。</sub>
- `mi_memory_device` uses a dynamic major and minor 1. The device manager sets
  the node mode. The character device supports open and close.<br>
  <sub>`mi_memory_device` 使用动态主设备号和次设备号 1。节点权限由设备管理器设置。字符设备支持 open 和 close。</sub>

Load the rebuilt `ufs-qcom.ko` in the boot storage layer before `mi_memory.ko`.
It supplies `get_ufs_data`, `mi_ufshcd_query_descriptor_retry`, and
`mi_ufshcd_read_desc_param`. Builtin use requires these providers in the image.<br>
<sub>在启动存储层里先加载重建的 `ufs-qcom.ko`，再加载 `mi_memory.ko`。它提供 `get_ufs_data`、`mi_ufshcd_query_descriptor_retry` 和 `mi_ufshcd_read_desc_param`。内建使用时，镜像里必须有这些提供方。</sub>

DDR values come from `/memory` in the device tree. UFS reads use SCSI host 0.
The `hr` attribute uses vendor-specific diagnostic commands on LUN 0. Host
statistics on 6.18 derive PA and DL per-bit counts from the core's recent event
history. The standard descriptor reads and the output formatting live in Rust.
The C half, `device.c` with the Rust handles of `ffi/`, owns the kernel
references, class registration, runtime PM, device-tree reads, and SCSI request
submission. Bindgen reads the C calls from `device.h`. Rust uses distinct
opaque pointer types for the UFS host and SCSI device. Their layouts stay in C.<br>
<sub>DDR 的值来自设备树的 `/memory`。UFS 读取使用 SCSI host 0。`hr` 属性在 LUN 0 上使用厂商自定义的诊断命令。6.18 上的主机统计从核心最近的事件历史推出 PA 和 DL 的每位计数。标准描述符读取和输出格式化都在 Rust 里。C 部分（`device.c` 及 `ffi/` 里的 Rust 句柄）负责内核引用、类注册、运行时 PM、设备树读取和 SCSI 请求提交。Bindgen 从 `device.h` 读取 C 调用。Rust 为 UFS 主机和 SCSI 设备使用不同的不透明指针类型，它们的布局留在 C 里。</sub>

## Interface · 接口

- `/sys/class/mi_memory/mi_memory_device/ddr/ddr_size` (0444, decimal)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ddr/ddr_size`（0444，十进制）</sub>
- `/sys/class/mi_memory/mi_memory_device/ddr/ddr_id` (0444, 0x-prefixed two-digit hex)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ddr/ddr_id`（0444，带 0x 前缀的两位十六进制）</sub>
- `/sys/class/mi_memory/mi_memory_device/ddr/ddr_vendor` (0444, name)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ddr/ddr_vendor`（0444，名称）</sub>
- `/sys/class/mi_memory/mi_memory_device/ddr/ddr_type` (0444, 0x-prefixed hex)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ddr/ddr_type`（0444，带 0x 前缀的十六进制）</sub>
- `/sys/class/mi_memory/mi_memory_device/ufshcd0/dump_health_desc` (0444, descriptor fields)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ufshcd0/dump_health_desc`（0444，描述符字段）</sub>
- `/sys/class/mi_memory/mi_memory_device/ufshcd0/dump_string_desc_serial` (0444, serial: followed by hex)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ufshcd0/dump_string_desc_serial`（0444，serial: 后接十六进制）</sub>
- `/sys/class/mi_memory/mi_memory_device/ufshcd0/dump_device_desc` (0444, descriptor fields)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ufshcd0/dump_device_desc`（0444，描述符字段）</sub>
- `/sys/class/mi_memory/mi_memory_device/ufshcd0/show_hba` (0444, host state and counters)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ufshcd0/show_hba`（0444，主机状态和计数）</sub>
- `/sys/class/mi_memory/mi_memory_device/ufshcd0/hr` (0444, vendor health report)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ufshcd0/hr`（0444，厂商健康报告）</sub>
- `/sys/class/mi_memory/mi_memory_device/ufshcd0/err_state` (0444, decimal count)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ufshcd0/err_state`（0444，十进制计数）</sub>
- `/sys/class/mi_memory/mi_memory_device/ufshcd0/err_reason` (0444, newest reason first)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/ufshcd0/err_reason`（0444，最新原因在前）</sub>
- `/sys/kernel/debug/ufshcd0` -> ../../class/mi_memory/mi_memory_device/ufshcd0
- `/sys/class/mi_memory/mi_memory_device/dev` (0444, major:1)<br>
  <sub>`/sys/class/mi_memory/mi_memory_device/dev`（0444，major:1）</sub>
