// SPDX-License-Identifier: GPL-2.0
//! Layout witnesses from the exact r73 private headers used by Kbuild.

use core::mem::{
    offset_of,
    size_of, //
};

use lunar::bindings;

#[cfg(CONFIG_LUNAR_XIAOMI_BLOCK_CPQ_OEM_HOOKS)]
pub(super) use generated::{
    cpq_oem_start,
    cpq_oem_stop,
    cpq_oem_task_level, //
};

mod generated {
    #![expect(
        dead_code,
        non_camel_case_types,
        non_upper_case_globals,
        unreachable_pub,
        reason = "bindgen output keeps the C names and visibility of every item"
    )]
    #![cfg_attr(
        not(CONFIG_REF_TRACKER),
        expect(
            improper_ctypes,
            reason = "task_struct holds an empty ref_tracker_dir without CONFIG_REF_TRACKER"
        )
    )]

    use lunar::bindings::task_struct;

    include!("ffi_bindings.rs");
}

macro_rules! offsets {
    ($($name:ident = $raw:ident),+ $(,)?) => {
        $(pub(super) const $name: usize = generated::$raw as usize;)+
    };
}

offsets! {
    CG_LOCK = cpq_layout_CPQ_BLKCG_LOCK,
    CG_LIST = cpq_layout_CPQ_BLKCG_LIST,
    CG_CPD = cpq_layout_CPQ_BLKCG_CPD,
    BLKG_CG = cpq_layout_CPQ_BLKG_CG,
    BLKG_NODE = cpq_layout_CPQ_BLKG_NODE,
    BLKG_PD = cpq_layout_CPQ_BLKG_PD,
    MAX_POLS = cpq_layout_CPQ_BLKCG_MAX,
    RQ_LIST = cpq_layout_CPQ_RQ_LIST,
    RQ_RB = cpq_layout_CPQ_RQ_RB,
}

const _: () = {
    assert!(generated::cpq_layout_CPQ_BLKCG_CSS == 0);
    assert!(CG_LOCK % core::mem::align_of::<bindings::spinlock_t>() == 0);
    assert!(CG_LIST % core::mem::align_of::<bindings::hlist_head>() == 0);
    assert!(CG_CPD % size_of::<usize>() == 0);
    assert!(BLKG_CG % size_of::<usize>() == 0);
    assert!(BLKG_NODE % core::mem::align_of::<bindings::hlist_node>() == 0);
    assert!(BLKG_PD % size_of::<usize>() == 0);
    assert!(size_of::<bindings::blkg_policy_data>() == generated::cpq_layout_CPQ_PD_SIZE as usize);
    assert!(
        size_of::<bindings::blkcg_policy_data>() == generated::cpq_layout_CPQ_CPD_SIZE as usize
    );
    assert!(size_of::<bindings::request>() == generated::cpq_layout_CPQ_RQ_SIZE as usize);
    assert!(offset_of!(bindings::request, fifo_time) == generated::cpq_layout_CPQ_RQ_FIFO as usize);
    assert!(offset_of!(bindings::request, __bindgen_anon_1) == RQ_LIST);
    assert!(offset_of!(bindings::request, __bindgen_anon_3) == RQ_RB);
    assert!(
        offset_of!(bindings::request, elv) + offset_of!(bindings::request__bindgen_ty_4, priv_)
            == generated::cpq_layout_CPQ_RQ_PRIVATE as usize
    );
    assert!(offset_of!(bindings::bio, bi_blkg) == generated::cpq_layout_CPQ_BIO_BLKG as usize);
    assert!(size_of::<bindings::list_head>() == generated::cpq_layout_CPQ_LIST_SIZE as usize);
    assert!(size_of::<bindings::rb_root>() == generated::cpq_layout_CPQ_ROOT_SIZE as usize);
};
