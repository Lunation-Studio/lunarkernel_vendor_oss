// SPDX-License-Identifier: GPL-2.0-only

//! Proc control policy: parsing commands and rendering the config and VoIP nodes.

use core::fmt::{
    self,
    Write, //
};

use lunar::prelude::*;

use crate::{
    ffi,
    Interface,
    State, //
};

pub(crate) fn disable(force: bool) {
    let mut retired = ffi::with_state(|state| {
        if !force && !state.config.enable {
            return None;
        }
        state.config.enable = false;
        state.config.rate = false;
        state.clear_pending();
        core::mem::take(&mut state.interfaces)
    });
    while let Some(mut iface) = retired {
        retired = iface.next.take();
    }
}

fn add_interface(name: &[u8]) -> Result {
    if name.is_empty() || name.len() >= 16 || name.contains(&b'/') {
        return Err(EINVAL);
    }
    let mut fixed = [0; 16];
    fixed[..name.len()].copy_from_slice(name);
    if ffi::with_state(|state| state.find(&fixed).is_some()) {
        return Err(EEXIST);
    }
    let mut iface = KBox::new(
        Interface {
            name: fixed,
            buffer: ffi::Buffer::new(&fixed)?,
            cursor: 0,
            previous: None,
            next: None,
        },
        GFP_KERNEL,
    )?;
    ffi::with_state(|state| {
        iface.next = state.interfaces.take();
        state.interfaces = Some(iface);
    });
    Ok(())
}

fn decimal(text: &[u8]) -> u64 {
    text.iter()
        .take_while(|byte| byte.is_ascii_digit())
        .fold(0u64, |value, byte| {
            value.wrapping_mul(10).wrapping_add(u64::from(byte - b'0'))
        })
}

pub(crate) fn command(text: &[u8]) {
    let text = text.split(|byte| *byte == 0).next().unwrap_or_default();
    let split = text.iter().position(|byte| *byte == b'=');
    match split.map(|index| (&text[..index], &text[index + 1..])) {
        Some((b"iface", name)) => {
            let _ = add_interface(name);
        }
        Some((b"enable", b"0")) => disable(false),
        Some((key, value)) => ffi::with_state(|state| match (key, value) {
            (b"enable", b"1") if !state.config.enable => {
                state.clear_pending();
                state.config.enable = true;
                state.config.rate = true;
            }
            (b"rate_on", b"0" | b"1") => state.config.rate = value == b"1",
            (b"ports", _) => {
                let ports = value
                    .split(|byte| *byte == b',')
                    .filter_map(|part| u16::try_from(decimal(part)).ok().filter(|port| *port != 0));
                for (entry, port) in state.config.ports.iter_mut().zip(ports) {
                    *entry = port;
                }
            }
            (b"reset_traffic", b"1") => {
                let mut current = state.interfaces.as_deref();
                while let Some(iface) = current {
                    iface.buffer.reset();
                    current = iface.next.as_deref();
                }
            }
            (b"max_size", _) if decimal(value) >= 4096 => {
                state.config.max_size = decimal(value) as u16;
            }
            (b"limit_time", _) if decimal(value) >= 5 => {
                state.config.limit_time = decimal(value) as u16;
            }
            (b"voip_enable", b"0" | b"1") => {
                state.config.voip = value == b"1";
                if state.config.voip {
                    state.voip_address = 0;
                    state.voip_port = 0;
                }
            }
            (b"voip_uid", _) => state.config.voip_uid = decimal(value) as u32,
            _ => {}
        }),
        None => {}
    }
    if text.starts_with(b"hash_clear") {
        ffi::with_state(State::clear_pending);
    } else if text.starts_with(b"hash_print") {
        let (inserted, removed) = ffi::with_state(|state| (state.inserted, state.removed));
        pr_info!("sla hash print {}, {}\n", inserted, removed);
        for index in 0..1024 {
            let mut word = ffi::with_state(|state| state.pending[index]);
            while word != 0 {
                let port = index as u32 * 64 + word.trailing_zeros();
                let bucket = port.wrapping_mul(0x61c8_8647) >> 24;
                pr_info!(
                    "pkt_hlist_print() pkt_list[{}] local_port={}\n",
                    bucket,
                    port
                );
                word &= word - 1;
            }
        }
    }
}

pub(crate) fn config_text(out: &mut impl Write) -> fmt::Result {
    let config = ffi::with_state(|state| state.config);
    writeln!(
        out,
        "enable={}\nrate_on={}",
        u8::from(config.enable),
        u8::from(config.rate)
    )?;
    write!(out, "ports=")?;
    for (index, port) in config
        .ports
        .iter()
        .take_while(|port| **port != 0)
        .enumerate()
    {
        if index != 0 {
            write!(out, ",")?;
        }
        write!(out, "{}", port)?;
    }
    write!(
        out,
        "\nmax_size={}\nlimit_time={}\nvoip_enable={}\nvoip_uid={}\n",
        config.max_size,
        config.limit_time,
        u8::from(config.voip),
        config.voip_uid,
    )
}

pub(crate) fn voip_text(out: &mut impl Write) -> fmt::Result {
    let (address, port) = ffi::with_state(|state| {
        (
            core::mem::take(&mut state.voip_address),
            core::mem::take(&mut state.voip_port),
        )
    });
    write!(out, "{},{}", address, port)
}
