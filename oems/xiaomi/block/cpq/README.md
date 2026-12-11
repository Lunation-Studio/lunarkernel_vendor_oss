# Xiaomi CPQ IO scheduler (Rust) · 小米 CPQ IO 调度器（Rust）

Xiaomi five-level cpq elevator and blkcg policy based on the stock OS4.0.0.44
module. Rust owns classification, queues, accounting, dispatch,
aging, budgets, merging and configuration. Lunar provides the native elevator
and blkcg registration; CPQ's private layout accesses stay in its audited FFI.
The elevator name/alias is cpq, module alias cpq-iosched. Module mode is for
QEMU comparison; production uses builtin mode.<br>
<sub>小米五级 cpq 电梯与 blkcg 策略，以 OS4.0.0.44 原厂模块为参考。Rust 负责分类、队列、计账、派发、老化、预算、合并和配置。Lunar 提供原生电梯和 blkcg 注册；CPQ 私有布局的访问都留在经过审计的 FFI 里。电梯名 / 别名为 cpq，模块别名为 cpq-iosched。模块模式用于 QEMU 对照，量产使用内建模式。</sub>

An extension can give a task one of the levels through the hooks in
cpq_oem_hooks.h, before the bio and cgroup classification runs. Without one,
every request takes that classification.<br>
<sub>扩展可以通过 cpq_oem_hooks.h 里的钩子给任务指定其中一个级别，先于 bio 和 cgroup 分类生效。没有扩展时，每个请求都走该分类。</sub>

cgroup and cpuset basenames are copied under kernfs_rename_lock (through
kernfs_path_from_node) instead of the stock lockless kn->name read: on r73 a
rename frees the old name without an RCU grace period. A path longer than 255
bytes is truncated by kernfs and its last component is used. The per-request
background check first asks the lunar crate's lockless cache of top-level cpuset
names, which kernfs's directory revision keeps valid across renames, and copies
the name as above only when the cache cannot answer.<br>
<sub>cgroup 和 cpuset 的基本名在 kernfs_rename_lock 下（经 kernfs_path_from_node）拷贝，不用原厂无锁的 kn->name 读取：在 r73 上，改名会不经 RCU 宽限期就释放旧名字。超过 255 字节的路径会被 kernfs 截断，取最后一级。每个请求的后台判断先查 lunar crate 里无锁的顶层 cpuset 名缓存（kernfs 的目录版本号保证它在改名后仍有效），缓存答不了才按上面的方式拷贝名字。</sub>

Safety deviations from spec section 6: configuration and completed counters use
atomic accesses; budget updates retain their lock. Missing policy/name objects
fail safely. Invalid level/plid/last_dir and inconsistent RB/FIFO conditions no
longer BUG or index past the five levels: classification falls back, invalid
merge metadata is rejected, and FIFO selection can recover a missing tree. Exit
statistics use a single snapshot and an atomic global once latch; the stock
message text and the two FIFO warning sites remain. Core drain still governs
request and elevator lifetime, as in mq-deadline. Allocation/registration
failures unwind every acquired resource, including a started extension.<br>
<sub>相对规格第 6 节的安全偏离：配置和完成计数用原子访问；预算更新保留其锁。缺失的 policy / name 对象安全失败。非法的 level / plid / last_dir 以及不一致的 RB / FIFO 状态不再 BUG，也不再越过五级下标：分类回退，非法合并元数据被拒绝，FIFO 选择可以恢复缺失的树。退出统计使用单次快照和原子全局一次性闩；原厂消息文本和两处 FIFO 警告点保留。核心排空仍然决定请求和电梯的生命周期，与 mq-deadline 一致。分配 / 注册失败会回滚所有已获取的资源，包括已启动的扩展。</sub>

Observable stock quirks intentionally retained: device default hides D but keeps
E's low 16 bits; pd initialization can overwrite C; a default write clears
device overrides; permissive scanf input; 32-bit depth multiplication, zero
depth, allocation's unreachable L4 percentage; L0 ignoring its budget; aging
bypassing budgets; and the single over-budget retry, including an empty retry
for a level with only in-flight requests. There are no stock exports.<br>
<sub>有意保留的原厂可观察怪异行为：设备默认值隐藏 D 但保留 E 的低 16 位；pd 初始化可能覆盖 C；默认值写入会清掉设备覆盖；scanf 输入宽松；32 位深度乘法、零深度、分配中不可达的 L4 百分比；L0 无视预算；老化绕过预算；以及单次超预算重试，包括只有在途请求的级别上的空重试。没有原厂导出。</sub>
