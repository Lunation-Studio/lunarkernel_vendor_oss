# mm/memcomp

A storage engine behind the zram0 swap device that keeps, for each swap slot, a same-filled value or a compressed object in zsmalloc. The swap slot stays the token, so the swap core, the KMI and SwapTotal do not change. Off unless a profile selects it. It needs the zram host feature `mm/zram/zram`, which calls it for zram0 only; both build for android16-6.12 and android17-6.18.<br>
<sub>接在 zram0 swap 设备后面的存储引擎：每个 swap 槽位存一个同值页的值，或一个放在 zsmalloc 里的压缩对象。令牌仍是 swap 槽位，所以 swap 核心、KMI 和 SwapTotal 都不变。profile 不选就不编。它要 zram 宿主特性 `mm/zram/zram`，宿主只对 zram0 调它；两者都在 android16-6.12 和 android17-6.18 上编。</sub>

The idea and the sysfs nodes come from nakixii's [memcomp RFC](https://github.com/nakixii/memcomp).<br>
<sub>思路和 sysfs 节点来自 nakixii 的 [memcomp RFC](https://github.com/nakixii/memcomp)。</sub>

## Layout · 目录

- `main.rs`: the Rust object; it creates the sysfs files and attaches the memory cgroup offline hook when it loads.<br>
  <sub>`main.rs`：Rust 对象；加载时建 sysfs 文件、挂 memory cgroup 下线钩子。</sub>
- `debug.rs`, `ffi/debug.rs`: the test gates of the writeback and their debugfs files, only with the `debug` option (see Writeback).<br>
  <sub>`debug.rs`、`ffi/debug.rs`：回写的测试闸门和它们的 debugfs 文件，只在打开 `debug` 选项时编（见“回写”）。</sub>
- `direct.rs`, `ffi/direct.rs`: the direct swap paths, only with the `direct` option (see Direct swap paths): where a swap I/O lands, and the two hooks.<br>
  <sub>`direct.rs`、`ffi/direct.rs`：直通 swap 路径，只在打开 `direct` 选项时编（见“直通 swap 路径”）：一次 swap I/O 落在哪，以及两个钩子。</sub>
- `include/memcomp.h`: the calls that the zram host makes (`lunar_memcomp_*`) and those that the zram OEM layer makes (`lunar_memcomp_owner_stat()`, `lunar_memcomp_attach_disk()`, `lunar_memcomp_writeback()`, `lunar_memcomp_readback()`), installed as `<lunar/memcomp.h>`.<br>
  <sub>`include/memcomp.h`：zram 宿主调用的函数（`lunar_memcomp_*`），以及 zram OEM 层调用的函数（`lunar_memcomp_owner_stat()`、`lunar_memcomp_attach_disk()`、`lunar_memcomp_writeback()`、`lunar_memcomp_readback()`），装成 `<lunar/memcomp.h>`。</sub>
- `ffi/`: the kernel side: the `Env` over zram's pool and compression streams, the leaves, the one engine of zram0 and the functions behind `<lunar/memcomp.h>`; `ffi/kernel.c` holds the small C helpers.<br>
  <sub>`ffi/`：内核那一侧：基于 zram 池和压缩流的 `Env`、叶子、zram0 唯一的引擎、`<lunar/memcomp.h>` 背后的函数；`ffi/kernel.c` 放几个 C 小函数。</sub>
  - `ffi/engine/extent.rs`: the backing device that the zram OEM layer hands over, a word for each of its extents, and the extent writes and reads through `lunar::block::extent`.<br>
    <sub>`ffi/engine/extent.rs`：zram OEM 层交来的后备设备、每个段一个字，以及经 `lunar::block::extent` 的段写和段读。</sub>
- `engine.rs`, `engine/`: the rules, with no unsafe code and no kernel calls; the kernel side comes in through the `Env` and `Leaves` traits.<br>
  <sub>`engine.rs`、`engine/`：规则本身，没有 unsafe、不直接调内核；内核那一侧经 `Env` 和 `Leaves` trait 进来。</sub>
  - `meta.rs`, `slot.rs`: the 16-byte slot (handle and meta word), its lock bit and the delegated free: a free notification, which runs under a swap spinlock, sets a bit instead of waiting, and the lock holder takes the entry off in the same atomic update that clears it. A writeback marks the slot busy until it completes, so its completion can tell whether the slot changed meanwhile. The length field holds up to 8191 bytes, so the engine runs with 4 KiB pages only.<br>
    <sub>`meta.rs`、`slot.rs`：16 字节的槽（句柄 + 状态字）、锁位和委托释放：释放通知在 swap 的自旋锁里跑，不等锁，只置一位；持锁者在清这一位的同一次原子更新里把表项摘下。回写把槽标成忙，直到写完才清，所以写完时能判断槽有没有变过。长度字段最多 8191 字节，所以引擎只支持 4 KiB 页。</sub>
  - `table.rs`: two-level tables whose leaves stay until reset, made from a per-CPU spare or one allocation that may sleep but does no I/O and does not retry.<br>
    <sub>`table.rs`：两级表，叶子到 reset 才放；叶子取自每 CPU 备用叶，或一次可以睡、但不做 I/O 也不重试的分配。</sub>
  - `owner.rs`: owners, the engine's own ids for memory cgroups, with a reference count apart from their counters; an offline cgroup's owner is reported with its nearest online ancestor.<br>
    <sub>`owner.rs`：属主，引擎给 memory cgroup 编的自己的号，引用计数和统计分开；cgroup 下线后，它的属主计到最近的在线祖先名下。</sub>
  - `store.rs`, `load.rs`, `free.rs`, `pick.rs`: the paths. A store takes zram's two steps (allocate without sleeping inside the compression stream, else sleep and compress again).<br>
    <sub>`store.rs`、`load.rs`、`free.rs`、`pick.rs`：各条路径。存页照 zram 两步走（在压缩流里不睡地分配，不行就睡着分配再压一次）。</sub>
  - `gate.rs`: admission of backing-device I/O; the stop bit and the count are one word.<br>
    <sub>`gate.rs`：后备设备 I/O 的准入；停止位和计数是同一个字。</sub>
  - `extent.rs`, `writeback.rs`: the extent word (objects on the disk, references, owner) and the writeback, its completion and the readback (see Writeback).<br>
    <sub>`extent.rs`、`writeback.rs`：段字（盘上对象数、引用数、属主）和回写、回写完成、读回（见“回写”）。</sub>
  - `stats.rs`: the counters and the `Snapshot` the sysfs files print; it uses only `core`.<br>
    <sub>`stats.rs`：计数和 sysfs 文件打印的 `Snapshot`；只用 `core`。</sub>
  - `tests.rs`, `tests/`: the host tests over a fake kernel side, and `model.rs`, a small scheduler that runs the races of the protocols in every schedule with up to two preemptions. It is sequentially consistent: memory ordering is left to review.<br>
    <sub>`tests.rs`、`tests/`：在假内核环境上的主机测试，`model.rs` 是一个小调度器，把各协议的竞争在至多两次抢占的所有调度下跑一遍。它是顺序一致的：内存序靠复核。</sub>
- `nodes.rs`: the text of the sysfs files, with no kernel calls; `nodes/sysfs.rs` creates them, `nodes/source.rs` reads their numbers from the engine and `nodes/events.txt` lists the original `events` keys that the host tests check.<br>
  <sub>`nodes.rs`：sysfs 文件的文本，不调内核；`nodes/sysfs.rs` 建文件，`nodes/source.rs` 从引擎读它们的数，`nodes/events.txt` 列出主机测试对照的原版 `events` 键。</sub>

## Interface · 接口

`/sys/kernel/mm/memcompress/` (the directory of the production Pandora kernels) and `/sys/kernel/mm/memcomp/` (the directory of the open-source memcomp patches) hold the same three read-only (0444) files. They keep the original formats byte for byte, so tools written for either kernel read them unchanged. The module creates them when it loads; until zram0 is initialized they show an engine that is off (`enabled 0`).<br>
<sub>`/sys/kernel/mm/memcompress/`（潘多拉量产内核的目录）和 `/sys/kernel/mm/memcomp/`（memcomp 开源补丁的目录）里是同样的三个只读（0444）文件，格式逐字照原版，为哪一种内核写的工具都能直接读。模块加载时建这些文件；zram0 初始化前显示引擎未启用（`enabled 0`）。</sub>

- `stat`: `"%llu %llu %llu\n"`: the bytes stored before compression, the bytes after compression (both including pages written back to the backing device) and the bytes the zsmalloc pool takes.<br>
  <sub>`stat`：`"%llu %llu %llu\n"`：压缩前的存储字节、压缩后的字节（两项都含已回写到后备设备的页）、zsmalloc 池占用的字节。</sub>
- `compressor`: `"%s\n"`: the name of the compression algorithm in use, the selected algorithm of zram0's `comp_algorithm` without its brackets.<br>
  <sub>`compressor`：`"%s\n"`：当前压缩算法名，即 zram0 `comp_algorithm` 里选中的那个，不带方括号。</sub>
- `events`: 71 `key value` lines with the original's keys, order and value formats, listed in `nodes/events.txt`. Keys for parts that this engine does not have (memcomp's compression contexts, its token path, asynchronous stores and shmem) are always 0. A value is clamped to the range of its original format (`%u` or `%lld`).<br>
  <sub>`events`：71 行 `key value`，键名、顺序和数值格式照原版，列在 `nodes/events.txt`。本引擎没有的部分（memcomp 的压缩上下文、令牌路径、异步存储、shmem）对应的键恒为 0。数值按原格式（`%u` 或 `%lld`）的范围钳位。</sub>

