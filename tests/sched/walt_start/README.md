# Start of the built-in WALT · 启动内建 WALT

Test fixture for the built-in form of sched/walt in QEMU. On a phone the first
load of the stock sched-walt.ko, which the kernel blocklist stops, starts the
built-in WALT. QEMU has no stock modules and the build refuses a module of ours
with a blocked name, so a write to /proc/lunar_test_walt_start (CAP_SYS_MODULE,
as for a module load) runs the same start through the blocklist: once, with
every later write waiting for that one. Only the QEMU test profiles that have no
package select it.<br>
<sub>用于在 QEMU 中测试 `sched/walt` 的内建形式。在手机上，首次加载原厂 `sched-walt.ko` 时，内核阻止列表会阻止加载并启动内建 WALT。QEMU 没有原厂模块，构建也拒绝使用受阻止名称的自有模块，因此通过写入 `/proc/lunar_test_walt_start`（和加载模块一样需要 `CAP_SYS_MODULE`），经由阻止列表触发同样的启动流程。启动只执行一次，之后的每次写入都会等待这次启动完成。只有不打包的 QEMU 测试 profile 会选择它。</sub>
