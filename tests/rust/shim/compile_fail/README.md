These are negative compilation fixtures, excluded from the sample's build objects.
The kept kernel trees do not provide a rustdoc test target for the lunar crate, so
Segment A uses a separate Kbuild check script, `compile-fail.sh`, kept with the QEMU test tooling outside this repository:<br>
<sub>这些夹具用于验证编译失败，不纳入样例的构建对象。保留的内核树没有为 lunar crate 提供 rustdoc 测试目标，因此 A 段用单独的 Kbuild 检查脚本 `compile-fail.sh`（与 QEMU 测试工具放在一起，不在本仓库内）执行：</sub>

```
sh compile-fail.sh WORK KMAKE [VENDOR]
```

`WORK` is a kept work directory containing `src`, `out`, and `mod`. `KMAKE` is the
incremental make wrapper for that tree (its `make` subcommand must forward arbitrary
make arguments). The script first compiles a positive control, then requires the
parent lifetime, non-Sync data, and write bound snippets to fail for the expected
Rust error. It writes logs under its own temporary module directory and prints it;
it does not modify kernel crates or the sample.<br>
<sub>`WORK` 是保留的工作目录，包含 `src`、`out` 和 `mod`。`KMAKE` 是该内核树的增量 make 封装（其 `make` 子命令必须能转发任意 make 参数）。脚本先编译一个正向对照用例，再检查父对象生命周期、非 Sync 数据和写入约束的代码片段是否都因预期的 Rust 错误而编译失败。脚本将日志写入自己的临时模块目录，并打印该目录的路径。脚本不会修改内核 crate 或样例。</sub>

The `export_var!` controls include the matching declaration in `lunar_shim`, whose C
storage the build generates, and two mismatched pairs, `export_wrong_width.rs` and
`export_bool_int.rs`. The build would generate matching storage, so the script defines
`shim_bad_storage` itself with `LUNAR_RUST_EXPORT_VAR_GPL(bool, shim_bad_storage, 0)`;
the pairs must fail at modpost with the expected undefined type marker. Their Rust
accessors are intentionally unused to verify that `#[used]` keeps the check alive. Marker
objects stay private to the defining module. `export_legacy_id.rs` and
`export_gpl_false.rs` must fail in the macro with ``unknown export_var! key `id` `` and
``` `gpl` takes `true`; omit it for `false` ```. No Rust root reaches these files, so the
build reads no export from them.<br>
<sub>`export_var!` 测试包括 `lunar_shim` 中匹配的声明（其 C 存储由构建生成），以及两组不匹配的夹具 `export_wrong_width.rs` 和 `export_bool_int.rs`。构建会生成匹配的存储，所以脚本自己用 `LUNAR_RUST_EXPORT_VAR_GPL(bool, shim_bad_storage, 0)` 定义 `shim_bad_storage`；这两组夹具都必须在 modpost 阶段失败，并报出预期的类型标记未定义错误。Rust 代码片段刻意不使用访问器，以验证 `#[used]` 仍会保留检查。标记对象仅在定义它们的模块内可见。`export_legacy_id.rs` 和 `export_gpl_false.rs` 必须在宏里失败，分别报 ``unknown export_var! key `id` `` 和 ``` `gpl` takes `true`; omit it for `false` ```。没有 Rust 根能到达这些文件，构建不从中读取导出。</sub>

The four C parameter-view negatives have been retired. The new `lunar::params!`
parser fixtures use the [Rust API fixture runner](../../compile_fail/README.md).<br>
<sub>四个 C 参数视图负向夹具已移除。新的 `lunar::params!` 解析器夹具使用 [Rust API 夹具运行器](../../compile_fail/README.md)。</sub>
