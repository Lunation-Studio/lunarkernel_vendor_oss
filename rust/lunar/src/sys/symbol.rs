// SPDX-License-Identifier: GPL-2.0
//! Late-bound function symbols with an owned module reference.
//!
//! Consumers declare the provider ABI in audited FFI code and register the actual
//! call site with `indirect_call!` for kCFI verification.
use crate::bindings;
use crate::ffi::c_void;
use core::ffi::CStr;
use core::marker::PhantomData;
use core::ptr;
use core::sync::atomic::AtomicPtr;
use core::sync::atomic::Ordering;
use kernel::prelude::*;

/// A consumer's audited linker name and function type.
///
/// # Safety
/// A successful lookup of `NAME` must yield a function with the exact C ABI and kCFI
/// type of `Function`. `Function` must be an `unsafe extern "C" fn` pointer with the
/// same representation as the non-null address returned by `__symbol_get`.
pub unsafe trait Provider: Send + Sync + 'static {
    /// Exact C function-pointer type, always unsafe to invoke directly.
    type Function: Copy + Send + Sync;
    /// Linker name, with permanent storage for `__symbol_put`.
    const NAME: &'static CStr;
}

/// A typed provider function and exactly one `__symbol_get` module reference.
pub struct Symbol<S: Provider> {
    function: S::Function,
    _provider: PhantomData<S>,
}

impl<S: Provider> Symbol<S> {
    /// Resolves this audited provider entry.
    #[doc(hidden)]
    pub fn get() -> Option<Self> {
        // SAFETY: the permanent name is terminated; the kernel obtains a strong provider ref.
        let raw = unsafe { bindings::__symbol_get(S::NAME.as_ptr().cast()) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: lookup of S::NAME acquired one reference and S guarantees the function ABI.
        Some(unsafe { Self::from_acquired(raw) })
    }

    /// Adopts one reference from a feature's fixed-name, non-exported builtin resolver.
    ///
    /// # Safety
    /// `raw` must be the non-null address of `S::NAME` with its exact ABI and one owned
    /// module reference balanced by `__symbol_put(S::NAME)`.
    pub unsafe fn from_acquired(raw: *mut c_void) -> Self {
        const { assert!(core::mem::size_of::<S::Function>() == core::mem::size_of::<*mut c_void>()) };
        Self {
            // SAFETY: S guarantees the pointer representation and the caller supplies the
            // matching live function address.
            function: unsafe { core::mem::transmute_copy(&raw) },
            _provider: PhantomData,
        }
    }
}

impl<S: Provider> Drop for Symbol<S> {
    fn drop(&mut self) {
        // SAFETY: balances exactly the successful __symbol_get, after all borrowed calls finish.
        unsafe { bindings::__symbol_put(S::NAME.as_ptr().cast()) };
    }
}

impl<S: Provider> Symbol<S> {
    /// Copies the typed pointer without transferring the reference. Raw invocation must finish
    /// before this handle is dropped and obey the provider's pointer/lifetime contract.
    pub fn function(&self) -> S::Function {
        self.function
    }
}

/// A one-publication provider slot for atomic readers. close permanently seals it, unpublishes,
/// then waits an RCU grace period before releasing the handle. Concurrent resolve cannot publish
/// after close; process-context callers must not close while in an RCU read-side section.
pub struct SymbolSlot<S: Provider> {
    value: AtomicPtr<Symbol<S>>,
}

impl<S: Provider> SymbolSlot<S> {
    /// Declares an empty slot; resolution is optional until a provider becomes live.
    pub const fn new() -> Self {
        Self {
            value: AtomicPtr::new(ptr::null_mut()),
        }
    }

    /// Tries to resolve once, retaining the winning handle until close.
    pub fn resolve(&self) -> Result<bool> {
        if !self.value.load(Ordering::Acquire).is_null() {
            return Ok(false);
        }
        let Some(symbol) = Symbol::<S>::get() else {
            return Ok(false);
        };
        let owned = KBox::into_raw(KBox::new(symbol, GFP_KERNEL)?);
        if self
            .value
            .compare_exchange(ptr::null_mut(), owned, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // SAFETY: failed CAS never published this allocation; we remain its sole owner.
            drop(unsafe { KBox::from_raw(owned) });
            return Ok(false);
        }
        Ok(true)
    }

