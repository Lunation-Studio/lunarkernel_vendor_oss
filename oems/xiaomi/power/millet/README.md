# Xiaomi millet and Binder monitor (Rust) · 小米 millet 与 Binder 监控（Rust）

Rust replacement for the seven Xiaomi millet modules. It follows HyperOS 4
(OS4.0.0.44) on android16-6.12 and HyperOS 3 (OS3.0.305.0.WNACNXM) on
android17-6.18. Native little-endian netlink protocol 31
uses the stock 80-byte request and 144-byte event, including task pointers. Rust
owns the state and policy. Lunar supplies kernel I/O. The generated C glue
provides the shared native exports, callback ABI and static SRCU domains.<br>
<sub>用 Rust 替换小米的七个 millet 模块：android16-6.12 对应 HyperOS 4（OS4.0.0.44），android17-6.18 对应 HyperOS 3（OS3.0.305.0.WNACNXM）。原生小端 netlink 协议 31 使用原厂 80 字节请求和 144 字节事件，包括任务指针。Rust 负责状态和策略，Lunar 提供内核 I/O。生成的 C 胶水提供共用的原生导出、回调 ABI 和静态 SRCU 域。</sub>

build.toml orders built-in device initcalls: core, binder_gki, pkg,
millet_binder, hs, sig, oem_cgroup. All seven share one tristate, preventing
built-in consumers of modular providers. Module mode is for QEMU parity.<br>
<sub>build.toml 规定内建设备 initcall 的顺序：core、binder_gki、pkg、millet_binder、hs、sig、oem_cgroup。七个对象共用一个 tristate，以防内建的使用者依赖模块形态的提供方。模块模式用于 QEMU 一致性对照。</sub>

Intentional safety deviations from stock: copy nonlinear netlink input safely
and reject truncated messages; guard NULL/short receiver payloads and nested
task pointers; return -1 for NULL/invalid outgoing objects instead of crashing;
free skbs on unready monitors; serialize callback publication and drain SRCU
readers on removal; recheck duplicate UID insertions; terminate the one-byte
proc parser (failed get_user still means zero); initialize stats locks once
rather than resetting live locks; serialize blacklist updates and signal
deduplication; acquire live task references with inc_not_zero; publish OEM
callbacks after core slots are ready; roll back failed initialization and
support complete module unload. Binder preset publication is synchronized and
incomplete presets may be completed later; OEM sets are copied consistently and
removal drains SRCU; a NULL allocator input skips the hook with a warning;
stack transactions are captured under the caller-held proc.inner_lock and
accessed/unlocked using the same pointer; bounds-check IPv4 headers, use
retained TCP request listeners on 6.18, and refuse atomic-context busy queries.
Debug user copies are nonfaulting in atomic context (nonresident Parcels can
omit the debug log). Never lower preempt_count to hide an atomic context. The
internal GPL API millet_reset_isfrozen_pinned uses the transaction caller's
target tmp_ref and target.inner_lock without a sleeping global mutex,
preserving native unfreeze and pri=4. Extra atomic counts retain stock's
guards/logs; IRQ-disabled reset calls are refused. See README.md.<br>
<sub>相对原厂有意做的安全偏离：安全地拷贝非线性 netlink 输入并拒绝被截断的消息；保护 NULL / 过短的接收方载荷和嵌套的任务指针；对 NULL / 非法的外发对象返回 -1 而不是崩溃；监控未就绪时释放 skb；串行化回调发布，并在移除时排空 SRCU 读者；重新检查重复的 UID 插入；为单字节 proc 解析器加终止（get_user 失败仍视为零）；统计锁只初始化一次，不再重置存活的锁；串行化黑名单更新和信号去重；用 inc_not_zero 获取存活任务的引用；在核心槽位就绪后才发布 OEM 回调；回滚失败的初始化，并支持完整的模块卸载。Binder 预设的发布是同步的，不完整的预设之后可以补全；OEM 集合被一致地拷贝，移除时排空 SRCU；NULL 的分配器输入会跳过钩子并告警；栈上事务在调用者持有的 proc.inner_lock 下捕获，并用同一个指针访问和解锁；检查 IPv4 头的边界，在 6.18 上使用保留的 TCP 请求监听者，并拒绝原子上下文里的 busy 查询。调试用的用户拷贝在原子上下文里不触发缺页（未驻留的 Parcel 可能没有调试日志）。绝不降低 preempt_count 来掩盖原子上下文。内部 GPL API millet_reset_isfrozen_pinned 使用事务调用者的目标 tmp_ref 和 target.inner_lock，不用会睡眠的全局互斥锁，保留原生的解冻和 pri=4。额外的原子计数保留原厂的保护和日志；关中断时的 reset 调用被拒绝。见 README.md。</sub>

