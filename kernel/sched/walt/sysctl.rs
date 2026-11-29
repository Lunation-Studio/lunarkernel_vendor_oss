// SPDX-License-Identifier: GPL-2.0-only

//! WALT sysctl registration and handlers.
#![deny(unsafe_code)]

use super::ffi::{
    avg::clusters,
    fixup,
    sysctl::*, //
};
use kernel::{
    c_str,
    prelude::*,
    str::CStr, //
};
use lunar::{
    sync::StaticMutex,
    sysctl::Request, //
};

macro_rules! mutexes {
    ($($lock:ident: $ty:ty = $init:expr;)*) => {
        $(static $lock: StaticMutex<$ty> = StaticMutex::new($init);)*

        fn init_mutexes() -> Result {
            $($lock.init(c_str!(stringify!($lock)))?;)*
            Ok(())
        }
    };
}

mutexes! {
    GROUP_THRESHOLDS_LOCK: () = ();
    LIB_NAME_LOCK: () = ();
    USER_HINT_LOCK: () = ();
    SBT_PAUSE_LOCK: bool = false;
    PIPELINE_CPUS_LOCK: bool = false;
    FEATURES_LOCK: () = ();
    SPECIAL_TASK_LOCK: () = ();
    SINGLE_THREAD_LOCK: () = ();
    WINDOW_TICKS_LOCK: () = ();
    PID_LOCK: () = ();
    CGROUP_LOCK: () = ();
    FREQ_CAP_LOCK: () = ();
    IDLE_ENOUGH_LOCK: () = ();
    UTIL_THRESHOLD_LOCK: () = ();
    LOAD_SYNC_LOCK: () = ();
}

pub(super) fn register() {
    if init_mutexes().is_err() {
        return;
    }
    let walt_table = WALT_TABLE.register(c_str!("walt"));
    #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_LEGACY_NODES)]
    let legacy_sysctls = LEGACY_SYSCTLS.register(c_str!("walt"));
    #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
    register_oem_sysctls();
    #[cfg(not(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS))]
    let input_boost_sysctls = INPUT_BOOST_SYSCTLS.register(c_str!("walt/input_boost"));
    if cluster_count() >= 1 {
        let smart_freq_cluster0 = SMART_FREQ_CLUSTER0.register(c_str!("walt/cluster0/smart_freq"));
        retain(smart_freq_cluster0);
    }
    if cluster_count() >= 2 {
        let smart_freq_cluster1 = SMART_FREQ_CLUSTER1.register(c_str!("walt/cluster1/smart_freq"));
        let cluster_01 = CLUSTER_01.register(c_str!("walt/cluster0/cluster1"));
        let cluster_10 = CLUSTER_10.register(c_str!("walt/cluster1/cluster0"));
        let cluster_0 = CLUSTER_0.register(c_str!("walt/cluster0"));
        retain(smart_freq_cluster1);
        retain(cluster_01);
        retain(cluster_10);
        retain(cluster_0);
    }
    if cluster_count() >= 3 {
        let smart_freq_cluster2 = SMART_FREQ_CLUSTER2.register(c_str!("walt/cluster2/smart_freq"));
        let cluster_02 = CLUSTER_02.register(c_str!("walt/cluster0/cluster2"));
        let cluster_12 = CLUSTER_12.register(c_str!("walt/cluster1/cluster2"));
        let cluster_20 = CLUSTER_20.register(c_str!("walt/cluster2/cluster0"));
        let cluster_21 = CLUSTER_21.register(c_str!("walt/cluster2/cluster1"));
        let cluster_1 = CLUSTER_1.register(c_str!("walt/cluster1"));
        retain(smart_freq_cluster2);
        retain(cluster_02);
        retain(cluster_12);
        retain(cluster_20);
        retain(cluster_21);
        retain(cluster_1);
    }
    if cluster_count() >= 4 {
        let smart_freq_cluster3 = SMART_FREQ_CLUSTER3.register(c_str!("walt/cluster3/smart_freq"));
        let cluster_03 = CLUSTER_03.register(c_str!("walt/cluster0/cluster3"));
        let cluster_13 = CLUSTER_13.register(c_str!("walt/cluster1/cluster3"));
        let cluster_23 = CLUSTER_23.register(c_str!("walt/cluster2/cluster3"));
        let cluster_30 = CLUSTER_30.register(c_str!("walt/cluster3/cluster0"));
        let cluster_31 = CLUSTER_31.register(c_str!("walt/cluster3/cluster1"));
        let cluster_32 = CLUSTER_32.register(c_str!("walt/cluster3/cluster2"));
        let cluster_2 = CLUSTER_2.register(c_str!("walt/cluster2"));
        retain(smart_freq_cluster3);
        retain(cluster_03);
        retain(cluster_13);
        retain(cluster_23);
        retain(cluster_30);
        retain(cluster_31);
        retain(cluster_32);
        retain(cluster_2);
    }
    retain(walt_table);
    #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_LEGACY_NODES)]
    retain(legacy_sysctls);
    #[cfg(not(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS))]
    retain(input_boost_sysctls);
}

