# lunar hooks · lunar 钩子

When a feature cannot find the attachment point it needs among the exported symbols and vendor hook interfaces in stock GKI, add a hook in LunarKernel. The `core/hooks` feature (this directory) implements the hooks and can only be built in. This document describes the conventions.<br>
<sub>当特性在原版 GKI 的导出符号和 vendor hook 里找不到需要的挂点时，在 LunarKernel 里自己加钩子。钩子的代码是特性 `core/hooks`（本目录，只能内建），这里写约定。</sub>

## How hooks work · 机制

Reuse the Android vendor hook mechanism directly.<br>
<sub>直接复用 Android vendor hook：</sub>

- `DECLARE_HOOK` allows multiple handlers.<br>
  <sub>`DECLARE_HOOK`：可以挂多个处理函数；</sub>
- `DECLARE_RESTRICTED_HOOK` allows at most two handlers, called in the order they attached. Once attached, a handler cannot be detached. A handler of a hook that has an output saying whether the call was taken leaves a taken call alone.<br>
  <sub>`DECLARE_RESTRICTED_HOOK`：最多挂两个处理函数，按挂上的顺序调用，挂上后不能卸载。钩子有“是否已接下”这类输出时，处理函数不碰已被接下的调用。</sub>

Both use tracepoints and have almost no overhead when no handler is attached. This mechanism is available from 5.10 through 6.18 (`include/trace/hooks/vendor_hooks.h`).<br>
<sub>两者都基于 tracepoint，没挂处理函数时开销几乎为零。5.10 到 6.18 都有这套机制（`include/trace/hooks/vendor_hooks.h`）。</sub>

## Naming · 命名

- `lunar_vh_<subsystem>_<event>` names a regular hook, for example, `lunar_vh_sched_tick`.<br>
  <sub>`lunar_vh_<子系统>_<事件>`：普通钩子，例如 `lunar_vh_sched_tick`；</sub>
- `lunar_rvh_<subsystem>_<event>` names a restricted hook.<br>
  <sub>`lunar_rvh_<子系统>_<事件>`：受限钩子。</sub>

## Components · 组成

```
core/hooks/
  manifest.toml                 Built-in only, all branches; [integrate] headers and patches
  config.toml                   LUNAR_CORE_HOOKS (bool, depends on ANDROID_VENDOR_HOOKS); Kconfig is generated
  build.toml                    Object lunar_hooks from hooks.c; the Makefile is generated
  include/lunar.h               All hook declarations, shared by all branches and sources
  hooks.c                       CREATE_TRACE_POINTS and EXPORT_TRACEPOINT_SYMBOL_GPL
  patches/<source ID>/          Patches that insert call sites in the kernel. Look up by source ID first.
  patches/<branch>/             Look up by KMI branch if no patches exist for the source ID.
```

The build applies every patch in the matching directory; `manifest.toml` does not list them.<br>
<sub>构建会打上对应目录里的全部补丁，`manifest.toml` 里不用列。</sub>

- The `headers` table in `[integrate]` of `manifest.toml` installs `include/lunar.h` as `include/trace/hooks/lunar.h` in the kernel tree. Both call-site patches and features use `#include <trace/hooks/lunar.h>`.<br>
  <sub>头文件位置：`manifest.toml` 里 `[integrate]` 的 `headers` 把 `include/lunar.h` 装进内核树的 `include/trace/hooks/lunar.h`，调用点补丁和特性都 `#include <trace/hooks/lunar.h>`。</sub>
- All source trees share one set of declarations. Only the call-site patches vary by source tree.<br>
  <sub>声明只有一份；只有调用点补丁按源码树不同。</sub>
- Like Android's own hook headers, this header has **no** overall include guard (the trace header is read twice when `CREATE_TRACE_POINTS` is defined). The only guard is `!defined(_TRACE_HOOK_LUNAR_H) || defined(TRACE_HEADER_MULTI_READ)`.<br>
  <sub>头文件和 Android 自己的钩子头一样**没有**整体的 include 保护（trace 头在 `CREATE_TRACE_POINTS` 下会被读两遍），只保留 `!defined(_TRACE_HOOK_LUNAR_H) || defined(TRACE_HEADER_MULTI_READ)` 这一层。</sub>

## Versioning and compatibility · 版本与兼容

- Hook names and prototypes are fixed once released. **Only add new hooks**. This amounts to a small KMI of our own.<br>
  <sub>钩子的名字和原型一旦发布就不再修改，**只追加**。这相当于我们自己的一个小 KMI。</sub>
- `lunar.h` defines `LUNAR_HOOKS_API` (currently `2`). Increment it by one for each batch of hooks added.<br>
  <sub>`lunar.h` 里定义 `LUNAR_HOOKS_API`（现在是 `2`），每追加一批钩子加一。</sub>
