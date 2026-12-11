# oems/xiaomi/mm/zram/extm: Compressed RAM Block Device · 压缩内存块设备

Xiaomi ExtM zram (idle levels, batched writeback, low compression ratio
tracking, per-memcg writeback control) built into the kernel together with
zsmalloc, replacing the stock zram and zsmalloc modules.<br>
<sub>小米 ExtM zram（空闲等级、批量回写、低压缩率跟踪、按 memcg 控制回写）与 zsmalloc一同内建到内核，顶替原厂的 zram 和 zsmalloc 模块。</sub>

## Interface · 接口

- `/sys/block/zram<N>/backing_dev`
- `/sys/block/zram<N>/writeback`
- `/sys/block/zram<N>/time_list`
- `/sys/block/zram<N>/low_compress_ratio`
- `/sys/kernel/debug/zram/zram<N>/block_state`
- `memory.anno_writeback_control`
- `memory.anno_writeback_protected`