pub(super) fn walt_proc_group_thresholds_handler(request: &mut Request<'_>) -> Result {
    if cluster_count() <= 0 {
        return Err(EPERM);
    }
    let _guard = GROUP_THRESHOLDS_LOCK.lock()?;
    if !request.is_write() {
        return request.parse();
    }

    let mut value = 0;
    request.ints(core::slice::from_mut(&mut value))?;
    let value = u32::try_from(value).map_err(|_| EINVAL)?;
    if group_up().is_entry(request) {
        let down = group_down().get();
        if (value == 0 && down != 0) || (value != 0 && value <= down) {
            return Err(EINVAL);
        }
        group_up().set(value);
    } else {
        if value >= group_up().get() {
            return Err(EINVAL);
        }
        group_down().set(value);
    }
    update_group_thresholds();
    Ok(())
}

pub(super) fn walt_lib_name_handler(request: &mut Request<'_>) -> Result {
    let _guard = LIB_NAME_LOCK.lock()?;
    if !request.is_write() {
        return request.parse();
    }
    let mut old_name = [0; LIB_NAME_LEN];
    let before = fixup::LIB_NAME.copy_to(&mut old_name);
    request.parse()?;
    let mut new_name = [0; LIB_NAME_LEN];
    if before != fixup::LIB_NAME.copy_to(&mut new_name) {
        let generation = u16::from(fixup::lib_update_count()) + 1;
        set_lib_generation((generation % u16::from(LIB_GENERATIONS)) as u8);
    }
    Ok(())
}

pub(super) fn walt_proc_user_hint_handler(request: &mut Request<'_>) -> Result {
    let _guard = USER_HINT_LOCK.lock()?;
    let old = user_hint().get();
    request.parse()?;
    if request.is_write() && old != user_hint().get() {
        queue_user_hint_reset();
    }
    Ok(())
}

pub(super) fn walt_proc_sbt_pause_handler(request: &mut Request<'_>) -> Result {
    let mut written_once = SBT_PAUSE_LOCK.lock()?;
    let old = sbt_pause_cpus().get();
    request.parse()?;
    let new = sbt_pause_cpus().get();
    if request.is_write() && old != new {
        if *written_once {
            sbt_pause_cpus().set(old);
        } else {
            set_bitmap(new);
            copy_sbt_bitmap();
            *written_once = true;
        }
    }
    Ok(())
}