| Key<br><sub>键</sub> | Value<br><sub>值</sub> |
| --- | --- |
| `enabled` | 1 once the engine is initialized, otherwise 0<br><sub>引擎初始化后为 1，否则为 0</sub> |
| `comp_ctx_count` | Compression streams<br><sub>压缩流个数</sub> |
| `compress_fail`, `incompressible` | Compression errors; pages stored uncompressed<br><sub>压缩出错次数；原样存储的页数</sub> |
| `zs_fast_fail`, `zs_retry`, `zs_retry_success`, `zs_retry_fail`, `zs_fail`, `zs_alloc_other_fail` | The two zsmalloc allocation attempts of a store<br><sub>一次存储里两次 zsmalloc 分配的结果</sub> |
| `zs_huge_class_size` | `zs_huge_class_size()` of the pool<br><sub>池的 `zs_huge_class_size()`</sub> |
| `raw_store`, `raw_pages` | Uncompressed stores; uncompressed pages now stored<br><sub>原样存储累计次数；当前原样存储的页数</sub> |
| `samefill_pages` | Same-filled pages now stored<br><sub>当前同值页数</sub> |
| `bg_store_*`, `direct_store_*`, `pageout_store_*` | Stores from kswapd, from direct reclaim and from other sources (memcg reclaim, `MADV_PAGEOUT`), `_ok` and `_fail`<br><sub>来自 kswapd、直接回收、其余来源（memcg 回收、`MADV_PAGEOUT`）的存储，分 `_ok` 和 `_fail`</sub> |
| `swapped_read_io`, `swapped_read_error`, `swapped_entries` | Reads from the backing device, their errors; entries now written back<br><sub>从后备设备读的次数、出错次数；当前已回写的项数</sub> |
| `swapoff_entries`, `swapoff_read_io`, `swapoff_fail` | The same during swapoff: reads by a process that swapoff marks while it unuses its pages (`set_current_oom_origin()`), so a swapoff of another swap device and a KSM unmerge, which sets the same mark, count too<br><sub>swapoff 期间的同类计数：swapoff 在收回页时给自己的进程打标记（`set_current_oom_origin()`），带这个标记的进程读的都算，所以另一个 swap 设备的 swapoff 和打同一个标记的 KSM 拆分也算进来</sub> |

