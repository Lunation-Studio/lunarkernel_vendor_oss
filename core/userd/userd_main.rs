// SPDX-License-Identifier: GPL-2.0

//! User-space node of the lunar core, built into the kernel.
//!
//! `/dev/lunar` (misc, 0600 root) is the single node of the LunarKernel daemon; its STATE
//! commands report the category and the thermal level into core/state, and hand in the visible
//! tasks of every display and the system apps.
//!
//! Opening it needs `CAP_SYS_ADMIN` in the initial user namespace and succeeds for one file at a
//! time; it registers the `userd` providers of both items at [`Priority::Userspace`]. The release
//! of that file, the last close of every descriptor of it (also at process exit), removes them,
//! so each item falls back to the next provider or to unknown, and empties both tables. There is
//! no heartbeat: a daemon that hangs keeps its last values.
//!
//! The visible-task table and the system-app bitmap are kept here and not read by any other
//! feature yet. Each visible-task table is compared, when it comes in, with the visible processes
//! of core/ctx (taken from the cpusets) and with the top app, and the agreement is counted in the
//! stats file; with core/ctx not built in, those counters stay 0.
//!
//! The commands are the fixed-size ioctls of `uapi/lunar.h`, grouped by number range. Each one
//! is copied into the kernel once and checked there; the order of the checks is in `README.md`.
//! All of it runs in process context under one mutex, which open, the ioctls and release share;
//! the larger arguments are copied into a buffer of the session, not onto the stack. The
//! structures hold `u32` fields only, so 32-bit callers reach the same code through
//! `compat_ptr_ioctl`.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicBool,
    Ordering, //
};
use lunar::core::state::{
    Category,
    Priority,
    Provider,
    Thermal,
    Topic, //
};
use lunar::core::stats;
use lunar::miscdevice::{
    Ioctl,
    Registration,
    UserArg, //
};
use lunar::prelude::*;
use lunar::sync::{
    aref::ARef,
    StaticMutex, //
};
use lunar::task::{
    Capability,
    Task, //
};
use lunar::uaccess::UserPtr;

lunar::module! {
    type: Userd,
    name: "lunar_userd",
    authors: ["LunarKernel Developers"],
    description: "User-space node of the lunar core",
    license: "GPL",
}

/// `LUNAR_ABI`, the only version HELLO accepts and the one it reports.
const ABI: u32 = 1;

/// `LUNAR_FEAT_STATE_CATEGORY | LUNAR_FEAT_STATE_THERMAL | LUNAR_FEAT_STATE_VISIBLE |
/// LUNAR_FEAT_STATE_SYSAPP`.
const FEATURES: u32 = 1 << 0 | 1 << 1 | 1 << 2 | 1 << 3;

/// `LUNAR_STATE_VISIBLE_MAX_DISPLAYS` and `LUNAR_STATE_VISIBLE_MAX_ENTRIES`.
const MAX_DISPLAYS: usize = 4;
const MAX_ENTRIES: usize = 32;

/// `struct lunar_state_visible_entry`: `display`, `tgid`, `uid`, `mode`, `flags`.
const ENTRY_WORDS: usize = 5;
/// `struct lunar_state_visible`: `nr`, `reserved`, then the entries.
const VISIBLE_SIZE: usize = (2 + MAX_ENTRIES * ENTRY_WORDS) * 4;

/// `LUNAR_STATE_VISIBLE_MODE_PIP`, the highest mode.
const MODE_MAX: u32 = 4;
/// `LUNAR_STATE_VISIBLE_FOCUS` and `LUNAR_STATE_VISIBLE_FOCUS_GLOBAL`.
const FOCUS: u32 = 0x1;
const FOCUS_GLOBAL: u32 = 0x2;
/// Android's `INVALID_DISPLAY` and the kernel's invalid uid, refused in an entry.
const INVALID: u32 = u32::MAX;

/// `LUNAR_STATE_SYSAPP_COUNT` appIds from 10000 on, in `LUNAR_STATE_SYSAPP_WORDS` words.
const SYSAPP_COUNT: usize = 10000;
const SYSAPP_WORDS: usize = 313;
/// `struct lunar_state_sysapp`: `reserved`, then the bitmap.
const SYSAPP_SIZE: usize = (1 + SYSAPP_WORDS) * 4;
/// The bits of the last word that stand for appIds below 20000.
const SYSAPP_LAST_MASK: u32 = (1 << (SYSAPP_COUNT - (SYSAPP_WORDS - 1) * 32)) - 1;

