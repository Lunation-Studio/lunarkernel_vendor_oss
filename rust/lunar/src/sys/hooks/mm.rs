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
    // r73 fs/proc/meminfo.c:163; r75/r66:161. seq_file is kept live by proc's show call.
}
