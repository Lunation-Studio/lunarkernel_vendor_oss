// SPDX-License-Identifier: GPL-2.0

//! Runtime coverage of the shared shim layer; qemu/shim-section.sh drives its files.

use core::sync::atomic::{
    AtomicU32,
    Ordering, //
};
use kernel::{
    c_str,
    str::CStr,
    sync::Arc, //
};
use lunar::ffi::c_void;
use lunar::kthread::{
    Context,
    KThread,
    ThreadFn, //
};
use lunar::mm::{
    folio,
    stat, //
};
use lunar::module_param::ParamCb;
use lunar::prelude::*;
use lunar::task::CurrentExt;
use lunar::{
    cgroup,
    cpu,
    cpufreq,
    procfs,
    sysfs,
    task, //
};

lunar::module! {
    type: LunarShim,
    name: "lunar_shim",
    authors: ["LunarKernel Developers"],
    description: "Shared Rust shim API coverage",
    license: "GPL",
}

lunar::module_param! { static FLAG: bool = shim_flag; }

lunar::module_param! { static INT: i32 = shim_int; }

lunar::module_param! { static UINT: u32 = shim_uint; }

lunar::module_param! { static LONG: isize = shim_long; }

lunar::module_param! { static ULONG: usize = shim_ulong; }

lunar::module_param! { static TEXT: charp = shim_text; }

lunar::export_var! { VALUE: i32 = lunar_shim_value as shim_value; }

static CALLBACK: AtomicU32 = AtomicU32::new(7);

struct Callback;

impl ParamCb for Callback {
    fn set(value: &CStr) -> Result {
        let value = value
            .to_str()
            .map_err(|_| EINVAL)?
            .trim()
            .parse::<u32>()
            .map_err(|_| EINVAL)?;
        CALLBACK.store(value, Ordering::Relaxed);
        pr_info!("SHIM param.callback write={}\n", value);
        Ok(())
    }

    fn get(buf: &mut sysfs::SysfsBuf<'_>) -> Result<usize> {
        buf.write_fmt(format_args!("{}\n", CALLBACK.load(Ordering::Relaxed)))
    }
}

lunar::module_param_cb! { shim_callback: Callback }

type ShimCallback = Option<unsafe extern "C" fn(i32) -> i32>;

lunar::export! {
    /// Adds two C integers through the C export wrapper.
    fn lunar_shim_add as shim_add(a: i32, b: i32) -> i32 {
        a + b
    }
}

lunar::export! {
    /// Calls a C-compatible callback, for the recursive signature check.
    ///
    /// # Safety
    ///
    /// A non-null callback must remain callable with this prototype for this call.
    unsafe fn lunar_shim_apply(callback: ShimCallback, value: i32) -> i32 => on_lunar_shim_apply;
}

// Keep the recorded indirect call in this handler rather than cloning it into its C bridge.
#[inline(never)]
unsafe fn on_lunar_shim_apply(callback: ShimCallback, value: i32) -> i32 {
    extern "C" fn callback_type(value: i32) -> i32 {
        value
    }
    // Retain a concrete target with the callback's exact C ABI, independently of the call.
    lunar::local_indirect!(on_lunar_shim_apply => callback_type);
    match callback {
        // SAFETY: the C caller supplies a valid callback with the declared prototype.
        Some(callback) => unsafe { callback(value) },
        None => -1,
    }
}

struct Value(AtomicU32);

impl Value {
    fn show(&self, buf: &mut sysfs::SysfsBuf<'_>) -> Result<usize> {
        buf.write_fmt(format_args!("{}\n", self.0.load(Ordering::Relaxed)))
    }

    fn store(&self, input: &[u8]) -> Result<usize> {
        let value = core::str::from_utf8(input)
            .map_err(|_| EINVAL)?
            .trim()
            .parse::<u32>()
            .map_err(|_| EINVAL)?;
        self.0.store(value, Ordering::Relaxed);
        pr_info!("SHIM sysfs.write value={}\n", value);
        Ok(input.len())
    }
}

static FIRST: Value = Value(AtomicU32::new(11));
static SECOND: Value = Value(AtomicU32::new(22));