const _: () = assert!(VISIBLE_SIZE == 648);
const _: () = assert!(SYSAPP_SIZE == 1256);
const _: () = assert!(SYSAPP_WORDS * 32 >= SYSAPP_COUNT && (SYSAPP_WORDS - 1) * 32 < SYSAPP_COUNT);
const _: () = assert!(SYSAPP_LAST_MASK == 0xffff);

/// The argument buffer of the session, large enough for every command.
const BUF_SIZE: usize = SYSAPP_SIZE;

const _: () = assert!(BUF_SIZE >= VISIBLE_SIZE);

/// `struct lunar_hello`.
#[repr(C)]
struct Hello {
    abi: u32,
    flags: u32,
    kabi: u32,
    features: u32,
    max_displays: u32,
    max_entries: u32,
}

const _: () = assert!(size_of::<Hello>() == 24);

impl Hello {
    /// The structure from its six words, in declaration order.
    fn from_words(w: [u32; 6]) -> Self {
        Hello {
            abi: w[0],
            flags: w[1],
            kabi: w[2],
            features: w[3],
            max_displays: w[4],
            max_entries: w[5],
        }
    }

    /// The six words, in declaration order.
    fn words(&self) -> [u32; 6] {
        [
            self.abi,
            self.flags,
            self.kabi,
            self.features,
            self.max_displays,
            self.max_entries,
        ]
    }
}

/// `_IOC()` of `<asm-generic/ioctl.h>`: direction, size, type and number.
const fn ioc(dir: u32, nr: u32, size: usize) -> u32 {
    dir << 30 | (size as u32) << 16 | (b'Y' as u32) << 8 | nr
}

const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

/// `LUNAR_HELLO`: `_IOWR('Y', 0x01, struct lunar_hello)`, the node group (0x01-0x0f).
const HELLO: u32 = ioc(IOC_READ | IOC_WRITE, 0x01, size_of::<Hello>());
/// `LUNAR_STATE_SET_CATEGORY`: `_IOW('Y', 0x10, __u32)`, the STATE group (0x10-0x1f).
const SET_CATEGORY: u32 = ioc(IOC_WRITE, 0x10, size_of::<u32>());
/// `LUNAR_STATE_SET_THERMAL`: `_IOW('Y', 0x11, __u32)`.
const SET_THERMAL: u32 = ioc(IOC_WRITE, 0x11, size_of::<u32>());
/// `LUNAR_STATE_SET_VISIBLE`: `_IOW('Y', 0x12, struct lunar_state_visible)`.
const SET_VISIBLE: u32 = ioc(IOC_WRITE, 0x12, VISIBLE_SIZE);
/// `LUNAR_STATE_SET_SYSAPP`: `_IOW('Y', 0x13, struct lunar_state_sysapp)`.
const SET_SYSAPP: u32 = ioc(IOC_WRITE, 0x13, SYSAPP_SIZE);

const _: () = assert!(HELLO == 0xc018_5901);
const _: () = assert!(SET_CATEGORY == 0x4004_5910);
const _: () = assert!(SET_THERMAL == 0x4004_5911);
const _: () = assert!(SET_VISIBLE == 0x4288_5912);
const _: () = assert!(SET_SYSAPP == 0x44e8_5913);

/// The errnos of `<asm-generic/errno.h>` that the error codes of lunar do not name.
const EPROTO_NR: c_int = 71;
const EPROTONOSUPPORT_NR: c_int = 93;

fn eproto() -> Error {
    Error::from_errno(-EPROTO_NR)
}

fn eprotonosupport() -> Error {
    Error::from_errno(-EPROTONOSUPPORT_NR)
}

/// Commands per window of one second; the next ones fail with `EAGAIN` until the window ends.
const RATE_LIMIT: u32 = 64;
const RATE_WINDOW_MS: u32 = 1000;

/// The lines of the stats file, in this order.
const OPENS: usize = 0;
const BUSY: usize = 1;
const DENIED: usize = 2;
const IOCTLS: usize = 3;
const REJECTED: usize = 4;
const THROTTLED: usize = 5;
const VISIBLE_DROPPED: usize = 6;
const OWNER_TGID: usize = 7;
const OPENED_MS: usize = 8;
const FEATURES_LINE: usize = 9;
const VISIBLE_SETS: usize = 10;
const VISIBLE_ENTRIES: usize = 11;
const VISIBLE_FOCUS_TGID: usize = 12;
const SYSAPP_SETS: usize = 19;
const SYSAPP_BITS: usize = 20;

