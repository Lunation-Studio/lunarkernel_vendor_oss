// SPDX-License-Identifier: GPL-2.0
//! Protocol 31, routing, callback lifetime, statistics and both UID tables.
//! Ordinary ABI quirks follow spec-3a; safety deviations are marked below.
#![deny(unsafe_code)]

#[path = "ffi/core.rs"]
mod boundary;
mod ffi;

use core::sync::atomic::Ordering;
use kernel::c_str;
use lunar::prelude::*;
use lunar::procfs::{
    seq_print, //
    Dir,
    ProcFile,
    SeqFile, //
};

lunar::module! {
    type: MilletCore,
    name: "millet_core",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi millet protocol 31, routing and UID records, in Rust",
    license: "GPL",
}

lunar::named_scalar_params! {
    static DEBUG: uint = 0, name: millet_debug, perm: 0o644, symbol: "millet_debug";
    static UID_MIN: uint = 10000, name: frozen_uid_min, perm: 0o644, symbol: "frozen_uid_min";
    static WARN_SPACE: ulong = 131072, name: binder_warn_ahead_space, perm: 0o644, symbol: "binder_warn_ahead_space";
    static FREEZE: int = 0, name: millet_freeze_switch, perm: 0o660, symbol: "millet_freeze_switch";
    static BINDER: bool = true, name: millet_binder_switch, perm: 0o644, symbol: "millet_binder_switch";
}

struct Statistics;

static STATISTICS: Statistics = Statistics;

impl ProcFile for Statistics {
    const FIRST_BYTE_WRITE: bool = true;

    fn show(&self, seq: &SeqFile) -> Result {
        let mut total = ffi::Stats::default();
        seq_print!(seq, "-----------------------------\n\n");
        for kind in 1..=6 {
            let (stat, name) = boundary::slot_stats(kind);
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
        let (uids, count) = boundary::keys(false);
        for &uid in &uids[..count] {
            seq_print!(seq, "{},", uid as i32);
        }
        if !ffi::STOCK_OS3 {
            seq_print!(seq, "\nuid_rec:\n");
            let (uids, count) = boundary::keys(true);
            for &uid in &uids[..count] {
                seq_print!(seq, "{}\t", uid as i32);
            }
        }
        seq_print!(seq, "\ncore_black_pid_rec:\n");
        for slot in boundary::blacklist(true) {
            let value = slot.load(Ordering::Relaxed);
            if value != 0 {
                seq_print!(seq, "{},", value as i32);
            }
        }
        seq_print!(seq, "\ncore_black_uid_rec:\n");
        for slot in boundary::blacklist(false) {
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
            boundary::reset_stats();
        }
        lunar::pr_raw!(info, "millet_millet-core: input value number: {}\n", value);
        lunar::pr_raw!(warn, "stat reset now\n");
    }
}

struct Version;

static VERSION: Version = Version;

impl ProcFile for Version {
    fn show(&self, seq: &SeqFile) -> Result {
        seq_print!(seq, "1\n");
        Ok(())
    }
}

struct MilletCore {
    proc: Option<Dir>,
    socket: Option<lunar::netlink::Registration>,
}

impl kernel::Module for MilletCore {
    fn init(module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter millet_init func!\n");
        let socket = boundary::open(module).map_err(|_| {
            lunar::pr_raw!(
                err,
                "millet_millet-core: millet_init: create socket error!\n"
            );
            EPERM
        })?;
        let proc = match Dir::new(c_str!("millet")) {
            Ok(mut dir) => {
                if dir
                    .add_file(c_str!("millet_stat"), 0o644, &STATISTICS)
                    .is_err()
                {
                    lunar::pr_raw!(err, "millet_millet-core: create millet stat failed\n");
                }
                if dir.add_file(c_str!("version"), 0o644, &VERSION).is_err() {
                    lunar::pr_raw!(err, "millet_millet-core: create millet version failed\n");
                }
                Some(dir)
            }
            Err(_) => {
                lunar::pr_raw!(err, "millet_millet-core: create /proc/millet failed\n");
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
        boundary::cleanup();
    }
}
