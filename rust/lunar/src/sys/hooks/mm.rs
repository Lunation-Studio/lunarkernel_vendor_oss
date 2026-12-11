// SPDX-License-Identifier: GPL-2.0

//! Audited mm hook table. All entries support r73, r75 and r66.

/// Dispatches mm table entries to native Rust probes.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_mm {
    // r73 mm/page_alloc.c:3900; r75/r66:4222. mark is a local in get_page_from_freelist;
    // r73:3899 and r75:4221 assign mark before the call; the output is initialized.
    // No other CPU or tracepoint probe runs concurrently on this stack location.
    (android_vh_get_page_wmark, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $flags:ident, $mark:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_get_page_wmark as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_get_page_wmark; tracepoint: __tracepoint_android_vh_get_page_wmark;
            raw: ($flags: $crate::ffi::c_uint, $mark: *mut $crate::ffi::c_ulong);
            safe: ($flags: $crate::ffi::c_uint, $mark: &mut $crate::ffi::c_ulong);
            valid: !$mark.is_null();
            convert: ($flags, &mut *$mark); body: $body
        }
    };
    // r73 mm/readahead.c:604; r75/r66:608. max_page is the stack-local max_pages.
    // Initialized at r73:595,602 / r75:599,606 before the hook at :604 / :608.
    // The readahead caller keeps the control and its file/mapping/inode/superblock live;
    // shared ra_pages is sampled in C READ_ONCE, never borrowed as an ordinary integer.
    (android_vh_ra_tuning_max_page, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ractl:ident, $max_page:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_ra_tuning_max_page as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_ra_tuning_max_page; tracepoint: __tracepoint_android_vh_ra_tuning_max_page;
            raw: ($ractl: *mut $crate::bindings::readahead_control, $max_page: *mut $crate::ffi::c_ulong);
            safe: ($ractl: &$crate::mm::ReadaheadControl, $max_page: &mut $crate::ffi::c_ulong);
            valid: !$ractl.is_null() && !$max_page.is_null();
            convert: ($crate::mm::ReadaheadControl::from_raw($ractl), &mut *$max_page); body: $body
        }
    };
    // r73 mm/filemap.c:3396; r75/r66:3412, do_sync_mmap_readahead after file pinning.
    // start/size/async_size point into shared file->f_ra; concurrent faults may write them.
    // Never make Rust references to these outputs. Readaround retains raw addresses only;
    // its store uses the exact three C stores, with no added lock or atomicity promise.
    (android_vh_tune_mmap_readaround, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ra_pages:ident, $pgoff:ident, $window:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_tune_mmap_readaround as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_tune_mmap_readaround; tracepoint: __tracepoint_android_vh_tune_mmap_readaround;
            raw: ($ra_pages: $crate::ffi::c_uint, $pgoff: $crate::ffi::c_ulong, raw_start: *mut $crate::ffi::c_ulong, raw_size: *mut $crate::ffi::c_uint, raw_async: *mut $crate::ffi::c_uint);
            safe: ($ra_pages: $crate::ffi::c_uint, $pgoff: $crate::ffi::c_ulong, $window: $crate::mm::Readaround<'_>);
            valid: !raw_start.is_null() && !raw_size.is_null() && !raw_async.is_null();
            convert: ($ra_pages, $pgoff, $crate::mm::Readaround::from_raw(raw_start, raw_size, raw_async)); body: $body
        }
    };
    // r73 mm/readahead.c:524; r75/r66:528. gfp and bypass are distinct stack locals.
    // Both initialized before the call: r73:513,516 / r75:518,520.
    // ractl and shared ra remain live under the readahead caller's file/mapping lifetime.
    // The legacy callback explicitly accepts NULL ractl (also tested by dra_harness).
    // FileRaState is Opaque: clearing its shared order uses C, without a Rust field reference.
    (android_vh_page_cache_ra_order_bypass, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ractl:ident, $ra:ident, $new_order:ident, $gfp:ident, $bypass:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_page_cache_ra_order_bypass as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_page_cache_ra_order_bypass; tracepoint: __tracepoint_android_vh_page_cache_ra_order_bypass;
            raw: ($ractl: *mut $crate::bindings::readahead_control, $ra: *mut $crate::bindings::file_ra_state, $new_order: $crate::ffi::c_int, $gfp: *mut $crate::bindings::gfp_t, $bypass: *mut bool);
            safe: ($ractl: Option<&$crate::mm::ReadaheadControl>, $ra: &$crate::mm::FileRaState, $new_order: $crate::ffi::c_int, $gfp: &mut $crate::bindings::gfp_t, $bypass: &mut bool);
            valid: !$ra.is_null() && !$gfp.is_null() && !$bypass.is_null();
            convert: (if $ractl.is_null() { None } else { Some($crate::mm::ReadaheadControl::from_raw($ractl)) }, $crate::mm::FileRaState::from_raw($ra), $new_order, &mut *$gfp, &mut *$bypass); body: $body
        }
    };
    // r73 mm/memory.c:5346; r75:5736; r66: same do_read_fault call (see audit evidence).
    // A non-NULL vmf remains live in the fault caller. The decision can depend on current
    // alone: the existing dra_harness passes NULL, so preserve that nullable context.
    // should_around is initialized true at r73:5338 / r75:5728 before :5346 / :5736.
    // It is that caller's exclusive stack-local bool. No VmFault fields are exposed.
    (android_vh_should_fault_around, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $vmf:ident, $should_around:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_should_fault_around as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_should_fault_around; tracepoint: __tracepoint_android_vh_should_fault_around;
            raw: ($vmf: *mut $crate::bindings::vm_fault, $should_around: *mut bool);
            safe: ($vmf: Option<&$crate::mm::VmFault>, $should_around: &mut bool);
            valid: !$should_around.is_null();
            convert: (if $vmf.is_null() { None } else { Some($crate::mm::VmFault::from_raw($vmf)) }, &mut *$should_around); body: $body
        }
    };
    // r73 mm/memcontrol.c:3728; r75/r66:3946. The first statement of mem_cgroup_css_offline():
    // kill_css() set CSS_DYING before an RCU grace period that ended before this offline
    // callback, which runs under cgroup_mutex with the css held; memcg is
    // mem_cgroup_from_css(css).
    (android_vh_mem_cgroup_css_offline, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $css:ident, $memcg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the css and the cgroup pass through unchanged as raw pointers.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_mem_cgroup_css_offline as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_mem_cgroup_css_offline; tracepoint: __tracepoint_android_vh_mem_cgroup_css_offline;
            raw: ($css: *mut $crate::bindings::cgroup_subsys_state, $memcg: *mut $crate::bindings::mem_cgroup);
            safe: ($css: *mut $crate::bindings::cgroup_subsys_state, $memcg: *mut $crate::bindings::mem_cgroup);
            valid: true; convert: ($css, $memcg); body: $body
        }
    };
    // r73 mm/memcontrol.c:3620; r75:3836. The last step of a successful mem_cgroup_alloc():
    // the css reference count is not set up yet, so only the address passes, as raw pointer.
    (android_vh_mem_cgroup_alloc, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $memcg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the cgroup passes through unchanged as a raw pointer.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_mem_cgroup_alloc as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_mem_cgroup_alloc; tracepoint: __tracepoint_android_vh_mem_cgroup_alloc;
            raw: ($memcg: *mut $crate::bindings::mem_cgroup);
            safe: ($memcg: *mut $crate::bindings::mem_cgroup);
            valid: true; convert: ($memcg); body: $body
        }
    };
    // r73 mm/memcontrol.c:3535; r75:3747. The first step of __mem_cgroup_free(): the css count
    // is already zero. mem_cgroup_alloc()'s failure path (r73:3624, r75:3840) also gets here
    // without the alloc hook having run. Raw pointer only.
    (android_vh_mem_cgroup_free, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $memcg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the cgroup passes through unchanged as a raw pointer.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_mem_cgroup_free as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_mem_cgroup_free; tracepoint: __tracepoint_android_vh_mem_cgroup_free;
            raw: ($memcg: *mut $crate::bindings::mem_cgroup);
            safe: ($memcg: *mut $crate::bindings::mem_cgroup);
            valid: true; convert: ($memcg); body: $body
        }
    };
    // r73 mm/memcontrol.c:3714; r75:3932. The last statement of mem_cgroup_css_online(),
    // after the memcg id is published; runs under cgroup_mutex with the css held; memcg is
    // mem_cgroup_from_css(css). Raw pointers, like css_offline.
    (android_vh_mem_cgroup_css_online, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $css:ident, $memcg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the css and the cgroup pass through unchanged as raw pointers.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_mem_cgroup_css_online as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_mem_cgroup_css_online; tracepoint: __tracepoint_android_vh_mem_cgroup_css_online;
            raw: ($css: *mut $crate::bindings::cgroup_subsys_state, $memcg: *mut $crate::bindings::mem_cgroup);
            safe: ($css: *mut $crate::bindings::cgroup_subsys_state, $memcg: *mut $crate::bindings::mem_cgroup);
            valid: true; convert: ($css, $memcg); body: $body
        }
    };
    // r73 mm/memcontrol.c:4568; r75:4782, in __mem_cgroup_charge(). memcg is that function's
    // stack local, set by get_mem_cgroup_from_mm() (never NULL: the caller runs only with the
    // controller enabled) with one reference that the caller puts after charging whatever the
    // slot then holds. The folio is newly allocated and not visible to others yet.
    (android_vh_mem_cgroup_charge, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $folio:ident, $memcg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_mem_cgroup_charge as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_mem_cgroup_charge; tracepoint: __tracepoint_android_vh_mem_cgroup_charge;
            raw: ($folio: *mut $crate::bindings::folio, $memcg: *mut *mut $crate::bindings::mem_cgroup);
            safe: ($folio: &$crate::mm::Folio, $memcg: &mut $crate::cgroup::Charge);
            valid: !$folio.is_null() && !$memcg.is_null();
            convert: ($crate::mm::Folio::from_raw($folio), $crate::cgroup::Charge::from_raw($memcg)); body: $body
        }
    };
    // r73 mm/filemap.c:1012; r75:993, the first statement of filemap_add_folio(). The caller
    // holds the mapping's inode and a reference on the locked folio; index is a copy.
    (android_vh_filemap_add_folio, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $mapping:ident, $folio:ident, $index:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_filemap_add_folio as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_filemap_add_folio; tracepoint: __tracepoint_android_vh_filemap_add_folio;
            raw: ($mapping: *mut $crate::bindings::address_space, $folio: *mut $crate::bindings::folio, $index: $crate::ffi::c_ulong);
            safe: ($mapping: &$crate::mm::AddressSpace, $folio: &$crate::mm::Folio, $index: $crate::ffi::c_ulong);
            valid: !$mapping.is_null() && !$folio.is_null();
            convert: ($crate::mm::AddressSpace::from_raw($mapping), $crate::mm::Folio::from_raw($folio), $index); body: $body
        }
    };
    // r73 mm/page_io.c:593; r75:594, in swap_read_folio_bdev_sync(). The swap-in caller holds
    // the swap device (and so bdev) and the locked swap cache folio whose head page is page.
    // read is that function's stack local, initialized false; true means the probe filled
    // the page and C skips the bio.
    (android_rvh_swap_read_folio_bdev_sync, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $bdev:ident, $sector:ident, $page:ident, $read:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_swap_read_folio_bdev_sync as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_swap_read_folio_bdev_sync; tracepoint: __tracepoint_android_rvh_swap_read_folio_bdev_sync;
            raw: ($bdev: *mut $crate::bindings::block_device, $sector: $crate::bindings::sector_t, $page: *mut $crate::bindings::page, $read: *mut bool);
            safe: ($bdev: &$crate::block::BlockDevice, $sector: $crate::bindings::sector_t, $page: &$crate::mm::BorrowedPage, $read: &mut bool);
            valid: !$bdev.is_null() && !$page.is_null() && !$read.is_null();
            convert: ($crate::block::BlockDevice::from_raw($bdev), $sector, $crate::mm::BorrowedPage::from_raw($page), &mut *$read); body: $body
        }
    };
    // core/hooks include/lunar.h (API 2); its call-site patches put it in
    // swap_writepage_bdev_sync() of r73 and r66/r75 mm/page_io.c, in place of
    // submit_bio_wait(). The writer holds the swap device (and so bdev) open and the folio under
    // writeback, unlocked; err and handled are that function's stack locals, initialized 0 and
    // false. handled true means a probe stored the folio, err its result, and C skips the bio;
    // a probe that finds handled already true leaves the call alone.
    (lunar_rvh_swap_write_direct, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $bdev:ident, $sector:ident, $folio:ident, $err:ident, $handled:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; restricted lunar_rvh_swap_write_direct as $id;
            data: $data: $data_ty;
            iterator: __traceiter_lunar_rvh_swap_write_direct; tracepoint: __tracepoint_lunar_rvh_swap_write_direct;
            raw: ($bdev: *mut $crate::bindings::block_device, $sector: $crate::bindings::sector_t, $folio: *mut $crate::bindings::folio, $err: *mut $crate::ffi::c_int, $handled: *mut bool);
            safe: ($bdev: &$crate::block::BlockDevice, $sector: $crate::bindings::sector_t, $folio: &$crate::mm::Folio, $err: &mut $crate::ffi::c_int, $handled: &mut bool);
            valid: !$bdev.is_null() && !$folio.is_null() && !$err.is_null() && !$handled.is_null();
            convert: ($crate::block::BlockDevice::from_raw($bdev), $sector, $crate::mm::Folio::from_raw($folio), &mut *$err, &mut *$handled); body: $body
        }
    };
    // r66 include/trace/hooks/mm.h:569, r75 :576, r73 :442 (struct file *file, loff_t pos,
    // size_t size). r66/r75 mm/filemap.c:2789, r73 :2769: filemap_read() calls it in the
    // reading task, before the copy loop, for the read's file (iocb->ki_filp, open for the
    // call), its position and the requested length after truncation at s_maxbytes. Process
    // context; the probe must not sleep.
    (android_vh_filemap_read, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $file:ident, $pos:ident, $size:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the file open for the call.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_filemap_read as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_filemap_read; tracepoint: __tracepoint_android_vh_filemap_read;
            raw: ($file: *mut $crate::bindings::file, $pos: $crate::bindings::loff_t, $size: usize);
            safe: ($file: &$crate::mm::File, $pos: i64, $size: usize);
            valid: !$file.is_null();
            convert: ($crate::mm::File::from_raw($file), $pos, $size); body: $body
        }
    };
    // r66 include/trace/hooks/mm.h:582, r75 :589, r73 :449 (struct file *file, pgoff_t
    // orig_start_pgoff, pgoff_t first_pgoff, pgoff_t last_pgoff, vm_fault_t ret). r66/r75
    // mm/filemap.c:3991, r73 :3948: filemap_map_pages() calls it at its end, in the faulting
    // task after the RCU read section, for the mapping's file (vmf->vma->vm_file, which the VMA
    // keeps open); first and last are the page offsets it walked, and ret its result. The
    // mmap lock or the VMA lock is held: the probe must not sleep.
    (android_vh_filemap_map_pages, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $file:ident, $orig:ident, $first:ident, $last:ident, $ret:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the file open for the call.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_filemap_map_pages as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_filemap_map_pages; tracepoint: __tracepoint_android_vh_filemap_map_pages;
            raw: ($file: *mut $crate::bindings::file, $orig: $crate::ffi::c_ulong, $first: $crate::ffi::c_ulong, $last: $crate::ffi::c_ulong, $ret: $crate::bindings::vm_fault_t);
            safe: ($file: &$crate::mm::File, $orig: usize, $first: usize, $last: usize, $ret: u32);
            valid: !$file.is_null();
            convert: ($crate::mm::File::from_raw($file), $orig, $first, $last, $ret); body: $body
        }
    };
    // r73 fs/proc/meminfo.c:163; r75/r66:161. seq_file is kept live by proc's show call.
}
