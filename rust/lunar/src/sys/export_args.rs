// SPDX-License-Identifier: GPL-2.0
//! Native ABI arguments that retain addresses without creating foreign references.
use crate::export::sealed_argument::Sealed;
use crate::export::Argument;

macro_rules! address {
    ($qual:ident) => {
        impl<T: 'static> Sealed for *$qual T {}
        // SAFETY: the adapter copies an address only; dereferencing remains unsafe.
        unsafe impl<T: 'static> Argument for *$qual T {
            type Raw = Self;
            type Borrowed<'a> = Self;
            fn valid(_: Self) -> bool { true }
            unsafe fn from_raw<'a>(raw: Self, _: u32, _: &'a ()) -> Self { raw }
            fn as_raw(&self) -> Self { *self }
        }
    };
}

address!(mut);

address!(const);

impl Sealed for crate::bindings::cpumask {}

// SAFETY: the value is the kernel's generated C cpumask layout, copied without a borrow.
unsafe impl Argument for crate::bindings::cpumask {
    type Raw = Self;
    type Borrowed<'a> = Self;

    fn valid(_: Self) -> bool {
        true
    }

    unsafe fn from_raw<'a>(raw: Self, _: u32, _: &'a ()) -> Self {
        raw
    }

    fn as_raw(&self) -> Self {
        *self
    }
}

macro_rules! callback {
    ($($a:ident),*) => {
        impl<R: 'static, $($a: 'static),*> Sealed for Option<unsafe extern "C" fn($($a),*) -> R> {}
        // SAFETY: Option uses C's nullable function pointer ABI. This adapter never invokes it;
        // the registrant must retain callback code and context until its API unregisters it.
        unsafe impl<R: 'static, $($a: 'static),*> Argument for Option<unsafe extern "C" fn($($a),*) -> R> {
            type Raw = Self;
            type Borrowed<'a> = Self;
            fn valid(_: Self) -> bool { true }
            unsafe fn from_raw<'a>(raw: Self, _: u32, _: &'a ()) -> Self { raw }
            fn as_raw(&self) -> Self { *self }
        }
    };
}

callback!();

callback!(A);

callback!(A, B);

callback!(A, B, C);