pub(super) fn walt_proc_pipeline_cpus_handler(request: &mut Request<'_>) -> Result {
    let mut written_once = PIPELINE_CPUS_LOCK.lock()?;
    let old = pipeline_cpus().get();
    request.parse()?;
    let new = pipeline_cpus().get();
    if !request.is_write() || old == new {
        return Ok(());
    }
    if *written_once {
        pipeline_cpus().set(old);
        return Ok(());
    }

    set_bitmap(new);
    let mut count = 0;
    for cluster in clusters().filter(cluster_intersects_bitmap) {
        if count == 0 {
            pipeline_lower().set(cluster.id());
        } else {
            pipeline_higher().set(cluster.id());
        }
        count += 1;
    }
    if count >= 3 {
        pipeline_cpus().set(old);
        return Err(EINVAL);
    }
    if count == 1 {
        single_cluster_pipeline().set(true);
    }
    copy_pipeline_bitmap();
    *written_once = true;
    Ok(())
}

pub(super) fn walt_features_handler(request: &mut Request<'_>) -> Result {
    let _guard = FEATURES_LOCK.lock()?;
    let mut value = features().get() as i32;
    request.int_minmax(&mut value)?;
    if request.is_write() && value as u32 != features().get() {
        features().set(value as u32);
    }
    Ok(())
}

pub(super) fn sched_pipeline_special_handler(request: &mut Request<'_>) -> Result {
    let _guard = SPECIAL_TASK_LOCK.lock()?;
    request.parse()?;
    if !request.is_write() {
        return Ok(());
    }
    let pid = pipeline_special().get() as i32;
    if pid == 0 {
        clear_special_task();
        return Ok(());
    }
    let Some(task) = lunar::task::get_by_vpid(pid) else {
        clear_special_task();
        pipeline_special().set(0);
        return Err(ENOENT);
    };
    set_special_task(task);
    Ok(())
}

pub(super) fn walt_single_thread_pipeline_handler(request: &mut Request<'_>) -> Result {
    let _guard = SINGLE_THREAD_LOCK.lock()?;
    let mut value = single_thread_pipeline().get() as i32;
    request.int_minmax(&mut value)?;
    if request.is_write() && value as u32 != single_thread_pipeline().get() {
        configure_single_thread(value as u32);
    }
    Ok(())
}

pub(super) fn sched_ravg_window_handler(request: &mut Request<'_>) -> Result {
    let _guard = WINDOW_TICKS_LOCK.lock()?;
    if request.is_write() && HZ != 250 {
        return Err(EPERM);
    }
    let mut value = window_ticks().get() as i32;
    request.ints(core::slice::from_mut(&mut value))?;
    if request.is_write() && value as u32 != window_ticks().get() {
        if !matches!(value, 2 | 3 | 4 | 5 | 8) {
            return Err(EINVAL);
        }
        window_ticks().set(value as u32);
        update_window_ticks();
    }
    Ok(())
}

pub(super) fn sched_task_read_pid_handler(request: &mut Request<'_>) -> Result {
    let _guard = PID_LOCK.lock()?;
    request.parse()
}

fn task_value(task: &SysctlTask, field: TaskField) -> i32 {
    match field {
        TaskField::WakeUpIdle => i32::from(task.wake_up_idle()),
        TaskField::InitLoad => task.init_load() as i32,
        TaskField::GroupId => task.group_id() as i32,
        TaskField::Boost => task.boost(),
        TaskField::BoostPeriod => (task.boost_period() / 1_000_000) as i32,
        TaskField::LowLatency => i32::from(task.low_latency() & LOW_LATENCY_BIT != 0),
        TaskField::Pipeline => i32::from(task.low_latency() & PIPELINE_BIT != 0),
        TaskField::LoadBoost => task.load_boost(),
        TaskField::ReduceAffinity => task.reduce_mask() as i32,
        TaskField::MpamPartId => i32::from(task.mpam_part_id()),
    }
}