Efficiency deviations: binder events for an unfrozen destination skip the slot 2
dispatch, whose receiver ignores them; the package hooks register only at
LOCAL_IN, because the stock LOCAL_OUT hooks accept every packet unchanged; and
the one-shot UID lookup skips its lock while the table is empty.<br>
<sub>效率偏离：目标未冻结的 binder 事件跳过槽位 2 的派发（其接收方本来就忽略它们）；包钩子只注册在 LOCAL_IN，因为原厂的 LOCAL_OUT 钩子对所有包原样放行；一次性 UID 查找在表为空时跳过加锁。</sub>

Observable quirks deliberately retained: header nlmsg_pid is the reply port;
stock monitor routing, partial registration failure, zero-return statistics
(except binder events for an unfrozen destination, which are not dispatched and
so add no slot 2 runtime), 128-key display cap, zero blacklist slots, one-shot
consumption before a failed send, TGID deduplication before sending, and the
unsigned UID boundaries. On 6.18 the persistent and one-shot UID tables have 74
and 64 slots. Command 3 resets both tables, the blacklists and the enable flag.
The 6.18 allocator emits the HyperOS 3 low async space warning. OEM cgroup
policy remains private. The kept r66 kernel has no pre-attach freezer hook
available to modules.<br>
<sub>有意保留的可观察怪异行为：头里的 nlmsg_pid 是回复端口；原厂的监控路由、部分注册失败、返回零的统计（目标未冻结的 binder 事件除外，它们不被派发，所以不增加槽位 2 的运行时间）、128 个键的显示上限、零个黑名单槽位、发送失败前就已消费的一次性项、发送前的 TGID 去重，以及无符号的 UID 边界。在 6.18 上，持久和一次性 UID 表分别有 74 和 64 个槽位。命令 3 重置两张表、黑名单和启用标志。6.18 的分配器会发出 HyperOS 3 的 low async space 警告。OEM cgroup 策略保持私有。保留的 r66 内核没有模块可用的 attach 之前的冻结钩子。</sub>

The native exports, including binder_warn_ahead_space, core_uid_hash_clear,
core_uid_hash_show, uid_rec_hash_find and millet_sig, retain the main symbol set
on both branches. Shared glue uses the UID functions to access the HyperOS 3
persistent array in place of the stock core_uid_rec data export.
oem_unregister_binder_hook is a new GPL teardown API for millet_binder;
millet_remove_hooks removes only a failed registrant's own partial writes. Rust
printk macros add the object name, as in the accepted MM rewrites; message
bodies retain stock spelling, whitespace and missing newlines.<br>
<sub>原生导出，包括 binder_warn_ahead_space、core_uid_hash_clear、core_uid_hash_show、uid_rec_hash_find 和 millet_sig，在两个分支上保持主要符号集。共用胶水用 UID 函数在原位访问 HyperOS 3 的持久数组，取代原厂的 core_uid_rec 数据导出。oem_unregister_binder_hook 是新增的 GPL 拆除 API，供 millet_binder 使用；millet_remove_hooks 只移除注册失败者自己的部分写入。Rust 的 printk 宏会加上对象名，与已通过的 MM 重写一致；消息正文保留原厂的拼写、空白和缺失的换行。</sub>

