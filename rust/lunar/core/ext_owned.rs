// SPDX-License-Identifier: GPL-2.0

//! The `owned` field of [`task_ext!`](crate::task_ext): one heap value per task.

use core::{
    marker::PhantomData,
    pin::Pin,
    ptr,
    sync::atomic::{
        AtomicPtr,
        Ordering, //
    }, //
};
use lunar::{
    alloc::{
        Flags,
        KBox, //
    },
    error::{
        Error,
        Result, //
    },
    prelude::{
        InPlaceInit,
        PinInit, //
    }, //
};

/// The `owned` field of a [`task_ext!`](crate::task_ext) structure `S`: at most one pinned
/// value of `T` per task, allocated on first use and freed with the task.
///
/// The field holds only a pointer. All-zero bytes are an empty field, and the field has no drop
/// glue: the feature takes the value back in the task's final free with `S::take_final`, and a
/// value that is still published when the area is zeroed (a module's load and unload) leaks.
///
/// It is not an [`ExtField`](super::ExtField): only the `owned` field of a task area declares
/// one, so no process or CPU area, ordinary field, array or nested area can hold one.
///
/// The C equivalent is a `struct t *owner` member of the area: `smp_load_acquire()` to read it,
/// `cmpxchg_release()` from NULL to publish, `kfree()` of a losing candidate, and `xchg()` to
/// NULL in the free path.
#[repr(transparent)]
pub struct Owned<S, T> {
    ptr: AtomicPtr<T>,
    _marker: PhantomData<(fn(S) -> S, T)>,
}

impl<S, T: Send + Sync + 'static> Owned<S, T> {
    /// The published value, if there is one (C `smp_load_acquire(&area->owner)`).
    #[inline]
    pub fn get(&self) -> Option<&T> {
        let value = self.ptr.load(Ordering::Acquire);
        // SAFETY: a non-null pointer comes from a pinned box that `get_or_publish` released here;
        // the box stays allocated and unmoved until `take_final`, which runs in the task's final
        // free, when no borrow of this value remains or can be created. The acquire load pairs
        // with the release of the publication, so the value is initialized.
        unsafe { value.as_ref() }
    }

    /// The published value, after publishing one built from `init` if there is none.
    ///
    /// The initializer is created and run only when the field is empty, in place in a new box
    /// allocated with `flags`. If another CPU publishes first, the candidate is dropped here and
    /// the winner is returned. An allocation or initialization error is returned only when no
    /// value has been published meanwhile.
    ///
    /// In a loadable module, publish only once the module's init can no longer fail, and only in
    /// a module without an exit: the core zeroes the module's areas when it loads and unloads,
    /// which misses tasks that were already reaped but are still referenced, so a later load
    /// would find this load's value in them (see [`task_ext!`](crate::task_ext)).
    pub fn get_or_publish<I: PinInit<T, Error>>(
        &self,
        flags: Flags,
        init: impl FnOnce() -> I,
    ) -> Result<&T> {
        if let Some(value) = self.get() {
            return Ok(value);
        }
        let candidate = match KBox::try_pin_init(init(), flags) {
            Ok(candidate) => candidate,
            Err(err) => return self.get().ok_or(err),
        };
        // SAFETY: the box goes back into a `Pin` below or in `take_final`; its value never moves.
        let raw = KBox::into_raw(unsafe { Pin::into_inner_unchecked(candidate) });
        let published = match self.ptr.compare_exchange(
            ptr::null_mut(),
            raw,
            Ordering::Release,
            Ordering::Acquire,
        ) {
            Ok(_) => raw,
            Err(winner) => {
                // SAFETY: `raw` came from `KBox::into_raw` above and was never published.
                drop(unsafe { Pin::new_unchecked(KBox::from_raw(raw)) });
                winner
            }
        };
        // SAFETY: `published` is this call's value or the winner's, published in the field, and
        // lives as described in `get`; a failed exchange read the winner with acquire ordering.
        Ok(unsafe { &*published })
    }

    /// Takes the published value out of the field (C `xchg(&area->owner, NULL)`).
    ///
    /// A second call returns `None`. The generated `S::take_final(task)` calls this on the area
    /// of `task`.
    ///
    /// # Safety
    ///
    /// `self` must be the field of a task in its final free (C `free_task()`, including the
    /// `android_vh_free_task` vendor hook and the `free:` callback of `task_ext!`), before the
    /// task's storage is released: no reference to the task remains, so no borrow of this value
    /// remains or can be created. The caller drops the box in that context, which can be any
    /// context, hard interrupts and scheduler locks included (and an RCU callback after a failed
    /// fork), so the destruction of `T` must not sleep and must be safe with interrupts disabled
    /// and from an interrupt: no lock that is also taken with interrupts enabled.
    pub unsafe fn take_final(&self) -> Option<Pin<KBox<T>>> {
        let value = self.ptr.swap(ptr::null_mut(), Ordering::Acquire);
        if value.is_null() {
            return None;
        }
        // SAFETY: `value` came from `KBox::into_raw` of a pinned box in `get_or_publish`; the
        // swap removed it from the field, so it is reconstructed once, and the caller guarantees
        // that no borrow of it remains.
        Some(unsafe { Pin::new_unchecked(KBox::from_raw(value)) })
    }
}
