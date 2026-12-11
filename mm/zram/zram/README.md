# mm/zram/zram: zram and zsmalloc · zram 与 zsmalloc

The 6.12 zram driver and the v7.3 zsmalloc, for android16-6.12 and android17-6.18, built into the
kernel in place of the stock zram and zsmalloc modules, with Joonsoo Kim's zram dedup, the lz4l
and zstdl compressors and an arm64 NEON lz4 decoder. One OEM layer can plug into it through `<lunar/zram_oem_hooks.h>`, and other
features use its pool and compression streams through `<lunar/zram.h>`.<br>
<sub>6.12 的 zram 驱动和 v7.3 的 zsmalloc，用于 android16-6.12 和 android17-6.18，内建进内核，顶替原厂的 zram 和 zsmalloc 模块；带 Joonsoo Kim 的 zram 去重、lz4l 和 zstdl 压缩器，以及 arm64 NEON 的 lz4 解码。一个 OEM 层可以通过 `<lunar/zram_oem_hooks.h>` 接进来，其他特性通过 `<lunar/zram.h>` 使用它的内存池和压缩流。</sub>

## Interface · 接口

- `/sys/block/zram<N>/algorithm_params`
- `/sys/block/zram<N>/use_dedup`
- `/sys/module/zram/parameters/lz4_neon`
- `/sys/module/zram/parameters/zstdl_level`
- `/sys/module/zram/parameters/zstdl_private`
- `/sys/kernel/debug/zram/zram<N>/block_state`
- `/sys/kernel/debug/zsmalloc/<pool>/classes`

The other files are those of upstream zram.<br>
<sub>其余文件和上游 zram 相同。</sub>

## OEM layer · OEM 层

With `oem_hooks` the host calls the functions of `zram_oem_hooks.h` at module init and exit,
device setup and reset, and when a slot is stored, recompressed, freed or read; upstream writeback
and recompression skip the slots that the layer reports busy. The layer owns `oem_slot_bits` bits
of every slot's flags and `oem_dev_reserve` bytes of each device. With `oem_zs_malloc` it exports
`zs_malloc()` in the form its stock modules were built against, and the host leaves the GKI export
out.<br>
<sub>打开 `oem_hooks` 后，宿主在模块初始化和退出、设备建立和重置、槽写入、重压、释放和读取时调用 `zram_oem_hooks.h` 里的函数；上游回写和重压会跳过 OEM 层报告为忙的槽。OEM 层占用每个槽 flags 中的 `oem_slot_bits` 位和每个设备的 `oem_dev_reserve` 字节。打开 `oem_zs_malloc` 后，由 OEM 层按其原厂模块编译时的形式导出 `zs_malloc()`，宿主不再导出 GKI 版本。</sub>

## With memcomp · 有 memcomp 时

When the image has `mm/memcomp` and it takes a device (zram0, with 4 KiB pages), the host allocates no slot table and no dedup table for that device: stores, reads, frees and `mm_stat` / `debug_stat` go to the engine, the OEM layer's meta hooks still run, and its slot hooks are never called. Device files that act on the host's slots behave as follows; the others are unchanged (`use_dedup` and `writeback_limit*` are stored, `compact` and `mem_limit` act on the shared pool).<br>
<sub>镜像带 `mm/memcomp` 且它接管一个设备（zram0，4 KiB 页）时，宿主不给该设备分配槽位表和去重表：写入、读取、释放和 `mm_stat` / `debug_stat` 都交给引擎；OEM 层的 meta 钩子照常调用，槽位钩子从不调用。作用于宿主槽位的设备文件行为如下；其余不变（`use_dedup`、`writeback_limit*` 照存，`compact`、`mem_limit` 作用于共用的池）。</sub>

| File<br><sub>文件</sub> | On a memcomp device<br><sub>memcomp 设备上</sub> |
| --- | --- |
| `idle` | Accepted; marks nothing (the engine keeps its own ages)<br><sub>接受写入，但什么也不标（引擎自己记年龄）</sub> |
| `writeback`, `recompress` | Fail with `EOPNOTSUPP`<br><sub>返回 `EOPNOTSUPP`</sub> |
| debugfs `block_state` | Empty<br><sub>为空</sub> |

## On android17-6.18 · 在 android17-6.18 上

zsmalloc marks its pages with the page type and movable ops of v7.3 there, as the stock 6.18 zsmalloc does. `comp_algorithm` lists and takes only the compressors with a library backend (`lzo`, `lzo-rle`, `lz4`, `zstd`, `lz4l`, `zstdl`, as the options select them): 6.18 has no synchronous `crypto_comp` interface, through which 6.12 also takes the other compressors of the crypto API. The host exports the zsmalloc functions of 6.12 there too (`zs_malloc()` with 6.18's node argument), so a vendor module that calls 6.18's `zs_obj_read_begin()`, `zs_obj_read_end()` or `zs_obj_write()` does not load. No OEM layer exists for 6.18 yet.<br>
<sub>在 6.18 上，zsmalloc 和原厂 6.18 的 zsmalloc 一样，按 v7.3 的页类型和可移动操作标记它的页。`comp_algorithm` 只列出、只接受有库后端的压缩器（`lzo`、`lzo-rle`、`lz4`、`zstd`、`lz4l`、`zstdl`，按选项选上的为准）：6.18 没有同步的 `crypto_comp` 接口，6.12 还能通过它用加密 API 的其他压缩器。宿主在 6.18 上导出的也是 6.12 的 zsmalloc 函数（`zs_malloc()` 带 6.18 的节点参数），所以调用 6.18 的 `zs_obj_read_begin()`、`zs_obj_read_end()` 或 `zs_obj_write()` 的 vendor 模块加载不了。6.18 上还没有 OEM 层。</sub>

## Upstream fixes · 上游修复

`zram_drv.c` is a copy of the 6.12 zram driver. When a zram fix lands upstream, port it here as
well as to `backport/mm/zram_fixes`.<br>
<sub>`zram_drv.c` 是 6.12 zram 驱动的副本。上游合入 zram 修复时，除了 `backport/mm/zram_fixes`，也要移植到这里。</sub>