lunar::kobj_attrs! {
    /// Same group type, installed with two distinct data pointers and on the module kobject.
    group Values for Value {
        name: "values";
        "value": 0o644, show = Value::show, store = Value::store;
        "readonly": 0o444, show = Value::show;
    }
}

impl procfs::ProcFile for Value {
    const WRITE_MAX: usize = 16;

    fn show(&self, seq: &procfs::SeqFile) -> Result {
        procfs::seq_print!(seq, "SHIM proc.show {}\n", self.0.load(Ordering::Relaxed));
        Ok(())
    }

    fn write_data(&self, data: procfs::WriteData<'_>) -> Result<usize> {
        let value = data
            .data_cstr()
            .to_str()
            .map_err(|_| EINVAL)?
            .trim()
            .parse::<u32>()
            .map_err(|_| EINVAL)?;
        self.0.store(value, Ordering::Relaxed);
        pr_info!(
            "SHIM proc.write count={} value={}\n",
            data.data().len(),
            value
        );
        Ok(data.data().len())
    }

    fn too_long(&self, count: usize) -> Error {
        pr_info!("SHIM proc.too_long count={}\n", count);
        kernel::error::code::ENOSPC
    }
}

struct Whole;

impl procfs::ProcFile for Whole {
    const READ_MODE: procfs::ReadMode = procfs::ReadMode::Whole;
    const READ_MAX: usize = 64;

    fn read(&self, buf: &mut [u8]) -> Result<usize> {
        let text = b"SHIM whole abcdefghijklmnopqrstuvwxyz\n";
        buf[..text.len()].copy_from_slice(text);
        Ok(text.len())
    }
}

static WHOLE: Whole = Whole;

fn rejected_name<T>(result: Result<T>) -> bool {
    matches!(result, Err(error) if error == EINVAL)
}

struct Reclaim {
    done: Arc<lunar::sync::Completion>,
}

impl ThreadFn for Reclaim {
    fn run(&self, context: &Context) -> i32 {
        context.set_reclaim_flags(true);
        let on = task::current().is_kswapd();
        context.set_reclaim_flags(false);
        let off = !task::current().is_kswapd();
        pr_info!("SHIM kthread.reclaim on={} off={}\n", on, off);
        self.done.complete_all();
        0
    }
}

extern "C" {
    fn lunar_shim_anon_get(address: *mut usize) -> *mut c_void;
    fn lunar_shim_anon_put(folio: *mut c_void, address: usize);
    fn lunar_shim_memcg_get() -> *mut c_void;
    fn lunar_shim_memcg_put(memcg: *mut c_void);
}

