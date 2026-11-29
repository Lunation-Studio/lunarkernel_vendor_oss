// SPDX-License-Identifier: GPL-2.0-only

//! Traffic-control configuration and boottime WLAN activity notifications.

use lunar::prelude::*;

use crate::ffi;
use crate::tracker::{
    put_u32,
    word, //
};

const TIMEOUT: u64 = 3_000_000_000;

pub(crate) struct Limiter {
    enabled: bool,
    config: [u32; 5],
    list: KVec<(u32, u8)>,
    deadline: Option<u64>,
    uid: u32,
}

impl Limiter {
    pub(crate) const fn new() -> Self {
        Self {
            enabled: false,
            config: [0x3000_0000, 0x1000_0000, 0x2000_0000, 100_000, 10_000],
            list: KVec::new(),
            deadline: None,
            uid: 0,
        }
    }

    fn arm(&mut self, now: u64, uid: Option<u32>) -> bool {
        let inactive = self.deadline.is_none_or(|deadline| deadline <= now);
        self.deadline = Some(now.saturating_add(TIMEOUT));
        if let Some(uid) = uid {
            self.uid = uid;
        }
        ffi::schedule_idle(TIMEOUT);
        inactive
    }
}

pub(crate) fn start() {
    ffi::with_limiter(|state| {
        state.arm(ffi::boottime(), None);
    });
}

pub(crate) fn stop() {
    let list = ffi::with_limiter(|state| core::mem::take(&mut state.list));
    drop(list);
}

pub(crate) fn enable(data: &[u8], reply: &ffi::Reply<'_>) {
    let mut response = [0; 12];
    ffi::with_limiter(|state| {
        let mut current = u32::from(state.enabled);
        let status = match word(data, 0).filter(|version| *version < 2 && data.len() == 24) {
            Some(1) if !state.enabled => {
                for (index, value) in state.config.iter_mut().enumerate() {
                    *value = word(data, 4 + 4 * index).unwrap_or_default();
                }
                state.enabled = true;
                state.arm(ffi::boottime(), None);
                current = 1;
                0
            }
            Some(1) => 1,
            Some(_) => {
                state.enabled = false;
                current = 0;
                0
            }
            None => 3,
        };
        put_u32(&mut response, 0, current);
        put_u32(&mut response, 4, status);
    });
    reply.send(1, &response);
}

pub(crate) fn set_list(data: &[u8]) -> Result {
    if data.len() != 8 || data[0] >= 16 {
        return Err(EPERM);
    }
    let flags = data[0];
    let uid = word(data, 4).ok_or(EINVAL)?;
    ffi::with_limiter(|state| {
        let found = state.list.iter().position(|entry| entry.0 == uid);
        match (data[1], found) {
            (1, Some(index)) => state.list[index].1 |= flags,
            (1, None) if state.list.len() < 512 => state.list.push((uid, flags), GFP_ATOMIC)?,
            (2, Some(index)) => {
                state.list[index].1 &= !flags;
                if state.list[index].1 == 0 {
                    let _ = state.list.remove(index);
                }
            }
            (2, None) if uid == 0 => {}
            (3, _) => state.list.clear(),
            _ => return Err(EPERM),
        }
        Ok(())
    })
}

pub(crate) fn dump(reply: &ffi::Reply<'_>) -> Result {
    let mut config = [0; 92];
    let list = ffi::with_limiter(|state| {
        put_u32(&mut config, 0, u32::from(state.enabled));
        for (index, word) in state.config.iter().enumerate() {
            put_u32(&mut config, 4 + index * 4, *word);
        }
        put_u32(&mut config, 24, 1);
        put_u32(&mut config, 28, 3);
        config[32..39].copy_from_slice(b"tc_high");
        put_u32(&mut config, 60, 1);
        config[62..67].copy_from_slice(b"wlan0");
        config[78..84].fill(0xff);
        let mut list = KVec::new();
        let count = state.list.len();
        list.reserve(8 + count * 5, GFP_ATOMIC)?;
        list.extend_from_slice(&1u32.to_ne_bytes(), GFP_ATOMIC)?;
        list.extend_from_slice(&(count as u32).to_ne_bytes(), GFP_ATOMIC)?;
        for (uid, _) in &state.list {
            list.extend_from_slice(&uid.to_ne_bytes(), GFP_ATOMIC)?;
        }
        for _ in &state.list {
            list.push(0, GFP_ATOMIC)?;
        }
        Ok::<_, Error>(list)
    });
    reply.send(3, &config);
    let status: u32 = match list {
        Ok(list) => {
            reply.send(4, &list);
            3
        }
        Err(_) => 2,
    };
    reply.send(2, &status.to_ne_bytes());
    Ok(())
}

fn event(active: bool, timestamp: u64, uid: u32) {
    let mut data = [0; 48];
    data[..7].copy_from_slice(b"tc_high");
    data[28] = u8::from(active);
    data[32..40].copy_from_slice(&timestamp.to_ne_bytes());
    put_u32(&mut data, 40, uid);
    ffi::idle_event(&data);
}

pub(crate) fn packet(uid: u32, name: &[u8; 16]) {
    if &name[..6] != b"wlan0\0" {
        return;
    }
    ffi::with_limiter(|state| {
        if state.enabled
            && state
                .list
                .iter()
                .any(|entry| entry.0 == uid && entry.1 & 1 != 0)
        {
            let now = ffi::boottime();
            let prior = state.deadline;
            let prior_uid = state.uid;
            if state.arm(now, Some(uid)) {
                if let Some(deadline) = prior {
                    event(false, deadline, prior_uid);
                }
                event(true, now, uid);
            }
        }
    });
}

pub(crate) fn expired() {
    ffi::with_limiter(|state| {
        let Some(deadline) = state.deadline else {
            return;
        };
        if let Some(remaining) = deadline
            .checked_sub(ffi::boottime())
            .filter(|delay| *delay != 0)
        {
            ffi::schedule_idle(remaining);
        } else {
            state.deadline = None;
            event(false, deadline, state.uid);
        }
    });
}
