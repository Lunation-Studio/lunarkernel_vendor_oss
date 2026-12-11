// SPDX-License-Identifier: GPL-2.0-only

//! The SoC names that the WALT configuration knows and their capacity tables.
//!
//! Every name here must be in `walt_socs` in `walt.c`, which the built-in form matches against
//! the SoC bus; `tests/sched/walt_start/qemu/soc_names.py` checks that the two agree.

/// The capacity table of each of the first two clusters on SUN and SUNP.
const SUN: [&[u32]; 2] = [
    &[
        683, 731, 782, 792, 813, 856, 884, 958, 1004, 1087, 1153, 1300, 1462, 1629, 1894, 2183,
    ],
    &[
        1655, 1749, 1775, 1951, 2104, 2268, 2425, 2530, 2652, 2903, 3225, 3592, 4384, 5087, 5390,
        5516,
    ],
];

/// The capacity table of each of the first two clusters on CANOE, CANOEPSG, WHALE, WHALEP and
/// CANOEP.
const CANOE: [&[u32]; 2] = [
    &[
        548, 720, 816, 857, 889, 919, 943, 971, 991, 1011, 1029, 1068, 1102, 1131, 1169, 1209,
        1245, 1318, 1397, 1458, 1524, 1724, 1882, 2047, 2149, 2256, 2369, 2525, 2776, 2974, 3199,
        3377,
    ],
    &[
        1889, 1917, 1943, 1960, 1976, 1987, 2068, 2148, 2206, 2306, 2394, 2484, 2553, 2681, 2815,
        2955, 3158, 3343, 3486, 3661, 3844, 4420, 4900, 5400, 5800, 6536, 7217, 7696, 8244, 8680,
        9099, 9502,
    ],
];

/// A group of SoCs that `walt_config()` tunes apart from the defaults.
#[derive(Clone, Copy)]
pub(crate) enum Soc {
    /// SUN, SUNP, CANOE, CANOEP, CANOEPSG, WHALE and WHALEP; `alor` for ALOR_INTERPOSER, ALOR
    /// and ALORP, which keep the default demand scaling and take the low-priority fit check.
    Sun {
        alor: bool,
    },
    Pineapple,
    Tuna,
    Kera,
    Chora,
    Malabar,
    /// VIENNA and VIENNAP.
    Vienna,
    X1e80100,
    /// SERAPH and PIKACHU.
    Seraph,
}

impl Soc {
    /// The group of the SoC `name` (whole-name compares, C `strcmp()`), `None` for the defaults.
    pub(crate) fn of(name: &[u8]) -> Option<Self> {
        match name {
            b"SUN" | b"SUNP" | b"CANOE" | b"WHALE" | b"WHALEP" | b"CANOEPSG" | b"CANOEP" => {
                Some(Self::Sun { alor: false })
            }
            b"ALOR_INTERPOSER" | b"ALOR" | b"ALORP" => Some(Self::Sun { alor: true }),
            b"PINEAPPLE" => Some(Self::Pineapple),
            b"TUNA" => Some(Self::Tuna),
            b"KERA" => Some(Self::Kera),
            b"CHORA" => Some(Self::Chora),
            b"MALABAR" => Some(Self::Malabar),
            b"VIENNA" | b"VIENNAP" => Some(Self::Vienna),
            b"X1E80100" => Some(Self::X1e80100),
            b"SERAPH" | b"PIKACHU" => Some(Self::Seraph),
            _ => None,
        }
    }
}

/// The capacity tables that `early_walt_config()` installs for the SoC `name`, one per cluster
/// from cluster 0; `None` leaves every table empty.
pub(crate) fn freq_tables(name: &[u8]) -> Option<[&'static [u32]; 2]> {
    match name {
        b"SUN" | b"SUNP" => Some(SUN),
        b"CANOE" | b"CANOEPSG" | b"WHALE" | b"WHALEP" | b"CANOEP" => Some(CANOE),
        _ => None,
    }
}