    /// Publishes an already-acquired handle, including from a fixed builtin resolver.
    pub fn publish(&self, symbol: Symbol<S>) -> Result<bool> {
        let owned = KBox::into_raw(KBox::new(symbol, GFP_KERNEL)?);
        if self
            .value
            .compare_exchange(ptr::null_mut(), owned, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // SAFETY: this failed publication never exposed the allocation to readers.
            drop(unsafe { KBox::from_raw(owned) });
            return Ok(false);
        }
        Ok(true)
    }
}

impl<S: Provider> SymbolSlot<S> {
    /// Borrows a published handle inside RCU; a returned value cannot borrow the handle.
    pub fn with<R>(&self, f: impl FnOnce(&Symbol<S>) -> R) -> Option<R> {
        let _guard = crate::sync::rcu::read_lock();
        let raw = self.value.load(Ordering::Acquire);
        if raw as usize <= 1 {
            return None;
        }
        // SAFETY: published Symbol fields are immutable, including during concurrent clear/close.
        // Those operations drain RCU before releasing this allocation and provider reference.
        Some(f(unsafe { &*raw }))
    }

    /// Unpublishes one provider before its GOING notification completes; permits later reload.
    pub fn clear(&self) {
        let mut raw = self.value.load(Ordering::Acquire);
        loop {
            if raw as usize <= 1 {
                return;
            }
            match self.value.compare_exchange(
                raw,
                ptr::null_mut(),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(current) => raw = current,
            }
        }
        // SAFETY: successful CAS gives sole ownership after existing RCU readers complete.
        unsafe {
            bindings::synchronize_rcu();
            drop(KBox::from_raw(raw));
        }
    }

    /// Stops publication forever and drains readers before symbol_put. May sleep.
    pub fn close(&self) {
        let raw = self.value.swap(1usize as *mut Symbol<S>, Ordering::AcqRel);
        if raw as usize <= 1 {
            return;
        }
        // SAFETY: new readers see closed, old readers retain the allocation via RCU; resolve
        // cannot overwrite the closed sentinel. After the grace period we uniquely own raw.
        unsafe {
            bindings::synchronize_rcu();
            drop(KBox::from_raw(raw));
        }
    }
}

impl<S: Provider> Drop for SymbolSlot<S> {
    fn drop(&mut self) {
        self.close();
    }
}

/// Resolves a function for a type implementing [`symbol::Provider`](crate::symbol::Provider).
#[macro_export]
macro_rules! symbol_get {
    ($provider:ty) => {{
        $crate::symbol::Symbol::<$provider>::get()
    }};
}

/// An untyped late symbol with one provider-module reference. It promises no ABI or
/// argument lifetime: consumers must establish those contracts before any unsafe call.
pub struct RawSymbol {
    name: &'static CStr,
    raw: *mut c_void,
}

// SAFETY: only the reference/name/address move; dereferencing or calling raw remains unsafe.
unsafe impl Send for RawSymbol {}

// SAFETY: shared access only copies the address; symbol_put happens after all handle borrows.
unsafe impl Sync for RawSymbol {}

impl RawSymbol {
    /// Gets a symbol without assigning it a callable Rust type.
    pub fn get(name: &'static CStr) -> Option<Self> {
        // SAFETY: permanent terminated name; the kernel takes the provider module reference.
        let raw = unsafe { bindings::__symbol_get(name.as_ptr().cast()) };
        if raw.is_null() {
            None
        } else {
            Some(Self { name, raw })
        }
    }

    /// Copies the address. Any unsafe call must finish before this handle is dropped.
    pub fn as_ptr(&self) -> *mut c_void {
        self.raw
    }
}

impl Drop for RawSymbol {
    fn drop(&mut self) {
        // SAFETY: balances our successful lookup after all calls borrowing this handle finish.
        unsafe { bindings::__symbol_put(self.name.as_ptr().cast()) };
    }
}
