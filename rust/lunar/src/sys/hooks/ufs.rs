// SPDX-License-Identifier: GPL-2.0

//! Audited UFS host controller hooks around a command's issue and completion. The host comes as
//! its address, a key that is never followed.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_ufs {
    // r66/r75 include/trace/hooks/ufshcd.h:42, r73 :42 (struct ufs_hba *hba, struct ufshcd_lrb
    // *lrbp). r66/r75 drivers/ufs/core/ufshcd.c:2399, r73 :2368: ufshcd_send_command() calls it
    // with lrbp = &hba->lrb[task_tag] before ringing the doorbell; the host and the slot of the
    // tag are live for the call, which may run with the hardware queue's lock held: only
    // non-sleeping work.
    (android_vh_ufs_send_command, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $hba:ident, $lrb:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the host and the slot live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_ufs_send_command as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_ufs_send_command; tracepoint: __tracepoint_android_vh_ufs_send_command;
            raw: ($hba: *mut $crate::bindings::ufs_hba, $lrb: *mut $crate::bindings::ufshcd_lrb);
            safe: ($hba: usize, $lrb: $crate::block::ufs::Lrb<'_>);
            valid: !$hba.is_null() && !$lrb.is_null();
            convert: ($hba as usize, $crate::block::ufs::Lrb::from_raw($lrb)); body: $body
        }
    };
    // r66/r75 include/trace/hooks/ufshcd.h:46, r73 :46 (struct ufs_hba *hba, struct ufshcd_lrb
    // *lrbp). r66/r75 drivers/ufs/core/ufshcd.c:5869, r73 :5700,5709: ufshcd_compl_one_cqe()
    // calls it with lrbp = &hba->lrb[task_tag] before the SCSI command (if any) is released and
    // completed, in the completion context (interrupt or completion queue polling): only
    // non-sleeping, IRQ-safe work. r73 calls it only for a SCSI or a device management command.
    (android_vh_ufs_compl_command, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $hba:ident, $lrb:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the host and the slot live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_ufs_compl_command as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_ufs_compl_command; tracepoint: __tracepoint_android_vh_ufs_compl_command;
            raw: ($hba: *mut $crate::bindings::ufs_hba, $lrb: *mut $crate::bindings::ufshcd_lrb);
            safe: ($hba: usize, $lrb: $crate::block::ufs::Lrb<'_>);
            valid: !$hba.is_null() && !$lrb.is_null();
            convert: ($hba as usize, $crate::block::ufs::Lrb::from_raw($lrb)); body: $body
        }
    };
}
