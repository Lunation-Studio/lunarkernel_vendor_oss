# oems/xiaomi/mm/unfairmem: Xiaomi scene watermark boost (Rust) · 小米场景水位提升（Rust）

The Rust implementation of Xiaomi's stock android16-6.12 unfairmem module
uses the lunar crate: zone watermarks are an eighth higher for
everyone, lower ones and no slab shrinking for tasks on a scene list that user
space writes. Built in, it replaces the stock module.<br>
<sub>小米原厂 android16-6.12 的 unfairmem 模块由 Rust 和 lunar crate 实现。默认将内存区水位提高八分之一，对用户空间写入的场景列表中的任务使用较低的水位，且不回收 slab。内建时替换原厂模块。</sub>

Deviation from stock: a flag 1 or 2 write of scene_tid packs the list from slot
0 (surfaceflinger PID if set, then up to five nonzero written PIDs). Stock left
slot 0 at 0 and stopped the search there, so the boost never took effect. The
scene_tid read shows the packed list. The list takes sf_pid at the time of the
write, so write scene_tid again after a new sf_pid. Writers are serialized by a
mutex.<br>
<sub>与原厂的差异：scene_tid 写入 flag 1 或 2 时，从 0 号槽开始排列名单（设了 sf_pid 就先放 surfaceflinger 的 PID，再放最多五个写入的非零 PID）。原厂把 0 号槽留成 0 并在那里停止查找，所以提升从没生效。读 scene_tid 显示排好的名单。名单取写入时的 sf_pid，所以换了 sf_pid 后要再写一次 scene_tid。写入方由一个互斥锁串行。</sub>

With core/ctx, every scene_tid write that takes the mutex also mirrors the list
that the hooks match (empty unless the flag is 1 or 2) into the scene hint of
core/ctx: the new list's threads get it first, then the threads of the last
mirror that left the list lose it. The written IDs are looked up in the writer's
PID namespace, the hooks compare initial-namespace TIDs (the same for the
Android writers). A TID without a thread at write time gets the boost but not
the hint until the next write. The hint stays with the thread, the boost with
the TID: a non-leader thread that execs takes over the leader's TID, so until
the next write it has the boost of a listed leader TID but not its hint. It also
keeps the hint of its own listed TID without the boost; a later write cannot
clear it through that old TID, which no longer names a thread, so it stays until
the thread exits, the module unloads, or a write lists the leader TID and a
later one drops it. Unloading clears the hint on every thread.<br>
<sub>有 core/ctx 时，每次拿到互斥锁的 scene_tid 写入还会把钩子匹配的名单（flag 不是 1 或 2 时为空）同步到 core/ctx 的场景提示：新名单的线程先得到提示，然后上次同步里不在新名单的线程失去提示。写入的 ID 在写入方的 PID 命名空间里查，钩子比较的是初始命名空间的 TID（对安卓的写入方两者相同）。写入时没有对应线程的 TID 有提升但没有提示，直到下次写入。提示跟着线程走，提升跟着 TID 走：非主线程 exec 后接过主线程的 TID，所以在下次写入前它有名单里主线程 TID 的提升，但没有其提示。它还保留自己名单里 TID 的提示但没有提升；之后的写入无法通过那个已不指向任何线程的旧 TID 清掉它，所以它一直留到线程退出、模块卸载，或一次写入列出主线程 TID 而之后的写入又去掉它。卸载会清掉所有线程的提示。</sub>

## Interface · 接口

- `/proc/mi_mem_engine/scene_tid`
- `/proc/mi_mem_engine/sf_pid`