/// The lines of the comparison with core/ctx, 13 to 18, written only with core/ctx.
#[cfg(CONFIG_LUNAR_CORE_CTX)]
mod compare_line {
    pub(super) const COMPARES: usize = 13;
    pub(super) const MATCH: usize = 14;
    pub(super) const USERD_ONLY: usize = 15;
    pub(super) const CGROUP_ONLY: usize = 16;
    pub(super) const FOCUS_SAME: usize = 17;
    pub(super) const FOCUS_DIFFER: usize = 18;
}

lunar::core::stats::counters!(static COUNTERS: 21);

/// Counts, except `owner_tgid`, `opened_ms`, `features`, `visible_entries`,
/// `visible_focus_tgid` and `sysapp_count`, which are current values. The `visible_compares`
/// to `visible_focus_differ` lines stay 0 without core/ctx.
static COUNTER_NAMES: [&CStr; 21] = [
    c_str!("opens"),
    c_str!("busy"),
    c_str!("denied"),
    c_str!("ioctls"),
    c_str!("rejected"),
    c_str!("throttled"),
    c_str!("visible_dropped"),
    c_str!("owner_tgid"),
    c_str!("opened_ms"),
    c_str!("features"),
    c_str!("visible_sets"),
    c_str!("visible_entries"),
    c_str!("visible_focus_tgid"),
    c_str!("visible_compares"),
    c_str!("visible_match"),
    c_str!("visible_userd_only"),
    c_str!("visible_cgroup_only"),
    c_str!("visible_focus_same"),
    c_str!("visible_focus_differ"),
    c_str!("sysapp_sets"),
    c_str!("sysapp_count"),
];

/// Whether a file of the node is open; taken outside the session lock, cleared last on release.
static OPEN: AtomicBool = AtomicBool::new(false);

/// A visible task that the daemon handed in.
struct Entry {
    /// The leader of its process, or `None` when the daemon only knows the uid.
    task: Option<ARef<Task>>,
    #[expect(dead_code, reason = "kept for the read interface of a later user")]
    display: u32,
    #[expect(dead_code, reason = "kept for the read interface of a later user")]
    uid: u32,
    #[expect(dead_code, reason = "kept for the read interface of a later user")]
    mode: u32,
    flags: u32,
}

/// The last visible-task table, in the daemon's order.
struct Table {
    entries: [Option<Entry>; MAX_ENTRIES],
    len: usize,
}

impl Table {
    const fn empty() -> Self {
        Table {
            entries: [const { None }; MAX_ENTRIES],
            len: 0,
        }
    }

    /// Empties the table in place, dropping its task references.
    fn clear(&mut self) {
        for entry in self.entries.iter_mut() {
            *entry = None;
        }
        self.len = 0;
    }

    /// Appends an entry; the table has room for every entry that passes the checks.
    fn push(&mut self, entry: Entry) {
        if let Some(slot) = self.entries.get_mut(self.len) {
            *slot = Some(entry);
            self.len += 1;
        }
    }

    fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().take(self.len).flatten()
    }

    /// The thread group of the entry with the global focus; 0 when there is none or it names no
    /// process.
    fn focus(&self) -> i32 {
        self.iter()
            .find(|entry| entry.flags & FOCUS_GLOBAL != 0)
            .and_then(|entry| entry.task.as_ref())
            .map_or(0, |task| task.tgid())
    }
}

/// The state of the one open file.
struct Session {
    category: Option<Provider>,
    thermal: Option<Provider>,
    /// Whether a HELLO with the right ABI succeeded on this file.
    hello: bool,
    /// Start of the rate window, in jiffies, and the commands seen in it.
    window_start: u64,
    window_count: u32,
    visible: Table,
    sysapp: [u32; SYSAPP_WORDS],
    /// The copy of the argument of the running command.
    buf: [u8; BUF_SIZE],
}

impl Session {
    const fn closed() -> Self {
        Session {
            category: None,
            thermal: None,
            hello: false,
            window_start: 0,
            window_count: 0,
            visible: Table::empty(),
            sysapp: [0; SYSAPP_WORDS],
            buf: [0; BUF_SIZE],
        }
    }

    /// Back to the state of a closed file, in place: the session is too large to be built
    /// anew on the stack. Dropping the providers removes them, and core/state recomputes both
    /// items.
    fn close(&mut self) {
        self.category = None;
        self.thermal = None;
        self.hello = false;
        self.window_start = 0;
        self.window_count = 0;
        self.visible.clear();
        self.sysapp = [0; SYSAPP_WORDS];
    }
}