#[inline(always)]
pub(super) fn sched_task_handler(request: &mut Request<'_>) -> Result {
    let _guard = PID_LOCK.lock()?;
    let param = request.data() as usize as u32;
    let field = TaskField::from_param(param);
    if !request.is_write() {
        let pid = task_read_pid().get();
        let task = SysctlTask::lookup(pid).ok_or(ENOENT)?;
        return request.ints(&mut [pid, task_value(&task, field.ok_or(EINVAL)?)]);
    }

    let mut values = [-1, -1];
    request.ints(&mut values)?;
    let [pid, value] = values;
    if pid <= 0 {
        return Err(ENOENT);
    }
    let task = SysctlTask::lookup(pid).ok_or(ENOENT)?;
    if !matches!(field, Some(TaskField::LoadBoost)) && value < 0 {
        return Err(EINVAL);
    }

    let result = match field {
        Some(TaskField::WakeUpIdle) => {
            task.set_wake_up_idle(value != 0);
            Ok(())
        }
        Some(TaskField::InitLoad) => {
            if value > 100 {
                return Err(EINVAL);
            }
            task.set_init_load(value as u32);
            Ok(())
        }
        Some(TaskField::GroupId) => task.set_group_id(value as u32),
        Some(TaskField::Boost) => {
            if !(BOOST_NONE..BOOST_END).contains(&value) {
                return Err(EINVAL);
            }
            task.set_boost(value);
            if value == BOOST_NONE {
                task.set_boost_period(0);
            }
            Ok(())
        }
        Some(TaskField::BoostPeriod) => {
            if task.boost() == BOOST_NONE && value != 0 {
                return Err(EINVAL);
            }
            task.set_boost_period(value as u64 * 1_000_000);
            task.update_boost_expiry();
            Ok(())
        }
        Some(TaskField::LowLatency) => {
            let bits = task.low_latency();
            task.set_low_latency(if value != 0 {
                bits | LOW_LATENCY_BIT
            } else {
                bits & !LOW_LATENCY_BIT
            });
            Ok(())
        }
        Some(TaskField::Pipeline) => {
            task.with_rq(|locked| {
                if locked.is_dead() {
                    return Err(EINVAL);
                }
                if value != 0 {
                    locked.add_pipeline()?;
                    task.set_low_latency(task.low_latency() | PIPELINE_BIT);
                } else {
                    task.set_low_latency(task.low_latency() & !PIPELINE_BIT);
                    locked.remove_pipeline();
                }
                Ok(())
            })?;
            Ok(())
        }
        Some(TaskField::LoadBoost) => {
            if !(-90..=90).contains(&value) {
                return Err(EINVAL);
            }
            task.set_load_boost(value);
            task.set_boosted_load(1024 * i64::from(value) / 100);
            Ok(())
        }
        Some(TaskField::ReduceAffinity) => {
            set_bitmap(value as u32);
            task.copy_reduce_bitmap();
            Ok(())
        }
        Some(TaskField::MpamPartId) | None => Err(EINVAL),
    };
    task.trace_update(param as i32, value);
    result
}

fn margin_levels() -> Result<usize> {
    let count = cluster_count();
    if count <= 1 {
        return Err(EINVAL);
    }
    Ok(((count - 1) as usize).min(MARGIN_LEVELS))
}

fn sched_update_updown_migrate_values(up: bool) {
    let percentages = if up {
        margin_up_pct()
    } else {
        margin_down_pct()
    };
    for (index, (cluster, pct)) in clusters().zip(percentages.iter()).enumerate() {
        let margin = (MARGIN_SCALE * 100).checked_div(pct.get()).unwrap_or(0);
        set_margin(up, Cgroup::Other, cluster.id() as usize, margin);
        trace_margin(index, Cgroup::Other);
        if index + 1 >= cluster_count().saturating_sub(1).max(0) as usize {
            break;
        }
    }
}

