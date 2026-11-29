// SPDX-License-Identifier: GPL-2.0-only

//! Launch profiles, fixed-width ioctl records, and collection policy.

#![deny(unsafe_code)]

mod ffi;
mod hot;

use core::fmt::Write;
use ffi::{
    Observation,
    Options,
    COLD,
    COLLECTING, //
};
use lunar::prelude::*;
use lunar::uaccess::UserPtr;

lunar::module! {
    type: LaunchBooster,
    name: "lb",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi launch booster",
    license: "GPL v2",
}

const KEY_LEN: usize = 0x108;
const INFO_LEN: usize = 0x118;
const FILE_LEN: usize = 0x128;
const MAX_INFO: usize = 0xa00000;
const MAX_APPS: usize = 100;
const MAX_EVENTS: usize = 8192;
const MEMORY_LIMIT: usize = 32 * 1024 * 1024;
const PAGE_SHIFT: usize = lunar::mm::PAGE_SHIFT;

struct LaunchBooster;

impl Module for LaunchBooster {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        ffi::start()?;
        Ok(Self)
    }
}

impl Drop for LaunchBooster {
    fn drop(&mut self) {
        ffi::stop();
        let active = COLLECTING.lock().active.take();
        drop(active);
        COLD.lock().clear();
        hot::clear();
    }
}

#[derive(Clone, Copy)]
struct App {
    uid: u32,
    pid: u32,
    name: [u8; 256],
}

impl App {
    fn read(bytes: &[u8; KEY_LEN]) -> Result<Self> {
        let mut name = [0; 256];
        name.copy_from_slice(&bytes[8..]);
        let end = name.iter().position(|byte| *byte == 0).ok_or(EINVAL)?;
        name[end..].fill(0);
        Ok(Self {
            uid: u32::from_le_bytes(bytes[..4].try_into().map_err(|_| EINVAL)?),
            pid: u32::from_le_bytes(bytes[4..8].try_into().map_err(|_| EINVAL)?),
            name,
        })
    }

    fn write(&self, bytes: &mut [u8]) {
        bytes[..4].copy_from_slice(&self.uid.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.pid.to_le_bytes());
        bytes[8..KEY_LEN].copy_from_slice(&self.name);
    }

    fn matches(&self, other: &Self) -> bool {
        self.uid == other.uid && self.name == other.name
    }
}

struct Builder {
    app: App,
    pids: [u32; 4],
    events: KVVec<Observation>,
}

struct Collection {
    active: Option<Builder>,
    owner: Option<u32>,
}

struct FileProfile {
    info: Observation,
    bitmap: KVVec<u8>,
}

struct Profile {
    app: App,
    files: KVVec<FileProfile>,
    bytes: usize,
    pages: u64,
}

impl Collection {
    fn matches(&self, pid: u32, uid: u32) -> bool {
        self.active.as_ref().is_some_and(|builder| {
            self.owner == Some(uid) || (uid == builder.app.uid && builder.pids.contains(&pid))
        })
    }
}

fn collecting(pid: u32, uid: u32) -> bool {
    COLLECTING.lock().matches(pid, uid)
}

fn observe(pid: u32, uid: u32, obs: Observation) {
    let mut state = COLLECTING.lock();
    if state.matches(pid, uid) {
        if let Some(builder) = &mut state.active {
            let _ = builder.events.push_within_capacity(obs);
        }
    }
}

fn start_collect(app: App) -> Result {
    if app.pid == 0 || app.name[0] == 0 {
        return Err(EINVAL);
    }
    let mut profiles = COLD.lock();
    {
        let mut state = COLLECTING.lock();
        if let Some(active) = &mut state.active {
            if active.app.matches(&app) {
                if !active.pids.contains(&app.pid) {
                    let slot = active
                        .pids
                        .iter_mut()
                        .find(|pid| **pid == 0)
                        .ok_or(ENOSPC)?;
                    *slot = app.pid;
                }
                return Ok(());
            }
        }
    }
    let next = Builder {
        app,
        pids: [app.pid, 0, 0, 0],
        events: KVVec::with_capacity(MAX_EVENTS, GFP_KERNEL)?,
    };
    let previous = COLLECTING.lock().active.replace(next);
    if let Some(previous) = previous {
        publish(&mut profiles, previous, ffi::options())?;
    }
    Ok(())
}