fn accessors() -> Result {
    let current = task::current();
    pr_info!("SHIM task pid={} uid={} flags={} kswapd={} prio={} comm={} leader_comm={} adj={} frozen={}\n",
        task::current_pid(), task::current_uid(), current.flags(), current.is_kswapd(), current.prio(),
        current.comm_eq(c_str!("insmod")), current.leader_comm_eq(c_str!("insmod")),
        current.leader_oom_score_adj(), task::frozen_state(kernel::current!()));
    let before = lunar::time::jiffies64();
    let after = lunar::time::jiffies64();
    pr_info!("SHIM jiffies monotonic={}\n", after >= before);
    pr_info!(
        "SHIM mm node={} raw={} zone={} swap={} high={}\n",
        stat::global_node_page_state(stat::NodeStatItem::InactiveFile),
        stat::global_node_page_state_raw(stat::NodeStatItem::InactiveFile),
        stat::global_zone_page_state(stat::ZoneStatItem::FreePages),
        stat::nr_swap_pages(),
        stat::high_wmark_sum(0)
    );
    let mask = cpu::online_mask()?;
    cpu::set_current_affinity(&mask)?;
    let mut copied = lunar::cpumask::CpumaskVar::try_clone(&mask)?;
    pr_info!("SHIM cpu online={} affinity=ok\n", mask.weight());
    for cpu in cpu::possible_cpus() {
        pr_info!("SHIM cpu id={} capacity={}\n", cpu, cpu::capacity(cpu));
        if let Some(id) = lunar::cpumask::CpuId::from_u32(cpu) {
            copied.clear(id);
            copied.set(id);
            let set = copied.test(id);
            copied.clear(id);
            pr_info!(
                "SHIM cpumask id={} set={} clear={}\n",
                cpu,
                set,
                !copied.test(id)
            );
        }
        match cpufreq::PolicyRef::get(cpu) {
            None => pr_info!("SHIM cpufreq id={} none\n", cpu),
            Some(policy) => {
                pr_info!(
                    "SHIM cpufreq id={} min={} max={} related={} entries={}\n",
                    cpu,
                    policy.cpuinfo_min_freq(),
                    policy.cpuinfo_max_freq(),
                    policy.related_cpus()?.weight(),
                    policy.freq_table().count()
                );
            }
        }
    }
    copied.setall();
    pr_info!(
        "SHIM cpumask full={} empty={}\n",
        copied.full(),
        copied.empty()
    );
    pr_info!(
        "SHIM cgroup background={}\n",
        cgroup::current_css_name_eq(cgroup::SubsysId::Cpuset, c_str!("background"))
    );
    // SAFETY: fixture takes a live css reference before returning; Rust adds two and releases
    // both before the fixture's original reference is put. NULL is handled by the wrapper.
    unsafe {
        let raw = lunar_shim_memcg_get();
        let reference = cgroup::MemCgroupRef::from_raw(raw.cast());
        if let Some(reference) = reference {
            let cloned = reference.clone();
            pr_info!(
                "SHIM memcg reference={}\n",
                reference.as_ptr() == cloned.as_ptr()
            );
            drop(cloned);
            drop(reference);
        } else {
            pr_info!("SHIM memcg disabled\n");
        }
        lunar_shim_memcg_put(raw);
        pr_info!(
            "SHIM memcg null={}\n",
            cgroup::MemCgroupRef::from_raw(core::ptr::null_mut()).is_none()
        );
    }
    let mut address = 0;
    // SAFETY: module init runs in insmod's process context. The fixture returns an owned
    // anonymous folio reference and mapping; both remain live until the paired put.
    unsafe {
        let raw = lunar_shim_anon_get(&mut address);
        if raw.is_null() {
            return Err(ENOMEM);
        }
        pr_info!(
            "SHIM folio anonymous nr_pages={} mapcount={}\n",
            folio::nr_pages(raw.cast()),
            folio::mapcount(raw.cast())
        );
        lunar_shim_anon_put(raw, address);
    }
    let done = Arc::pin_init(lunar::sync::Completion::new(), GFP_KERNEL)?;
    let thread = KThread::new(
        c_str!("lunar_shim"),
        Reclaim { done: done.clone() },
        GFP_KERNEL,
    )?;
    done.wait_for_completion();
    let result = thread.stop();
    pr_info!("SHIM kthread.stop result={}\n", result);
    Ok(())
}

struct LunarShim {
    _proc: procfs::Dir,
    _root: procfs::Root,
    _first: sysfs::Group<Values>,
    _second: sysfs::Group<Values>,
    _module: sysfs::Group<Values>,
    _sys: sysfs::KObj,
    _root_sys: sysfs::KObj,
    _mm_sys: sysfs::KObj,
    _power_sys: Option<sysfs::KObj>,
}