static SESSION: StaticMutex<Session> = StaticMutex::new(Session::closed());

fn provider(topic: Topic) -> Result<Provider> {
    Provider::register(topic, Priority::Userspace, c_str!("userd"))
}

/// Registers the providers and starts the session; on error nothing stays registered.
fn start() -> Result {
    let mut session = SESSION.lock()?;
    // The category provider is dropped, so removed, when the thermal one fails.
    let category = provider(Topic::Category)?;
    let thermal = provider(Topic::Thermal)?;
    session.close();
    session.category = Some(category);
    session.thermal = Some(thermal);
    let tgid = lunar::task::current().tgid();
    COUNTERS.set(OWNER_TGID, u64::try_from(tgid).unwrap_or(0));
    COUNTERS.set(OPENED_MS, u64::from(lunar::time::boot_ms()));
    COUNTERS.inc(OPENS);
    Ok(())
}

/// Counts the command against the rate window; false when it is over the limit.
fn within_rate(session: &mut Session) -> bool {
    let now = lunar::time::jiffies64();
    let window = lunar::time::msecs_to_jiffies(RATE_WINDOW_MS) as u64;
    if session.window_count == 0 || now.wrapping_sub(session.window_start) >= window {
        session.window_start = now;
        session.window_count = 0;
    }
    session.window_count = session.window_count.saturating_add(1);
    session.window_count <= RATE_LIMIT
}

fn hello(session: &mut Session, arg: UserArg) -> Result {
    // Any HELLO that does not succeed leaves the file without a handshake.
    session.hello = false;
    let input = Hello::from_words(UserPtr::from(arg).read::<[u32; 6]>()?);
    if input.flags != 0 {
        return Err(EINVAL);
    }
    let output = Hello {
        kabi: ABI,
        features: FEATURES,
        max_displays: MAX_DISPLAYS as u32,
        max_entries: MAX_ENTRIES as u32,
        ..input
    };
    UserPtr::from(arg).write(&output.words())?;
    if input.abi != ABI {
        return Err(eprotonosupport());
    }
    session.hello = true;
    Ok(())
}

fn set_category(session: &Session, arg: UserArg) -> Result {
    let value = match UserPtr::from(arg).read::<u32>()? {
        0 => Category::Unknown,
        1 => Category::Game,
        2 => Category::Video,
        3 => Category::Camera,
        4 => Category::Navigation,
        5 => Category::Other,
        _ => return Err(EINVAL),
    };
    session
        .category
        .as_ref()
        .ok_or(ENODEV)?
        .report_category(value)
}

fn set_thermal(session: &Session, arg: UserArg) -> Result {
    let value = match UserPtr::from(arg).read::<u32>()? {
        0 => Thermal::Unknown,
        level @ 1..=7 => Thermal::Level(level - 1),
        _ => return Err(EINVAL),
    };
    session
        .thermal
        .as_ref()
        .ok_or(ENODEV)?
        .report_thermal(value)
}

/// Word `index` of a copied argument; 0 past its end, which the callers never reach.
fn word(buf: &[u8], index: usize) -> u32 {
    let mut bytes = [0u8; 4];
    if let Some(src) = buf.get(index * 4..index * 4 + 4) {
        bytes.copy_from_slice(src);
    }
    u32::from_ne_bytes(bytes)
}

/// An entry of `struct lunar_state_visible` as the daemon wrote it.
#[derive(Clone, Copy)]
struct RawEntry {
    display: u32,
    tgid: u32,
    uid: u32,
    mode: u32,
    flags: u32,
}

impl RawEntry {
    fn read(buf: &[u8], index: usize) -> Self {
        let at = 2 + index * ENTRY_WORDS;
        RawEntry {
            display: word(buf, at),
            tgid: word(buf, at + 1),
            uid: word(buf, at + 2),
            mode: word(buf, at + 3),
            flags: word(buf, at + 4),
        }
    }
}

