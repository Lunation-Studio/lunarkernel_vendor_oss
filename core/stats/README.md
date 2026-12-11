# core/stats: statistics files and overhead timing · 统计文件与开销计时

Counters of the lunar core and of the features built on it, in one format, and a switch that
turns on timing of their hooks. Remove any line of this feature and the phone behaves the same;
only the data goes away.<br>
<sub>lunar core 及其上各特性的计数，统一一种格式，外加一个打开钩子计时的开关。删掉本特性任何一行，手机行为不变，只少了数据。</sub>

Built in only, off by default. Requires `core/info`, which creates `/sys/kernel/lunar`; with
`core/stats` on, `core/info` must be built in.<br>
<sub>只内建，默认关。依赖 `core/info`（它建 `/sys/kernel/lunar`）；`core/stats` 开着时 `core/info` 必须内建。</sub>

## Interface · 接口

| Path<br><sub>路径</sub> | Mode<br><sub>权限</sub> | Content<br><sub>内容</sub> |
| --- | --- | --- |
| `/sys/kernel/lunar/<subsystem>/<feature>/stats`<br><sub>`/sys/kernel/lunar/<子系统>/<特性>/stats`</sub> | 0400 | one line `<name> <value>` per counter, in declaration order; the value is the sum over all possible CPUs<br><sub>每个计数一行 `<名字> <值>`，按声明顺序；值是所有 possible CPU 之和</sub> |
| `/proc/sys/lunar/core/stats/overhead` | 0644 | `0` (default) or `1`; while `1`, the `<x>_ns` and `<x>_timed` pairs grow<br><sub>`0`（默认）或 `1`；为 `1` 时 `<x>_ns`、`<x>_timed` 计时对才增长</sub> |

Counter and directory names are `[a-z0-9_]{1,31}`. A feature only appends counters, never renames or removes one,
because tools parse the files by name. A timed pair is two adjacent counters: `<x>_ns` sums the
`local_clock()` time spent in `x`, `<x>_timed` counts the samples, so the mean is their quotient.<br>
<sub>计数名和目录名是 `[a-z0-9_]{1,31}`。特性只往末尾加计数，不改名、不删，因为工具按名字解析。计时对是两个相邻计数：`<x>_ns` 累加花在 `x` 上的 `local_clock()` 时间，`<x>_timed` 是样本数，两者相除就是均值。</sub>

## Using it · 用法

C (`<lunar/stats.h>`):<br>
<sub>C（`<lunar/stats.h>`）：</sub>

```c
static DEFINE_PER_CPU(u64[3], my_values);
static const char *const my_names[] = { "events", "event_ns", "event_timed" };
static struct lunar_stats_file my_stats = {
	.names = my_names,
	.nr = ARRAY_SIZE(my_names),
	.values = (u64 __percpu *)&my_values,
};

dir = lunar_stats_dir_get("kernel", "my_feature");
lunar_stats_file_add(dir, &my_stats);

u64 start = lunar_stats_timed_start();
lunar_stats_inc(&my_stats, 0);
lunar_stats_timed_end(&my_stats, 1, start);
```

Rust (`lunar_core::stats`):<br>
<sub>Rust（`lunar_core::stats`）：</sub>

```rust
lunar_core::counters! {
    COUNTERS {
        events,
        event_ns,
        event_timed,
    },
}

let dir = stats::Dir::get(c"kernel", c"my_feature")?;
let file = stats::File::add(&dir, &COUNTERS)?;
let _timed = stats::Timed::start(&COUNTERS.event_ns, &COUNTERS.event_timed);
COUNTERS.events.inc();
```

lunar interfaces take names as `core::ffi::CStr` (the prelude's `CStr`), so write `c"..."`
literals. `Dir::get` returns `EINVAL` for a bad name and `ENOMEM`
when the directory cannot be created; `File::add` returns `EINVAL` for a bad name and `EEXIST`
when the directory has a `stats` file already. A field name is the name of its line in the `stats` file, in the order of the block.<br>
<sub>lunar 接口收的名字是 `core::ffi::CStr`（prelude 的 `CStr`），所以写 `c"..."` 字面量。`Dir::get` 名字不合法返回 `EINVAL`，目录建不出来返回 `ENOMEM`；`File::add` 名字不合法返回 `EINVAL`，目录里已有 `stats` 文件返回 `EEXIST`。字段名就是 `stats` 文件里那一行的名字，顺序与块里一致。</sub>

## Rules · 规则

- Directories are created on first use and removed with their last reference; a `stats` file
  holds a reference on its directory. One `stats` file per directory.<br>
  <sub>目录在第一次使用时建，最后一个引用放掉时删；`stats` 文件持有它所在目录的一个引用。每个目录一个 `stats` 文件。</sub>
- Registration, removal and the sysctl run in process context. Incrementing a counter and the
  timing calls are safe in any context.<br>
  <sub>登记、注销和 sysctl 在进程上下文。计数加一和计时调用在任何上下文都安全。</sub>
- A C file may set `flush`: core/stats calls it in process context at the start of every read,
  before it sums the counters, so the file can bring values that it accumulates lazily up to date
  (core/boost closes the boost periods that are still open). Leave it `NULL` otherwise; Rust files
  (`stats::File::add`) have none.<br>
  <sub>C 的文件可以设 `flush`：core/stats 每次读时先在进程上下文调它，再求和，文件借此把延后累加的值补到最新（core/boost 用它结掉还开着的提权时段）。不用就留 `NULL`；Rust 的文件（`stats::File::add`）没有它。</sub>
- Cost: 8 bytes per counter and CPU; with timing off, one patched jump per timing point.<br>
  <sub>开销：每个计数每 CPU 8 字节；计时关时每个计时点一条被打补丁的跳转。</sub>

## Files · 文件

| File<br><sub>文件</sub> | What<br><sub>内容</sub> |
| --- | --- |
| `include/stats.h` | installed as `<lunar/stats.h>`: directories, files, counters, timing<br><sub>装成 `<lunar/stats.h>`：目录、文件、计数、计时</sub> |
| `stats.c` | directory registry, the `stats` show function, the `overhead` sysctl<br><sub>目录登记、`stats` 的读函数、`overhead` sysctl</sub> |