The seven objects follow stock millet on HyperOS 4 (OS4.0.0.44, arm64
android16-6.12 r73) and HyperOS 3 (OS3.0.305.0.WNACNXM, arm64 android17-6.18
r66). `common::ffi::STOCK_OS3` selects the HyperOS 3 behaviour and equals
`common::ffi::KERNEL_6_18`. The objects share the
`LUNAR_XIAOMI_POWER_MILLET` tristate. Equal-level built-in initcalls follow the
explicit object order in build.toml: core, binder_gki, pkg, millet_binder,
hs, sig, oem_cgroup. The module dependencies enforce the same partial order
for `.ko` files, except for oem_cgroup: it uses nothing of the other objects, so
its `.ko` depends on none of them. Core's five standard parameters retain the stock object's
name, types, modes and sysfs paths. There is no extra freeze/thaw proc API.<br>
<sub>这七个对象对应 arm64 android16-6.12 r73 上的 HyperOS 4 原厂 millet（OS4.0.0.44）和 arm64 android17-6.18 r66 上的 HyperOS 3 原厂 millet（OS3.0.305.0.WNACNXM）。`common::ffi::STOCK_OS3` 选择 HyperOS 3 的行为，其值等于 `common::ffi::KERNEL_6_18`。它们共用 `LUNAR_XIAOMI_POWER_MILLET` tristate。同级的内建 initcall 遵循 build.toml 里显式的对象顺序：core、binder_gki、pkg、millet_binder、hs、sig、oem_cgroup。模块依赖对 `.ko` 文件强制同样的偏序，oem_cgroup 除外：它不使用其他对象的任何东西，所以它的 `.ko` 不依赖它们。core 的五个标准参数保留原厂对象的名字、类型、权限和 sysfs 路径。没有额外的冻结 / 解冻 proc API。</sub>

The FFI boundaries hold every unsafe Rust boundary: `common/ffi/` the native
wire and cross-object structures that several objects share, and each
object's own `<object>/ffi/` its part. `common/abi.h` keeps the native C
layout, which `common/ffi/layout.rs` mirrors. Each object with glue declares its
entries in its own header (`millet_core/ffi/main.h`, `binder_gki/ffi/binder.h`
and so on), which also includes the kernel headers that the export CRCs were
computed with. The input `common/ffi/bindings.h` includes the object headers so
bindgen sees the glue prototypes. The indirect callers are selected by name in
`build.toml`. Bindgen reads the pinned ACK Binder header through
`common/ffi/binder_private.h`, so the r73 and r66 layouts come
from that header; Rust asserts only that the list links it casts to their owner
are first fields. Bindgen also supplies the version selector from
`LINUX_VERSION_CODE`. `common/ffi/ffi_bindings.rs` exists only in the staged build tree. The
freezing predicate is `freezing(task) || cgroup-freeze-request ||
cgroup_task_frozen(task)`, with the kernel-thread exclusion only in the
middle term. It deliberately does not add TASK_FROZEN. Task `frozen` is the
bitfield read by the stock final test; cgroup freeze uses CGRP_FREEZE.<br>
<sub>FFI 边界集中了所有 unsafe 的 Rust 边界：`common/ffi/` 放多个对象共用的原生线路结构和跨对象结构，每个对象自己的 `<object>/ffi/` 放它那一部分。`common/abi.h` 保留原生 C 布局，`common/ffi/layout.rs` 是它的 Rust 镜像。每个有胶水的对象在自己的头里声明它的入口（`millet_core/ffi/main.h`、`binder_gki/ffi/binder.h` 等），该头也包含计算导出 CRC 时用的内核头文件。输入 `common/ffi/bindings.h` 包含各对象的头，这样 bindgen 能看到胶水原型。间接调用者在 `build.toml` 里按名字选择。Bindgen 通过 `common/ffi/binder_private.h` 读取固定版本的 ACK Binder 头，所以 r73 和 r66 的布局都来自该头；Rust 只断言它转换成所属结构的链表链接是第一个字段。Bindgen 还从 `LINUX_VERSION_CODE` 提供版本选择器。`common/ffi/ffi_bindings.rs` 只存在于暂存的构建树里。冻结判断式是 `freezing(task) || cgroup-freeze-request || cgroup_task_frozen(task)`，内核线程排除只作用在中间一项。它有意不加入 TASK_FROZEN。任务的 `frozen` 是原厂最终检查所读的位域；cgroup 冻结使用 CGRP_FREEZE。</sub>

