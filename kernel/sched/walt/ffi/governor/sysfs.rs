// SPDX-License-Identifier: GPL-2.0-only

//! CPUFreq governor sysfs callback ABI.

use super::*;
use governor::tunables::{
    self,
    Attr, //
};
use lunar::cpufreq::governor::sysfs::{
    self,
    Attribute,
    Attributes,
    Group,
    Groups,
    Kind, //
};
use lunar::ffi::c_char;

static ATTRS: [Attribute; 13] = [
    Attribute::new(c"up_rate_limit_us", 0o644, show::<0>, store::<0>),
    Attribute::new(c"down_rate_limit_us", 0o644, show::<1>, store::<1>),
    Attribute::new(c"hispeed_load", 0o644, show::<2>, store::<2>),
    Attribute::new(c"hispeed_freq", 0o644, show::<3>, store::<3>),
    Attribute::new(c"hispeed_cond_freq", 0o644, show::<4>, store::<4>),
    Attribute::new(c"rtg_boost_freq", 0o644, show::<5>, store::<5>),
    Attribute::new(c"pl", 0o644, show::<6>, store::<6>),
    Attribute::new(c"target_loads", 0o644, show::<7>, store::<7>),
    Attribute::new(c"boost", 0o644, show::<8>, store::<8>),
    Attribute::new(c"adaptive_level_1", 0o644, show::<9>, store::<9>),
    Attribute::new(c"adaptive_low_freq", 0o644, show::<10>, store::<10>),
    Attribute::new(c"adaptive_high_freq", 0o644, show::<11>, store::<11>),
    Attribute::new(c"zone_max_util_pct", 0o644, show::<12>, store::<12>),
];

static POINTERS: Attributes<14> = Attributes::new(&ATTRS);
static GROUP: Group = Group::new(&POINTERS);
static GROUPS: Groups = Groups::new(&GROUP);
pub(super) static KIND: Kind = Kind::new(&GROUPS, release);

const ATTR_ID: [Attr; 13] = [
    Attr::Up,
    Attr::Down,
    Attr::HispeedLoad,
    Attr::HispeedFreq,
    Attr::HispeedCond,
    Attr::Rtg,
    Attr::Pl,
    Attr::Targets,
    Attr::Boost,
    Attr::AdaptiveLevel,
    Attr::AdaptiveLow,
    Attr::AdaptiveHigh,
    Attr::Zones,
];

unsafe fn state_of<'a>(set: *mut bindings::gov_attr_set) -> State<'a> {
    // SAFETY: Each registered set was published from TunableStorage; its owner and policy
    // stay alive while sysfs is executing this callback.
    unsafe {
        let base = set
            .cast::<u8>()
            .sub(offset_of!(raw::waltgov_tunables, attr_set))
            .cast::<TunableStorage>();
        State(addr_of!((*base).policy).read(), PhantomData)
    }
}

unsafe extern "C" fn show<const ID: usize>(
    set: *mut bindings::gov_attr_set,
    page: *mut c_char,
) -> isize {
    // SAFETY: The CPUFreq core passes a live pinned set and an exclusive sysfs page.
    let (state, mut page) = unsafe { (state_of(set), sysfs::output(page)) };
    tunables::show(ATTR_ID[ID], state, &mut page)
        .map_or_else(|error| error.to_errno() as isize, |size| size as isize)
}

unsafe extern "C" fn store<const ID: usize>(
    set: *mut bindings::gov_attr_set,
    buf: *const c_char,
    count: usize,
) -> isize {
    // SAFETY: The core holds the set's update mutex and passes a terminated input buffer.
    let (state, input) = unsafe { (state_of(set), sysfs::input(buf)) };
    tunables::store(ATTR_ID[ID], state, input)
        .map_or_else(|error| error.to_errno() as isize, |()| count as isize)
}

unsafe extern "C" fn release(kobj: *mut bindings::kobject) {
    const KOBJ: usize =
        offset_of!(raw::waltgov_tunables, attr_set) + offset_of!(bindings::gov_attr_set, kobj);
    // SAFETY: The sole kobject release runs after all references and callbacks have drained.
    unsafe {
        drop(KBox::from_raw(
            kobj.cast::<u8>().sub(KOBJ).cast::<TunableStorage>(),
        ))
    };
}
