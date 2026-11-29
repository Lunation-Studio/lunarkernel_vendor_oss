// SPDX-License-Identifier: GPL-2.0-only

//! Xiaomi PARTID allocation and CPUCP cache portion configuration.

#![deny(unsafe_code)]

mod ffi;

use core::{
    fmt,
    sync::atomic::{
        fence,
        AtomicU32,
        Ordering, //
    }, //
};
use ffi::{
    Portion,
    Transport, //
};
use lunar::{
    cpu,
    mm::PAGE_SIZE,
    parse,
    prelude::*,
    sync::rcu,
    sysfs::{
        Group,
        KObj,
        Parent,
        SysfsBuf, //
    },
    task::{
        self,
        Pid,
        Task, //
    }, //
};

lunar::module! {
    type: MpamArch,
    name: "mpam_arch",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi MPAM CPU and cache partition control",
    license: "GPL",
}

lunar::oem_slot! {
    /// The task's PARTID, which mpam_policy writes too.
    static SLOT = task_struct.android_oem_data1[5];
}

const FIRST_PARTID: u32 = 16;
const MAX_PARTITIONS: usize = 64;
static PERCENT: [AtomicU32; MAX_PARTITIONS] = [const { AtomicU32::new(0) }; MAX_PARTITIONS];

struct MpamArch {
    _partitions: Option<Partitions>,
    _scmi: Option<ffi::ScmiDriver>,
}

impl Module for MpamArch {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let count = ffi::validate_cpus(MAX_PARTITIONS as u32);
        if count == 0 {
            return Ok(Self {
                _partitions: None,
                _scmi: None,
            });
        }
        let scmi = ffi::ScmiDriver::register()?;
        let partitions = Partitions::create(FIRST_PARTID, count)?;
        // The sysfs files and the transport stay for good from here.
        lunar::module::pin(module);
        // Publish the CPU limit and sysfs before the policy registers hooks.
        ffi::set_initialized();
        Ok(Self {
            _partitions: Some(partitions),
            _scmi: Some(scmi),
        })
    }
}

lunar::export! {
    #[gpl]
    c: "void mpam_write_partid(unsigned int partid)",
    fn mpam_write_partid(partid: u32) => ffi::write_partid;
}

lunar::export! {
    #[gpl]
    c: "unsigned int mpam_get_task_partid(struct task_struct *task)",
    fn mpam_get_task_partid(task: &ffi::TaskArg) -> u32 => export_get_task_partid;
}

lunar::export! {
    #[gpl]
    c: "void mpam_sync_task(struct task_struct *task)",
    fn mpam_sync_task(task: &ffi::TaskArg) => export_sync_task;
}

lunar::export! {
    #[gpl]
    c: "void mpam_set_task_partid(struct task_struct *task, unsigned int partid)",
    fn mpam_set_task_partid(task: &ffi::TaskArg, partid: u32) => export_set_task_partid;
}

fn export_get_task_partid(task: &ffi::TaskArg) -> u32 {
    task_partid(ffi::task(task))
}

fn export_sync_task(task: &ffi::TaskArg) {
    sync_task(ffi::task(task));
}

fn export_set_task_partid(task: &ffi::TaskArg, partid: u32) {
    set_task_partid(ffi::task(task), partid);
}

fn task_partid(task: &Task) -> u32 {
    SLOT.get(task) as u32
}

fn sync_task(task: &Task) {
    ffi::write_partid(task_partid(task));
}

fn set_task_partid(task: &Task, partid: u32) {
    SLOT.set(task, u64::from(partid));
    if task.is_current() {
        sync_task(task);
        return;
    }
    // Publish the new PARTID before testing for a running task.
    fence(Ordering::SeqCst);
    if let Some(cpu) = task.running_cpu() {
        // With IRQs off this sends nothing (EBUSY), as C skipped the call.
        let _ = cpu::call_on(cpu, &|| {
            if task.is_current() {
                sync_task(task);
            }
        });
    }
}