## Direct swap paths · 直通 swap 路径

With the `direct` option (on by default; it needs `core/hooks`), the swap core's I/O to zram0 skips the block layer. A swap write calls the lunar hook `lunar_rvh_swap_write_direct`, which a patch adds to `swap_writepage_bdev_sync()` in `mm/page_io.c`: memcomp stores the whole folio there, all pages or none, and the stack bio is never submitted. A swap read calls `android_rvh_swap_read_folio_bdev_sync`: memcomp loads every page of the folio, marks it up to date and unlocks it. Both hooks check that the device is the zram0 the engine serves and leave every other I/O to the bio, so the swap core, the slots and the data stay the same.<br>
<sub>打开 `direct` 选项（默认开；要 `core/hooks`）后，swap 核心对 zram0 的读写不走块层。写 swap 时调 lunar 钩子 `lunar_rvh_swap_write_direct`（一个补丁把它加进 `mm/page_io.c` 的 `swap_writepage_bdev_sync()`）：memcomp 在这里存下整个 folio，要么全存要么不存，栈上的 bio 不再提交。读 swap 时调 `android_rvh_swap_read_folio_bdev_sync`：memcomp 读出 folio 的每一页，标成最新并解锁。两个钩子都先确认设备是引擎接管的 zram0，别的 I/O 一律留给 bio，所以 swap 核心、槽位和数据都不变。</sub>

