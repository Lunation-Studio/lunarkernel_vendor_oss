// SPDX-License-Identifier: GPL-2.0
//! CPQ policy objects and their block-cgroup and kernfs lifetime contracts.

use super::{
    allocate,
    free,
    layout::*,
    with_lock, //
};
use crate::DEFAULT;
use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    ptr::{
        self,
        addr_of,
        NonNull, //
    },
    sync::atomic::{
        AtomicU32,
        Ordering::Relaxed, //
    }, //
};
use kernel::c_str;
use lunar::ffi::{
    c_char,
    c_void, //
};
use lunar::{
    bindings::{
        self,
        blkcg,
        blkcg_gq,
        blkcg_policy_data,
        blkg_policy_data,
        cftype,
        cgroup_subsys_state,
        kernfs_open_file,
        seq_file, //
    },
    block::{
        blkcg as policy,
        Bio, //
    },
    prelude::*, //
};

struct Cgroup {
    level: AtomicU32,
}

struct Group {
    device: AtomicU32,
    effective: AtomicU32,
}

#[repr(C)]
struct Cpd {
    base: blkcg_policy_data,
    state: NonNull<Cgroup>,
}

#[repr(C)]
struct Pd {
    base: blkg_policy_data,
    state: NonNull<Group>,
}

// The block core writes these prefixes before calling any consumer. The prefixes contain only
// pointers and scalars, so their zero values are valid before those writes.
unsafe extern "C" fn cpd_alloc(flags: bindings::gfp_t) -> *mut blkcg_policy_data {
    // SAFETY: core supplies the context's GFP flags. Both private allocations remain exclusive.
    unsafe {
        let Some(raw) = NonNull::new(
            bindings::block_zalloc(core::mem::size_of::<Cpd>(), flags, -1).cast::<Cpd>(),
        ) else {
            return ptr::null_mut();
        };
        let Some(state) = allocate(
            Cgroup {
                level: AtomicU32::new(DEFAULT),
            },
            flags,
            -1,
        ) else {
            bindings::kfree(raw.as_ptr().cast());
            return ptr::null_mut();
        };
        core::ptr::addr_of_mut!((*raw.as_ptr()).state).write(state);
        raw.as_ptr().cast()
    }
}

unsafe extern "C" fn cpd_free(base: *mut blkcg_policy_data) {
    // SAFETY: base is the first field of the live Cpd returned by cpd_alloc. blkcg has drained
    // cgroup-file users and blkgs. The asm emits nothing; its distinct IR keeps the optimizer
    // from merging this entry and pd_free, which have different native kCFI types.
    unsafe {
        core::arch::asm!(
            "/* blkcg_policy_data */",
            options(nomem, nostack, preserves_flags)
        );
        let cpd = base.cast::<Cpd>();
        free((*cpd).state);
        bindings::kfree(cpd.cast());
    }
}

unsafe extern "C" fn pd_alloc(
    disk: *mut bindings::gendisk,
    _: *mut blkcg,
    flags: bindings::gfp_t,
) -> *mut blkg_policy_data {
    // SAFETY: the caller retains the disk and supplies the correct GFP context. Each pointer
    // starts exclusive and zeroed, with the kernel prefix initialized before publication.
    unsafe {
        let node = (*disk).node_id;
        let Some(raw) = NonNull::new(
            bindings::block_zalloc(core::mem::size_of::<Pd>(), flags, node).cast::<Pd>(),
        ) else {
            return ptr::null_mut();
        };
        let Some(state) = allocate(
            Group {
                device: AtomicU32::new(DEFAULT),
                effective: AtomicU32::new(DEFAULT),
            },
            flags,
            node,
        ) else {
            bindings::kfree(raw.as_ptr().cast());
            return ptr::null_mut();
        };
        core::ptr::addr_of_mut!((*raw.as_ptr()).state).write(state);
        raw.as_ptr().cast()
    }
}

unsafe extern "C" fn pd_free(base: *mut blkg_policy_data) {
    // SAFETY: blkcg hands back the owned Pd after deactivation/drain or the final blkg ref.
    unsafe {
        let pd = base.cast::<Pd>();
        free((*pd).state);
        bindings::kfree(pd.cast());
    }
}

/// The caller pins cg and its policy cpd; its valid ref is bounded by that pin.
#[inline(always)]
unsafe fn cgroup<'a>(cg: *mut blkcg) -> Option<&'a Cgroup> {
    // SAFETY: plid is assigned before any callback/allocation; the range check bounds cpd.
    unsafe {
        let id = (*POLICY.as_ptr()).plid as usize;
        if cg.is_null() || id >= MAX_POLS {
            return None;
        }
        let cpd = cg.byte_add(CG_CPD).cast::<*mut Cpd>().add(id).read();
        NonNull::new(cpd).map(|ptr| (*ptr.as_ptr()).state.as_ref())
    }
}

