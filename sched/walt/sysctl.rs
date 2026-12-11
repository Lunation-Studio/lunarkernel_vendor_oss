// SPDX-License-Identifier: GPL-2.0-only

//! WALT sysctl registration.
#![deny(unsafe_code)]
use lunar::{
    prelude::*,
    sync::StaticMutex, //
};

use super::ffi::sysctl::*;

pub(super) mod files;

macro_rules! mutexes {
    ($($lock:ident: $ty:ty = $init:expr;)*) => {
        $(static $lock: StaticMutex<$ty> = StaticMutex::new($init);)*

        fn init_mutexes() -> Result {
            $($lock.init(lunar::__c_str!(stringify!($lock)))?;)*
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
    if init_mutexes().is_err() || super::tp::init().is_err() || super::smart_freq::init().is_err() {
        return;
    }
    let walt_table = WALT_TABLE.register(c"walt");
    #[cfg(CONFIG_LUNAR_SCHED_WALT_LEGACY_NODES)]
    let legacy_sysctls = LEGACY_SYSCTLS.register(c"walt");
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    register_oem_sysctls();
    #[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
    let input_boost_sysctls = INPUT_BOOST_SYSCTLS.register(c"walt/input_boost");
    if cluster_count() >= 1 {
        let smart_freq_cluster0 = SMART_FREQ_CLUSTER0.register(c"walt/cluster0/smart_freq");
        retain(smart_freq_cluster0);
    }
    if cluster_count() >= 2 {
        let smart_freq_cluster1 = SMART_FREQ_CLUSTER1.register(c"walt/cluster1/smart_freq");
        let cluster_01 = CLUSTER_01.register(c"walt/cluster0/cluster1");
        let cluster_10 = CLUSTER_10.register(c"walt/cluster1/cluster0");
        let cluster_0 = CLUSTER_0.register(c"walt/cluster0");
        retain(smart_freq_cluster1);
        retain(cluster_01);
        retain(cluster_10);
        retain(cluster_0);
    }
    if cluster_count() >= 3 {
        let smart_freq_cluster2 = SMART_FREQ_CLUSTER2.register(c"walt/cluster2/smart_freq");
        let cluster_02 = CLUSTER_02.register(c"walt/cluster0/cluster2");
        let cluster_12 = CLUSTER_12.register(c"walt/cluster1/cluster2");
        let cluster_20 = CLUSTER_20.register(c"walt/cluster2/cluster0");
        let cluster_21 = CLUSTER_21.register(c"walt/cluster2/cluster1");
        let cluster_1 = CLUSTER_1.register(c"walt/cluster1");
        retain(smart_freq_cluster2);
        retain(cluster_02);
        retain(cluster_12);
        retain(cluster_20);
        retain(cluster_21);
        retain(cluster_1);
    }
    if cluster_count() >= 4 {
        let smart_freq_cluster3 = SMART_FREQ_CLUSTER3.register(c"walt/cluster3/smart_freq");
        let cluster_03 = CLUSTER_03.register(c"walt/cluster0/cluster3");
        let cluster_13 = CLUSTER_13.register(c"walt/cluster1/cluster3");
        let cluster_23 = CLUSTER_23.register(c"walt/cluster2/cluster3");
        let cluster_30 = CLUSTER_30.register(c"walt/cluster3/cluster0");
        let cluster_31 = CLUSTER_31.register(c"walt/cluster3/cluster1");
        let cluster_32 = CLUSTER_32.register(c"walt/cluster3/cluster2");
        let cluster_2 = CLUSTER_2.register(c"walt/cluster2");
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
    #[cfg(CONFIG_LUNAR_SCHED_WALT_LEGACY_NODES)]
    retain(legacy_sysctls);
    #[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
    retain(input_boost_sysctls);
}