- Features use `IS_ENABLED(CONFIG_LUNAR_CORE_HOOKS)` to check whether hooks are available and `LUNAR_HOOKS_API` to check whether the hooks they need are present. If a required hook is missing, the feature must fall back by disabling the affected functionality and must still compile.<br>
  <sub>特性用 `IS_ENABLED(CONFIG_LUNAR_CORE_HOOKS)` 判断钩子是否存在，用 `LUNAR_HOOKS_API` 判断有没有需要的钩子，没有就降级（关闭相关功能），不能编译失败。</sub>

## Adding a hook · 怎么加一个钩子

1. Append the declaration after `#define LUNAR_HOOKS_API` in `core/hooks/include/lunar.h` and increment `LUNAR_HOOKS_API` by one.<br>
   <sub>在 `core/hooks/include/lunar.h` 的 `#define LUNAR_HOOKS_API` 之后追加声明，并把 `LUNAR_HOOKS_API` 加一：</sub>

   ```c
   struct task_struct;
   DECLARE_HOOK(lunar_vh_sched_tick,
   	TP_PROTO(struct task_struct *p),
   	TP_ARGS(p));
   ```

2. If a feature loaded as a module needs the hook, append `EXPORT_TRACEPOINT_SYMBOL_GPL(lunar_vh_sched_tick);` to `core/hooks/hooks.c`.<br>
   <sub>需要给以模块形式加载的特性使用时，在 `core/hooks/hooks.c` 追加 `EXPORT_TRACEPOINT_SYMBOL_GPL(lunar_vh_sched_tick);`。</sub>
3. Insert the call site in the kernel with a patch that changes only `.c` files. Add `trace_lunar_vh_sched_tick(p);` at the call site and `#include <trace/hooks/lunar.h>` at the top of the file. Put the patch in `core/hooks/patches/<source ID or branch>/`, one copy per branch that needs the hook, for example `patches/android14-6.1/0001-sched-add-lunar_vh_sched_tick.patch`.<br>
   <sub>在内核里插入调用点：写一个只改 `.c` 的补丁，调用点写 `trace_lunar_vh_sched_tick(p);`，文件开头 `#include <trace/hooks/lunar.h>`。补丁放进 `core/hooks/patches/<源 id 或分支>/`，每个要用这个钩子的分支放一份，例如 `patches/android14-6.1/0001-sched-add-lunar_vh_sched_tick.patch`。</sub>

4. Build with `lunar build … --vendor-dir`. The KMI check should report only added symbols.<br>
   <sub>用 `lunar build … --vendor-dir` 构建，KMI 检查里应该只看到新增符号。</sub>

## Hooks · 现有钩子

| API | Hook<br><sub>钩子</sub> | Call site<br><sub>调用点</sub> | Branches<br><sub>分支</sub> | Exported<br><sub>导出</sub> |
|---|---|---|---|---|
| 2 | `lunar_rvh_swap_write_direct` | `swap_writepage_bdev_sync()` in `mm/page_io.c` | android16-6.12, android17-6.18 | No (`mm/memcomp` is built in)<br><sub>否（`mm/memcomp` 是内建的）</sub> |

`lunar_rvh_swap_write_direct` lets a synchronous swap device store a folio without a bio, the write half of `android_rvh_swap_read_folio_bdev_sync`. `include/lunar.h` documents its contract.<br>
<sub>`lunar_rvh_swap_write_direct` 让同步 swap 设备不经 bio 存页，相当于 `android_rvh_swap_read_folio_bdev_sync` 的写端；约定写在 `include/lunar.h`。</sub>

## Impact on GKI KMI · 对 GKI KMI 的影响

- The only additions are exported tracepoint symbols. Call-site patches change only `.c` files and leave public structures and existing vendor hook interfaces untouched.<br>
  <sub>只新增导出的 tracepoint 符号；调用点补丁只改 `.c`，不碰公共结构体和已有的 vendor hook。</sub>
- The KMI check should report only "added symbols". If a CRC changes, the patch exceeds its allowed scope and must be revised.<br>
  <sub>KMI 检查里应该只看到"新增符号"。如果出现 CRC 变化，说明补丁越界了，要改补丁。</sub>

## Two feature tiers · 特性的两档

The build tool (`lunar`) checks which symbols a module references and automatically assigns it to one of two tiers.<br>
<sub>构建工具的静态检查会看模块引用了哪些符号，自动区分：</sub>

- **GKI compatible** uses only stock exports and vendor hook interfaces. Once built as a module, the feature can load directly on a stock GKI kernel.<br>
  <sub>**GKI 兼容**：只用原版导出和 vendor hook，以后做成模块可以直接加载到原版 GKI 内核上；</sub>
- **Requires LunarKernel** uses `lunar_*` symbols. Loading on a stock kernel fails because those symbols are missing.<br>
  <sub>**需要 LunarKernel**：用了 `lunar_*` 符号，在原版内核上加载会因为找不到符号而失败。</sub>

Avoid lunar hooks where possible for features that can be GKI compatible.<br>
<sub>能做成 GKI 兼容的特性尽量不用 lunar 钩子。</sub>
