# sched/task_vendor_area

Makes the GKI task vendor area always exist, at its full size, on android16-6.12 (r73) and android17-6.18 (r66). One patch to `init/main.c`. On by default (`[preset] enable = true`) for the profiles that list it.<br>
<sub>让 GKI 任务厂商区总是存在、且是满额大小，适用 android16-6.12（r73）和 android17-6.18（r66）。一个 `init/main.c` 补丁。列进 profile 即默认开（`[preset] enable = true`）。</sub>

## Why · 为什么

With `CONFIG_GKI_DYNAMIC_TASK_STRUCT_SIZE=y` the vendor area after `task_struct` (`android_task_vendor_data()`, `task + 1`; `vendor_data_pad` for `init_task`) is sized by the boot argument `android_arch_task_struct_size=`, at most `CONFIG_GKI_TASK_STRUCT_VENDOR_SIZE_MAX` (1024). Without the argument `arch_task_struct_size` stays `sizeof(struct task_struct)` and there is no area at all.<br>
<sub>`CONFIG_GKI_DYNAMIC_TASK_STRUCT_SIZE=y` 时，`task_struct` 后面的厂商区（`android_task_vendor_data()`，即 `task + 1`；`init_task` 用 `vendor_data_pad`）大小由启动参数 `android_arch_task_struct_size=` 决定，最多 `CONFIG_GKI_TASK_STRUCT_VENDOR_SIZE_MAX`（1024）。不带这个参数时 `arch_task_struct_size` 就是 `sizeof(struct task_struct)`，根本没有厂商区。</sub>

Built-in vendor code does not check this. WALT keeps `walt_task_struct` there, and the Xiaomi scheduler modules keep their state at fixed offsets up to about 0x2d0 (os_cpu_qi's lock at 0x224 and QoS pointer at 0x228, os_cpu_qs, vip_sched, plat, mi_game). On a boot without the argument each of those writes lands in the next slab object, usually another live `task_struct`.<br>
<sub>内建的厂商代码不检查这一点。WALT 把 `walt_task_struct` 放在那里，小米调度模块在固定偏移存自己的状态，一直到约 0x2d0（os_cpu_qi 在 0x224 的锁、0x228 的 QoS 指针，还有 os_cpu_qs、vip_sched、plat、mi_game）。不带参数启动时，这些写全部落到下一个 slab 对象里，通常是另一个活着的 `task_struct`。</sub>

The stock vendor command line passes `android_arch_task_struct_size=1024`. A QEMU harness must add this argument. Without it, the test kernel under QEMU with two vCPUs died in `queued_spin_lock_slowpath` with `UBSAN: array index out of bounds`, called from os_cpu_qi's `android_vh_record_pcpu_rwsem_starttime` handler: the lock it took at task + 0x224 was a field of the neighbouring task, the lock word read `0x00010001`, and the queue tail decoded to CPU -1. With one vCPU it did not crash, presumably because the neighbour never ran at the same time; the writes still went into the neighbour. The same image with the argument ran the same load cleanly with two vCPUs.<br>
<sub>原厂启动命令行带有 `android_arch_task_struct_size=1024`。QEMU 测试脚本必须加上这个参数。缺少参数时，测试内核在 2 vCPU 的 QEMU 里死在 `queued_spin_lock_slowpath`，报 `UBSAN: array index out of bounds`，调用方是 os_cpu_qi 的 `android_vh_record_pcpu_rwsem_starttime` 处理函数：它在 task + 0x224 取的锁其实是相邻任务的某个字段，锁字读出来是 `0x00010001`，队尾解出来是 CPU -1。1 vCPU 时没崩，推测是相邻任务不会同时运行；但写照样落在相邻任务里。同一镜像带上参数，2 vCPU 跑同样负载不出事。</sub>

## What the patch does · 补丁做什么

With `CONFIG_LUNAR_SCHED_TASK_VENDOR_AREA=y`:<br>
<sub>`CONFIG_LUNAR_SCHED_TASK_VENDOR_AREA=y` 时：</sub>

- `setup_arch_task_struct_size()` starts from `sizeof(struct task_struct) + CONFIG_GKI_TASK_STRUCT_VENDOR_SIZE_MAX`. The boot arguments are parsed after it, so `android_arch_task_struct_size=1024` sets the same value.<br>
  <sub>`setup_arch_task_struct_size()` 从 `sizeof(struct task_struct) + CONFIG_GKI_TASK_STRUCT_VENDOR_SIZE_MAX` 起算。启动参数在它之后解析，所以 `android_arch_task_struct_size=1024` 得到的是同一个值。</sub>
- An `android_arch_task_struct_size=` smaller than the maximum is ignored with a warning, because the built-in code would still write past it.<br>
  <sub>小于满额的 `android_arch_task_struct_size=` 打一条警告后忽略，因为内建代码照样会写过界。</sub>
- `fork()` already clears the area (`android_init_dynamic_vendor_data()`), and `core/ext` places its own areas after `arch_task_struct_size`, so both follow the new size.<br>
  <sub>`fork()` 本来就会清零厂商区（`android_init_dynamic_vendor_data()`），`core/ext` 的扩展区排在 `arch_task_struct_size` 之后，两者都跟着新大小走。</sub>
- No structure, exported symbol or CRC changes.<br>
  <sub>不改结构体、导出符号和 CRC。</sub>

## Known differences and risks · 已知差异和风险

- On a boot without the argument every `task_struct` grows by 1 KiB, as on a phone that passes it.<br>
  <sub>不带参数启动时每个 `task_struct` 大 1 KiB，和带参数的手机一样。</sub>
- A boot loader that asks for less than 1024 bytes gets 1024. None of the supported devices does.<br>
  <sub>引导程序要小于 1024 字节时会得到 1024。目前支持的设备没有这样做的。</sub>
- Code that checks `arch_task_struct_size` before using the area now finds it present on such boots, which is the point.<br>
  <sub>用厂商区前先检查 `arch_task_struct_size` 的代码，在这类启动上会发现厂商区存在，这正是目的。</sub>

## Checks · 检查

See the pull request for the build, KMI and QEMU results.<br>
<sub>构建、KMI 和 QEMU 结果见 PR。</sub>