/// Checks the whole visible-task table and returns its entry count; `EINVAL` for the first
/// rule that it breaks, before anything changes.
fn check_visible(buf: &[u8]) -> Result<usize> {
    let nr = word(buf, 0);
    if word(buf, 1) != 0 || nr > MAX_ENTRIES as u32 {
        return Err(EINVAL);
    }
    let nr = nr as usize;
    let mut displays = [0u32; MAX_DISPLAYS];
    let mut focused = [false; MAX_DISPLAYS];
    let mut known = 0;
    let mut global = false;
    for index in 0..nr {
        let entry = RawEntry::read(buf, index);
        if entry.display == INVALID
            || entry.uid == INVALID
            || entry.mode > MODE_MAX
            || entry.flags & !(FOCUS | FOCUS_GLOBAL) != 0
            || (entry.flags & FOCUS_GLOBAL != 0 && entry.flags & FOCUS == 0)
        {
            return Err(EINVAL);
        }
        let mut seen_displays = displays.iter().take(known);
        let slot = match seen_displays.position(|&d| d == entry.display) {
            Some(slot) => slot,
            None => {
                *displays.get_mut(known).ok_or(EINVAL)? = entry.display;
                known += 1;
                known - 1
            }
        };
        if entry.flags & FOCUS != 0 {
            let seen = focused.get_mut(slot).ok_or(EINVAL)?;
            if *seen {
                return Err(EINVAL);
            }
            *seen = true;
        }
        if entry.flags & FOCUS_GLOBAL != 0 {
            if global {
                return Err(EINVAL);
            }
            global = true;
        }
    }
    Ok(nr)
}

/// The leader of the process that an entry names, or `None` for an entry with only a uid;
/// `ESRCH` when the ID names no thread group leader with the entry's real uid.
fn resolve(entry: &RawEntry) -> Result<Option<ARef<Task>>> {
    if entry.tgid == 0 {
        return Ok(None);
    }
    let tgid = i32::try_from(entry.tgid).map_err(|_| ESRCH)?;
    // In the caller's PID namespace: a caller can only name the processes it sees.
    let task = Task::by_vpid(tgid).ok_or(ESRCH)?;
    if task.pid() != task.tgid() || task.uid().into_raw().val != entry.uid {
        return Err(ESRCH);
    }
    Ok(Some(task))
}

fn set_visible(session: &mut Session, arg: UserArg) -> Result {
    let Session { visible, buf, .. } = session;
    let buf = buf.get_mut(..VISIBLE_SIZE).ok_or(EINVAL)?;
    arg.slice(VISIBLE_SIZE).reader().read_slice(buf)?;
    let nr = check_visible(buf)?;
    visible.clear();
    for index in 0..nr {
        let raw = RawEntry::read(buf, index);
        let Ok(task) = resolve(&raw) else {
            COUNTERS.inc(VISIBLE_DROPPED);
            continue;
        };
        visible.push(Entry {
            task,
            display: raw.display,
            uid: raw.uid,
            mode: raw.mode,
            flags: raw.flags,
        });
    }
    let focus = visible.focus();
    COUNTERS.inc(VISIBLE_SETS);
    COUNTERS.set(VISIBLE_ENTRIES, visible.len as u64);
    COUNTERS.set(VISIBLE_FOCUS_TGID, u64::try_from(focus).unwrap_or(0));
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    shadow(visible, focus);
    Ok(())
}

/// Counts how the table agrees with the visible processes of core/ctx (one entry per process)
/// and its global focus with the top app, at the moment the table comes in.
#[cfg(CONFIG_LUNAR_CORE_CTX)]
fn shadow(table: &Table, focus: i32) {
    let mut mine = [0i32; MAX_ENTRIES];
    let mut len = 0;
    for task in table.iter().filter_map(|entry| entry.task.as_ref()) {
        let tgid = task.tgid();
        if mine.iter().take(len).all(|&seen| seen != tgid) {
            if let Some(slot) = mine.get_mut(len) {
                *slot = tgid;
                len += 1;
            }
        }
    }
    let mine = mine.get(..len).unwrap_or(&[]);
    let cgroup = lunar::core::ctx::visible();
    let (mut matched, mut cgroup_only) = (0u64, 0u64);
    for (index, entry) in cgroup.iter().enumerate() {
        let mut earlier = cgroup.iter().take(index);
        if earlier.any(|seen| seen.tgid == entry.tgid) {
            continue;
        }
        if mine.contains(&entry.tgid) {
            matched += 1;
        } else {
            cgroup_only += 1;
        }
    }
    COUNTERS.inc(compare_line::COMPARES);
    COUNTERS.add(compare_line::MATCH, matched);
    let userd_only = (len as u64).saturating_sub(matched);
    COUNTERS.add(compare_line::USERD_ONLY, userd_only);
    COUNTERS.add(compare_line::CGROUP_ONLY, cgroup_only);
    if focus != 0 {
        if let Some(top) = lunar::core::state::top_app() {
            COUNTERS.inc(if top.tgid == focus {
                compare_line::FOCUS_SAME
            } else {
                compare_line::FOCUS_DIFFER
            });
        }
    }
}

