// SPDX-License-Identifier: GPL-2.0
//! Stock block-workqueue policy with native hooks, procfs and final restricted init.
#![deny(unsafe_code)]
use core::sync::atomic::{
    AtomicBool,
    Ordering, //
};
use kernel::c_str;
use lunar::ffi::c_ulong;
use lunar::{
    prelude::*,
    procfs::{
        ProcFile,
        Root,
        SeqFile,
        WriteData, //
    },
    task::CurrentExt,
    vendor_hook::Registration,
    workqueue::{
        Attrs,
        Queue,
        QueueSlot, //
    }, //
};

mod ffi;

lunar::module! {
    type: DynamicPriority,
    name: "mi_wq_dynamic_priority",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi realtime block workqueue redirection, in Rust",
    license: "GPL",
    restricted_hooks: [CreateWorker => &HOOK, AllocAndLink => &HOOK],
    restricted_failure: disable,
}

const MI_HIPRI: u32 = 1 << 14;
static ENABLED: AtomicBool = AtomicBool::new(true);
static READY: AtomicBool = AtomicBool::new(false);
static QUEUE: QueueSlot = QueueSlot::new();

struct Hook;

static HOOK: Hook = Hook;

fn redirect(delay: c_ulong) -> bool {
    delay == 0
        && ENABLED.load(Ordering::Acquire)
        && READY.load(Ordering::Acquire)
        && lunar::task::in_task()
        && lunar::task::current().prio() as u32 <= 99
}

lunar::vendor_hook! {
    struct Delay: android_vh_blk_mq_delay_run_hw_queue(
        _hook: &Hook,
        _cpu,
        hctx,
        delay,
        skip,
    ) => on_delay;
}

fn on_delay(
    _hook: &Hook,
    _cpu: i32,
    hctx: &lunar::workqueue::HardwareContext,
    delay: lunar::ffi::c_ulong,
    skip: &mut bool,
) {
    *skip = redirect(delay) && QUEUE.get().is_some_and(|queue| hctx.queue_run(queue));
}

lunar::vendor_hook! {
    struct Requeue: android_vh_blk_mq_kick_requeue_list(
        _hook: &Hook,
        queue,
        delay,
        skip,
    ) => on_requeue;
}

fn on_requeue(
    _hook: &Hook,
    queue: &lunar::workqueue::RequestQueue,
    delay: lunar::ffi::c_ulong,
    skip: &mut bool,
) {
    *skip = redirect(delay)
        && QUEUE
            .get()
            .is_some_and(|target| queue.queue_requeue(target));
}

lunar::restricted_vendor_hook! {
    struct CreateWorker: android_rvh_create_worker(_hook: &Hook, task, attrs) => on_create_worker;
}

fn on_create_worker(
    _hook: &Hook,
    task: Option<&kernel::task::Task>,
    attrs: Option<&lunar::workqueue::WorkqueueAttrs>,
) {
    if let (Some(task), Some(attrs)) = (task, attrs) {
        if attrs.nice() == -1000 {
            use lunar::task::TaskExt;
            task.sched_set_fifo_low();
            task.set_user_nice(-20);
        }
    }
}

lunar::restricted_vendor_hook! {
    struct AllocAndLink: android_rvh_alloc_and_link_pwqs(
        _hook: &Hook,
        queue,
        ret,
        skip,
    ) => on_alloc_and_link;
}

fn on_alloc_and_link(
    _hook: &Hook,
    queue: Option<&lunar::workqueue::LockedWorkqueue>,
    ret: lunar::hooks::Out<'_, i32>,
    skip: &mut bool,
) {
    *skip = false;
    let Some(queue) = queue else {
        return;
    };
    if ffi::flags(queue.queue()) & MI_HIPRI == 0 {
        return;
    }
    let Ok(mut attrs) = Attrs::new() else {
        pr_err!("sfi_v3: alloc_workqueue_attrs failed.\n");
        return;
    };
    attrs.set_nice(-1000);
    ret.set(queue.apply(&attrs));
    *skip = true;
}

