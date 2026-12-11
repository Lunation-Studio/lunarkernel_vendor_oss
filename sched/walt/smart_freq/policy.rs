// SPDX-License-Identifier: GPL-2.0-only

//! The SoC names that smart freq knows and the per-cluster defaults it installs for them.
//!
//! Every name here must be in `walt_socs` in `walt.c`, which the built-in form matches against
//! the SoC bus; `tests/sched/walt_start/qemu/soc_names.py` checks that the two agree.

/// The legacy reasons that every tuned SoC lets lift the cap: boost, sustained high
/// utilization, big task count, trailblazer, SBT and the three pipeline frame rates.
const REASONS: u32 = bit(1) | bit(2) | bit(3) | bit(4) | bit(5) | bit(6) | bit(7) | bit(8);

/// `REASONS` and thermal rotation.
const REASONS_THERMAL: u32 = REASONS | bit(9);

/// The hysteresis of the sustained high utilization, big task count and trailblazer reasons
/// (legacy reasons 2, 3 and 4) on the SUN group, MALABAR and TUNA.
const HYST_SUN: [u64; 3] = [1000000000, 1000000000, 300000000];

/// The same hysteresis on KERA and CHORA.
const HYST_KERA: [u64; 3] = [1000000000, 1000000000, 1000000000];

/// SUN, SUNP, CANOE, CANOEP, CANOEPSG, ALOR, ALORP, ALOR_INTERPOSER, WHALE and WHALEP.
const SUN: [Cluster; 2] = [
    Cluster {
        freq: 2400000,
        hyst: HYST_SUN,
        reasons: REASONS_THERMAL,
        ipc: Some(Ipc {
            levels: [120, 180, 220, 260, 300],
            min_cycles: 5806080,
        }),
    },
    Cluster {
        freq: 3513600,
        hyst: HYST_SUN,
        reasons: REASONS_THERMAL,
        ipc: Some(Ipc {
            levels: [220, 260, 280, 320, 400],
            min_cycles: 7004160,
        }),
    },
];

const MALABAR: [Cluster; 2] = [
    legacy(1804800, HYST_SUN, REASONS),
    legacy(2054400, HYST_SUN, REASONS),
];

const TUNA: [Cluster; 4] = [
    legacy(1804800, HYST_SUN, REASONS),
    legacy(2707200, HYST_SUN, REASONS),
    legacy(2707200, HYST_SUN, REASONS),
    legacy(2956800, HYST_SUN, REASONS),
];

const KERA: [Cluster; 3] = [
    legacy(1708800, HYST_KERA, REASONS),
    legacy(2208000, HYST_KERA, REASONS),
    legacy(2147483647, HYST_KERA, REASONS),
];

const CHORA: [Cluster; 2] = [
    legacy(1708800, HYST_KERA, REASONS),
    legacy(2150400, HYST_KERA, REASONS),
];

/// The IPC tuning of a cluster.
pub(crate) struct Ipc {
    /// The IPC level thresholds, IPC_A to IPC_E.
    pub(crate) levels: [u32; 5],
    pub(crate) min_cycles: u64,
}

/// What `smart_freq_init()` installs for one cluster of a known SoC.
pub(crate) struct Cluster {
    /// The frequency of the no-reason state, the cap.
    pub(crate) freq: u64,
    /// The hysteresis of legacy reasons 2, 3 and 4.
    pub(crate) hyst: [u64; 3],
    /// The legacy reasons added to the participation mask.
    pub(crate) reasons: u32,
    pub(crate) ipc: Option<Ipc>,
}

/// Bit `reason` of a participation mask (C `BIT(reason)`).
const fn bit(reason: u32) -> u32 {
    1 << reason
}

const fn legacy(freq: u64, hyst: [u64; 3], reasons: u32) -> Cluster {
    Cluster {
        freq,
        hyst,
        reasons,
        ipc: None,
    }
}

/// The defaults of the SoC `name` (whole-name compares, C `strcmp()`), indexed by cluster id;
/// `None` keeps the generic defaults. A cluster past the slice keeps them too.
pub(crate) fn clusters(name: &[u8]) -> Option<&'static [Cluster]> {
    match name {
        b"SUN" | b"SUNP" | b"CANOE" | b"ALOR_INTERPOSER" | b"WHALE" | b"ALORP" | b"WHALEP"
        | b"CANOEPSG" | b"ALOR" | b"CANOEP" => Some(&SUN),
        b"MALABAR" => Some(&MALABAR),
        b"TUNA" => Some(&TUNA),
        b"KERA" => Some(&KERA),
        b"CHORA" => Some(&CHORA),
        _ => None,
    }
}
