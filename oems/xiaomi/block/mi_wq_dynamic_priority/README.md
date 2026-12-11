# Xiaomi block workqueue dynamic priority (Rust) · 小米块设备工作队列动态优先级（Rust）

Immediate realtime blk-mq work is redirected to mikblockd. Private WQ bit14
selects virtual nice -1000, FIFO-low workers and user nice -20. An ARM64
alloc_workqueue kprobe replaces flags for raw kverityd/loop format prefixes,
independent of /proc/mikblockd_enable. Bit14 is unused in ACK r73.<br>
<sub>立即执行的实时 blk-mq 工作被转交给 mikblockd。私有 WQ bit14 选择虚拟 nice -1000、FIFO-low 工作线程和用户 nice -20。ARM64 的 alloc_workqueue kprobe 会替换 raw kverityd / loop 格式前缀的 flags，与 /proc/mikblockd_enable 无关。bit14 在 ACK r73 中未使用。</sub>

Safety deviations: writes of at least 64 bytes return EINVAL after the stock
copy-from-user step instead of taking a bounds trap. Normal hooks detach with
reader synchronization; failures roll back live resources and null handles.
Resources and attrs are prepared before permanent restricted hook registration.
The first RVH is the last error that can escape init; later RVH/apply failures
leave a pinned, disabled module and are logged. Successful modules cannot
unload. The preallocated queue receives the stock attrs once the worker RVH
exists, rather than allocating after irreversible hooks. The private workqueue
view follows the supplied ACK r73 definition, with its real configuration
guards; no exported type or hook is changed.<br>
<sub>安全偏离：写入至少 64 字节时，在原厂 copy-from-user 步骤之后返回 EINVAL，而不是触发边界陷阱。普通钩子随读者同步一起摘除；失败时回滚存活资源并把句柄置空。资源和属性在永久性的受限钩子注册之前准备好。第一个 RVH 是 init 里最后一个可能向外返回的错误；之后的 RVH / 应用失败会留下一个被固定、被禁用的模块并记日志。成功的模块不能卸载。预分配的队列在 worker RVH 存在后就收到原厂属性，而不是在不可逆钩子之后再分配。私有工作队列视图沿用所提供的 ACK r73 定义及其真实的配置保护；不改变任何导出的类型或钩子。</sub>