fn stop_collect(app: App, finish: bool) -> Result {
    let mut profiles = COLD.lock();
    let builder = {
        let mut state = COLLECTING.lock();
        state.owner = None;
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.app.matches(&app))
        {
            state.active.take()
        } else {
            None
        }
    };
    if finish {
        if let Some(builder) = builder {
            publish(&mut profiles, builder, ffi::options())?;
        }
    }
    Ok(())
}

fn cbytes(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len())]
}

fn name(bytes: &[u8]) -> &str {
    core::str::from_utf8(cbytes(bytes)).unwrap_or("")
}

fn permitted(obs: &Observation, options: &Options) -> bool {
    let path = cbytes(&obs.path);
    if options.pinfile && path.starts_with(b"/data/misc/pinner/") {
        return true;
    }
    if path.starts_with(b"/system/") || path.starts_with(b"/system_ext/") {
        return false;
    }
    if !options.filetype {
        return true;
    }
    let ext = path.rsplit(|byte| *byte == b'.').next().unwrap_or_default();
    [
        b"so".as_slice(),
        b"apk",
        b"dex",
        b"vdex",
        b"odex",
        b"art",
        b"jar",
    ]
    .iter()
    .any(|kind| ext.eq_ignore_ascii_case(kind))
}

fn publish(profiles: &mut KVec<Profile>, mut builder: Builder, options: Options) -> Result {
    builder
        .events
        .sort_unstable_by_key(|obs| (obs.dev, obs.ino, obs.sec, obs.nsec, obs.first));
    let mut profile = Profile {
        app: builder.app,
        files: KVVec::new(),
        bytes: INFO_LEN + 0x110,
        pages: 0,
    };
    for group in builder.events.chunk_by(|left, right| {
        (left.dev, left.ino, left.sec, left.nsec) == (right.dev, right.ino, right.sec, right.nsec)
    }) {
        let info = group[0];
        if !permitted(&info, &options) {
            continue;
        }
        let count = (info.pages.div_ceil(64) as usize) * 8;
        if profile.bytes + FILE_LEN + count > MAX_INFO {
            break;
        }
        let mut bitmap = KVVec::with_capacity(count, GFP_KERNEL)?;
        bitmap.resize(count, 0, GFP_KERNEL)?;
        let mut last_end = 0;
        for obs in group {
            let end = obs.end.min(info.pages);
            for page in obs.first.max(last_end)..end {
                bitmap[page as usize / 8] |= 1 << (page % 8);
                profile.pages += 1;
            }
            last_end = last_end.max(end);
        }
        profile.bytes += FILE_LEN + count;
        profile
            .files
            .push(FileProfile { info, bitmap }, GFP_KERNEL)?;
    }
    profiles.retain(|record| !record.app.matches(&profile.app));
    let mut used: usize = profiles.iter().map(|record| record.bytes).sum();
    while profiles.len() >= MAX_APPS || used + profile.bytes > MEMORY_LIMIT {
        if let Ok(old) = profiles.remove(0) {
            used -= old.bytes;
        } else {
            break;
        }
    }
    profiles.push(profile, GFP_KERNEL)?;
    Ok(())
}

fn profile_size(arg: UserPtr, key: &[u8; KEY_LEN], app: App) -> Result {
    let state = COLD.lock();
    let profile = state
        .iter()
        .find(|profile| profile.app.matches(&app))
        .ok_or(ENOENT)?;
    if profile.files.is_empty() {
        return Err(EPERM);
    }
    let mut out = arg.slice(KEY_LEN + 8).writer();
    out.write_slice(key)?;
    out.write_slice(&(profile.bytes as u64).to_le_bytes())
}

