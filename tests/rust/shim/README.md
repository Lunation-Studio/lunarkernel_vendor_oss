# Lunar shared Rust shim samples · Lunar 共用 Rust 桥接示例

Exercises procfs, sysfs, parameters, C exports and task/MM/CPU wrappers.<br>
<sub>测试 procfs、sysfs、参数、C 导出以及任务、MM 和 CPU 封装。</sub>

- `lunar_shim` tests scalar reads and writes, `charp` and a callback with `lunar::params!`.
  It also tests C exports, including the `export_var!` control `lunar_shim_value`, whose C
  storage (initialized to 41) the build generates; its row is in `abi/expected-exports.symvers`.
  `lunar_shim_user` imports them.<br>
  <sub>`lunar_shim` 使用 `lunar::params!` 测试标量读写、`charp` 和回调。它也测试 C 导出，其中包括 `export_var!` 正向对照 `lunar_shim_value`，其 C 存储（初值 41）由构建生成，对应行在 `abi/expected-exports.symvers` 中。`lunar_shim_user` 导入这些符号。</sub>
- `lunar_params` declares the eight parameter fixtures in Rust, one of them an array, and
  writes one `lunar::trace_printk!` line. `lunar_params_old` declares the reference parameters
  in C. `qemu/native-params.sh` compares runtime behavior, permissions and parameter metadata,
  checks the Rust `charp` guard and finds the trace line.<br>
  <sub>`lunar_params` 用 Rust 声明八个测试参数（其中一个是数组），并用 `lunar::trace_printk!` 写一行。`lunar_params_old` 用 C 声明对照参数。`qemu/native-params.sh` 比较运行行为、权限和参数元数据，检查 Rust 的 `charp` 守卫，并在 trace 里找到那一行。</sub>
- `lunar_memcg` declares cgroup v1 files of the memory and the cpu controller with
  `lunar::cgroup!`, attaches the reclaim hooks of the zram OEM layer (one with `late`), and
  walks the file LRU of a memcg. `qemu/memcg.sh` checks values, read errors, modes, flags and
  `#[cfg]`, that a cpu controller file's handlers get the css (id and name) of the directory
  they are called in, the eventfd refusal, the walk over
  file pages of a loop-mounted vfat or ext2 image on the multi-gen and the classic LRU (on
  6.12 also the move to the root, the child's lower usage and no page counter underflow),
  the hook counts and, with swap on a second loop device, the `late` order. Signalling a real
  eventfd needs a program that creates one, which BusyBox lacks.<br>
  <sub>`lunar_memcg` 用 `lunar::cgroup!` 声明内存控制器和 cpu 控制器的 cgroup v1 文件，挂 zram OEM 层的回收钩子（其中一个带 `late`），并遍历一个 memcg 的文件 LRU。`qemu/memcg.sh` 检查读写值、读出错、模式、标志和 `#[cfg]`，cpu 控制器文件的处理函数拿到的是被调用所在目录的 css（id 和名字），eventfd 的拒绝路径，在多代 LRU 和经典 LRU 上各遍历一次 loop 挂载的 vfat 或 ext2 镜像里的文件页（6.12 上还检查移到根 memcg 后子组用量下降、页计数没有下溢），以及钩子计数和（在第二个 loop 设备上开 swap 后）`late` 的先后。真正触发 eventfd 需要能创建 eventfd 的程序，BusyBox 没有。</sub>
- The four C parameter type-marker fixtures have been retired. The `export_var!` negative
  cases remain in [compile_fail](compile_fail/README.md). The `lunar::params!` parser negatives
  live in [the Rust API fixtures](../compile_fail/README.md).<br>
  <sub>四个 C 参数类型标记夹具已移除。`export_var!` 负向夹具仍位于 [compile_fail](compile_fail/README.md)。`lunar::params!` 解析器负向夹具位于 [Rust API 夹具目录](../compile_fail/README.md)。</sub>