impl ProcFile for Hook {
    const WRITE_MAX: usize = 64;
    const COPY_BEFORE_LIMIT: bool = true;

    fn show(&self, seq: &SeqFile) -> Result {
        lunar::procfs::seq_print!(seq, "{}\n", u8::from(ENABLED.load(Ordering::Acquire)));
        Ok(())
    }

    fn write_data(&self, data: WriteData<'_>) -> Result<usize> {
        if data.data().len() >= 64 {
            return Err(EINVAL);
        }
        let value = lunar::parse::kstrtou64(data.data_cstr(), 10)?;
        let enabled = value == 1;
        ENABLED.store(enabled, Ordering::Release);
        if enabled {
            pr_err!("mikblockd_enabled is  true.\n");
        } else {
            pr_err!("mikblockd_enabled is false.\n");
        }
        Ok(data.data().len())
    }
}

fn probe_flags(format: &[u8], old: u64) -> u64 {
    if format.starts_with(b"kverityd") && old as u32 != 0x401a {
        return 0x401a;
    }
    if format.starts_with(b"loop") && old as u32 != 0x4006 {
        return 0x4006;
    }
    old
}

struct DynamicPriority {
    delay: Option<Registration<Delay>>,
    requeue: Option<Registration<Requeue>>,
    _proc: Root,
    _probe: ffi::AllocProbe,
    queue: Option<Queue>,
    attrs: Option<Attrs>,
}

impl kernel::Module for DynamicPriority {
    fn init(_: &'static ThisModule) -> Result<Self> {
        let delay = Registration::<Delay>::new_static(&HOOK).inspect_err(|error| {
            pr_err!(
                "register_trace_android_vh_blk_mq_delay_run_hw_queue failed! ret={}\n",
                error.to_errno()
            );
        })?;
        let requeue = Registration::<Requeue>::new_static(&HOOK).inspect_err(|error| {
            pr_err!(
                "register_trace_android_vh_blk_mq_kick_requeue_list failed! ret={}\n",
                error.to_errno()
            );
        })?;
        let mut proc = Root::new();
        proc.add_file(c_str!("mikblockd_enable"), 0o664, &HOOK)
            .inspect_err(|_| {
                pr_err!("fail to create file node\n");
            })?;
        let queue = Queue::new(c_str!("mikblockd"), 0x401a, 0).inspect_err(|_| {
            pr_err!("alloc  mi_kblockd_workqueue fail!\n");
        })?;
        let probe = ffi::AllocProbe::new().inspect_err(|error| {
            pr_err!(
                "register_kprobe alloc_workqueue failed, returned {}\n",
                error.to_errno()
            );
        })?;
        let mut attrs = Attrs::new()?;
        attrs.set_nice(-1000);
        Ok(Self {
            delay: Some(delay),
            requeue: Some(requeue),
            _proc: proc,
            _probe: probe,
            queue: Some(queue),
            attrs: Some(attrs),
        })
    }
}

impl lunar::vendor_hook::RestrictedModule for DynamicPriority {
    fn disable(&mut self) {
        READY.store(false, Ordering::Release);
        ENABLED.store(false, Ordering::Release);
        pr_err!("register_mi_wq_dynprio_vendor_hooks failed.\n");
    }

    fn after_restricted(&mut self) -> Result {
        let queue = self.queue.take().ok_or(ENODEV)?;
        let attrs = self.attrs.take().ok_or(ENODEV)?;
        QUEUE.publish(queue)?;
        kernel::error::to_result(QUEUE.get().ok_or(ENODEV)?.apply(&attrs))?;
        READY.store(true, Ordering::Release);
        Ok(())
    }
}

impl Drop for DynamicPriority {
    fn drop(&mut self) {
        READY.store(false, Ordering::Release);
        self.delay.take();
        self.requeue.take();
    }
}
