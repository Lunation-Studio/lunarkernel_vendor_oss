// SPDX-License-Identifier: GPL-2.0

//! Native parameter ABI comparison, paired with lunar_params_old in the same build, and a
//! `trace_printk!` line that the QEMU section finds in the trace.
#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU32,
    Ordering, //
};
use lunar::{
    module_param::ParamCb,
    prelude::*,
    procfs,
    str::CStr,
    sysfs::SysfsBuf, //
};

lunar::module! {
    type: Parameters,
    name: "lunar_params",
    description: "Native module parameter comparison",
}

/// Rust callback for the comparison with the kernel's unsigned parameter operations.
struct Callback;

impl ParamCb for Callback {
    fn set(value: &CStr) -> Result {
        VALUE.store(lunar::parse::kstrtouint(value, 0)?, Ordering::Relaxed);
        Ok(())
    }

    fn get(buf: &mut SysfsBuf<'_>) -> Result<usize> {
        buf.write_fmt(format_args!("{}\n", VALUE.load(Ordering::Relaxed)))
    }
}

struct TextView;

impl procfs::ProcFile for TextView {
    fn show(&self, seq: &procfs::SeqFile) -> Result {
        let text = TEXT.lock();
        if let Some(text) = text.get() {
            procfs::seq_print!(seq, "{}\n", lunar::str::display(text));
        }
        Ok(())
    }
}

static VALUE: AtomicU32 = AtomicU32::new(7);

lunar::params! {
    FLAG: bool {
        default: true,
        description: "Boolean value for the comparison with lunar_params_old",
    },
    INT: i32 {
        name: signed_value,
        default: -12,
        perm: root_only,
        description: "Signed int value for the comparison with lunar_params_old",
    },
    UINT: u32 {
        name: unsigned_value,
        default: 12,
        description: "Unsigned int value for the comparison with lunar_params_old",
    },
    LONG: isize {
        name: long_value,
        default: -34,
        description: "Signed long value for the comparison with lunar_params_old",
    },
    ULONG: usize {
        name: ulong_value,
        default: 34,
        description: "Unsigned long value for the comparison with lunar_params_old",
    },
    TEXT: &CStr {
        default: c"hello",
        description: "String value for the comparison with lunar_params_old",
    },
    callback: Callback {
        perm: group_read,
        description: "Comparison callback parameter",
    },
    VALUES: [u32; 4] {
        default: [1, 2, 3, 4],
        description: "Array value for the comparison with lunar_params_old",
    },
}

static TEXT_VIEW: TextView = TextView;

lunar::proc! {
    PROC_NODES {
        dir: lunar_params,
        text {
            file: TextView,
            data: &TEXT_VIEW,
            perm: read_only,
        },
    },
}

struct Parameters {
    _proc: procfs::Dir,
}

impl lunar::Module for Parameters {
    fn init(_: &'static ThisModule) -> Result<Self> {
        let saved = INT.get();
        INT.set(saved.wrapping_add(1));
        let roundtrip = INT.get() == saved.wrapping_add(1);
        INT.set(saved);
        let first = VALUES.get(0);
        VALUES.set(0, first.wrapping_add(1));
        let array_roundtrip = VALUES.values() == [first.wrapping_add(1), 2, 3, 4];
        VALUES.set(0, first);
        lunar::trace_printk!("lunar_params trace_printk uint={} \n", UINT.get());
        let snapshot = TEXT.get();
        let text = TEXT.lock();
        pr_info!(
            "PARAM native flag={} int={} uint={} long={} ulong={} text={} roundtrip={} array={}\n",
            FLAG.get(),
            INT.get(),
            UINT.get(),
            LONG.get(),
            ULONG.get(),
            !snapshot.is_null() && text.get().is_some(),
            roundtrip,
            array_roundtrip
        );
        drop(text);
        let directory = PROC_NODES.register()?;
        Ok(Self { _proc: directory })
    }
}
