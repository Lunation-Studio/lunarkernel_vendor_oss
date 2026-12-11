# tests/platform/socinfo: Stand-in for the Qualcomm socinfo module · 高通 socinfo 模块的替身

Test fixture for sched/walt in QEMU, which has no shared memory to read the SoC
ID from: a module named socinfo that, like the stock module, registers a SoC
device with family Snapdragon and the SoC name as machine, and exports
socinfo_get_id_string() returning the same name. The module form of WALT imports
the function and the builtin form reads the device. The machine and family
parameters choose the device; an empty machine leaves it to the SoC bus, which
takes the device tree model, and makes the function return NULL, as the stock
module does for a SoC ID it does not know.<br>
<sub>用于在 QEMU 中测试 `sched/walt`，因为 QEMU 没有可读取 SoC ID 的共享内存。名为 `socinfo` 的模块像原厂模块一样注册 SoC 设备，将 `family` 设为 `Snapdragon`，将 `machine` 设为 SoC 名称，并导出返回该名称的 `socinfo_get_id_string()`。模块形式的 WALT 导入该函数，内建形式读取设备。`machine` 和 `family` 参数决定设备信息。`machine` 为空时由 SoC 总线采用设备树中的型号，函数返回 `NULL`，与原厂模块遇到未知 SoC ID 时一致。</sub>

## Interface · 接口

- `/sys/bus/soc/devices/`