impl kernel::Module for LunarShim {
    fn init(module: &'static ThisModule) -> Result<Self> {
        accessors()?;
        pr_info!(
            "SHIM param initial flag={} int={} uint={} long={} ulong={} text={}\n",
            FLAG.get(),
            INT.get(),
            UINT.get(),
            LONG.get(),
            ULONG.get(),
            !TEXT.get().is_null()
        );
        let (flag, int, uint, long, ulong) =
            (FLAG.get(), INT.get(), UINT.get(), LONG.get(), ULONG.get());
        FLAG.set(!flag);
        INT.set(int.wrapping_add(1));
        UINT.set(uint.wrapping_add(1));
        LONG.set(long.wrapping_add(1));
        ULONG.set(ulong.wrapping_add(1));
        let roundtrip = FLAG.get() != flag
            && INT.get() == int.wrapping_add(1)
            && UINT.get() == uint.wrapping_add(1)
            && LONG.get() == long.wrapping_add(1)
            && ULONG.get() == ulong.wrapping_add(1);
        FLAG.set(flag);
        INT.set(int);
        UINT.set(uint);
        LONG.set(long);
        ULONG.set(ulong);
        pr_info!("SHIM param scalar_roundtrip={}\n", roundtrip);
        if !roundtrip {
            return Err(EINVAL);
        }
        VALUE.set(42);
        if VALUE.get() != 42 {
            return Err(EINVAL);
        }
        VALUE.set(41);
        pr_info!("SHIM export value={}\n", VALUE.get());
        let data = Arc::new(Value(AtomicU32::new(5)), GFP_KERNEL)?;
        let mut proc = procfs::Dir::new(c_str!("lunar_shim"))?;
        proc.add_file(c_str!("show"), 0o644, data.clone())?;
        proc.add_file(c_str!("whole"), 0o444, &WHOLE)?;
        proc.add_file(c_str!("cpuset"), 0o444, &CPUSET_NAME)?;
        let mut root = procfs::Root::new();
        root.add_file(c_str!("lunar_shim_root"), 0o444, &WHOLE)?;
        // Exercise every safe entry point, including paths through independently owned dirs.
        // root is dropped before proc if any regression unexpectedly creates a root path entry.
        for name in [c_str!(""), c_str!("lunar_shim/rejected")] {
            if !rejected_name(procfs::Dir::new(name))
                || !rejected_name(root.add_file(name, 0o444, &WHOLE))
                || !rejected_name(root.add_dir(name))
                || !rejected_name(proc.add_file(name, 0o444, &WHOLE))
                || !rejected_name(proc.add_dir(name))
            {
                return Err(EINVAL);
            }
        }
        {
            let mut sub = proc.add_dir(c_str!("sub"))?;
            for name in [c_str!(""), c_str!("sub/rejected")] {
                if !rejected_name(sub.add_file(name, 0o444, &WHOLE))
                    || !rejected_name(sub.add_dir(name))
                {
                    return Err(EINVAL);
                }
            }
            sub.add_file(c_str!("leaf"), 0o444, &WHOLE)?;
        }
        pr_info!("SHIM proc.names empty=true slash=true\n");
        let sys = sysfs::KObj::new(c_str!("lunar_shim"), sysfs::Parent::Kernel)?;
        let a = sysfs::KObj::new(c_str!("a"), sysfs::Parent::Kobj(&sys))?;
        let b = sysfs::KObj::new(c_str!("b"), sysfs::Parent::Kobj(&sys))?;
        let first = sysfs::Group::new(&a, &FIRST)?;
        let second = sysfs::Group::new(&b, &SECOND)?;
        let module_obj = sysfs::KObj::from_parent(sysfs::Parent::Module {
            module,
            name: c_str!("lunar_shim"),
        })?;
        let module = sysfs::Group::new(&module_obj, &FIRST)?;
        let root_sys = sysfs::KObj::new(c_str!("lunar_shim"), sysfs::Parent::Root)?;
        let mm_sys = sysfs::KObj::new(c_str!("lunar_shim"), sysfs::Parent::Mm)?;
        let power_sys = sysfs::KObj::new(c_str!("lunar_shim"), sysfs::Parent::Power).ok();
        pr_info!(
            "SHIM ready proc=show,whole,sub,root sysfs=kernel,module,root,mm power={}\n",
            power_sys.is_some()
        );
        Ok(Self {
            _proc: proc,
            _root: root,
            _first: first,
            _second: second,
            _module: module,
            _sys: sys,
            _root_sys: root_sys,
            _mm_sys: mm_sys,
            _power_sys: power_sys,
        })
    }
}

impl Drop for LunarShim {
    fn drop(&mut self) {
        pr_info!("SHIM removing\n");
    }
}

/// Reports the reading task's cpuset name answers; qemu/cpuset-name.sh compares them.
struct CpusetName;

impl procfs::ProcFile for CpusetName {
    fn show(&self, seq: &procfs::SeqFile) -> Result {
        let name = c_str!("background");
        procfs::seq_print!(
            seq,
            "eq={} exact={:?} prefix={:?}\n",
            cgroup::current_css_name_eq(cgroup::SubsysId::Cpuset, name),
            cgroup::current_cpuset_name_matches(name, false),
            cgroup::current_cpuset_name_matches(name, true)
        );
        Ok(())
    }
}

static CPUSET_NAME: CpusetName = CpusetName;
