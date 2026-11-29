// SPDX-License-Identifier: GPL-2.0-only

//! Xiaomi Binder priority rules and transaction tags.

#![deny(unsafe_code)]

mod ffi;

use lunar::prelude::*;

lunar::module! {
    type: BinderPrio,
    name: "binder_prio",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi Binder priority policy",
    license: "GPL",
}

const HOME: &[u8] = b"com.miui.home";
const UI: &[u8] = b"ndroid.systemui";
const SF: &[u8] = b"surfaceflinger";
const WMSHELL: &[u8] = b"wmshell.main";
const SPLASH: &[u8] = b"ll.splashscreen";
const SYSTEM_SERVER: &[u8] = b"system_server";

const TASKS: &[&[u8]] = &[
    HOME,
    UI,
    SF,
    b"cameraserver",
    b"rsonalassistant",
    b".globallauncher",
    b"ndroid.settings",
    b".smile.gifmaker",
    b".ugc.aweme.lite",
    b"tv.danmaku.bili",
    b"com.UCMobile",
    b"om.tencent.news",
    b"v.douyu.android",
    b"v.imgo.activity",
    b"tencent.qqmusic",
    b"kuaishou.nebula",
    b".tencent.qqlive",
    b"com.qiyi.video",
    b"com.youku.phone",
    b"m.kugou.android",
    b"com.baidu.tieba",
    b"m.spotify.music",
    b"facebook.katana",
    b"com.whatsapp",
    b"om.whatsapp.w4b",
    b".graymatrix.did",
    b"egram.messenger",
    b"com.sonyliv",
    b"com.tencent.ig",
    b"aoapp.musically",
    b".mobile.legends",
    b"com.jio.myjio",
    b"net.one97.paytm",
    b"android.youtube",
    b"stagram.android",
    b"m.facebook.orca",
    b"yit.videoplayer",
    b"ndroid.shopping",
    b"napchat.android",
    b"hirdpartyclient",
    b"om.kwai.bulldog",
    b"twitter.android",
    b".picsart.studio",
    b"ile.kuaiya.play",
    b".android.chrome",
    b"ps.youtube.kids",
    b"android.vending",
    b"lix.mediaclient",
    b"m.brave.browser",
    b"tch.android.app",
    b"rg.videolan.vlc",
    b"wlibrary.mobile",
    b".tradingviewapp",
    b"com.pinterest",
    b"s.youtube.music",
    b"halla.sharechat",
    b".dts.freefireth",
    b"com.truecaller",
    b"er.line.android",
    b"com.ubercab",
    b"droid.apps.maps",
    b".android.camera",
    b"camera.provider",
];

const ASYNC_ROUTES: &[(&[u8], &[u8], &[u8])] = &[
    (UI, WMSHELL, HOME),
    (UI, SPLASH, SYSTEM_SERVER),
    (SYSTEM_SERVER, b"android.anim", UI),
    (SYSTEM_SERVER, b"binder:", UI),
    (SYSTEM_SERVER, b"binder:", HOME),
    (HOME, HOME, SF),
];

fn contains(comm: &[u8], pattern: &[u8]) -> bool {
    comm.windows(pattern.len()).any(|window| window == pattern)
}

fn tag(comm: &[u8]) -> u64 {
    TASKS
        .iter()
        .position(|name| contains(comm, name))
        .map_or(0, |index| 1i32.wrapping_shl(index as u32) as i64 as u64)
}

fn favor_caller(comm: &[u8], leader: &[u8], target: Option<&[u8]>, main: bool) -> bool {
    if let Some(target) = target {
        if leader.starts_with(HOME) && comm.starts_with(b"RenderThread") && target.starts_with(SF)
            || leader.starts_with(SF) && comm.starts_with(b"passBlur")
            || leader.starts_with(b"cameraserver")
            || leader.starts_with(b"m.spotify.music")
            || main && TASKS.iter().any(|name| comm.starts_with(name))
        {
            return true;
        }
    }
    comm.starts_with(WMSHELL) || comm.starts_with(SPLASH)
}

fn async_route(leader: &[u8], comm: &[u8], receiver: &[u8]) -> bool {
    ASYNC_ROUTES
        .iter()
        .any(|&(from, thread, to)| leader == from && contains(comm, thread) && receiver == to)
}

struct BinderPrio {
    _hooks: ffi::Hooks,
}

impl Module for BinderPrio {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_info!("binder_prio: module init!");
        Ok(Self {
            _hooks: ffi::Hooks::register()?,
        })
    }
}