pub(super) fn sched_updown_migrate_handler(request: &mut Request<'_>) -> Result {
    let levels = margin_levels()?;
    let _guard = CGROUP_LOCK.lock()?;
    if cgroup_margin_mode().get() == 1 {
        return Err(EINVAL);
    }
    cgroup_margin_mode().set(2);
    if !request.is_write() {
        return request.parse_capped(levels * size_of::<i32>());
    }
    let mut values = [0; MARGIN_LEVELS];
    request.ints(&mut values)?;
    let values = values.into_iter().take(levels);
    if values.clone().any(|value| value <= 0) {
        return Err(EINVAL);
    }
    let up = margin_up_pct().is_entry(request);
    let (dest, other) = if up {
        (margin_up_pct(), margin_down_pct())
    } else {
        (margin_down_pct(), margin_up_pct())
    };
    if values.clone().zip(other.iter()).any(|(value, other)| {
        let (value, other) = (value as u32, other.get());
        if up {
            value < other
        } else {
            value > other
        }
    }) {
        return Err(EINVAL);
    }
    for (slot, value) in dest.iter().zip(values) {
        slot.set(value as u32);
    }
    sched_update_updown_migrate_values(up);
    Ok(())
}

pub(super) fn sched_cgroup_updown_migrate_handler(request: &mut Request<'_>) -> Result {
    let _guard = CGROUP_LOCK.lock()?;
    if cgroup_margin_mode().get() == 2 {
        return Err(EINVAL);
    }
    cgroup_margin_mode().set(1);
    if !request.is_write() {
        return request.parse();
    }
    let mut values = [0; UPDOWN_SETTINGS];
    request.ints(&mut values)?;
    let [up, down] = values;
    if up <= 0 || down <= 0 {
        return Err(EINVAL);
    }
    let (dest, cgroup, cluster) = cgroup_entry(request).ok_or(EINVAL)?;
    if up < down {
        return Err(EINVAL);
    }
    for (slot, value) in dest.iter().zip(values) {
        slot.set(value as u32);
    }
    set_margin(true, cgroup, cluster, MARGIN_SCALE * 100 / up as u32);
    set_margin(false, cgroup, cluster, MARGIN_SCALE * 100 / down as u32);
    trace_margin(cluster, cgroup);
    Ok(())
}

fn sched_update_updown_early_migrate_values(up: bool) {
    let thresholds = if up { early_up() } else { early_down() };
    for (index, (cluster, threshold)) in clusters().zip(thresholds.iter()).enumerate() {
        set_margin(up, Cgroup::TopApp, cluster.id() as usize, threshold.get());
        trace_margin(index, Cgroup::TopApp);
        if index + 1 >= cluster_count().saturating_sub(1).max(0) as usize {
            break;
        }
    }
}

pub(super) fn sched_updown_early_migrate_handler(request: &mut Request<'_>) -> Result {
    let levels = margin_levels()?;
    let _guard = CGROUP_LOCK.lock()?;
    if cgroup_margin_mode().get() == 1 {
        return Err(EINVAL);
    }
    cgroup_margin_mode().set(2);
    if !request.is_write() {
        return request.parse_capped(levels * size_of::<i32>());
    }
    let mut values = [0; MARGIN_LEVELS];
    request.ints(&mut values)?;
    let values = values.into_iter().take(levels);
    if values.clone().any(|value| value < MARGIN_SCALE as i32) {
        return Err(EINVAL);
    }
    let up = early_up().is_entry(request);
    let (dest, other) = if up {
        (early_up(), early_down())
    } else {
        (early_down(), early_up())
    };
    if values.clone().zip(other.iter()).any(|(value, other)| {
        let (value, other) = (value as u32, other.get());
        if up {
            value >= other
        } else {
            value <= other
        }
    }) {
        return Err(EINVAL);
    }
    for (slot, value) in dest.iter().zip(values) {
        slot.set(value as u32);
    }
    sched_update_updown_early_migrate_values(up);
    Ok(())
}

fn live_clusters() -> Result<usize> {
    let count = cluster_count();
    if count <= 0 {
        return Err(EINVAL);
    }
    Ok((count as usize).min(CLUSTER_COUNT))
}

