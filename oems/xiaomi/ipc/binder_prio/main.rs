// SPDX-License-Identifier: GPL-2.0-only

//! Xiaomi Binder priority rules and transaction tags.

#![deny(unsafe_code)]

use lunar::{
    binder::{
        Fresh,
        Outgoing,
        Pending,
        Priority,
        Proc,
        ProcLocked,
        Thread,
        Transaction,
        TransactionData, //
    },
    prelude::*,
    sync::rcu,
    task::{
        current,
        policy,
        Task,
        MAX_RT_PRIO, //
    },
    vendor_hook::Registration, //
};

lunar::module! {
    type: BinderPrio,
    name: "binder_prio",
    description: "Xiaomi Binder priority policy",
    log_prefix: none,
}

/// The kernel priority of a favored thread: SCHED_FIFO priority 1.
const FAVORED: i32 = 98;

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

lunar::params! {
    PRIO_DEBUG: u32 {
        description: "Log the priority decisions.",
    },
}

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

/// Whether the sender of `t` is a realtime thread that the rules favor.
fn favored_sender(t: &Transaction) -> bool {
    let rcu = rcu::read_lock();
    let t = t.lock();
    let Some(sender) = t.from().map(Thread::task) else {
        return false;
    };
    if !policy::realtime(sender.policy()) {
        return false;
    }
    let leader = sender.group_leader(&rcu).map(Task::comm);
    let target = t.to_proc().and_then(Proc::task).map(Task::comm);
    favor_caller(
        &sender.comm(),
        leader.as_deref().unwrap_or_default(),
        target.as_deref(),
        sender.pid() == sender.tgid(),
    )
}

/// Binder gave the target thread the priority of `t`: raise it further for favored callers.
#[lunar::hook(android_vh_binder_set_priority)]
fn binder_set_priority(_: &(), t: &Pending, task: &Task) {
    let Some(node) = t.buffer().and_then(|buffer| buffer.target_node()) else {
        return;
    };
    let mut policy = node.sched_policy();
    let mut prio = node.min_priority();
    let favored = !t.oneway() && favored_sender(t);
    if favored || t.vendor_data() & 7 != 0 {
        policy = policy::FIFO;
        prio = FAVORED;
    }
    if policy::realtime(policy) && task.policy() != policy {
        let _ = task.set_scheduler(policy | policy::RESET_ON_FORK, MAX_RT_PRIO - 1 - prio);
    }
}

/// A synchronous call into SurfaceFlinger makes its threads start at the favored priority.
#[lunar::hook(android_vh_binder_trans)]
fn binder_trans(_: &(), target: &Proc, proc: &Proc, thread: &Thread, _: &TransactionData) {
    if !target
        .task()
        .is_some_and(|task| task.comm().starts_with(SF))
    {
        return;
    }
    let synchronous = proc
        .lock()
        .thread(thread)
        .and_then(|thread| thread.stack())
        .is_some_and(|stack| !stack.oneway());
    if synchronous {
        target.set_default_priority(Priority {
            policy: policy::FIFO,
            prio: FAVORED,
        });
    }
}

/// Tags a new transaction with the sending task's bit.
#[lunar::hook(android_vh_binder_transaction_init)]
fn binder_transaction_init(_: &(), t: &Fresh) {
    let comm = current().comm();
    let tag = tag(&comm);
    if tag == 0 {
        return;
    }
    t.set_vendor_data(t.vendor_data() | tag);
    if PRIO_DEBUG.get() != 0 {
        pr_info!(
            "Binder transaction tagged: comm={}, tag={}\n",
            comm,
            t.vendor_data()
        );
    }
}

/// A synchronous transaction inherits the tags of the one its sender serves.
#[lunar::hook(android_vh_binder_proc_transaction)]
fn binder_proc_transaction(
    _: &(),
    _: &Task,
    _: &Task,
    _: Option<&Task>,
    _: i32,
    t: &Outgoing,
    _: bool,
) {
    if t.oneway() {
        return;
    }
    if let Some(parent) = t.parent() {
        t.set_vendor_data(parent.vendor_data());
    }
}

/// A realtime sender on a listed one-way route lends its priority to the receiving thread.
#[lunar::hook(android_vh_binder_proc_transaction_finish)]
fn binder_proc_transaction_finish(
    _: &(),
    proc: &ProcLocked,
    _: &Outgoing,
    thread: Option<&Task>,
    _: bool,
    sync: bool,
) {
    let me = current();
    let policy = me.policy();
    if sync || !policy::realtime(policy) {
        return;
    }
    let (Some(thread), Some(target)) = (thread, proc.task()) else {
        return;
    };
    if !async_route(&me.group_leader().comm(), &me.comm(), &target.comm()) {
        return;
    }
    let prio = MAX_RT_PRIO - 1 - me.priority();
    if policy != thread.policy() || prio != thread.priority() {
        let _ = thread.set_scheduler(policy::FIFO | policy::RESET_ON_FORK, prio);
    }
}

struct BinderPrio {
    // Dropped in this order, the reverse of registration.
    _finish: Registration<binder_proc_transaction_finish::Hook>,
    _entry: Registration<binder_proc_transaction::Hook>,
    _init: Registration<binder_transaction_init::Hook>,
    _trans: Registration<binder_trans::Hook>,
    _priority: Registration<binder_set_priority::Hook>,
}

impl Module for BinderPrio {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_info!("binder_prio: module init!");
        let priority = binder_set_priority::register(&())?;
        let trans = binder_trans::register(&())?;
        let init = binder_transaction_init::register(&())?;
        let entry = binder_proc_transaction::register(&())?;
        Ok(Self {
            _finish: binder_proc_transaction_finish::register(&())?,
            _entry: entry,
            _init: init,
            _trans: trans,
            _priority: priority,
        })
    }
}

impl Drop for BinderPrio {
    fn drop(&mut self) {
        pr_info!("binder_prio: module exit!");
    }
}