fn set_portion(transport: &mut Transport<'_>, partid: u32, percent: u32, control: u32) -> Result {
    let cached = PERCENT.get(partid as usize).ok_or(EINVAL)?;
    let mut request = [0; 16];
    request[..4].copy_from_slice(&partid.to_le_bytes());
    request[4..8].copy_from_slice(&percent.to_le_bytes());
    request[8..].copy_from_slice(&u64::from(control).to_le_bytes());
    transport.xfer(Portion::Set(&mut request))?;
    cached.store(percent, Ordering::Relaxed);
    Ok(())
}

fn set_defaults(transport: &mut Transport<'_>) {
    for partid in FIRST_PARTID..ffi::partid_count() {
        if let Err(error) = set_portion(transport, partid, 100, 0) {
            pr_warn!(
                "mpam_arch: default for PARTID {} failed ({})\n",
                partid,
                error.to_errno()
            );
        }
    }
}

fn cache_portion(transport: &mut Transport<'_>, partid: u32) -> Result<(u32, u64)> {
    let cached = PERCENT.get(partid as usize).ok_or(EINVAL)?;
    let mut request = u64::from(partid).to_le_bytes();
    let zone = if transport.xfer(Portion::Get(&mut request)).is_ok() {
        u64::from_le_bytes(request)
    } else {
        0
    };
    Ok((cached.load(Ordering::Relaxed), zone))
}

fn parse_uint(input: &[u8]) -> Result<u32> {
    let mut buffer = [0; 7];
    if input.len() >= buffer.len() {
        return Err(EINVAL);
    }
    buffer[..input.len()].copy_from_slice(input);
    let text = CStr::from_bytes_with_nul(&buffer[..=input.len()]).map_err(|_| EINVAL)?;
    parse::kstrtouint(text, 0)
}

fn store_portion(transport: &mut Transport<'_>, partid: u32, input: &[u8]) -> Result {
    if input.len() > 6 || input.contains(&0) {
        return Err(EINVAL);
    }
    let space = input.iter().position(|byte| *byte == b' ').ok_or(EINVAL)?;
    let percent = parse_uint(&input[..space])?;
    let control = parse_uint(&input[space + 1..])?;
    if percent > 100 || control > 5 {
        return Err(EINVAL);
    }
    set_portion(transport, partid, percent, control).map_err(|_| EINVAL)
}

/// A bitmap in the kernel's `%*pbl` list form, such as `0-3,8`; empty for no bits.
struct BitList(u64);

impl fmt::Display for BitList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = self.0;
        let mut separator = "";
        while rest != 0 {
            let first = rest.trailing_zeros();
            let last = first + (rest >> first).trailing_ones() - 1;
            if first == last {
                write!(f, "{separator}{first}")?;
            } else {
                write!(f, "{separator}{first}-{last}")?;
            }
            separator = ",";
            rest = if last == 63 {
                0
            } else {
                rest & (u64::MAX << (last + 1))
            };
        }
        Ok(())
    }
}

/// The PARTID of one `/sys/fs/mpam/partitions/<id>` directory.
struct PartId(u32);

static PART_IDS: [PartId; MAX_PARTITIONS] = {
    let mut ids = [const { PartId(0) }; MAX_PARTITIONS];
    let mut at = 0;
    while at < MAX_PARTITIONS {
        ids[at] = PartId(at as u32);
        at += 1;
    }
    ids
};

lunar::kobj_attrs! {
    group PartitionAttrs for PartId {
        "cpbm": 0o644, show = cpbm_show, store = cpbm_store;
        "tasks": 0o644, show = tasks_show, store = tasks_store;
        "procs": 0o644, show = procs_show, store = procs_store;
    }
}

fn cpbm_show(partition: &PartId, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let mut lock = ffi::TransportGuard::lock();
    let (percent, zone) = cache_portion(&mut lock.transport(), partition.0)?;
    output.write_fmt(format_args!("percent:{} zone:{}\n", percent, BitList(zone)))
}

fn cpbm_store(partition: &PartId, input: &[u8]) -> Result<usize> {
    let mut lock = ffi::TransportGuard::lock();
    store_portion(&mut lock.transport(), partition.0, input)?;
    Ok(input.len())
}

