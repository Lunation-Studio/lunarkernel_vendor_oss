# backport/fs/erofs_fixes

Mainline EROFS fixes: extent and xattr sanity checks, ztailpacking and interlaced pclusters, managed cache and `sync_decompress` lifetime, LZ4 overlap handling. No on-disk format or mount option change. For android16-6.12 (r73) and android17-6.18 (r66). Off by default (`[preset] enable = false`): a profile turns it on by listing it and setting `CONFIG_LUNAR_BACKPORT_FS_EROFS_FIXES=y`. One patch per upstream commit, patch only, no object.<br>
<sub>主线 EROFS 修复涵盖区段和扩展属性的合法性检查、`ztailpacking` 和交错 pcluster、托管缓存和 `sync_decompress` 的生命周期，以及 LZ4 重叠处理。磁盘格式和挂载选项不变。适用于 android16-6.12（r73）和 android17-6.18（r66）。默认关闭（`[preset] enable = false`）。在 profile 中列出此特性并设置 `CONFIG_LUNAR_BACKPORT_FS_EROFS_FIXES=y` 即可启用。每个上游提交对应一个补丁，仅提供补丁，无目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>标题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [334c0e493c2a](https://git.kernel.org/torvalds/c/334c0e493c2a) | erofs: avoid reading more for fragment maps | yes<br><sub>是</sub> | — |
| [e13d315ae077](https://git.kernel.org/torvalds/c/e13d315ae077) | erofs: avoid infinite loops due to corrupted subpage compact indexes | yes<br><sub>是</sub> | — |
| [c23df30915f8](https://git.kernel.org/torvalds/c/c23df30915f8) | erofs: add GFP_NOIO in the bio completion if needed | yes<br><sub>是</sub> | — |
| [6a01f5478d20](https://git.kernel.org/torvalds/c/6a01f5478d20) | erofs: harden h_shared_count in erofs_init_inode_xattrs() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [a5242d37c83a](https://git.kernel.org/torvalds/c/a5242d37c83a) | erofs: error out obviously illegal extents in advance | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [27f2d085bd72](https://git.kernel.org/torvalds/c/27f2d085bd72) | erofs: fix EFSCORRUPTED on multi-algorithm images in z_erofs_map_sanity_check() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [d3386e17393b](https://git.kernel.org/torvalds/c/d3386e17393b) | erofs: relax sanity check for tail pclusters due to ztailpacking | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [1aee05e814d2](https://git.kernel.org/torvalds/c/1aee05e814d2) | erofs: fix use-after-free on sbi->sync_decompress | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [862427ebb81d](https://git.kernel.org/torvalds/c/862427ebb81d) | erofs: fix interlaced ztailpacking pclusters | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [82e664cf1219](https://git.kernel.org/torvalds/c/82e664cf1219) | erofs: disable LZ4 rolling decompression for now | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [135d84c66f85](https://git.kernel.org/torvalds/c/135d84c66f85) | erofs: add missing buf->off in erofs_bread() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [21e161de2dc6](https://git.kernel.org/torvalds/c/21e161de2dc6) | erofs: fix unsigned underflow in z_erofs_lz4_handle_overlap() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [649932fc3815](https://git.kernel.org/torvalds/c/649932fc3815) | erofs: fix managed cache race for unaligned extents | — | yes<br><sub>是</sub> |
| [6847d4d1a24a](https://git.kernel.org/torvalds/c/6847d4d1a24a) | erofs: guard on-disk algorithm IDs against Z_EROFS_COMPRESSION_MAX | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出上下文调整的补丁，都带有一行 `[lunar: …]` 标注。</sub>

- e13d315ae077 (6.12): Use z_logical_clusterbits and centralize the older lookback type check after loading while retaining ACK datalayout error handling.<br>
  <sub>e13d315ae077（6.12）使用 `z_logical_clusterbits`，加载后集中执行旧版的回溯类型检查，同时保留 ACK 的 `datalayout` 错误处理。</sub>
- 6a01f5478d20 (6.12): Release the initialized it.buf on corruption and retain the older xattr iterator and kmalloc_array allocation.<br>
  <sub>6a01f5478d20（6.12）检测到损坏时释放已初始化的 `it.buf`，保留旧版扩展属性迭代器和 `kmalloc_array` 分配方式。</sub>
- 6a01f5478d20 (6.18): Release the existing xattr iterator metabuf on the new error path.<br>
  <sub>6a01f5478d20（6.18）在新增的错误路径上释放现有扩展属性迭代器的 `metabuf`。</sub>
- a5242d37c83a (6.12): Add a private sanity helper for the legacy mapping path using FULL_MAPPED and PARTIAL_REF, excluding fragments, and leave the already-equivalent overlap code unchanged.<br>
  <sub>a5242d37c83a（6.12）为旧版映射路径添加内部合法性检查函数，使用 `FULL_MAPPED` 和 `PARTIAL_REF`，不检查片段，并保留原有的等效重叠处理代码。</sub>
- a5242d37c83a (6.18): Use ACK’s existing full-mapping flags and retain the LZ4 page-count guard for tail pclusters allowed by the follow-up fix.<br>
  <sub>a5242d37c83a（6.18）使用 ACK 现有的完整映射标志，对后续修复放行的尾部 pcluster 保留 LZ4 页数检查。</sub>
- d3386e17393b (6.12): Apply the EOF exception alongside the legacy FULL_MAPPED and PARTIAL_REF checks.<br>
  <sub>d3386e17393b（6.12）在旧版 `FULL_MAPPED` 和 `PARTIAL_REF` 检查中应用 EOF 例外。</sub>
- d3386e17393b (6.18): Keep the expanded full-mapping predicate for ACK’s existing flags.<br>
  <sub>d3386e17393b（6.18）保留适用于 ACK 现有标志的扩展版完整映射判定条件。</sub>
- 1aee05e814d2 (6.12): Use sbi->opt.sync_decompress and keep the optional worker declaration before statements while updating the strategy before queueing.<br>
  <sub>1aee05e814d2（6.12）使用 `sbi->opt.sync_decompress`，将可选的 `worker` 声明保留在执行语句之前，并在入队前更新策略。</sub>
- 1aee05e814d2 (6.18): Use ACK's opt.sync_decompress field and keep the conditional worker declaration before statements.<br>
  <sub>1aee05e814d2（6.18）使用 ACK 的 `opt.sync_decompress` 字段，并将按条件启用的 `worker` 声明保留在执行语句之前。</sub>
- 862427ebb81d (6.12): Exclude META tail clusters through the legacy afmt selection while retaining the integer decompressor return convention.<br>
  <sub>862427ebb81d（6.12）通过旧版 `afmt` 选择逻辑排除 `META` 尾部簇，并保留解压函数返回整数的约定。</sub>
- 82e664cf1219 (6.12): Keep all existing struct layouts and LZ4 configuration initialization for KMI compatibility. Adapt oneshot allocation to the legacy context. Free each bounce page once.<br>
  <sub>82e664cf1219（6.12）为兼容 KMI，保留所有现有结构体布局和 LZ4 配置初始化方式。`oneshot` 分配适配旧版上下文。每个中转页只释放一次。</sub>
- 82e664cf1219 (6.18): Preserve the existing LZ4 configuration structure and its initialization for KMI while disabling rolling-page reuse and simplifying cleanup.<br>
  <sub>82e664cf1219（6.18）为兼容 KMI，保留现有的 LZ4 配置结构体及其初始化方式，同时禁用滚动页复用并简化清理流程。</sub>
- 21e161de2dc6 (6.12): Use the decompression context's page counts in ACK's fallback condition.<br>
  <sub>21e161de2dc6（6.12）在 ACK 的回退条件中按解压上下文的页数判断是否回退。</sub>
- 21e161de2dc6 (6.18): Express the page-count guard in ACK’s existing fallback condition.<br>
  <sub>21e161de2dc6（6.18）在 ACK 现有的回退条件中加入页数检查。</sub>
- 6847d4d1a24a (6.18): Retain ACK's z_algorithmtype member name and layout and its EROFS_MAP_ENCODED sanity-check gate.<br>
  <sub>6847d4d1a24a（6.18）保留 ACK 的 `z_algorithmtype` 成员名称和布局，以及由 `EROFS_MAP_ENCODED` 控制的合法性检查。</sub>

## Checked and left out · 已检查但未纳入

- None.<br>
  <sub>无。</sub>

## Known differences · 已知差异

- 6.12 also carries 21e161de2dc6 (LZ4 in-place page-count guard), which the relaxed tail-pcluster check needs; the 6.18 series has it too.<br>
  <sub>6.12 也包含 21e161de2dc6（LZ4 原地解压的页数检查），放宽后的尾部 pcluster 检查依赖此补丁。6.18 系列也包含此补丁。</sub>
- 82e664cf1219 ("erofs: disable LZ4 rolling decompression for now"): fixes data corruption from in-place backward copies, but large pclusters with sparse requested output may use more temporary pages while decompressing (upstream example: 146 extra pages). Not measured on a device.<br>
  <sub>82e664cf1219（“erofs: disable LZ4 rolling decompression for now”）修复原地向后复制导致的数据损坏，但如果只请求输出大型 pcluster 中少量分散的数据，解压时可能占用更多临时页（上游样例多用了 146 页）。未在真机上测量。</sub>
- Corrupt extents, compact indexes and shared-xattr counts are rejected with `-EFSCORRUPTED` earlier than before.<br>
  <sub>损坏的区段、紧凑索引和共享扩展属性计数会比以前更早触发 `-EFSCORRUPTED`。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change; no on-disk format change.<br>
<sub>改动涉及的文件保留了所有厂商钩子调用点。结构体、导出符号、钩子原型和磁盘格式均未改动。</sub>