- zram0's diskstats (`/proc/diskstats`, `/sys/block/zram0/stat`), the blkcg I/O accounting, swap's `swap_bio_charge` and what `submit_bio()` counts (vmstat `pgpgin` and `pgpgout`, the task's read bytes in `/proc/<pid>/io`) do not see these I/Os. The swap counters (`pswpin`, `pswpout`), the engine's counters and the host's `failed_reads` and `failed_writes` still do.<br>
  <sub>zram0 的 diskstats（`/proc/diskstats`、`/sys/block/zram0/stat`）、blkcg 的 I/O 记账、swap 的 `swap_bio_charge`，以及 `submit_bio()` 记的数（vmstat 的 `pgpgin`、`pgpgout`，`/proc/<pid>/io` 里任务的读字节）都看不到这些读写；swap 计数（`pswpin`、`pswpout`）、引擎自己的计数和宿主的 `failed_reads`、`failed_writes` 照常记。</sub>
- A failed write fails the folio as a bio error would (the folio stays dirty and the kernel logs a write error); a failed read leaves the folio not up to date and logs a read error.<br>
  <sub>写失败时和 bio 出错一样让这次写失败（folio 保持脏，内核打写错误）；读失败时 folio 不标最新，并打读错误。</sub>
- Both hooks are restricted: a handler cannot be detached, and a handler leaves alone a call that another one has already taken. memcomp attaches both as the last step of its init (the kernel log then says that zram0 swap reads and writes skip the block layer); if one cannot be attached, that direction stays on the bio path. The zram OEM layer does not attach the read hook when this option is on, so only one of them takes zram reads.<br>
  <sub>两个钩子都是受限钩子：处理函数挂上不能卸，别的处理函数已接下的调用不再碰。memcomp 在初始化最后一步挂上（内核日志随后打出 zram0 的 swap 读写不走块层）；哪个挂不上，那个方向就继续走 bio。打开这个选项时 zram OEM 层不挂读钩子，zram 的读只由一方接。</sub>

## Per memory cgroup numbers · 按内存 cgroup 的数

`lunar_memcomp_owner_stat(memcg, stat)` fills nine numbers for a memory cgroup: pages and bytes in memory, reads and freed bytes of objects in memory, and extents, pages, bytes, reads and freed bytes on the backing device. The zram OEM layer calls it; the zram host does not. It returns false and leaves `stat` alone while no engine serves zram0, and writes `stat` whole otherwise, so `stat` may be uninitialized. It does not sleep and may be called in any context; the engine it reads stays until the call returns. A memory cgroup costs a walk over the owner ids handed out; `NULL` gives the sums over all owners, the root cgroup's included, at the cost of a fixed number of reads. The numbers of an offline memory cgroup go to its nearest online ancestor only (its parent if that is online, not every ancestor), and an offline memory cgroup that is still read shows zeros.<br>
<sub>`lunar_memcomp_owner_stat(memcg, stat)` 给一个内存 cgroup 填九个数：内存里的页数和字节数、内存里对象的读次数和释放字节数，以及后备设备上的段数、页数、字节数、读次数和释放字节数。zram OEM 层调它，zram 宿主不调。没有引擎接管 zram0 时返回 false，不碰 `stat`；否则整个写入 `stat`，所以 `stat` 可以未初始化。不睡，任何上下文都能调；它读的引擎在调用返回前不会被释放。一个内存 cgroup 的开销是遍历已发出的属主号；`NULL` 给出所有属主（含根 cgroup）的总和，只读固定几个数。已下线内存 cgroup 的数只计到离它最近的在线祖先名下（父 cgroup 在线就是父，不是每一级祖先），仍被读的已下线内存 cgroup 显示 0。</sub>

## Writeback · 回写

With the `writeback` option (on by default; it needs a zram OEM layer, which android17-6.18 does not have yet, and the block, keyring and fscrypt options of `LUNAR_RUST_LUNAR_BLOCK_IO`, which it selects), the zram OEM layer can move the compressed objects of a memory cgroup to a backing device and back. Without it the three calls below still exist and do nothing.<br>
<sub>打开 `writeback` 选项（默认开；它要一个 zram OEM 层（android17-6.18 上还没有），以及 `LUNAR_RUST_LUNAR_BLOCK_IO` 依赖的块设备、keyring 和 fscrypt 选项，并选上该选项）后，zram OEM 层可以把一个内存 cgroup 的压缩对象挪到后备设备上，再挪回来。不开时下面三个函数仍在，什么也不做。</sub>

- `lunar_memcomp_attach_disk(zram, disk)`: the caller sets up a `lunar::block::extent::Disk` (device, size, key and cipher) in its own ioctl and hands it over at disksize; the engine takes its own reference, once per setup, and drops it at reset after the last I/O. The engine uses the disk's cipher as it is: software `xts(aes)`, or inline encryption, which is not verified off-device.<br>
  <sub>`lunar_memcomp_attach_disk(zram, disk)`：调用方在自己的 ioctl 里建好 `lunar::block::extent::Disk`（设备、大小、密钥和加密方式），设 disksize 时交过来；引擎自己拿一个引用，每次 setup 只收一次，reset 时等最后一个 I/O 结束后放掉。引擎照原样用盘的加密：软件 `xts(aes)`，或内联加密（后者没有在真机外验证过）。</sub>
- `lunar_memcomp_writeback(memcg, bytes, sync, stop, stop_bit, io)`: packs the oldest pool objects of the memory cgroup's own owner (not those of its offline descendants, so it may write less than asked) into 32 KiB extents, at most 512 objects each, and sends each extent; `sync` waits for it, otherwise it ends on the lunar write workqueue. Until a write completes its slots stay readable from the pool; a slot freed or stored meanwhile is not moved. At the start of each extent attempt while bytes remain (after the last extent and with nothing left to pick too, but not once the bytes are written), the call tests and clears bit `stop_bit` of `*stop` and stops there if it was set. It returns the bytes of objects written and sets `*io` to a whole extent per extent sent. One writeback per memory cgroup runs at a time.<br>
  <sub>`lunar_memcomp_writeback(memcg, bytes, sync, stop, stop_bit, io)`：把该内存 cgroup 自己属主（不含已下线后代，所以可能比要求的写得少）最老的池对象装进 32 KiB 的段，每段最多 512 个对象，逐段发出；`sync` 时等写完，否则在 lunar 写工作队列上收尾。写完之前这些槽仍从池里读；其间被释放或重写的槽不挪。只要还没写够，每次尝试一段之前（最后一段之后、已没有可挑的对象时也算，写够之后不算）测试并清掉 `*stop` 的第 `stop_bit` 位，置位就在这里停。返回写出的对象字节数，`*io` 按每发一段算一整段。同一内存 cgroup 同时只跑一个回写。</sub>
- `lunar_memcomp_readback(memcg, bytes)`: reads whole extents of the memory cgroup back, in batches of up to 32 extents per scan, and puts their objects into the pool with allocations that do not sleep; an object that gets no memory stays on the disk. Each batch goes on through the extent table from where the one before stopped, so a call reads each extent at most once and a batch that restores nothing does not end it while later extents remain. It returns a whole extent per extent read.<br>
  <sub>`lunar_memcomp_readback(memcg, bytes)`：成段读回该内存 cgroup 的对象，每次扫描最多一批 32 段，用不睡的分配放回池里；拿不到内存的对象留在盘上。每批从上一批停下的地方接着走段表，所以一次调用每段最多读一次，某批一个也没放回时，只要后面还有段就不结束。按每读一段算一整段返回。</sub>

A fault on a slot on the disk reads only the pages of its object and decompresses it into a page that is zeroed first, so a decompressor that accepts short output never leaves stale data in the page. Each extent has a word with the number of its objects on the disk, the number of references (the writer's, held until its completion has handled every object, and those of reads in flight) and its owner; the side whose update takes both numbers to zero gives the extent back, exactly once. Both calls enter the engine's gate inside an RCU read section and hold it for the whole call; a stopped gate ends a writeback at its next extent and a readback at its next extent read (dropping every extent it pinned), so reset does not wait for the rest. Reset unpublishes the engine, waits for a grace period, stops the gate, waits until every call and write has left it, takes every slot out while the extents still exist, then drops the disk.<br>
<sub>读盘上的槽时只读它所在的几页，解压到先清零的页里，所以接受短输出的解压器也不会在页里留下旧数据。每个段有一个字，记盘上对象数、引用数（写者的引用一直持有到写完处理完每个对象，以及在途读的引用）和属主；把两个数都减到零的那一方归还该段，只还一次。两个调用都在 RCU 读区里进入引擎的闸门，整个调用期间持有；闸门关上后，回写在下一段、读回在下一次读段之前结束（放掉它钉住的所有段），reset 不用等剩下的部分。reset 先撤下引擎、等一个宽限期、关闸门、等所有调用和写都离开，在段还在时摘掉所有槽，最后放掉盘。</sub>

The `debug` option (off by default, never on in a product build) adds `/sys/kernel/debug/memcomp/pack_delay_ms` and `done_delay_ms` (0600): delays in milliseconds, 0 (off) to 10000, that a writeback sleeps after it marks an extent's objects as moving and before it sends the extent, and that a write's completion sleeps before it handles its slots. Tests use them to widen race windows. They are the kernel's own `u32` files, because memcomp is built in, so they take any value; a value above 10000 acts as 10000.<br>
<sub>`debug` 选项（默认关，量产版本从不打开）加上 `/sys/kernel/debug/memcomp/pack_delay_ms` 和 `done_delay_ms`（0600）：0（关）到 10000 毫秒的延时，分别是回写把一段的对象标成移动中之后、发出该段之前睡的时间，和写完成处理槽之前睡的时间。测试用它们放大竞争窗口。memcomp 是内建的，所以它们用内核自带的 `u32` 文件，什么值都收；大于 10000 的值按 10000 算。</sub>

## Host tests · 主机测试

The engine modules and the node text build on the host with the standard library's test harness:<br>
<sub>引擎模块和节点文本能用标准库的测试框架在主机上编：</sub>

```sh
(cd mm/memcomp && echo 'mod engine;' | rustc --edition 2021 --test - -o /tmp/memcomp-tests)
/tmp/memcomp-tests
rustc --edition 2021 --test mm/memcomp/nodes.rs -o /tmp/memcomp-nodes
/tmp/memcomp-nodes
rustc --edition 2021 --test mm/memcomp/direct.rs -o /tmp/memcomp-direct
/tmp/memcomp-direct
```