/// The caller pins the blkg and excludes deactivation/modification of this policy's pd slot.
#[inline(always)]
unsafe fn group<'a>(blkg: *mut blkcg_gq) -> Option<&'a Group> {
    // SAFETY: the checked plid selects an element of the bindgen-witnessed pd array.
    unsafe {
        let id = (*POLICY.as_ptr()).plid as usize;
        if blkg.is_null() || id >= MAX_POLS {
            return None;
        }
        let pd = blkg.byte_add(BLKG_PD).cast::<*mut Pd>().add(id).read();
        NonNull::new(pd).map(|ptr| (*ptr.as_ptr()).state.as_ref())
    }
}

/// # Safety
/// The bio is attached to a CPQ request with a live queue-use reference on its device.
#[inline(always)]
pub(super) unsafe fn bio_level(bio: Bio<'_>) -> Option<u32> {
    // SAFETY: bio_uninit releases the blkg reference only after the bio drains. Deactivation
    // separately waits for the request's queue-use pin before freeing this policy's pd.
    unsafe { group((*bio.as_ptr()).bi_blkg).map(|group| group.effective.load(Relaxed)) }
}

const PATH_LEN: usize = 256;

/// The caller pins kn (or supplies null) and holds exclusive path storage until using the result.
unsafe fn basename(
    kn: *mut bindings::kernfs_node,
    path: &mut MaybeUninit<[u8; PATH_LEN]>,
) -> *const c_char {
    // SAFETY: the live node is rename-protected by kernfs_path_from_node. A successful
    // copy is terminated, also when kernfs truncates a long path; strrchr and
    // the derived suffix stay within this local buffer.
    unsafe {
        let text = path.as_mut_ptr().cast::<c_char>();
        if kn.is_null() || bindings::kernfs_path_from_node(kn, ptr::null_mut(), text, PATH_LEN) < 0
        {
            return ptr::null();
        }
        let slash = bindings::strrchr(text, i32::from(b'/'));
        if slash.is_null() {
            text
        } else {
            slash.add(1)
        }
    }
}

pub(super) fn cpuset_name(output: &mut [u8; 11]) -> bool {
    let mut path = MaybeUninit::uninit();
    let guard = lunar::sync::rcu::read_lock();
    let current = kernel::current!().as_ptr();
    // SAFETY: current is live; the read-side section pins its css_set and cgroup. The
    // basename helper copies the potentially renamed name while holding kernfs protection.
    let name = unsafe {
        let set = addr_of!((*current).cgroups).read_volatile();
        let kn = NonNull::new(set)
            .and_then(|set| {
                NonNull::new(
                    (*set.as_ptr()).subsys[bindings::cgroup_subsys_id_cpuset_cgrp_id as usize],
                )
            })
            .and_then(|css| NonNull::new((*css.as_ptr()).cgroup))
            .map_or(ptr::null_mut(), |cg| (*cg.as_ptr()).kn);
        basename(kn, &mut path)
    };
    drop(guard);
    output.fill(0);
    if name.is_null() {
        return false;
    }
    // SAFETY: name was copied into the terminated local path and cannot alias the output.
    unsafe {
        ptr::copy_nonoverlapping(
            name.cast(),
            output.as_mut_ptr(),
            bindings::strnlen(name, output.len()),
        )
    };
    true
}

unsafe extern "C" fn pd_init(base: *mut blkg_policy_data) {
    let mut path = MaybeUninit::uninit();
    // SAFETY: both native init sites have populated base->blkg. Its css and cpd remain
    // live under the creation reference/activation pin and policy registration.
    let (group, cpd, name) = unsafe {
        let group = (*base.cast::<Pd>()).state.as_ref();
        let blkg = (*base).blkg;
        let cg = NonNull::new(blkg).map_or(ptr::null_mut(), |ptr| {
            ptr.as_ptr().byte_add(BLKG_CG).cast::<*mut blkcg>().read()
        });
        let kn = NonNull::new(cg)
            .and_then(|ptr| NonNull::new((*ptr.as_ptr().cast::<cgroup_subsys_state>()).cgroup))
            .map_or(ptr::null_mut(), |cg| (*cg.as_ptr()).kn);
        (group, cgroup(cg), basename(kn, &mut path))
    };
    let level = if name.is_null() {
        cpd.map_or(DEFAULT, |cpd| cpd.level.load(Relaxed))
    } else {
        // SAFETY: this name points into the terminated stack path from basename.
        let name = unsafe { kernel::str::CStr::from_char_ptr(name) };
        crate::name_level(name)
    };
    group.effective.store(level, Relaxed);
    if !name.is_null() {
        if let Some(cpd) = cpd {
            cpd.level.store(level, Relaxed);
        }
    }
    group.device.store(DEFAULT, Relaxed);
}

