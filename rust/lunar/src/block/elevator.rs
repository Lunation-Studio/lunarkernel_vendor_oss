// SPDX-License-Identifier: GPL-2.0

//! Monomorphized C ABI adapters for blk-mq's native elevator tables.

use super::views::{
    AllocData,
    Bio,
    HardwareContext,
    Queue,
    Request, //
};
use crate::ffi::c_void;
use crate::{
    bindings,
    block_abi,
    sysfs, //
};
use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    mem::{
        align_of,
        size_of,
        transmute,
        MaybeUninit, //
    },
    ptr::{
        self,
        addr_of_mut, //
    },
    sync::atomic::{
        AtomicBool,
        Ordering, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

#[repr(transparent)]
#[cfi_encoding = "9elv_merge"]
struct MergeKind(bindings::elv_merge);

const _: () = assert!(
    size_of::<MergeKind>() == bindings::lunar_block_layout_LUNAR_BLOCK_MERGE_ENUM_SIZE as usize
);

/// Operations called by the block core using its native scheduler lifecycle.
///
/// # Safety
/// Implementations obey blk-mq ownership and locking, including synchronous merge reentry.
/// Insertion consumes the supplied list. Dispatch and request_merge may return only live
/// requests from that queue, with the link and hash state expected by core. Callback borrows
/// must not escape. Initialize intrusive links and private slots before use. With RB neighbors
/// enabled, requests passed to adjacency lookup need valid or cleared RB nodes.
pub unsafe trait ElevatorOps: Sized + 'static {
    /// Per-queue state, retained through `exit`.
    type Data: Sync;

    /// Installs the kernel's RB-tree neighbor functions directly.
    const RB_NEIGHBORS: bool = false;

    /// Dispatches from one scheduler queue rather than per hardware context.
    const SINGLE_QUEUE: bool = false;

    /// Installs hardware-context teardown (core requires a non-null `sched_data`).
    const EXIT_HCTX: bool = false;

    /// Installs the completion hook in addition to finish_request.
    const COMPLETED: bool = false;

    /// Creates state before publication. Initialization may sleep.
    fn init(queue: Queue<'_>) -> Result<Self::Data>;

    /// Initializes address-sensitive state and attaches policies before publication.
    fn start(_ctx: &Context<Self::Data>) -> Result {
        Ok(())
    }

    /// Tears down policies after the core has drained I/O and sysfs.
    fn exit(_ctx: &Context<Self::Data>) {}

    /// Initializes one hardware context after scheduler tags have been installed.
    fn init_hctx(_ctx: &Context<Self::Data>, _hctx: HardwareContext<'_>, _index: u32) -> Result {
        Ok(())
    }

    /// Tears down one initialized hardware context before `exit`.
    fn exit_hctx(_ctx: &Context<Self::Data>, _hctx: HardwareContext<'_>, _index: u32) {}

    /// Handles a depth change for an hctx on r73 or the whole queue on r75.
    fn depth_updated(_ctx: &Context<Self::Data>, _hctx: Option<HardwareContext<'_>>) {}

    /// Attempts to merge a bio, with any required scheduler serialization.
    fn bio_merge(ctx: &Context<Self::Data>, bio: Bio<'_>, segments: u32) -> bool;

    /// Selects a request and native merge kind; none leaves the output untouched.
    fn request_merge<'a>(ctx: &'a Context<Self::Data>, bio: Bio<'_>) -> Option<(Request<'a>, u32)>;

    /// Adjusts the position index after a request changes.
    fn request_merged(ctx: &Context<Self::Data>, rq: Request<'_>, kind: u32);

    /// Removes a request consumed by a merge.
    fn requests_merged(ctx: &Context<Self::Data>, rq: Request<'_>, next: Request<'_>);

    /// Applies the allocation depth limit to the allocator's descriptor.
    fn limit_depth(ctx: &Context<Self::Data>, flags: u32, data: AllocData<'_>);

    /// Initializes the private fields for this use of the request.
    extern "C" fn prepare_request(rq: Request<'_>);

    /// Releases request-specific accounting when the core ceases using the scheduler.
    extern "C" fn finish_request(rq: Request<'_>);

    /// Records completion before finish_request on the normal completion path.
    extern "C" fn completed_request(_rq: Request<'_>, _now: u64) {}

    /// Consumes the core's incoming list with the native insertion flags.
    fn insert_requests(ctx: &Context<Self::Data>, list: &mut Incoming<'_>, flags: u32);

    /// Dispatches a request or returns none.
    fn dispatch(ctx: &Context<Self::Data>) -> Option<Request<'_>>;

    /// Tests for pending work; this can run without scheduler serialization.
    fn has_work(ctx: &Context<Self::Data>) -> bool;
}

/// Exclusive callback-scoped handle to the core's input list head.
pub struct Incoming<'a>(*mut bindings::list_head, PhantomData<&'a mut ()>);

impl Incoming<'_> {
    /// Returns the native list for intrusive operations in scheduler FFI.
    #[inline]
    pub fn as_ptr(&mut self) -> *mut bindings::list_head {
        self.0
    }
}

/// Scheduler state whose address is fixed until teardown.
pub struct Context<T> {
    queue: *mut bindings::request_queue,
    data: T,
}

// SAFETY: queue is immutable here; safe methods return scoped views or shared Sync data.
unsafe impl<T: Sync> Sync for Context<T> {}

impl<T> Context<T> {
    /// Borrows the queue associated with this state.
    #[inline]
    pub fn queue(&self) -> Queue<'_> {
        // SAFETY: block core retains the queue through the state lifetime.
        unsafe { Queue::from_raw(self.queue) }
    }

    /// Borrows shared state without excluding synchronous merge callbacks.
    #[inline]
    pub fn data(&self) -> &T {
        &self.data
    }

    /// Borrows this scheduler's state from a sysfs callback.
    ///
    /// # Safety
    /// The attribute table must belong to the scheduler publishing `Context<T>`.
    #[inline]
    pub unsafe fn from_sysfs(elevator: &sysfs::Elevator) -> &Self {
        // SAFETY: the caller proves the type and core sysfs locking retains the allocation.
        unsafe { &*elevator.data().cast::<Self>() }
    }
}

/// Native table storage for a scheduler's module lifetime.
pub struct Table<E> {
    raw: UnsafeCell<MaybeUninit<bindings::elevator_type>>,
    registered: AtomicBool,
    ops: PhantomData<fn() -> E>,
}

// SAFETY: the claim serializes construction; core locks protect the published native table.
unsafe impl<E: ElevatorOps> Sync for Table<E> {}

impl<E: ElevatorOps> Table<E> {
    /// Creates storage for an unregistered table.
    pub const fn new() -> Self {
        Self {
            raw: UnsafeCell::new(MaybeUninit::uninit()),
            registered: AtomicBool::new(false),
            ops: PhantomData,
        }
    }

    /// Registers the scheduler, with its name, alias and optional attribute table.
    ///
    /// # Safety
    /// Keep the guard until module exit after all queues have dropped their owner pins.
    /// Builtins must honor the same drain. Non-null `attrs` points to a static,
    /// sentinel-terminated attribute table for this scheduler.
    pub unsafe fn register(
        &'static self,
        module: &'static ThisModule,
        name: &'static crate::prelude::CStr,
        alias: &'static crate::prelude::CStr,
        attrs: *mut bindings::elv_fs_entry,
    ) -> Result<Registration<E>> {
        if self.registered.swap(true, Ordering::Acquire) {
            return Err(EBUSY);
        }
        let raw = self.raw.get().cast::<bindings::elevator_type>();
        // SAFETY: the claim gives exclusive unpublished storage. Both C layouts allow zeroed
        // scalar/link fields and null pointers before elv_register. MergeKind has the same
        // ABI as the bound integer but preserves enum elv_merge in the emitted kCFI type.
        // Request is transparent over request*. Keep the request-only callbacks in the C ABI
        // so LLVM cannot replace a trampoline with a differently typed Rust ABI handler.
        let result = unsafe {
            raw.write(MaybeUninit::<bindings::elevator_type>::zeroed().assume_init());
            let ty = &mut *raw;
            ty.elevator_name = name.as_ptr().cast();
            ty.elevator_alias = alias.as_ptr().cast();
            ty.elevator_owner = module.as_ptr();
            ty.elevator_attrs = attrs;
            ty.ops.init_sched = Some(init::<E>);
            ty.ops.exit_sched = Some(exit::<E>);
            ty.ops.init_hctx = Some(init_hctx::<E>);
            ty.ops.exit_hctx = E::EXIT_HCTX.then_some(exit_hctx::<E>);
            ty.ops.depth_updated = Some(depth_updated::<E>);
            ty.ops.bio_merge = Some(bio_merge::<E>);
            ty.ops.request_merge = Some(request_merge::<E>);
            let merged: unsafe extern "C" fn(_, _, MergeKind) = request_merged::<E>;
            ty.ops.request_merged = Some(transmute::<
                _,
                unsafe extern "C" fn(_, _, bindings::elv_merge),
            >(merged));
            ty.ops.requests_merged = Some(requests_merged::<E>);
            ty.ops.limit_depth = Some(limit_depth::<E>);
            let prepare: extern "C" fn(Request<'_>) = E::prepare_request;
            let finish: extern "C" fn(Request<'_>) = E::finish_request;
            let completed: extern "C" fn(Request<'_>, u64) = E::completed_request;
            ty.ops.prepare_request =
                Some(transmute::<_, unsafe extern "C" fn(*mut bindings::request)>(prepare));
            ty.ops.finish_request =
                Some(transmute::<_, unsafe extern "C" fn(*mut bindings::request)>(finish));
            ty.ops.completed_request = E::COMPLETED.then_some(transmute::<
                _,
                unsafe extern "C" fn(*mut bindings::request, u64),
            >(completed));
            ty.ops.insert_requests = Some(insert::<E>);
            ty.ops.dispatch_request = Some(dispatch::<E>);
            ty.ops.has_work = Some(has_work::<E>);
            ty.ops.former_request = E::RB_NEIGHBORS.then_some(bindings::elv_rb_former_request);
            ty.ops.next_request = E::RB_NEIGHBORS.then_some(bindings::elv_rb_latter_request);
            to_result(bindings::elv_register(raw))
        };
        if let Err(error) = result {
            self.registered.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(Registration(self))
    }
}

/// Owns one successful elevator registration.
pub struct Registration<E: ElevatorOps>(&'static Table<E>);

impl<E: ElevatorOps> Drop for Registration<E> {
    fn drop(&mut self) {
        // SAFETY: the guard owns this registration and the module caller guarantees drain.
        unsafe { bindings::elv_unregister(self.0.raw.get().cast()) };
        self.0.registered.store(false, Ordering::Release);
    }
}

#[inline]
unsafe fn data_slot(eq: *mut bindings::elevator_queue) -> *mut *mut c_void {
    // SAFETY: eq is live; bindgen provides the offset from the native private header.
    unsafe {
        eq.byte_add(bindings::lunar_block_layout_LUNAR_BLOCK_ELEVATOR_DATA as usize)
            .cast()
    }
}

#[inline]
unsafe fn context<'a, E: ElevatorOps>(queue: Queue<'a>) -> &'a Context<E::Data> {
    // SAFETY: freeze/quiesce and queue usage retain this installed scheduler and its data.
    unsafe {
        &*data_slot((*queue.as_ptr()).elevator)
            .read()
            .cast::<Context<E::Data>>()
    }
}

unsafe extern "C" fn init<E: ElevatorOps>(
    queue: *mut bindings::request_queue,
    arg: *mut block_abi::Init,
) -> i32 {
    // SAFETY: core serializes setup and supplies the branch-specific init argument.
    let eq = unsafe { block_abi::init(queue, arg) };
    if eq.is_null() {
        return ENOMEM.to_errno();
    }
    // SAFETY: the queue and elevator are both retained and unpublished to I/O by the core.
    let result = unsafe { init_data::<E>(Queue::from_raw(queue), eq) };
    if result.is_err() && block_abi::OWNS_FAILED_INIT {
        // SAFETY: on r73 we own the unpublished elevator's initialized kobject reference.
        unsafe {
            bindings::kobject_put(
                eq.byte_add(bindings::lunar_block_layout_LUNAR_BLOCK_ELEVATOR_KOBJ as usize)
                    .cast(),
            );
        }
    }
    result.map_or_else(|error| error.to_errno(), |()| 0)
}

unsafe fn init_data<E: ElevatorOps>(q: Queue<'_>, eq: *mut bindings::elevator_queue) -> Result {
    type Storage<T> = Context<T>;
    if align_of::<Storage<E::Data>>() > bindings::PAGE_SIZE as usize {
        return Err(EINVAL);
    }
    // SAFETY: init runs in GFP_KERNEL context. This nonzero size is a multiple of its
    // alignment, which kmalloc guarantees up to the largest power-of-two divisor of size.
    let raw = unsafe {
        bindings::block_zalloc(
            size_of::<Storage<E::Data>>(),
            bindings::GFP_KERNEL,
            q.node(),
        )
    }
    .cast::<Storage<E::Data>>();
    if raw.is_null() {
        return Err(ENOMEM);
    }
    let data = match E::init(q) {
        Ok(data) => data,
        Err(error) => {
            // SAFETY: this allocation was not initialized or published.
            unsafe { bindings::kfree(raw.cast()) };
            return Err(error);
        }
    };
    // SAFETY: raw is exclusively owned, aligned storage; only this init owns the slot.
    unsafe {
        raw.write(Context {
            queue: q.as_ptr(),
            data,
        });
        data_slot(eq).write(raw.cast());
    }
    // SAFETY: the context has been fully initialized and this borrow cannot escape start.
    let result = E::start(unsafe { &*raw });
    if result.is_err() {
        // SAFETY: no I/O can see this failed initializer; the initialized context is ours.
        unsafe {
            data_slot(eq).write(ptr::null_mut());
            raw.drop_in_place();
            bindings::kfree(raw.cast());
        }
        return result;
    }
    // SAFETY: setup still excludes I/O and the elevator has valid attached resources.
    unsafe {
        if E::SINGLE_QUEUE {
            bindings::blk_queue_flag_set(bindings::QUEUE_FLAG_SQ_SCHED, q.as_ptr());
        }
        addr_of_mut!((*q.as_ptr()).elevator).write(eq);
    }
    Ok(())
}

unsafe extern "C" fn exit<E: ElevatorOps>(eq: *mut bindings::elevator_queue) {
    // SAFETY: core has drained I/O and sysfs, returning exclusive ownership of the context.
    unsafe {
        let raw = data_slot(eq).read().cast::<Context<E::Data>>();
        E::exit(&*raw);
        raw.drop_in_place();
        bindings::kfree(raw.cast());
    }
}

unsafe extern "C" fn init_hctx<E: ElevatorOps>(
    hctx: *mut bindings::blk_mq_hw_ctx,
    index: u32,
) -> i32 {
    // SAFETY: core installs scheduler data and tags before invoking this hardware callback.
    let ret = unsafe {
        let hctx = HardwareContext::from_raw(hctx);
        E::init_hctx(context::<E>(hctx.queue()), hctx, index)
    };
    ret.map_or_else(|error| error.to_errno(), |()| 0)
}

unsafe extern "C" fn exit_hctx<E: ElevatorOps>(hctx: *mut bindings::blk_mq_hw_ctx, index: u32) {
    // SAFETY: core invokes exit_hctx before removing the installed scheduler or its tags.
    unsafe {
        let hctx = HardwareContext::from_raw(hctx);
        E::exit_hctx(context::<E>(hctx.queue()), hctx, index);
    }
}

unsafe extern "C" fn depth_updated<E: ElevatorOps>(arg: *mut block_abi::Depth) {
    // SAFETY: the branch-specific callback runs during the serialized tag-depth update.
    unsafe {
        let (queue, hctx) = block_abi::depth(arg);
        E::depth_updated(context::<E>(queue), hctx);
    }
}

unsafe extern "C" fn bio_merge<E: ElevatorOps>(
    q: *mut bindings::request_queue,
    bio: *mut bindings::bio,
    segments: u32,
) -> bool {
    // SAFETY: submission owns the bio and holds a queue usage reference through this call.
    unsafe {
        E::bio_merge(
            context::<E>(Queue::from_raw(q)),
            Bio::from_raw(bio),
            segments,
        )
    }
}

unsafe extern "C" fn request_merge<E: ElevatorOps>(
    q: *mut bindings::request_queue,
    out: *mut *mut bindings::request,
    bio: *mut bindings::bio,
) -> i32 {
    // SAFETY: elv_merge supplies a live bio and an exclusive, potentially uninitialized output.
    unsafe {
        let Some((rq, kind)) =
            E::request_merge(context::<E>(Queue::from_raw(q)), Bio::from_raw(bio))
        else {
            return 0;
        };
        out.write(rq.as_ptr());
        kind as i32
    }
}

unsafe extern "C" fn request_merged<E: ElevatorOps>(
    q: *mut bindings::request_queue,
    rq: *mut bindings::request,
    kind: MergeKind,
) {
    // SAFETY: the merge caller retains the queue and request through this callback.
    unsafe {
        E::request_merged(
            context::<E>(Queue::from_raw(q)),
            Request::from_raw(rq),
            kind.0,
        )
    };
}

unsafe extern "C" fn requests_merged<E: ElevatorOps>(
    q: *mut bindings::request_queue,
    rq: *mut bindings::request,
    next: *mut bindings::request,
) {
    // SAFETY: the merge caller retains both requests until this callback returns.
    unsafe {
        E::requests_merged(
            context::<E>(Queue::from_raw(q)),
            Request::from_raw(rq),
            Request::from_raw(next),
        )
    };
}

unsafe extern "C" fn limit_depth<E: ElevatorOps>(
    flags: bindings::blk_opf_t,
    data: *mut bindings::blk_mq_alloc_data,
) {
    // SAFETY: the allocator owns this descriptor and retains the installed scheduler.
    unsafe {
        let data = AllocData::from_raw(data);
        E::limit_depth(context::<E>(data.queue()), flags, data);
    }
}

unsafe extern "C" fn insert<E: ElevatorOps>(
    hctx: *mut bindings::blk_mq_hw_ctx,
    list: *mut bindings::list_head,
    flags: bindings::blk_insert_t,
) {
    // SAFETY: core hands over exclusive access to the incoming list and retains the queue.
    let ctx = unsafe { context::<E>(HardwareContext::from_raw(hctx).queue()) };
    E::insert_requests(ctx, &mut Incoming(list, PhantomData), flags);
}

unsafe extern "C" fn dispatch<E: ElevatorOps>(
    hctx: *mut bindings::blk_mq_hw_ctx,
) -> *mut bindings::request {
    // SAFETY: quiescing drains this dispatch section before the scheduler can be removed.
    let ctx = unsafe { context::<E>(HardwareContext::from_raw(hctx).queue()) };
    E::dispatch(ctx).map_or(ptr::null_mut(), Request::as_ptr)
}

unsafe extern "C" fn has_work<E: ElevatorOps>(hctx: *mut bindings::blk_mq_hw_ctx) -> bool {
    // SAFETY: core retains the scheduler during dispatch; has_work is explicitly lockless.
    E::has_work(unsafe { context::<E>(HardwareContext::from_raw(hctx).queue()) })
}