Rust owns the routing, callback sets, statistics, parameters and policy.
Lunar owns netlink and netfilter registration, borrowed packet views,
procfs and freezer access. The object glue that the build tool derives from
the Rust sources and the `ffi/` headers generates the stock exports, typed kCFI
entries and calls, and static SRCU domains.
Each generated C leaf links into its owning object in the original order.
The headers under the `ffi/` directories contain the private declarations and layout checks.
The export and kCFI inventories come from the unmodified module build at
vendor `740735c`. Logs retain the stock message bodies.<br>
<sub>Rust 负责路由、回调集合、统计、参数和策略。Lunar 负责 netlink 和 netfilter 的注册、借用的包视图、procfs 和冻结器访问。构建工具从 Rust 源码和 `ffi/` 头派生出的对象胶水，生成原厂导出、带类型的 kCFI 入口和调用，以及静态 SRCU 域。每个生成的 C 叶子按原顺序链接进它所属的对象。`ffi/` 目录下的头包含私有声明和布局检查。导出和 kCFI 清单来自 vendor `740735c` 上未修改的模块构建。日志保留原厂的消息正文。</sub>

Core callback pointers are snapshotted under a short irqsave spinlock, then
called under SRCU, which permits process-context receivers to sleep. Removal
clears publication first and waits for readers. Never unregister a table
from inside its own callback. Stock partial-registration semantics remain:
an init/recv pointer accepted before a later duplicate still takes effect.
The new internal GPL `millet_remove_hooks` rolls back only the failing
provider's pointers before failed module initialization releases its code.
`oem_unregister_binder_hook` similarly removes an owned OEM set and drains
callers, even after a subsequent registration has overwritten the set.<br>
<sub>核心的回调指针在一把短的 irqsave 自旋锁下取快照，再在 SRCU 下调用，这允许进程上下文的接收方睡眠。移除时先清除发布，再等待读者。绝不要在表自己的回调里注销这张表。原厂的部分注册语义保留：后面出现重复之前已被接受的 init / recv 指针仍然生效。新增的内部 GPL `millet_remove_hooks` 只回滚失败提供方自己的指针，然后失败的模块初始化才释放它的代码。`oem_unregister_binder_hook` 同样移除自己持有的 OEM 集合并排空调用者，即使之后的注册已经覆盖了该集合。</sub>