/// The kernfs operation must retain the io CSS and exclude policy unregistration.
unsafe fn set_default(cg: *mut blkcg, value: u64) -> Result {
    // SAFETY: kernfs retains the cgroup and policy until this callback returns.
    let cpd = unsafe { cgroup(cg) }.ok_or(ENODEV)?;
    if value > 4 {
        return Err(ERANGE);
    }
    // SAFETY: cg is non-null after the positive cpd lookup. blkcg->lock protects its hlist
    // and each pd against deactivation; deferred free only touches entries off this list.
    unsafe {
        with_lock(cg.byte_add(CG_LOCK).cast(), || {
            cpd.level.store(value as u32, Relaxed);
            let mut node = (*cg.byte_add(CG_LIST).cast::<bindings::hlist_head>()).first;
            while !node.is_null() {
                let blkg = node.byte_sub(BLKG_NODE).cast();
                if let Some(group) = group(blkg) {
                    group.device.store(DEFAULT, Relaxed);
                    group.effective.store(value as u32, Relaxed);
                }
                node = (*node).next;
            }
        });
    }
    Ok(())
}

unsafe extern "C" fn prfill(sf: *mut seq_file, pd: *mut blkg_policy_data, _: i32) -> u64 {
    // SAFETY: blkcg_print_blkgs holds the queue lock for the active policy and valid seq_file.
    unsafe {
        let device = (*pd.cast::<Pd>()).state.as_ref().device.load(Relaxed);
        if device == DEFAULT {
            0
        } else {
            bindings::__blkg_prfill_u64(sf, pd, device.into())
        }
    }
}

/// The cgroup file callback pins the seq_file, kernfs open file and io CSS.
unsafe fn show(sf: *mut seq_file, legacy: bool) -> Result {
    // SAFETY: the open file is live and CSS is the first member of its owning blkcg.
    unsafe {
        let cg = bindings::of_css((*sf).private.cast()).cast();
        let cpd = cgroup(cg);
        if cpd.is_none() && !legacy {
            return Err(ENODEV);
        }
        let format = if legacy {
            c_str!("%u\n")
        } else {
            c_str!("default %u\n")
        };
        bindings::seq_printf(
            sf,
            format.as_char_ptr(),
            cpd.map_or(0, |cpd| cpd.level.load(Relaxed)),
        );
        if !legacy {
            bindings::blkcg_print_blkgs(sf, cg, Some(prfill), POLICY.as_ptr(), 0, false);
        }
    }
    Ok(())
}

unsafe extern "C" fn legacy_show(sf: *mut seq_file, _: *mut c_void) -> i32 {
    // SAFETY: kernfs holds the open file, active cftype and CSS through seq_show.
    unsafe { show(sf, true) }.map_or_else(|error| error.to_errno(), |()| 0)
}

unsafe extern "C" fn level_show(sf: *mut seq_file, _: *mut c_void) -> i32 {
    // SAFETY: kernfs holds the open file, active cftype and CSS through seq_show.
    unsafe { show(sf, false) }.map_or_else(|error| error.to_errno(), |()| 0)
}

unsafe extern "C" fn legacy_write(
    css: *mut cgroup_subsys_state,
    _: *mut cftype,
    value: u64,
) -> i32 {
    // SAFETY: kernfs retains this io CSS at the beginning of blkcg and drains on removal.
    unsafe { set_default(css.cast(), value) }.map_or_else(|error| error.to_errno(), |()| 0)
}

unsafe extern "C" fn level_write(
    of: *mut kernfs_open_file,
    buf: *mut c_char,
    count: usize,
    _: bindings::loff_t,
) -> isize {
    // SAFETY: kernfs owns a writable NUL-terminated buffer and retains the io CSS; all
    // parsing outputs are exclusive locals. Config owns the queue lock and the device pin.
    let result = unsafe {
        let cg = bindings::of_css(of).cast::<blkcg>();
        let text = bindings::strim(buf);
        let mut end = ptr::null_mut();
        let mut value = bindings::simple_strtoull(text, &mut end, 0);
        if end.read() == 0
            || bindings::sscanf(
                text,
                c_str!("default %llu").as_char_ptr(),
                &mut value as *mut u64,
            ) == 1
        {
            set_default(cg, value)
        } else if cg.is_null() {
            Err(ENODEV)
        } else {
            write_device(cg, text, &mut value)
        }
    };
    result.map_or_else(|error| error.to_errno() as isize, |()| count as isize)
}

