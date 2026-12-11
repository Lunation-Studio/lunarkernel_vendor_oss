// SPDX-License-Identifier: GPL-2.0
//! Protocol 31, routing, callback lifetime, statistics and both UID tables.
//! Ordinary ABI quirks follow spec-3a; safety deviations are marked below.
#![deny(unsafe_code)]

use core::sync::atomic::Ordering;

use lunar::prelude::*;

use lunar::procfs::{
    seq_print, //
    Dir,
    ProcFile,
    SeqFile, //
};

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: MilletCore,
    name: "millet_core",
    description: "Xiaomi millet protocol 31, routing and UID records, in Rust",
    log_prefix: none,
}

struct Statistics;

impl ProcFile for Statistics {
    const FIRST_BYTE_WRITE: bool = true;

    fn show(&self, seq: &SeqFile) -> Result {
        let mut total = common::ffi::Stats::default();
        seq_print!(seq, "-----------------------------\n\n");
        for kind in 1..=6 {
            let (stat, name) = ffi::slot_stats(kind);
            if stat.suc == 0 && stat.fail == 0 {
                continue;
            }
            let len = name
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(name.len());
            let name = core::str::from_utf8(&name[..len]).unwrap_or("");
            seq_print!(
                seq,
                "name: {} mod id {}:\nsend suc: {}\nsend fail: {}\nruntime: {} us\n\n",
                name,
                kind,
                stat.suc,
                stat.fail,
                stat.runtime
            );
            total.suc = total.suc.wrapping_add(stat.suc);
            total.fail = total.fail.wrapping_add(stat.fail);
            total.runtime = total.runtime.wrapping_add(stat.runtime);
        }
        seq_print!(seq, "---------total info--------------------\nsend_suc: {}\nsend_fail: {}\nruntime: {} us\ncore_uid_rec:\n", total.suc, total.fail, total.runtime);
        let (uids, count) = ffi::keys(false);
        for &uid in &uids[..count] {
            seq_print!(seq, "{},", uid as i32);
        }
        if !common::ffi::STOCK_OS3 {
            seq_print!(seq, "\nuid_rec:\n");
            let (uids, count) = ffi::keys(true);
            for &uid in &uids[..count] {
                seq_print!(seq, "{}\t", uid as i32);
            }
        }
        seq_print!(seq, "\ncore_black_pid_rec:\n");
        for slot in ffi::blacklist(true) {
            let value = slot.load(Ordering::Relaxed);
            if value != 0 {
                seq_print!(seq, "{},", value as i32);
            }
        }
        seq_print!(seq, "\ncore_black_uid_rec:\n");
        for slot in ffi::blacklist(false) {
            let value = slot.load(Ordering::Relaxed);
            if value != 0 {
                seq_print!(seq, "{},", value as i32);
            }
        }
        Ok(())
    }

    fn write_first_byte(&self, byte: u8) {
        let value = if byte.is_ascii_digit() {
            byte - b'0'
        } else {
            0
        };
        if value == 1 {
            ffi::reset_stats();
        }
        lunar::pr_info!("millet_millet-core: input value number: {}\n", value);
        lunar::pr_warn!("stat reset now\n");
    }
}

struct Version;

impl ProcFile for Version {
    fn show(&self, seq: &SeqFile) -> Result {
        seq_print!(seq, "1\n");
        Ok(())
    }
}

lunar::params! {
    DEBUG: u32 {
        name: millet_debug,
        symbol: true,
        description: "Debug level.",
    },
    UID_MIN: u32 {
        name: frozen_uid_min,
        default: 10000,
        symbol: true,
        description: "Lowest UID that the freezer records.",
    },
    WARN_SPACE: usize {
        name: binder_warn_ahead_space,
        default: 131072,
        symbol: true,
        description: "Free binder buffer space in bytes below which a warning is sent ahead.",
    },
    FREEZE: i32 {
        name: millet_freeze_switch,
        perm: group_rw,
        symbol: true,
        description: "Freeze switch.",
    },
    BINDER: bool {
        name: millet_binder_switch,
        default: true,
        symbol: true,
        description: "Binder message switch.",
    },
}

static STATISTICS: Statistics = Statistics;

static VERSION: Version = Version;

struct MilletCore {
    proc: Option<Dir>,
    socket: Option<lunar::netlink::Registration>,
}

impl lunar::Module for MilletCore {
    fn init(module: &'static ThisModule) -> Result<Self> {
        pr_err!("millet_core: enter millet_init func!\n");
        let socket = ffi::open(module).map_err(|_| {
            lunar::pr_err!("millet_millet-core: millet_init: create socket error!\n");
            EPERM
        })?;
        let proc = match Dir::new(c"millet") {
            Ok(mut dir) => {
                if dir
                    .add_file(c"millet_stat", Perm::DEFAULT, &STATISTICS)
                    .is_err()
                {
                    lunar::pr_err!("millet_millet-core: create millet stat failed\n");
                }
                if dir.add_file(c"version", Perm::DEFAULT, &VERSION).is_err() {
                    lunar::pr_err!("millet_millet-core: create millet version failed\n");
                }
                Some(dir)
            }
            Err(_) => {
                lunar::pr_err!("millet_millet-core: create /proc/millet failed\n");
                None
            }
        };
        Ok(Self {
            proc,
            socket: Some(socket),
        })
    }
}

impl Drop for MilletCore {
    fn drop(&mut self) {
        self.proc.take();
        self.socket.take();
        ffi::cleanup();
    }
}
