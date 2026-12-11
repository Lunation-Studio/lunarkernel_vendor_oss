# backport/mm/mm_fixes

Mainline fixes across the rest of mm. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>覆盖 mm 其余部分的主线修复。适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅包含补丁，无目标文件。</sub>

## Commits · 提交

Requires `backport/mm/mmap_miss_hit`: the 6.12 SIGBUS fix uses the
`filemap_map_folio_range(..., &rss)` context introduced by that series.
The relation applies to both supported branches; existing backport profiles
already select both features.<br>
<sub>依赖 `backport/mm/mmap_miss_hit`。6.12 的 SIGBUS 修复使用该系列引入的 `filemap_map_folio_range(..., &rss)` 上下文。两个受支持的分支都有这一依赖关系，现有回移 profile已选中这两项特性。</sub>

| Upstream<br><sub>上游</sub> | Subject<br><sub>标题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [9d926f10b7ff](https://git.kernel.org/torvalds/c/9d926f10b7ff) | filemap: filemap_read() should check that the offset is positive or zero | yes<br><sub>是</sub> | — |
| [44ff630170ed](https://git.kernel.org/torvalds/c/44ff630170ed) | mm/util: fix possible race condition in kstrdup() | yes<br><sub>是</sub> | — |
| [2420baa8e046](https://git.kernel.org/torvalds/c/2420baa8e046) | mm/slab: Allow cache creation to proceed even if sysfs registration fails | yes<br><sub>是</sub> | — |
| [3203b3ab0fcf](https://git.kernel.org/torvalds/c/3203b3ab0fcf) | mm/filemap: don't call folio_test_locked() without a reference in next_uptodate_folio() | yes<br><sub>是</sub> | — |
| [4ce718f39776](https://git.kernel.org/torvalds/c/4ce718f39776) | mm: fix div by zero in bdi_ratio_from_pages | yes<br><sub>是</sub> | — |
| [e92b6e7bb618](https://git.kernel.org/torvalds/c/e92b6e7bb618) | mm: use READ/WRITE_ONCE() for vma->vm_flags on migrate, mprotect | yes<br><sub>是</sub> | — |
| [3dc32adf9814](https://git.kernel.org/torvalds/c/3dc32adf9814) | maccess: fix strncpy_from_user_nofault() empty string handling | yes<br><sub>是</sub> | — |
| [594ec2ab389a](https://git.kernel.org/torvalds/c/594ec2ab389a) | mm: shmem: add missing shmem_unacct_size() in __shmem_file_setup() | yes<br><sub>是</sub> | — |
| [a5867a218d7c](https://git.kernel.org/torvalds/c/a5867a218d7c) | mm: mempool: fix wake-up edge case bug for zero-minimum pools | yes<br><sub>是</sub> | — |
| [a2152fef2902](https://git.kernel.org/torvalds/c/a2152fef2902) | mm: mempool: fix crash in mempool_free() for zero-minimum pools | yes<br><sub>是</sub> | — |
| [7c9580f44f90](https://git.kernel.org/torvalds/c/7c9580f44f90) | mm/filemap: fix logic around SIGBUS in filemap_map_pages() | yes<br><sub>是</sub> | — |
| [2d1e54aab6fd](https://git.kernel.org/torvalds/c/2d1e54aab6fd) | mm: abstract reading sysctl_max_map_count, and READ_ONCE() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [b480cbb07102](https://git.kernel.org/torvalds/c/b480cbb07102) | mm/page_alloc: don't increase highatomic reserve after pcp alloc | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [85668fda932a](https://git.kernel.org/torvalds/c/85668fda932a) | userfaultfd: verify VMA state across UFFDIO_COPY retry | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3d4f1a541600](https://git.kernel.org/torvalds/c/3d4f1a541600) | mm/page_alloc: fix deferred compaction accounting | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [a0a9f2180b90](https://git.kernel.org/torvalds/c/a0a9f2180b90) | mm: page_isolation: avoid calling folio_hstate() without hugetlb_lock | yes<br><sub>是</sub> | — |
| [878f41243c0d](https://git.kernel.org/torvalds/c/878f41243c0d) | mm: page_isolation: avoid unsafe folio reads while scanning compound pages | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [881adc51b29b](https://git.kernel.org/torvalds/c/881adc51b29b) | mm/percpu: honor GFP constraints when populating chunks | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [dec068de6dec](https://git.kernel.org/torvalds/c/dec068de6dec) | mm/vmalloc: honor GFP constraints in pcpu_get_vm_areas() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [17fcdd8699b2](https://git.kernel.org/torvalds/c/17fcdd8699b2) | mm/percpu: make cached pages lookup explicit | yes<br><sub>是</sub> | — |
| [8725ae13f0ca](https://git.kernel.org/torvalds/c/8725ae13f0ca) | mm/percpu: avoid IO/FS reclaim in backing allocations | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [31fd8876a344](https://git.kernel.org/torvalds/c/31fd8876a344) | tmpfs: zero unused folio tail for long symlinks | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [d7a8934c078c](https://git.kernel.org/torvalds/c/d7a8934c078c) | mm: fix mapping_seek_hole_data() overflow on last page | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [078e1a0fc41a](https://git.kernel.org/torvalds/c/078e1a0fc41a) | mm/gup: fix always draining LRU caches in collect_longterm_unpinnable_folios() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [b428f1966821](https://git.kernel.org/torvalds/c/b428f1966821) | mm: bdi: reset min_ratio after the sysfs attributes are gone | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [0c800435394a](https://git.kernel.org/torvalds/c/0c800435394a) | mm/shmem: preserve data in clean folios when splitting fails | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [a842a1f947da](https://git.kernel.org/torvalds/c/a842a1f947da) | mm/shmem: stop retrying folios that cannot be split | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [23f2a880c0b9](https://git.kernel.org/torvalds/c/23f2a880c0b9) | mm/shmem: discard whole new large folios on fallocate rollback | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [1ce20c28eafd](https://git.kernel.org/torvalds/c/1ce20c28eafd) | slab: handle pfmemalloc slabs properly with sheaves | — | yes<br><sub>是</sub> |
| [021ca6b670be](https://git.kernel.org/torvalds/c/021ca6b670be) | mm/slab: pass __GFP_NOWARN to refill_sheaf() if fallback is available | — | yes<br><sub>是</sub> |
| [9338b189be68](https://git.kernel.org/torvalds/c/9338b189be68) | mm/slub: prevent pfmemalloc objects from entering the barn | — | yes<br><sub>是</sub> |
| [d1450631619d](https://git.kernel.org/torvalds/c/d1450631619d) | mm/truncate: align truncation boundaries to mapping minimum folio order | — | yes<br><sub>是</sub> |
| [f47dee903b9f](https://git.kernel.org/torvalds/c/f47dee903b9f) | mm/truncate: look up the end-edge straddler by index | — | yes<br><sub>是</sub> |
| [ad2747979368](https://git.kernel.org/torvalds/c/ad2747979368) | mm/truncate: fix data loss when splitting straddling large folios fails | — | yes<br><sub>是</sub> |
| [f9be69fcacf0](https://git.kernel.org/torvalds/c/f9be69fcacf0) | mm/truncate: clarify return value of truncate_inode_partial_folio() | — | yes<br><sub>是</sub> |
| [f0d67b3d0a46](https://git.kernel.org/torvalds/c/f0d67b3d0a46) | mm/shmem: rescan after nonuniform folio splitting | — | yes<br><sub>是</sub> |

## Changes against upstream · 相对上游的改动

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是不止调整补丁上下文的补丁，都带有一行 `[lunar: …]` 标注。</sub>

- 7c9580f44f90 (6.12): Check each folio against ACK’s inclusive file_end and retain its mmap_miss accounting and vendor hooks.<br>
  <sub>7c9580f44f90（6.12）按 ACK 中包含端点的 file_end 检查每个 folio，保留 ACK 的 mmap_miss 计数和厂商钩子。</sub>
- 2d1e54aab6fd (6.12): Retain the public sysctl declaration, add a private READ_ONCE getter, and cover ACK’s older mmap and mremap checks without importing absent VMA tests.<br>
  <sub>2d1e54aab6fd（6.12）保留公开的 sysctl 声明，添加私有的 READ_ONCE 读取函数，并覆盖 ACK 中较旧的 mmap 和 mremap 检查，不引入该分支缺少的 VMA 测试。</sub>
- 2d1e54aab6fd (6.18): Use local READ_ONCE reads while retaining the public declaration, ACK map-count limits and hook, and existing VMA test shims.<br>
  <sub>2d1e54aab6fd（6.18）在各处直接用 READ_ONCE 读取，保留公开声明、ACK 的映射数量限制和钩子，以及现有 VMA 测试的兼容层。</sub>
- b480cbb07102 (6.12): Use a private rmqueue source flag to keep the reservation hook after page preparation, and preserve both PCP refill hooks and their vendor bypass.<br>
  <sub>b480cbb07102（6.12）用私有标志记录 rmqueue 的来源，使预留钩子仍在页面准备后调用，并保留两个 PCP 补充钩子及其厂商绕过机制。</sub>
- b480cbb07102 (6.18): Track buddy provenance privately and reserve after page preparation with the original flags to preserve vendor-hook timing and semantics, retaining both PCP hooks.<br>
  <sub>b480cbb07102（6.18）在内部记录页面是否来自伙伴分配器，在页面准备后用原有标志执行预留，保持厂商钩子的调用时机和语义，同时保留两个 PCP 钩子。</sub>
- 85668fda932a (6.12): Validate pinned file identity, effective page offset, vm_ops and UFFD/shared/hugetlb flags in ACK’s mfill_atomic retry loop with explicit cleanup on every exit.<br>
  <sub>85668fda932a（6.12）在 ACK 的 mfill_atomic 重试循环中校验被固定的文件是否为同一文件，并校验有效页偏移、vm_ops 和 UFFD、shared、hugetlb 标志，在每个退出点显式清理。</sub>
- 85668fda932a (6.18): Validate saved VMA type, UFFD/shared flags, pinned file and effective offset in the existing mfill_atomic retry loop with explicit reference cleanup.<br>
  <sub>85668fda932a（6.18）在现有 mfill_atomic 重试循环中校验已保存的 VMA 类型、UFFD 和 shared 标志、被固定的文件及有效偏移，并显式清理引用。</sub>
- 878f41243c0d (6.12): Use ACK’s existing MAX_FOLIO_NR_PAGES bound in has_unmovable_pages and preserve its non-LRU movable-page exemption.<br>
  <sub>878f41243c0d（6.12）在 has_unmovable_pages 中使用 ACK 现有的 MAX_FOLIO_NR_PAGES 上限，并继续对不在 LRU 上的可移动页作例外处理。</sub>
- 878f41243c0d (6.18): Apply the stable-order and PFN-based scan to has_unmovable_pages while preserving its page-return contract and movable-ops handling.<br>
  <sub>878f41243c0d（6.18）在 has_unmovable_pages 中基于稳定的 order 值和 PFN 扫描，保留其页面返回约定及对可移动页操作的处理。</sub>
- 881adc51b29b (6.12): Use private NOIO/NOFS scopes around ACK’s existing vmap_pages_range_noflush API instead of importing newer vmalloc APIs.<br>
  <sub>881adc51b29b（6.12）用私有的 NOIO 和 NOFS 作用域包住对 ACK 现有 vmap_pages_range_noflush API 的调用，无需引入较新的 vmalloc API。</sub>
- 881adc51b29b (6.18): Use existing NOIO/NOFS scope APIs around the unchanged vmap interface because this tree lacks the newer GFP scope and mapping signatures.<br>
  <sub>881adc51b29b（6.18）该源码树缺少较新的 GFP 作用域和映射签名，因此沿用 vmap 接口，用现有的 NOIO 和 NOFS 作用域 API 包住调用。</sub>
- dec068de6dec (6.12): Preserve the public pcpu_get_vm_areas interface with a private GFP-aware helper declared in mm/internal.h and scope ACK’s implicit KASAN allocations.<br>
  <sub>dec068de6dec（6.12）保留公开的 pcpu_get_vm_areas 接口，通过 mm/internal.h 声明的私有辅助函数处理 GFP 约束，并为 ACK 的隐式 KASAN 分配限定作用域。</sub>
- dec068de6dec (6.18): Keep the public pcpu_get_vm_areas signature and add a private GFP-aware helper declared in mm/internal.h, using the existing allocation APIs.<br>
  <sub>dec068de6dec（6.18）保留公开的 pcpu_get_vm_areas 签名，在 mm/internal.h 中声明一个处理 GFP 约束的私有辅助函数，并沿用现有分配 API。</sub>
- 078e1a0fc41a (6.12): Use ACK’s folio_test_large predicate for separate pincount storage because folio_has_pincount is unavailable.<br>
  <sub>078e1a0fc41a（6.12）由于没有 folio_has_pincount，用 ACK 的 folio_test_large 判断是否单独存储 pincount。</sub>
- f47dee903b9f (6.18): Retain the ACK try_folio_split_or_unmap helper so its split-result vendor hook remains at the same logical point.<br>
  <sub>f47dee903b9f（6.18）保留 ACK 的 try_folio_split_or_unmap 辅助函数，使处理拆分结果的厂商钩子仍在同一逻辑位置调用。</sub>
- ad2747979368 (6.18): Retain the ACK split/unmap helper and vendor split-result hook, cleancache invalidation, and existing folio-boundary expressions.<br>
  <sub>ad2747979368（6.18）保留 ACK 的拆分和解除映射辅助函数、处理拆分结果的厂商钩子、cleancache 失效处理以及现有的 folio 边界表达式。</sub>

## Checked and left out · 已核查的排除项

- 0fd66c343ce7 mm/fadvise: validate offset in generic_fadvise (r73): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>0fd66c343ce7 mm/fadvise: validate offset in generic_fadvise（r73）会改变用户可见的结果，因此改在 `backport/mm/uabi_fixes` 中回移（默认关闭）。</sub>
- 0fd66c343ce7 mm/fadvise: validate offset in generic_fadvise (r66): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>0fd66c343ce7 mm/fadvise: validate offset in generic_fadvise（r66）会改变用户可见的结果，因此改在 `backport/mm/uabi_fixes` 中回移（默认关闭）。</sub>
- 3f8968e9cbf9 mm/rmap: initialize nr_pages to 1 at loop start in try_to_unmap_one (r66, skipped-present): Already present at mm/rmap.c:1913: nr_pages = 1 at the start of every page_vma_mapped_walk iteration. ACK commit a013bc155348a657dd363f5d699da276fd5af11c carries the identical two-line fix.<br>
  <sub>3f8968e9cbf9 mm/rmap: initialize nr_pages to 1 at loop start in try_to_unmap_one（r66，skipped-present）已存在于 mm/rmap.c:1913，每次 page_vma_mapped_walk 迭代开始时都会设置 nr_pages = 1。ACK 提交 a013bc155348a657dd363f5d699da276fd5af11c 包含完全相同的两行修复。</sub>

## Known differences · 已知差异

- b480cbb07102 (both trees): ACK calls `android_vh_reserve_highatomic_bypass` inside `reserve_highatomic_pageblock()`. The patch skips growing the highatomic reserve after a PCP allocation, so those allocations skip the hook too. The hook can only stop a reservation, so the result is the same as a vendor bypass, but a module that counts the calls sees fewer. The tested stock modules use `android_vh_unreserve_highatomic_bypass`, which the patch leaves unchanged.<br>
  <sub>b480cbb07102（两个源码树）中，ACK 在 `reserve_highatomic_pageblock()` 内调用 `android_vh_reserve_highatomic_bypass`。补丁在 PCP 分配后跳过 highatomic 预留，也就跳过了该钩子。该钩子只能阻止预留，因此结果与厂商绕过预留相同，但统计调用次数的模块会看到次数减少。测试用的原厂模块使用 `android_vh_unreserve_highatomic_bypass`，补丁没有改动这个钩子。</sub>
- 23f2a880c0b9 is applied after f0d67b3d0a46 on 6.18 (upstream order is before it); the two touch different lines.<br>
  <sub>在 6.18 上，23f2a880c0b9 在 f0d67b3d0a46 之后应用（上游顺序是在其之前），两者修改的行不同。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动涉及的文件没有丢失任何厂商钩子的调用点，结构体、导出符号和钩子原型均无改动。</sub>