fn set_sysapp(session: &mut Session, arg: UserArg) -> Result {
    let Session { sysapp, buf, .. } = session;
    let buf = buf.get_mut(..SYSAPP_SIZE).ok_or(EINVAL)?;
    arg.slice(SYSAPP_SIZE).reader().read_slice(buf)?;
    if word(buf, 0) != 0 || word(buf, SYSAPP_WORDS) & !SYSAPP_LAST_MASK != 0 {
        return Err(EINVAL);
    }
    let mut count = 0u64;
    for (index, slot) in sysapp.iter_mut().enumerate() {
        *slot = word(buf, 1 + index);
        count += u64::from(slot.count_ones());
    }
    COUNTERS.inc(SYSAPP_SETS);
    COUNTERS.set(SYSAPP_BITS, count);
    Ok(())
}

fn command(cmd: u32, arg: UserArg) -> Result {
    let mut session = SESSION.lock()?;
    COUNTERS.inc(IOCTLS);
    if !within_rate(&mut session) {
        COUNTERS.inc(THROTTLED);
        return Err(EAGAIN);
    }
    let ret = match cmd {
        HELLO => hello(&mut session, arg),
        SET_CATEGORY | SET_THERMAL | SET_VISIBLE | SET_SYSAPP if !session.hello => Err(eproto()),
        SET_CATEGORY => set_category(&session, arg),
        SET_THERMAL => set_thermal(&session, arg),
        SET_VISIBLE => set_visible(&mut session, arg),
        SET_SYSAPP => set_sysapp(&mut session, arg),
        _ => Err(ENOTTY),
    };
    if ret.is_err() {
        COUNTERS.inc(REJECTED);
    }
    ret
}

struct Node;

static NODE: Node = Node;

lunar::miscdevice! { static DEVICE: Node = &NODE; }

impl Ioctl for Node {
    fn open(&self) -> Result {
        if !lunar::task::capable(Capability::SYS_ADMIN) {
            COUNTERS.inc(DENIED);
            return Err(EPERM);
        }
        if OPEN
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            COUNTERS.inc(BUSY);
            return Err(EBUSY);
        }
        start().inspect_err(|_| OPEN.store(false, Ordering::Release))
    }

    fn release(&self) {
        if let Ok(mut session) = SESSION.lock() {
            session.close();
            COUNTERS.set(OWNER_TGID, 0);
            COUNTERS.set(OPENED_MS, 0);
            COUNTERS.set(VISIBLE_ENTRIES, 0);
            COUNTERS.set(VISIBLE_FOCUS_TGID, 0);
            COUNTERS.set(SYSAPP_BITS, 0);
        }
        OPEN.store(false, Ordering::Release);
    }

    fn ioctl(&self, cmd: u32, arg: UserArg) -> c_long {
        match command(cmd, arg) {
            Ok(()) => 0,
            Err(error) => error.to_errno() as c_long,
        }
    }

    // Every argument is a pointer to `u32` fields only, so its layout is the same for 32-bit
    // callers and compat_ptr_ioctl only has to convert the pointer.
    const COMPAT_PTR: bool = true;
}

/// Logs a failed step of init; init then fails and leaves no node behind.
fn failed(what: &'static str) -> impl Fn(&Error) {
    move |error| pr_err!("{} failed: {:?}\n", what, error)
}

struct Userd {
    _device: Registration<Node>,
    _file: stats::File<21>,
    _dir: stats::Dir,
}

impl Module for Userd {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        SESSION
            .init(c_str!("lunar_userd"))
            .inspect_err(failed("lock"))?;
        let dir = stats::Dir::get(c_str!("core"), c_str!("userd")).inspect_err(failed("stats"))?;
        let file =
            stats::File::add(&dir, &COUNTER_NAMES, &COUNTERS).inspect_err(failed("stats"))?;
        COUNTERS.set(FEATURES_LINE, u64::from(FEATURES));
        let device = DEVICE
            .register_mode(c_str!("lunar"), 0o600)
            .inspect_err(failed("/dev/lunar"))?;
        Ok(Userd {
            _device: device,
            _file: file,
            _dir: dir,
        })
    }
}
