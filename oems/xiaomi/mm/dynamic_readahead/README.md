# oems/xiaomi/mm/dynamic_readahead: Xiaomi dynamic readahead (Rust) · 小米动态预读（Rust）

The dynamic_readahead module of the Xiaomi stock android16-6.12 firmware
uses Rust and the lunar crate: smaller readahead and mmap
readaround windows for background tasks when memory is low, no large folios in
ext4/f2fs/erofs readahead, and per-app fault-around. Built in, it replaces the
stock module.<br>
<sub>小米原厂 android16-6.12 固件的 dynamic_readahead 模块由 Rust 和 lunar crate 实现。内存不足时缩小后台任务的预读窗口和 mmap 环绕预读窗口。ext4/f2fs/erofs 预读不使用大 folio，并支持按应用设置缺页时的邻页映射范围。内建时替换原厂模块。</sub>

## Interface · 接口

- `/sys/module/dynamic_readahead/parameters/enable`
- `/sys/module/dynamic_readahead/parameters/ra_close_large_folio_enable`
- `/sys/module/dynamic_readahead/parameters/fault_around`