fn tasks_show(partition: &PartId, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let rcu = rcu::read_lock();
    for task in task::processes(&rcu).flat_map(|leader| leader.threads(&rcu)) {
        if task_partid(task) == partition.0 {
            output.write_fmt(format_args!("{}\n", task.pid()))?;
        }
        if output.len() >= PAGE_SIZE - 1 {
            break;
        }
    }
    Ok(output.len())
}

/// Parses a written PID as C `kstrtouint(buf, 0, ..)`; `None` above `INT_MAX`.
fn written_pid(input: &[u8]) -> Result<Option<Pid>> {
    let input = parse::Input::new(input)?;
    let pid = parse::kstrtouint(input.cstr(), 0).map_err(|_| EINVAL)?;
    Ok(Pid::try_from(pid).ok())
}

fn tasks_store(partition: &PartId, input: &[u8]) -> Result<usize> {
    let pid = written_pid(input)?.ok_or(EINVAL)?;
    let task = Task::by_vpid(pid).ok_or(EINVAL)?;
    set_task_partid(&task, partition.0);
    Ok(input.len())
}

fn procs_show(partition: &PartId, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let rcu = rcu::read_lock();
    for task in task::processes(&rcu) {
        if task_partid(task) == partition.0 {
            output.write_fmt(format_args!("{}\n", task.pid()))?;
        }
        if output.len() >= PAGE_SIZE - 1 {
            break;
        }
    }
    Ok(output.len())
}

fn procs_store(partition: &PartId, input: &[u8]) -> Result<usize> {
    let Some(pid) = written_pid(input)? else {
        return Ok(input.len());
    };
    let rcu = rcu::read_lock();
    let current;
    let found;
    let leader: &Task = if pid == 0 {
        current = task::current();
        &current
    } else {
        found = Task::by_vpid(pid);
        match &found {
            Some(task) => task,
            None => return Ok(input.len()),
        }
    };
    for thread in leader.threads(&rcu) {
        set_task_partid(thread, partition.0);
    }
    Ok(input.len())
}

/// `/sys/fs/mpam/partitions/<id>/{cpbm,tasks,procs}` for each PARTID from the first to the
/// supported count.
struct Partitions {
    groups: KVec<Group<PartitionAttrs>>,
    _parent: KObj,
    _root: KObj,
}

impl Partitions {
    fn create(first: u32, count: u32) -> Result<Self> {
        if count as usize > MAX_PARTITIONS {
            return Err(EINVAL);
        }
        let root = KObj::new(c_str!("mpam"), Parent::Fs)?;
        let parent = KObj::new(c_str!("partitions"), Parent::Kobj(&root))?;
        let mut partitions = Self {
            groups: KVec::with_capacity((count.saturating_sub(first)) as usize, GFP_KERNEL)?,
            _parent: parent,
            _root: root,
        };
        for partid in first..count {
            let mut name = [0u8; 12];
            let name = format_name(&mut name, partid)?;
            let dir = KObj::new(name, Parent::Kobj(&partitions._parent))?;
            let group = Group::new(&dir, &PART_IDS[partid as usize])?;
            partitions.groups.push(group, GFP_KERNEL)?;
        }
        Ok(partitions)
    }
}

impl Drop for Partitions {
    fn drop(&mut self) {
        // Remove the directories in reverse order, as the C rollback did.
        while self.groups.pop().is_some() {}
    }
}

/// Writes `partid` in decimal with a NUL into `buffer`.
fn format_name(buffer: &mut [u8; 12], partid: u32) -> Result<&CStr> {
    let mut digits = [0u8; 10];
    let mut value = partid;
    let mut len = 0;
    loop {
        digits[len] = b'0' + (value % 10) as u8;
        len += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for (at, digit) in digits[..len].iter().rev().enumerate() {
        buffer[at] = *digit;
    }
    buffer[len] = 0;
    CStr::from_bytes_with_nul(&buffer[..=len]).map_err(|_| EINVAL)
}
