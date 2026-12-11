# rust/lunar (`lunar` Rust crate) · rust/lunar：`lunar` Rust crate

Driver abstractions for Rust modules, built into vmlinux alongside the kernel's own `kernel` crate.<br>
<sub>给 Rust 模块用的驱动抽象，内建进 vmlinux，和内核自带的 `kernel` crate 并列。</sub>

- Supports `android16-6.12` (full port) and `android17-6.18` (facade, see "6.18 facade" below). Built-in only, because the crate must be in vmlinux for modules to use it.<br>
  <sub>分支：`android16-6.12`（完整移植）和 `android17-6.18`（门面，见下文「6.18 门面」）。只能内建（crate 必须在 vmlinux 里才能给模块用）。</sub>
- **Leaves `kernel`, `bindings`, `uapi`, `macros`, `ffi`, and the kernel's C helpers unchanged**. The symbol names and extended CRCs that stock `rust_binder.ko` binds to stay the same. The symvers gate in the build tool (`lunar`) enforces this.<br>
  <sub>**不改** `kernel`、`bindings`、`uapi`、`macros`、`ffi` 和内核的 C helpers：原厂 `rust_binder.ko` 绑定的符号名和扩展 CRC 不变。构建工具的 symvers 关卡兜底。</sub>
- Disabled by default in release profiles and enabled only in the test profiles `test/gki-android16-6.12-rust` and `test/gki-android17-6.18-rust` (in the configuration repository).<br>
  <sub>发布 profile 默认不开，只进测试 profile `test/gki-android16-6.12-rust`、`test/gki-android17-6.18-rust`（配置仓库）。</sub>

## Using the modules · 模块怎么用

In feature Rust sources, put module metadata after imports and `mod` declarations. Put
`import!` and `trace_system!` with the definitions, and entry macros after all top-level
functions, including `#[lunar::trace_event]` functions. Put the module type and its implementations
after the entry macros. See [the Rust style guide](../../STYLE.md#rust) for the full order.<br>
<sub>在特性的 Rust 源码中，模块元数据放在导入和 `mod` 声明之后。`import!` 和 `trace_system!`与定义同组，入口宏放在所有顶层函数（含 `#[lunar::trace_event]` 函数）之后。模块类型及其实现放在入口宏之后。完整顺序见 [Rust 风格指南](../../STYLE.md#rust)。</sub>

```make
obj-m += foo.o
foo-y := foo_main.o foo_shim.o      # .rs and .c can be built together
rustflags-y += --extern lunar
```

```rust
use lunar::prelude::*;

lunar::module! {
    name: "foo",
    description: "...",
    init: || {
        pr_info!("loaded\n");
        Ok(())
    },
}
```

A module with state names its type (`type: Foo`) and implements `lunar::Module`. Leave out
`authors` and `license` when they have the defaults (`["LunarKernel Developers"]`, `"GPL"`); write
a key only for another value, such as `license: "GPL v2"`. `log_prefix` sets what `pr_err!` and the
other `pr_*!` macros put before a message: leave it out for the module name, write
`log_prefix: "qs"` for another prefix, or `log_prefix: none` for messages that spell their own.<br>
<sub>有状态的模块写 `type: Foo` 并实现 `lunar::Module`。`authors` 和 `license` 取默认值（`["LunarKernel Developers"]`、`"GPL"`）时不写；只有值不同才写，例如 `license: "GPL v2"`。`log_prefix` 决定 `pr_err!` 等 `pr_*!` 宏在消息前加什么：不写就是模块名，写 `log_prefix: "qs"` 用另一个前缀，写 `log_prefix: none` 则消息自己带前缀（或没有前缀）。</sub>

`module!` defines three items at the crate root: `__LOG_PREFIX` (the module identity, with a
NUL, used for built-in parameter names and module metadata), `__PR_PREFIX` (the log prefix, an
`Option<&'static CStr>`; `None` prints no prefix) and `THIS_MODULE`. A crate whose module object
C owns, and so has no `module!`, defines `__LOG_PREFIX` itself, and `__PR_PREFIX` as well when it
prints with lunar's `pr_*!` macros, which read `crate::__PR_PREFIX`:<br>
<sub>`module!` 在 crate 根定义三样东西：`__LOG_PREFIX`（模块身份，带结尾零，内建参数名和模块元数据用它）、`__PR_PREFIX`（日志前缀，`Option<&'static CStr>`，`None` 表示不加前缀）和 `THIS_MODULE`。模块对象归 C、没有 `module!` 的 crate 自己定义 `__LOG_PREFIX`；要用 lunar 的 `pr_*!` 打印时还要定义 `__PR_PREFIX`（这些宏读 `crate::__PR_PREFIX`）：</sub>

```rust,ignore
const __LOG_PREFIX: &[u8] = b"sched_walt\0";
const __PR_PREFIX: Option<&'static CStr> = None; // messages spell their own prefix
```

It also defines a `THIS_MODULE: lunar::ThisModule` static (built from the C module object, or from a null pointer for built-in code) when it calls interfaces that take the owning module.<br>
<sub>调用需要所属模块的接口时，它还要定义 `THIS_MODULE: lunar::ThisModule` 静态量（由 C 的模块对象构造；内建代码用空指针构造）。</sub>

- Features use only `lunar::…` paths, never `kernel::…`: the paths belong to lunar, which absorbs
  the differences between the 6.12 and 6.18 `kernel` crates (and between tags of one branch), so
  one source builds on both and a kernel crate change is fixed once in lunar.
  Declare modules with `lunar::module!` / `lunar::module_platform_driver!`; an explicit author list
  is `authors: [..]`. See the comparison table below for initializer syntax. `tests/rust/api`
  names the stable items with their types and builds on both branches.<br>
  <sub>特性只写 `lunar::…` 路径，不写 `kernel::…`：路径归 lunar，由 lunar 吸收 6.12 和 6.18 `kernel` crate 之间（以及同一分支不同 tag 之间）的差异，同一份源码两边都能编，`kernel` crate 一变只改 lunar。模块声明用 `lunar::module!` / `lunar::module_platform_driver!`，显式写作者时用 `authors: [..]`；初始化器的写法见下面差异表。`tests/rust/api` 把 stable 条目连同类型写一遍，两个分支都要编过。</sub>

- Out-of-tree modules (`make M=`) can also use the crate. `liblunar.rmeta` is in `$(objtree)/rust/`.<br>
  <sub>树外模块（`make M=`）同样可用：`liblunar.rmeta` 在 `$(objtree)/rust/`。</sub>
- Modules can use only the unstable features listed in `rust_allowed_features` in `scripts/Makefile.build`. The `lunar` macros expand without requiring other features.<br>
  <sub>模块侧允许的不稳定特性只有 `scripts/Makefile.build` 的 `rust_allowed_features`；`lunar` 的宏展开不会要求别的。</sub>
- Only modules that reference `lunar` exports (nongeneric `lunar` functions or `lunar_rust_helper_*`) are restricted to loading on LunarKernel. The static module check classifies them as `requires-lunar`. Modules that use only generics and macros and have none of these undefined symbols can be classified as GKI compatible. The native hook samples reference `lunar` synchronization or null pointer check interfaces. Use `nm -u` to determine whether a module depends on the exports.<br>
  <sub>模块引用了 `lunar` 的导出符号（`lunar` 的非泛型函数、`lunar_rust_helper_*`）才只能在 LunarKernel 上加载，模块静态检查判为 `requires-lunar`；只用到泛型和宏、没有这些未定义符号的模块可判为 GKI 兼容。原生钩子样例会引用 `lunar` 的同步或空指针检查接口。是否依赖以 `nm -u` 为准。</sub>

## Structure · 构成

| File<br><sub>文件</sub> | Purpose<br><sub>作用</sub> |
|---|---|
| `patches/android16-6.12/0001-rust-build-the-lunar-crate.patch` | Changes only `rust/Makefile` (the entire block is inside `ifdef CONFIG_LUNAR_RUST_LUNAR`) and adds `rust/lunar_exports.c`. Builds `rust/lunar.o` and `rust/liblunar.rmeta` and generates supplemental bindings and the export table<br><sub>只改 `rust/Makefile`（整段在 `ifdef CONFIG_LUNAR_RUST_LUNAR` 里）并新建 `rust/lunar_exports.c`：编 `rust/lunar.o`、`rust/liblunar.rmeta`，生成增量绑定和导出表</sub> |
| `patches/android17-6.18/0001-rust-build-the-lunar-crate.patch` | The 6.18 version also changes only `rust/Makefile` and adds `rust/lunar_exports.c`. Builds the facade crate from `src/v6_18.rs`. Uses `bindgen/v6_18/` for supplemental bindings and `csrc/v6_18.{c,h}` for helpers, with the same duplicate-name check<br><sub>6.18 版：同样只改 `rust/Makefile` 并新建 `rust/lunar_exports.c`，从 `src/v6_18.rs` 编门面 crate；增量绑定用 `bindgen/v6_18/`，helpers 用 `csrc/v6_18.{c,h}`，重名检查相同</sub> |
| `patches/android17-6.18/0002-rust-irq-kcfi-encode-irqreturn.patch` | Fixes the kCFI type of 6.18 `kernel::irq` callbacks (an upstream bug, see "6.18 facade"). Changes only generic code and preserves the symbols, code, data, and export CRCs in `kernel.o`. lunar builds its own `irq` on 6.18, so only code that uses `kernel::irq` directly depends on it<br><sub>修 6.18 `kernel::irq` 回调的 kCFI 类型（上游缺陷，见「6.18 门面」）；只改泛型代码，`kernel.o` 的符号、代码、数据和导出 CRC 不变。lunar 在 6.18 上编自己的 `irq`，只有直接用 `kernel::irq` 的代码靠这个补丁</sub> |
| `patches/android17-6.18/0003-rust-hrtimer-kcfi-encode-restart.patch` | Fixes the kCFI type of 6.18 `kernel::time::hrtimer` callbacks (the same kind of upstream bug). `kernel.o` stays byte-for-byte identical. lunar builds its own `time` on 6.18, so only code that uses `kernel::time::hrtimer` directly depends on it<br><sub>修 6.18 `kernel::time::hrtimer` 回调的 kCFI 类型（同一类上游缺陷）；`kernel.o` 逐字节不变。lunar 在 6.18 上编自己的 `time`，只有直接用 `kernel::time::hrtimer` 的代码靠这个补丁</sub> |
| `patches/android16-6.12/0002-module-look-up-listed-legacy-exports-for-built-in-code.patch`, `patches/android17-6.18/0004-module-look-up-listed-legacy-exports-for-built-in-code.patch`<br><sub>`patches/android16-6.12/0002-module-look-up-listed-legacy-exports-for-built-in-code.patch`、`patches/android17-6.18/0004-module-look-up-listed-legacy-exports-for-built-in-code.patch`</sub> | Add the unexported `lunar_symbol_get_legacy()` to `kernel/module/main.c` (after `__symbol_put`, body built with `CONFIG_LUNAR_RUST_LUNAR`) and the bounded list section `.lunar_symbol_get_allow` to `.rodata` in `include/asm-generic/vmlinux.lds.h`. `__symbol_get` is unchanged; see "Legacy exports for built-in code"<br><sub>在 `kernel/module/main.c` 加不导出的 `lunar_symbol_get_legacy()`（放在 `__symbol_put` 之后，函数体随 `CONFIG_LUNAR_RUST_LUNAR` 编译），在 `include/asm-generic/vmlinux.lds.h` 的 `.rodata` 里加有界名单段 `.lunar_symbol_get_allow`。`__symbol_get` 不变；见「内建代码用的旧式导出」</sub> |
| `src/v6_18.rs` | Entry point for the 6.18 facade. Both branches share the source for the driver model, `time`, `cpumask`, the common wrappers, and `vendor_hook`, `debugfs`, `firmware`, `i2c`, `pwm`, and `kthread` (`#[path]`)<br><sub>6.18 门面入口；驱动模型、`time`、`cpumask`、公共封装与 `vendor_hook`、`debugfs`、`firmware`、`i2c`、`pwm`、`kthread` 两边共用源码（`#[path]`）</sub> |
| `bindgen/v6_18/bindings.rs`, `bindgen/v6_18/bindings_helper.h`, `bindgen/v6_18/allowlist`, `csrc/v6_18.{h,c}`<br><sub>`bindgen/v6_18/bindings.rs`、`bindgen/v6_18/bindings_helper.h`、`bindgen/v6_18/allowlist`、`csrc/v6_18.{h,c}`</sub> | Supplemental bindings and C helpers for 6.18, following the same rules as 6.12. Contains what 6.18 `kernel` also lacks (i2c, pwm, and debugfs file creation) and the two `struct platform_device` accessors that the shared platform port calls on both branches<br><sub>6.18 的增量绑定和 C helpers，规矩同 6.12；放 6.18 `kernel` 也没有的（i2c、pwm、debugfs 建文件），以及共用 platform 移植两边都调用的两个 `struct platform_device` 访问函数</sub> |
| `src/compat/v6_12.rs`, `src/compat/v6_18.rs`<br><sub>`src/compat/v6_12.rs`、`src/compat/v6_18.rs`</sub> | Private crate shims for the points in the shared source where r73 and r75 `kernel` differ (`UserPtr`, `CStr` bytes with the trailing zero, `Device` raw pointers, driver adapter id table methods, `ForeignOwnable` pointer constness, `Opaque` access, `init_from_closure`, the `platform_driver` remove field, and the cpumask C calls)<br><sub>crate 私有的分支垫片：共用源码里 r73/r75 `kernel` 不一样的几处（`UserPtr`、`CStr` 带结尾零的字节、`Device` 裸指针、驱动适配器的 id 表方法、`ForeignOwnable` 指针的 const 与否、`Opaque` 取值、`init_from_closure`、`platform_driver` 的 remove 字段、cpumask 的 C 调用）</sub> |
| `src/lib.rs`, `src/**/*.rs`<br><sub>`src/lib.rs`、`src/**/*.rs`</sub> | Crate source. At build time, `rust/Makefile` builds it directly from `lunar/rust/lunar/` in the kernel tree<br><sub>crate 源码，构建时在内核树 `lunar/rust/lunar/`，由 `rust/Makefile` 直接编</sub> |
| `bindgen/v6_12/bindings.rs` | `pub use ::bindings::*;` plus supplemental bindings and helpers. Shares types such as `bindings::device` with `kernel`<br><sub>`pub use ::bindings::*;` 加增量绑定和 helpers；和 `kernel` 共用同一个 `bindings::device` 等类型</sub> |
| `bindgen/v6_12/bindings_helper.h`, `bindgen/v6_12/allowlist`<br><sub>`bindgen/v6_12/bindings_helper.h`、`bindgen/v6_12/allowlist`</sub> | Inputs for supplemental bindgen generation. Include only headers that `rust/bindings/bindings_helper.h` does not cover and generate only items listed in the allowlist (`--no-recursive-allowlist`). The allowlist must contain at least one item<br><sub>增量 bindgen 的输入：只 include `rust/bindings/bindings_helper.h` 没覆盖的头，只生成 allowlist 列出的项（`--no-recursive-allowlist`）。allowlist 不能为空</sub> |
| `scripts/check_bindings.sh` | Fails the build if a name in the supplemental bindings or helper bindings already exists in the `bindings` crate (local items silently shadow glob imports)<br><sub>构建时检查：增量绑定或 helpers 绑定里的名字已在 `bindings` crate 里就失败（本地项会悄悄遮住 glob 导入）</sub> |
| `csrc/common.h`, `csrc/common.c`<br><sub>`csrc/common.h`、`csrc/common.c`</sub> | Common C accessors, built on both branches. Each prototype documents its process context, reference, or locking requirements. All exports are GPL-only<br><sub>两个分支均编译的公共 C 访问器。各原型注明上下文、引用或锁要求，全部仅向 GPL 模块导出</sub> |
| `csrc/task_context.c`, `csrc/task_context.h`<br><sub>`csrc/task_context.c`、`csrc/task_context.h`</sub> | Task, cgroup and interrupt-context helpers used by scheduler hooks. Kept in their own translation unit so the exported helpers keep their DWARF-derived CRCs<br><sub>调度钩子用的任务、cgroup 和中断上下文辅助函数；单独一个编译单元，保证这些导出的 DWARF CRC 不变</sub> |
| `csrc/core.c`, `csrc/core.h`<br><sub>`csrc/core.c`、`csrc/core.h`</sub> | Helpers for the facades of the lunar core features: the overhead static key and the clock of `core/stats`. Not exported; only nongeneric functions of the crate call them<br><sub>lunar core 各特性门面的辅助函数：`core/stats` 的开销静态键和时钟。不导出，只有 crate 里的非泛型函数调用</sub> |
| `src/sys/sysfs.rs` | Typed Rust callbacks, bounded pages, permanent allocation-free pinned groups and typed runtime-name rows<br><sub>带类型的 Rust 回调、有边界限制的页、无需分配的永久固定组，以及运行时命名的带类型条目</sub> |
| `include/rust/param.h`, `include/rust/export.h`<br><sub>`include/rust/param.h`、`include/rust/export.h`</sub> | Parameter and export declaration macros that modules must carry themselves. The manifest integrates them into `include/linux/` along with `vh.h`<br><sub>模块必须自己携带的参数与导出声明宏；和 `vh.h` 一样由 manifest 集成到 `include/linux/`</sub> |
| `include/late_symbol.h` | Header-only late binding of another module's export for C features, installed as `include/lunar/late_symbol.h`: `LUNAR_LATE_SYMBOL` for a GPL export (start, stop and an RCU read) and, for built-in code, `LUNAR_LATE_SYMBOL_LEGACY` for a listed `EXPORT_SYMBOL` export (start and a pinned read, never stopped)<br><sub>供 C 功能晚绑定其他模块导出的纯头文件实现，安装为 `include/lunar/late_symbol.h`：`LUNAR_LATE_SYMBOL` 绑 GPL 导出（start、stop 和 RCU 读）；内建代码另可用 `LUNAR_LATE_SYMBOL_LEGACY` 绑名单里的 `EXPORT_SYMBOL` 导出（start 和钉住读，永不 stop）</sub> |
| `include/symbol_get.h` | `LUNAR_SYMBOL_GET_ALLOW(sym, "module")`, which lists a module's `EXPORT_SYMBOL` export for built-in code, and the prototype of `lunar_symbol_get_legacy()`, installed as `include/lunar/symbol_get.h`<br><sub>`LUNAR_SYMBOL_GET_ALLOW(sym, "module")`（给内建代码登记一个模块的 `EXPORT_SYMBOL` 导出）和 `lunar_symbol_get_legacy()` 的原型，安装为 `include/lunar/symbol_get.h`</sub> |
| `include/rust_cgroup.h` | Prototype of the cached current-cpuset name query for built-in C features, installed as `include/lunar/rust_cgroup.h`<br><sub>供内置 C 功能使用的当前 cpuset 名称缓存查询原型，安装为 `include/lunar/rust_cgroup.h`</sub> |
| `include/rust/helper.h` | The `LUNAR_RUST_HELPER` marker for helper definitions in a feature's private headers, installed as `include/lunar/rust/helper.h`: `static inline` for C, empty in the glue unit (which defines `LUNAR_RUST_HELPER_DEFINE`) and for bindgen<br><sub>特性私有头文件里定义 helper 用的 `LUNAR_RUST_HELPER` 标记，安装为 `include/lunar/rust/helper.h`：C 里是 `static inline`，胶水单元（定义了 `LUNAR_RUST_HELPER_DEFINE`）和 bindgen 里为空</sub> |
| `csrc/sync.c`, `csrc/kernel_inline.c`, `csrc/block_ext.c`<br><sub>`csrc/sync.c`、`csrc/kernel_inline.c`、`csrc/block_ext.c`</sub> | Helpers behind `c_owned` and `StaticSpin`, the preemption guard, file count, `task_css`, kmemleak, cpumask intersection, and the block request queries. New helpers go in new translation units so the existing helpers keep their DWARF-derived CRCs<br><sub>`c_owned` 与 `StaticSpin` 背后的 helpers，以及抢占守卫、文件计数、`task_css`、kmemleak、cpumask 相交和块层请求查询。新 helpers 放进新的编译单元，已有 helpers 的 DWARF CRC 不变</sub> |
| `csrc/v6_12.h`, `csrc/v6_12.c`<br><sub>`csrc/v6_12.h`、`csrc/v6_12.c`</sub> | C helpers all use `lunar_rust_helper_<C name>` and `EXPORT_SYMBOL_GPL`. They build as ordinary C (`build.toml`) without inlining<br><sub>C helpers，一律 `lunar_rust_helper_<C 名>`，`EXPORT_SYMBOL_GPL`，当普通 C 编（`build.toml`），不内联</sub> |
| `manifest.toml` | v2 feature description covering source, supported branches, `builtin` mode, patch order, exported headers, and configuration when enabled<br><sub>v2 特性描述：来源、支持分支、内建模式、补丁顺序、导出的头文件和开启时的配置</sub> |
| `config.toml` | `LUNAR_RUST_LUNAR` bool option, prompt, and help text. Depends on `RUST`. The build tool (`lunar`) generates `Kconfig`<br><sub>`LUNAR_RUST_LUNAR` bool 选项、提示和帮助文本，依赖 `RUST`；构建工具生成 `Kconfig`</sub> |
| `build.toml` | Builds `csrc/common.o` on both branches and builds the branch-specific helpers (6.12 `csrc/v6_12.o`, 6.18 `csrc/v6_18.o`). Uses `symbol_prefix` to check that every global symbol starts with `lunar_rust_helper_`. The build tool (`lunar`) generates `Kbuild`<br><sub>两边编 `csrc/common.o`，另按分支编 helpers（6.12 `csrc/v6_12.o`，6.18 `csrc/v6_18.o`），用 `symbol_prefix` 检查全局符号都带 `lunar_rust_helper_` 前缀；构建工具生成 `Kbuild`</sub> |

Like `kernel.o`, `lunar.o` links `rust/helpers/helpers.bc` (`RUST_INLINE_HELPERS=y`). When `lunar` instantiates generic and inline code from `kernel`, that code calls `rust_helper_*`, whose symbols are absent from vmlinux. `--internalize` makes the linked copies internal symbols and keeps them out of the `lunar` exports.<br>
<sub>`lunar.o` 像 `kernel.o` 一样链 `rust/helpers/helpers.bc`（`RUST_INLINE_HELPERS=y`）：`lunar` 实例化 `kernel` 的泛型和内联代码时会调 `rust_helper_*`，vmlinux 里没有这些符号。并进来的副本经 `--internalize` 变成内部符号，不会被当成 `lunar` 的导出。</sub>

## Legacy exports for built-in code · 内建代码用的旧式导出

`__symbol_get` returns GPL exports only, so built-in C code cannot late-bind a function that a
vendor module exports with `EXPORT_SYMBOL`. `lunar_symbol_get_legacy()` (from
`<lunar/symbol_get.h>`, built into vmlinux and not exported) also returns such an export, but only
when a built-in object lists the name together with the module that must export it:<br>
<sub>`__symbol_get` 只返回 GPL 导出，所以内建 C 代码没法晚绑定 vendor 模块用 `EXPORT_SYMBOL` 导出的函数。`lunar_symbol_get_legacy()`（在 `<lunar/symbol_get.h>`，编进 vmlinux、不导出）也返回这类导出，但前提是有内建目标文件把这个名字和必须提供它的模块一起登记了：</sub>

```c
LUNAR_SYMBOL_GET_ALLOW(vendor_register, "vendor_module");
```

- The list is link-time data in vmlinux (the `.lunar_symbol_get_allow` section inside `.rodata`):
  no function adds to it, and a module cannot, because the macro fails to compile with `MODULE`
  and the lookup reads only vmlinux's section. `sym` must be declared (the macro takes its
  address in `sizeof`, which links nothing); `mod` must be a string literal.<br>
  <sub>名单是 vmlinux 里的链接期数据（`.rodata` 里的 `.lunar_symbol_get_allow` 段）：没有登记函数；模块也加不进来，因为宏在 `MODULE` 下编译失败，查找也只读 vmlinux 的段。`sym` 必须已声明（宏在 `sizeof` 里取它的地址，不产生链接）；`mod` 必须是字符串字面量。</sub>
- A listed name is returned whether the listed module exports it with `EXPORT_SYMBOL` or
  `EXPORT_SYMBOL_GPL`.<br>
  <sub>名单里的名字，不论列出的模块用 `EXPORT_SYMBOL` 还是 `EXPORT_SYMBOL_GPL` 导出，都会返回。</sub>
- Refused, with `NULL`: every name the list does not hold, GPL exports included (they keep using
  `__symbol_get`); exports of vmlinux itself; the same name exported by another module than the
  listed one (unsigned vendor modules may export the same name, and the first one loaded wins);
  exports of a module that carries `TAINT_PROPRIETARY_MODULE`; a module that is not live yet. An
  unlisted name logs a warning each time; the other refusals warn once; a listed name whose
  module is not loaded is silent.<br>
  <sub>返回 `NULL` 的情况：名单里没有的任何名字，GPL 导出也一样（GPL 导出照旧用 `__symbol_get`）；vmlinux 自己的导出；名单指定的模块以外的模块导出的同名符号（vendor 模块不签名，导出重名时先加载的胜出）；带 `TAINT_PROPRIETARY_MODULE` 的模块的导出；还没 LIVE 的模块。名单外的名字每次都打一行警告，其他几种拒绝各只警告一次，名单里有、提供方没加载时不打日志。</sub>
- The returned address holds a module reference; release it with `__symbol_put()`. Like
  `symbol_get`, the lookup never compares CRCs: the call's kCFI type and the caller's layout
  assertions are all that bind the two sides, so declare the stock prototype exactly and list it
  in `[abi] kcfi_typeid`.<br>
  <sub>返回的地址持有模块引用，用 `__symbol_put()` 释放。和 `symbol_get` 一样，查找从不比 CRC：两边只靠调用的 kCFI 类型和调用方的布局断言对上，所以原型要和原厂一字不差，并写进 `[abi] kcfi_typeid`。</sub>
- Every listing is a reviewed exception. The feature declares each one in `[abi]
  legacy_symbol_get` as `"<module>:<symbol>"`; `lunar check` compares the sources with the
  declarations and rejects the section's names written anywhere else, and every build compares
  the list linked into vmlinux with the declarations of the enabled built-in features. Adding a
  name needs a maintainer's review.<br>
  <sub>每一项都是经过复核的例外。特性在 `[abi] legacy_symbol_get` 里按 `"<module>:<symbol>"` 声明每一项；`lunar check` 比对源码和声明，并拒绝在别处写这个段的名字；每次构建都把链接进 vmlinux 的名单和启用的内建特性的声明逐项比对。新增名字要维护者复核。</sub>

`<lunar/late_symbol.h>` wraps the lookup in a late slot for a provider that may load after the
caller starts:<br>
<sub>`<lunar/late_symbol.h>` 把这个查找包成晚绑定槽，给可能在调用方启动之后才加载的提供方用：</sub>

```c
#define PROVIDER "vendor_module"

static LUNAR_LATE_SYMBOL_LEGACY(vendor_register_slot, vendor_register, PROVIDER);

lunar_late_symbol_start(&vendor_register_slot);
fn = lunar_late_symbol_get_pinned(&vendor_register_slot); /* NULL until it is live */
```

- The macro also writes the `LUNAR_SYMBOL_GET_ALLOW()` entry (so `mod` is a literal, or a macro
  that expands to one) and fails to compile with `CONFIG_MODULE_FORCE_UNLOAD`.<br>
  <sub>这个宏同时写出 `LUNAR_SYMBOL_GET_ALLOW()` 名单项（所以 `mod` 要是字面量，或展开成字面量的宏），开了 `CONFIG_MODULE_FORCE_UNLOAD` 时编译失败。</sub>
- A legacy slot keeps the provider's module reference for the life of the kernel, so its address
  may be called outside RCU, also from code that sleeps; `lunar_late_symbol_get_pinned()` is its
  only read and returns `NULL` with a warning for any other slot. `lunar_late_symbol_stop()` warns
  and does nothing on a legacy slot.<br>
  <sub>旧式槽在内核整个生命期都持有提供方的模块引用，所以它的地址可以在 RCU 之外调用，也可以在会睡眠的代码里调用；它只能用 `lunar_late_symbol_get_pinned()` 读，对别的槽这个函数返回 `NULL` 并告警。`lunar_late_symbol_stop()` 对旧式槽告警、什么都不做。</sub>
- Known limit: while the provider is never loaded, the slot's module notifier stays registered
  and repeats one list lookup and one `find_symbol` at every module load, silently.<br>
  <sub>已知边界：提供方一直不加载时，槽的模块通知块一直挂着，每次有模块加载都静默地做一次名单查找和一次 `find_symbol`。</sub>

## Module overview · 模块一览

| Module<br><sub>模块</sub> | Source<br><sub>出处</sub> | Description<br><sub>说明</sub> |
|---|---|---|
| `sync::rcu` | ACK `android17-6.18-2026-06_r75` (`ca332eba048a`) `rust/kernel/sync/rcu.rs`; the write side (`Ptr`, `synchronize`, `barrier`) original, shared by both branches<br><sub>ACK `android17-6.18-2026-06_r75`（`ca332eba048a`）`rust/kernel/sync/rcu.rs`；写侧（`Ptr`、`synchronize`、`barrier`）自写，两边共用</sub> | Absent from 6.12 `kernel`; on 6.18 lunar's module re-exports the kernel crate's `Guard` and `read_lock`<br><sub>6.12 的 `kernel` 没有；6.18 上 lunar 的模块重导出 kernel crate 的 `Guard` 和 `read_lock`</sub> |
| `sync::Completion` | Same as above, `sync/completion.rs`<br><sub>同上 `sync/completion.rs`</sub> | Absent from 6.12 r73 `kernel`<br><sub>6.12 r73 的 `kernel` 没有</sub> |
| `sync::aref` | Original<br><sub>自写</sub> | Exposes 6.12 `kernel::types::{ARef, AlwaysRefCounted}` at the 6.18 paths<br><sub>把 6.12 `kernel::types::{ARef, AlwaysRefCounted}` 放到 6.18 的路径下</sub> |
| `device` (including `dev_*!`)<br><sub>`device`（含 `dev_*!`）</sub> | Same as above, `device.rs`<br><sub>同上 `device.rs`</sub> | Own `Device<Ctx>` (`Normal`/`Core`/`CoreInternal`/`Bound`) and drvdata, plus lunar's `fwnode()`, which borrows the firmware node to read properties by core C string names. Both branches share the port. `AsRef<kernel::device::Device>` connects to the kernel crate's API<br><sub>自有 `Device<Ctx>`（`Normal`/`Core`/`CoreInternal`/`Bound`）、drvdata，另有 lunar 的 `fwnode()`：借用固件节点，按 core C 字符串名读属性。两个分支共用这份移植；`AsRef<kernel::device::Device>` 接 kernel crate 的 API</sub> |
| `device::property` | Same as above, `device/property.rs`<br><sub>同上 `device/property.rs`</sub> | `FwNode` and property reads<br><sub>`FwNode`、属性读取</sub> |
| `driver` | Same as above, `driver.rs`<br><sub>同上 `driver.rs`</sub> | `Registration` (`register()` allocates it), `Adapter` (OF only), `ProbeError` (with `CONFIG_LUNAR_RUST_LUNAR_BUS_IO`), and `module_driver!`, which builds a `kernel::Module` holding a boxed registration on 6.12 and r75's `InPlaceModule` on 6.18<br><sub>`Registration`（`register()` 负责分配）、`Adapter`（只 OF）、`ProbeError`（需开启 `CONFIG_LUNAR_RUST_LUNAR_BUS_IO`）、`module_driver!`：6.12 上生成持有装箱注册的 `kernel::Module`，6.18 上生成 r75 的 `InPlaceModule`</sub> |
| `device_id` | Same as above, `device_id.rs`<br><sub>同上 `device_id.rs`</sub> | `IdArray`. `module_device_table!` emits the symbol form that each branch's modpost recognizes (6.12's own form, r75's on 6.18)<br><sub>`IdArray`；`module_device_table!` 出各分支 modpost 认的符号（6.12 用自己的形式，6.18 用 r75 的）</sub> |
| `of` | Same as above, `of.rs`<br><sub>同上 `of.rs`</sub> | `of::DeviceId`, `of::device_id()`, `of_device_table!`, `Node`, and `DeviceNode` (with `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO`)<br><sub>`of::DeviceId`、`of::device_id()`、`of_device_table!`、`Node`，以及 `DeviceNode`（需开启 `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO`）</sub> |
| `platform` | Same as above, `platform.rs`<br><sub>同上 `platform.rs`</sub> | Platform drivers and access to resources, IO, and IRQs. On both branches `&pdev->dev` and `to_platform_device()` go through lunar's C helpers<br><sub>平台驱动；资源、IO、IRQ 访问。两个分支上 `&pdev->dev` 和 `to_platform_device()` 都经 lunar 的 C helper</sub> |
| `io`, `io::mem`, `io::resource`<br><sub>`io`、`io::mem`、`io::resource`</sub> | Same as above, `io.rs`, `io/mem.rs`, `io/resource.rs`<br><sub>同上 `io.rs`、`io/mem.rs`、`io/resource.rs`</sub> | MMIO mappings, resources, and exclusive regions<br><sub>MMIO 映射、资源与独占区域</sub> |
| `irq` (`Flags`, `Registration`, `ThreadedRegistration`, and others)<br><sub>`irq`（`Flags`、`Registration`、`ThreadedRegistration` 等）</sub> | Same as above, `irq.rs`, `irq/flags.rs`, `irq/request.rs`<br><sub>同上 `irq.rs`、`irq/flags.rs`、`irq/request.rs`</sub> | IRQ flags, requests, and handler registration. The `flags` and `request` submodules are private, as in r75. Use `synchronize(dev)` in place of `try_synchronize()`, which is unavailable because the r75 version calls the sleeping `synchronize_irq()` while holding an RCU read lock. The callback return type uses the kCFI encoding for C's `enum irqreturn` (see the comparison table)<br><sub>IRQ 标志、请求与处理器注册；子模块 `flags`、`request` 和 r75 一样私有；没有 `try_synchronize()`（r75 的版本持 RCU 读锁调用会睡眠的 `synchronize_irq()`，用 `synchronize(dev)`）；回调的返回类型按 C 的 `enum irqreturn` 做 kCFI 编码（见差异表）</sub> |
| `gpio`, `wake_irq`, `platform_pm`<br><sub>`gpio`、`wake_irq`、`platform_pm`</sub> | Original, 6.18 with `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO`<br><sub>自写，6.18 需开启 `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO`</sub> | Exact OF property lookup, raw GPIO descriptor access, threaded GPIO IRQs, and system-sleep callbacks<br><sub>精确查找 OF 属性、访问原始 GPIO 描述符、线程化 GPIO IRQ 和系统睡眠回调</sub> |
| `chrdev` | Original, 6.18 with `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO`<br><sub>自写，6.18 需开启 `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO`</sub> | Device class and minor registration, counted file data, typed sysfs groups, fasync, native poll tables and compat-pointer ioctl<br><sub>设备类和次设备号注册、带引用计数的文件数据、带类型的 sysfs 组、fasync、原生 poll 表和兼容指针 ioctl</sub> |
| `block::io`, `crypto`, `mm::{Page, noio}`, `sync::{wait_on_bit, wait_var_timeout}`<br><sub>`block::io`、`crypto`、`mm::{Page, noio}`、`sync::{wait_on_bit, wait_var_timeout}`</sub> | Original, 6.12 only, with `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`<br><sub>自写，只有 6.12，需开启 `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`</sub> | Block devices opened by path, counted bios with inline encryption keys, plugs, skcipher requests, fscrypt-provisioning key lookup, zeroed secrets, zeroed `GFP_NOIO` pages, `GFP_NOIO` scopes, and bit and variable waits (see [Block device I/O and keys](#block-device-io-and-keys--块设备-io-与密钥))<br><sub>按路径打开的块设备、计数的 bio 和内联加密密钥、plug、skcipher 请求、fscrypt-provisioning 密钥查找、会清零的密钥缓冲、`GFP_NOIO` 页、`GFP_NOIO` 作用域，以及位等待和变量等待（见「块设备 I/O 与密钥」一节）</sub> |
| `block::extent` | Original, 6.12 only, with `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`<br><sub>自写，只有 6.12，需开启 `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`</sub> | Extent writeback on a block device opened by path: a stepwise `Setup` (size, cipher, ranges), a `Disk` with the map of its extents onto the device, a bitmap of free extents and an admission gate (`enter`, `stop`, `drain`), `Ticket`, a page `Pool`, and `Io<T: Owner>` with copy helpers and `prepare` then `submit` or `wait`; plain, software `xts(aes)` or inline encryption (see [Block device I/O and keys](#block-device-io-and-keys--块设备-io-与密钥))<br><sub>在按路径打开的块设备上做 extent 回写：分步的 `Setup`（大小、加密方式、区间），`Disk` 带 extent 到设备的映射、空闲 extent 位图和准入闸门（`enter`、`stop`、`drain`），`Ticket`，页 `Pool`，以及带拷贝辅助函数、先 `prepare` 再 `submit` 或 `wait` 的 `Io<T: Owner>`；不加密、软件 `xts(aes)` 或内联加密（见「块设备 I/O 与密钥」一节）</sub> |
| `revocable` | Same as above, `revocable.rs`<br><sub>同上 `revocable.rs`</sub> | `Revocable` |
| `devres` | Same as above, `devres.rs`<br><sub>同上 `devres.rs`</sub> | `Devres` and `devres::register`. devres actions use their own devres nodes<br><sub>`Devres`、`devres::register`；devres 动作用自己的 devres 节点实现</sub> |
| `clk`, `regulator`<br><sub>`clk`、`regulator`</sub> | Same as above, `clk.rs`, `regulator.rs`<br><sub>同上 `clk.rs`、`regulator.rs`</sub> | Clocks and regulators. Both branches share the implementations<br><sub>时钟和稳压器，两个分支共用实现</sub> |
| `time` (including `delay` and `hrtimer`)<br><sub>`time`（含 `delay`、`hrtimer`）</sub> | Same as above, `time.rs`, `time/`<br><sub>同上 `time.rs`、`time/`</sub> | Time types, `fsleep`, and high-resolution timers, plus lunar's `jiffies64()` and `boot_ms()`. Both branches share the implementation; on 6.18 the bus and network options add the bus delay and tick helpers and the timer-list owners. On 6.12, where `hrtimer_setup()` is unavailable, the helper calls `hrtimer_init()` before setting `function`. The callback return type uses the kCFI encoding for C's `enum hrtimer_restart` (see the comparison table)<br><sub>时间类型、`fsleep`、高精度定时器，另有 lunar 的 `jiffies64()` 和 `boot_ms()`；两边共用实现，6.18 的总线和网络选项再加总线延时、tick 辅助函数和 timer_list 持有者。6.12 没有 `hrtimer_setup()`，helper 先 `hrtimer_init()` 再设 `function`；回调返回类型按 C 的 `enum hrtimer_restart` 做 kCFI 编码（见差异表）</sub> |
| `debugfs` | Same as above, `debugfs.rs`, `debugfs/`<br><sub>同上 `debugfs.rs`、`debugfs/`</sub> | Both branches support module-owned `Dir` and permanent `ResidentDir`. Files use the full `debugfs_create_file()` proxy.<br><sub>两个分支都支持模块持有的 `Dir` 和永久的 `ResidentDir`。文件使用 `debugfs_create_file()` 的完整代理。</sub> |
| `firmware` | Same as above, `firmware.rs`<br><sub>同上 `firmware.rs`</sub> | Shared by both branches (both leave `CONFIG_RUST_FW_LOADER_ABSTRACTIONS` disabled). Provides `Firmware` and `module_firmware!`<br><sub>两边共用（两边都没开 `CONFIG_RUST_FW_LOADER_ABSTRACTIONS`）；`Firmware`、`module_firmware!`</sub> |
| `i2c` | Mainline v7.3 `rust/kernel/i2c.rs`, adapted to the r75 driver model<br><sub>主线 v7.3 `rust/kernel/i2c.rs`，按 r75 驱动模型改写</sub> | I2C drivers (I2C/OF id tables and `module_i2c_driver!`), `I2cAdapter`, and client registration. The parent passed to `Registration::new` must be a device on the adapter or registration returns EINVAL. The core unregisters all clients when the adapter is removed, so a client with a parent outside the adapter could be unregistered twice. The SMBus calls and `transfer(&mut [Msg])` on `I2cClient<Bound>` are original (absent from mainline). Both branches share the implementation<br><sub>I2C 驱动（I2C/OF id 表、`module_i2c_driver!`）、`I2cAdapter`、客户端注册（`Registration::new` 的父设备必须是该适配器上的设备，否则 EINVAL：适配器移除时核心自己注销所有客户端，父设备不在它下面就可能注销两次）；`I2cClient<Bound>` 的 SMBus 调用和 `transfer(&mut [Msg])` 是自写的（主线没有）；两边共用</sub> |
| `pwm` | Chip lifecycle from mainline v7.3 `rust/kernel/pwm.rs`, with an original callback interface<br><sub>芯片生命周期取自主线 v7.3 `rust/kernel/pwm.rs`，回调接口自写</sub> | `PwmOps` (`request`/`free`/`apply`/`get_state`, based on `struct pwm_state` on both branches), `Chip`, and `UnregisteredChip::register`. Callbacks can sleep. Once removal starts, new calls return ENODEV and unregistration waits for in-flight calls. Both branches share the implementation<br><sub>`PwmOps`（`request`/`free`/`apply`/`get_state`，基于两边都有的 `struct pwm_state`）、`Chip`、`UnregisteredChip::register`；回调可睡眠，移除开始后新调用返回 ENODEV、注销等在途调用；两边共用</sub> |
| `prelude` | Original<br><sub>自写</sub> | An item-by-item list, the same on 6.12 and 6.18 (it does not re-export the `kernel` prelude): `Module`, `ThisModule`, `Result`, `Error`, the errno codes, allocation types and GFP flags, the C integer types, `Perm`, `pr_*!`, `dev_*!`, `fmt!`, the initializer macros and traits, `Completion` and `module!`. The declaration macros (`params!`, `sysfs!`, `sysctl!` and the rest) are not in it<br><sub>逐项列出的清单，6.12 和 6.18 一样（不重导出 `kernel` 的 prelude）：`Module`、`ThisModule`、`Result`、`Error`、errno 常量、分配类型和 GFP 标志、C 整数类型、`Perm`、`pr_*!`、`dev_*!`、`fmt!`、初始化器宏和 trait、`Completion`、`module!`。声明宏（`params!`、`sysfs!`、`sysctl!` 等）不在其中</sub> |
| `error`, `alloc`, `ffi`, `marker`, `transmute`, `Module`, `ThisModule`<br><sub>`error`、`alloc`、`ffi`、`marker`、`transmute`、`Module`、`ThisModule`</sub> | `kernel` (re-exported)<br><sub>`kernel`（重导出）</sub> | The same items on both branches under lunar paths. `transmute` is `kernel::types` on 6.12 and `kernel::transmute` on 6.18<br><sub>两个分支同样的条目，路径归 lunar。`transmute` 在 6.12 是 `kernel::types`，6.18 是 `kernel::transmute`</sub> |
| `task::Task` | Original<br><sub>自写</sub> | `#[repr(transparent)]` wrapper of the kernel task with the methods that both branches have (`pid`, `tgid`, `uid`, `priority`, `is_frozen`, `by_vpid`, ...). `current()` derefs to it and has `group_leader()`. `ffi/` code with a raw `struct task_struct` pointer uses the unsafe `Task::from_raw`<br><sub>`#[repr(transparent)]` 包内核任务，只给两个分支都有的方法（`pid`、`tgid`、`uid`、`priority`、`is_frozen`、`by_vpid` 等）。`current()` 能 deref 成它，另有 `group_leader()`。`ffi/` 代码手里只有 `struct task_struct` 裸指针时用 unsafe 的 `Task::from_raw`</sub> |
| `uaccess` | Original<br><sub>自写</sub> | `UserPtr` is one struct on both branches (6.12 `kernel` has an integer), with `slice(len)` and typed `read`/`write`; `UserSlice` and its reader and writer are the kernel's<br><sub>`UserPtr` 两个分支是同一个结构体（6.12 `kernel` 里是整数），有 `slice(len)` 和按类型的 `read`/`write`；`UserSlice` 及其读写器用 kernel 的</sub> |
| `sync::{Arc, Mutex, SpinLock, CondVar, ...}`, `mm::PAGE_*`<br><sub>`sync::{Arc, Mutex, SpinLock, CondVar, ...}`、`mm::PAGE_*`</sub> | `kernel` (re-exported)<br><sub>`kernel`（重导出）</sub> | `MutexGuard` and `SpinLockGuard` are aliases on 6.12, where `kernel` does not name them<br><sub>6.12 的 `kernel` 没给 `MutexGuard`、`SpinLockGuard` 起名，lunar 补了别名</sub> |
| `raw` | `kernel` (re-exported)<br><sub>`kernel`（重导出）</sub> | `bindings` and `Opaque`, for a feature's `ffi/` code only<br><sub>`bindings` 和 `Opaque`，只给特性的 `ffi/` 用</sub> |
| `c_owned` | Original, shared by both branches<br><sub>自写，两边共用</sub> | Views of locks and delayed work that C owns: `SpinLock`, `RawSpinLock`, `RwLock`, `Mutex` and `DelayedWork`, each obtained only through `unsafe from_raw`. See [C-owned locks and delayed work](#c-owned-locks-and-delayed-work--c-拥有的锁与延迟工作)<br><sub>C 拥有的锁和延迟工作的视图：`SpinLock`、`RawSpinLock`、`RwLock`、`Mutex`、`DelayedWork`，只能经 `unsafe from_raw` 取得。见下文「C 拥有的锁与延迟工作」</sub> |
| `sync::PreemptGuard` | Original, shared by both branches<br><sub>自写，两边共用</sub> | `preempt_disable()` / `preempt_enable()` for a scope; !Send<br><sub>在一个作用域内 `preempt_disable()` / `preempt_enable()`；!Send</sub> |
| `str::CString` | Kernel heap storage with a lunar wrapper<br><sub>lunar 包装内核堆存储</sub> | The owned C string dereferences to `core::ffi::CStr` on both branches<br><sub>两个分支上的自带内存 C 字符串都解引用为 `core::ffi::CStr`</sub> |
| `vendor_hook` | Original<br><sub>自写</sub> | Regular hook `Registration` unregisters on unload. See [Native hooks and parameters](#native-hooks-and-parameters--原生钩子和参数) for native declarations. The old C half is a one-line macro in `include/rust/vh.h`. Restricted hooks allow at most two registrants. After successful registration the module holds a reference to itself and cannot unload. The final stage of `module!` handles native registration. The old `unsafe register_restricted` still requires the caller to make it the last fallible step of init. New declarations always register with NULL C data and store data in a module static slot. Features that share hooks write `symbol = id` in `#[lunar::hook]`. The old C macro uses `LUNAR_RUST_VH_AS(id, hook, …)`<br><sub>普通钩子 `Registration`（卸载时摘除），原生声明见下文「原生钩子和参数」；旧 C 半边是 `include/rust/vh.h` 的一行宏。受限钩子最多两个注册者，成功后模块持有自身引用，无法卸载；原生注册由 `module!` 的最终阶段负责。旧 `unsafe register_restricted` 仍要求调用方保证是 init 最后一个会失败的步骤；新声明始终以 NULL C data 注册，数据放在模块静态槽。共用钩子的特性在 `#[lunar::hook]` 里写 `symbol = id`，旧 C 宏用 `LUNAR_RUST_VH_AS(id, hook, …)`</sub> |
| `kthread` | Original (shared by both branches and absent from `kernel` on both branches and from mainline)<br><sub>自写（两边共用；两边的 `kernel` 和主线都没有）</sub> | `KThread<T: ThreadFn>` creates a thread and holds a `task_struct` reference. It calls `kthread_stop_put()` on drop or `stop()`. The data lives until the thread exits. `new` boxes the data and `new_static` takes `&'static` data. If the thread is stopped before it starts, `run` never runs (`kthread()` checks the stop flag first and returns `-EINTR`). Put required cleanup after stop. `run` receives a `Context` token with `set_freezable`, `should_stop`, and `wait_freezable(cond)`. Only threads started by `KThread` have a `struct kthread`, so calling these operations elsewhere would dereference a null pointer. They are therefore methods on the token. There is no wait queue. The thread uses freezable interruptible sleep and the waker calls `wake_up()`/`wake_up_process()` after changing the condition. `Context::set_reclaim_flags(on)` changes `PF_MEMALLOC | PF_KSWAPD` only for the current thread. Common helpers are `lunar_rust_helper_shim_kthread_run_get` and `lunar_rust_helper_shim_set_current_state`<br><sub>`KThread<T: ThreadFn>`：建线程并拿住 `task_struct` 引用，drop 或 `stop()` 时 `kthread_stop_put()`，数据活到线程退出；`new`（数据装箱）、`new_static`（`&'static` 数据）。线程在开始前就被停的话 `run` 根本不跑（`kthread()` 先看停止标志，返回 `-EINTR`），必须做的收尾放在 stop 之后。`run` 拿到的 `Context` 令牌上的 `set_freezable`、`should_stop`、`wait_freezable(cond)`（只有 `KThread` 起的线程有 `struct kthread`，别处调这些会空指针，所以不做成自由函数；不用等待队列：可冻结的可中断睡眠，唤醒方改完条件后 `wake_up()`/`wake_up_process()`）。`Context::set_reclaim_flags(on)` 只改本线程的 `PF_MEMALLOC | PF_KSWAPD`；公共 helpers `lunar_rust_helper_shim_kthread_run_get`、`lunar_rust_helper_shim_set_current_state`</sub> |
| `procfs` | Original, shared by both branches<br><sub>自写，两边共用</sub> | `Dir` / `Root` own entries, support seq (`seq_read_iter`), whole-buffer and per-open snapshot reads, and drain callbacks before removal<br><sub>`Dir` / `Root` 拥有条目，支持 seq（`seq_read_iter`）、整段读取和每次打开一份的快照读取，删除先排空回调</sub> |
| `netlink` | Shared by 6.12 and 6.18<br><sub>6.12 和 6.18 共用</sub> | Initial-namespace kernel sockets, scoped datagram input, credential and nonlinear skb reads, owned unicast and multicast messages<br><sub>初始网络命名空间中的内核套接字、作用域受限的数据报接收、凭据和非线性 skb 读取，以及具有所有权的单播和组播消息</sub> |
| `netfilter` | Shared by 6.12 and 6.18<br><sub>6.12 和 6.18 共用</sub> | IPv4/IPv6 local input and output hook registration, scoped transport, socket, request-listener and inode UID views<br><sub>IPv4/IPv6 本地输入和输出钩子注册，以及作用域受限的传输层、套接字、请求对应的监听套接字和 inode UID 视图</sub> |
| `genl` | 6.18 with `CONFIG_LUNAR_RUST_LUNAR_NETWORK`<br><sub>6.18 需开启 `CONFIG_LUNAR_RUST_LUNAR_NETWORK`</sub> | Family-owned policies and `doit` operations, sender metadata, replies and multicast<br><sub>由族持有的策略和 `doit` 操作、发送方元数据、回复和组播</sub> |
| `netdev` and `notifier::netdev`<br><sub>`netdev` 和 `notifier::netdev`</sub> | 6.18 with `CONFIG_LUNAR_RUST_LUNAR_NETWORK`<br><sub>6.18 需开启 `CONFIG_LUNAR_RUST_LUNAR_NETWORK`</sub> | Static rtnetlink and device tables, typed private storage, RTNL-scoped lower devices, RX handler removal after a network grace period, and scoped device notifications<br><sub>静态 rtnetlink 表和设备表、带类型的私有存储、RTNL 作用域内的下层设备、网络宽限期之后才移除的 RX handler，以及作用域内的设备通知</sub> |
| `skb` and `time::Timer`<br><sub>`skb` 和 `time::Timer`</sub> | 6.18 with `CONFIG_LUNAR_RUST_LUNAR_NETWORK`<br><sub>6.18 需开启 `CONFIG_LUNAR_RUST_LUNAR_NETWORK`</sub> | Owned and borrowed packet descriptors with explicit handoff, and address-stable timers with synchronous cancellation and shutdown<br><sub>拥有型和借用型报文描述符（显式移交所有权），以及地址稳定、可同步取消和关闭的定时器</sub> |
| `sysfs` | Original, shared by both branches<br><sub>自写，两边共用</sub> | Reference-counted `KObj`, `Group` with a separate table for each registration, `sysfs!` (including pinned static tables), and page-bounded `SysfsBuf`<br><sub>引用计数 `KObj`、每次注册独立表的 `Group`、`sysfs!`（含固定数据的静态表）、页内 `SysfsBuf`</sub> |
| `sysctl` | Original, shared on 6.12 and 6.18<br><sub>自写，6.12 和 6.18 共用</sub> | `sysctl!` declares a table of typed scalar entries with ranges and handlers; `Table` and `Entry` are the lower layer for arrays, strings and scoped handlers; RAII registration for nested paths<br><sub>`sysctl!` 声明由带类型的标量条目、范围和处理函数组成的表；`Table`、`Entry` 是更底层的写法，用于数组、字符串和作用域受限的处理器；嵌套路径的 RAII 注册</sub> |
| `module_param`, `export`<br><sub>`module_param`、`export`</sub> | Original, shared by both branches<br><sub>自写，两边共用</sub> | `params!` declares module parameters in Rust, with accessors for the module's own code; `#[lunar::export]` generates direct call bridges<br><sub>`params!` 在 Rust 里声明模块参数，并为模块自己的代码生成访问器；`#[lunar::export]` 生成带 id 的直接调用桥</sub> |
| `log` (`pr_*!`)<br><sub>`log`（`pr_*!`）</sub> | Original, shared by both branches<br><sub>自写，两边共用</sub> | `pr_emerg!` to `pr_debug!` and `pr_cont!` print with the log prefix of the invoking crate (`module!`'s `log_prefix`, by default the module name)<br><sub>`pr_emerg!` 到 `pr_debug!` 和 `pr_cont!` 使用调用方 crate 的日志前缀（`module!` 的 `log_prefix`，默认是模块名）</sub> |
| `lunar_core::ext` | Original, shared by both branches, with `CONFIG_LUNAR_CORE_EXT`<br><sub>自写，两边共用，需 `CONFIG_LUNAR_CORE_EXT`</sub> | `task_ext!`, `signal_ext!` and `rq_ext!` bind a feature's own extension area (declared in `[ext]` of its manifest, provided by `core/ext`) to a structure of atomics; a task area can own one heap value per task (`owned` field, `Owned`); `ExtField`, `Slot` and the generated `ext::layout`<br><sub>`task_ext!`、`signal_ext!`、`rq_ext!` 把特性自己的扩展区（在 manifest 的 `[ext]` 里声明，由 `core/ext` 提供）绑定到一个由原子类型组成的结构体；任务区还能每个任务拥有一个堆上的值（`owned` 字段，`Owned`）；另有 `ExtField`、`Slot` 和生成的 `ext::layout`</sub> |
| `lunar_core::stats` | Original, shared by both branches, with `CONFIG_LUNAR_CORE_STATS`<br><sub>自写，两边共用，需 `CONFIG_LUNAR_CORE_STATS`</sub> | `counters!` and `Counters<N>` (per-CPU counters in `.data..percpu`), `Dir`, `File<N>` (`/sys/kernel/lunar/<subsystem>/<feature>/stats`) and `Timed<N>` (overhead timing) over `core/stats`; `Counters::set` writes a line that shows a current value; C equivalent `<lunar/stats.h>`. Generic types only convert and call nongeneric functions, because the C functions are not exported<br><sub>`counters!` 和 `Counters<N>`（放在 `.data..percpu` 的每 CPU 计数）、`Dir`、`File<N>`（`/sys/kernel/lunar/<子系统>/<特性>/stats`）、`Timed<N>`（开销计时），基于 `core/stats`；`Counters::set` 写显示当前值的行；C 对照 `<lunar/stats.h>`。C 函数不导出，所以泛型只做类型转换、调非泛型函数</sub> |
| `lunar_core::state` | Original, shared by both branches, with `CONFIG_LUNAR_CORE_STATE`<br><sub>自写，两边共用，需 `CONFIG_LUNAR_CORE_STATE`</sub> | Typed reads of the display, charging, thermal, top_app, category and power_mode state, `subscribe` with an `Observer` (process context, unsubscribed on drop) and `Provider` with a priority over `core/state`; C equivalent `<lunar/state.h>`<br><sub>display、charging、thermal、top_app、category、power_mode 状态的类型化读取，`subscribe` 加 `Observer`（进程上下文回调，drop 即退订），带优先级的 `Provider`，基于 `core/state`；C 对照 `<lunar/state.h>`</sub> |
| `lunar_core::ctx` | Original, shared by both branches, with `CONFIG_LUNAR_CORE_CTX`<br><sub>自写，两边共用，需 `CONFIG_LUNAR_CORE_CTX`</sub> | `of(task)` (thread group, RenderThread mark or any hint, reference tier, `hint(Hint)`), `proc(task)` (a consistent copy of the process group and its top-app and freezer times, and the live frozen state), `now_ms()`, and `HintSource` in a static with `claim()` (one claim per hint, `EBUSY` otherwise) and `set(task, on)` (any context, nothing without a claim), whose `HintClaim` clears the hint on every thread when dropped, over `core/ctx`, which keeps the claims (the source passes its address as the owner); C equivalent `<lunar/ctx.h>`. Nothing is generic or inline, because the C functions are not exported<br><sub>`of(task)`（线程分组、RenderThread 名字位或任一提示、参考分级、`hint(Hint)`）、`proc(task)`（进程分组及其进出 top-app、冻结时间的一致快照，加现读的冻结状态）、`now_ms()`，以及放在 static 里的 `HintSource`：`claim()`（每个提示同一时间只能占用一次，否则 `EBUSY`）、`set(task, on)`（任何上下文，没有占用时什么也不做），占用 `HintClaim` 析构时清掉所有线程上的这个提示；基于 `core/ctx`，占用记在 core/ctx 里（来源把自己的地址当 owner 传过去）；C 对照 `<lunar/ctx.h>`。全部非泛型、非内联，因为 C 函数不导出</sub> |
| `lunar_core::boost` | Original, shared by both branches, with `CONFIG_LUNAR_CORE_BOOST`<br><sub>自写，两边共用，需 `CONFIG_LUNAR_CORE_BOOST`</sub> | `Kind` (`Mvp`, `Vip`, `Rt`) and `Global` (`SchedBoost`, `Input`, `Powersave`, `GameFloor`), both non-exhaustive; `grant(task, kind, reason)`, `revoke(task, kind)`, `kinds(task)` (`Kinds::contains`, `Kinds::is_empty`), `grant_global(g, reason)` and `revoke_global(g)` in any context, and `clear_all(kind)` (process context) for a source that unloads, over `core/boost`; reporting a boost changes no decision; C equivalent `<lunar/boost.h>` (`revoke` is `lunar_boost_drop()`). Nothing is generic or inline, because the C functions are not exported<br><sub>`Kind`（`Mvp`、`Vip`、`Rt`）和 `Global`（`SchedBoost`、`Input`、`Powersave`、`GameFloor`），都是 non-exhaustive；`grant(task, kind, reason)`、`revoke(task, kind)`、`kinds(task)`（`Kinds::contains`、`Kinds::is_empty`）、`grant_global(g, reason)`、`revoke_global(g)` 任何上下文可调，会卸载的来源用 `clear_all(kind)`（进程上下文）；基于 `core/boost`；上报提权不改任何决定；C 对照 `<lunar/boost.h>`（`revoke` 对应 `lunar_boost_drop()`）。全部非泛型、非内联，因为 C 函数不导出</sub> |
| `export_args` | Original, shared by both branches<br><sub>自写，两边共用</sub> | Native nullable address/callback and cpumask value adapters; foreign dereferences stay in feature FFI<br><sub>可空原生地址和回调的适配器，以及按值传递 cpumask 的适配器。外部指针的解引用仍在特性 FFI 中</sub> |
| `task` | Original, shared by both branches<br><sub>自写，两边共用</sub> | `Current` without a stored pointer, `CurrentExt`, queries for PID, UID, and freezer state, RCU walks of processes and threads, PID lookup under RCU and counted `try_get`, `UserRef`, `capable`, `in_interrupt`, and build-claimed `OemSlot` words<br><sub>不保存指针的 `Current`、`CurrentExt`、PID/UID 与冻结状态查询，RCU 下遍历进程和线程，RCU 下按 PID 查找和计数的 `try_get`，`UserRef`，`capable`、`in_interrupt`，以及构建时登记的 `OemSlot` 字</sub> |
| `binder` | Original, shared by both branches, with `CONFIG_ANDROID_BINDER_IPC`<br><sub>自写，两边共用，需 `CONFIG_ANDROID_BINDER_IPC`</sub> | Views of the Binder driver's private objects that the binder hooks and locked walks lend (`Proc`, `Thread`, `Buffer`, `Node`, `Work`, `TransactionData`, `Alloc`, and a transaction by state: `Fresh`, `Transaction`, `Pending`, `Outgoing`), the process list (`ProcList`), and guards that prove the lock on the locked fields: `ProcListGuard`, `ProcGuard`/`ProcLocked`, `ThreadLocked`, `TransactionGuard`. Branch layouts stay inside: `need_reply()` reads 6.12's bit and 6.18's `!is_async && !is_reply`. See [binder](#binder)<br><sub>Binder 驱动私有对象的视图，由 binder 钩子和加锁遍历借出（`Proc`、`Thread`、`Buffer`、`Node`、`Work`、`TransactionData`、`Alloc`，事务按状态分 `Fresh`、`Transaction`、`Pending`、`Outgoing`），进程表（`ProcList`）；带锁字段要经守卫证明持锁：`ProcListGuard`、`ProcGuard`/`ProcLocked`、`ThreadLocked`、`TransactionGuard`。分支布局差异在里面消化：`need_reply()` 在 6.12 读位，在 6.18 是 `!is_async && !is_reply`。见下文「binder」</sub> |
| `mm::{stat, folio}` | Original, shared by both branches<br><sub>自写，两边共用</sub> | Global counters and read-only access to folio page counts and mapcount. Exposes no LRU modification<br><sub>全局计数与只读 folio 页数、mapcount；不暴露 LRU 修改</sub> |
| `cgroup` | Original, shared by both branches<br><sub>自写，两边共用</sub> | `MemCgroupRef` holds a css reference. Supports comparison of the last component of a cpuset name. `Subsys`, `Taskset` and `Css` borrow the arguments of `android_vh_cgroup_attach`; `Charge` is the slot of `android_vh_mem_cgroup_charge`<br><sub>`MemCgroupRef` 拿住 css 引用，cpuset 末段名称比较；`Subsys`、`Taskset`、`Css` 借用 `android_vh_cgroup_attach` 的参数；`Charge` 是 `android_vh_mem_cgroup_charge` 的计费槽</sub> |
| `cgroup::files`, `eventfd`, `lru` | Original, shared by both branches; `MemCgroup::move_charges` and `ChargeMover::to_root` 6.12 only<br><sub>自写，两边共用；`MemCgroup::move_charges`、`ChargeMover::to_root` 只有 6.12</sub> | `cgroup!` cgroup v1 files of the memory and the cpu controller; eventfd references and an RCU slot; batched isolation from the file LRU of one memcg on one node<br><sub>`cgroup!` 声明内存控制器和 cpu 控制器的 cgroup v1 文件；eventfd 引用和 RCU 槽；按批从一个 memcg 在一个节点上的文件 LRU 隔离页</sub> |
| `page_cache` | Original, 6.12 only<br><sub>自写，只有 6.12</sub> | Batched walks of a mapping's page cache, the inode and opened file behind it, the OEM page flags and inode bits, a folio's private word and LRU isolation of one folio<br><sub>按批走一个 mapping 的页缓存，背后的 inode 和打开的文件，OEM 页标志和 inode 位，folio 的 private 字，以及隔离单个 folio</sub> |
| `sync::{BitLockClass, BitLockGuard}`, `sync::atomic::AtomicAdd` | Original, 6.12 only<br><sub>自写，只有 6.12</sub> | Spin locks in one bit of a word with a lockdep class, and counter adds with no ordering (C `atomic_add()`); on arm64 the add is one LSE instruction and the lock is inline without lock debugging or sanitizers (see [C-owned locks and delayed work](#c-owned-locks-and-delayed-work--c-拥有的锁与延迟工作))<br><sub>放在字里一位的自旋锁（带 lockdep 类），和不排序的计数加法（C `atomic_add()`）；arm64 上加法是一条 LSE 指令，锁在不开锁调试和 sanitizer 时内联（见下文「C 拥有的锁与延迟工作」）</sub> |
| `cpu`, `cpuhp`, `cpufreq`<br><sub>`cpu`、`cpuhp`、`cpufreq`</sub> | Original, shared by both branches<br><sub>自写，两边共用</sub> | capacity, possible CPU, online snapshots, current affinity, cross-CPU calls (`call_on`, `OnlineCpus::on_each`), the CPU stopper (`stop_machine`, `stop_one`, `stop_one_nowait`), CPU hotplug states (`cpuhp!`), and reference-counted `PolicyRef`<br><sub>capacity、possible CPU、online 快照、当前 affinity、跨 CPU 调用（`call_on`、`OnlineCpus::on_each`）、CPU stopper（`stop_machine`、`stop_one`、`stop_one_nowait`）、CPU 热插拔状态（`cpuhp!`），以及引用计数的 `PolicyRef`</sub> |
| `cpumask` | Port of r75 `rust/kernel/cpumask.rs`<br><sub>r75 `rust/kernel/cpumask.rs` 移植</sub> | Adds minimal `CpuId` support and adapts allocation. Both branches share the port, including `lunar::cpumask::CpuId`<br><sub>加最小 `CpuId` 配套和分配适配；两边共用这份移植，含 `lunar::cpumask::CpuId`</sub> |
| `sched::{domains, Domain, RootDomain}`, `em`<br><sub>`sched::{domains, Domain, RootDomain}`、`em`</sub> | Original, shared by both branches; `em` with `CONFIG_ENERGY_MODEL`<br><sub>自写，两边共用；`em` 需 `CONFIG_ENERGY_MODEL`</sub> | Read-only views of the scheduling domains of a CPU under an RCU guard (`for_each_domain`), the root domain of a locked runqueue (`RqLocked::rd()`), and the CPU energy model (`em::Pd::of(cpu)`, performance states under an RCU guard)<br><sub>只读视图：在 RCU 守卫下遍历某 CPU 的调度域（`for_each_domain`）、持锁运行队列的根域（`RqLocked::rd()`）、CPU 能耗模型（`em::Pd::of(cpu)`，性能状态在 RCU 守卫下读）</sub> |
| `module!` | Shared lunar front end<br><sub>共用的 lunar 前端</sub> | Adds final restricted-hook registration on both kernels and delegates to the kernel proc macro; converts `authors: [..]` to `author:` on 6.12. `modinfo: [..]` adds `.modinfo` lines; `permanent: true` emits lunar's own skeleton (see [Permanent modules](#permanent-modules--永久模块))<br><sub>两个内核都在最终阶段注册受限钩子，并委托给内核的过程宏。在 6.12 上把 `authors: [..]` 转成 `author:`。`modinfo: [..]` 增加 `.modinfo` 行；`permanent: true` 由 lunar 自己生成模块骨架（见[永久模块](#permanent-modules--永久模块)）</sub> |

Network registration is a module-lifetime boundary: retain the owner in
module state and drop it in process context, never from its callback.
Owned netlink messages and callback-scoped packet views are safe to use
without handling raw skb or socket pointers. The safe listener accessor
excludes BPF-prefetched syncookie requests, which do not pin their listeners.<br>
<sub>网络注册的生命周期由模块管理。把注册对象保存在模块状态里，在进程上下文中释放，不能在它自己的回调中释放。具有所有权的 netlink 消息和仅在回调内有效的数据包视图都可以安全使用，无需处理 skb 或套接字裸指针。安全的监听套接字访问接口会排除 BPF 预取的 syncookie 请求，因为这类请求不会持有监听套接字的引用。</sub>

The 6.18 network option adds batch registration to `netfilter::Registration`.
The owner unregisters the full set and drains callbacks before releasing its operations.
Packet views provide bounds-checked nonlinear reads, interface snapshots, socket
owner UID, and an skb-scoped conntrack borrow. Access to conntrack OEM storage
requires the caller to own the slot's synchronization protocol.<br>
<sub>6.18 的网络选项为 `netfilter::Registration` 加了批量注册。注册对象先注销整组钩子并等所有回调结束，再释放操作表。数据包视图支持带边界检查的非线性读取，提供接口快照、套接字所有者 UID 和仅在 skb 生命周期内有效的 conntrack 借用。访问 conntrack 的 OEM 存储时，调用方必须负责该槽位的同步。</sub>

`genl::Family` is a static definition with an owned, pinned registration. The
generic netlink core serializes commands and validates attributes. A request can
reply to its sender or use its namespace for multicast. Messages free their skb
on construction error and transfer ownership to the transport on send. Callers
in atomic context use `Allocation::Atomic`. Family teardown first withdraws the
registration from multicast producers and then waits for kernel callbacks.<br>
<sub>`genl::Family` 是静态定义，配有具有所有权且固定的注册对象。generic netlink 核心串行处理命令并校验属性。请求可以回复发送方，也可以在发送方的命名空间内组播。构造消息失败时释放 skb，发送时把所有权交给传输层。原子上下文中的调用方使用 `Allocation::Atomic`。拆除族时，先让组播生产方停止使用该注册，再等内核回调结束。</sub>

Request GPIO descriptors and configure direction in process context. `Line<Input>::irq`
retains the line request, and `Line<Output, Atomic>` allows non-sleeping writes after a
capability check. `Threaded` clears the wake IRQ and drains its thread on drop. Use `Wakeup`
and the returned `Awake` guard to balance wakeup holds around deferred work.<br>
<sub>在进程上下文中申请 GPIO 描述符并设置方向。`Line<Input>::irq` 保留对 GPIO 线的申请，`Line<Output, Atomic>` 通过能力检查后可执行不睡眠的写入。`Threaded` 释放时清除唤醒 IRQ 并等中断线程处理完。用 `Wakeup` 和返回的 `Awake` 守卫，在延迟工作前后成对地保持和放开唤醒。</sub>

Build a `chrdev` operations table with `chrdev_ops!` in the owning module. Character
registration and class groups are process-context owners. Revoke hardware access in the
driver before dropping the registration. Open files retain the data and can report removal
until VFS releases them. Poll handlers can register a `PollCondVar` with the supplied `PollTable`.<br>
<sub>在所属模块中用 `chrdev_ops!` 生成 `chrdev` 操作表。字符设备的注册对象和设备类的属性组由进程上下文管理。释放注册对象前，先在驱动中撤销硬件访问。已打开的文件会保留数据，并可报告设备已移除，直到 VFS 释放这些文件。poll 处理器可以用传入的 `PollTable` 注册 `PollCondVar`。</sub>

With `CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT`, `cpu::with_online_cpus` holds CPU hotplug for a
snapshot, and the `OnlineCpus` methods `on_each` and `all_present` run inside it. A built-in
feature selects the option; a module feature cannot (its Kconfig is not the kernel's), so the
profile sets it in `[defconfig]`. Copy a policy's `related_cpus` into a `StackCpumask` via `PolicyRef::copy_related_cpus`.
Use `cpu::set_current_affinity` after the snapshot closure returns.<br>
<sub>开启 `CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT` 时，`cpu::with_online_cpus` 在取快照期间阻止 CPU 热插拔，`OnlineCpus` 的 `on_each` 和 `all_present` 在快照闭包里调用。内建特性用 select 开启这个选项；模块特性的 Kconfig 不在内核的 Kconfig 里，select 不了，要由 profile 在 `[defconfig]` 里设置。通过 `PolicyRef::copy_related_cpus` 把策略的 `related_cpus` 复制到 `StackCpumask`。快照闭包返回后再用 `cpu::set_current_affinity`。</sub>

After the 6.12 baseline upgrade, the crate began re-exporting these items from `kernel`.<br>
<sub>升级 6.12 基线后，这些接口直接从 `kernel` 重新导出。</sub>

## Scheduler Interfaces · 调度器接口

The native scheduler hook catalogue uses the r73 scheduler, cpufreq and cpuset
prototypes. Registrations have independent identities and use NULL C callback
data. Restricted callbacks retain their defining module. Output bools remain
callback-local borrows. Each entry cites its r73 call sites, the locks held there and why each
borrow is valid. The entries that WALT adds (the second and third rows below) have only v6_12
bindgen lines: no 6.18 feature uses them yet, and the first one adds its lines (the prototype
check catches drift).<br>
<sub>原生调度器钩子目录采用 r73 的调度器、cpufreq 和 cpuset 原型。各注册有独立标识，C 回调数据为 NULL。受限回调持有定义它们的模块引用，输出 bool 只在回调内借用。每个条目都注明 r73 的调用点、调用时持有的锁以及每个借用为何有效。为 WALT 新增的条目（下表第二、三行）只有 v6_12 的 bindgen 行：还没有 6.18 特性使用它们，第一个使用者再加自己的行（原型检查会发现偏差）。</sub>

| File<br><sub>文件</sub> | Public interface and ownership<br><sub>公开接口与所有权</sub> |
|---|---|
| `src/sys/hooks/sched.rs` | Wakeup, fork, cpufreq and affinity hooks with callback-local argument borrows; the plain `sched_switch` tracepoint (`preempt`, `&Task` prev and next, `prev_state`), which runs in `__schedule()` with IRQs off and the runqueue lock held<br><sub>唤醒、fork、cpufreq 和亲和性钩子，参数借用仅在回调中有效；普通 tracepoint `sched_switch`（`preempt`、前后两个 `&Task`、`prev_state`），在 `__schedule()` 中关中断并持有运行队列锁时运行</sub> |
| `src/sys/hooks/sched_core.rs` | The scheduler-core rows of the hook catalogue that WALT registers (r73 prototypes and call sites; only the 6.12 allowlist has their lines, no 6.18 user expands them yet): task placement (`android_rvh___set_task_cpu`, `android_rvh_set_task_cpu`), `android_rvh_enqueue_task` and `android_rvh_dequeue_task`, `android_rvh_do_sched_yield`, `android_rvh_schedule` and `android_rvh_tick_entry`, which take `&RqLocked` because every call site holds that runqueue's lock; `android_vh_scheduler_tick`, called after the tick drops the lock, takes `&Rq`; wakeup, exec, hotplug and cpu cgroup hooks with `&Task`, fork hooks with `&task::Unpublished` (`sched_fork_init`, and `android_rvh___set_task_cpu`, which also runs while a fork can still fail), `&cgroup::Taskset`, `&cgroup::Css` and `&mut bool` outputs. `android_vh_cpu_cgroup_css_free` passes the css address only: the css is already queued for an RCU free when C calls it. `android_rvh_schedule_bug` passes `Option<&Task>` (C passes current or NULL)<br><sub>WALT 注册的调度器核心钩子目录条目（r73 原型和调用点；只有 6.12 allowlist 有它们的行，6.18 还没有使用者展开它们）：任务放置（`android_rvh___set_task_cpu`、`android_rvh_set_task_cpu`），`android_rvh_enqueue_task` 和 `android_rvh_dequeue_task`，`android_rvh_do_sched_yield`，`android_rvh_schedule` 和 `android_rvh_tick_entry` 取 `&RqLocked`，因为每个调用点都持有该运行队列的锁；`android_vh_scheduler_tick` 在 tick 放锁之后调用，取 `&Rq`；唤醒、exec、热插拔和 cpu cgroup 钩子取 `&Task`，fork 钩子取 `&task::Unpublished`（`sched_fork_init`，以及 `android_rvh___set_task_cpu`：它也在 fork 仍可能失败时运行），`&cgroup::Taskset`、`&cgroup::Css` 和 `&mut bool` 输出。`android_vh_cpu_cgroup_css_free` 只传 css 地址：C 调用它时这个 css 已经排进 RCU 释放。`android_rvh_schedule_bug` 传 `Option<&Task>`（C 传 current 或 NULL）</sub> |
| `src/sys/hooks/sched_fair.rs`, `sched_rt.rs`, `sched_topology.rs` | The CFS, load-balance, real-time, topology and placement hooks that WALT registers, and the plain `sched_overutilized_tp` tracepoint (`&RootDomain`, `overutilized`). A runqueue is `&RqLocked` only where every r73 caller holds its lock (`update_misfit_status`, `check_preempt_wakeup_fair`, `replace_next_task_fair`, `sched_newidle_balance`), else `&Rq` (`sched_nohz_balancer_kick`); tasks are `&Task`, masks `&Cpumask` (`&mut` for `find_lowest_rq`'s per-CPU scratch), `find_busiest_queue`'s result `&mut Option<&'static Rq>`, initialized stack outputs `&mut`, `update_cpu_capacity`'s capacity, which C divides by, a `&mut cpu::CapacitySlot` that only takes 1 to 1024 (`SCHED_CAPACITY_SCALE`), so group sums cannot wrap to zero either. A CPU number that C uses as an index unchecked is a `&mut cpu::Slot` (`select_task_rq_{fair,rt}`, `find_lowest_rq`, `get_nohz_timer_target`): `set` takes a `cpu::PossibleCpu`, `get` reads it back; `find_new_ilb`'s is a `&mut cpu::IlbSlot`, which also takes `clear()` (-1, kick no CPU); `rto_next_cpu` and `set_cpus_allowed_by_task` stay integers because C checks them against `nr_cpu_ids`. Objects without a view (`sched_entity`, `sched_group`, `rq_flags`) and `replace_next_task_fair`'s next task stay raw<br><sub>WALT 注册的 CFS、负载均衡、实时、拓扑和放置钩子，以及普通 tracepoint `sched_overutilized_tp`（`&RootDomain`、`overutilized`）。只有 r73 的所有调用点都持有运行队列锁时运行队列才是 `&RqLocked`（`update_misfit_status`、`check_preempt_wakeup_fair`、`replace_next_task_fair`、`sched_newidle_balance`），否则是 `&Rq`（`sched_nohz_balancer_kick`）；任务是 `&Task`，掩码是 `&Cpumask`（`find_lowest_rq` 的每 CPU 临时掩码是 `&mut`），`find_busiest_queue` 的结果是 `&mut Option<&'static Rq>`，已初始化的栈上输出是 `&mut`，`update_cpu_capacity` 的容量会被 C 当除数，是只收 1 到 1024（`SCHED_CAPACITY_SCALE`）的 `&mut cpu::CapacitySlot`，各组求和也不会回绕成零。C 不检查就当下标用的 CPU 号是 `&mut cpu::Slot`（`select_task_rq_{fair,rt}`、`find_lowest_rq`、`get_nohz_timer_target`）：`set` 收 `cpu::PossibleCpu`，`get` 读回；`find_new_ilb` 的是 `&mut cpu::IlbSlot`，另有 `clear()`（-1，不唤醒任何核）；`rto_next_cpu` 和 `set_cpus_allowed_by_task` 仍是整数，因为 C 会拿它和 `nr_cpu_ids` 比较。没有视图的对象（`sched_entity`、`sched_group`、`rq_flags`）和 `replace_next_task_fair` 的下一个任务保持裸指针</sub> |
| `src/sys/hooks/preempt.rs`, `cpuidle.rs`, `qos.rs`, `mutex.rs` | `android_rvh_{preempt,irqs}_{disable,enable}` (two caller addresses; the body runs inside every preemption or IRQ toggle of the CPU and may only touch this CPU's plain data: no lock, sleep, allocation, print or traced call), `android_vh_cpu_idle_{enter,exit}` (idle task, IRQs off; `enter` gets the state index by value: C indexes the driver's state table with it unchecked), `android_vh_freq_qos_{add,update,remove}_request` (the request type as `Option<cpufreq::Limit>`) and `android_vh_alter_mutex_list_add` (all raw: setting `already_on_list` without linking the waiter corrupts the wait list)<br><sub>`android_rvh_{preempt,irqs}_{disable,enable}`（两个调用者地址；函数体在本 CPU 每次开关抢占或中断时运行，只能动本 CPU 的普通数据：不能拿锁、睡眠、分配内存、打印或调用可被跟踪的函数），`android_vh_cpu_idle_{enter,exit}`（idle 任务、关中断；`enter` 按值拿状态下标：C 不检查就用它索引驱动的状态表），`android_vh_freq_qos_{add,update,remove}_request`（请求类型为 `Option<cpufreq::Limit>`）和 `android_vh_alter_mutex_list_add`（全为裸指针：只置 `already_on_list` 而不链入等待者会破坏等待队列）</sub> |
| `src/kernel/sched.rs` | `Rq::of(cpu)` (`cpu_rq`) and its `READ_ONCE` snapshots `cpu()`, `nr_running()`, `cfs_nr_running()`, `rt_nr_running()`, `capacity()`, `curr(&rcu)`; the guards `rq.lock()` (`rq_lock_irqsave`), `Rq::double_lock(a, b)` (IRQ save and `double_rq_lock`) and `TaskRqGuard`, which are `!Send`, implement `cpu::Pinned`, assert through lockdep that the lock is not held yet, and hand out `&RqLocked` (`clock()`, `clock_task()`, `update_clock()`, `curr()`, `cfs_tasks()`) for their own borrow; under a guard or a lent `&RqLocked`, do not sleep, print or wake a task, and drop nested guards in reverse order; field offsets come from Clang (`bindgen/sched.h`)<br><sub>`Rq::of(cpu)`（`cpu_rq`）及其 `READ_ONCE` 快照 `cpu()`、`nr_running()`、`cfs_nr_running()`、`rt_nr_running()`、`capacity()`、`curr(&rcu)`；守卫 `rq.lock()`（`rq_lock_irqsave`）、`Rq::double_lock(a, b)`（保存中断并 `double_rq_lock`）和 `TaskRqGuard` 都不是 `Send`，实现 `cpu::Pinned`，用 lockdep 断言锁尚未被持有，并在自身借用期内给出 `&RqLocked`（`clock()`、`clock_task()`、`update_clock()`、`curr()`、`cfs_tasks()`）；持守卫或钩子借出的 `&RqLocked` 时不能睡眠、打印或唤醒任务，嵌套守卫按相反顺序释放；字段偏移由 Clang 给出（`bindgen/sched.h`）</sub> |
| `src/kernel/task.rs` | Scheduler fields of `Task`, read racily as in C unless `task.rq_lock()` (`task_rq_lock`) is held: `on_rq() -> OnRq`, `cpu()`, `class() -> Class`, `cpus_ptr()`, `nr_cpus_allowed()`, `wake_cpu()`, `in_iowait()`. `task::Unpublished` is a task that `copy_process()` may not have made visible yet (`dup_task_struct`, `sched_fork`, `sched_fork_init`, `finish_prio_fork`, `__set_task_cpu`): it has `policy`, `priority`, `normal_prio`, `comm` and `fix_timer_slack`, no ID getters (the earliest of these hooks run before the child's IDs are assigned and see the parent's), and no way to take a reference, because a failed fork frees the task whatever its count. `VendorSlot` and `OemSlot` reach its words with `get_unpublished`/`set_unpublished`<br><sub>`Task` 的调度字段，和 C 一样不持 `task.rq_lock()`（`task_rq_lock`）时是无锁读：`on_rq() -> OnRq`、`cpu()`、`class() -> Class`、`cpus_ptr()`、`nr_cpus_allowed()`、`wake_cpu()`、`in_iowait()`。`task::Unpublished` 是 `copy_process()` 可能还没公开的任务（`dup_task_struct`、`sched_fork`、`sched_fork_init`、`finish_prio_fork`、`__set_task_cpu`）：有 `policy`、`priority`、`normal_prio`、`comm` 和 `fix_timer_slack`，没有 ID 的读法（最早的几个钩子在子任务分到 ID 之前运行，读到的是父任务的），也没有拿引用的办法，因为 fork 失败时不管计数多少都会释放任务。`VendorSlot` 和 `OemSlot` 用 `get_unpublished`/`set_unpublished` 读写它的字</sub> |
| `src/sys/hooks/power.rs` | The `cpu_frequency` trace event (`frequency` in kHz, `cpu`), from CPUFreq frequency changes and fast switches; the probe may run with interrupts off and, from fast switch, under the runqueue's raw spinlock; the `cpu_frequency_limits` trace event (`&cpufreq::Policy`), from `cpufreq_set_policy()` under the policy's semaphore, with preemption off in the probe<br><sub>`cpu_frequency` trace 事件（`frequency` 单位 kHz、`cpu`），来自 CPUFreq 调频和快速切换；探针可能在关中断时运行，快速切换时还持有运行队列的 raw spinlock；`cpu_frequency_limits` trace 事件（`&cpufreq::Policy`），来自持有策略信号量的 `cpufreq_set_policy()`，探针运行时关抢占</sub> |

Scheduling domains, root domains and the energy model are read-only views.
Domains and energy model tables are replaced under RCU, so their borrows last
as long as an `rcu::Guard`; a runqueue's root domain is replaced only under the
runqueue lock, so it is borrowed from `&RqLocked`. CPU performance domains are
never unregistered and are `'static`.<br>
<sub>调度域、根域和能耗模型都是只读视图。调度域和能耗模型的状态表在 RCU 下替换，借用以 `rcu::Guard` 为限；运行队列的根域只在持有该运行队列锁时替换，从 `&RqLocked` 借出。CPU 的性能域从不注销，是 `'static`。</sub>

| File<br><sub>文件</sub> | Public interface and ownership<br><sub>公开接口与所有权</sub> |
|---|---|
| `src/kernel/sched/domain.rs` | `sched::domains(cpu, &rcu::Guard)` (C `for_each_domain`) yielding `&Domain` with `span()`, `flags()` (`DomainFlags`, the `SD_*` bits both branches have) and `level()`; `RqLocked::rd()` yielding `&RootDomain` with `overloaded()`, `overutilized()` (`READ_ONCE` snapshots) and `span()`<br><sub>`sched::domains(cpu, &rcu::Guard)`（C 的 `for_each_domain`）给出 `&Domain`，有 `span()`、`flags()`（`DomainFlags`，两个分支都有的 `SD_*` 位）和 `level()`；`RqLocked::rd()` 给出 `&RootDomain`，有 `overloaded()`、`overutilized()`（`READ_ONCE` 快照）和 `span()`</sub> |
| `src/kernel/em.rs` | `em::Pd::of(cpu) -> Option<&'static Pd>` (`em_cpu_get`), `Pd::span()`, `Pd::states(&rcu::Guard) -> &[PerfState]` (`em_perf_state_from_pd`), `PerfState::{frequency, power, performance, cost, flags, inefficient}`<br><sub>`em::Pd::of(cpu) -> Option<&'static Pd>`（`em_cpu_get`）、`Pd::span()`、`Pd::states(&rcu::Guard) -> &[PerfState]`（`em_perf_state_from_pd`）、`PerfState::{frequency, power, performance, cost, flags, inefficient}`</sub> |

The export argument adapters, module notifier and symbol handles are shared by
6.12 and the 6.18 facade.<br>
<sub>导出参数适配器、模块通知器与符号句柄由 6.12 和 6.18 门面共用。</sub>

| File<br><sub>文件</sub> | Public interface and ownership<br><sub>公开接口与所有权</sub> |
|---|---|
| `src/sys/glue.rs` | `#[lunar::c_fn]`, `static_srcu!`, `percpu_spinlock!`, `percpu_rwlock!` and `atomic_notifier_head!`: declarations the build tool reads to generate object glue; `#[lunar::c_fn]` also defines the Rust body through the hidden `__c_fn!` and `atomic_notifier_head!(name: Data)` also declares the chain's typed handle `name` (`notifier::AtomicHead<Data>`), the others are compile-time checks only<br><sub>`#[lunar::c_fn]`、`static_srcu!`、`percpu_spinlock!`、`percpu_rwlock!` 和 `atomic_notifier_head!`：构建工具生成对象胶水时读取的声明；`#[lunar::c_fn]` 还经隐藏的 `__c_fn!` 定义 Rust 函数体，`atomic_notifier_head!(name: Data)` 还声明这条链的带类型句柄 `name`（`notifier::AtomicHead<Data>`），其余只做编译期检查</sub> |
| `src/sys/export_args.rs` | Nullable native address/callback and by-value cpumask export adapters; address conversion creates no foreign references and never calls callbacks<br><sub>可空原生地址和回调的导出适配器，以及按值传递 cpumask 的导出适配器。转换地址时不会创建对外部对象的引用，也不会调用回调</sub> |
| `src/kernel/notifier.rs` | `ModuleObserver::going(&CStr)` receives the provider name during GOING, before module text is released; unregister drains callbacks<br><sub>`ModuleObserver::going(&CStr)` 在 GOING 阶段收到提供方模块名，此时模块代码还未释放。注销时等回调全部结束</sub> |
| `src/sys/symbol.rs` | Consumer-defined `Provider` entries, `Symbol::from_acquired` and `SymbolSlot::{publish, with, clear}`<br><sub>使用方定义的 `Provider` 条目、`Symbol::from_acquired` 和 `SymbolSlot::{publish, with, clear}`</sub> |

`Symbol::from_acquired` requires the exact provider ABI and one strong module
reference balanced by `__symbol_put`. `publish` transfers that reference into a slot;
`with` borrows it under RCU; `clear` unpublishes and drains readers before releasing it.
`close` permanently prevents publication. Resolved handles pin providers, so ordinary
unload may be refused before GOING; notifier support alone does not prove reload support.
Consumer-specific resolvers and foreign dereferences remain in registered feature FFI.<br>
<sub>`Symbol::from_acquired` 要求 ABI 与目录完全匹配，并持有一个由 `__symbol_put` 配对释放的模块强引用。`publish` 把引用转交给槽位，`with` 在 RCU 保护下借用它，`clear` 撤下引用并等读者全部退出后再释放。`close` 永久禁止发布。解析得到的句柄会持有提供方模块的引用，因此普通卸载可能在进入 GOING 前就被拒绝。仅支持通知器不足以证明支持重载。各使用方专用的符号解析和外部指针解引用仍放在已注册的特性 FFI 中。</sub>

## Differences from the 6.18 `kernel` crate · 和 6.18 `kernel` crate 的差异

| Item<br><sub>项</sub> | 6.18 | lunar |
|---|---|---|
| Paths<br><sub>路径</sub> | `kernel::device`, `kernel::platform`, and others<br><sub>`kernel::device`、`kernel::platform` 等</sub> | `lunar::device`, `lunar::platform`, and others. For `ARef`, use `lunar::sync::aref::ARef` (or `kernel::types::ARef`)<br><sub>`lunar::device`、`lunar::platform` 等；`ARef` 用 `lunar::sync::aref::ARef`（或 `kernel::types::ARef`）</sub> |
| `cpumask` | `kernel::cpumask`, with `CpuId` in `kernel::cpu`<br><sub>`kernel::cpumask`，`CpuId` 在 `kernel::cpu`</sub> | Ported from r75, built on both branches. Cpumask is a borrow, CpumaskVar owns its storage, and offstack allocation is adapted for r73<br><sub>r75 移植，两个分支都编；Cpumask 是借用，CpumaskVar 拥有存储，offstack 分配适配 r73</sub> |
| Common shims<br><sub>公共垫片</sub> | Shares source with 6.12. CurrentTask also implements CurrentExt, and the module_attribute parameter is const<br><sub>和 6.12 共用源码；CurrentExt 另实现于 CurrentTask，module_attribute 参数为 const</sub> | On 6.12, the Current token does not cache the task pointer, and the module_attribute parameter is mutable. src/compat/ handles these differences<br><sub>6.12 上 Current 令牌不缓存任务指针，module_attribute 参数可变；差异收在 src/compat/</sub> |
| `time` types<br><sub>`time` 类型</sub> | `kernel::time`<br><sub>`kernel::time`</sub> | lunar uses its own types on both branches, which cannot be mixed with `kernel::time` types. `RawHrTimerCallback::run` (the layer C calls) returns the transparent wrapper `RawHrTimerRestart` with `#[cfi_encoding = "15hrtimer_restart"]`. The module's implementation of `HrTimerCallback::run` stays unchanged (expected `0xe3cff753` = `_ZTSF15hrtimer_restartP7hrtimerE.normalized`). The code converts the callback to the bindgen function pointer type only where it passes it to C<br><sub>两个分支都用 lunar 自己的类型，和 `kernel::time` 不能混用；`RawHrTimerCallback::run`（C 调的那层）返回 `#[cfi_encoding = "15hrtimer_restart"]` 的透明包装 `RawHrTimerRestart`，模块实现的 `HrTimerCallback::run` 不变（期望 `0xe3cff753` = `_ZTSF15hrtimer_restartP7hrtimerE.normalized`），只在交给 C 的一处转成 bindgen 的函数指针类型</sub> |
| `debugfs`, `firmware`, `i2c`, `pwm`<br><sub>`debugfs`、`firmware`、`i2c`、`pwm`</sub> | Also uses the `lunar::` versions (same source). r75 `kernel::debugfs` leaves the fops owner unset. The configuration leaves `kernel::firmware` disabled. `kernel` lacks i2c and pwm abstractions. `module_firmware!` is only for loadable modules (the entries have no module name prefix)<br><sub>也用 `lunar::` 的（同一份源码）：r75 的 `kernel::debugfs` 不设 fops owner，`kernel::firmware` 没编（配置关），`kernel` 没有 i2c 和 pwm 抽象；`module_firmware!` 只供可加载模块（条目不带模块名前缀）</sub> | Same as 6.18<br><sub>同左</sub> |
| Module-owned debugfs `Dir`<br><sub>模块持有的 debugfs `Dir`</sub> | r75 `kernel::debugfs` leaves the fops owner NULL, so a later close can read freed fops after module unload.<br><sub>r75 的 `kernel::debugfs` 将 fops owner 留为 NULL，因此模块卸载后再关闭文件时可能读到已释放的 fops。</sub> | `Dir` pins the instantiating module through `__this_module`. Use `ResidentDir` for builtins. To display locked data, acquire the lock in a `read_callback_file` callback.<br><sub>`Dir` 通过 `__this_module` 持有创建它的模块的引用。内建代码用 `ResidentDir`。要显示受锁保护的数据，在 `read_callback_file` 的回调里加锁。</sub> |
| PWM chip<br><sub>PWM 芯片</sub> | r75 `kernel` lacks a pwm abstraction and also uses `lunar::pwm`<br><sub>r75 的 `kernel` 没有 pwm 抽象，也用 `lunar::pwm`</sub> | The owner is the module that calls `register()` (loadable modules only, as built-in code fails to link). Nongeneric code in lunar makes all calls to the PWM core, so modules need no import of the "PWM" namespace. `chip->atomic` is always false<br><sub>owner 是调用 `register()` 的模块（只供可加载模块，内建代码链接不过）；PWM 核心的调用都在 lunar 的非泛型代码里，模块不用导入 "PWM" 命名空间；`chip->atomic` 恒为假</sub> |
| `device::Device` | `kernel::device::Device` | lunar uses its own type on both branches. Use `.as_ref()` to get a `&kernel::device::Device`, and `<&lunar::device::Device>::from(dev)` for the reverse conversion<br><sub>两个分支都是 lunar 自己的类型；要 `&kernel::device::Device` 时用 `.as_ref()`，反过来 `<&lunar::device::Device>::from(dev)`</sub> |
| ACPI | `acpi::IdTable`, `Driver::ACPI_ID_TABLE`<br><sub>`acpi::IdTable`、`Driver::ACPI_ID_TABLE`</sub> | Supports only OF (on both branches, `lunar::i2c` has only I2C and OF tables)<br><sub>没有，只支持 OF（`lunar::i2c` 两边都只有 I2C 和 OF 表）</sub> |
| `module!`, `module_platform_driver!` / `module_driver!`<br><sub>`module!`、`module_platform_driver!` / `module_driver!`</sub> | `authors: [..]`, `InPlaceModule`<br><sub>`authors: [..]`，`InPlaceModule`</sub> | `lunar::module!` takes `authors: [..]` (or leaves it out for the default), not `author`; `module_platform_driver!` also accepts `author: ".."`. `authors` records only the first entry (6.12 `module!` has a single author). On 6.12 the module type is the regular `kernel::Module`; on 6.18 `module_driver!` builds r75's `InPlaceModule`<br><sub>`lunar::module!` 写 `authors: [..]`（取默认值时不写），不认 `author`；`module_platform_driver!` 也认 `author: ".."`；`authors` 只记第一个（6.12 `module!` 只有一个 author）；6.12 上模块类型是普通 `kernel::Module`，6.18 上 `module_driver!` 生成 r75 的 `InPlaceModule`</sub> |
| `module_device_table!` | `__mod_device_table__…` | 6.12: `__mod_<type>__<table_name>_<alias>_<line_number>_device_table`; 6.18: the same form as `kernel`<br><sub>6.12：`__mod_<type>__<表名>_<别名>_<行号>_device_table`；6.18：和 `kernel` 同一形式</sub> |
| Passing a value directly as `impl PinInit<T, E>`<br><sub>直接传值当 `impl PinInit<T, E>`</sub> | Only `E = Infallible`<br><sub>只有 `E = Infallible`</sub> | The 6.12 `Init<T, E> for T` is generic over `E`. For code that works on both branches, specify `Infallible` when the parameter is generic over `E`, as in `Devres::new::<Infallible>(dev, v)` and `devres::register::<_, Infallible>(..)`. When the parameter is fixed to `PinInit<T, Error>` (as for the handler in `irq::Registration::new`), use `try_pin_init!(T { .. })`<br><sub>6.12 的 `Init<T, E> for T` 对 `E` 泛型。两边通用的写法：参数对 `E` 泛型时写明 `Infallible`，如 `Devres::new::<Infallible>(dev, v)`、`devres::register::<_, Infallible>(..)`；参数固定 `PinInit<T, Error>` 时（如 `irq::Registration::new` 的处理器）用 `try_pin_init!(T { .. })`</sub> |
| kCFI type of IRQ callbacks<br><sub>IRQ 回调的 kCFI 类型</sub> | r75 callbacks return `c_uint` and cause a CFI panic when invoked. Patch 0002 for this feature fixes this for code that uses `kernel::irq` directly<br><sub>r75 回调返回 `c_uint`，触发即 CFI panic；本特性的 0002 补丁给直接用 `kernel::irq` 的代码修掉</sub> | Callbacks return a transparent wrapper with `#[cfi_encoding = "9irqreturn"]`. bindgen turns `enum irqreturn` into `u32`, while clang uses the enum name to compute the kCFI hash of `irq_handler_t`. A callback returning `u32` causes a CFI panic in `handle_irq_event` (expected `0xd2f00be1` = `_ZTSF9irqreturnu3i32PvE.normalized`)<br><sub>回调返回 `#[cfi_encoding = "9irqreturn"]` 的透明包装：bindgen 把 `enum irqreturn` 变成 `u32`，clang 却按枚举名算 `irq_handler_t` 的 kCFI 哈希，返回 `u32` 的回调在 `handle_irq_event` 里触发 CFI panic（期望 `0xd2f00be1` = `_ZTSF9irqreturnu3i32PvE.normalized`）</sub> |
| `io::poll` | Provides a polling abstraction<br><sub>提供轮询抽象</sub> | No polling abstraction. `lunar::time` provides `fsleep` and `Delta`<br><sub>无轮询抽象。`lunar::time` 提供 `fsleep` 和 `Delta`</sub> |
| `fmt` | `kernel::fmt` | `core::fmt`. `fmt!` is in `lunar::prelude`<br><sub>`core::fmt`；`fmt!` 在 `lunar::prelude`</sub> |

| Nested devres (a later-registered devres action releases `Devres`, as in `devres::register(dev, Devres::new(..))`)<br><sub>嵌套 devres（`Devres` 被一个比它晚登记的 devres 动作释放，如 `devres::register(dev, Devres::new(..))`）</sub> | On unbind, `Devres::drop` waits for its own action, which has moved to a private list and has yet to run. rmmod hangs (observed in QEMU)<br><sub>解绑时 `Devres::drop` 等自己那个已被移到私有链表、还没运行的动作，rmmod 卡死（QEMU 实测）</sub> | The devres node's data pointer can be revoked atomically. If the action has yet to start, revoke the pointer without waiting<br><sub>devres 节点的数据指针可原子撤销：动作还没开始就撤销它，不等</sub> |
| Module authoring pitfalls | `try_pin_init!` binds initialized fields to local variables by field name, which can shadow parameters of the same name (such as `pdev`). In `extern` blocks, `improper_ctypes` rejects types with zero-sized members, such as `bindings::platform_device` | On 6.12, neither restriction applies. lunar's own code follows the 6.18 rules on both branches (so `Devres::new` names its device parameter `device`). Follow the 6.18 rules for modules that share source across branches<br><sub>6.12 上两条都不适用。lunar 自己的代码两边都照 6.18 的规矩写（所以 `Devres::new` 的设备参数叫 `device`）。两边共用源码的模块照 6.18 的规矩写</sub> |

## Foreign symbols · 外部符号

Use C headers and bindgen for symbols owned by C. Use `lunar::import!` in a feature's
`ffi/` boundary for symbols owned by Rust feature objects and for direct imports from stock
modules. Both supported branches provide the macro.<br>
<sub>C 定义的符号用 C 头文件和 bindgen。在特性的 `ffi/` 边界中，用 `lunar::import!` 引入特性对象的Rust 符号或直接引入原厂模块的符号。两个受支持的分支都提供此宏。</sub>

```rust,ignore
lunar::import! {
    from "core/provider";
    /// Reads the provider state.
    #[link_name = "read_state"]
    fn read_provider_state() -> i32;
    static provider_limit: u32;
}
```

Use `from stock "module-name";` in place of a feature ID for stock modules.
The macro generates C ABI declarations and preserves item attributes, including `#[cfg]`
and `#[cfg_attr]`. `link_name` must be a string literal. Calling the functions or reading
the foreign statics requires `unsafe`.<br>
<sub>原厂模块用 `from stock "module-name";` 代替特性 ID。宏生成 C ABI 声明并保留项级属性，包括`#[cfg]` 和 `#[cfg_attr]`。`link_name` 必须是字符串字面量。调用这些函数或读取外部静态数据需要`unsafe`。</sub>

The build tool checks less than the compiler would:<br>
<sub>构建工具核对的比编译器少：</sub>

- For a function that the provider exports with `#[lunar::export]`, it checks the provider
  and the signature. It compares the spellings after it normalizes scalar aliases, and it
  takes a type with the same name in both crates for the same C type.<br>
  <sub>来源用 `#[lunar::export]` 导出的函数：核对来源特性和签名。签名在规范化标量别名后按写法比较，两个 crate 里同名的类型当作同一个 C 类型。</sub>
- For any other symbol of a feature, it checks the provider and the kind (function or
  data), not the type or mutability.<br>
  <sub>特性的其他符号：只核对来源特性和种类（函数或数据），不核对类型和可变性。</sub>
- For a stock import, it checks only that no feature loaded with this one exports the name.<br>
  <sub>原厂导入：只核对与本特性一起加载的特性都不导出这个名字。</sub>

Check the rest against the C declaration or the Rust item that defines the symbol.<br>
<sub>其余部分要对照定义该符号的 C 声明或 Rust 条目自己核对。</sub>

## Writing lunar interfaces · 写 lunar 接口的要求

The lunar interface must never make a module clumsier than the same module in C. A new or
changed public item meets all of these:<br>
<sub>lunar 的接口不能让写模块比写同样的 C 更麻烦。新增或改动的公开条目要同时满足：</sub>

1. **One import.** `use lunar::prelude::*;` covers what most modules need; a module does not
   import both the `kernel` and the `lunar` prelude (their `module!` macros differ).<br>
   <sub>**一行 import**：`use lunar::prelude::*;` 覆盖大多数模块要的东西；模块不要同时引 `kernel` 和 `lunar` 两个 prelude。</sub>
2. **Pairs are RAII.** Register/unregister, lock/unlock, get/put and preemption off/on are a
   constructor that returns a guard and a `Drop` that undoes it. Feature code calls no matching
   pair by hand.<br>
   <sub>**配对靠 RAII**：注册/注销、加锁/解锁、get/put、关/开抢占，都是构造拿到守卫、`Drop` 时归还。特性代码里不手写成对调用。</sub>
3. **Errors use `?`.** Every fallible call returns `Result<T>`; callbacks return `Result` and lunar
   converts it to an errno. No feature writes a negative errno or returns `i32` from a callback.<br>
   <sub>**错误一律 `?`**：可失败的调用都返回 `Result<T>`；回调返回 `Result`，由 lunar 转成 errno。特性不写负 errno，回调不返回 `i32`。</sub>
4. **No unsafe in feature code.** An interface that needs `unsafe` to use is not stable. Express
   preconditions with types (guards, borrow lifetimes, `Pin`), not with `# Safety` sections.<br>
   <sub>**特性零 unsafe**：要写 `unsafe` 才能用的接口不算 stable。前提条件用类型表达（守卫、借用期限、`Pin`），不靠 `# Safety` 说明。</sub>
5. **No more boilerplate than C.** Declarations (parameters, sysctl tables, proc files, hooks) are
   one declarative macro: no hand-written tables, no counted array lengths, no `static` just to
   hold a bound.<br>
   <sub>**样板不多于 C**：参数、sysctl 表、proc 文件、钩子这类声明用一个声明宏写完：不手写表格、不手数数组长度、不为一个上界单独定义 `static`。</sub>
6. **No Rust-kernel rituals.** `Infallible` turbofish, `try_pin_init!` field shadowing and
   `KBox::pin_init(..., GFP_KERNEL)?` stay inside lunar: `driver::Registration::register`,
   `irq::register`, `io::iomap`, `sync::completion` and the debugfs file helpers own the
   allocation. Use `c"..."` for C string literals. Every lunar interface takes
   `core::ffi::CStr`, and the prelude's `CStr` is that type.<br>
   <sub>**不暴露 Rust 内核的怪规矩**：`Infallible` 涡轮鱼、`try_pin_init!` 字段名遮蔽、`KBox::pin_init(..., GFP_KERNEL)?` 都留在 lunar 里面：`driver::Registration::register`、`irq::register`、`io::iomap`、`sync::completion` 和 debugfs 文件辅助函数自己负责分配。C 字符串字面量用 `c"..."`。lunar 的所有接口都收 `core::ffi::CStr`，prelude 的 `CStr` 就是这个类型。</sub>
7. **C names.** Nouns follow kernel C (`Task`, `cpumask`, `jiffies`, `sysctl`); verbs follow Rust
   (`register` returns a guard, getters have no `get_` prefix).<br>
   <sub>**名字像 C**：名词沿用内核 C（`Task`、`cpumask`、`jiffies`、`sysctl`），动词按 Rust 习惯（`register` 返回守卫，取值不带 `get_` 前缀）。</sub>
8. **Documented by example.** Every stable item has a rustdoc example, and a sample in `tests/rust/`
   uses it, so the use compiles on both branches.<br>
   <sub>**有例子**：每个 stable 条目带一段 rustdoc 例子，`tests/rust/` 里有样例用到它，保证两个分支都编得过。</sub>
9. **Concurrency is in the types.** An interface that needs "this CPU" takes `&impl cpu::Pinned`
   (a guard that holds preemption off or a raw spinlock), not a CPU index; disabled interrupts
   alone are no proof. Shared per-CPU and global state is `Sync`: it changes through a lock such
   as `RawSpin<T>` or through atomics, never through `static mut`.<br>
   <sub>**并发前提写进类型**：要「当前 CPU」的接口收 `&impl cpu::Pinned`（关着抢占或持着 raw spinlock 的守卫），不收 CPU 编号；只关中断不算证明。共享的每 CPU 和全局状态是 `Sync`：靠锁（如 `RawSpin<T>`）或原子量改，不用 `static mut`。</sub>
10. **Rust defines what only Rust names.** A per-CPU variable, static key, lock or tracepoint that
    only Rust uses is declared in Rust (`per_cpu!`, `static_key!`, `RawSpin::new`,
    `#[lunar::trace_event]`) and initialized at compile time, as `DEFINE_PER_CPU()`,
    `DEFINE_STATIC_KEY_FALSE()` and `DEFINE_RAW_SPINLOCK()` do, with its layout asserted against
    the bindings. C glue stays only for symbols that C code also names or whose C type enters a
    CRC.<br>
    <sub>**只有 Rust 用的就在 Rust 里定义**：只有 Rust 用的每 CPU 变量、静态键、锁、tracepoint 在 Rust 里声明（`per_cpu!`、`static_key!`、`RawSpin::new`、`#[lunar::trace_event]`），像 `DEFINE_PER_CPU()`、`DEFINE_STATIC_KEY_FALSE()`、`DEFINE_RAW_SPINLOCK()` 那样编译期初始化，布局对 bindings 断言。C 胶水只留给 C 代码也引用的符号，或 C 类型会进 CRC 的符号。</sub>

Each new stable interface comes with the equivalent C next to the lunar version (in its rustdoc or
the pull request). One that takes clearly more lines or concepts than the C goes back for redesign.<br>
<sub>每个新的 stable 接口要附上等价的 C 写法和 lunar 写法对照（放 rustdoc 或 PR 正文）。行数或概念数明显多于 C 的退回重做。</sub>

### Syntax of declarations · 声明的写法

A macro that declares something (a parameter, a node, a table, an operations table) follows
these rules. Each is one line of policy and a short example in the new syntax.<br>
<sub>声明类的宏（参数、节点、表、操作表）都照下面的规则写。每条是一句规矩，加一小段新写法的例子。</sub>

1. **Declare with a block.** `name { key: value, }`: one key per line, 4-space indent, trailing
   commas. Inside one macro use only `key: value,`, never `=`, `;` or positional arguments.<br>
   <sub>**声明写成块**：`名字 { 键: 值, }`，一键一行、4 空格缩进、带尾逗号。同一个宏里只用 `键: 值,`，不混 `=`、`;`，也不用位置参数。</sub>

   ```rust,ignore
   lunar::miscdevice! {
       DEVICE {
           name: demo,
           ioctl: demo_ioctl,
       },
   }
   ```

2. **Leave out the common value.** A key with its usual value is not written: permission `0o644`,
   the default author and license of `module!`, parameter defaults of `0`, `false` or `c""`,
   a parameter name that is the static's name in lower case.<br>
   <sub>**常见的值不写**：键取通常的值时不写：权限 `0o644`、`module!` 的默认作者和许可、参数默认值 `0`、`false` 或 `c""`、等于静态量名小写的参数名。</sub>

   ```rust,ignore
   lunar::params! {
       RETRIES: u32 {
           description: "Retries before giving up.",
       },
   }
   ```

3. **One path deep.** lunar's own macros are `lunar::name!`, never `lunar::group::name!`.
   The declaration macros are not in `lunar::prelude`: write the full path at the call site and
   do not `use` them (the build tool reads the invocation as written).<br>
   <sub>**路径只有一层**：lunar 自己的宏写成 `lunar::名字!`，不写 `lunar::分组::名字!`。声明宏不在 `lunar::prelude` 里：调用处写全路径，不要 `use` 导入（构建工具按调用处的写法读源码）。</sub>

4. **A value says what it is.** Write a permission as a name, a type as a Rust type, and
   no positional argument. The permission names are `read_only` (`0o444`), `root_only`
   (`0o600`), `root_read` (`0o400`), `root_write` (`0o200`), `group_rw` (`0o660`) and
   `group_read` (`0o640`); leave the key out for `0o644`, and write another mode as an octal
   literal (`perm: 0o664`). The same names work in `params!`, `sysfs!`, `sysctl!`, `proc!`,
   `debugfs!` and `miscdevice!`; lower-level calls take `lunar::Perm` (`Perm::READ_ONLY`,
   `Perm::octal(0o664)`). A `miscdevice!` without `perm` leaves the mode to the kernel.<br>
   <sub>**值要一眼能懂**：权限写名字，类型写 Rust 类型，不用位置参数。权限名字：`read_only`（`0o444`）、`root_only`（`0o600`）、`root_read`（`0o400`）、`root_write`（`0o200`）、`group_rw`（`0o660`）、`group_read`（`0o640`）；`0o644` 不写这个键，其他模式写八进制字面量（`perm: 0o664`）。同样的名字用于 `params!`、`sysfs!`、`sysctl!`、`proc!`、`debugfs!` 和 `miscdevice!`；底层调用收 `lunar::Perm`（`Perm::READ_ONLY`、`Perm::octal(0o664)`）。`miscdevice!` 不写 `perm` 就交给内核默认模式。</sub>

   ```rust,ignore
   lunar::sysctl! {
       LIMITS {
           path: c"kernel/demo",
           limit: u32 {
               default: 2,
               perm: group_read,
           },
       },
   }
   ```

5. **One way to write one thing.** A declaration has one macro and one spelling. A parameter is
   `lunar::params!` whether it is a module parameter, a callback, or a built-in parameter with
   a `prefix:`; cgroup v1 files are `lunar::cgroup!` for every controller, which `controller:`
   names. There is no second macro for each variant, and no old spelling stays as an alias.<br>
   <sub>**一件事一种写法**：一种声明只有一个宏、一种拼写。参数一律是 `lunar::params!`，无论是模块参数、回调参数，还是带 `prefix:` 的内建参数；cgroup v1 文件不论哪个控制器都是 `lunar::cgroup!`，由 `controller:` 指明控制器。不为每种变体另设一个宏，旧拼写也不留作别名。</sub>

   ```rust,ignore
   lunar::params! {
       DEBUG: u32 {
           name: demo_debug,
           prefix: demo,
       },
   }
   ```

6. **Write only what cannot be derived.** A hook's arguments come from the hook catalogue, a
   data type from the handler's signature, a registration name from the function's name. Names
   follow the same rule: a hook handler is named after the hook without `android_vh_` or
   `android_rvh_`, an export after its symbol, and a `c_fn` function is `<C name>_rust` (vendor
   STYLE.md).<br>
   <sub>**只写推不出来的**：钩子的参数由钩子目录给出，数据类型从处理函数的签名取，注册名从函数名取。名字也照这条：钩子处理函数用钩子名去掉 `android_vh_` 或 `android_rvh_`，导出函数用符号名，`c_fn` 函数是 `<C 名>_rust`（vendor STYLE.md）。</sub>

   ```rust,ignore
   #[lunar::hook(android_vh_tune_swappiness)]
   fn tune_swappiness(data: &State, value: &mut c_int) {
       *value = data.swappiness();
   }
   ```

7. **String literals are C string literals.** Write `c"name"` wherever a lunar interface takes a
   name or text. Every interface takes `core::ffi::CStr`; `lunar::str::CString` owns a string in
   the kernel heap and dereferences to it. Features do not write `c_str!`.<br>
   <sub>**字符串字面量写 C 字符串字面量**：lunar 接口要名字或文本的地方都写 `c"name"`。所有接口收 `core::ffi::CStr`；`lunar::str::CString` 持有内核堆里的字符串，并解引用为它。特性不写 `c_str!`。</sub>

   ```rust,ignore
   let thread = KThread::new_static(c"demo_daemon", &DAEMON)?;
   ```

8. **The build tool must be able to read it.** A new form is a block with fixed key names, so
   the tool derives from the source what it checks (module parameters, nodes, the ABI surface).
   Change the parser in the same commit as the macro.<br>
   <sub>**构建工具要读得懂**：新写法是固定键名的块，工具才能从源码推导它要检查的内容（模块参数、节点、ABI 面）。改宏的同一次提交里同时改解析器。</sub>

9. **A function stays a function.** Where the item is a function body (a hook handler, a
   native export, a C function implemented in Rust, an ioctl handler), it is an attribute on an
   ordinary function: `#[lunar::hook(..)]`, `#[lunar::export(..)]`, `#[lunar::c_fn(..)]`,
   `#[lunar::ioctl_handler(..)]`. Write the attribute by its full path and do not import it; put
   one on a plain function without generics, each option once. The function's parameter names
   are the parameter names of an export's C definition, which the export CRC covers.<br>
   <sub>**函数还是函数**：主体是函数体的条目（钩子处理函数、原生导出、用 Rust 实现的 C 函数、ioctl 处理函数）写成普通函数上的属性：`#[lunar::hook(..)]`、`#[lunar::export(..)]`、`#[lunar::c_fn(..)]`、`#[lunar::ioctl_handler(..)]`。属性写全路径、不 `use`；放在不带泛型的普通函数上，每个选项只写一次。导出函数的参数名就是生成的 C 定义的参数名，导出 CRC 会算进去。</sub>

   ```rust,ignore
   #[lunar::export(gpl)]
   fn demo_level(p: &Task, base: u32) -> i32 {
       state(p).level(base)
   }
   ```

### Facades of the lunar core · lunar core 的门面

The `lunar_core` crate (`core/` of this feature), with `lunar_core::{ext, stats, state, ctx,
boost}`, `lunar_core::task_ext!`, `rq_ext!`, `signal_ext!` and `counters!`, is the Rust side of
the built-in C features in `core/` of the vendor tree. It is a crate of its own so that a path
names where an item comes from, and every Rust feature links it next to `lunar`. The facades are
kept apart from the kernel wrappers by one rule:<br>
<sub>`lunar_core` crate（本特性的 `core/`）里的 `lunar_core::{ext, stats, state, ctx, boost}`、`lunar_core::task_ext!`、`rq_ext!`、`signal_ext!` 和 `counters!`，是 vendor 仓 `core/` 下那几个内建 C 特性的 Rust 一侧。单独成 crate 是为了让路径看得出条目从哪来；每个 Rust 特性都和 `lunar` 一起链接它。门面和内核封装靠一条规则分开：</sub>

- A facade is a stateless safe wrapper that follows the C interface one to one. Each item converts
  types, checks what the C side requires and calls the matching C function, or does what the
  matching inline helper of the C header does (such as counting into the feature's own per-CPU
  counters). Where the C function is not exported, generic code only converts and calls a
  nongeneric function of the facade.<br>
  <sub>门面是无状态的安全封装，和 C 接口一一对应：每个条目只转换类型、检查 C 侧的要求，再调对应的 C 函数，或者做 C 头文件里对应内联辅助函数做的事（例如往特性自己的每 CPU 计数里加数）。C 函数不导出的地方，泛型代码只做转换，再调门面里的非泛型函数。</sub>
- Mechanism and state stay in the C feature, so C and Rust callers share them: no `static`, lock
  or counter of the facade decides anything (which source holds a hint is core/ctx's, not
  `HintSource`'s). A feature's own storage that a facade declares for it, such as a `counters!`
  static or an extension area, is the feature's state.<br>
  <sub>机制和状态留在 C 特性里，C 和 Rust 调用方共用：门面里不放做决定的 `static`、锁或计数（提示由哪个来源占用是 core/ctx 的事，不是 `HintSource` 的）。门面替特性声明的特性自己的存储，例如 `counters!` 声明的 static 或扩展区，算特性的状态。</sub>
- A facade builds only with its feature (`CONFIG_LUNAR_CORE_*`) and names its C equivalent in its
  rustdoc. New core functionality starts in C; the facade follows.<br>
  <sub>门面只随它的特性编译（`CONFIG_LUNAR_CORE_*`），rustdoc 里写出等价的 C。core 的新功能先写在 C 里，门面跟着加。</sub>
- One exception: the `owned` field of `lunar_core::task_ext!` (`Owned`) is a pointer in the
  feature's own task area, published and taken by Rust code with no C function behind it. Its C
  equivalent is a pointer member of the area with `smp_load_acquire()`, `cmpxchg_release()` and
  `xchg()`, shown in the rustdoc; the publication is the feature's state, as the area is, and
  taking it back in the final free is `unsafe`.<br>
  <sub>一个例外：`lunar_core::task_ext!` 的 `owned` 字段（`Owned`）是特性自己任务区里的一个指针，由 Rust 代码发布和取回，背后没有 C 函数。等价的 C 是区里的指针成员加 `smp_load_acquire()`、`cmpxchg_release()`、`xchg()`，写在 rustdoc 里；发布出去的值跟扩展区一样算特性的状态，最终释放时取回要 `unsafe`。</sub>

Counters are a block of names, in the order of the `stats` file:<br>
<sub>计数写成一块名字，顺序就是 `stats` 文件的行序：</sub>

```rust,ignore
lunar_core::counters! {
    COUNTERS {
        bg_calls,
        bg_core,
    },
}

COUNTERS.bg_calls.inc();
let file = stats::File::add(&dir, &COUNTERS)?;
```

Public lunar signatures do not name `kernel::` types except the ones that lunar re-exports
unchanged. `tests/rust/api` asserts the types of the stable items on both branches; add a
new item there.<br>
<sub>lunar 公开签名里不出现 `kernel::` 类型，lunar 原样重导出的除外。`tests/rust/api` 在两个分支上断言 stable 条目的类型，新条目要加进去。</sub>

## Using the shared shims · 公共垫片怎么用

### sysctl

Declare a table with `lunar::sysctl!` and keep the `Registration` that
`TABLE.register()?` returns alive while users can access the entries. Each entry is
`name: type { default:, min:, max:, perm:, handler: }` (`min` and `max` take a number or
`zero`, `one`, `int_max`; `handler` takes a custom handler); read a value with
`TABLE.name.get()`. `path: c"kernel/demo"` is the path under `/proc/sys`, and
`path: (c"sched", c"my_feature")` places project tunables under
`/proc/sys/lunar/<subsystem>/<feature>/`. Use subsystem `sched` for scheduler tunables.
`sysctl::Table` and `sysctl::Entry` are the lower layer for arrays, strings and the
handlers that `sysctl!` does not cover. The 6.12 crate preserves its existing sysctl exports. On
6.18 the corresponding methods are inline so new tables require no additional
Lunar symbol exports.<br>
<sub>用 `lunar::sysctl!` 声明表，用户能够访问条目期间须保留 `TABLE.register()?` 返回的 `Registration`。每个条目写成 `名字: 类型 { default:, min:, max:, perm:, handler: }`（`min`、`max` 可写数字，或 `zero`、`one`、`int_max`；`handler` 指定自定义处理函数），用 `TABLE.名字.get()` 读值。`path: c"kernel/demo"` 是 `/proc/sys` 下的路径，`path: (c"sched", c"my_feature")` 把项目调参项注册到`/proc/sys/lunar/<subsystem>/<feature>/`。调度器使用子系统 `sched`。`sysctl::Table` 和 `sysctl::Entry` 是更底层的写法，用于 `sysctl!` 覆盖不到的数组、字符串和处理器。6.12 保留既有sysctl 导出，6.18 内联相应方法，使新表无须新增 Lunar 符号导出。</sub>

```rust,ignore
lunar::sysctl! {
    TABLE {
        path: (c"sched", c"my_feature"),
        boost: u32 {
            default: 2,
            min: zero,
            max: 4,
        },
    },
}
let registration = TABLE.register()?;
let boost = TABLE.boost.get();
```

For a raw `proc_handler` adapter, borrow its arguments as a scoped `sysctl::Request`.
Stock parsers can use a copy of the descriptor or caller-owned scratch storage
and update the original length and position. Custom copies use the staging
buffer that the proc core transfers to and from userspace.<br>
<sub>原始 `proc_handler` 适配器可将参数借用为作用域受限的 `sysctl::Request`。内核解析器可使用表描述符副本或调用方提供的临时存储，并更新原始长度和位置。自定义拷贝使用 proc 核心在内核和用户空间之间传输数据的暂存缓冲区。</sub>

The `tests/rust/shim` sample is v2, supports only module mode, and shares its source across both trees. `lunar_shim_user` in the same directory imports functions and variables exported from C. The snippets in `tests/rust/shim/compile_fail/` are excluded from the sample build. A standalone script first builds the passing examples, then checks for compile errors involving parent directory lifetimes, non-`Sync` data, and the write limit. It builds separate modules to verify that parameter and exported variable type mismatches cause link failures at modpost. Neither tree has a rustdoc test target for lunar, so these snippets are not runnable doctests.<br>
<sub>样例 `tests/rust/shim` 是 v2、只支持模块，两边共用源码；同目录的 `lunar_shim_user` 导入 C 导出的函数和变量。`tests/rust/shim/compile_fail/` 的片段不参与样例编译；独立脚本先编正例，再验证父目录生命周期、非 `Sync` 数据和写入上限的编译错误；另编模块验证参数/导出变量类型不一致时在 modpost 链接失败。两棵树没有 lunar 的 rustdoc 测试目标，所以没有把它们当作可运行的 doctest。</sub>

### procfs

`lunar::proc!` declares a group of proc files, and `NODES.register()?` creates them and
returns the owner. Each entry is `name: FileType` or `name { file: FileType, data:, perm: }`;
`dir: name` puts the files in a new directory under `/proc` and leaves them directly under
`/proc` without it. `lunar::debugfs!` has the same shape for debugfs. A module that must
continue after one file fails to register uses the lower layer below.<br>
<sub>`lunar::proc!` 声明一组 proc 文件，`NODES.register()?` 创建它们并返回所有者。每个条目写成 `名字: 文件类型` 或 `名字 { file: 文件类型, data:, perm: }`；`dir: 名字` 把文件放进 `/proc` 下新建的目录，不写则直接放在 `/proc` 下。`lunar::debugfs!` 形状相同，用于 debugfs。注册某个文件失败后还要继续的模块用下面的底层写法。</sub>

```rust,ignore
lunar::proc! {
    NODES {
        dir: demo,
        stats: Stats,
        version {
            file: Version,
            perm: read_only,
        },
    },
}
let nodes = NODES.register()?;
```

`Dir::new(name)` creates a top-level directory. `add_file` / `add_dir` record entries in the owner's table. All safe creation entry points accept only a single nonempty path component. An empty name or a name containing `/` returns EINVAL without calling C. Only `unsafe Root::add_file_at_path` accepts a path under an existing directory. The caller must keep the directories in the path live from registration until entry removal. No lunar `Dir` or `SubDir` ownership may outlive the entry. Use this for the stock fallback path that does not own the parent directory. The module struct keeps only `Dir`. `Root` manages entries placed directly under `/proc` without creating a directory. `SubDir<'_>` borrows its parent owner and cannot outlive it. Dropping the handle leaves the directory in place. Removal runs in reverse order, children first. `proc_remove` drains in-flight callbacks before the data and per-registration `proc_ops` are freed. Register and remove entries in process context. Do not remove an entry from its own callback or while holding a lock the callback needs.<br>
<sub>`Dir::new(name)` 建顶层目录，`add_file` / `add_dir` 把条目记在所有者的表里。所有安全创建入口只接受单个非空路径分量；空名或含 `/` 返回 EINVAL，不调用 C。只有 `unsafe Root::add_file_at_path` 接受现成目录下的路径：调用方须让路径中的目录从注册起一直保留到条目移除。lunar `Dir` 或 `SubDir` 的所有权不能比条目更久。此接口用于不拥有父目录的原厂回退路径。模块结构体只保留 `Dir`；`Root` 管理直接放在 `/proc` 下的条目，不另建目录。`SubDir<'_>` 借用父所有者，不能比它活得久；丢弃句柄不删目录。删除按逆序先删子项再删父项，`proc_remove` 排空在途回调后才释放数据和每次注册的 `proc_ops`。注册、删除在进程上下文，不要在回调里删自己，也不要持着回调需要的锁删除。</sub>

The data implements `ProcFile: Sync + 'static`. Pass `Arc<T>` (which also requires `Send` so the owner can release it on another thread) or `&'static T`. If the module needs shared state, it keeps its own Arc. `Show` uses `kernel::seq_file::SeqFile` / `seq_print!` from both trees and goes through `single_open`, `seq_read_iter`, `seq_lseek` and `single_release`. `seq_read` only wraps `seq_read_iter`, so `read(2)` behaves as before; the iterator also gives the file `splice(2)` and `sendfile(2)`, as C's `proc_create_single` does. `SPLICE = false` installs `seq_read` as `proc_read` instead, as a C `proc_ops` with `.proc_read = seq_read`, where both calls fail with EINVAL. `WRITE_SEEKS = true` advances the position by the bytes a write accepted (C `*ppos += len`). `Whole`'s `ProcFile::read(&self, buf)` takes no position argument. Each call generates at most `READ_MAX` bytes, and lunar slices the output by position. A negative position returns EINVAL, and end of file returns 0. A partial copy to userspace always returns EFAULT, with no partial success reported.<br>
<sub>数据实现 `ProcFile: Sync + 'static`，传 `Arc<T>`（还需 `Send`，以便所有者跨线程释放它）或 `&'static T`；模块要共享状态就自己留一份 Arc。`Show` 用两边已有的 `kernel::seq_file::SeqFile` / `seq_print!`，走 `single_open`、`seq_read_iter`、`seq_lseek` 和 `single_release`。`seq_read` 只是 `seq_read_iter` 的包装，`read(2)` 行为不变；迭代器读取还让文件支持 `splice(2)` 和 `sendfile(2)`，和 C 的 `proc_create_single` 一样。`SPLICE = false` 改装 `seq_read` 为 `proc_read`，同 C 写 `.proc_read = seq_read` 的 `proc_ops`，这两个调用返回 EINVAL。`WRITE_SEEKS = true` 让写入按接受的字节数推进位置（C 的 `*ppos += len`）。`Whole` 的 `ProcFile::read(&self, buf)` 不接位置参数；每次生成至多 `READ_MAX` 字节，由 lunar 按位置切片，负位置 EINVAL、到尾 0；部分用户拷贝失败统一 EFAULT，不报告部分成功。</sub>

`Whole` uses a stack buffer when `READ_MAX <= 256`, so small proc files can be read without allocating.<br>
<sub>当 `READ_MAX <= 256` 时，`Whole` 使用栈缓冲区，使 scene_swappiness 等旧的小型 proc 文件仍可在读取时免去分配。</sub>

`Snapshot` calls `ProcFile::read` once per open, on a zeroed `kvmalloc` buffer of `READ_MAX` bytes
(ENOMEM if it cannot be allocated, EINVAL if `read` returns more than the buffer), and serves
that buffer with `simple_read_from_buffer` until the file is closed. Every read sees the whole
buffer, whatever length `read` returned: the file is always `READ_MAX` bytes long, `stat`
reports that size (`proc_set_size`) and `default_llseek` seeks in it. This is C's
`proc_open` that fills a `kvzalloc` buffer for one open.<br>
<sub>`Snapshot` 每次打开调用一次 `ProcFile::read`，写进 `kvmalloc` 分配、清零的 `READ_MAX` 字节缓冲区（分配失败 ENOMEM，`read` 返回的长度超过缓冲区 EINVAL），之后用 `simple_read_from_buffer` 读这块缓冲区，直到文件关闭。不管 `read` 返回多长，每次读看到的都是整块缓冲区：文件长度固定为 `READ_MAX`，`stat` 报这个大小（`proc_set_size`），`default_llseek` 在其中定位。对应 C 里 `proc_open` 填一块 `kvzalloc` 缓冲区的写法。</sub>

`WRITE_MAX = 0` leaves out the write callback. The maximum is 256. Larger values fail to compile at instantiation. Oversized writes go to `too_long(count)` (EINVAL by default, with the option to return ENOSPC and log the failure). A normal write copies the contents to the kernel stack and appends a NUL. `write(&[u8])` excludes the trailing NUL. To use a C parser, override `write_data(WriteData)` and use `data_cstr()`. As with C strings, the first embedded NUL terminates the string. Parsing callbacks must release these borrows before returning.<br>
<sub>`WRITE_MAX = 0` 不装 write 回调；最大 256，超过时实例化编译失败。超长交给 `too_long(count)`（默认 EINVAL，可返回 ENOSPC 并打日志）。正常写把内容复制到内核栈并补零；`write(&[u8])` 不含补零，需 C 解析器时覆盖 `write_data(WriteData)` 并用 `data_cstr()`；嵌入零按 C 字符串规则在首零截止。解析回调不能保留这些借用。</sub>

### sysfs

`KObj::new(name, Parent::...)` holds the new kobject. `from_parent` takes a reference to an existing object. The available parents are Root, Kernel, Mm, Power, Fs (`/sys/fs`, C `fs_kobj`), Kobj, and `Module { module, name }`. Root is only for creating new objects. Module uses `THIS_MODULE->mkobj.kobj` for loadable modules. For built-in code, it looks up an existing object by name in `module_kset` and returns ENOENT if none exists. Built-in code typically needs a visible parameter or version to have `/sys/module/<name>`. The shim never fabricates a module_kobject. A module parent uses the correct `module_attribute` callback layout.<br>
<sub>`KObj::new(name, Parent::...)` 拿住新 kobject，`from_parent` 对现成对象加引用。父级有 Root、Kernel、Mm、Power、Fs（`/sys/fs`，C 的 `fs_kobj`）、Kobj 和 `Module { module, name }`；Root 只能用于建新对象。Module 在可加载模块用 `THIS_MODULE->mkobj.kobj`，内建按名字在 `module_kset` 找现成对象，没有就 ENOENT。内建通常要有可见参数或版本才有 `/sys/module/<name>`，这里不伪造 module_kobject。模块父级采用正确的 `module_attribute` 回调布局。</sub>

`sysfs!` declares a group with an optional `dir: subdir,` field. Each call to `Group::new(&kobj, &'static data)` allocates its own attribute table and data pointer. The same group type can be registered multiple times. The data must be Sync. The group holds its own kobject reference. Drop calls `sysfs_remove_group` to drain callbacks before releasing the table and reference. Create and remove groups in process context without holding a callback lock. `SysfsBuf` follows sysfs_emit semantics by truncating to PAGE_SIZE - 1 and appending a NUL. store receives a kernel byte slice with a length and must handle input without a trailing NUL. Read-only attributes have no store, so even root cannot write through this layer.<br>
<sub>`sysfs!` 声明组（可选 `dir: subdir,`），`Group::new(&kobj, &'static data)` 每次分配自己的属性表与数据指针，同一组类型可注册多次。数据必须 Sync；组持独立 kobject 引用，Drop 先 `sysfs_remove_group` 排空回调，再释放表和引用。创建/删除在进程上下文，不持回调锁。`SysfsBuf` 按 sysfs_emit 语义截断到 PAGE_SIZE - 1 并补零；store 收到有长度的内核字节片段，不能假定它有结尾零。只读属性没有 store，root 也不能通过本层写入。</sub>

`sysfs::cpu::Directory` registers a resident child kobject with default attributes.
The unsafe one-shot registration requires a live CPU device parent and permanent
storage, descriptors, and callback code. The initial reference is retained for the
kernel's lifetime, including after a failed addition.<br>
<sub>`sysfs::cpu::Directory` 注册带默认属性的常驻子 kobject。这个 unsafe 接口只能注册一次，要求 CPU 设备父对象有效，且存储、描述符和回调代码均常驻。即使添加失败，初始引用也保留至内核生命周期结束。</sub>

### module_param

The crate creates no parameter of its own. The parameters a module declares with `lunar::params!` belong to that module, and lunar derives their entries from those declarations. Use `[params]` in the module's `manifest.toml` to supply any additional fields. A C `module_param` declaration has no Rust view: a parameter that Rust code reads is declared with `params!`.<br>
<sub>本 crate 自己不创建参数。模块用 `lunar::params!` 声明的参数属于该模块，lunar 从这些声明派生条目。需要补充的字段写在该模块 `manifest.toml` 的 `[params]` 里。C 的 `module_param` 声明没有 Rust 视图：Rust 代码要读的参数用 `params!` 声明。</sub>

`lunar::params!` declares every parameter of an object in one block, in writing order, and emits one `.modinfo` record set for the block. An object has at most one block. Each entry is `NAME: type { key: value, }`:<br>
<sub>`lunar::params!` 把一个对象的所有参数写在一个块里，按书写顺序，整块只发出一份 `.modinfo` 记录。每个对象至多一个块。每个条目写成 `名字: 类型 { 键: 值, }`：</sub>

- `name` is the visible parameter name (default: the static's name in lower case), `default` the initial value (`0`, `false` or `c""`), `perm` the permission (default `0o644`), and `description` the `MODULE_PARM_DESC` text.<br>
  <sub>`name` 是可见的参数名（默认是静态量名的小写），`default` 是初值（`0`、`false` 或 `c""`），`perm` 是权限（默认 `0o644`），`description` 是 `MODULE_PARM_DESC` 的文本。</sub>
- `symbol: true` exports the storage to C under the parameter's name, and `symbol: "x"` under another name. A block-level `symbol_prefix: "mi_game_param_",` (anywhere in the block, usually first) prefixes the exported names.<br>
  <sub>`symbol: true` 把存储以参数名导出给 C，`symbol: "x"` 用另一个名字。块级的 `symbol_prefix: "mi_game_param_",`（块里任何位置，一般写在最前）给导出名加前缀。</sub>
- `prefix: sched_walt` makes a built-in parameter `<prefix>.<name>`, as `module_param` does in built-in code.<br>
  <sub>`prefix: sched_walt` 让内建参数叫 `<prefix>.<name>`，和内建代码里的 `module_param` 一样。</sub>
- The scalar types are `bool`, `i32`, `u32`, `isize` and `usize` (C `bool`, `int`, `uint`, `long` and `ulong`), and `&CStr` is `charp`. Any other type is a handler type that implements `module_param::ParamCb`; it has no `default` and no visibility. An entry can carry `#[cfg(..)]`, doc comments and `pub(crate)`.<br>
  <sub>标量类型是 `bool`、`i32`、`u32`、`isize`、`usize`（C 的 `bool`、`int`、`uint`、`long`、`ulong`），`&CStr` 是 `charp`。其他类型是实现 `module_param::ParamCb` 的处理类型，不能写 `default` 和可见性。条目上可以写 `#[cfg(..)]`、文档注释和 `pub(crate)`。</sub>

```rust,ignore
lunar::params! {
    pub(crate) DEBUG: u32 {
        name: demo_debug,
        default: 10,
        perm: group_rw,
        symbol: true,
        description: "Debug level.",
    },
    TEXT: &CStr {
        default: c"hello",
    },
    LIMIT_CB: LimitHandler {
        perm: root_only,
        description: "Limit, with a callback.",
    },
}
let old = DEBUG.get();
DEBUG.set(old + 1);
let guard = TEXT.lock();
let contents = guard.get(); // Option<&CStr>, bounded by the held kernel parameter lock.
```

`get` and `set` use shared C helpers for READ_ONCE/WRITE_ONCE, with no atomic read-modify-write or additional state synchronization. `TEXT.get()` returns only an opaque pointer snapshot. Keep the module live while dereferencing it. Hold the parameter lock via `TEXT.lock()` to prevent a parameter write from replacing and freeing the string. The set method of `LimitHandler: ParamCb` takes `&CStr`, and get takes a page buffer. The kernel parameter lock protects the calls, so a handler must not lock a charp recursively. Arguments are valid only for the duration of the call.<br>
<sub>get/set 通过公共 C helpers 做 READ_ONCE/WRITE_ONCE，不是读改写原子操作，也不提供额外的状态同步。`TEXT.get()` 只返回不透明指针的快照。解引用期间模块必须存活。用 `TEXT.lock()` 持有参数锁，防止参数写入替换并释放字符串。`LimitHandler: ParamCb` 的 set 接 `&CStr`，get 接页缓冲区。内核参数锁保护调用，所以处理函数不能递归地给 charp 加锁；不能保留入参。</sub>

Built-in features that can coexist must use their own prefixes (`prefix:` or `symbol_prefix:`) to avoid symbol collisions.<br>
<sub>内建可共存特性必须用各自的前缀（`prefix:` 或 `symbol_prefix:`），避免符号重名。</sub>

### export · 导出

The C macro `LUNAR_RUST_EXPORT[_GPL][_NS]` generates a public C wrapper and `EXPORT_SYMBOL*`. The wrapper calls Rust's `lunar_rust_export_<id>` directly. The `_AS` variants specify the id explicitly, and the default id is the export name. Use `LUNAR_RUST_PROTO(...)` / `LUNAR_RUST_ARGS(...)` to protect arguments containing commas. In Rust, write `#[lunar::export(c_header, id = feature_id)] fn name(a: i32) -> i32 { a }`: `c_header` marks a legacy bridge whose C wrapper and prototype the feature writes, and takes only `symbol` and `id`; features name the function after the export and leave `symbol` out. This also works with unsafe functions. The caller must uphold the function's pointer and locking contracts. The wrapper's return type, parameter types, typedefs, and namespace must match stock. The CRC and kCFI for indirect calls still use the C types.<br>
<sub>C 的 `LUNAR_RUST_EXPORT[_GPL][_NS]` 生成公开 C 包装与 `EXPORT_SYMBOL*`，直接调用 Rust 的 `lunar_rust_export_<id>`；`_AS` 变体显式给 id，默认 id 为导出名。用 `LUNAR_RUST_PROTO(...)` / `LUNAR_RUST_ARGS(...)` 保护含逗号的参数。Rust 写 `#[lunar::export(c_header, id = feature_id)] fn name(a: i32) -> i32 { a }`：`c_header` 标记 C 包装和原型由特性自己写的旧版桥接，只接受 `symbol` 和 `id`；特性让函数名就用导出名，不写 `symbol`。unsafe 函数也可用；调用方必须满足函数自身的指针/锁契约。包装返回类型、参数类型、typedef 和命名空间都要照原厂，CRC 与间接调用的 kCFI 仍按 C 类型算。</sub>

For variables, `lunar::export_var!` declares the C variable in Rust and the build writes its C half: one entry per variable, `NAME: Type { symbol: c_name, }`, with the optional keys `gpl: true` (`EXPORT_SYMBOL_GPL`; omit it for `EXPORT_SYMBOL`), `namespace: NS`, `crc_pin: "0x........"` and `default: <literal>` (the C initializer; omitted, the storage starts at zero). The generated export unit of the object whose Rust root reaches the entry defines and exports the storage with `LUNAR_RUST_EXPORT_VAR[_GPL][_NS]` and, for a pinned entry, `ANDROID_KABI_CRC_PIN`. Rust gets the same scalar READ_ONCE/WRITE_ONCE access through `get()` and `set()`. There is no Rust copy of the variable layout. The types are `bool`, `i32`, `u32`, `isize` and `usize` (C `bool`, `int`, `unsigned int`, `long`, `unsigned long`). Pointers and arbitrary typedefs are unsupported. The unexported `lunar_rust_export_var.<symbol>.<type>` marker checks the type through the same mechanism as parameters. The variable is a row of the feature's committed `abi/expected-exports.symvers`. A `crc_pin` keeps a stock data object: it needs a `c-data-export` item of the vendor's `allow/` with that CRC, the size of the type and the declaring `.rs` file as `source`, and the row must be `EXPORT_SYMBOL_GPL` without a namespace. A `crc-pin` entry approves function exports only. Neither the macro, an entry, an inline module nor the file that holds it may have `#[cfg]` or `#[cfg_attr]`: the build generates the storage of every entry.<br>
<sub>变量用 `lunar::export_var!` 在 Rust 里声明，C 部分由构建生成：每个变量一条 `NAME: Type { symbol: c_name, }`，可选键有 `gpl: true`（`EXPORT_SYMBOL_GPL`；不写则为 `EXPORT_SYMBOL`）、`namespace: NS`、`crc_pin: "0x........"` 和 `default: <字面量>`（C 初始值；不写则存储从零开始）。Rust 根能到达该条目的那个对象，其生成的导出单元用 `LUNAR_RUST_EXPORT_VAR[_GPL][_NS]` 定义并导出存储，钉了 CRC 的条目再加 `ANDROID_KABI_CRC_PIN`。Rust 通过 `get()` 和 `set()` 得到同样的标量 READ_ONCE/WRITE_ONCE 访问。变量没有 Rust 布局副本。类型限 `bool`、`i32`、`u32`、`isize` 和 `usize`（C 的 `bool`、`int`、`unsigned int`、`long`、`unsigned long`），不接受指针或任意 typedef；不导出的 `lunar_rust_export_var.<symbol>.<type>` 标记按参数的同样机制核对类型。变量是特性已提交的 `abi/expected-exports.symvers` 中的一行。`crc_pin` 表示保留原厂数据对象：需要 vendor `allow/` 里的 `c-data-export` 条目，写明这个 CRC、类型大小，`source` 为声明它的 `.rs` 文件，并且那一行必须是无命名空间的 `EXPORT_SYMBOL_GPL`。`crc-pin` 条目只批准函数导出。宏、条目、包含它的内联模块或文件上都不能有 `#[cfg]` 或 `#[cfg_attr]`：构建为每个条目生成存储。</sub>

Before stripping, the build repository uses `llvm-dwarfdump --debug-info` from the pinned clang toolchain to check the feature's C and Rust `.o` files for both built-in code and modules. It pairs hooks by id. For exports, it pairs the C wrapper with the id using local metadata retained in DWARF. It checks return types, parameter counts, widths, signedness, bool, and the names of pointed-to struct types. It checks function pointers recursively. A direct call can pair a C enum with a Rust integer of the same width and signedness. Rust c_void pointers act as wildcards only in direct calls and produce a diagnostic. Recursion into a function pointer uses the indirect-call rules. The check rejects all by-value C enums because DWARF cannot prove the kCFI encoding, even for a Rust wrapper with the same name and width. Use a C wrapper or a pointer. c_void matches only C void, excluding pointers to structs and other types. The check rejects by-value struct/union/array types at every level as unsupported by-value aggregate. A Rust wrapper with the same name and width as a C enum is an explicit exception for direct calls. The check still compares struct pointers by name. The check classifies bridge symbols by DIE kind and compilation unit language. It also pairs ids that start with var_ or pair_. Failure messages include the hook or export name and the parameter number. See the module mode section of `docs/en/reference/build.md` in the build repository.<br>
<sub>构建仓在 strip 前用固定 clang 工具链的 `llvm-dwarfdump --debug-info` 核对特性的 C 与 Rust `.o`，内建和模块都检查。钩子按 id 配对；导出用保留在 DWARF 的本地元数据把 C 包装与 id 配对。核对返回、参数数、宽度、符号、bool、结构体指针名，函数指针递归核对；直接调用的 C enum 可配同宽同符号 Rust 整数。Rust c_void 指针仅在直接调用中算通配并打提示。递归进入函数指针后使用间接调用规则：按值 C 枚举一律拒绝（DWARF 无法证明 kCFI 编码，即使 Rust 包装同名同宽），应使用 C 包装或指针；c_void 只配 C void，不匹配结构体等其他指针。所有层级的按值 struct/union/array 均拒绝为 unsupported by-value aggregate；直接调用中 C enum 的同名同宽 Rust 包装是显式例外，结构体指针继续按名字比较。桥接符号按 DIE 种类和编译单元语言分类，id 以 var_ 或 pair_ 开头也正常配对。失败信息含钩子/导出名和参数序号；见构建仓 `docs/zh-CN/reference/build.md` 的模块形态一节。</sub>

### task and kthread · task 与 kthread

`KThread::new_static(c"name", &DATA)` starts a thread on permanent data; the name is a core C string.
`KThread::set_fifo` calls the kernel scheduler with the requested FIFO priority.<br>
<sub>`KThread::new_static(c"name", &DATA)` 用常驻数据启动线程，名称是 core C 字符串。`KThread::set_fifo` 将指定的 FIFO 优先级传给内核调度器。</sub>

The shared source uses `task::current()` to obtain a `Current` token (!Send, !Sync). Use it only in process context. Each query resolves current again without caching a raw pointer. `CurrentExt` provides flags/is_kswapd/prio/comm_eq/leader_comm_eq/leader_oom_score_adj. On 6.18, it is also implemented for `kernel::task::CurrentTask`. PID/UID reuse the kernel task interface. The UID is the raw kernel UID. comm comparisons take a snapshot under task_lock. This intentionally differs from stock, where the unlocked strcmp can give a different result during a thread rename.<br>
<sub>共用源码用 `task::current()` 取得 `Current` 令牌（!Send、!Sync），每次查询重新解析 current，不缓存裸指针；只在进程上下文用。`CurrentExt` 提供 flags/is_kswapd/prio/comm_eq/leader_comm_eq/leader_oom_score_adj，6.18 也给 `kernel::task::CurrentTask` 实现。PID/UID 复用 kernel 的任务接口，UID 是原始内核 UID。comm 比较用 task_lock 取快照；原厂无锁 strcmp 在线程改名的瞬间可能不同，这个差异是有意的。</sub>

`current_uid()` reads the raw UID in `current->cred`, including `override_creds()`. `Task::uid()` reads `real_cred` and cannot substitute for this query.<br>
<sub>`current_uid()` 读取 `current->cred` 中的原始 UID，也反映 `override_creds()` 的覆盖。`Task::uid()` 读取 `real_cred`，不能代替这个查询。</sub>

`task::find_by_vpid(&rcu, pid)` is C `find_task_by_vpid()`: the task is borrowed for the RCU
read lock. `Task::try_get()` is `tryget_task_struct()`, a reference that keeps such a task past the
read lock, as `ARef<Task>` (for such a borrow it always succeeds: the task list's reference is
dropped only after the read lock). `UserRef` holds one reference
to a `struct user_struct`: `UserRef::find(uid)` is `find_user()`, `UserRef::from_task(task)`
`get_uid(__task_cred(task)->user)`, and drop `free_uid()`. `find()` and the drop take the UID hash
lock: not in NMI context, and with `PREEMPT_RT` not in hard interrupt context or under a raw
spinlock.<br>
<sub>`task::find_by_vpid(&rcu, pid)` 即 C 的 `find_task_by_vpid()`：任务借用期为 RCU 读锁区间。`Task::try_get()` 即 `tryget_task_struct()`，拿一个计数让任务活过读锁，类型为 `ARef<Task>`（对这种借用总能成功：任务链表持有的计数要等读锁结束后才放）。`UserRef` 持有 `struct user_struct` 的一个计数：`UserRef::find(uid)` 即 `find_user()`，`UserRef::from_task(task)` 即 `get_uid(__task_cred(task)->user)`，drop 即 `free_uid()`。`find()` 和 drop 会拿 UID 哈希锁：不能在 NMI 上下文用；开 `PREEMPT_RT` 时也不能在硬中断上下文或 raw spinlock 下用。</sub>

`task::processes(&rcu)` walks the thread group leaders (C `for_each_process`) and
`Task::threads(&rcu)` the threads of one group (`for_each_thread`); `processes(&rcu).flat_map(|p|
p.threads(&rcu))` is `for_each_process_thread`. The RCU guard keeps each returned task
allocated, but a task may exit during the walk. `Task::running_cpu()` is the CPU that a running
task is on, if that CPU is online (racy, as in C); `Task::is_current()` compares with `current`
in any context. `task::capable(Capability::SYS_BOOT)` (or `SYS_ADMIN`) is C `capable()`, LSM audit included, and
`task::in_interrupt()` is C `in_interrupt()`.<br>
<sub>`task::processes(&rcu)` 遍历线程组组长（C 的 `for_each_process`），`Task::threads(&rcu)` 遍历一个线程组的线程（`for_each_thread`）；`processes(&rcu).flat_map(|p| p.threads(&rcu))` 即 `for_each_process_thread`。RCU 守卫保证返回的任务不被释放，但遍历期间任务可能退出。`Task::running_cpu()` 给出正在运行的任务所在的 CPU（该 CPU 在线时；和 C 一样有竞态）；`Task::is_current()` 在任何上下文都可以和 `current` 比较。`task::capable(Capability::SYS_BOOT)`（或 `SYS_ADMIN`）即 C 的 `capable()`，包括 LSM 审计；`task::in_interrupt()` 即 C 的 `in_interrupt()`。</sub>

`lunar::oem_slot! { static SLOT = task_struct.android_oem_data1[5]; }` declares a `task::OemSlot`
whose `get`/`set` are `READ_ONCE`/`WRITE_ONCE` of that word. The build fails when the index is
not below the array length. The macro also puts the NUL-terminated record
`task_struct.android_oem_data1[5]` into the object's `.rodata.lunar_slots` section, and the
feature lists the same string in `[kmi] slots` of its manifest, which the cross-feature and
stock slot checks read. `VendorSlot` is the runtime claim on `android_vendor_data1` instead.<br>
<sub>`lunar::oem_slot! { static SLOT = task_struct.android_oem_data1[5]; }` 声明一个 `task::OemSlot`，`get`/`set` 是对这个字的 `READ_ONCE`/`WRITE_ONCE`。下标不小于数组长度时编译失败。宏还把以 NUL 结尾的记录 `task_struct.android_oem_data1[5]` 放进目标文件的 `.rodata.lunar_slots` 节；特性在 manifest 的 `[kmi] slots` 里写同一个字符串，跨特性和原厂槽位检查都读它。运行时登记 `android_vendor_data1` 用的是 `VendorSlot`。</sub>

`frozen_state(&Task)` borrows a live task (the caller typically holds an `ARef<Task>`) and takes the RCU read lock internally. It checks freezing, `TASK_FROZEN`, `CGRP_FREEZE` on the default cgroup for non-kernel threads, and `cgroup_task_frozen`. The caller need not hold a separate RCU read lock. Use `Context::set_reclaim_flags(on)` only in the corresponding lunar kthread's run. Set the flags on entry to the reclaim scope and clear them on exit. It does not save and restore flags for nested scopes.<br>
<sub>`frozen_state(&Task)` 接受活任务借用（通常调用方拿 `ARef<Task>`），内部取 RCU，检查 freezing、`TASK_FROZEN`、非内核线程默认 cgroup 的 `CGRP_FREEZE` 和 `cgroup_task_frozen`。调用方不用另持 RCU。`Context::set_reclaim_flags(on)` 只在对应 lunar kthread 的 run 中用，进入 reclaim 范围设、离开清；它不是嵌套的标志保存/恢复器。</sub>

`KThread::task()` borrows the thread's task, for `set_user_nice()` and the other task queries.
In `run`, `Context::try_to_freeze()` is C `try_to_freeze()` and `Context::sleep(timeout)` is
`set_current_state(TASK_INTERRUPTIBLE); schedule_timeout(timeout)`, which any wake or a stop ends
early. `sync::StaticWaitQueue` is a `wait_queue_head_t` in a static: `init(c"name")` is
`init_waitqueue_head()`, `is_active()` `waitqueue_active()`, `wake_up()`
`wake_up_interruptible()`, and `wait_freezable(cond)` `wait_event_freezable()`. Before `init`,
`is_active()` is false and `wake_up()` does nothing, so a waker that can run first, such as an
exported function, needs no check of its own.<br>
<sub>`KThread::task()` 借出线程的任务，用于 `set_user_nice()` 等任务查询。在 `run` 里，`Context::try_to_freeze()` 即 C 的 `try_to_freeze()`，`Context::sleep(timeout)` 即 `set_current_state(TASK_INTERRUPTIBLE); schedule_timeout(timeout)`，任何唤醒或停止都会提前结束它。`sync::StaticWaitQueue` 是放在 static 里的 `wait_queue_head_t`：`init(c"name")` 即 `init_waitqueue_head()`，`is_active()` 即 `waitqueue_active()`，`wake_up()` 即 `wake_up_interruptible()`，`wait_freezable(cond)` 即 `wait_event_freezable()`。`init` 之前 `is_active()` 为假、`wake_up()` 什么也不做，所以可能先跑的唤醒方（比如导出函数）不用自己再检查。</sub>

`Task::comm()` copies `comm` one byte at a time with `READ_ONCE`, as C code does without
`task_lock()`, into a `Comm` that derefs to the bytes before the NUL. It prints like `%s` when the
name is UTF-8; a byte outside a UTF-8 character prints as `\xNN`. `Task::group_leader(&rcu)` is
`READ_ONCE(task->group_leader)` for any task, valid for the RCU read lock, and `None` once the
task has been reaped (C `pid_alive()`). `Current::group_leader()` needs no lock and hides it on the
token: write `let me = current();` and then `(*me).group_leader(&rcu)`. `Task::set_scheduler(policy, sched_priority)` is
`sched_setscheduler_nocheck()`, process context only, with the policies in `task::policy`
(`FIFO`, `RR`, ..., `RESET_ON_FORK` as a flag), `policy::realtime(p)` for C `rt_policy()`, and
`task::MAX_RT_PRIO` to turn a kernel priority into a `sched_priority`.<br>
<sub>`Task::comm()` 用 `READ_ONCE` 逐字节拷 `comm`（同 C 不取 `task_lock()` 的拷法），得到的 `Comm` 解引用为 NUL 之前的字节。名字是 UTF-8 时打印同 `%s`；不属于 UTF-8 字符的字节打印成 `\xNN`。`Task::group_leader(&rcu)` 是任意任务的 `READ_ONCE(task->group_leader)`，借用期为 RCU 读锁区间，任务已被回收时给 `None`（C 的 `pid_alive()`）。`Current::group_leader()` 不用锁，在令牌上会遮住它：先 `let me = current();`，再写 `(*me).group_leader(&rcu)`。`Task::set_scheduler(policy, sched_priority)` 即 `sched_setscheduler_nocheck()`，只能在进程上下文调用；策略常量在 `task::policy`（`FIFO`、`RR` 等，`RESET_ON_FORK` 作标志位），`policy::realtime(p)` 即 C 的 `rt_policy()`，`task::MAX_RT_PRIO` 用来把内核优先级换成 `sched_priority`。</sub>

### binder

`lunar::binder` reads the Binder driver's private objects (`drivers/android/binder_internal.h`)
through the layout of the branch being built. A view is only ever borrowed: a binder hook from
the catalogue, a locked walk or a guard proves that the object stays allocated for the borrow.
The fields that Binder protects with a lock are reachable only through a guard of that lock.
Fields set before Binder publishes the object are plain reads; fields that change are read once
with `READ_ONCE`, as in C.<br>
<sub>`lunar::binder` 按所编分支的布局读 Binder 驱动的私有对象（`drivers/android/binder_internal.h`）。视图只以借用出现：目录里的 binder 钩子、加锁遍历或守卫证明对象在借用期内不被释放。Binder 用锁保护的字段只能经该锁的守卫访问。对象发布前就定下的字段直接读；会变的字段读一次 `READ_ONCE`，同 C。</sub>

| Lock<br><sub>锁</sub> | Proof<br><sub>证明</sub> | Protects<br><sub>保护</sub> |
|---|---|---|
| `binder_procs_lock` | `ProcList::lock()` → `ProcListGuard`; process context only<br><sub>`ProcList::lock()` → `ProcListGuard`；只能在进程上下文</sub> | The list of all processes (`ProcListGuard::iter()`); a listed process stays allocated<br><sub>所有进程的链表（`ProcListGuard::iter()`）；表里的进程不会被释放</sub> |
| `proc->inner_lock` | `Proc::lock()` → `ProcGuard` (derefs to `ProcLocked`, which has no `lock()`); hooks that run under it lend `&ProcLocked`<br><sub>`Proc::lock()` → `ProcGuard`（解引用为没有 `lock()` 的 `ProcLocked`）；在锁内运行的钩子直接借出 `&ProcLocked`</sub> | Threads, todo lists, `is_frozen` (`ProcLocked::thaw()` clears it, nothing else); a thread's stack and todo list (`ProcLocked::thread()` → `ThreadLocked`, `None` for an exited thread)<br><sub>线程树、todo 链表、`is_frozen`（`ProcLocked::thaw()` 只清这一位）；线程的栈和 todo（`ProcLocked::thread()` → `ThreadLocked`，已退出的线程给 `None`）</sub> |
| `t->lock` | `Transaction::lock()` → `TransactionGuard` | `from`, `to_proc`, `to_thread` |

The lock order is binder.c's: `binder_procs_lock`, then an inner lock, then a transaction lock.
The types do not enforce it: never lock a process while a transaction lock is held, or the process that a hook already
holds locked; lockdep reports both.<br>
<sub>锁序同 binder.c：先 `binder_procs_lock`，再 inner 锁，再事务锁。类型不强制锁序：持事务锁时不要锁进程，也不要再锁钩子已经锁着的进程；lockdep 两种都会报。</sub>

A transaction is lent in the state it is in:<br>
<sub>事务按所处状态借出：</sub>

| View<br><sub>视图</sub> | State<br><sub>状态</sub> | Lent by<br><sub>借出方</sub> | Adds<br><sub>多出的</sub> |
|---|---|---|---|
| `Fresh` | Just allocated; 6.18 has not set flags or code yet<br><sub>刚分配；6.18 还没设 flags 和 code</sub> | `android_vh_binder_transaction_init` | Only the vendor word<br><sub>只有厂商字</sub> |
| `Transaction` | Any later state<br><sub>之后任何状态</sub> | `ThreadLocked::stack()`, `Outgoing::parent()`, `android_vh_binder_restore_priority`, `android_vh_free_oem_binder_struct` | Flags, code, `need_reply()`, the vendor word, `lock()`<br><sub>flags、code、`need_reply()`、厂商字、`lock()`</sub> |
| `Pending` | Not yet delivered to user space, so its buffer stays allocated<br><sub>还没交给用户态，缓冲区不会被释放</sub> | `android_vh_binder_set_priority`, `Work::transaction()` | `buffer()` |
| `Outgoing` | Being queued by the running task<br><sub>当前任务正在排队发送</sub> | `android_vh_binder_proc_transaction*` | `parent()` (`t->from_parent`)<br><sub>`parent()`（`t->from_parent`）</sub> |

Once a transaction is delivered, user space can free its buffer (`BC_FREE_BUFFER`): Binder detaches
it under the target's inner lock, then frees it. So a plain `Transaction` has no `buffer()`. Fields
are reached by name through the bindgen layout of the branch being built: a tag that moves a field
moves the read with it, and one that renames or drops a field stops the build. Bitfields are
decoded with bindgen's getters, which follow a bit within its storage unit; a bit that moves to
another unit reads as 0 unnoticed.<br>
<sub>事务交付后用户态就能释放缓冲区（`BC_FREE_BUFFER`）：Binder 持目标进程的 inner 锁把它摘下，再释放。所以普通 `Transaction` 没有 `buffer()`。字段按名字经所编分支的 bindgen 布局访问：新 tag 挪了字段，读取跟着挪；改名或删掉字段，编译直接失败。位域经 bindgen 的 getter 读，能跟住同一存储单元里的位移动；位挪到别的存储单元时读成 0，不会报错。</sub>

Only a transaction's target side pops it from the sender's stack and drops the sender. Every
lender of a `Transaction` is that side, holds the inner lock that side takes first, or lends a
transaction that the target has not received yet; a new catalogue entry must keep that rule.<br>
<sub>只有事务的目标一侧会把它从发送方栈上弹出并放掉发送方。每个借出 `Transaction` 的地方要么就是这一侧，要么持有这一侧要先拿的 inner 锁，要么借出的事务目标还没收到；新加目录条目也要守这条。</sub>

```c
/* C */
spin_lock(&proc->inner_lock);
stack = thread->transaction_stack;
sync = stack && !(stack->flags & TF_ONE_WAY);
spin_unlock(&proc->inner_lock);
```

```rust
// lunar
let sync = proc
    .lock()
    .thread(thread)
    .and_then(|thread| thread.stack())
    .is_some_and(|stack| !stack.oneway());
```

### mm::stat and mm::folio · :stat 与 mm::folio

stat provides an approximate global snapshot without requiring callers to hold a lock. Regular node/zone reads clamp transient negative values to zero, while raw reads preserve them. The currently named items are InactiveFile and FreePages. `totalram_pages()` is C `totalram_pages()`. `nr_swap_pages` reads the raw count. `high_wmark_sum(nid)` includes the boost and returns zero for invalid or offline nodes. folio keeps only nr_pages/mapcount, which are the operations the two MiCode users actually use. These are unsafe raw pointer accesses. The caller must hold a reference to a non-null folio or a lock that prevents it from being freed or split. A reference alone does not stabilize the mapping count during concurrent updates. This layer leaves the LRU and custom folio flags untouched.<br>
<sub>stat 是近似全局快照，不要求调用方持锁；node/zone 普通读取把瞬时负数截到零，raw 保留负数。当前具名项是 InactiveFile 和 FreePages；`totalram_pages()` 即 C 的 `totalram_pages()`；`nr_swap_pages` 读原始计数，`high_wmark_sum(nid)` 含 boost，无效/离线节点给零。folio 仅保留 MiCode 两个用户实际用的 nr_pages/mapcount；它们是 unsafe 裸指针访问，调用方须持非空 folio 的引用或防释放/拆分的锁。引用本身不让并发映射计数稳定；本层不改 LRU 或自定义 folio 标志。</sub>

`stat::mem_available()` is `si_mem_available()` (`MemAvailable`) and `stat::swap_total()` the
`totalswap` of `si_swapinfo()`, in pages; `swap_total()` takes `swap_lock`. `mm::lru_gen_enabled()`
is `lru_gen_enabled()`, which can change at any time, and `mm::MAX_SWAPPINESS` is
`MAX_SWAPPINESS`.<br>
<sub>`stat::mem_available()` 即 `si_mem_available()`（`MemAvailable`），`stat::swap_total()` 即 `si_swapinfo()` 的 `totalswap`，单位都是页；`swap_total()` 会拿 `swap_lock`。`mm::lru_gen_enabled()` 即 `lru_gen_enabled()`，随时可能变；`mm::MAX_SWAPPINESS` 即 `MAX_SWAPPINESS`。</sub>

### cgroup

`unsafe MemCgroupRef::from_raw` accepts only a memcg already protected by a reference held by the caller and returns None for NULL. It calls css_get internally. clone takes another reference, and drop calls css_put. A raw pointer borrow lasts only for the owner's lifetime. `current_css_name_eq(SubsysId::Cpuset, name)` takes the RCU read lock and kernfs path protection internally. Like dynamic_readahead, it uses a 128-byte buffer, treats truncation as a mismatch, and matches the last path component. Call it in process context without taking an external lock. It answers top-level cpusets from a lockless name cache first. `current_cpuset_name_matches(name, prefix)` returns that cache's answer for an exact or prefix match, or `None` when only a locked name copy can answer: a deeper cgroup, an empty or 24-byte or longer `name`, or 6.15 and later. C callers include `<lunar/rust_cgroup.h>`.<br>
<sub>`unsafe MemCgroupRef::from_raw` 只接受调用方已有引用保护的 memcg，NULL 返回 None；内部 css_get，clone 再加，drop 对应 css_put。裸指针借用只活到所有者的生命周期内。`current_css_name_eq(SubsysId::Cpuset, name)` 内部取 RCU 和 kernfs 路径保护，使用与 dynamic_readahead 相同的 128 字节缓冲、截断判不等及末段匹配；进程上下文调用，无需外持锁。顶层 cpuset 先由无锁名称缓存回答。`current_cpuset_name_matches(name, prefix)` 返回该缓存的精确或前缀匹配结果；只有加锁复制名称才能回答时（更深的 cgroup、空的或 24 字节及以上的 `name`、6.15 及以后）返回 `None`。C 调用方 include `<lunar/rust_cgroup.h>`。</sub>

`Subsys`, `Taskset` and `Css` borrow the arguments of the `android_vh_cgroup_attach` hook for
one call. `Subsys::is_cpu()` tests `ss->id == cpu_cgrp_id`. `Taskset::tasks()` yields each task
with its destination css through `cgroup_taskset_first`/`next`; the cursor lives in the taskset,
as in C, so two interleaved iterations disturb each other (wrong, but not undefined behaviour).
`Css::kernfs_path(&mut buf)` writes the cgroup path from its root and returns it, or `None` when
it does not fit with its NUL. `Css::name(&mut buf)` copies the cgroup's own name as C
`cgroup_name()` does, under kernfs's rename lock: `/` for the root, truncated to fit with its NUL.
`Css::id()` is C `css->id`, which is 1 for the root.<br>
<sub>`Subsys`、`Taskset`、`Css` 在一次调用内借用 `android_vh_cgroup_attach` 钩子的参数。`Subsys::is_cpu()` 判断 `ss->id == cpu_cgrp_id`。`Taskset::tasks()` 通过 `cgroup_taskset_first`/`next` 逐个给出任务及其目标 css；游标和 C 一样存在 taskset 里，两个交错的迭代会互相打乱（结果错，但不是未定义行为）。`Css::kernfs_path(&mut buf)` 写入从根开始的 cgroup 路径并返回它，连同 NUL 放不下时返回 `None`。`Css::name(&mut buf)` 像 C `cgroup_name()` 一样在 kernfs 改名锁下复制 cgroup 自己的名字：根为 `/`，放不下时截断到连同 NUL 放得下。`Css::id()` 即 C 的 `css->id`，根为 1。</sub>

`MemCgroup::root()` borrows the root memcg, which is never freed. `tryget_online()` is
`css_tryget_online()` and returns the reference it took. `id()` is `mem_cgroup_id()`,
`is_dying()` is `css_is_dying(&memcg->css)` and `page_state(PageState::ActiveAnon)` is
`memcg_page_state(memcg, NR_ACTIVE_ANON)`, negative values read as 0; `as_ptr()` gives the C
memcg for fields that lunar does not wrap, such as `android_oem_data1`. In the
`android_vh_mem_cgroup_charge` hook, `Charge::set(held)` puts the slot's reference and hands
`held` to the caller, as C `css_put(&(*memcg)->css); *memcg = held;`.<br>
<sub>`MemCgroup::root()` 借用永不释放的根 memcg。`tryget_online()` 即 `css_tryget_online()`，返回它取到的引用。`id()` 即 `mem_cgroup_id()`，`is_dying()` 即 `css_is_dying(&memcg->css)`，`page_state(PageState::ActiveAnon)` 即 `memcg_page_state(memcg, NR_ACTIVE_ANON)`，负值读作 0；`as_ptr()` 给出 C 的 memcg，用来读 lunar 没有封装的字段，比如 `android_oem_data1`。在 `android_vh_mem_cgroup_charge` 钩子里，`Charge::set(held)` 放掉槽里的引用并把 `held` 交给调用方，等价 C 的 `css_put(&(*memcg)->css); *memcg = held;`。</sub>

### cgroup files, eventfd and lru · cgroup 文件、eventfd 与 lru

```rust,ignore
lunar::cgroup! {
    MCTRL_FILES {
        controller: memory,
        prefix: mctrl,
        score {
            read_u64: score_read,
            write_u64: score_write,
        },
        group_param {
            root_only: true,
            show: group_param_show,
            write: group_param_write,
        },
    },
}

lunar::cgroup! {
    PREFER_FILES {
        controller: cpu,
        prefer_order {
            read_s64: prefer_order_read,
            write_s64: prefer_order_write,
        },
    },
}

let files = MCTRL_FILES.register()?; // memory.mctrl.score, memory.mctrl.group_param
let prefer = PREFER_FILES.register()?; // cpu.prefer_order
```

`cgroup!` declares the C `cftype` array of `cgroup_add_legacy_cftypes(&<controller>_cgrp_subsys,
..)`. `controller` is required: `memory` or `cpu`. The file name is `<prefix>.<block>`, or the
block name without a `prefix`, after the controller's name. A block names its handlers by their C
field (`read_u64`, `write_u64`, `read_s64`, `write_s64`, `show` for `seq_show`, `write`), and the
cgroup core derives the mode from them. `root_only` and `not_on_root` are the two `CFTYPE_*`
flags; a block may carry `#[cfg(..)]`. Handlers take the group first and return `Result`: a
memory file's handlers get `&MemCgroup`, a cpu file's the controller's `&Css` (`css.id()` is C
`css->id`). A read error comes out as C's `return -errno;` (`-EPERM` reads 18446744073709551615
from a `u64` file); a `write` handler gets the input as `&CStr` and success writes all of it.
Dropping the registration is `cgroup_rm_cftypes()`; registering the same declaration twice gives
`EBUSY`. `cgroup::files::seq_write(m, bytes)` is C `seq_write()`: a `show` handler writes bytes
that are not UTF-8, such as a name copied from user space, as they are. `lunar::cgroup` is also the
module of these types, so import its items (`use lunar::cgroup::{Css, MemCgroup};`), not the
module: a bare `use lunar::cgroup;` brings the macro too, and the build refuses it.<br>
<sub>`cgroup!` 声明 `cgroup_add_legacy_cftypes(&<controller>_cgrp_subsys, ..)` 用的 C `cftype` 数组。`controller` 必写：`memory` 或 `cpu`。文件名是控制器名后接 `<prefix>.<块名>`，不写 `prefix` 时就是块名。块里用 C 字段名写处理函数（`read_u64`、`write_u64`、`read_s64`、`write_s64`、`show` 对应 `seq_show`、`write`），模式由 cgroup 核心按处理函数推出。`root_only`、`not_on_root` 就是两个 `CFTYPE_*` 标志；块可以带 `#[cfg(..)]`。处理函数第一个参数是所属的组，返回 `Result`：内存控制器文件拿 `&MemCgroup`，cpu 控制器文件拿该控制器的 `&Css`（`css.id()` 即 C 的 `css->id`）。读出错时和 C 的 `return -errno;` 一样（`u64` 文件里 `-EPERM` 读出 18446744073709551615）；`write` 拿到 `&CStr`，成功即写入全部输入。丢掉注册即 `cgroup_rm_cftypes()`；同一声明注册两次返回 `EBUSY`。`cgroup::files::seq_write(m, bytes)` 即 C 的 `seq_write()`：`show` 处理函数把不是 UTF-8 的字节（比如从用户空间拷来的名字）原样写出。`lunar::cgroup` 同时也是这些类型所在的模块，所以引入它的条目（`use lunar::cgroup::{Css, MemCgroup};`），不要引入模块本身：单写 `use lunar::cgroup;` 会连宏一起引入，构建会拒绝。</sub>

`Eventfd::get(fd)` is `eventfd_ctx_fdget()` in the writer's process context and drops with
`eventfd_ctx_put()`; `signal()` works in any context. `EventfdSlot::replace(Some(event))` swaps
the slot and, when it held one, waits for an RCU grace period before handing it back;
`signal()` reads the slot under RCU and says whether it held one (C: `xchg` + `synchronize_rcu`
+ `eventfd_ctx_put`, and `rcu_dereference` + `eventfd_signal`).<br>
<sub>`Eventfd::get(fd)` 在写入者的进程上下文里做 `eventfd_ctx_fdget()`，丢掉时 `eventfd_ctx_put()`；`signal()` 任意上下文可用。`EventfdSlot::replace(Some(event))` 交换槽，槽里原来有就先等一个 RCU 宽限期再交回；`signal()` 在 RCU 下读槽并返回是否有（C：`xchg` + `synchronize_rcu` + `eventfd_ctx_put`，`rcu_dereference` + `eventfd_signal`）。</sub>

```rust,ignore
memcg.move_charges(|mover| { // 6.12 only
    for node in lunar::mm::memory_nodes() {
        let mut walk = Lruvec::of(memcg, node).walk_file(nr_to_scan);
        while let Some(batch) = walk.isolate() {
            for folio in batch {
                if let Some(locked) = folio.try_lock() {
                    let _ = mover.to_root(&locked);
                }
            } // each folio back on the LRU: folio_add_lru() + folio_put()
        }
    }
});
```

`walk_file` scans the inactive then the active file list, or the multi-gen LRU from its oldest
file generation and highest zone, as `lrugen.enabled` says when the walk starts. `isolate()`
takes up to 32 folios (`SWAP_CLUSTER_MAX`) off the lists under the LRU lock, with interrupts
off while it holds the lock; a folio that is being isolated elsewhere or freed stays in place
and is counted in `stats()`. A folio that iteration hands out, and every one it does not, goes
back on the LRU when dropped, through the per-CPU LRU batches: walk in task context, not in
an interrupt handler. `MemCgroup::move_charges(f)` marks the memcg as moving
(`moving_account`, then `synchronize_rcu()`, as the v1 charge mover does) so that folio
statistics updaters take its move lock, runs `f` with a `ChargeMover`, and sleeps.
`ChargeMover::to_root` is `mem_cgroup_move_account()` to the root memcg followed by
`mem_cgroup_cancel_charge()` of the old memcg, because the move leaves the page counters alone
and the root is never charged; it needs interrupts on, and refuses a file folio that
truncation has already taken out of the page cache or one of PMD size. Both charge migration
APIs are available only on 6.12.<br>
<sub>`walk_file` 依开始时的 `lrugen.enabled` 扫非活跃再活跃文件链表，或从最老的文件代、最高的 zone 扫多代 LRU。`isolate()` 持 LRU 锁（持锁期间关中断），一次从链表取下至多 32 个 folio（`SWAP_CLUSTER_MAX`）；别处正在隔离或正被释放的 folio 留在原处，计入 `stats()`。迭代交出的 folio 和没交出的都在丢掉时经每 CPU 的 LRU 批放回 LRU：要在任务上下文里走，不能在中断处理里。`MemCgroup::move_charges(f)` 把 memcg 标成正在迁移（`moving_account` 后 `synchronize_rcu()`，和 v1 的计费迁移一样），让 folio 统计更新方改拿它的 move 锁，再带着 `ChargeMover` 跑 `f`；会睡眠。`ChargeMover::to_root` 即先 `mem_cgroup_move_account()` 移到根 memcg，再对原 memcg 做 `mem_cgroup_cancel_charge()`：移动不碰页计数，根又从不计费。要求开中断；截断已移出页缓存的文件 folio 和 PMD 大小的文件 folio 不搬。这两个计费迁移接口只在 6.12 中提供。</sub>

### page_cache · 页缓存

```rust,ignore
let file = File::get(fd)?; // 6.12 only
let inode = file.cache_inode().ok_or(EBADF)?;
inode.change_oem_bits(7, 1);
for batch in inode.mapping().walk(0..=usize::MAX) {
    for folio in batch.iter() {
        if folio.charged_to(memcg) {
            if let Some(isolated) = folio.isolate() {
                // move the charge, then drop: back on the LRU
            }
        }
    }
} // each batch drops its folio references
```

`File::get(fd)` is `fget()` in the calling task; `cache_inode()` is the regular file's inode,
the real one under overlayfs, and `None` for an `O_PATH` file or anything that is not a
regular file. `oem_bits()` and `change_oem_bits(clear, set)` read and change the four bits of
`i_state` from bit 28 up, which no kernel flag uses; the change takes `i_lock`, the read does
not, as in C. `AddressSpace::walk(pages)` is `find_get_entries()` over a page index range: each
step takes references to the folios among the next `BATCH` (31) entries under the RCU read
lock, hands out each folio once, and the batch drops the references when it drops. `Folio::has_oem`, `set_oem` and `clear_oem` are the atomic
`PG_oem_reserved_1` to `_4` operations. `private()` reads `folio->private` as a number and the
unsafe `set_private()` stores one, for a folio that no filesystem uses yet, such as one
between `android_vh_filemap_add_folio` and `android_vh_mem_cgroup_charge`. `charged_to(memcg)`
compares addresses only. `isolate()` is `folio_isolate_lru()` and returns the `IsolatedFolio`
of `lru`. `MemCgroupRef::tryget_rcu(ptr, &rcu)` takes a reference to a memcg whose pointer is
published under RCU, and `None` once it is offline. Walks and isolation run in task context.<br>
<sub>`File::get(fd)` 即在调用任务里 `fget()`；`cache_inode()` 给普通文件的 inode（overlayfs 下给底层真实的那个），`O_PATH` 文件或非普通文件给 `None`。`oem_bits()` 和 `change_oem_bits(clear, set)` 读写 `i_state` 从第 28 位起的四位（内核标志不用）；改时拿 `i_lock`，读不拿，和 C 一样。`AddressSpace::walk(pages)` 即按页索引范围 `find_get_entries()`：每步在 RCU 读锁下给接下来 `BATCH`（31）个条目里的 folio 拿引用，每个 folio 只给一次，批丢掉时放掉引用。`Folio::has_oem`、`set_oem`、`clear_oem` 是原子的 `PG_oem_reserved_1` 到 `_4` 操作。`private()` 把 `folio->private` 当数读，unsafe 的 `set_private()` 存一个数，只用于还没有文件系统在用的 folio，比如 `android_vh_filemap_add_folio` 和 `android_vh_mem_cgroup_charge` 之间的那个。`charged_to(memcg)` 只比地址。`isolate()` 即 `folio_isolate_lru()`，返回 `lru` 的 `IsolatedFolio`。`MemCgroupRef::tryget_rcu(ptr, &rcu)` 给在 RCU 下发布的 memcg 指针拿引用，已下线时给 `None`。走页缓存和隔离都要在任务上下文里。</sub>

`Lruvec::pages(List::ActiveAnon)` is `lruvec_page_state(lruvec, NR_ACTIVE_ANON)`, one of the
four LRU lists. `MemCgroup::reclaim(pages, Reclaim { swap, proactive, swappiness })` is
`try_to_free_mem_cgroup_pages(memcg, pages, GFP_KERNEL, options, &swappiness)`, with
`MEMCG_RECLAIM_MAY_SWAP` and `MEMCG_RECLAIM_PROACTIVE` as the two flags and `None` for the
memcg's own swappiness; it sleeps and returns the pages reclaimed.<br>
<sub>`Lruvec::pages(List::ActiveAnon)` 即 `lruvec_page_state(lruvec, NR_ACTIVE_ANON)`，四个 LRU 链表之一。`MemCgroup::reclaim(pages, Reclaim { swap, proactive, swappiness })` 即 `try_to_free_mem_cgroup_pages(memcg, pages, GFP_KERNEL, options, &swappiness)`，两个标志对应 `MEMCG_RECLAIM_MAY_SWAP`、`MEMCG_RECLAIM_PROACTIVE`，`swappiness` 为 `None` 时用 memcg 自己的值；会睡眠，返回回收的页数。</sub>

### cpu, cpumask, and cpufreq · cpu、cpumask 与 cpufreq

cpu provides capacity (zero for out-of-range CPUs), possible_cpus, online_mask, and set_current_affinity. online_mask takes cpus_read_lock internally and returns an owned `Result<CpumaskVar>`. It may allocate or sleep. Hotplug can still change which CPUs are online after it returns. Affinity changes affect only current. Call from process context without holding scheduler or hotplug locks.<br>
<sub>cpu 提供 capacity（越界给零）、possible_cpus、online_mask 和 set_current_affinity。online_mask 内部取 cpus_read_lock，返回拥有的 `Result<CpumaskVar>`；可能分配/睡眠，返回后热插拔仍可改在线状态。affinity 只改 current，进程上下文调用，不持调度或热插拔锁。</sub>

The 6.12 cpumask is a port from r75. `Cpumask` is a borrowed view, `CpumaskVar` owns the storage, and `CpuId` validates the range against nr_cpu_ids. set/clear are non-atomic and require an exclusive mutable borrow. Raw pointer constructors such as as_ref/as_mut_ref are unsafe. The caller guarantees liveness and access rights for the entire borrow. r73 keeps Flags::as_raw private, so offstack allocation uses KBox and remains compatible with the kfree in free_cpumask_var. 6.18 uses the kernel implementation directly.<br>
<sub>6.12 的 cpumask 是 r75 移植：`Cpumask` 是借用视图，`CpumaskVar` 才拥有存储，`CpuId` 验证 nr_cpu_ids 范围。set/clear 非原子，要求独占可变借用；as_ref/as_mut_ref 等裸指针构造是 unsafe，调用方保证整个借用期间的存活和访问权限。r73 不公开 Flags::as_raw，offstack 分配用 KBox，仍与 free_cpumask_var 的 kfree 兼容。6.18 直接使用 kernel 的实现。</sub>

The mask operations call the C function or macro of the same name, so their bounds are the C
ones (`nr_cpu_ids`, or `NR_CPUS` where it fits one word). A returned CPU is a `CpuId` below
`nr_cpu_ids`; where C returns `nr_cpu_ids` or more for "none", Rust returns `None`. `iter()`
stops at `nr_cpu_ids`. The global masks are borrowed views read without the hotplug lock, so a
result can be stale at once (except `possible`, fixed after boot). `cpumask::Static` is a full
`cpumask_t` with a `const fn new()`: a `static` of it takes atomic `set`/`clear` through `&`, and
the whole-mask operations, which need `&mut`, go through a lock guard
(`sync::RawSpin<cpumask::Static>`).<br>
<sub>掩码操作调用同名的 C 函数或宏，边界与 C 一致（`nr_cpu_ids`，或 `NR_CPUS` 能放进一个字时用 `NR_CPUS`）。返回的 CPU 是小于 `nr_cpu_ids` 的 `CpuId`；C 用不小于 `nr_cpu_ids` 的值表示“没有”的地方，Rust 返回 `None`。`iter()` 到 `nr_cpu_ids` 为止。全局掩码是不取热插拔锁读取的借用视图，结果随时可能过期（`possible` 启动后不变）。`cpumask::Static` 是完整的 `cpumask_t`，有 `const fn new()`：它的 `static` 通过 `&` 做原子的 `set`/`clear`，需要 `&mut` 的整掩码操作通过锁守卫进行（`sync::RawSpin<cpumask::Static>`）。</sub>

| C | lunar |
| --- | --- |
| `cpumask_and(&dst, a, b)` | `dst.and(a, b)` |
| `cpumask_andnot(&m, &m, cpu_halt_mask)` | `m.andnot_with(halted)` |
| `cpumask_first(m)`, `cpumask_next(cpu, m)`, `cpumask_last(m)` | `m.first()`, `m.next(cpu)`, `m.last()` |
| `for_each_cpu(cpu, m)` | `for cpu in m.iter()` |
| `cpumask_subset(a, b)`, `cpumask_equal(a, b)` | `a.subset(b)`, `a.equal(b)` |
| `cpu_online_mask`, `cpu_active(cpu)` | `cpumask::online()`, `cpumask::active().test(cpu)` |
| `cpumask_t m = CPU_MASK_NONE;` `cpumask_set_cpu(cpu, &m);` | `static M: cpumask::Static = cpumask::Static::new();` `M.set(cpu);` |

`lunar::input_handler!` declares an input handler like C's `struct input_handler`: a name, an
event function `fn(u32, u32, i32)` (type, code, value) and one id row per device kind, each
listing the codes the device must have per bitmap (`evbit: [EV_ABS]`, `absbit: [ABS_X, ABS_Y]`).
lunar's connect allocates a handle, registers it and opens the device; disconnect undoes that.
`HANDLER.register()?` returns a guard that unregisters on drop. The handles are named after the
handler; an optional `handle: c"cpufreq",` gives them another name (C `handle->name`, listed under
`Handlers=` in `/proc/bus/input/devices`). The event function runs in atomic context, under the
device's `event_lock` with IRQs disabled: it must not sleep.<br>
<sub>`lunar::input_handler!` 像 C 的 `struct input_handler` 一样声明输入处理器：名字、事件函数 `fn(u32, u32, i32)`（类型、代码、值），以及每类设备一行 id，按位图列出设备必须具备的代码（`evbit: [EV_ABS]`、`absbit: [ABS_X, ABS_Y]`）。lunar 的 connect 分配 handle、注册并打开设备，disconnect 反向撤销。`HANDLER.register()?` 返回守卫，丢弃时注销。handle 默认以处理器命名；可选的 `handle: c"cpufreq",` 给它另起名字（C 的 `handle->name`，即 `/proc/bus/input/devices` 里 `Handlers=` 列出的名字）。事件函数在原子上下文中运行，持设备的 `event_lock` 且关中断，不能睡眠。</sub>

```rust,ignore
// C: static struct input_handler boost = { .event = boost_event, .connect = ...,
//            .disconnect = ..., .name = "input-boost", .id_table = boost_ids };
lunar::input_handler! {
    BOOST {
        name: c"input-boost",
        handle: c"cpufreq",
        event: boost_event,
        touchscreen {
            evbit: [EV_ABS],
            absbit: [ABS_MT_POSITION_X, ABS_MT_POSITION_Y],
        },
    },
}
```

`cpu::call_on(cpu, &f)` is `smp_call_function_single(cpu, f, info, 1)` and
`OnlineCpus::on_each(&f)` inside `with_online_cpus` is `on_each_cpu(f, info, 1)`; both wait.
`f` runs in hardirq context on another CPU, or with IRQs disabled on the calling one, so it
must not sleep. Both return EBUSY without sending anything outside task context or with IRQs
disabled, where waiting can deadlock (C warns there and still sends); `call_on` passes ENXIO
through for an offline CPU. `OnlineCpus::all_present()` is `cpumask_equal(cpu_present_mask,
cpu_online_mask)` under the same hotplug read lock. Like `with_online_cpus`, the two
`OnlineCpus` methods exist only with `CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT`. `sync::IrqSaveGuard` is
`local_irq_save`/`local_irq_restore`; drop nested guards in reverse order.<br>
<sub>`cpu::call_on(cpu, &f)` 即 `smp_call_function_single(cpu, f, info, 1)`，在 `with_online_cpus` 里调用的 `OnlineCpus::on_each(&f)` 即 `on_each_cpu(f, info, 1)`，两者都等待完成。`f` 在别的 CPU 上运行于硬中断上下文，在本 CPU 上关中断运行，不能睡眠。不在任务上下文或已关中断时，两者不发送任何东西，直接返回 EBUSY，因为此时等待可能死锁（C 在这里告警后照样发送）；`call_on` 对离线 CPU 原样返回 ENXIO。`OnlineCpus::all_present()` 在同一把热插拔读锁下做 `cpumask_equal(cpu_present_mask, cpu_online_mask)`。和 `with_online_cpus` 一样，这两个 `OnlineCpus` 方法只在开启 `CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT` 时存在。`sync::IrqSaveGuard` 即 `local_irq_save`/`local_irq_restore`，嵌套的守卫按相反顺序丢弃。</sub>

`PolicyRef::get(cpu)` pairs cpufreq_cpu_get/put and returns None if there is no policy. Both trees use their own implementation because the borrowed driver-side Policy in r75 lacks this ownership entry point. All methods run in process context and may sleep. They hold a policy reference and take rwsem internally. The caller must not already hold that lock or a lock the writer needs. related_cpus copies the mask into a `Result<CpumaskVar>`. freq_table copies each valid frequency under the lock without exposing the table pointer. The table can still change between iterations.<br>
<sub>`PolicyRef::get(cpu)` 配对 cpufreq_cpu_get/put，没有策略给 None；两边自写，r75 的借用驱动侧 Policy 不提供这个所有权入口。所有方法在进程上下文且可能睡眠，持 policy 引用并内部取 rwsem；调用方不能已持该锁或 writer 需要的锁。related_cpus 复制为 `Result<CpumaskVar>`，freq_table 逐次在锁下拷贝有效频率，不让表指针逃逸；迭代两步之间表仍可能变化。</sub>

`cpufreq::governor::Registration` pins the descriptor for the CPUFreq core.
The registering FFI supplies the module owner and the lifecycle callbacks.
`governor::Policy` borrows a live, serialized policy for governor operations,
including fast switching. `lunar::cpufreq::governor::sysfs` uses the CPUFreq
core's attribute set, store mutex and kobject release callback for governor
tunables. A loadable caller must keep the kind and callback code resident until
kobject release completes, including deferred release.<br>
<sub>`cpufreq::governor::Registration` 为 CPUFreq 核心固定描述符地址。登记方的 FFI提供模块所有者和生命周期回调。`governor::Policy` 在已有同步保护时借用有效策略，支持包括快切在内的调频器操作。`lunar::cpufreq::governor::sysfs` 使用 CPUFreq 核心的属性集合、写入互斥锁和 kobject 释放回调来管理调频器参数。可卸载的调用方必须让类型及回调代码保留到 kobject 释放完成，包括延迟释放。</sub>

`irq_work::IrqWork` and `kthread::worker` borrow pinned work embedded in an
owner. Initialize through FFI before publication. Queue from IRQ context only
with the documented asynchronous lifetime and single-worker guarantees.
Synchronization, cancellation and worker teardown run in process context after
the owner stops publication. The worker thread supports FIFO priority setup and
binding before wakeup.<br>
<sub>`irq_work::IrqWork` 和 `kthread::worker` 借用嵌入所有者且地址固定的工作对象。发布前通过 FFI 初始化。IRQ 上下文的排队操作须遵守异步生命周期和单 worker 约束。所有者停止发布后，在进程上下文中完成同步、取消和 worker 销毁。工作线程支持在唤醒前设置 FIFO 优先级和绑定 CPU。</sub>

### C-owned locks and delayed work · C 拥有的锁与延迟工作

`c_owned` covers a lock or a `struct delayed_work` that lives inside a C structure,
typically one that a feature's `ffi/` code reaches through a raw pointer. Each type is a
`#[repr(transparent)]` view over `Opaque<C type>` and comes only from
`unsafe fn from_raw<'a>(ptr) -> &'a Self`: the caller guarantees that the object is initialized
(or about to be, for `init`) and stays alive for `'a`. The guards are !Send and unlock on drop;
drop nested guards in reverse order. Every operation calls the C primitive directly, never
through a function pointer:<br>
<sub>`c_owned` 用于嵌在 C 结构体里的锁或 `struct delayed_work`，通常是特性的 `ffi/` 代码经裸指针拿到的。每个类型都是 `Opaque<C 类型>` 上的 `#[repr(transparent)]` 视图，只能由 `unsafe fn from_raw<'a>(ptr) -> &'a Self` 取得：调用方保证对象已初始化（`init` 则是即将初始化）并在 `'a` 内一直有效。守卫 !Send，drop 时解锁；嵌套的守卫按相反顺序丢弃。每个操作都直接调 C 原语，不经函数指针：</sub>

| Rust | C |
|---|---|
| `SpinLock::init(name, key)`, `lock()`, `lock_irqsave()`<br><sub>`SpinLock::init(name, key)`、`lock()`、`lock_irqsave()`</sub> | `spin_lock_init`, `spin_lock`/`spin_unlock`, `spin_lock_irqsave`/`spin_unlock_irqrestore` (the `StaticSpin` helpers)<br><sub>`spin_lock_init`、`spin_lock`/`spin_unlock`、`spin_lock_irqsave`/`spin_unlock_irqrestore`（`StaticSpin` 的 helpers）</sub> |
| `RawSpinLock::init(name, key)`, `lock()`, `try_lock()`, `lock_irq()`, `lock_irqsave()`<br><sub>`RawSpinLock::init(name, key)`、`lock()`、`try_lock()`、`lock_irq()`、`lock_irqsave()`</sub> | `raw_spin_lock_init`, `raw_spin_lock`/`raw_spin_unlock`, `raw_spin_trylock`, `raw_spin_lock_irq`/`raw_spin_unlock_irq`, `raw_spin_lock_irqsave`/`raw_spin_unlock_irqrestore`<br><sub>`raw_spin_lock_init`、`raw_spin_lock`/`raw_spin_unlock`、`raw_spin_trylock`、`raw_spin_lock_irq`/`raw_spin_unlock_irq`、`raw_spin_lock_irqsave`/`raw_spin_unlock_irqrestore`</sub> |
| `RwLock::init(name, key)`, `read()`, `read_irqsave()`, `write_irqsave()`<br><sub>`RwLock::init(name, key)`、`read()`、`read_irqsave()`、`write_irqsave()`</sub> | `rwlock_init`, `read_lock`/`read_unlock`, `read_lock_irqsave`/`read_unlock_irqrestore`, `write_lock_irqsave`/`write_unlock_irqrestore`<br><sub>`rwlock_init`、`read_lock`/`read_unlock`、`read_lock_irqsave`/`read_unlock_irqrestore`、`write_lock_irqsave`/`write_unlock_irqrestore`</sub> |
| `Mutex::init(name, key)`, `destroy()`<br><sub>`Mutex::init(name, key)`、`destroy()`</sub> | `mutex_init`, `mutex_destroy`<br><sub>`mutex_init`、`mutex_destroy`</sub> |
| `DelayedWork::init(func, name, work_key, timer_key)`, `schedule(delay)`<br><sub>`DelayedWork::init(func)`、`schedule(delay)`</sub> | `INIT_DELAYED_WORK`, `schedule_delayed_work`<br><sub>`INIT_DELAYED_WORK`、`schedule_delayed_work`</sub> |

`init` takes the lock class name and key that the C macro would create: pass
`c"..."` and `static_lock_class!()` (`DelayedWork` takes one key for the work and one
for its timer, as `INIT_DELAYED_WORK` makes two), which gives a `&'static LockClassKey` on 6.12 and a
pinned one on 6.18 (both implement `c_owned::ClassKey`). Where the configuration makes the C
macro call the kernel's out-of-line `_raw_*` function (SMP, no `CONFIG_INLINE_*` option for
the operation and, for the reader-writer lock, no `PREEMPT_RT`; `CONFIG_UNINLINE_SPIN_UNLOCK`
for `raw_spin_unlock`), the raw spinlock and reader-writer guards call that function directly;
otherwise they call the helper. The raw spinlock guards implement `cpu::Pinned`.<br>
<sub>`init` 接收 C 宏本会生成的锁类名和键：传 `c"..."` 和 `static_lock_class!()`，后者在 6.12 上给 `&'static LockClassKey`，在 6.18 上给固定的键（两者都实现 `c_owned::ClassKey`）。配置让 C 宏调用内核的非内联 `_raw_*` 函数时（SMP、该操作没有 `CONFIG_INLINE_*` 选项，读写锁还要求没有 `PREEMPT_RT`）；`raw_spin_unlock` 看 `CONFIG_UNINLINE_SPIN_UNLOCK`），raw spinlock 和读写锁的守卫直接调这个函数，否则调 helper。raw spinlock 的守卫实现 `cpu::Pinned`。</sub>

`sync::BitLockClass::new(c"name", bit)` declares a spin lock kept in bit `bit` of a word (C
`bit_spin_lock()`), and the one lockdep class of every word it locks, as C locks that share a
`lock_class_key`. `init()` registers the class (`lockdep_init_map_wait(..., LD_WAIT_SPIN)`)
before the first lock; `lock(&word)` is `lock_map_acquire()` then `bit_spin_lock()` on an
`AtomicUsize`, and the guard's drop `lock_map_release()` then `bit_spin_unlock()`. Lockdep checks
the lock order and that nothing sleeps under it. The holder may store the whole word with the lock
bit set; other tasks may change the word only with atomic read-modify-writes.
`unsafe BitLockGuard::assume(class, &word)` stands for a lock taken without a guard, as by C
lock and unlock functions.<br>
<sub>`sync::BitLockClass::new(c"name", bit)` 声明放在字的第 `bit` 位里的自旋锁（C `bit_spin_lock()`），以及它锁的所有字共用的一个 lockdep 类，和共用一个 `lock_class_key` 的 C 锁一样。第一次加锁前先 `init()` 注册这个类（`lockdep_init_map_wait(..., LD_WAIT_SPIN)`）；`lock(&word)` 对 `AtomicUsize` 先 `lock_map_acquire()` 再 `bit_spin_lock()`，守卫丢弃时先 `lock_map_release()` 再 `bit_spin_unlock()`。lockdep 检查加锁顺序，也检查锁内不睡眠。持锁方可以带着锁位整字写入；其他任务只能用原子读改写改这个字。`unsafe BitLockGuard::assume(class, &word)` 代表不经守卫拿到的锁，比如 C 自己的加锁、解锁函数拿的。</sub>

On arm64 kernels with `CONFIG_PREEMPTION` and with lock and preempt debugging and sanitizers
off (`CONFIG_DEBUG_LOCK_ALLOC`, `CONFIG_DEBUG_PREEMPT`, `CONFIG_TRACE_PREEMPT_TOGGLE`,
`CONFIG_DEBUG_SPINLOCK`, `CONFIG_PREEMPT_DYNAMIC`, `CONFIG_KASAN_GENERIC`,
`CONFIG_KASAN_SW_TAGS`, `CONFIG_KCSAN`), `lock` and the guard's drop are inline: the preempt
count changes in the task's `thread_info`, and the bit is set by one `ldseta` and cleared by one
`stclrl` (the no-result form of the `ldclrl` in C), behind a branch that boot code patches to a
NOP when every CPU has LSE, as in C. Other configurations call the helpers.<br>
<sub>在开了 `CONFIG_PREEMPTION`、不开锁调试、抢占调试和 sanitizer 的 arm64 内核上（`CONFIG_DEBUG_LOCK_ALLOC`、`CONFIG_DEBUG_PREEMPT`、`CONFIG_TRACE_PREEMPT_TOGGLE`、`CONFIG_DEBUG_SPINLOCK`、`CONFIG_PREEMPT_DYNAMIC`、`CONFIG_KASAN_GENERIC`、`CONFIG_KASAN_SW_TAGS`、`CONFIG_KCSAN` 都关），`lock` 和守卫的丢弃是内联的：直接改任务 `thread_info` 里的抢占计数，置位用一条 `ldseta`，清位用一条 `stclrl`（C 里 `ldclrl` 不取旧值的写法），前面有一条分支，所有 CPU 都有 LSE 时启动代码把它补丁成 NOP，和 C 一样。其他配置调 helper。</sub>

`sync::atomic::AtomicAdd` gives `AtomicI32`, `AtomicI64` and `AtomicIsize` an `add(val)` with no
ordering and no result (C `atomic_add()`, `atomic64_add()`, `atomic_long_add()`). On arm64 it is
one `stadd` when the CPUs have LSE; Rust's `fetch_add` builds a load/store-exclusive loop for the
kernel target. KASAN builds (generic, software tags) use `fetch_add`, which KASAN checks.<br>
<sub>`sync::atomic::AtomicAdd` 给 `AtomicI32`、`AtomicI64`、`AtomicIsize` 加一个 `add(val)`：不排序、不返回结果（C `atomic_add()`、`atomic64_add()`、`atomic_long_add()`）。arm64 上 CPU 有 LSE 时是一条 `stadd`；Rust 的 `fetch_add` 在内核目标上编成独占加载/存储循环。KASAN 档（generic、软件标签）用 `fetch_add`，KASAN 查得到。</sub>

`workqueue::StaticDelayedWork::new(data)` is a `struct delayed_work` in a static, with no
allocation: `.deferrable()` gives it a deferrable timer (`INIT_DEFERRABLE_WORK`),
`.power_efficient()` queues it on `system_power_efficient_wq` instead of `system_wq`. `init()`
before the first `schedule(delay)` (`queue_delayed_work()`); `cancel()` and `cancel_sync()` are
`cancel_delayed_work()` and `cancel_delayed_work_sync()`. The callback is
`DelayedWorkFn::run`, which may queue the work again through its `WorkContext`.<br>
<sub>`workqueue::StaticDelayedWork::new(data)` 是放在 static 里的 `struct delayed_work`，不分配内存：`.deferrable()` 用可延迟定时器（`INIT_DEFERRABLE_WORK`），`.power_efficient()` 改排到 `system_power_efficient_wq`（默认 `system_wq`）。第一次 `schedule(delay)`（`queue_delayed_work()`）前先 `init()`；`cancel()`、`cancel_sync()` 即 `cancel_delayed_work()`、`cancel_delayed_work_sync()`。回调是 `DelayedWorkFn::run`，可以通过它的 `WorkContext` 再排一次。</sub>

`mm::File::from_raw(ptr).count()` is `file_count()` and `mm::kmemleak_not_leak(ptr)` is
`kmemleak_not_leak()`. `cgroup::task_css(task, subsys, &rcu)` is `task_css()` under the RCU read
lock and `Css::as_ptr()` gives the raw css. `cpumask::intersects(a, b)` is
`cpumask_intersects()`, and `cpumask::copy_raw(dst, src)` is `cpumask_copy()` through raw
pointers, for a C mask that other CPUs may read meanwhile. `block::Request::mergeable()` is the block layer's `rq_mergeable()`;
on 6.18, `block::is_sync_read(opf)` is `blk_mq_is_sync_read()` and
`Queue::set_min_shallow_depth(depth)` is `blk_mq_set_min_shallow_depth()`.<br>
<sub>`mm::File::from_raw(ptr).count()` 即 `file_count()`，`mm::kmemleak_not_leak(ptr)` 即 `kmemleak_not_leak()`。`cgroup::task_css(task, subsys, &rcu)` 即 RCU 读锁下的 `task_css()`，`Css::as_ptr()` 给出裸 css。`cpumask::intersects(a, b)` 即 `cpumask_intersects()`。`block::Request::mergeable()` 即块层的 `rq_mergeable()`；6.18 上 `block::is_sync_read(opf)` 即 `blk_mq_is_sync_read()`，`Queue::set_min_shallow_depth(depth)` 即 `blk_mq_set_min_shallow_depth()`。</sub>

### Per-CPU variables, raw spinlocks and static keys · 每 CPU 变量、raw spinlock 与静态键

`cpu::Pinned` is the proof that the task cannot leave its CPU because preemption is disabled.
It is sealed: `sync::PreemptGuard`, `sync::IrqPreemptGuard`, the `sync::RawSpin` guards and the
`c_owned::RawSpinLock` guards implement it, and none of them is `Send` or `Sync`.
`sync::IrqSaveGuard` does not: lunar never takes disabled interrupts as proof that preemption is
disabled. Interfaces that need "this CPU" take `&impl Pinned`, and `cpu::this(&pin)` is
`smp_processor_id()`, valid while the pin lives.<br>
<sub>`cpu::Pinned` 证明任务离不开当前 CPU，因为抢占已关。它是 sealed trait：实现它的是 `sync::PreemptGuard`、`sync::IrqPreemptGuard`、`sync::RawSpin` 的守卫和 `c_owned::RawSpinLock` 的守卫，它们都不是 `Send` 或 `Sync`。`sync::IrqSaveGuard` 不实现：lunar 从不把关中断当作关抢占的证明。需要"本 CPU"的接口收 `&impl Pinned`，`cpu::this(&pin)` 即 `smp_processor_id()`，在 pin 存活期间有效。</sub>

`lunar::per_cpu!` defines per-CPU variables in Rust, as C `DEFINE_PER_CPU()` does: each entry is
a `cpu::PerCpuVar<T>` handle of a template in `.data..percpu` (plain data without
`CONFIG_SMP`). `init` is a constant expression of a `cpu::Plain` type; left out, the copies start
zeroed, which needs `T: Zeroable`. `NAME.on(cpu)` with a `cpu::PossibleCpu` is
`per_cpu_ptr(&name, cpu)`, and `NAME.this(&pin)` is `this_cpu_ptr(&name)` with the borrow tied
to the pin. Both need `T: Sync`, because other CPUs reach the same copies; change the value
through atomics or a `sync::RawSpin`. The kernel copies the template byte by byte to every
possible CPU, and the module loader does not relocate it, so an address in a template may read
as null in the copies: a template holds only values that stay valid either way (the lockdep name
of a `RawSpin` may be lost, nothing else may point anywhere). `cpu::Plain` marks such types (integers, atomics, cells, arrays, `RawSpin`, `cpumask::Static`,
`cpu::StopWork`, `rcu::Ptr`), and `#[derive(lunar::cpu::Plain)]` adds a struct whose fields are
plain and that has no invariant of its own beyond its fields' (the derive checks the real fields
of the struct). Templates are aligned to at most 4096 bytes. There are copies only for possible CPUs (the
vmlinux template is freed after boot, which is why the handle keeps only its address). A per-CPU
static that C code names (`#[no_mangle]`, `DECLARE_PER_CPU()` in a header) stays a
`cpu::PerCpuValue` with `#[link_section]`; `cpu::PerCpu::from_raw` borrows a C allocation.<br>
<sub>`lunar::per_cpu!` 在 Rust 里定义每 CPU 变量，和 C 的 `DEFINE_PER_CPU()` 一样：每个条目是一个 `cpu::PerCpuVar<T>` 句柄，模板放在 `.data..percpu`（没有 `CONFIG_SMP` 时是普通数据）。`init` 是 `cpu::Plain` 类型的常量表达式；不写时各份副本从全零开始，这要求 `T: Zeroable`。`NAME.on(cpu)` 收 `cpu::PossibleCpu`，即 `per_cpu_ptr(&name, cpu)`；`NAME.this(&pin)` 即 `this_cpu_ptr(&name)`，借用期限绑在 pin 上。两者都要求 `T: Sync`，因为别的 CPU 也会访问同一份副本；修改值要经原子量或 `sync::RawSpin`。内核把模板逐字节复制给每个 possible CPU，模块加载器也不对它做重定位，所以模板里的地址在副本里可能读成 null：模板只能放两种情况下都有效的值（`RawSpin` 的 lockdep 名字可以丢，别的都不能指向任何地方）。`cpu::Plain` 标记这类类型（整数、原子量、cell、数组、`RawSpin`、`cpumask::Static`、`cpu::StopWork`、`rcu::Ptr`），字段都是 plain、自身没有字段以外约束的结构体用 `#[derive(lunar::cpu::Plain)]` 加上（派生宏检查结构体的真实字段）。模板对齐最多 4096 字节。只有 possible CPU 才有副本（vmlinux 的模板在启动后释放，所以句柄只记它的地址）。C 代码也引用的每 CPU 静态量（`#[no_mangle]`，头文件里有 `DECLARE_PER_CPU()`）仍用带 `#[link_section]` 的 `cpu::PerCpuValue`；`cpu::PerCpu::from_raw` 借用 C 分配的存储。</sub>

```rust,ignore
// C: static DEFINE_PER_CPU(atomic64_t, hits);
//    static DEFINE_PER_CPU(struct samples, samples); + raw_spin_lock_init() per CPU
#[derive(lunar::cpu::Plain)]
struct Samples {
    count: u64,
}

lunar::per_cpu! {
    HITS {
        type: AtomicU64,
        init: AtomicU64::new(0),
    },
    SAMPLES {
        type: RawSpin<Samples>,
        init: RawSpin::new(c"samples", Samples::new()),
    },
}

// C: preempt_disable(); atomic64_inc(this_cpu_ptr(&hits)); preempt_enable();
let pin = lunar::sync::PreemptGuard::new();
HITS.this(&pin).fetch_add(1, Ordering::Relaxed);
// C: raw_spin_lock(&per_cpu_ptr(&samples, cpu)->lock); ...; raw_spin_unlock(...);
SAMPLES.on(cpu).lock().count += 1;
```

`sync::RawSpin<T>` is a `raw_spinlock_t` and the data it protects, initialized at compile time
by `RawSpin::new(c"name", value)` exactly as `DEFINE_RAW_SPINLOCK(name)`
(`__RAW_SPIN_LOCK_UNLOCKED`): the arch lock zero; with `CONFIG_DEBUG_SPINLOCK` `magic`
`SPINLOCK_MAGIC`, `owner_cpu` -1 and `owner` `SPINLOCK_OWNER_INIT`; with
`CONFIG_DEBUG_LOCK_ALLOC` the lockdep name and `wait_type_inner` `LD_WAIT_SPIN`, with no key, so
lockdep keys the lock by its static address (one class for all copies of a per-CPU lock; a
module's per-CPU copies have no name, and lockdep names the class after the key). It needs no
init call and works as a plain `static` and inside `per_cpu!`; like the C macro, it is meant for
static storage: elsewhere lockdep reports a non-static key and turns itself off. `lock()`, `try_lock()`, `lock_irq()` and `lock_irqsave()` are
`raw_spin_lock()`, `raw_spin_trylock()`, `raw_spin_lock_irq()` and `raw_spin_lock_irqsave()`;
the guards dereference to `T`, unlock on drop with the matching call, are neither `Send` nor
`Sync` and implement `cpu::Pinned`. `RawSpin<T>` is `Sync` when `T` is `Send`. As in C, call
`lock_irq()` only with interrupts enabled, and never sleep under the lock.<br>
<sub>`sync::RawSpin<T>` 是一把 `raw_spinlock_t` 和它保护的数据，由 `RawSpin::new(c"name", value)` 在编译期初始化，和 `DEFINE_RAW_SPINLOCK(name)`（`__RAW_SPIN_LOCK_UNLOCKED`）完全一样：arch 锁为零；开 `CONFIG_DEBUG_SPINLOCK` 时 `magic` 为 `SPINLOCK_MAGIC`、`owner_cpu` 为 -1、`owner` 为 `SPINLOCK_OWNER_INIT`；开 `CONFIG_DEBUG_LOCK_ALLOC` 时设 lockdep 名字和 `wait_type_inner` 为 `LD_WAIT_SPIN`，不设 key，lockdep 按锁的静态地址区分（每 CPU 锁的所有副本共用一个类；模块里的每 CPU 副本没有名字，lockdep 用 key 给类命名）。它不需要 init 调用，可以直接做 `static`，也可以放进 `per_cpu!`；和 C 宏一样只用于静态存储：放在别处时 lockdep 会报 non-static key 并关掉自己。`lock()`、`try_lock()`、`lock_irq()`、`lock_irqsave()` 即 `raw_spin_lock()`、`raw_spin_trylock()`、`raw_spin_lock_irq()`、`raw_spin_lock_irqsave()`；守卫解引用到 `T`，drop 时用配对的调用解锁，既不是 `Send` 也不是 `Sync`，并实现 `cpu::Pinned`。`T` 是 `Send` 时 `RawSpin<T>` 是 `Sync`。和 C 一样，`lock_irq()` 只在开中断时调用，持锁时不能睡眠。</sub>

```rust,ignore
// C: static DEFINE_RAW_SPINLOCK(total_lock); static u64 total;
static TOTAL: RawSpin<u64> = RawSpin::new(c"total", 0);

// C: raw_spin_lock_irqsave(&total_lock, flags); total++;
//    raw_spin_unlock_irqrestore(&total_lock, flags);
*TOTAL.lock_irqsave() += 1;
```

`lunar::static_key!` defines static keys in Rust, as `DEFINE_STATIC_KEY_FALSE()` and
`DEFINE_STATIC_KEY_TRUE()` do: the storage is a `struct static_key` (layout checked against the
bindings at compile time) initialized as `STATIC_KEY_INIT_FALSE` or `STATIC_KEY_INIT_TRUE`;
`default` is `false` when left out. `KEY.likely()` and `KEY.unlikely()` are
`static_branch_likely(&key)` and `static_branch_unlikely(&key)`: on arm64 with
`CONFIG_JUMP_LABEL` each emits the `nop` or `b` and the `__jump_table` entry that
`include/linux/jump_label.h` emits for that key default and polarity, and without jump labels
they read the key. `KEY.enabled()` is `static_key_enabled()`, `KEY.enable()` and
`KEY.disable()` are `static_branch_enable()` and `static_branch_disable()`; these two may sleep
(they take the CPU hotplug and jump label locks), so call them in process context without
spinlocks or the hotplug lock held.<br>
<sub>`lunar::static_key!` 在 Rust 里定义静态键，和 `DEFINE_STATIC_KEY_FALSE()`、`DEFINE_STATIC_KEY_TRUE()` 一样：存储是一个 `struct static_key`（编译期对照 bindings 检查布局），按 `STATIC_KEY_INIT_FALSE` 或 `STATIC_KEY_INIT_TRUE` 初始化；`default` 不写时为 `false`。`KEY.likely()`、`KEY.unlikely()` 即 `static_branch_likely(&key)`、`static_branch_unlikely(&key)`：在开了 `CONFIG_JUMP_LABEL` 的 arm64 上，各自生成 `include/linux/jump_label.h` 对该键默认值和分支倾向生成的 `nop` 或 `b` 以及 `__jump_table` 条目；没有 jump label 时直接读键。`KEY.enabled()` 即 `static_key_enabled()`，`KEY.enable()`、`KEY.disable()` 即 `static_branch_enable()`、`static_branch_disable()`；后两者可能睡眠（要取 CPU 热插拔锁和 jump label 锁），只能在进程上下文、不持自旋锁和热插拔锁时调用。</sub>

```rust,ignore
// C: static DEFINE_STATIC_KEY_FALSE(fast);
lunar::static_key! {
    FAST {
        default: false,
    },
}

// C: if (static_branch_unlikely(&fast)) ...; static_branch_enable(&fast);
if FAST.unlikely() {
    fast_path();
}
FAST.enable();
```

### time::jiffies64

Both trees use the same shared C helper to call get_jiffies_64 from any context without an external lock. It returns a u64 tick count. The 6.18 time facade keeps all kernel exports and adds this function.<br>
<sub>两边用同一公共 C helper 调 get_jiffies_64，任意上下文无需外持锁。返回 u64 tick；6.18 的 time 门面保留 kernel 的所有导出，额外提供这个函数。</sub>

`time::jiffies_to_msecs(j)` is `jiffies_to_msecs()`, truncated to 32 bits as in C.<br>
<sub>`time::jiffies_to_msecs(j)` 即 `jiffies_to_msecs()`，和 C 一样截成 32 位。</sub>

`time::boot_ms()` is `CLOCK_BOOTTIME` (suspend included) in ms, truncated to 32 bits: the clock of the `since_ms` values of `core/state` and `core/ctx`. Call it anywhere but in NMI.<br>
<sub>`time::boot_ms()` 是 `CLOCK_BOOTTIME`（含休眠时间）的毫秒数，截成 32 位，即 `core/state`、`core/ctx` 的 `since_ms` 用的时钟。除 NMI 外都能调。</sub>

### Reboot notifiers, panic and the device tree · 重启通知、panic 与设备树

`notifier::RebootNotifier::new(observer)` is `register_reboot_notifier()` with priority 0; the
callback `RebootObserver::reboot(RebootEvent)` gets `Restart`, `Halt`, `PowerOff` or
`Other(code)` and the notifier returns `NOTIFY_DONE`. Drop unregisters and waits for running
callbacks. `log::panic(c"...")` calls C `panic("%s", ...)`, which runs the panic notifiers and
never returns, unlike a Rust `panic!`, which is a kernel BUG. `of::Node::all()` iterates over
every device tree node (`of_find_all_nodes`), each a counted `Node`; the iterator drops its
reference when it ends or is dropped. `Node::property_present` and `Node::is_compatible` are
`of_property_present` and `of_device_is_compatible`.<br>
<sub>`notifier::RebootNotifier::new(observer)` 即优先级 0 的 `register_reboot_notifier()`；回调 `RebootObserver::reboot(RebootEvent)` 收到 `Restart`、`Halt`、`PowerOff` 或 `Other(code)`，通知返回 `NOTIFY_DONE`。丢弃时注销并等待正在运行的回调。`log::panic(c"...")` 即 C 的 `panic("%s", ...)`：运行 panic 通知链，不返回；Rust 的 `panic!` 则是内核 BUG。`of::Node::all()` 遍历设备树的每个节点（`of_find_all_nodes`），每个都是带引用计数的 `Node`；迭代结束或被丢弃时放掉它持有的引用。`Node::property_present`、`Node::is_compatible` 即 `of_property_present`、`of_device_is_compatible`。</sub>

### CPU hotplug, the CPU stopper, RCU pointers and atomic notifier chains · CPU 热插拔、CPU stopper、RCU 指针与原子通知链

`lunar::cpuhp!` declares a dynamic CPU hotplug state (`CPUHP_AP_ONLINE_DYN`) with `name`,
`online` (`fn(u32) -> Result`) and `offline` (`fn(u32)`: the kernel treats a failed teardown as a
bug); `STATE.register()?` is
`cpuhp_setup_state()` and runs `online` on the CPUs already online, and dropping the
`cpuhp::Registration` is `cpuhp_remove_state()`. `nocalls: true` selects the `_nocalls`
variants. The callbacks run in the hotplug thread of their CPU with the hotplug lock held: they
may sleep but must not register or drop a state or call `cpu::stop_machine`.<br>
<sub>`lunar::cpuhp!` 声明一个动态 CPU 热插拔状态（`CPUHP_AP_ONLINE_DYN`），键为 `name`、`online`（`fn(u32) -> Result`）和 `offline`（`fn(u32)`：内核把拆除失败当 bug 处理）。`STATE.register()?` 即 `cpuhp_setup_state()`，会在已在线的 CPU 上运行 `online`；丢弃 `cpuhp::Registration` 即 `cpuhp_remove_state()`。`nocalls: true` 选用 `_nocalls` 版本。回调在各自 CPU 的热插拔线程里运行，持有热插拔锁：可以睡眠，但不能注册或丢弃状态，也不能调用 `cpu::stop_machine`。</sub>

```rust,ignore
// C: state = cpuhp_setup_state_nocalls(CPUHP_AP_ONLINE_DYN, "walt/tp:online",
//                                      tp_online, NULL);
lunar::cpuhp! {
    TP {
        name: c"walt/tp:online",
        online: tp_online,
        nocalls: true,
    },
}
let registration = TP.register()?;
```

`cpu::stop_machine(mask, &f)` is `stop_machine(f, data, mask)` and `cpu::stop_one(cpu, &f)` is
`stop_one_cpu()`; both sleep and return EBUSY when IRQs are off or the preemption count is
raised (an RCU read guard does not show there: do not call them under one), and `f` runs with
IRQs or preemption disabled, so it must not sleep. `cpu::stop_one_nowait(cpu, &WORK, f)` is
`stop_one_cpu_nowait()` over a `'static` `cpu::StopWork` (one per CPU, or a `static` for one
CPU): the first request binds the work to its CPU, and a request for another CPU returns EINVAL.
It returns EBUSY while the work is still pending, ENOENT when the CPU's stopper is disabled, and
must not be called with a runqueue lock or `pi_lock` held, because it wakes the stopper.
`WORK.flush()` waits until the stopper has returned from every function of the work queued
before it; call it
before the module unloads (and in an `init` that fails after queueing), because the work stops
being pending when its function starts.<br>
<sub>`cpu::stop_machine(mask, &f)` 即 `stop_machine(f, data, mask)`，`cpu::stop_one(cpu, &f)` 即 `stop_one_cpu()`；两者都会睡眠，关中断或抢占计数不为零时返回 EBUSY（RCU 读锁在这里看不出来：不要在读锁里调用）；`f` 在关中断或关抢占时运行，不能睡眠。`cpu::stop_one_nowait(cpu, &WORK, f)` 即对 `'static` 的 `cpu::StopWork`（每 CPU 一个，或只给一个 CPU 用的 `static`）调用 `stop_one_cpu_nowait()`：第一次请求把工作绑到它的 CPU，之后请求别的 CPU 返回 EINVAL；工作仍在排队时返回 EBUSY，该 CPU 的 stopper 已停用时返回 ENOENT；它会唤醒 stopper，所以调用时不能持有运行队列锁或 `pi_lock`。`WORK.flush()` 等 stopper 从这个工作在它之前排队的所有函数返回；模块卸载前（以及排队之后失败的 `init` 里）要调用它，因为函数一开始运行，工作就不算排队中了。</sub>

`sync::rcu::Ptr<T>` is a `T __rcu *`: `publish(&'static T)` is `rcu_assign_pointer()` (a
store-release), `clear()` is `RCU_INIT_POINTER(p, NULL)`, `read(&guard)` and
`read_sched(&pin)` (any `cpu::Pinned` guard) are `rcu_dereference()` and `rcu_dereference_sched()` and borrow the
value for as long as the guard lives. The load is an acquire load: Rust has no consume ordering,
and on arm64 it is the `LDAR` that `READ_ONCE` becomes under `CONFIG_LTO`. `rcu::synchronize()`
and `rcu::barrier()` are `synchronize_rcu()` and `rcu_barrier()` and sleep.<br>
<sub>`sync::rcu::Ptr<T>` 即 `T __rcu *`：`publish(&'static T)` 即 `rcu_assign_pointer()`（store-release），`clear()` 即 `RCU_INIT_POINTER(p, NULL)`，`read(&guard)`、`read_sched(&pin)`（任一 `cpu::Pinned` 守卫）即 `rcu_dereference()`、`rcu_dereference_sched()`，借用期限跟守卫一样长。读用 acquire load：Rust 没有 consume 序，而在 arm64 上它就是 `CONFIG_LTO` 下 `READ_ONCE` 编出的 `LDAR`。`rcu::synchronize()`、`rcu::barrier()` 即 `synchronize_rcu()`、`rcu_barrier()`，会睡眠。</sub>

`lunar::atomic_notifier_head!(chain: Data)` makes the object glue define
`ATOMIC_NOTIFIER_HEAD(chain)` and declares the handle `chain` (`notifier::AtomicHead<Data>`),
where `Data` is the type of the data of every call, from Rust and from the feature's C code:
`chain.call(val, &mut data)` is `atomic_notifier_call_chain()` and returns the error that
stopped the chain, `chain.is_empty()` is `atomic_notifier_call_chain_is_empty()`, and
`chain.register(observer)` returns an `AtomicNotifier` that unregisters on drop (it sleeps in
`synchronize_rcu()`, so drop it in process context). `AtomicObserver<Data>::notify` receives
`&mut Data`, runs under RCU in the caller's context and must not sleep; an `Err` stops the
chain. `register_raw`/`unregister_raw` are `unsafe`, for an `ffi/` export that registers
notifier blocks that C owns, whose callbacks must read the data as `Data`.<br>
<sub>`lunar::atomic_notifier_head!(chain: Data)` 让对象胶水定义 `ATOMIC_NOTIFIER_HEAD(chain)`，并声明句柄 `chain`（`notifier::AtomicHead<Data>`），`Data` 是每次调用（Rust 和特性 C 代码都算）传的数据类型：`chain.call(val, &mut data)` 即 `atomic_notifier_call_chain()`，返回让链停下的错误；`chain.is_empty()` 即 `atomic_notifier_call_chain_is_empty()`；`chain.register(observer)` 返回一个 `AtomicNotifier`，丢弃时注销（会在 `synchronize_rcu()` 里睡眠，须在进程上下文丢弃）。`AtomicObserver<Data>::notify` 收 `&mut Data`，在调用方的上下文中、RCU 保护下运行，不能睡眠；返回 `Err` 会停下整条链。`register_raw`/`unregister_raw` 是 `unsafe` 的，供 `ffi/` 里的导出注册 C 拥有的 notifier block，其回调必须按 `Data` 读数据。</sub>

```rust,ignore
// C: ATOMIC_NOTIFIER_HEAD(demo_chain);
//    atomic_notifier_call_chain(&demo_chain, 0, &data); /* struct demo_data data */
lunar::atomic_notifier_head!(demo_chain: c::demo_data);

demo_chain.call(0, &mut data)?;
```

### Resident debugfs and per-CPU snapshots · 常驻 debugfs 与每 CPU 快照

`debugfs::ResidentDir` creates permanent entries under the root or a borrowed parent. Its
read callbacks use NULL fops owners and `simple_open`. `ReadAt::copy_from` delegates offset,
short-copy and fault handling to `simple_read_from_buffer`. `create_u32` uses the kernel's
native scalar node. The FFI caller keeps the callbacks and the scalar storage live until
shutdown. Use `debugfs::Dir` for unloadable code so open files pin the module.<br>
<sub>`debugfs::ResidentDir` 在根目录或借用的父目录下创建常驻条目。读回调的 fops owner 为 NULL，并使用 `simple_open`。`ReadAt::copy_from` 把偏移、短拷贝和故障处理交给 `simple_read_from_buffer`。`create_u32` 使用内核原生的标量节点。FFI 调用方保证回调和标量存储在关闭前始终有效。可卸载代码用 `debugfs::Dir`，让打开的文件持有模块引用。</sub>

`cpu::PerCpu::from_raw` borrows a live C `__percpu` allocation. `read` returns a scalar
`READ_ONCE` snapshot for a possible CPU, including an offline CPU. It returns `None` for
an absent CPU. The view does not pin CPUs or lend references to slots.<br>
<sub>`cpu::PerCpu::from_raw` 借用一块有效的 C `__percpu` 存储。`read` 为 possible CPU 返回标量的 `READ_ONCE` 快照，离线 CPU 也可以读。CPU 不存在时返回 `None`。视图不固定 CPU，也不借出槽位引用。</sub>

`cpu::PerCpuBox<T>` owns a per-CPU allocation, C `alloc_percpu_gfp(T, GFP_KERNEL)` followed
by an initialising `per_cpu_ptr()` loop over the possible CPUs, freed with `free_percpu()` on
drop. `on(cpu)` borrows a possible CPU's slot (`per_cpu_ptr()`), `iter()` walks every possible
CPU's slot, and `this(&pin)` borrows the current CPU's slot (`this_cpu_ptr()`) while a
`cpu::Pinned` guard holds preemption disabled. Slots are shared references, so `T` uses atomics or other
interior mutability. The allocation carries no allocation-profiling tag of the caller.<br>
<sub>`cpu::PerCpuBox<T>` 拥有一块每 CPU 存储：即 C 的 `alloc_percpu_gfp(T, GFP_KERNEL)`，再用 `per_cpu_ptr()` 循环初始化每个 possible CPU 的槽位，丢弃时 `free_percpu()`。`on(cpu)` 借出某个 possible CPU 的槽位（`per_cpu_ptr()`），`iter()` 遍历所有 possible CPU 的槽位，`this(&pin)` 在 `cpu::Pinned` 守卫关抢占期间借出当前 CPU 的槽位（`this_cpu_ptr()`）。槽位是共享引用，所以 `T` 使用原子量或其他内部可变性。这块存储不带调用方的分配统计标签。</sub>

`raw_cpu()` borrows the slot of the CPU the task runs on at the call (`raw_cpu_ptr()`) in any
context, without turning interrupts off. The task may move to another CPU while it holds the
borrow, so it suits counters that only their sum over all CPUs is read from, updated with atomic
operations.<br>
<sub>`raw_cpu()` 在任意上下文借出调用时任务所在 CPU 的槽位（`raw_cpu_ptr()`），不关中断。持有借用期间任务可能换到别的 CPU，所以只适合用原子操作更新、只读所有 CPU 之和的计数。</sub>

## 6.18 facade · 6.18 门面

On `android17-6.18`, `lunar` is a facade (`src/v6_18.rs`): `sync::{aref, rcu, Completion}` and the other lock types, `transmute`, `Module` and `ThisModule` are re-exported from `kernel`. `prelude` is lunar's own list, and root macros such as `of_device_table!` and `impl_has_hr_timer!` come from lunar's proc macros. `lunar::module!` is lunar's own shared front end: it adds the final restricted-hook registration stage and delegates the normalized declaration to the kernel proc macro. The driver model (`device`, `device_id`, `devres`, `driver`, `io`, `irq`, `of`, `platform`, `revocable`, the `dev_*!` macros and `module_platform_driver!`) is the r75 port that 6.12 builds, with lunar's items: core C string parameters (`device::fwnode`, `of::device_id`, `driver::Registration::new`) and the allocating entry points `driver::Registration::register`, `irq::register` and `io::iomap`, so features never call `KBox::pin_init(.., GFP_KERNEL)` themselves. What still differs goes through `src/compat/` and `lunar::branch!`; on 6.18 `module_driver!` builds r75's `InPlaceModule` and `module_device_table!` emits r75's symbol form. The common helpers and `vendor_hook`, `time`, `cpumask`, `clk`, `regulator`, `debugfs`, `firmware`, `i2c`, `pwm` and `kthread` share their sources with 6.12. On 6.18, sysfs module_attribute show/store take a const attribute; `src/compat/v6_18.rs` wraps that difference, while sysfs_ops stays the same on both trees. `patches/android17-6.18/0001-rust-build-the-lunar-crate.patch` builds `rust/lunar.o` and runs incremental bindgen with the `bindgen/v6_18/` inputs. The generated `Kbuild` from `build.toml` builds `csrc/v6_18.o` and `csrc/common.o`.<br>
<sub>在 `android17-6.18` 上，`lunar` 是门面（`src/v6_18.rs`），从 `kernel` 重新导出 `sync::{aref, rcu, Completion}` 等锁类型、`transmute`、`Module` 和 `ThisModule`。`prelude` 是 lunar 自己的清单，`of_device_table!` 和 `impl_has_hr_timer!` 等根级宏来自 lunar 的过程宏。`lunar::module!` 是 lunar 自己的共用前端，在最后加入受限钩子注册阶段，再把规范化后的声明交给 kernel 的过程宏。驱动模型（`device`、`device_id`、`devres`、`driver`、`io`、`irq`、`of`、`platform`、`revocable`、`dev_*!` 宏和 `module_platform_driver!`）就是 6.12 编的那份 r75 移植，带 lunar 自己的条目：收 core C 字符串的接口（`device::fwnode`、`of::device_id`、`driver::Registration::new`），以及负责分配的入口 `driver::Registration::register`、`irq::register` 和 `io::iomap`，特性因此不必自己调用 `KBox::pin_init(.., GFP_KERNEL)`。仍有差异的地方经 `src/compat/` 和 `lunar::branch!` 处理；6.18 上 `module_driver!` 生成 r75 的 `InPlaceModule`，`module_device_table!` 出 r75 形式的符号。公共辅助函数以及 `vendor_hook`、`time`、`cpumask`、`clk`、`regulator`、`debugfs`、`firmware`、`i2c`、`pwm` 和 `kthread` 与 6.12 共用源码。6.18 的 sysfs module_attribute 的 show 和 store 接收 const 属性，`src/compat/v6_18.rs` 封装这个差异，两棵树的 sysfs_ops 相同。`patches/android17-6.18/0001-rust-build-the-lunar-crate.patch` 构建 `rust/lunar.o`，用 `bindgen/v6_18/` 下的输入运行增量 bindgen。由 `build.toml` 生成的 `Kbuild` 构建 `csrc/v6_18.o` 和 `csrc/common.o`。</sub>

The 6.18 `kernel` crate has the following upstream defects in r75. lunar builds its own `irq`, `time` and `devres` on 6.18 (the same ports as on 6.12, with the fixes), so they affect only code that uses these `kernel::` modules directly.<br>
<sub>6.18 `kernel` crate 的上游缺陷（r75）。lunar 在 6.18 上编自己的 `irq`、`time` 和 `devres`（和 6.12 同一份移植，带修复），所以只影响直接用这几个 `kernel::` 模块的代码：</sub>

- IRQ callbacks have the wrong kCFI type (see the table above). Any Rust IRQ handler triggers a CFI panic as soon as it runs (verified in QEMU, expected `0xd2f00be1`). `patches/android17-6.18/0002-rust-irq-kcfi-encode-irqreturn.patch` applies the 6.12 fix to the three callbacks in `rust/kernel/irq/request.rs`. The changes are limited to generic code instantiated in modules, leaving `kernel.o` exports and CRCs unchanged.<br>
  <sub>IRQ 回调 kCFI 类型错（见上表）：任何 Rust IRQ 处理器一触发就 CFI panic（QEMU 实测，期望 `0xd2f00be1`）。`patches/android17-6.18/0002-rust-irq-kcfi-encode-irqreturn.patch` 按 6.12 的办法修 `rust/kernel/irq/request.rs` 的三个回调；改动只在模块里实例化的泛型代码里，`kernel.o` 的导出和 CRC 不变。</sub>
- hrtimer callbacks have the wrong kCFI type (as with IRQ). In r75, `run` returns a bindgen integer. C hashes `enum hrtimer_restart`, so the timer triggers a CFI panic as soon as it fires (verified in QEMU). `patches/android17-6.18/0003-rust-hrtimer-kcfi-encode-restart.patch` makes `RawHrTimerCallback::run` return `RawHrTimerRestart` with `#[cfi_encoding]` and converts the function pointer only where it passes it to C. `kernel.o` remains byte-for-byte identical.<br>
  <sub>hrtimer 回调 kCFI 类型错（同 IRQ）：r75 的 `run` 返回 bindgen 的整数，C 按 `enum hrtimer_restart` 算哈希，定时器一触发就 CFI panic（QEMU 实测）。`patches/android17-6.18/0003-rust-hrtimer-kcfi-encode-restart.patch` 让 `RawHrTimerCallback::run` 返回带 `#[cfi_encoding]` 的 `RawHrTimerRestart` 并只在交给 C 的一处转换函数指针；`kernel.o` 逐字节不变。</sub>
- Nested devres deadlocks (see the table above). `kernel::devres` is not patched. `lunar::devres` uses its own devres node, whose data pointer can be disarmed, on both branches.<br>
  <sub>嵌套 devres 卡死（见上表）：`kernel::devres` 没打补丁；`lunar::devres` 两边都用自己的、数据指针可撤销的 devres 节点。</sub>
- `kernel::irq::Registration::try_synchronize()` sleeps while holding the RCU read lock. It is not patched. `lunar::irq` has no such function on either branch; use `synchronize(dev)`.<br>
  <sub>`kernel::irq::Registration::try_synchronize()` 持 RCU 读锁睡眠：没打补丁；`lunar::irq` 两边都没有这个函数，用 `synchronize(dev)`。</sub>

Only the aggregate bindgen input and csrc/common.c include the shared csrc/common.h. The legacy csrc/v6_12.h skips it during C compilation, preserving the existing helpers' type visibility and export CRCs. The sample module's own READ_ONCE export is named lunar_shim_read_int. The lunar_rust_helper_ prefix is reserved for vmlinux helpers.<br>
<sub>公共 csrc/common.h 只由 bindgen 聚合输入与 csrc/common.c 引入；legacy csrc/v6_12.h 在 C 编译时不引入它，保留既有 helper 的类型可见性和导出 CRC。样例模块自己的 READ_ONCE 导出名为 lunar_shim_read_int，lunar_rust_helper_ 前缀留给 vmlinux helpers。</sub>

## Subsystem ownership · 子系统所有权

`PolicyRef::into_request(Limit, value)` transfers its cpufreq reference into a heap-stable
frequency-QoS request. `update(&mut self, value)` serializes updates; consuming `remove`
or Drop removes the request before putting the policy. Field/table queries copy under
the policy semaphore and never expose a driver-owned frequency-table pointer.<br>
<sub>`PolicyRef::into_request(Limit, value)` 把持有的 cpufreq 引用转交给地址固定在堆上的频率 QoS 请求。`update(&mut self, value)` 串行更新。消费自身的 `remove` 或 Drop 会先移除请求，再释放策略引用。查询字段和频率表时，在策略信号量保护下拷贝数据，不暴露驱动持有的频率表指针。</sub>

`PolicyRef::cur_freq()` is `cpufreq_quick_get()`: the driver's reading for a setpolicy driver,
otherwise the policy's last known frequency, 0 when unknown. Unlike the other queries it takes
no policy semaphore. `freq_table()` yields nothing while the policy is inactive.<br>
<sub>`PolicyRef::cur_freq()` 即 `cpufreq_quick_get()`：setpolicy 驱动返回驱动读数，否则返回策略最后已知的频率，未知为 0。它和其他查询不同，不拿策略信号量。策略不活跃时 `freq_table()` 什么都不给。</sub>

`PolicyNotifier::new(observer)` registers a `PolicyObserver` on the CPUFreq policy notifier
chain; Drop unregisters it. `create` runs after CPUFreq creates a policy, with the policy's
semaphore held for writing and the CPU hotplug lock held, so it must only queue work. `remove`
runs while CPUFreq frees a policy, after `PolicyRef::get` stops finding it and before CPUFreq
waits for the last policy reference, so the observer drops its `PolicyRef`s and requests of
that policy there. Only a policy that reached `create` gets `remove`: one whose bring-up fails
earlier is freed without it, so keep no reference to an inactive policy. CPUFreq calls the
chain with a policy semaphore held, so do not query a policy (other than `cur_freq()`) under a
lock that `remove` takes. Both may sleep. The borrowed `Policy` gives the CPU and
`same_as(&PolicyRef)`, a pointer compare.<br>
<sub>`PolicyNotifier::new(observer)` 把 `PolicyObserver` 注册到 CPUFreq 策略通知链，Drop 时注销。`create` 在 CPUFreq 建好策略后调用，此时持有策略信号量写锁和 CPU 热插拔锁，只能排队工作项。`remove` 在 CPUFreq 释放策略时调用，此时 `PolicyRef::get` 已找不到该策略，CPUFreq 随后等待最后一个策略引用，所以观察者要在这里放掉该策略的 `PolicyRef` 和请求。只有走到过 `create` 的策略才会收到 `remove`：更早就启动失败的策略被释放时没有这次调用，所以不要留着不活跃策略的引用。CPUFreq 调用通知链时持有某个策略的信号量，所以不要在 `remove` 会拿的锁下查询策略（`cur_freq()` 除外）。两者都可以睡眠。借用的 `Policy` 提供 CPU 和 `same_as(&PolicyRef)`（指针比较）。</sub>

`lunar_core::stats::Dir::kobj()` returns a counted reference to the directory's kobject, so a feature
can add its own sysfs files next to its `stats` file.<br>
<sub>`lunar_core::stats::Dir::kobj()` 返回目录 kobject 的计数引用，特性可以在 `stats` 文件旁边加自己的 sysfs 文件。</sub>

`DeviceGroup<G>` installs `sysfs!` descriptions on a referenced device kobject.
Like `Group<G>`, it owns one callback table per registration and accepts static Sync data.
Drop calls `sysfs_remove_group` and drains readers before releasing tables/references.
Remove groups before destroying their module state, without holding a callback data lock.
The macro generates static trait dispatch to each typed show/store function, with no
extra Rust function-pointer call between the C entry point and the user callback.
Both groups provide `notify(name)`. Device groups preserve existing permission bits even
when a legacy attribute has no store method. `elevator_attrs!` supplies typed callbacks
while the block core owns file creation/removal and holds `sysfs_lock` through each call.
Its `Elevator` token only borrows private scheduler data for that callback.<br>
<sub>`DeviceGroup<G>` 把 `sysfs!` 声明的属性装到持有引用的设备 kobject 上。和 `Group<G>` 一样，每次注册各自持有一张回调表，并接受静态 Sync 数据。Drop 调用 `sysfs_remove_group` 排空读回调，再释放表和引用。销毁模块状态前先移除组，移除时不要持有回调数据锁。宏为每个带类型的 show 和 store 函数生成静态 trait 分派，C 入口到用户回调之间没有额外的 Rust 函数指针调用。两种组都提供 `notify(name)`。即使旧属性没有 store 方法，设备组也保留原有权限位。`elevator_attrs!` 提供带类型的回调，块层核心负责创建和移除文件，并在每次调用期间持有 `sysfs_lock`。`Elevator` 令牌只在该次回调期间借用调度器私有数据。</sub>

`symbol_get!(ProviderType)` resolves a typed entry and retains the provider's module
reference until Drop. Declare the exact linker name and unsafe C function type in an
`unsafe impl symbol::Provider` in the consumer's `ffi/`. Keep argument lifetime checks
and calls in the same FFI boundary, and register each call site with `indirect_call!`
against its C type witness.
`SymbolSlot` publishes once, and close permanently blocks publication, unpublishes and
waits an RCU grace period before putting the symbol. Close requires process context.
`RawSymbol` retains an untyped address for consumer-owned FFI. Only unsafe consumer code
may assign a prototype and call it, with its own `indirect_call!` records and lifetime
contract.<br>
<sub>`symbol_get!(ProviderType)` 解析带类型的条目，并持有提供方的模块引用直到 Drop。在使用方的 `ffi/` 中，通过 `unsafe impl symbol::Provider` 声明准确的链接符号名和 unsafe C 函数类型。参数生命周期检查和调用也放在同一 FFI 边界内，并用 `indirect_call!` 将每个调用点与相应的 C 类型见证配对。`SymbolSlot` 只发布一次，关闭时永久禁止发布、撤销发布，并等过一个 RCU 宽限期再释放符号引用。关闭必须在进程上下文执行。`RawSymbol` 为使用方 FFI 保留无类型地址。给地址指定函数原型并调用它需要 unsafe 代码、相应的 `indirect_call!` 记录和生命周期保证。</sub>

`DelayedWork<T>` owns pinned work, callback data and an optional private queue. Its
callback-local `WorkContext` can rearm without allocation; Drop cancels synchronously
before data and queue destruction. Stop external publication first, and do not drop from
its callback or under a lock it needs. `ModuleNotifier<T>` and `SupplyNotifier<T>` retain
stable observer data until the respective unregister operation drains callbacks. Both
use their subsystem's blocking notifier chain. Registration
and destruction may sleep. `Queue::spawn` owns its closure and queue destruction drains it.<br>
<sub>`DelayedWork<T>` 拥有地址固定的工作项、回调数据和可选的私有队列。回调内的 `WorkContext` 可以在不分配内存的情况下重新安排工作，Drop 在销毁数据和队列前同步取消工作。先停止对外发布，不要在它自己的回调中或持有它需要的锁时丢弃它。`ModuleNotifier<T>` 和 `SupplyNotifier<T>` 保证观察者数据保持稳定，直到各自的注销操作排空回调。两者都使用各自子系统的阻塞通知链。注册和销毁都可能睡眠。`Queue::spawn` 持有传入的闭包，销毁队列时会排空该闭包的工作。</sub>

`of::Node` balances node references; `OwnedString` copies a property before releasing its
node. `power_supply::Supply` is borrowed only inside the notifier callback; ONLINE must be
sampled there. Provider unregister drains changed_work, so desc/driver data/code stay
live until that callback returns. A get_by_name device reference alone cannot provide
this guarantee. Workers receive copied property results, never a retained supply.
A `params!` entry with `symbol:` owns native scalar storage under an existing C linker name, so
remaining C users/export declarations keep their types without handwritten parameter code.<br>
<sub>`of::Node` 成对获取和释放节点引用，`OwnedString` 在释放节点前拷贝属性。`power_supply::Supply` 只在通知回调内借用，ONLINE 必须在该回调内采样。提供方注销时会排空 changed_work，因此 desc、驱动数据和代码在该回调返回前始终有效。仅持有 get_by_name 获得的设备引用无法提供这一保证。工作项只接收拷贝出的属性值，不保留 supply。带 `symbol:` 的 `params!` 条目沿用现有的 C 链接符号名并拥有原生标量存储，让其余 C 使用方和导出声明保持原有类型，无需手写参数代码。</sub>

## Bus and firmware I/O · 总线与固件 I/O

On 6.18, `CONFIG_LUNAR_RUST_LUNAR_BUS_IO` enables `spi`, DMA-zone buffers, raw I2C,
asynchronous firmware requests and interruptible wait queues. Enable the option in
module profiles. The SPI adapter registers typed data with optional OF and SPI IDs.
Initialize separate pinned driver registrations in order so a later failure drops
the earlier registration. SPI segments hold an immutable transmit or exclusive
receive borrow until `sync` returns. The SPI core maps the memory for the controller.
Raw I2C submits a message array in one call and reports short transfers separately.<br>
<sub>在 6.18 上，`CONFIG_LUNAR_RUST_LUNAR_BUS_IO` 启用 `spi`、DMA 区缓冲、原始 I2C、异步固件请求和可中断的等待队列。在模块 profile 中打开这个选项。SPI 适配器注册带类型的驱动数据，OF 和 SPI ID 表都可选。多个驱动注册各自地址固定，按顺序初始化，后一个失败时会丢弃前一个。SPI 每段在 `sync` 返回前持有发送缓冲的共享借用或接收缓冲的独占借用，内存由 SPI 核心为控制器映射。原始 I2C 一次提交整组消息，短传输单独报告。</sub>

With `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO`, `regulator::Consumer` owns its load and voltage
votes and counts successful enables. Clear load and relax voltage constraints after
disabling a supply. `FirmwareRequest` retains an owned reference through the typed
callback and waits on drop. Wait or drop only in process context. Release any locks the callback
needs first. A failed submission returns immediately. `sync::WaitQueue`
enqueues before rechecking the predicate. Publish the predicate before waking it.
The timeout variant returns zero on timeout, and both wait variants return
`ERESTARTSYS` on interruption.<br>
<sub>启用 `CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO` 时，`regulator::Consumer` 拥有自己的负载票和电压票，并只统计成功的 enable。关闭电源后要清除负载票并放开电压约束。`FirmwareRequest` 在带类型的回调期间持有一个有所有权的引用，Drop 时等待回调结束。只能在进程上下文等待或 Drop。先放掉回调需要的锁。提交失败会立即返回。`sync::WaitQueue` 先入队再重新检查条件，唤醒前要先发布条件。带超时的版本超时返回 0，两种等待被打断时都返回 `ERESTARTSYS`。</sub>

## Block schedulers · 块层调度器

`block::Table<E>` owns the native blk-mq elevator table for a static `ElevatorOps`
implementation. Register it with a name, alias and optional `elevator_attrs!` table.
The block core retains the module while a queue uses the elevator. Keep the registration
until module exit; builtins must arrange the same drain before unregistering. Operations
are monomorphized into the native callbacks, with no Rust callback table lookup or added
serialization. The adapter can install the block core's RB-neighbor functions directly.<br>
<sub>`block::Table<E>` 为静态 `ElevatorOps` 实现持有原生 blk-mq elevator 表。注册时传入名称、别名和可选的 `elevator_attrs!` 表。队列使用 elevator 期间，块层核心持有模块引用。注册要保留到模块退出，内建时也必须在注销前同样排空。操作经单态化生成原生回调，无需查 Rust 回调表，也不会增加串行化。适配层可以直接安装块层核心的 RB 树相邻节点函数。</sub>

Initialize per-queue state in `init`; `start` sees its final address before publication.
On 6.12 the adapter allocates the elevator and receives depth updates per hardware
context. On 6.18 the core supplies the elevator, owns the failure-path reference, and
reports depth changes per queue. Insertion consumes the incoming list; dispatch hands one
live request back to the core. `has_work` may run without the scheduler's lock, and merge
callbacks can synchronously reenter the scheduler with its lock already held.<br>
<sub>在 `init` 中初始化各队列的状态，`start` 在状态发布前即可取得其最终地址。6.12 由适配层分配 elevator，并按硬件上下文接收深度更新。6.18 由核心提供 elevator、持有失败路径上的引用，并按队列报告深度变化。插入操作消费传入的链表，派发操作把一个仍有效的请求交还核心。`has_work` 可能在未持调度器锁时运行，合并回调也可能在已经持有该锁时同步重入调度器。</sub>

The callback-scoped `Queue`, `HardwareContext`, `Request`, `Bio` and `AllocData` views
expose fields without creating references to the kernel structs or taking new object pins.
The `ElevatorOps` implementation must uphold the native intrusive-link, request phase and
locking contracts. Raw constructors are only for audited FFI. Sysfs access borrows the
same pinned state under the core's `sysfs_lock`.<br>
<sub>`Queue`、`HardwareContext`、`Request`、`Bio` 和 `AllocData` 视图只在回调期间有效，可访问字段，无需创建对内核结构体的引用或额外固定对象。`ElevatorOps` 的实现必须遵守原生侵入式链表、请求阶段和加锁契约。裸构造函数仅用于经过审计的 FFI。Sysfs 访问在核心的 `sysfs_lock` 保护下借用同一份地址固定的状态。</sub>

`block::blkcg::Policy` registers a native policy and its cgroup files. Activate it during
setup and deactivate it after I/O has drained, before dropping the registration.
`block::blkcg::Config` owns the resources acquired by per-device configuration prep,
including partial failure, and releases them in the kernel's native order. Private policy
data layout is left to the scheduler's audited FFI.<br>
<sub>`block::blkcg::Policy` 注册原生策略及其 cgroup 文件。在初始化时激活策略，在 I/O 排空后、解除注册前停用。`block::blkcg::Config` 持有设备配置准备期间取得的资源，也接管准备部分失败时已取得的资源，并按内核原生顺序释放。策略私有数据的布局由调度器经过审计的 FFI 决定。</sub>

## Block device I/O and keys · 块设备 I/O 与密钥

With `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO` (android16-6.12 only), `block::io::Bdev::open` opens
a block device by path as `filp_open_block()` does, with the calling task's credentials,
permission and LSM checks, shared or exclusive (`O_EXCL`); from a kernel thread it returns
EPERM. `Bio::new` allocates from a lunar mempool with a rescuer; an unsubmitted bio borrows the
device. Each submitted bio counts on the device until it completes, and dropping the `Bdev`
waits for that count, evicts the inline encryption key and gives up the device with
`bdev_fput()`, so an exclusive claim ends at once. `Bio::wait` is `submit_bio_wait()`, also
inside another submission. `Bio::submit` hands the pages to an `Io` owner: `end_io` runs in the
completion context, `done` on a lunar workqueue with a rescuer (reads high-priority unbound,
writes normal), and may drop the device. Each submitted bio holds the module given to `open`
until its `done` returns; `block::io::flush()` is for init error paths. `Bdev::start_key`
starts one inline key (`blk_crypto_init_key()` and `blk_crypto_start_using_key()`),
`Bio::crypt` sets the DUN from the sector (`sector * 512 / unit`), and `with_plug` is
`blk_start_plug()`/`blk_finish_plug()`.<br>
<sub>开启 `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO` 时（只有 android16-6.12），`block::io::Bdev::open` 像 `filp_open_block()` 那样按路径打开块设备，用当前任务的凭据、权限和 LSM 检查，可共享或独占（`O_EXCL`）；在内核线程里调用返回 EPERM。`Bio::new` 从带救援线程的 lunar mempool 分配；未提交的 bio 借用设备。每个提交的 bio 在完成前计入设备，丢弃 `Bdev` 时等计数归零，再驱逐内联加密密钥，用 `bdev_fput()` 释放设备，独占立即解除。`Bio::wait` 即 `submit_bio_wait()`，在另一次提交里调用也可以。`Bio::submit` 把页交给 `Io` 的持有者：`end_io` 在完成上下文运行，`done` 在带救援线程的 lunar 工作队列上运行（读用高优先级 unbound 队列，写用普通队列），可以在里面丢弃设备。每个提交的 bio 持有 `open` 时给的模块，直到它的 `done` 返回；`block::io::flush()` 用于 init 的出错路径。`Bdev::start_key` 启用一把内联密钥（`blk_crypto_init_key()` 加 `blk_crypto_start_using_key()`），`Bio::crypt` 按扇区算 DUN（`sector * 512 / unit`），`with_plug` 即 `blk_start_plug()`/`blk_finish_plug()`。</sub>

`crypto::Secret<N>` holds key bytes, has no `Clone` or `Debug` and zeroes them on `clear()` and
on drop; clear it where it lies instead of moving it. `crypto::provisioning_key` copies an
`fscrypt-provisioning` key as fscrypt's `get_keyring_key()` does: `lookup_user_key(id, 0,
KEY_NEED_SEARCH)` with the calling task's credentials (EINVAL for an id below 1, EPERM from a
kernel thread), then under `key->sem` the exact type name, the v1/v2 specifier type and the
size, else `key_rejected()`. `crypto::Skcipher` and its `Request` encrypt or decrypt one page
and wait (`crypto_wait_req()`). `mm::Page` is an owned, zeroed `GFP_NOIO` page with
bounds-checked copies. `sync::wait_on_bit` and `wake_up_bit` take an `AtomicUsize`;
`wake_up_bit` has the full barrier that C asks the caller for, and so has `wake_up_var`, the waker of
`sync::wait_var_timeout` (C `wait_var_event_timeout()`, uninterruptible), which only hashes the
address of the variable, so the waiter may free it at once. `mm::noio` runs a closure with the
task's allocations made as with `GFP_NOIO` (C `memalloc_noio_save()`), for allocations on block
I/O paths, since the Rust allocation flags have no `GFP_NOIO`.<br>
<sub>`crypto::Secret<N>` 存放密钥字节，没有 `Clone` 和 `Debug`，`clear()` 和丢弃时清零；用完原地清掉，不要移动它。`crypto::provisioning_key` 像 fscrypt 的 `get_keyring_key()` 那样复制 `fscrypt-provisioning` 密钥：用当前任务的凭据做 `lookup_user_key(id, 0, KEY_NEED_SEARCH)`（id 小于 1 返回 EINVAL，在内核线程里返回 EPERM），再持 `key->sem` 核对类型名（完全相同）、v1/v2 说明符类型和长度，不符返回 `key_rejected()`。`crypto::Skcipher` 和它的 `Request` 对一页做加密或解密并等待完成（`crypto_wait_req()`）。`mm::Page` 是有所有权、已清零的 `GFP_NOIO` 页，读写带边界检查。`sync::wait_on_bit` 和 `wake_up_bit` 接受 `AtomicUsize`；`wake_up_bit` 自带 C 要求调用者加的全屏障。`wake_up_var` 也带这个屏障，它唤醒 `sync::wait_var_timeout`（C `wait_var_event_timeout()`，不可中断），只对变量地址做哈希，所以等待方可以立刻释放变量。`mm::noio` 在闭包里让本任务的分配都按 `GFP_NOIO` 处理（C `memalloc_noio_save()`），供块 I/O 路径上的分配使用，因为 Rust 的分配标志里没有 `GFP_NOIO`。</sub>

`block::extent` is the writeback core that zram writeback builds on: a `Disk` is a device cut into
extents of `extent::SIZE` bytes (32 KiB, or two pages), mapped onto ranges of the device as user
space lays them out. `Setup` opens the device, then takes the size (the bitmap), the cipher and the
ranges in separate steps, so a caller keeps its own error order. `Disk::alloc` and `release` hand
out extents (C `find_next_zero_bit()`, `test_and_set_bit()`, `clear_bit_unlock()`). Each `Io`
holds a `Ticket` of the disk's gate, given back after the `Io`'s reference to the disk, so once
`Disk::drain` returns no `Io` holds the disk; `drain` does not stop the gate, `stop` does. A
`Cipher::Soft` disk encrypts each page with `xts(aes)`, a random key of its own and the IV
`le64(eid * PAGES + page)` into bounce pages that the bio writes, and decrypts reads when the
owner calls `Io::decrypt`; a `Cipher::Inline` disk starts the hardware-wrapped key of an
fscrypt-provisioning key on the device and sets the DUN from the sector. Key bytes are cleared on
every path and nothing falls back to plain text.<br>
<sub>`block::extent` 是 zram 回写所基于的回写核心：`Disk` 是切成 `extent::SIZE` 字节（32 KiB，页更大时为两页）extent 的设备，按用户空间给出的布局映射到设备的若干区间。`Setup` 打开设备，然后分步设置大小（位图）、加密方式和区间，调用方得以保留自己的错误顺序。`Disk::alloc` 和 `release` 分配和归还 extent（C `find_next_zero_bit()`、`test_and_set_bit()`、`clear_bit_unlock()`）。每个 `Io` 持有磁盘闸门的一张 `Ticket`，在 `Io` 放掉对磁盘的引用之后才归还，所以 `Disk::drain` 返回时已没有 `Io` 持有磁盘；`drain` 不关闸门，`stop` 才关。`Cipher::Soft` 磁盘用 `xts(aes)`、自己的随机密钥和 IV `le64(eid * PAGES + page)` 把每页加密到 bio 写出的中转页，读出后由所有者调用 `Io::decrypt` 解密；`Cipher::Inline` 磁盘在设备上启用 fscrypt-provisioning 密钥对应的硬件封装密钥，DUN 由扇区得出。密钥字节在每条路径上都会清零，任何情况下都不会退回明文。</sub>

## Native hooks and parameters · 原生钩子和参数

Use `#![forbid(unsafe_code)]` in new module crates. Both pinned toolchains permit the
kernel module proc macro and audited lunar declarations under this lint. Caller-written
unsafe, including tokens passed into a macro body, remains forbidden.<br>
<sub>新模块的 crate 使用 `#![forbid(unsafe_code)]`。两套固定版本的工具链在这一 lint 下均允许使用内核模块的过程宏和经审计的 lunar 声明。调用方编写的 unsafe 仍被禁止，包括传入宏体的 token。</sub>

```rust,ignore
#[lunar::hook(android_vh_tune_swappiness, symbol = my_feature)]
fn tune_swappiness(data: &State, value: &mut i32) {
    *value = data.target();
}

let hook = tune_swappiness::register(&STATE)?;
```

The parameters after `data` take the types that the hook table supplies: `&mut` only for exclusive
caller-local outputs, Opaque structure borrows for live kernel objects, and a `Readaround`
writer for shared `f_ra` fields. Required NULL arguments skip the callback and warn once.
`android_vh_should_fault_around` supplies `Option<&VmFault>` for its nullable context;
callbacks that decide from current task state also run when that context is NULL.
`android_vh_page_cache_ra_order_bypass` similarly supplies `Option<&ReadaheadControl>`
so its existing NULL-control no-op remains expressible without a warning.
`MemCgroup::to_owned()` takes a counted reference before returning from the callback.
Normal registration drains tracepoint callbacks before releasing its data. `abi` selects the
legacy C bridge, whose parameters after `data` keep their raw C types.<br>
<sub>`data` 之后的参数取钩子表给出的类型：钩子表仅为调用方局部的独占输出提供 `&mut`，为仍然有效的内核对象提供 Opaque 结构体借用，并为共享的 `f_ra` 字段提供 `Readaround` 写入器。必需参数为 NULL 时跳过回调，只告警一次。`android_vh_should_fault_around` 为可空的上下文提供 `Option<&VmFault>`，按当前任务状态作判断的回调在该上下文为 NULL 时也会运行。`android_vh_page_cache_ra_order_bypass` 同样提供 `Option<&ReadaheadControl>`，因此仍可在控制参数为 NULL 时不执行操作，也不触发告警。`MemCgroup::to_owned()` 在回调返回前获取一个计数引用。普通注册会等待正在执行的 tracepoint 回调全部结束，再释放注册数据。`abi` 选择旧版 C 桥接，其 `data` 之后的参数保留原始 C 类型。</sub>

The mm and vmscan hooks of the zram OEM layer: `android_vh_mem_cgroup_alloc`, `_free` and
`_css_online` pass raw pointers (the css count is not set up yet, or already zero; the free hook
also runs after a failed allocation without the alloc hook). `android_vh_mem_cgroup_charge`
passes `&Folio` and `&mut Charge`; `android_vh_filemap_add_folio` `&AddressSpace`, `&Folio` and
the index; `android_vh_shrink_node` `&PgData` and `Option<&MemCgroup>` (global reclaim has no
target); `android_vh_shrink_node_memcgs` `Option<&MemCgroup>` (NULL with the controller
disabled) and `&mut bool`; `android_vh_should_memcg_bypass` `&MemCgroup`, the priority and a
`&mut bool` that stock C does not reset between memcgs, so write it on every call;
`android_vh_tune_scan_type` `&mut ScanBalance`, whose `set(Scan::Fract)` keeps the current value
unless it is already `Fract`, because C computes the fractions only on its way there. The
restricted `android_rvh_swap_read_folio_bdev_sync` passes `&BlockDevice`, the sector,
`&BorrowedPage` and `&mut bool`; its write side, the restricted lunar hook
`lunar_rvh_swap_write_direct` (core/hooks; its bindings exist only with core/hooks), passes
`&BlockDevice`, the sector, `&Folio`, `&mut c_int` and `&mut bool`. These normal entries also take `permanent`. `late` attaches a normal or
permanent hook after the probes at the default priority (C `register_trace_prio_*(..,
TRACEPOINT_DEFAULT_PRIO - 1)`); it works with the entries that pass options on (these and
`android_vh_tune_swappiness`, `android_vh_mem_cgroup_css_offline`), and an entry that does not
fails with "no rules expected".<br>
<sub>zram OEM 层用的 mm、vmscan 钩子：`android_vh_mem_cgroup_alloc`、`_free`、`_css_online` 给原始指针（css 计数还没建立或已归零；分配失败时 free 钩子也会跑，而 alloc 钩子没跑过）。`android_vh_mem_cgroup_charge` 给 `&Folio` 和 `&mut Charge`；`android_vh_filemap_add_folio` 给 `&AddressSpace`、`&Folio` 和下标；`android_vh_shrink_node` 给 `&PgData` 和 `Option<&MemCgroup>`（全局回收没有目标）；`android_vh_shrink_node_memcgs` 给 `Option<&MemCgroup>`（关了控制器时为 NULL）和 `&mut bool`；`android_vh_should_memcg_bypass` 给 `&MemCgroup`、优先级和一个原厂 C 在 memcg 之间不清零的 `&mut bool`，所以每次都要写；`android_vh_tune_scan_type` 给 `&mut ScanBalance`，它的 `set(Scan::Fract)` 除非原值已是 `Fract` 否则保持原值，因为 C 只在走向 `SCAN_FRACT` 的路上算比例。受限钩子 `android_rvh_swap_read_folio_bdev_sync` 给 `&BlockDevice`、扇区、`&BorrowedPage` 和 `&mut bool`；它的写端、受限 lunar 钩子 `lunar_rvh_swap_write_direct`（core/hooks；只有带 core/hooks 时才有它的绑定）给 `&BlockDevice`、扇区、`&Folio`、`&mut c_int` 和 `&mut bool`。这些普通条目也接受 `permanent`。`late` 让普通或永久钩子排在默认优先级的探针之后（C `register_trace_prio_*(.., TRACEPOINT_DEFAULT_PRIO - 1)`）；只有把选项往下传的条目能用（上面这些和 `android_vh_tune_swappiness`、`android_vh_mem_cgroup_css_offline`），别的条目报 "no rules expected"。</sub>

Restricted hooks belong to the final module-init phase:<br>
<sub>受限钩子在模块初始化的最后阶段注册。</sub>

```rust,ignore
#[lunar::hook(android_rvh_cpuinfo_c_show)]
fn cpuinfo_c_show(data: &State, seq: &lunar::hooks::SeqFile) {
    let _ = (data, seq);
}

lunar::module! {
    type: MyModule,
    name: "my_module",
    description: "Example",
    restricted_hooks: [cpuinfo_c_show => &STATE],
    restricted_failure: disable,
}
impl lunar::vendor_hook::RestrictedModule for MyModule {
    fn disable(&mut self) { STATE.enabled.store(false, Ordering::Release); }
}
```

All ordinary init and data-expression evaluation runs first. If the first registration
fails, init fails. After a success, later failures log and call `disable`; the module keeps
its object and stays pinned. Successful registration has the same module reference as the
legacy C macro. No safe caller can invoke the irreversible registration operation directly.
ACK provides at most two restricted registrations. Both use NULL C data: the generated probe
loads its module data from a permanent static slot, avoiding the late-registration WARN_ON
for non-NULL data. Later probes can overwrite outputs changed by earlier probes.<br>
<sub>所有常规初始化和数据表达式求值均先执行。首次注册失败时，初始化失败。一旦有注册成功，后续注册失败会记录日志并调用 `disable`，模块保留其对象并保持固定。注册成功后持有的模块引用与旧版 C 宏相同。安全代码中的调用方无法直接执行不可逆的注册操作。ACK 最多允许两次受限注册。两次注册的 C 数据均为 NULL，生成的探针从永久静态槽读取模块数据，避免后续注册因数据非 NULL 触发 WARN_ON。后执行的探针可以覆盖先前探针改过的输出。</sub>

Memory-management callbacks can use `pr_err!("literal {}\n", value)` with `log_prefix: none` for exact text without a
module prefix; `parse::*` for fixed C parser/formatter semantics; `Global<T>::try_lock()` for
brief exclusive state; `StaticMutex<T>::init(c"name")/lock()` for process-context writer serialization;
`StaticSpin<T>::new_plain()` with `init()`/`with()` for a global `spin_lock()` lock (`new()` is
`spin_lock_bh()`, `StaticSpin<T, true>::new()` `spin_lock_irqsave()`; both branches);
`sync::barrier::{smp_mb, smp_wmb, smp_rmb}` for the C barriers;
`cpumask::StackCpumask::new_zero()` with `CpuId::from_u32()` for checked stack masks; and
`KThread::waker()` for a separately counted wake handle. Release Global guards before reclaim
or wake calls. Use Release/Acquire atomics when a request state transfers ownership across CPUs.
`mm::shrink_slab` checks priority and the single-node GKI bound; NUMA returns ENODEV until a
node-lifetime guard can cover memory hotplug. Borrowed proc paths owned by another module
still require an explicit lifetime proof. `Root::add_file_at_path` remains available and is
deprecated in rustdoc only. Consumers that own a proc directory propagate directory creation
failures during registration.<br>
<sub>内存管理回调可用 `pr_err!("literal {}\n", value)` 配合 `log_prefix: none` 精确输出不带模块前缀的文本，用 `parse::*` 保持固定的 C 解析和格式化语义，用 `Global<T>::try_lock()` 短暂独占访问状态，用 `StaticMutex<T>::init(c"name")/lock()` 串行化进程上下文中的写入，用 `StaticSpin<T>::new_plain()` 加 `init()`/`with()` 做全局 `spin_lock()` 锁（`new()` 即 `spin_lock_bh()`，`StaticSpin<T, true>::new()` 即 `spin_lock_irqsave()`；两个分支都有），用 `sync::barrier::{smp_mb, smp_wmb, smp_rmb}` 做 C 的屏障，用 `cpumask::StackCpumask::new_zero()` 配合 `CpuId::from_u32()` 构造经过检查的栈上 CPU 掩码，用 `KThread::waker()` 获取单独计数的唤醒句柄。调用回收或唤醒操作前先释放 Global 守卫。请求状态在 CPU 间移交所有权时使用 Release/Acquire 原子操作。`mm::shrink_slab` 检查优先级和 GKI 的单节点限制。在节点生命周期守卫能够覆盖内存热插拔之前，NUMA 返回 ENODEV。借用其他模块拥有的 proc 路径仍需显式证明其生命周期。`Root::add_file_at_path` 仍可使用，仅在 rustdoc 中标记为已弃用。拥有 proc 目录的使用方在注册时传递目录创建错误。</sub>

New C helpers are isolated in `csrc/hooks.c` to preserve the existing helpers' DWARF and
export CRCs; the procfs, notifier, task, CPU and cgroup helpers added after them live in
`csrc/kernel_ext.c` for the same reason. The build checks every native probe/callback against the real C indirect caller,
including enum ABI identity, before stripping. `tests/rust/compile_fail/` contains the negative controls.
Keep new impl blocks after existing impls in modules with Rust exports: impl ordering is part
of their mangled names. Compare the complete export set after adding APIs.
`tests/rust/shim` covers the shared shims; its `lunar_params` (Rust `params!`) and
`lunar_params_old` (C `module_param`) samples are a pair, and `qemu/native-params.sh`
compares their runtime behavior.<br>
<sub>新的 C 辅助函数隔离在 `csrc/hooks.c` 中，以保留现有辅助函数的 DWARF 和导出 CRC；之后新增的 procfs、通知链、task、CPU 和 cgroup 辅助函数出于同样的原因放在 `csrc/kernel_ext.c`。构建在剥离符号前，将每个原生探针和回调与实际发起间接调用的 C 调用方核对，包括检查枚举 ABI 是否一致。`tests/rust/compile_fail/` 存放反例测试。在有 Rust 导出的模块中，将新的 impl 块放在现有 impl 块之后，因为 impl 顺序会影响改编后的符号名。新增 API 后，对比完整的导出集合。`tests/rust/shim` 覆盖共享垫片；其中 `lunar_params`（Rust `params!`）和 `lunar_params_old`（C `module_param`）样例成对，`qemu/native-params.sh` 对比两者的运行时行为。</sub>

The source directories group the crate's base items (`src/base/`: allocation, errors, the C
types of `ffi`, raw bindings, strings and user access), drivers (`src/driver/`), system interfaces
(`src/sys/`), kernel APIs (`src/kernel/`), block schedulers and block cgroups (`src/block/`),
networking (`src/net/`), synchronization (`src/sync/`) and branch compatibility (`src/compat/`). The facades of
the lunar core features are not here: they are the `lunar_core` crate (`core/`). Crate-root `#[path]` declarations preserve the public Rust paths and
module identities. The crate has no `ffi/` directory: in a feature, `ffi/` is the one place for
unsafe code, while all of lunar is that layer and `allow/unsafe.toml` budgets each of its files.
A file for one branch sits next to the module it serves (`src/block/v6_12.rs`,
`src/block/v6_18.rs`, mounted from the crate root as `block_abi`). Bindgen wrappers and inputs live in `bindgen/v6_12/` and
`bindgen/v6_18/`; shared hook inputs are in `bindgen/hooks_bindings.h`.
Rust sample features live in `tests/rust/` (their IDs have no `lunar_` prefix; the
module names keep it); the comparison harnesses of the Xiaomi features live in
`oems/xiaomi/tests/<subsystem>/`, with the shared scripts in `tests/compare/`. No
manifest keeps an alias: profiles name the current IDs, and the generated
`feature` module metadata carries the current ID.
The standalone native negative controls in `tests/rust/compile_fail/` have
no feature manifest and are compiled by the external acceptance runner using a
kept build's pinned commands; they need no crate-local path.<br>
<sub>源码按 crate 基础项（`src/base/`：内存分配、错误、`ffi` 的 C 类型、原始绑定、字符串和用户空间访问）、驱动（`src/driver/`）、系统接口（`src/sys/`）、内核 API（`src/kernel/`）、块调度器和块 cgroup（`src/block/`）、网络（`src/net/`）、同步（`src/sync/`）和分支兼容（`src/compat/`）分目录存放。lunar core 特性的门面不在这里：它们是单独的 `lunar_core` crate（`core/`）。crate 根中的 `#[path]` 声明保留公开的 Rust 路径和模块标识。crate 里没有 `ffi/` 目录：在特性里，`ffi/` 是唯一能写 unsafe 代码的地方，而 lunar 整个就是这一层，`allow/unsafe.toml` 给它的每个文件单独记预算。只属于一个分支的文件放在它服务的模块旁边（`src/block/v6_12.rs`、`src/block/v6_18.rs`，由 crate 根挂成 `block_abi`）。bindgen 封装和输入位于 `bindgen/v6_12/` 和 `bindgen/v6_18/`，共享的钩子输入位于 `bindgen/hooks_bindings.h`。Rust 样例特性位于 `tests/rust/`（ID 不带 `lunar_` 前缀，模块名仍带），小米特性的对照测试框架位于 `oems/xiaomi/tests/<subsystem>/`，共用脚本在 `tests/compare/`。清单一律不留别名：profile 写现行 ID，生成的 `feature` 模块元数据也带现行 ID。`tests/rust/compile_fail/` 中独立的原生接口反例没有特性清单，由外部验收运行器使用保留构建中的固定命令编译，无需 crate 内的路径。</sub>

C integer types have one spelling: `crate::ffi::c_*` (or `crate::prelude`) inside the crate, and
`lunar::ffi::c_*` or `lunar::prelude::*` in features. Neither writes `core::ffi::c_*`, whose
`c_long` and `c_ulong` are `i64` and `u64` rather than the kernel's `isize` and `usize`, nor
`kernel::ffi::c_*`. `lunar check --all` reports a `core::ffi` C type as `W-CORE-FFI`. A feature's
own generated bindings use the same types: the build tool runs bindgen with
`--ctypes-prefix ::lunar::ffi`.
Use `core::ffi::CStr` for borrowed C strings.<br>
<sub>C 整数类型只有一种写法：crate 内写 `crate::ffi::c_*`（或经 `crate::prelude`），特性写 `lunar::ffi::c_*` 或 `lunar::prelude::*`。两边都不写 `core::ffi::c_*`（它的 `c_long`、`c_ulong` 是 `i64`、`u64`，不是内核的 `isize`、`usize`），也不写 `kernel::ffi::c_*`。`lunar check --all` 把 `core::ffi` 的 C 类型报为 `W-CORE-FFI`。特性自己生成的绑定也用同一组类型：构建工具以 `--ctypes-prefix ::lunar::ffi` 运行 bindgen。借用的 C 字符串使用 `core::ffi::CStr`。</sub>

Adapt calls in the FFI boundary to the generated types, including nullable C callbacks,
pointer qualifiers, and C integer aliases. When C forward-declares a struct and Rust only
passes its address, the binding module can supply a distinct opaque type for that tag.<br>
<sub>在 FFI 边界内适配生成绑定中的可空 C 回调、指针限定符和 C 整数别名。C 前置声明结构体且 Rust 只传递其地址时，绑定模块可以为该标签提供独立的不透明类型。</sub>

A native export is a safe Rust function; the build derives its C prototype from the
Rust signature:<br>
<sub>原生导出是安全的 Rust 函数，构建从 Rust 签名推导它的 C 原型。</sub>

```rust,ignore
lunar::export_headers!("linux/sched.h");

#[lunar::export(gpl)]
pub fn example_task_util(p: &Task) -> lunar::ffi::c_ulong {
    p.pid() as _
}
```

The derivation maps `()` to `void`; `i32`, `u32`, `i8`, `u8`, `i16`, `u16`, `i64`, `u64` to
`int`, `unsigned int`, `s8`, `u8`, `s16`, `u16`, `s64`, `u64`; `usize`/`c_ulong` to
`unsigned long`, `isize`/`c_long` to `long`, `bool`, `c_char` to `char` and `c_void` to
`void`. `&Task` and `Option<&Task>` are `struct task_struct *`; `&Object<X>`, `&Shared<X>`,
`OpaqueRef<X>` and `*mut X` are a pointer to the C type of `X`, `ConstRef<X>` and `*const X`
a pointer to const, nested as written. `bindings::X` is `struct X`. A name the exporting
Rust root defines is `struct X` for a struct or a `[rust.bindgen]` type and the typedef `X`
for a type alias, except that an alias of a reference or an argument adapter (such as
`type FreedTask<'a> = OpaqueRef<'a, bindings::task_struct>`) stands for what it names. A type the derivation cannot name, or whose C spelling must differ (a
stock prototype that writes `u32` or `cpumask_t`), takes `#[c_type = ".."]` on the
parameter or `c_return = ".."` in the attribute; anything else fails the build. The
options of a native export are `gpl`, `namespace = ".."`, `crc_pin = ".."`,
`c_return = ".."` and `context = Cmd`, in any order and each at most once.
`symbol = c_name` gives the C name when it differs from the function's, and the function
then stays an ordinary Rust function; features do not write it and name the function after the
symbol instead (vendor STYLE.md). The parameter names are the parameter names of the
C definition, and the CRC covers them. A parameter that the function does not use keeps its
C name and is read once with `let _ = name;` under the comment
`// The C prototype names every parameter.`: a native export takes no attribute besides
documentation and its options, so `#[expect(unused_variables)]` cannot stand on it.<br>
<sub>推导规则：`()` 为 `void`；`i32`、`u32`、`i8`、`u8`、`i16`、`u16`、`i64`、`u64` 为 `int`、`unsigned int`、`s8`、`u8`、`s16`、`u16`、`s64`、`u64`；`usize`/`c_ulong` 为 `unsigned long`，`isize`/`c_long` 为 `long`，`bool` 为 `bool`，`c_char` 为 `char`，`c_void` 为 `void`。`&Task` 和 `Option<&Task>` 为 `struct task_struct *`；`&Object<X>`、`&Shared<X>`、`OpaqueRef<X>` 和 `*mut X` 是指向 `X` 的 C 类型的指针，`ConstRef<X>` 和 `*const X` 是指向 const 的指针，按写法嵌套。`bindings::X` 为 `struct X`。导出所在 Rust 根定义的名字：结构体或 `[rust.bindgen]` 类型为 `struct X`，类型别名为 typedef `X`；引用或参数适配器的别名（如 `type FreedTask<'a> = OpaqueRef<'a, bindings::task_struct>`）按它指的类型推。推不出的类型，或 C 写法必须不同的类型（原厂原型写的 `u32`、`cpumask_t`），在参数上写 `#[c_type = ".."]`、在属性里写 `c_return = ".."`；其余情况构建失败。原生导出的选项是 `gpl`、`namespace = ".."`、`crc_pin = ".."`、`c_return = ".."` 和 `context = Cmd`，顺序不限，每个至多一次。C 名字与函数名不同时写 `symbol = c_name`，此时函数仍是普通的 Rust 函数；特性不写它，而是让函数名就用符号名（vendor STYLE.md）。参数名就是 C 定义里的参数名，CRC 也覆盖它们；函数用不到的参数保留 C 里的名字，在函数体里写一行 `let _ = 参数名;`，上面加注释 `// The C prototype names every parameter.`：原生导出除文档和自己的选项外不接受任何属性，`#[expect(unused_variables)]` 放不上去。</sub>

The v2 build stages the generated C definitions before Kbuild: in
`lunar_exports.gen.c` for a feature with one object, otherwise in
`<object>_exports.gen.c` for each object that declares exports.
`lunar::export_headers!("<header>", ..);` in the Rust root of the exporting object names
the headers the generated file includes, in include order; it expands to nothing, and
the build reads it from the source. Generated wrappers reuse `LUNAR_RUST_EXPORT*`. A
ported export whose prototype has pointers keeps its old CRC only if
`export_headers!` carries the include set of the C file that exported it: the CRC
depends on the types the wrapper sees, so a struct that one include set defines and
another only declares changes it. The same derivation generates independent Rust
function types. Rust checks exact widths, pointee types, ABI and return types against the
macro's `__lunar_rs_<name>` entry. Each `.rodata..lunar_export` record carries the name,
kind, namespace, pin and the signature as the macro saw it; after compilation the gate
derives the C prototype from the record again, and the records, C export markers and
authoritative symvers must agree on coverage, prototypes, CRCs, GPL flags and
namespaces. Each native exporting feature
commits `abi/expected-exports.symvers` from its verified C ABI (the module field is `-`).
When the CRCs differ on another kernel source, the feature also commits
`abi/expected-exports.<source>.symvers` (for example `abi/expected-exports.android17-6.18.symvers`),
which replaces the default for that source. It may be an audited `Module.symvers` excerpt
with the owning module in the module field and no namespace field.
A pinned CRC is approved only by an entry in the vendor's `allow/`, scoped to the
feature (`crc-pin` below for functions, `c-data-export` for C data and `lunar::export_var!`
entries), and checked against the final symvers; editing source records and expected CRCs together cannot authorize a pin. Native exports
require an unconditional literal `#[lunar::export]` attribute. In a feature with one
Rust root they may be in any Rust file of that crate; in a feature with several
Rust roots, each declaration goes in the Rust root of the object that exports it, and
only that root gets the generated export types. Every Rust root is `main.rs`
(`<module>/main.rs` when the feature has several); Kbuild derives the crate identity
from the root filename, including in builtin builds, so staging renames each root
to `<object>_main.rs`. A `lunar::export_var!` entry is a C data export of the object
whose Rust root reaches the declaring file (the one Rust root of a feature with one; mpam's
`mpam_arch_initd` in `mpam_arch/ffi/mod.rs`, for example): the build writes its storage
into that object's generated export unit, also when the object has no native function
export, and takes the size from the type (`bool` 1, `int` and `uint` 4, `long` and
`ulong` 8). Its CRC, kind and namespace go in `abi/expected-exports.symvers` with the
functions, and the gate checks the definition in the generated unit, its size, its export
marker, its `crc_pin` against a `c-data-export` entry with its `.rs` source, the final CRC
and the providing object;
it writes no export record. A C source of such a feature may still define C data with
`LUNAR_RUST_EXPORT_VAR*(type, name, init)`, which the gate checks the same way from that
source. C data that keeps a stock CRC (the feature pins it with
`ANDROID_KABI_CRC_PIN`) needs a `c-data-export` entry in the vendor's `allow/`, scoped to
the feature, that gives its source, size and stock CRC; without one, the build gate
refuses it (when a C source or header of the feature writes the pin, or the compiled
object carries a `crc_pin` kABI rule for it).
Legacy exports and the `LUNAR_RUST_VH*` and `LUNAR_RUST_EXPORT*` macros remain available.<br>
<sub>v2 构建在运行 Kbuild 前暂存生成的 C 定义：只有一个对象的特性写入 `lunar_exports.gen.c`，否则每个声明了导出的对象各写入 `<object>_exports.gen.c`。导出对象的 Rust 根里写 `lunar::export_headers!("<头文件>", ..);`，按 include 顺序列出生成文件包含的头文件；宏展开为空，构建从源码读它。生成的封装复用 `LUNAR_RUST_EXPORT*`。原型含指针的导出从 C 移植过来时，只有 `export_headers!` 带上原 C 文件的整套头文件，才能保持原来的 CRC：CRC 取决于封装看到的类型，某个结构体在一套头文件里有定义、在另一套里只有声明，CRC 就会变。同一套推导独立生成 Rust 函数类型。Rust 对照宏的 `__lunar_rs_<name>` 入口检查类型位宽、指针所指类型、ABI 和返回类型是否完全一致。每条 `.rodata..lunar_export` 记录带名字、类别、命名空间、钉值和宏看到的签名；编译后关卡从记录重新推导 C 原型，记录、C 导出标记和权威 symvers 在覆盖范围、原型、CRC、GPL 标志和命名空间上必须一致。每个使用原生导出的特性都要提交由其已验证的 C ABI 生成的 `abi/expected-exports.symvers`（模块字段为 `-`）。如果在另一个内核源码上 CRC 不同，特性还要提交 `abi/expected-exports.<source>.symvers`（例如 `abi/expected-exports.android17-6.18.symvers`），该源码改用这个文件。它可以是经审计的 `Module.symvers` 片段：模块字段写所属模块，没有命名空间字段。固定的 CRC 只能由 vendor `allow/` 里限定到本特性的条目批准（函数见下文的 `crc-pin`，C 数据和 `lunar::export_var!` 条目用 `c-data-export`），并与最终的 symvers 核对，因此同时修改源码记录和预期 CRC 也无法获准固定 CRC。原生导出必须使用无条件的字面量 `#[lunar::export]` 属性。只有一个 Rust 根的特性可以把声明放在该 crate 的任意 Rust 文件中；有多个 Rust 根的特性，每条声明都放在导出它的那个对象的 Rust 根中，也只有该根得到生成的导出类型。Rust 根一律叫 `main.rs`（特性有多个根时为 `<模块>/main.rs`）。Kbuild 根据根文件名确定 crate 标识，内建构建也是如此，所以暂存时每个根改名为 `<对象>_main.rs`。`lunar::export_var!` 条目是一个 C 数据导出，属于 Rust 根能到达声明文件的那个对象（只有一个 Rust 根的特性就是该根；例如 mpam 的 `mpam_arch/ffi/mod.rs` 中的 `mpam_arch_initd`）：构建把它的存储写进该对象生成的导出单元，对象没有原生函数导出时也一样，并按类型定大小（`bool` 1，`int`、`uint` 4，`long`、`ulong` 8）。其 CRC、类别和命名空间与函数一起写在 `abi/expected-exports.symvers` 中；关卡检查生成单元里的定义、大小、导出标记，按 `.rs` 来源的 `c-data-export` 条目核对 `crc_pin`，再核对最终 CRC 和提供它的对象；它不写导出记录。这类特性的 C 源文件仍可用 `LUNAR_RUST_EXPORT_VAR*(type, name, init)` 定义 C 数据，关卡从该源文件按同样方式检查。保留原厂 CRC 的 C 数据（特性用 `ANDROID_KABI_CRC_PIN` 钉住）要由 vendor `allow/` 里限定到本特性的 `c-data-export` 条目写明源文件、大小和原厂 CRC；没有这条时，构建关卡拒：特性的 C 源文件或头文件写了这个钉，或者编出的对象带着针对它的 `crc_pin` kABI 规则。旧版导出以及 `LUNAR_RUST_VH*` 和 `LUNAR_RUST_EXPORT*` 宏仍可使用。</sub>

V2 features with several Rust objects can use `object[].glue`. build.toml sets only
`glue = true`; the tool derives the entries of each object from its Rust sources and
the feature's C headers (`*.h` outside `patches/`). A function for Rust whose body
stays in C is a helper: the feature's private header defines it with
`LUNAR_RUST_HELPER` from `<lunar/rust/helper.h>`, the glue unit defines it once with
external linkage, and bindgen declares it to Rust. A `#[no_mangle]` static or `extern "C" fn` (also one
written inside a feature-local `macro_rules!`, or named by `#[export_name]` or
`symbol:`) that a feature header declares becomes data or a native function,
`#[lunar::export(c_header)]` bridges become exports, `#[lunar::hook(.., abi)]` and
`#[lunar::hook(.., bridge)]` bridges hooks, and Rust
uses of `rust_do_trace_<event>` trace bridges. `#[lunar::c_fn(..)]` names direct
callback trampolines, `indirect_call!` blocks with `glue: true` indirect callback calls, and
`static_srcu!`, `percpu_spinlock!`, `percpu_rwlock!` and `atomic_notifier_head!`
the storage the glue defines (`src/sys/glue.rs`); a `params!` entry with `prefix:` is a built-in parameter
that the glue declares. Every
prototype comes from a feature header: an entry that a macro names needs one,
and a missing or unreadable declaration is an error (`E-DECL`), not a guess; a
Rust definition that no header declares is not glue. The generator writes
`<object>_glue.gen.c` into the
staged feature. The gates require the same owner, export CRC, class and
namespace, and compare C entry and indirect branch hashes with
`abi/expected-glue.kcfi` from the original build. Listed in-feature indirect
targets must accept the call site's actual hash.<br>
<sub>包含多个 Rust 对象的 V2 特性可以使用 `object[].glue`。build.toml 只写 `glue = true`，条目由工具从各对象的 Rust 源码和特性的 C 头文件（`patches/` 以外的 `*.h`）推导。函数体留在 C 里、供 Rust 调用的函数是 helper：特性的私有头文件用 `<lunar/rust/helper.h>` 的 `LUNAR_RUST_HELPER` 定义它，胶水单元以外部链接定义一次，bindgen 把它声明给 Rust。其余推导规则：特性头文件声明过的 `#[no_mangle]` static 或 `extern "C" fn`（也包括写在特性本地 `macro_rules!` 里的，以及用 `#[export_name]` 或 `symbol:` 命名的）成为数据或原生函数，`#[lunar::export(c_header)]` 桥接成为导出，`#[lunar::hook(.., abi)]` 和 `#[lunar::hook(.., bridge)]` 桥接成为钩子，Rust 里用到的 `rust_do_trace_<event>` 成为 trace 桥接。`#[lunar::c_fn(..)]` 声明直接回调跳板，带 `glue: true` 的 `indirect_call!` 块 声明间接回调调用，`static_srcu!`、`percpu_spinlock!`、`percpu_rwlock!`、和 `atomic_notifier_head!` 声明由胶水定义的存储（`src/sys/glue.rs`）；带 `prefix:` 的 `params!` 条目是由胶水声明的内建参数。原型一律取自特性头文件：宏点名的条目必须有声明，缺失或读不懂的声明是错误（`E-DECL`），不做猜测；头文件没有声明的 Rust 定义不是胶水。生成器将 `<object>_glue.gen.c` 写入暂存的特性目录。关卡要求归属对象、导出 CRC、类别和命名空间一致，并将 C 入口和间接分支的哈希与原始构建的 `abi/expected-glue.kcfi` 对照。列出的特性内部间接调用目标必须能接受调用点的实际哈希。</sub>

On android16-6.12 r73, CRCs come from gendwarfksyms in stable mode. Keep the original
C prototype and complete type context. `#[crc_pin = "0x........"]` emits the existing
same-object KABI rule. Each pinned export needs a `crc-pin` entry with the same value in
the vendor's `allow/`, scoped to the feature; the build gate rejects any other pin.
Generated C is a build artifact and must never be checked into a feature directory.
Required task/object arguments are NULL-checked with WARN_ONCE. Shared scalar outputs
use write-only `export::Shared<T>` with C WRITE_ONCE; no initialization is assumed and
no safe read is exposed. These private provider outputs are otherwise only forwarded; `export::Object<T>` exposes only audited
opaque operations. `OpaqueRef<'_, T>` preserves an opaque address, including C sentinel
values, without manufacturing a reference to its private pointee. Only registered FFI
may dereference such addresses after proving the private layout and lifetime.
Nullable task arguments use `Option<&Task>`; all borrows are scoped to the bridge call,
even when a caller attempts to hide a static lifetime in a type alias. Features keep
private address tokens and layouts within their own FFI.<br>
<sub>在 android16-6.12 r73 上，CRC 由稳定模式下的 gendwarfksyms 生成。保留原始 C 原型和完整的类型上下文。`#[crc_pin = "0x........"]` 生成现有的同对象 KABI 规则。每个被钉住的导出都要在 vendor 的 `allow/` 里有一条以该特性为范围、值相同的 `crc-pin` 条目，构建门禁拒绝其余的钉。生成的 C 源码是构建产物，严禁提交到特性目录。必需的任务或对象参数会检查是否为 NULL，检查失败时触发 WARN_ONCE。共享标量输出使用只写的 `export::Shared<T>`，经 C 的 WRITE_ONCE 写入。该接口不假定数据已初始化，也不提供安全的读取方式。提供方的这些私有输出除此之外只作转发。`export::Object<T>` 仅暴露经审计的不透明对象操作。`OpaqueRef<'_, T>` 保留不透明地址（包括 C 哨兵值），且不会为其指向的私有对象构造引用。只有注册过的 FFI 在证明私有布局和生命周期后，才可解引用这类地址。可空的任务参数使用 `Option<&Task>`。即使调用方试图在类型别名中隐藏静态生命周期，所有借用也仅在本次桥接调用期间有效。plat 监控 ABI 的 NULL 地址私有地址标记和布局均保留在各使用方的 FFI 中。</sub>

The native catalogue has separate scheduler, block, workqueue, memory management,
reclaim and procfs tables. An unknown native hook name is a compile error. Exclusive
initialized stack outputs use mutable borrows. Uninitialized exclusive outputs use
`hooks::Out<T>` with `set()` and no read operation. The r73/r75 initialization sites
are recorded in the catalogue; shared attrs/task objects use opaque shared borrows.
`module!` runs `RestrictedModule::after_restricted` only after all final registrations
succeed. Errors there disable functionality and retain the pinned module/resources.
`workqueue::QueueSlot` permanently retains a published queue for irreversible hooks.
On r75, the two workqueue allocation names are C profiling macros. Lunar's 6.18
adapter aliases their exported `_noprof` entry points, preserving the allocation ABI
without adding C wrappers; these Rust allocations do not acquire C profiling tags.
`lunar::miscdevice!` declares a device as a block (`DEVICE { name: demo, ioctl: demo_ioctl, }`)
with module-owned operations: `open`, `release`, `read`, `write`, `poll` and `ioctl` point at
functions, `fasync` names a static `miscdevice::Fasync` (the listeners that `fasync(2)` adds and
the last close removes; `notify_input()` sends them `SIGIO`), `file: T` keeps a
`miscdevice::File` state per open file behind a mutex, which gives open, release and read, and `DEVICE.register()?` takes no name. `release` runs once per accepted
file, when its last reference goes away, also on process exit and only after a successful
`open`. `perm` sets the node's permissions with the usual names; without it the kernel's
default applies (not `0o644`). `lunar::netlink!` declares a kernel netlink endpoint the same
way (`protocol:` and `receive:`). `compat_ptr: true` for `compat_ptr_ioctl` with `CONFIG_COMPAT`, `UserArg::slice` for checked
UserSlice access, and a registry whose writers drain callback readers. `#[lunar::ioctl_handler]`
defines typed handlers. A consumer's FFI uses `ioctl_registrations!` with the exact C
registration and unregistration symbols. Drop unregisters the handlers. Foreign C
registrants must retain callback text through unregister.
The build checks incoming handlers and outgoing callback kCFI hashes against C types.
Incoming records carry exact alias names, so LLVM may fold identical handlers without
losing per-alias ABI checks. Named call records survive linker merging of `.rodata.*`.
An independent scan of all checked indirect branches in each Rust
feature root rejects missing records or undecodable checks, even after a thunk is renamed.
Permanent registry rwsems initialize on first use, including before builtin module init;
local IRQ/preemption exclusion protects the non-sleeping initializer and racing CPUs
wait for release publication. Later explicit init does not reset an active registry.
Run `python3 rust/lunar/tests/native-boundaries.py` for output and concurrent early
registration host controls.
`lunar modules compare` uses those records to follow shared or folded callers to the
original C exports. Include the matching `vmlinux` among `--ours` inputs for a shared
ioctl registry, since its outgoing call executes in lunar's kernel code.
`indirect_call!` declares a shared caller, its concrete C reference function, and a
logical stock function in `.rodata..lunar_call_routes`. The owning feature retains
these string records in its artifact; named record symbols survive builtin rodata
merging. Both the gate and module comparison resolve the declarations and check the
actual indirect instructions against the C entry hash. Artifact records keep module
comparison independent of vendor source paths and contain no build-tool feature list.
Generic adapters calling C callbacks retain `.rodata..lunar_external_indirect` records;
for example, PWM consumers retain `Chip::<T>::release_kcfi_record()`.
Rust callback dispatch uses `.rodata..lunar_local_indirect` pointer pairs to check a
caller's branch against a concrete target's emitted entry hash. Legacy callback samples
use `local_indirect!`; `sysfs!` emits direct typed calls. These records cover independently
enumerated branches and cannot hide an unregistered call.<br>
<sub>原生目录按调度器、块层、workqueue、内存管理、回收和 procfs 划分。未知的原生钩子名会导致编译错误。已初始化的栈上独占输出使用可变借用。未初始化的独占输出使用 `hooks::Out<T>`，只提供 `set()`，没有读取操作。目录记录了 r73/r75 的初始化位置。共享的 attrs 对象和任务对象使用不透明的共享借用。只有最后一阶段的所有注册均成功后，`module!` 才运行 `RestrictedModule::after_restricted`。此处出错会禁用功能，并保留已固定的模块和资源。`workqueue::QueueSlot` 永久保留已发布的队列，供不可逆钩子使用。在 r75 上，两个 workqueue 分配接口的名字对应 C 性能分析宏。Lunar 的 6.18 适配层为其导出的 `_noprof` 入口设置别名，在保留分配 ABI 的同时无需新增 C 封装。这些 Rust 分配不会取得 C 性能分析标签。`lunar::miscdevice!` 把设备声明成块（`DEVICE { name: demo, ioctl: demo_ioctl, }`），提供由模块持有的操作：`open`、`release`、`read`、`write`、`poll` 和 `ioctl` 指向函数，`fasync` 指一个静态 `miscdevice::Fasync`（`fasync(2)` 加入、最后一次关闭时移除的监听者，`notify_input()` 给它们发 `SIGIO`），`file: T` 给每个打开的文件一份由互斥锁保护的 `miscdevice::File` 状态，提供 open、release 和 read，`DEVICE.register()?` 不接收名字参数。`release` 对每个打开成功的文件调一次，在它最后一个引用放掉时，进程退出也算；`open` 失败的文件不会调。`perm` 用常用的权限名字设节点权限，不写则用内核默认模式（不是 `0o644`）。`lunar::netlink!` 以同样的方式声明内核 netlink 端点（`protocol:` 和 `receive:`）。`compat_ptr: true` 在 `CONFIG_COMPAT` 下装 `compat_ptr_ioctl`，以及用于校验 UserSlice 访问的 `UserArg::slice`，以及写入方会等待回调读取方全部退出的注册表。`#[lunar::ioctl_handler]` 定义带类型的处理函数。使用方在 FFI 中通过 `ioctl_registrations!` 指定准确的 C 注册和注销符号。Drop 注销处理函数。外部 C 注册方必须将回调代码保留到注销完成。构建按 C 类型核对传入处理函数和传出回调的 kCFI 哈希。传入记录带有精确的别名，因此 LLVM 可以折叠相同的处理函数，同时保留逐别名的 ABI 检查。链接器合并 `.rodata.*` 后，具名调用记录仍保留其符号。构建独立扫描各 Rust 特性根中的所有受检查间接分支，即使 thunk 改名，也会拒绝缺少记录或无法解码检查指令的情况。永久注册表的 rwsem 在首次使用时初始化，首次使用可早于内建模块初始化。非休眠初始化过程由本地 IRQ 和抢占排除机制保护，竞争的 CPU 等待以 release 语义发布初始化结果。后续显式初始化不会重置已启用的注册表。运行 `python3 rust/lunar/tests/native-boundaries.py`，在主机上检查输出和并发早期注册。`lunar modules compare` 用这些记录从共享或折叠后的调用方追溯到原始 C 导出。对比使用共享 ioctl 注册表的模块时，将匹配的 `vmlinux` 加入 `--ours` 输入，因为共享的传出调用在 lunar 的内核代码中执行。`indirect_call!` 在 `.rodata..lunar_call_routes` 中声明共享调用方、与之对应的具体 C 参考函数，以及逻辑上的原厂函数。所属特性在产物中保留这些字符串记录，具名记录符号在内建 rodata 合并后仍会保留。关卡和模块对比都会解析这些声明，并对照 C 入口哈希检查实际的间接调用指令。凭借产物中的记录，模块对比不依赖厂商源码路径，记录中也没有构建工具的特性清单。调用 C 回调的泛型适配器保留 `.rodata..lunar_external_indirect` 记录，例如 PWM 使用方保留 `Chip::<T>::release_kcfi_record()`。Rust 回调分派用 `.rodata..lunar_local_indirect` 中的指针对，对照具体目标生成的入口哈希检查调用方的分支。旧版回调样例使用 `local_indirect!`，`sysfs!` 生成带类型的直接调用。这些记录覆盖独立枚举出的分支，无法掩盖未登记的调用。</sub>

`task::VendorSlot` reserves one of six android_vendor_data1 words in a single vmlinux
registry and rejects duplicate claims. Consumers keep private task layouts in `ffi/`.
Each Rust file under `ffi/` has its own unsafe budget: a `budget` entry in the vendor's
`allow/unsafe.toml` (a member vendor's own `allow/`), which lists every file there and which
`lunar vendor bless` writes from the sources; a feature without an entry has budget 0 in every
file. Every directory named `ffi/` that holds a `mod.rs` is an FFI boundary (a module's
`<module>/ffi/` and the shared `common/ffi/` too); other files in a feature with one must have
zero unsafe sites. Removing the `mod.rs` cannot turn the `ffi/` budgets into ordinary budgets:
an entry that lists files of an `ffi/` directory without `mod.rs` fails. Architecture-specific kprobe handlers and the private
layouts they access belong together in the consumer's `ffi/`.<br>
<sub>`task::VendorSlot` 在 vmlinux 的统一注册表中预留六个 android_vendor_data1 字中的一个，并拒绝重复占用。使用方在 `ffi/` 中保留私有任务布局。`ffi/` 下每个 Rust 文件有自己的 unsafe 预算：vendor 的 `allow/unsafe.toml`（成员 vendor 用自己的 `allow/`）里的 `budget` 条目，列出那里的每个文件，由 `lunar vendor bless` 按源码写出；没有条目的特性每个文件预算都是 0。每个含 `mod.rs` 的 `ffi/` 目录都是一个 FFI 边界（模块的 `<模块>/ffi/`、共用的 `common/ffi/` 也是）；有边界的特性中，其他文件不得出现任何 unsafe 代码位置。删掉 `mod.rs` 也不能把 `ffi/` 的预算变成普通预算：条目里列了没有 `mod.rs` 的 `ffi/` 目录下的文件就失败。mi_wq 的 arm64 寄存器改写和私有 workqueue 前缀都留在其 `ffi/mod.rs` 中，不引入可复用的 kprobe API。</sub>

### Permanent modules · 永久模块

`permanent: true` declares a module that can never be unloaded, as a C module without
`module_exit`. lunar emits the module skeleton itself: everything the kernel's `module!` emits
except `cleanup_module`, its addressable static and the built-in exit function. `rmmod` then
fails with EBUSY and `/proc/modules` shows `[permanent]`. The type implements
`module::PermanentModule`, whose `init` receives a `module::Forever` token; the state it returns
is never dropped.<br>
<sub>`permanent: true` 声明一个永远不能卸载的模块，相当于没有 `module_exit` 的 C 模块。模块骨架由 lunar 自己生成：内核 `module!` 生成的东西都有，只少了 `cleanup_module`、它的 addressable 静态量和内建的 exit 函数。于是 `rmmod` 返回 EBUSY，`/proc/modules` 显示 `[permanent]`。模块类型实现 `module::PermanentModule`，其 `init` 收到一个 `module::Forever` 令牌；它返回的状态永远不会被丢弃。</sub>

```rust,ignore
lunar::module! {
    type: Qs,
    name: "os_cpu_qs",
    description: "Example",
    license: "GPL v2",
    permanent: true,
    modinfo: [built_with = "DDK"],
}

#[lunar::hook(android_vh_rwsem_read_wait_start, permanent)]
fn rwsem_read_wait_start(data: &State, sem: *mut lunar::bindings::rw_semaphore) {
    let _ = (data, sem);
}

impl lunar::module::PermanentModule for Qs {
    fn init(_module: &'static ThisModule, forever: lunar::module::Forever) -> Result<Self> {
        Ok(Qs { _wait: rwsem_read_wait_start::register_permanent(&STATE, forever)? })
    }
}
```

`vendor_hook::Permanent<H>` registers a normal hook with NULL C data, as C
`register_trace_android_vh_*(probe, NULL)`: the data goes into the hook's static slot once per
data pointer. Registering again with the same pointer succeeds; another pointer gets EBUSY.
The slot is never cleared. Drop calls `tracepoint_probe_unregister(.., NULL)`, ignores its
result and does not wait, as C does: only a permanent module has a `Forever` token, and its
probe code is freed only after a failed init, which waits for an RCU grace period first. The
binder and rwsem entries accept `permanent`.<br>
<sub>`vendor_hook::Permanent<H>` 以 NULL 的 C 数据注册普通钩子，相当于 C 的 `register_trace_android_vh_*(probe, NULL)`：数据按指针写进钩子的静态槽，每个指针只发布一次。用同一个指针再注册会成功，换一个指针返回 EBUSY；槽永远不清空。丢弃时调用 `tracepoint_probe_unregister(.., NULL)`，和 C 一样忽略返回值、不等待：只有永久模块拿得到 `Forever` 令牌，它的探针代码只会在 init 失败后释放，而释放前先等一个 RCU 宽限期。binder 和 rwsem 的条目接受 `permanent`。</sub>

`modinfo: [softdep = "..", built_with = ".."]` ends a type form of `module!` (also with
`restricted_hooks`) and adds `key=value` lines, `<name>.key=value` when built in.
`RestrictedModule::active()` (default `true`) returning `false` after init makes the final phase
register nothing and leave the module unpinned. `module::pin(module)` is
`__module_get(THIS_MODULE)` and has no unpin. `lunar::branch! { android16_6_12 => { .. }
android17_6_18 => { .. } }` keeps only the arm of the branch being built, for example the 6.12
hook `android_vh_record_rwsem_lock_starttime` against the 6.18 hook
`android_vh_rwsem_lock_released`. The catalogue also has `android_vh_cgroup_attach`,
`android_vh_is_fpsimd_save`, `android_rvh_sched_fork`, the binder hooks `android_vh_binder_preset`,
`android_vh_binder_transaction_init`, `android_vh_binder_set_priority`, `android_vh_binder_trans`,
`android_vh_binder_reply`, `android_vh_binder_proc_transaction`,
`android_vh_binder_proc_transaction_finish`, `android_vh_binder_wait_for_work`,
`android_vh_binder_alloc_new_buf_locked`, `android_vh_binder_restore_priority`,
`android_vh_free_oem_binder_struct` and `android_vh_binder_buffer_release` (with [binder](#binder)
views) and `android_vh_rwsem_read_wait_start`. The restore hook has one handler signature on both
branches: 6.12 also passes `current`, which the entry drops, and its NULL transaction (before a
looper thread waits for process work) arrives as `None`. `tests/rust/api` attaches all of them except
`android_vh_binder_preset` and `android_rvh_sched_fork`, whose module's `active()` returns false;
the QEMU section in
`tests/compare/rust/lunar_api` checks that the cgroup attach and FP/SIMD save probes run. No test
makes the binder and rwsem probes fire.<br>
<sub>`modinfo: [softdep = "..", built_with = ".."]` 写在 `module!` 带类型的形式最后（带 `restricted_hooks` 时也可以），增加 `key=value` 行，内建时为 `<name>.key=value`。init 之后 `RestrictedModule::active()`（默认 `true`）返回 `false` 时，最终阶段什么都不注册，也不固定模块。`module::pin(module)` 即 `__module_get(THIS_MODULE)`，没有对应的解除。`lunar::branch! { android16_6_12 => { .. } android17_6_18 => { .. } }` 只保留正在构建的分支那一臂，例如 6.12 的钩子 `android_vh_record_rwsem_lock_starttime` 和 6.18 的 `android_vh_rwsem_lock_released`。目录里还有 `android_vh_cgroup_attach`、`android_vh_is_fpsimd_save`、`android_rvh_sched_fork`、binder 钩子 `android_vh_binder_preset`、`android_vh_binder_transaction_init`、`android_vh_binder_set_priority`、`android_vh_binder_trans`、`android_vh_binder_reply`、`android_vh_binder_proc_transaction`、`android_vh_binder_proc_transaction_finish`、`android_vh_binder_wait_for_work`、`android_vh_binder_alloc_new_buf_locked`、`android_vh_binder_restore_priority`、`android_vh_free_oem_binder_struct`、`android_vh_binder_buffer_release`（参数是「binder」一节的视图）和 `android_vh_rwsem_read_wait_start`。restore 钩子在两个分支上是同一个处理函数签名：6.12 多传的 `current` 由条目丢掉，它传 NULL 事务的那次调用（looper 线程等进程任务之前）给 `None`。`tests/rust/api` 挂上了除 `android_vh_binder_preset` 和 `android_rvh_sched_fork` 以外的全部钩子（声明后者的模块 `active()` 返回 false）；`tests/compare/rust/lunar_api` 的 QEMU 段检查 cgroup attach 和 FP/SIMD 保存两个探针确实运行。binder 和 rwsem 的探针没有测试触发。</sub>

The scheduler-core rows of `src/sys/hooks/sched_core.rs` are declared, not attached, by
`tests/rust/api/lunar_api_final` on 6.12, except `android_rvh_tick_entry`, which
`tests/rust/vh/lunar_rvh` attaches on 6.12: it counts the ticks and the ticks whose `&RqLocked`
is not this CPU's runqueue, and the QEMU section in `tests/compare/rust/lunar_api` checks that
it ran with none of the latter.<br>
<sub>`src/sys/hooks/sched_core.rs` 的调度器核心条目在 6.12 上由 `tests/rust/api/lunar_api_final` 声明但不挂接，只有 `android_rvh_tick_entry` 由 `tests/rust/vh/lunar_rvh` 在 6.12 上挂接：它统计 tick 次数和 `&RqLocked` 不是本 CPU 运行队列的次数，`tests/compare/rust/lunar_api` 的 QEMU 段检查它运行过且后者为零。</sub>

## Formattable handlers and indexed sysfs tables · 可格式化的处理函数与索引式 sysfs 表

Callbacks are normal functions, where stable rustfmt can format them (edition 2021, 100
columns, default options; nightly-only import options are ignored on stable). The
attributes `#[lunar::hook]`, `#[lunar::export]`, `#[lunar::c_fn]` and
`#[lunar::ioctl_handler]` sit on such a function, and its body can hold any statements:<br>
<sub>回调是普通函数，以便稳定版 rustfmt 格式化（edition 2021、100 列、默认选项，稳定版会忽略仅 nightly 支持的导入选项）。`#[lunar::hook]`、`#[lunar::export]`、`#[lunar::c_fn]` 和 `#[lunar::ioctl_handler]` 都写在这样的函数上，函数体可以包含任意语句：</sub>

```rust,ignore
#[lunar::export(c_header, id = shim_add)]
fn lunar_shim_add(a: i32, b: i32) -> i32 {
    a + b
}
```

A hook handler must match the exact function-pointer type, including unit return, mutable
borrows and callback-local `Out<'_, T>` values. The native bridge still checks the C
iterator prototype, rejects required NULL arguments with WARN_ONCE, scopes borrows to
one call and emits the same kCFI records. `module!` registers restricted hooks
(`android_rvh_*`) in its final phase.<br>
<sub>钩子处理函数必须与函数指针类型完全一致，包括 unit 返回值、可变借用和回调局部的 `Out<'_, T>` 值。原生桥接仍会检查 C 迭代器原型，对必需参数为 NULL 的情况用 WARN_ONCE 告警并拒绝调用，将借用限制在单次调用内，并生成相同的 kCFI 记录。`module!` 在最后阶段注册受限钩子（`android_rvh_*`）。</sub>

```rust,ignore
#[lunar::hook(android_rvh_cpuinfo_c_show)]
fn cpuinfo_c_show(data: &State, seq: &lunar::hooks::SeqFile) {
    let _ = (data, seq);
}
```

A native export is a safe function. A legacy C bridge (`c_header`) can be a safe or an
unsafe function; an unsafe one keeps its C caller preconditions in ordinary Rust
documentation. Native exports retain the derived prototype's type assertion, local
lifetime scope, generated C wrappers, CRC/GPL/namespace checks and `.rodata..lunar_export`
records. Documentation goes on the function.
Generated legacy bridges use `#[inline(never)]` so LLVM folding retains their independently
checked DWARF signatures when a handler also needs its own address.
Handlers with `local_indirect!` records also use `#[inline(never)]` to keep each recorded
indirect call in its own function.<br>
<sub>原生导出是安全函数。旧版 C 桥接（`c_header`）可以是安全函数或 unsafe 函数，unsafe 函数仍在普通 Rust 文档中写明 C 调用方须满足的前置条件。原生导出仍保留推导出的原型的类型断言、局部生命周期范围、生成的 C 封装、CRC/GPL/命名空间检查和 `.rodata..lunar_export` 记录。文档写在函数上。生成的旧版桥接使用 `#[inline(never)]`，这样即使处理函数也需要自己的地址，LLVM 折叠仍会保留这些桥接各自独立检查过的 DWARF 签名。带 `local_indirect!` 记录的处理函数也使用 `#[inline(never)]`，使每个已记录的间接调用都留在各自的函数中。</sub>

```rust,ignore
#[lunar::ioctl_handler(entry = input_entry)]
fn INPUT(arg: lunar::miscdevice::UserArg) -> i32 {
    let _ = arg;
    0
}
```

`#[lunar::ioctl_handler]` checks `fn(UserArg) -> i32` and retains the C trampoline's named
kCFI record. The function becomes a static handler of the same name, here `INPUT`, for
registration. `entry = input_entry` names the same trampoline in Rust: `input_entry` has type
`unsafe extern "C" fn(*mut lunar::ffi::c_void) -> i32` and carries the same exported symbol
and kCFI record. Call it only where a C ioctl caller could call the trampoline, with the
same userspace pointer contract.
`local_indirect!` and `indirect_call!` already name functions and carry no body.
The build's module source check permits a nonempty inline body of `params!`, `module!` and
`module_version!` only when its tokens contain no semicolon and no nested opening brace. This
rejects statements, `if`/`match` blocks and closures with block bodies; the Rust compiler
checks expression syntax. It requires every lunar macro and attribute to be written by its full
path (`#[lunar::hook(..)]`, not an import or `#[hook(..)]`) and rejects a direct call of a
hidden macro such as `lunar::__export!`. It reads `#[lunar::hook]`, `#[lunar::export]`,
`#[lunar::c_fn]` and `#[lunar::ioctl_handler]` from the source; an attribute it cannot read is
an error, so put it on a plain function without generics, give each option once and write no
second lunar attribute. The check ignores comments and opaque
literals, and applies to every feature, `rust/lunar` included; only a `macro-style` entry in the
vendor's `allow/` skips a feature, and none needs one.<br>
<sub>`#[lunar::ioctl_handler]` 检查 `fn(UserArg) -> i32`，并保留 C 跳板的具名 kCFI 记录。函数成为同名的静态处理函数（这里是 `INPUT`），用于注册。`entry = input_entry` 为同一个跳板提供 Rust 名字：`input_entry` 的类型是 `unsafe extern "C" fn(*mut lunar::ffi::c_void) -> i32`，保留同一个导出符号和 kCFI 记录。它的调用条件与 C ioctl 调用者相同，用户空间指针的约定也相同。`local_indirect!` 和 `indirect_call!` 本来就指定具名函数，不带函数体。构建中的模块源码检查只允许 `params!`、`module!` 和 `module_version!` 的非空内联体中，token 既没有分号也没有嵌套左花括号。这会拒绝语句、`if`/`match` 块和带块体的闭包，表达式语法由 Rust 编译器检查。该检查要求每个 lunar 宏和属性都写完整路径（`#[lunar::hook(..)]`，不用导入，也不写 `#[hook(..)]`），并拒绝直接调用 `lunar::__export!` 这样的隐藏宏。它从源码读取 `#[lunar::hook]`、`#[lunar::export]`、`#[lunar::c_fn]` 和 `#[lunar::ioctl_handler]`；读不懂的属性是错误，所以要把它写在不带泛型的普通函数上，每个选项只写一次，也不写第二个 lunar 属性。检查忽略注释和不透明的字面量，对所有特性都生效，包括 `rust/lunar`；只有 vendor `allow/` 里的 `macro-style` 条目能跳过某个特性，目前没有特性需要。</sub>

When `rust/lunar` is selected, the build always installs
`include/lunar/optional_abi.h`: an empty generated slot unless one consumer supplies
it through `[integrate.headers]`. Two consumers remain an error. Both the C witnesses and
bindgen include it unconditionally, so dependency tracking observes a consumer appearing,
changing or disappearing in every ccache mode, with the usual compiler arguments.<br>
<sub>选中 `rust/lunar` 时，构建始终安装 `include/lunar/optional_abi.h`。若没有使用方通过 `[integrate.headers]` 提供该文件，就生成一个空的占位头文件。有两个使用方提供时仍会报错。C 侧验证代码和 bindgen 都无条件包含该文件，因此使用常规编译器参数时，依赖跟踪在每种 ccache 模式下都能检测到使用方新增、更改或移除该头文件。</sub>

```rust,ignore
lunar::sysfs! {
    DeviceAttrs: Data {
        show: show_value,
        store: store_value,
        temp_state {
            index: 0,
            perm: 0o664,
        },
        screen_state {
            index: 4,
            perm: 0o664,
            store: none,
        },
        boost {
            index: 5,
        },
    },
}
fn show_value(data: &Data, index: usize, output: &mut lunar::sysfs::SysfsBuf<'_>)
    -> Result<usize> { /* ... */ Ok(0) }
fn store_value(data: &Data, index: usize, input: &[u8])
    -> Result<usize> { /* ... */ Ok(input.len()) }
```

Write the data type after the group name or omit it for `()`. Rows preserve declaration
order and default to `0o644`. A row takes a permission name (`read_only`, `group_read`, ...)
or an octal literal such as `perm: 0o664`, which retains that mode independently of the
callbacks. A row can override a group callback or suppress it with `none`. The `index`
field makes the dispatcher pass an index to the callback. Use `dir` to select a group
subdirectory.<br>
<sub>在组名后写数据类型，省略时使用 `()`。各行保留声明顺序，默认权限为 `0o644`。行内 `perm` 写权限名字（`read_only`、`group_read` 等）或八进制字面量（如 `perm: 0o664`，保留该权限，权限与回调各自独立）。行内可以覆盖组的回调，或用 `none` 禁用回调。`index` 字段让分派器向回调传递索引。用 `dir` 指定组的子目录。</sub>

Bridge-only hooks use `#[lunar::hook(hook_name, symbol = id, bridge)]`; the function takes
the raw hook arguments, with no data parameter. The ABI data slot is ignored; no
`&Data` is created and no registration function is generated. C owns the
NULL registration and lifetime. `LUNAR_RUST_VH_TAIL_AS` additionally requires an
exact C prototype and emits a mandatory tail call for stack-sensitive callbacks.<br>
<sub>仅桥接钩子使用 `#[lunar::hook(hook_name, symbol = id, bridge)]`，函数收原始的钩子参数，没有 data 参数。ABI 数据槽会被忽略，不创建 `&Data`，也不生成注册函数。C 侧负责以 NULL 数据注册并管理生命周期。`LUNAR_RUST_VH_TAIL_AS` 还要求提供精确的 C 原型，并为对栈敏感的回调生成强制尾调用。</sub>

`pinned: &STATE` uses the same typed dispatcher as `Group`, with const mode/callback validation and
a permanent table initialized once before publication. C retains registration and
removal ownership; the module must remain live until callbacks drain. Optional
`report_length_verbatim: true` preserves bounded snprintf reports independently
of bytes copied. The full page is initialized before every show, and the final
report must fit both PAGE_SIZE and initialized bytes. `SysfsBuf::at` provides
bounded formatting and raw byte pieces; it never exposes a writable page pointer.
`RuntimeAttr<G>` attaches a retained runtime name and typed callback state to a
row of the same checked group. Pin before registration, retain through removal.<br>
<sub>`pinned: &STATE` 使用与 `Group` 相同的带类型分派器，在编译期校验权限模式和回调，并在发布前只初始化一次永久表。C 侧仍负责注册和移除，模块必须保持存活，直至所有回调退出。可选的 `report_length_verbatim: true` 会原样保留经过边界检查的 snprintf 返回长度，不受实际复制字节数影响。每次执行 show 前都会初始化整页，最终报告的长度既不能超过 PAGE_SIZE，也不能超过已初始化的字节数。`SysfsBuf::at` 提供有边界限制的格式化和原始字节片段，始终不暴露可写的页指针。`RuntimeAttr<G>` 将保留的运行时名称和带类型的回调状态附加到同一张经检查的组表中的一行。注册前固定，保留到移除完成。</sub>

### Source-declared trace events · 源码声明的跟踪事件

Put one `trace_system!` declaration and its `#[lunar::trace_event]` functions at file scope,
usually in `trace.rs`. The declarations are unconditional. The build generates
`<system>.gen.h` and `lunar_traces.gen.c` in the staged feature before Kbuild and adds
the Rust ABI assertions to the system's file. The feature needs one Rust root and one
composite object.<br>
<sub>在文件顶层写一个 `trace_system!` 声明和它的 `#[lunar::trace_event]` 函数，文件通常命名为 `trace.rs`。声明均为无条件声明。构建在 Kbuild 运行前生成暂存的 `<system>.gen.h` 和 `lunar_traces.gen.c`，并把 Rust ABI 断言放进 system 所在的文件。特性须只有一个 Rust 根和一个复合目标文件。</sub>

```rust,ignore
lunar::trace_system! {
    name: demo,
}

#[lunar::trace_event]
fn sample(#[c_type = "pid_t"] pid: i32, comm: &[u8; 16], message: &core::ffi::CStr) {
    "pid=%d comm=%s message=%s"
}
```

The attribute gives the emitter and its same-named module `pub(crate)` visibility.<br>
<sub>事件发射函数和它的同名模块都是 `pub(crate)`。</sub>

```rust,ignore
if trace::sample::enabled() {
    trace::sample(pid, &comm, message);
}
```

The parameters set the prototype order and, by default, the record layout. Use
`#[c_type = "..."]` to set the C type and `#[field = "..."]` to rename the field.
`#[lunar::trace_event(fields(...))]` lists the record fields in a different order, each once.
Fixed arrays require an exact byte-array borrow. Copies finish synchronously. Fixed char
arrays without a NUL terminator skip the event, so later `%s` formatting cannot read
beyond the array.<br>
<sub>参数顺序就是原型顺序，默认也决定记录布局。`#[c_type = "..."]` 指定 C 类型，`#[field = "..."]` 改字段名。`#[lunar::trace_event(fields(...))]` 可按另一顺序列出全部记录字段，每个恰好一次。定长数组需要完全匹配的字节数组借用，复制同步完成。定长 `char` 数组没有 NUL 终止符时会跳过事件，避免后续 `%s` 格式化越界读取。</sub>

A `&Cpumask` parameter records the first word of the mask, as `trace.h` files store
`cpumask_bits(mask)[0]`: an `unsigned long` field, or `unsigned int` with
`#[c_type = "unsigned int"]`. `Option<&Cpumask>` records 0 for `None`. A borrowed array of
another scalar type (`&[u32; N]`, `&[u16; N]`, `&[i32; N]`, `&[u64; N]` and the other integer
widths except `u8`) is an `__array` copied whole with `memcpy`; `#[c_type = ".."]` names its
element type (`"u32"`, `"unsigned int"`). Print its elements with constant indexes,
`__entry->hist[0]`. A `&core::ffi::CStr` is a dynamic `__string`.<br>
<sub>`&Cpumask` 参数记录掩码的第一个字，即 `trace.h` 里常写的 `cpumask_bits(mask)[0]`：字段为 `unsigned long`，写 `#[c_type = "unsigned int"]` 则为 `unsigned int`。`Option<&Cpumask>` 在 `None` 时记 0。其他标量类型的数组借用（`&[u32; N]`、`&[u16; N]`、`&[i32; N]`、`&[u64; N]` 以及除 `u8` 外的其他整数宽度）是用 `memcpy` 整体复制的 `__array`；`#[c_type = ".."]` 给出元素类型（`"u32"`、`"unsigned int"`）。打印元素时用常量下标，如 `__entry->hist[0]`。`&core::ffi::CStr` 是动态的 `__string`。</sub>

```rust,ignore
// C: TRACE_EVENT(sample_mask, TP_PROTO(const struct cpumask *mask, const u32 *hist),
//    ... __field(unsigned int, mask) __array(u32, hist, 2) ...
//    __entry->mask = cpumask_bits(mask)[0]; memcpy(__entry->hist, hist, sizeof(__entry->hist));
#[lunar::trace_event(print = r#""mask=0x%x hist=%u %u", __entry->mask, __entry->hist[0], __entry->hist[1]"#)]
fn sample_mask(#[c_type = "unsigned int"] mask: &Cpumask, hist: &[u32; 2]) {}
```

Several events that share one prototype, record and print are a class: name the class with
the function and list its events in `events(..)`. Each listed event gets its own emitter;
the class name itself defines no event. The build emits one `DECLARE_EVENT_CLASS`, named after
the first event, and one `DEFINE_EVENT` per event, so each event's tracefs `format` file is
that of the C class. Adjacent events with the same prototype, record and print share a class
in the generated C in any case.<br>
<sub>几个共用同一原型、记录和打印格式的事件构成一个事件类：函数名是类名，在 `events(..)` 中列出它的事件。每个列出的事件各有一个发射函数，类名本身不定义事件。构建生成一个以第一个事件命名的 `DECLARE_EVENT_CLASS`，并为每个事件生成一个 `DEFINE_EVENT`，因此每个事件的 tracefs `format` 文件与 C 事件类的相同。相邻且原型、记录和打印格式都相同的事件，在生成的 C 中总是共用一个类。</sub>

```rust,ignore
// C: DECLARE_EVENT_CLASS(mvp_task, ...); DEFINE_EVENT(mvp_task, mvp_pick_next, ...);
//    DEFINE_EVENT(mvp_task, mvp_preempt, ...);
#[lunar::trace_event(events(mvp_pick_next, mvp_preempt))]
fn mvp_task(#[c_type = "pid_t"] pid: i32, limit: u32) {
    "pid=%d limit=%u"
}
```

The body supplies the format string. The build adds arguments in record order and uses
`__get_str` for dynamic strings. An event with `#[lunar::trace_event(print = r#"..."#)]` supplies
the full `TP_printk` contents and has an empty body. Print expressions support record fields,
`__get_str`, string literals, and scalar conditionals. Integer and string conversions are
checked after C integer promotion, including signedness. Comments, line splicing, unsupported
escapes, pointer formats, arbitrary C expressions, and variable widths are rejected. An
explicit `#[fmt = "%x"]` on an `i32` parameter can retain a stock signedness interpretation.
The supported exceptions are `%x` and `%u` for `i32`, `%d` for `u32`, and `%u` for `bool`.
Each exception must apply to a direct field and be used by the format.<br>
<sub>函数体给出格式串，构建按记录顺序补充参数，动态字符串使用 `__get_str`。写 `#[lunar::trace_event(print = r#"..."#)]` 可提供完整的 `TP_printk` 内容，此时函数体为空。打印表达式可用记录字段、`__get_str`、字符串字面量和标量条件表达式。整数和字符串的格式转换在 C 整数提升后检查，包括有无符号。注释、续行、不支持的转义、指针格式、任意 C 表达式和可变宽度均不接受。给 `i32` 参数写 `#[fmt = "%x"]` 可保留原厂的有符号性解释。支持 `i32` 的 `%x` 和 `%u`、`u32` 的 `%d` 及 `bool` 的 `%u`。每条例外用于直接字段，且必须实际出现在格式中。</sub>

For a pointer parameter, write `#[c_type = "struct tag *"]` and one or more scalar reader
attributes, such as `#[field(pid: "pid_t" = member(view, pid))]`. Readers may use
`member(view, field)`, `bits(view[, field])`, or `nullable(view, pointer_field, leaf)`.
All readers use the parameter they annotate and contribute fields at its position in their
written order. Reader parameters have no `#[fmt]` or `#[field = "..."]` attributes. An argument of type
`Option<Pointer<..>>` or `Option<ConstPointer<..>>` passes `None` as NULL and takes only
`nullable(view, leaf)`, C `view ? view->leaf : -1`, for a leaf that the pointee lists in
`Pointee::NULLABLE_READERS` (`pid` for `task_struct`). Optional
`headers = ["header.h"]` follows the system name. Such arguments require `Pointer` or
`ConstPointer`. The unsafe `Pointee` contract binds the exact C struct spelling and a
bounded reader list; sealed adapters add const qualification. Macro const assertions
check C identity/const and generated const assertions check every reader. The C compiler
checks the same paths on the real C struct. Unsafe constructors belong in the FFI boundary.
Each allowed path must point to initialized storage. Keep that storage live and hold the
required locks for the synchronous call.
Scalars cannot be used with a C pointer annotation. This form preserves the original
raw prototypes and C trace-iterator kCFI hashes.<br>
<sub>指针参数写 `#[c_type = "struct tag *"]` 和一个或多个标量读取器属性，例如 `#[field(pid: "pid_t" = member(view, pid))]`。读取器可用 `member(view, field)`、`bits(view[, field])` 或 `nullable(view, pointer_field, leaf)`。读取器都使用其修饰的参数，按书写顺序在该参数的位置插入字段。带读取器的参数不写 `#[fmt]` 或 `#[field = "..."]`。类型为 `Option<Pointer<..>>` 或 `Option<ConstPointer<..>>` 的参数把 `None` 传成 NULL，只接受 `nullable(view, leaf)`，即 C 的 `view ? view->leaf : -1`，其叶字段须列在 pointee 的 `Pointee::NULLABLE_READERS` 中（`task_struct` 为 `pid`）。可选的 `headers = ["header.h"]` 放在系统名之后。这类参数需要 `Pointer` 或 `ConstPointer`。`Pointee` 的 unsafe 契约约束 C 结构体类型的准确写法和有界的读取器列表。密封适配器添加 const 限定。宏中的 const 断言检查 C 类型是否一致及其 const 限定，生成的 const 断言检查每个读取器。C 编译器在实际的 C 结构体上检查相同的访问路径。unsafe 构造函数应放在 FFI 边界中。每条允许访问的路径都要指向已初始化的存储。同步调用期间，存储必须有效，调用方须持有相应的锁。标量不能使用 C 指针标注。同一声明保留各自的 C 原型和 C 跟踪迭代器的 kCFI 哈希。</sub>

The generated C uses `CREATE_TRACE_POINTS` and `CREATE_RUST_TRACE_POINTS`. Rust declares
local tracepoint symbols and uses the kernel's public static-key macro directly, then
calls the generated `rust_do_trace_*` only when enabled. This works without adding vendor
names to kernel bindings. An outer `enabled()` avoids computing expensive arguments.
The emitter also checks the key. The disabled path needs no C helper call.<br>
<sub>生成的 C 代码使用 `CREATE_TRACE_POINTS` 和 `CREATE_RUST_TRACE_POINTS`。Rust 声明本地跟踪点符号，直接使用内核公开的静态键宏，只在跟踪点启用时调用生成的 `rust_do_trace_*`。这无需在内核绑定中添加厂商符号名。外层的 `enabled()` 可避免计算开销较大的参数。发射函数也会检查静态键。禁用路径无需调用 C 辅助函数。</sub>

FFI code emits an event that the feature's own C `trace.h` defines with
`lunar::c_trace!`, through the `rust_do_trace_<event>` bridge the build generates. The
block ends in the bridge call; the macro declares the event's `__tracepoint_<event>`, tests
its static key and runs the block only when the event is enabled, so a
disabled event computes no argument and calls no C function. With `CONFIG_LOCKDEP` the bridge
is always called, so that C keeps its RCU checks. The block is the caller's `unsafe`: it
vouches for the pointers it passes.<br>
<sub>FFI 代码用 `lunar::c_trace!` 发射特性自己的 C `trace.h` 定义的事件，经由构建生成的 `rust_do_trace_<event>` 桥接函数。代码块以桥接调用结尾；宏声明该事件的 `__tracepoint_<event>`，测试其静态键，只在事件启用时执行代码块，因此事件禁用时不计算参数，也不调用 C 函数。开启 `CONFIG_LOCKDEP` 时总会调用桥接函数，让 C 保留 RCU 检查。代码块是调用方的 `unsafe`：调用方要为传入的指针担保。</sub>

```rust,ignore
// C: trace_core_ctl_set_boost(refcount, ret);
// SAFETY: The original tracepoint consumes these scalars synchronously.
lunar::c_trace!(unsafe { c::rust_do_trace_core_ctl_set_boost(count, result) });
```

The scheduler macro bridges in `csrc/sched.c` are low-level unsafe bindings. Keep `task` and
`rq` live throughout the call. Use an in-range CPU number and follow the lock and IRQ
requirements. `ConstRef<T>`
preserves a const-qualified C address for callback-scoped FFI access without dereferencing
it. Features can keep private layout witnesses in their generated export translation
units to avoid consuming the optional shared ABI header slot.<br>
<sub>`csrc/sched.c` 中的调度器宏桥接是底层 unsafe 绑定。`task` 和 `rq` 在调用期间必须有效。调用方须使用范围内的 CPU 编号，并遵守锁和 IRQ 约定。`ConstRef<T>`保留带 const 限定的 C 地址，供 FFI 在回调范围内访问，本身不解引用该地址。使用方可以把私有布局见证放在各自生成的导出编译单元中，无需占用可选的 ABI 头文件槽位。</sub>
