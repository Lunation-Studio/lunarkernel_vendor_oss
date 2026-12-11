# core/ext: extension areas · 扩展区

Per-task, per-process and per-CPU state of LunarKernel features, kept next to the kernel
objects instead of in vendor slots or lookup tables.<br>
<sub>LunarKernel 特性按任务、按进程、按 CPU 的私有状态，放在内核对象旁边，不占厂商槽，也不用外部查找表。</sub>

| Area<br><sub>区</sub> | Object<br><sub>对象</sub> | Where<br><sub>位置</sub> | Lives as long as<br><sub>有效期</sub> |
| --- | --- | --- | --- |
| `task` | `task_struct` | after the vendor area of the dynamically sized task structure<br><sub>动态大小 task 结构体的厂商区之后</sub> | the task structure<br><sub>和 task 结构体相同</sub> |
| `signal` | `signal_struct` (one per process)<br><sub>`signal_struct`（每进程一个）</sub> | after the end of the structure<br><sub>结构体末尾之后</sub> | the process's `signal_struct`, which outlives every task pointing to it<br><sub>和进程的 `signal_struct` 相同，比指向它的任何任务都长</sub> |
| `rq` | each CPU<br><sub>每个 CPU</sub> | one per-CPU block of this feature, not inside `struct rq`<br><sub>本特性自己的 per-CPU 块，不在 `struct rq` 里</sub> | forever<br><sub>永久</sub> |

No structure type changes, so the KMI and the symbol CRCs stay as they are: only the
`task_struct` and `signal_cache` slab objects grow. `arch_task_struct_size` keeps its stock
value, so vendor code that sizes its own area from it is unaffected. With no area declared the
objects keep their stock size and the hooks do nothing. The only new exports are GPL-only
symbols of `core/ext` itself (the area offset, the area of `init_task`, the per-CPU block and
four out-of-line accessors).<br>
<sub>不改任何结构体类型，KMI 和符号 CRC 不变：只加长 `task_struct` 和 `signal_cache` 两个 slab 的对象。`arch_task_struct_size` 保持原值，按它算厂商区的厂商代码不受影响。没有任何声明时对象大小和原版一样，钩子什么都不做。新增的导出只有 `core/ext` 自己的 GPL 符号（区偏移、`init_task` 的区、per-CPU 块和四个非内联访问函数）。</sub>

## Declaring an area · 声明

In the feature's `manifest.toml` (the build tool adds `core/ext` to `relations.requires`):<br>
<sub>在特性的 `manifest.toml` 里写（构建工具会把 `core/ext` 加进 `relations.requires`）：</sub>

```toml
[ext]
task = {
  size = 16,
  align = 8,
  fork = true,
}
```

`size` is 1 to 256 bytes, `align` a power of two up to 64 (default 8). Callbacks (`fork`,
`exec`, `free` for `task` and `signal`) are allowed only for features that are built in.
`owned = true` in `task` says that the area starts with the pointer of a heap value that each
task owns (the `owned` field of the Rust `task_ext!`, which must be declared exactly then). It
is part of the layout hash; a module-mode feature with it must have exactly one module object,
and that module is refused at load when it has an exit. The build lays out the areas of all selected features, generates `<lunar/ext_layout.h>` and the
lunar crate's `ext/layout`, and tells each declaring feature its own name, so that it reaches
only its own area.<br>
<sub>`size` 1～256 字节，`align` 为不超过 64 的 2 的幂（默认 8）。回调（`task` 和 `signal` 的 `fork`、`exec`、`free`）只允许内建特性用。`task` 里写 `owned = true` 表示这个区以一个指针开头，指向每个任务各自拥有的堆上的值（Rust `task_ext!` 的 `owned` 字段，两边必须同时声明）。它计入布局哈希；模块形态的特性带它时只能有一个模块对象，而且这个模块有 exit 时加载会被拒绝。构建工具排出所有选中特性的布局，生成 `<lunar/ext_layout.h>` 和 lunar crate 的 `ext/layout`，并把特性自己的名字告诉编译器，所以特性只能拿到自己的区。</sub>