/// The active kernfs write pins cg and supplies exclusive terminated text.
unsafe fn write_device(cg: *mut blkcg, text: *mut c_char, value: &mut u64) -> Result {
    // SAFETY: the callback pins the CSS, policy and text. Config cleans up once even on error.
    let mut conf = unsafe { policy::Config::prepare(cg, &POLICY, text) }?;
    let body = conf.body();
    // SAFETY: successful prep sets body to a terminated suffix of the exclusive kernfs input.
    unsafe {
        if bindings::sscanf(body, c_str!("%llu").as_char_ptr(), value as *mut u64) == 1 {
            if *value == 0 && bindings::strim(body).read() != b'0' as c_char {
                return Err(ERANGE);
            }
        } else if kernel::str::CStr::from_char_ptr(bindings::strim(body)).as_bytes() == b"default" {
            *value = DEFAULT.into();
        } else {
            return Err(EINVAL);
        }
    }
    // SAFETY: successful prep keeps the queue lock, which excludes pd removal until drop(conf).
    let group = unsafe { group(conf.group()) }.ok_or(ENODEV)?;
    if *value >= 6 {
        return Err(ERANGE);
    }
    group.device.store(*value as u32, Relaxed);
    let effective = if *value == DEFAULT.into() {
        group.effective.load(Relaxed)
    } else {
        *value as u32
    };
    group.effective.store(effective & 0xffff, Relaxed);
    Ok(())
}

type Show = unsafe extern "C" fn(*mut seq_file, *mut c_void) -> i32;

type Write =
    unsafe extern "C" fn(*mut kernfs_open_file, *mut c_char, usize, bindings::loff_t) -> isize;

type WriteU64 = unsafe extern "C" fn(*mut cgroup_subsys_state, *mut cftype, u64) -> i32;

const fn file(
    name: &[u8],
    show: Show,
    write: Option<Write>,
    write_u64: Option<WriteU64>,
) -> cftype {
    let mut file = EMPTY_FILE;
    let mut index = 0;
    while index < name.len() {
        file.name[index] = name[index] as c_char;
        index += 1;
    }
    file.flags = bindings::CFTYPE_NOT_ON_ROOT;
    file.seq_show = Some(show);
    file.write = write;
    file.write_u64 = write_u64;
    file
}

// SAFETY: the C sentinel uses an empty name; the other zeroed fields are nullable pointers,
// optional C function pointers, integer fields or kernel lockdep initialization storage.
const EMPTY_FILE: cftype = unsafe { MaybeUninit::<cftype>::zeroed().assume_init() };

struct Files<const N: usize>(UnsafeCell<[cftype; N]>);

// SAFETY: only the registered policy exposes the writable array; cgroup core serializes updates.
unsafe impl<const N: usize> Sync for Files<N> {}

static LEGACY_FILES: Files<3> = Files(UnsafeCell::new([
    file(b"cpq.level", legacy_show, None, Some(legacy_write)),
    file(b"cpq.level_device", level_show, Some(level_write), None),
    EMPTY_FILE,
]));

static DEFAULT_FILES: Files<2> = Files(UnsafeCell::new([
    file(b"cpq.level", level_show, Some(level_write), None),
    EMPTY_FILE,
]));

pub(super) static POLICY: policy::Policy = policy::Policy::new(bindings::blkcg_policy {
    plid: 0,
    dfl_cftypes: DEFAULT_FILES.0.get().cast(),
    legacy_cftypes: LEGACY_FILES.0.get().cast(),
    cpd_alloc_fn: Some(cpd_alloc),
    cpd_free_fn: Some(cpd_free),
    pd_alloc_fn: Some(pd_alloc),
    pd_init_fn: Some(pd_init),
    pd_online_fn: None,
    pd_offline_fn: None,
    pd_free_fn: Some(pd_free),
    pd_reset_stats_fn: None,
    pd_stat_fn: None,
});

pub(crate) fn register_policy() -> Result<policy::Registration> {
    // SAFETY: only module init publishes these native callbacks and writable file arrays.
    // The elevator is destroyed before the policy registration is dropped.
    unsafe { POLICY.register() }
}