fn profile_info(arg: UserPtr) -> Result {
    let mut reader = arg.slice(INFO_LEN).reader();
    let mut key = [0; KEY_LEN];
    let mut words = [0; INFO_LEN - KEY_LEN];
    reader.read_slice(&mut key)?;
    reader.read_slice(&mut words)?;
    let app = App::read(&key)?;
    let capacity = u64::from_le_bytes(words[8..].try_into().map_err(|_| EINVAL)?);
    if !(INFO_LEN as u64..=MAX_INFO as u64).contains(&capacity) {
        return Err(EINVAL);
    }
    let capacity = capacity as usize;
    let mut data = KVVec::with_capacity(capacity, GFP_KERNEL)?;
    data.resize(capacity, 0, GFP_KERNEL)?;
    {
        let state = COLD.lock();
        let profile = state
            .iter()
            .find(|profile| profile.app.matches(&app))
            .ok_or(EPERM)?;
        if profile.bytes - 0x110 > capacity {
            return Err(ENOSPC);
        }
        data[..KEY_LEN].copy_from_slice(&key);
        data[KEY_LEN..KEY_LEN + 4].copy_from_slice(&(profile.files.len() as u32).to_le_bytes());
        data[0x110..INFO_LEN].copy_from_slice(&words[8..]);
        let mut offset = INFO_LEN;
        for file in &profile.files {
            let info = file.info;
            let header = &mut data[offset..offset + FILE_LEN];
            header[0..8].copy_from_slice(&info.sec.to_le_bytes());
            header[8..16].copy_from_slice(&info.nsec.to_le_bytes());
            header[16..24].copy_from_slice(&info.ino.to_le_bytes());
            header[24..32].copy_from_slice(&info.pages.to_le_bytes());
            header[32..0x120].copy_from_slice(&info.path);
            header[0x120..0x124].copy_from_slice(&((file.bitmap.len() / 8) as u32).to_le_bytes());
            offset += FILE_LEN;
            data[offset..offset + file.bitmap.len()].copy_from_slice(&file.bitmap);
            offset += file.bitmap.len();
        }
    }
    arg.slice(capacity).writer().write_slice(&data)
}

fn app_names(arg: UserPtr) -> Result {
    const BYTES: usize = 4 + MAX_APPS * KEY_LEN;
    let mut data = KVVec::with_capacity(BYTES, GFP_KERNEL)?;
    data.resize(BYTES, 0, GFP_KERNEL)?;
    {
        let profiles = COLD.lock();
        data[..4].copy_from_slice(&(profiles.len() as u32).to_le_bytes());
        for (profile, record) in profiles
            .iter()
            .rev()
            .zip(data[4..].chunks_exact_mut(KEY_LEN))
        {
            profile.app.write(record);
        }
    }
    arg.slice(BYTES).writer().write_slice(&data)
}

fn ioctl(command: u32, arg: UserPtr) -> Result {
    let nr = command.wrapping_sub(0xc1084c00);
    match nr {
        7 if ffi::options().only_collect => return Ok(()),
        8 => return profile_info(arg),
        9 => return app_names(arg),
        1 | 2 | 3 | 5 | 6 | 7 | 0x10 | 0x11 | 0x13 => (),
        _ => return Err(EPERM),
    }
    let mut key = [0; KEY_LEN];
    let len = if nr == 7 { KEY_LEN + 8 } else { KEY_LEN };
    let mut reader = arg.slice(len).reader();
    reader.read_slice(&mut key)?;
    if nr == 2 {
        let owner = u32::from_le_bytes(key[..4].try_into().map_err(|_| EINVAL)?);
        COLLECTING.lock().owner = (owner != u32::MAX).then_some(owner);
        return Ok(());
    }
    let app = App::read(&key)?;
    match nr {
        1 => start_collect(app),
        3 => {
            COLD.lock().retain(|profile| !profile.app.matches(&app));
            Ok(())
        }
        5 | 6 => stop_collect(app, nr == 5),
        7 => {
            reader.read_slice(&mut [0u8; 8])?;
            profile_size(arg, &key, app)
        }
        0x10 => hot::snapshot(app),
        0x11 => hot::replay(app),
        0x13 => hot::interrupt(app),
        _ => Err(EPERM),
    }
}

fn show(out: &mut impl Write) -> Result {
    let profiles = COLD.lock();
    // Stock prints only this line for an empty list, without the totals header.
    if profiles.is_empty() {
        let _ = writeln!(out, "g_cold_record_list_user0 is empty");
        return Ok(());
    }
    let total: usize = profiles.iter().map(|profile| profile.bytes).sum();
    let _ = writeln!(out, "total memory size {total} app_num: {}", profiles.len());
    for (index, profile) in profiles.iter().rev().enumerate() {
        let _ = writeln!(
            out,
            "[{index}] app:{}, uid:{}, file num: {}, file size: {}, mm size: {}",
            name(&profile.app.name),
            profile.app.uid,
            profile.files.len(),
            profile.pages << PAGE_SHIFT,
            profile.bytes.saturating_sub(INFO_LEN)
        );
    }
    Ok(())
}