## Using it · 用法

Rust (`lunar_core::ext`):<br>
<sub>Rust（`lunar_core::ext`）：</sub>

```rust
lunar_core::task_ext! {
    /// Per-task state of this feature.
    pub struct TaskState {
        pub wakeups: AtomicU64,
    }
}

TaskState::of(task).wakeups.fetch_add(1, Ordering::Relaxed);
```

C (`<lunar/ext.h>`):<br>
<sub>C（`<lunar/ext.h>`）：</sub>

```c
struct task_state {
	atomic64_t wakeups;
};

atomic64_inc(&lunar_task_ext(p, struct task_state)->wakeups);
```

Rust fields must be atomics or arrays of them. The size and alignment of the type are checked
against the declaration at compile time on both sides.<br>
<sub>Rust 字段只能是原子量或原子量数组。两边都在编译期按声明检查类型的大小和对齐。</sub>

## Rules · 规则

- Every area is zero when its object is created. A module's areas are zeroed again in all live
  tasks, processes and CPUs before the module's init and after its exit. A task that was already
  reaped but is still referenced may keep values from an earlier load of the module.<br>
  <sub>每个区在对象创建时都是零。模块的区在模块 init 之前和 exit 之后，会在所有在世任务、进程和 CPU 上再清零一次。已经回收、但仍被引用的任务可能留着模块上一次载入时的值。</sub>
- `task_fork` runs in `copy_process()` right after the task structure is copied, before the rest
  of the child is set up (its `->signal` still points to the parent's). It also runs for the idle
  tasks and kernel threads created before the feature's initcall. Touch nothing but the areas.<br>
  <sub>`task_fork` 在 `copy_process()` 里 task 结构体复制完后马上调用，这时子任务其余部分还没建好（`->signal` 仍指向父进程的）。在特性 initcall 之前建立的 idle 任务和内核线程也会调到它。只能碰扩展区本身。</sub>
- `task_free` and `signal_free` may run in any context, hard interrupts and scheduler locks included, so they may only do atomic operations. No callback may sleep.<br>
  <sub>`task_free` 和 `signal_free` 可能在任何上下文里跑，包括硬中断和持调度器锁时，所以只能做原子操作。所有回调都不能睡眠。</sub>
- The layout is part of vmlinux. A module records the layout hash in `.modinfo` (`lunar_ext`),
  and the module loader refuses a module built for another layout. A module whose task area is
  `owned` is also refused when it has an exit (`EPERM`): its tasks' values must outlive it.<br>
  <sub>布局是 vmlinux 的一部分。模块在 `.modinfo` 里记布局哈希（`lunar_ext`），模块加载器拒绝按别的布局编的模块。任务区声明了 `owned` 的模块如果有 exit，加载也会被拒绝（`EPERM`）：它的任务的值要比模块活得久。</sub>
- The boot log has one line with the sizes and the hash: `lunar: ext task <size>@<offset> ...`.<br>
  <sub>启动日志有一行尺寸和哈希：`lunar: ext task <size>@<offset> ...`。</sub>

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `include/ext.h` | installed as `<lunar/ext.h>`: accessors, callback names, the entry points of the patches<br><sub>装成 `<lunar/ext.h>`：访问器、回调名、补丁调用的入口</sub> |
| `ext.c` | the areas of `init_task` and the run queues, the entry points, module-load zeroing, the layout check<br><sub>`init_task` 和 run queue 的区、入口函数、模块载入清零、布局检查</sub> |
| `patches/<branch>/` | `kernel/fork.c`, `fs/exec.c`, `init/init_task.c`, `kernel/module/main.c`<br><sub>`kernel/fork.c`、`fs/exec.c`、`init/init_task.c`、`kernel/module/main.c`</sub> |
