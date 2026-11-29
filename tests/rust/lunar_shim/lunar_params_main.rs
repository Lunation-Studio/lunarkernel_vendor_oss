// SPDX-License-Identifier: GPL-2.0

//! Native parameter ABI comparison, paired with lunar_params_old in the same build.
#![forbid(unsafe_code)]

use lunar::{
    prelude::*,
    procfs, //
};

mod param_callback;

lunar::module! {
    type: Parameters,
    name: "lunar_params",
    authors: ["LunarKernel Developers"],
    description: "Native module parameter comparison",
    license: "GPL",
}

lunar::declare_params! {
    param { static FLAG: bool = true, name: flag, perm: 0o644; }
    param { static INT: int = -12, name: signed_value, perm: 0o600; }
    param { static UINT: uint = 12, name: unsigned_value, perm: 0o644; }
    param { static LONG: long = -34, name: long_value, perm: 0o644; }
    param { static ULONG: ulong = 34, name: ulong_value, perm: 0o644; }
    param { static TEXT: charp = "hello", name: text, perm: 0o644; }
    callback { callback: param_callback::Callback, name: callback, perm: 0o640, description: "Comparison callback parameter"; }
}

struct TextView;

static TEXT_VIEW: TextView = TextView;

impl procfs::ProcFile for TextView {
    fn show(&self, seq: &procfs::SeqFile) -> Result {
        let text = TEXT.lock();
        if let Some(text) = text.get() {
            procfs::seq_print!(seq, "{}\n", text);
        }
        Ok(())
    }
}

struct Parameters {
    _proc: procfs::Dir,
}

impl kernel::Module for Parameters {
    fn init(_: &'static ThisModule) -> Result<Self> {
        let saved = INT.get();
        INT.set(saved.wrapping_add(1));
        let roundtrip = INT.get() == saved.wrapping_add(1);
        INT.set(saved);
        let snapshot = TEXT.get();
        let text = TEXT.lock();
        pr_info!(
            "PARAM native flag={} int={} uint={} long={} ulong={} text={} roundtrip={}\n",
            FLAG.get(),
            INT.get(),
            UINT.get(),
            LONG.get(),
            ULONG.get(),
            !snapshot.is_null() && text.get().is_some(),
            roundtrip
        );
        drop(text);
        let mut directory = procfs::Dir::new(kernel::c_str!("lunar_params"))?;
        directory.add_file(kernel::c_str!("text"), 0o444, &TEXT_VIEW)?;
        Ok(Self { _proc: directory })
    }
}
