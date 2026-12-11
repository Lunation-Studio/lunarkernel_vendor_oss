// SPDX-License-Identifier: GPL-2.0

//! Runtime coverage of the shared shim layer; qemu/shim-section.sh drives its files.

use core::sync::atomic::{
    AtomicU32,
    Ordering, //
};

use lunar::kthread::{
    Context,
    KThread,
    ThreadFn, //
};

use lunar::mm::{
    stat, //
};

use lunar::module_param::ParamCb;

use lunar::prelude::*;

use lunar::task::CurrentExt;

use lunar::{
    str::CStr,
    sync::Arc, //
};

use lunar::cgroup::{
    current_cpuset_name_matches,
    current_css_name_eq,
    SubsysId, //
};
use lunar::{
    cpu,
    cpufreq,
    procfs,
    task, //
};

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: Shim,
    name: "lunar_shim",
    description: "Shared Rust shim API coverage",
}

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

    fn get(buf: &mut lunar::sysfs::SysfsBuf<'_>) -> Result<usize> {
        buf.write_fmt(format_args!("{}\n", CALLBACK.load(Ordering::Relaxed)))
    }
}

struct Value(AtomicU32);

impl Value {
    fn show(&self, buf: &mut lunar::sysfs::SysfsBuf<'_>) -> Result<usize> {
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
        lunar::error::code::ENOSPC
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

/// Reports the reading task's cpuset name answers; qemu/cpuset-name.sh compares them.
struct CpusetName;

impl procfs::ProcFile for CpusetName {
    fn show(&self, seq: &procfs::SeqFile) -> Result {
        let name = c"background";
        procfs::seq_print!(
            seq,
            "eq={} exact={:?} prefix={:?}\n",
            current_css_name_eq(SubsysId::Cpuset, name),
            current_cpuset_name_matches(name, false),
            current_cpuset_name_matches(name, true)
        );
        Ok(())
    }
}

lunar::params! {
    FLAG: bool {
        default: true,
        symbol: "shim_flag",
    },
    INT: i32 {
        name: signed_value,
        default: -12,
        perm: root_only,
        symbol: "shim_int",
    },
    UINT: u32 {
        name: unsigned_value,
        default: 12,
        symbol: "shim_uint",
    },
    LONG: isize {
        name: long_value,
        default: -34,
        symbol: "shim_long",
    },
    ULONG: usize {
        name: ulong_value,
        default: 34,
        symbol: "shim_ulong",
    },
    TEXT: &CStr {
        default: c"hello",
        perm: read_only,
    },
    shim_callback: Callback {
        name: callback,
        perm: group_read,
        description: "Shared shim callback parameter",
    },
}

lunar::export_var! {
    /// The export_var! control: lunar_shim_user reads it through its C export.
    VALUE: i32 {
        symbol: lunar_shim_value,
        gpl: true,
        default: 41,
    },
}

static CALLBACK: AtomicU32 = AtomicU32::new(7);

static FIRST: Value = Value(AtomicU32::new(11));
static SECOND: Value = Value(AtomicU32::new(22));

static WHOLE: Whole = Whole;

static CPUSET_NAME: CpusetName = CpusetName;

fn rejected_name<T>(result: Result<T>) -> bool {
    matches!(result, Err(error) if error == EINVAL)
}

fn accessors() -> Result {
    let current = task::current();
    pr_info!("SHIM task pid={} uid={} flags={} kswapd={} prio={} comm={} leader_comm={} adj={} frozen={}\n",
        task::current_pid(), task::current_uid(), current.flags(), current.is_kswapd(), current.prio(),
        current.comm_eq(c"insmod"), current.leader_comm_eq(c"insmod"),
        current.leader_oom_score_adj(), task::frozen_state(&current));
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
        current_css_name_eq(SubsysId::Cpuset, c"background")
    );
    ffi::test_memcg();
    ffi::test_folio()?;
    let done = Arc::pin_init(lunar::sync::Completion::new(), GFP_KERNEL)?;
    let thread = KThread::new(c"lunar_shim", Reclaim { done: done.clone() }, GFP_KERNEL)?;
    done.wait_for_completion();
    let result = thread.stop();
    pr_info!("SHIM kthread.stop result={}\n", result);
    Ok(())
}

/// Adds two C integers through the C export wrapper.
#[lunar::export(c_header, id = shim_add)]
fn lunar_shim_add(a: i32, b: i32) -> i32 {
    a + b
}

lunar::sysfs! {
    /// Same group type, installed with two distinct data pointers and on the module kobject.
    Values: Value {
        dir: values,
        value {
            show: Value::show,
            store: Value::store,
        },
        readonly {
            perm: read_only,
            show: Value::show,
        },
    },
}

lunar::proc! {
    PROC_NODES {
        lunar_shim_root {
            file: Whole,
            data: &WHOLE,
            perm: read_only,
        },
    },
}

struct Shim {
    _proc: procfs::Dir,
    _root: procfs::Root,
    _first: lunar::sysfs::Group<Values>,
    _second: lunar::sysfs::Group<Values>,
    _module: lunar::sysfs::Group<Values>,
    _sys: lunar::sysfs::KObj,
    _root_sys: lunar::sysfs::KObj,
    _mm_sys: lunar::sysfs::KObj,
    _power_sys: Option<lunar::sysfs::KObj>,
}

impl lunar::Module for Shim {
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
        let mut proc = procfs::Dir::new(c"lunar_shim")?;
        proc.add_file(c"show", Perm::DEFAULT, data.clone())?;
        proc.add_file(c"whole", Perm::READ_ONLY, &WHOLE)?;
        proc.add_file(c"cpuset", Perm::READ_ONLY, &CPUSET_NAME)?;
        let mut root = PROC_NODES.register()?;
        // Exercise every safe entry point, including paths through independently owned dirs.
        // root is dropped before proc if any regression unexpectedly creates a root path entry.
        for name in [c"", c"lunar_shim/rejected"] {
            if !rejected_name(procfs::Dir::new(name))
                || !rejected_name(root.add_file(name, Perm::READ_ONLY, &WHOLE))
                || !rejected_name(root.add_dir(name))
                || !rejected_name(proc.add_file(name, Perm::READ_ONLY, &WHOLE))
                || !rejected_name(proc.add_dir(name))
            {
                return Err(EINVAL);
            }
        }
        {
            let mut sub = proc.add_dir(c"sub")?;
            for name in [c"", c"sub/rejected"] {
                if !rejected_name(sub.add_file(name, Perm::READ_ONLY, &WHOLE))
                    || !rejected_name(sub.add_dir(name))
                {
                    return Err(EINVAL);
                }
            }
            sub.add_file(c"leaf", Perm::READ_ONLY, &WHOLE)?;
        }
        pr_info!("SHIM proc.names empty=true slash=true\n");
        let sys = lunar::sysfs::KObj::new(c"lunar_shim", lunar::sysfs::Parent::Kernel)?;
        let a = lunar::sysfs::KObj::new(c"a", lunar::sysfs::Parent::Kobj(&sys))?;
        let b = lunar::sysfs::KObj::new(c"b", lunar::sysfs::Parent::Kobj(&sys))?;
        let first = lunar::sysfs::Group::new(&a, &FIRST)?;
        let second = lunar::sysfs::Group::new(&b, &SECOND)?;
        let module_obj = lunar::sysfs::KObj::from_parent(lunar::sysfs::Parent::Module {
            module,
            name: c"lunar_shim",
        })?;
        let module = lunar::sysfs::Group::new(&module_obj, &FIRST)?;
        let root_sys = lunar::sysfs::KObj::new(c"lunar_shim", lunar::sysfs::Parent::Root)?;
        let mm_sys = lunar::sysfs::KObj::new(c"lunar_shim", lunar::sysfs::Parent::Mm)?;
        let power_sys = lunar::sysfs::KObj::new(c"lunar_shim", lunar::sysfs::Parent::Power).ok();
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

impl Drop for Shim {
    fn drop(&mut self) {
        pr_info!("SHIM removing\n");
    }
}
