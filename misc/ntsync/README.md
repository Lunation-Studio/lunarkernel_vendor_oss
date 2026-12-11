# misc/ntsync

Builds the upstream ntsync driver (`drivers/misc/ntsync.c`, `CONFIG_NTSYNC`) into android17-6.18
kernels. The driver registers the misc device `/dev/ntsync`, which Wine and Proton use to emulate
Windows NT semaphores, mutexes and events with the same semantics as Windows, including waiting
for all of a set of objects at once. Built in only, off unless a profile selects it.<br>
<sub>把上游 ntsync 驱动（`drivers/misc/ntsync.c`，`CONFIG_NTSYNC`）编进 android17-6.18 内核。驱动注册杂项设备 `/dev/ntsync`，Wine 和 Proton 用它按 Windows 的语义模拟 NT 信号量、互斥量和事件，包括一次等待一组对象全部就绪。只支持内建，profile 不选就不开。</sub>

## Why a feature and not a defconfig line · 为什么做成特性而不是一行 defconfig

- ACK android17-6.18 r66 carries the driver, its uapi header and its selftest byte for byte as in
  mainline v6.18, and its Kconfig no longer depends on `BROKEN`, but `gki_defconfig` leaves
  `NTSYNC` off.<br>
  <sub>ACK android17-6.18 r66 带的驱动、它的 uapi 头文件和自测都与主线 v6.18 逐字节相同，Kconfig 也已去掉对 `BROKEN` 的依赖，但 `gki_defconfig` 没有开 `NTSYNC`。</sub>
- The feature has no code of its own. Its enable option `LUNAR_MISC_NTSYNC` selects `NTSYNC`, so
  `.config` records why the driver is on. To build a kernel without the driver, leave the feature
  out (`exclude` in a layer): turning only its option off with `config = { enable = false }` still
  blocks `mi_ntsync`, because a selected replacement always contributes its `[stock] replaces`.<br>
  <sub>特性本身没有代码。它的开关 `LUNAR_MISC_NTSYNC` 选中 `NTSYNC`，因此 `.config` 能看出驱动为什么开着。要编不带这个驱动的内核，就别选这个特性（在层里写 `exclude`）：只用 `config = { enable = false }` 关掉开关时，`mi_ntsync` 仍会被屏蔽，因为已选中的替代特性总会带上它的 `[stock] replaces`。</sub>
- `[stock] replaces = ["mi_ntsync"]`: some Xiaomi firmware ships an out-of-tree build of the
  upstream driver, `mi_ntsync.ko`, with the same device name and ioctl numbers (compared on one
  android16-6.12 firmware; it differs only in how it finds one kernel function). Next to the
  built-in driver its `misc_register("ntsync")` would fail, so the kernel blocklist skips it.<br>
  <sub>`[stock] replaces = ["mi_ntsync"]`：部分小米固件带有上游驱动的树外编译版 `mi_ntsync.ko`，设备名和 ioctl 编号都相同（在一份 android16-6.12 固件上对比过；唯一区别是查找一个内核函数的方式）。内建驱动在时，它的 `misc_register("ntsync")` 会失败，所以由内核屏蔽清单跳过它。</sub>
- android16-6.12 is not supported: ACK android16-6.12 has only the early semaphore-only driver,
  which depends on `BROKEN`, and stock firmware that needs ntsync there ships `mi_ntsync.ko`.<br>
  <sub>不支持 android16-6.12：ACK android16-6.12 只有早期只含信号量的版本，且依赖 `BROKEN`；需要 ntsync 的原厂固件在 6.12 上自带 `mi_ntsync.ko`。</sub>

## Interface · 接口

`/dev/ntsync` and its ioctls are upstream (`include/uapi/linux/ntsync.h`), unchanged. The driver
asks for mode `0666`, which devtmpfs on a desktop applies. On Android, ueventd creates the node
from its own tables instead; as far as we know it ignores the driver's mode, so without a
`ueventd.rc` line the node is `0600 root:root` with the generic `device` SELinux label and apps
cannot open it. Giving apps access is a separate decision about permissions and SELinux policy,
outside this feature.<br>
<sub>`/dev/ntsync` 及其 ioctl 都是上游接口（`include/uapi/linux/ntsync.h`），没有改动。驱动请求的权限是 `0666`，桌面系统的 devtmpfs 会照此创建节点。安卓上由 ueventd 按自己的表创建节点；据我们所知它不看驱动给的权限，所以 `ueventd.rc` 里没有对应行时节点是 `0600 root:root`，SELinux 标签是通用的 `device`，应用打不开。是否让应用访问，涉及权限和 SELinux 策略，另行决定，不在本特性范围内。</sub>

## Tests · 测试

The ordinary QEMU boot check of a build only boots it. The upstream selftests
(`tools/testing/selftests/drivers/ntsync/ntsync.c`, kselftest harness) run separately: build them
as a static arm64 program from the same kernel tree, then pass it to `lunar qemu run <build>
--file <program>=ntsync --section <file>` against a build of the test profile
`test/gki-android17-6.18-ntsync`. The initramfs has no devtmpfs and no `/dev/ntsync`, so the section
creates the node from `/sys/class/misc/ntsync/dev` before it runs `/plugin/ntsync`.<br>
<sub>构建自带的 QEMU 启动检查只负责开机。上游自测（`tools/testing/selftests/drivers/ntsync/ntsync.c`，kselftest harness）单独跑：先用同一棵内核树把它编成静态 arm64 程序，再对测试 profile `test/gki-android17-6.18-ntsync` 的构建产物执行 `lunar qemu run <build> --file <程序>=ntsync --section <文件>`。initramfs 里没有 devtmpfs，也没有 `/dev/ntsync`，所以 section 先按 `/sys/class/misc/ntsync/dev` 建节点，再运行 `/plugin/ntsync`。</sub>

Two things in the v6.18 test itself fail on any kernel, so read a failure against them first:<br>
<sub>v6.18 的自测本身有两处在任何内核上都会失败，看到失败先对照这两处：</sub>

- Build without `-O2`, as `selftests/lib.mk` does. `stress_wait` counts in a plain static
  variable shared by four threads; at `-O2` GCC keeps it in a register across the loop and the
  count comes out near 10000 instead of 40000.<br>
  <sub>别加 `-O2`，和 `selftests/lib.mk` 一样编。`stress_wait` 用四个线程共享的普通静态变量计数；`-O2` 下 GCC 在循环里把它放在寄存器里，计数会接近 10000 而不是 40000。</sub>
- `wake_all` checks `EXPECT_EQ(0, objs[3])` on a file descriptor, so it always fails at that line;
  mainline after v6.18 checks `EXPECT_LE(0, objs[3])`.<br>
  <sub>`wake_all` 对一个文件描述符写了 `EXPECT_EQ(0, objs[3])`，所以总在这一行失败；v6.18 之后的主线改成了 `EXPECT_LE(0, objs[3])`。</sub>

On android17-6.18 r66 with this feature, 10 of the 11 tests pass as shipped and all 11 with that
one-line fix to `wake_all`.<br>
<sub>在带本特性的 android17-6.18 r66 上，原样的 11 个用例过 10 个；给 `wake_all` 改上这一行后 11 个全过。</sub>