pub(super) fn sched_freq_cap_handler(request: &mut Request<'_>) -> Result {
    live_clusters()?;
    let _guard = FREQ_CAP_LOCK.lock()?;
    if !request.is_write() {
        return request.parse_capped(live_clusters()? * size_of::<i32>());
    }
    let mut values = [0; CLUSTER_COUNT];
    request.ints(&mut values)?;
    for (slot, value) in freq_cap().iter().zip(values).take(live_clusters()?) {
        slot.set(u32::try_from(value).map_err(|_| EINVAL)?);
    }
    Ok(())
}

pub(super) fn sched_idle_enough_handler(request: &mut Request<'_>) -> Result {
    let _guard = IDLE_ENOUGH_LOCK.lock()?;
    request.parse()?;
    for slot in idle_enough_clusters().iter() {
        slot.set(idle_enough().get());
    }
    Ok(())
}

pub(super) fn sched_idle_enough_clust_handler(request: &mut Request<'_>) -> Result {
    live_clusters()?;
    let _guard = IDLE_ENOUGH_LOCK.lock()?;
    if !request.is_write() {
        return request.read_ints_capped(live_clusters()? * size_of::<i32>());
    }
    request.parse()?;
    if let Some(first) = idle_enough_clusters().iter().next() {
        idle_enough().set(first.get());
    }
    Ok(())
}

pub(super) fn sched_cluster_util_thres_pct_handler(request: &mut Request<'_>) -> Result {
    let _guard = UTIL_THRESHOLD_LOCK.lock()?;
    request.parse()?;
    for slot in util_threshold_clusters().iter() {
        slot.set(util_threshold().get());
    }
    Ok(())
}

pub(super) fn sched_cluster_util_thres_pct_clust_handler(request: &mut Request<'_>) -> Result {
    live_clusters()?;
    let _guard = UTIL_THRESHOLD_LOCK.lock()?;
    if !request.is_write() {
        return request.read_ints_capped(live_clusters()? * size_of::<i32>());
    }
    request.parse()?;
    if let Some(first) = util_threshold_clusters().iter().next() {
        util_threshold().set(first.get());
    }
    Ok(())
}

pub(super) fn sched_load_sync_handler(request: &mut Request<'_>) -> Result {
    live_clusters()?;
    let _guard = LOAD_SYNC_LOCK.lock()?;
    request.parse()?;
    if let Some((dest, values)) = load_sync_entry(request) {
        for (slot, value) in dest.into_iter().zip(values.iter()) {
            slot.set(value.get());
        }
    }
    Ok(())
}

pub(super) fn sched_sibling_cluster_handler(request: &mut Request<'_>) -> Result {
    request.parse()?;
    if request.is_write() {
        for (cluster, sibling) in clusters().zip(sibling_map().iter()) {
            set_sibling(&cluster, sibling.get());
        }
    }
    Ok(())
}

pub(super) fn walt_frame_rate_handler(request: &mut Request<'_>) -> Result {
    request.parse()?;
    if request.is_write() {
        let size = 1_000_000_000_u64
            .checked_div(u64::from(frame_rate().get()))
            .unwrap_or(0);
        fixup::set_frame_size(size);
    }
    Ok(())
}

pub(super) fn walt_frame_boundary_handler(request: &mut Request<'_>) -> Result {
    if !request.is_write() {
        return request.ulong(&mut frame_boundary());
    }
    let mut number = [0; 65];
    let (text, _) = number.split_at_mut(64);
    request.string(text)?;
    *number.get_mut(request.len()).ok_or(EINVAL)? = 0;
    let end = number.iter().position(|byte| *byte == 0).ok_or(EINVAL)?;
    let bytes = number.get(..=end).ok_or(EINVAL)?;
    let number = CStr::from_bytes_with_nul(bytes).map_err(|_| EINVAL)?;
    set_frame_boundary(lunar::parse::kstrtou64(number, 10)? as usize);
    Ok(())
}