The safety deviations are also listed in the manifest. Missing monitor
readiness frees its skb; invalid outgoing pointers/owner return -1 instead
of faulting. The receive path checks actual/declaration lengths and copies
nonlinear skb data safely while retaining the credential check and header
pid routing. Endpoint teardown unpublishes and drains sends and receive
callbacks before releasing the socket. Stats locks initialize once instead
of being reset while live.
Three shortcuts preserve the result. Binder events for an unfrozen
destination skip slot 2 and contribute no slot 2 `millet_stat` runtime.
The package hooks register only at LOCAL_IN because the stock LOCAL_OUT
hooks accept every packet unchanged. The one-shot UID lookup skips its lock
while the table is empty.
The 6.18 package hook requires the request to retain its listener. The 6.12
path keeps the legacy lookup. The borrowed BPF-prefetched syncookie listener's
lifetime after NFQUEUE reinjection remains an open issue on 6.12.
The 6.18 persistent and one-shot UID tables have 74 and 64 slots. Command 3
clears both tables, both blacklists, and `freezebinder_enable`. The 6.18
`millet_stat` omits the one-shot UID listing. The 6.12 path uses the two stock
hash tables and clears only the one-shot table on command 3.
UID insertion rechecks after allocation. Hash locks protect walks and
unlinking. Free entries and emit seq output after unlocking. Stat's
one-byte parser is bounded; a failed get_user still means zero and writes
still return count. Blacklist updates and consecutive-TGID suppression are
serialized without changing zero-slot comparisons, failed-send consumption,
or PID reuse behavior. OEM publication occurs after both core slots are
ready. All failure paths and unload paths remove callbacks and kernel I/O.<br>
<sub>安全偏离也列在 manifest 里。监控未就绪时释放它的 skb；非法的外发指针 / 所有者返回 -1 而不是出错。接收路径检查实际长度和声明长度，安全地拷贝非线性 skb 数据，同时保留凭据检查和按头 pid 的路由。端点拆除先取消发布并排空发送和接收回调，再释放 socket。统计锁只初始化一次，不在存活时被重置。三处简化不改变结果。目标未冻结的 binder 事件跳过槽位 2，不计入该槽位的 `millet_stat` 运行时间。包钩子只注册在 LOCAL_IN，因为原厂的 LOCAL_OUT 钩子对所有包原样放行。一次性 UID 查找在表为空时跳过加锁。6.18 的包钩子要求请求保留它的监听者；6.12 的路径沿用旧的查找。BPF 预取的 syncookie 监听者（借用的）在 NFQUEUE 重新注入之后的生命周期，在 6.12 上仍是未解决的问题。6.18 的持久和一次性 UID 表分别有 74 和 64 个槽位。命令 3 清除两张表、两个黑名单和 `freezebinder_enable`。6.18 的 `millet_stat` 不列一次性 UID。6.12 的路径使用原厂的两张哈希表，命令 3 只清一次性表。UID 插入在分配之后重新检查。哈希锁保护遍历和摘链。解锁后再释放和输出 seq 内容。stat 的单字节解析器有边界；get_user 失败仍视为零，写入仍返回 count。黑名单更新和连续 TGID 抑制被串行化，不改变零槽位比较、失败发送的消费或 PID 复用行为。OEM 发布发生在两个核心槽位都就绪之后。所有失败路径和卸载路径都会移除回调和内核 I/O。</sub>

Binder preset pairs are synchronized, and an incomplete preset can be
completed later. OEM callbacks use consistent snapshots under SRCU. A NULL
free-space pointer skips Alloc with a warning. Wait captures its transaction under the
source proc's caller-held inner_lock, locks that same transaction, retains
its target task and captures flags/code before releasing the transaction
lock. The OEM callback runs while the caller still holds inner_lock. Query follows
the same global mutex -> inner_lock -> transaction.lock order and keeps
stock's need_reply carry across work/threads. It returns one aggregate
BUSY/IDLE notification for the requested UID, with current's identity.<br>
<sub>Binder 预设对是同步的，不完整的预设之后可以补全。OEM 回调在 SRCU 下使用一致的快照。Alloc 遇到 NULL 的空闲空间指针时跳过钩子并告警。Wait 在来源 proc 的调用者持有的 inner_lock 下捕获它的事务，锁住同一个事务，保留它的目标任务，并在释放事务锁之前捕获 flags / code。OEM 回调运行时调用者仍持有 inner_lock。Query 遵循同样的 全局互斥锁 -> inner_lock -> transaction.lock 顺序，并保持原厂跨 work / 线程的 need_reply 传递。它以 current 的身份，为请求的 UID 返回一条汇总的 BUSY / IDLE 通知。</sub>

