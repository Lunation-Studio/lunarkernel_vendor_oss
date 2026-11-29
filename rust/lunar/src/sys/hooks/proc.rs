// SPDX-License-Identifier: GPL-2.0

//! Audited procfs hooks for rendering CPU and memory information.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_proc {
    // No writable fields or borrowed interior strings are exposed.
    (android_vh_meminfo_proc_show, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $seq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_meminfo_proc_show as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_meminfo_proc_show; tracepoint: __tracepoint_android_vh_meminfo_proc_show;
            raw: ($seq: *mut $crate::bindings::seq_file);
            safe: ($seq: &$crate::hooks::SeqFile);
            valid: !$seq.is_null();
            convert: ($crate::hooks::SeqFile::from_raw($seq)); body: $body
        }
    };
    // r73 arch/arm64/kernel/cpuinfo.c:260; r75/r66:277. Restricted on all three tags.
    // seq_file is kept live by proc's show call; the adapter exposes no mutable fields.
    (android_rvh_cpuinfo_c_show, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $seq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; restricted android_rvh_cpuinfo_c_show as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_cpuinfo_c_show; tracepoint: __tracepoint_android_rvh_cpuinfo_c_show;
            raw: ($seq: *mut $crate::bindings::seq_file);
            safe: ($seq: &$crate::hooks::SeqFile);
            valid: !$seq.is_null();
            convert: ($crate::hooks::SeqFile::from_raw($seq)); body: $body
        }
    };
}