Native reset changes only is_frozen, as stock does. It does not thaw a
cgroup, wake a task, or alter other Binder accounting. The rewrite never
decrements preempt_count by hand. The internal GPL API
millet_reset_isfrozen_pinned uses the target's existing tmp_ref pin and
inner_lock to preserve native unfreeze and pri=4 from the transaction hook.
It needs no sleeping global mutex because it never traverses the process
list. Additional preempt/interrupt counts retain stock's refusal and logs;
IRQ-disabled callers are also refused. The stock reset_isfrozen export
retains its process-context mutex path and remains available to the harness.
Debug user copies use a nonfaulting copy in atomic context; a nonresident
debug Parcel can therefore produce no log.<br>
<sub>原生 reset 与原厂一样只改 is_frozen。它不解冻 cgroup、不唤醒任务，也不改其他 Binder 计账。重写版绝不手工递减 preempt_count。内部 GPL API millet_reset_isfrozen_pinned 使用目标已有的 tmp_ref 固定和 inner_lock，以便从事务钩子保留原生的解冻和 pri=4。它不需要会睡眠的全局互斥锁，因为从不遍历进程链表。额外的 preempt / 中断计数保留原厂的拒绝和日志；关中断的调用者同样被拒绝。原厂的 reset_isfrozen 导出保留它在进程上下文里持互斥锁的路径，并仍可供测试夹具使用。调试用的用户拷贝在原子上下文里使用不触发缺页的拷贝，因此未驻留的调试 Parcel 可能没有日志。</sub>

Hook contracts were checked against the pinned r73 kernel commit
`162041188e96`: binder_wait_for_work holds proc.inner_lock across the hook;
the reply hook follows the target inner unlock with a target tmp_ref held;
the transaction hook holds a target tmp_ref and precedes the source inner
lock; preset precedes the global process-list mutex; the allocator hook holds
the allocator wrapper mutex; and the signal hook precedes lock_task_sighand.
tracepoint.h disables preemption around callbacks. Binder's native frozen
byte is protected by inner_lock. The kept r66 headers provide the same six
vendor hook prototypes. The allocation hook also emits the HyperOS 3 low async
space warning. Its diagnostic path reads allocator-owned fields. The stock
per-transaction walk needs a lifetime guarantee for `buffer->transaction`
outside the allocator mutex.<br>
<sub>钩子约定已对照固定的 r73 内核提交 `162041188e96` 核对：binder_wait_for_work 在钩子期间持有 proc.inner_lock；reply 钩子在目标 inner 解锁之后、持有目标 tmp_ref 时运行；transaction 钩子持有目标 tmp_ref，并先于来源 inner 锁；preset 先于全局进程链表互斥锁；分配器钩子持有分配器包装的互斥锁；signal 钩子先于 lock_task_sighand。tracepoint.h 在回调周围关闭抢占。Binder 原生的 frozen 字节由 inner_lock 保护。保留的 r66 头提供相同的六个厂商钩子原型。分配钩子也会发出 HyperOS 3 的 low async space 警告，其诊断路径读取分配器所有的字段。原厂的逐事务遍历需要在分配器互斥锁之外对 `buffer->transaction` 有生命周期保证。</sub>

The generated glue keeps the same native symbol set for both branches.
`abi/expected-exports.symvers` records r73 and `abi/expected-exports.android17-6.18.symvers`
records the r66 external module audit. The branch-specific UID tables use the
shared UID function exports. The HyperOS 3 raw `core_uid_rec` export requires
branch-specific glue entries. The OEM cgroup table stays private on both
branches. HyperOS 3 installs legacy freezer callbacks, which require a
pre-migration veto interface to reproduce on r66.<br>
<sub>生成的胶水在两个分支上保持相同的原生符号集。`abi/expected-exports.symvers` 记录 r73，`abi/expected-exports.android17-6.18.symvers` 记录 r66 的外部模块审计。分支专属的 UID 表使用共用的 UID 函数导出。HyperOS 3 原始的 `core_uid_rec` 导出需要分支专属的胶水条目。OEM cgroup 表在两个分支上都保持私有。HyperOS 3 安装旧的冻结器回调，在 r66 上复现它们需要一个迁移前的否决接口。</sub>

## Interface · 接口

- `/sys/module/millet_core/parameters/millet_debug`
- `/sys/module/millet_core/parameters/frozen_uid_min`
- `/sys/module/millet_core/parameters/binder_warn_ahead_space`
- `/sys/module/millet_core/parameters/millet_freeze_switch`
- `/sys/module/millet_core/parameters/millet_binder_switch`
- Netlink: NETLINK_MILLET (31)<br>
  <sub>Netlink：NETLINK_MILLET (31)</sub>
