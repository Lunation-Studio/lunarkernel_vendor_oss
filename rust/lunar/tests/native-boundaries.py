#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0
"""Run the real output/lock/registry code with host stand-ins for sleeping kernel locks."""
from pathlib import Path
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
prelude = r'''
#![allow(dead_code, non_camel_case_types)]
extern crate self as kernel;
use std::ffi::c_void;
pub mod str { pub struct CStr(pub &'static [u8]); impl CStr { pub fn as_char_ptr(&self) -> *const i8 { self.0.as_ptr().cast() } } }
#[macro_export]
macro_rules! c_str { ($s:literal) => { { static NAME: crate::str::CStr = crate::str::CStr(concat!($s, "\0").as_bytes()); &NAME } }; }
pub mod prelude {
    pub type Result<T = ()> = std::result::Result<T, i32>;
    pub const EINVAL: i32 = 22; pub const ERANGE: i32 = 34; pub const ENOENT: i32 = 2;
}
pub mod types {
    pub struct Opaque<T>(std::cell::UnsafeCell<std::mem::MaybeUninit<T>>);
    impl<T> Opaque<T> {
        pub const fn uninit() -> Self { Self(std::cell::UnsafeCell::new(std::mem::MaybeUninit::uninit())) }
        pub const fn new(value: T) -> Self { Self(std::cell::UnsafeCell::new(std::mem::MaybeUninit::new(value))) }
        pub fn get(&self) -> *mut T { self.0.get().cast() }
    }
}
pub mod bindings {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    pub struct rw_semaphore { held: AtomicBool }
    pub struct lock_class_key { _value: usize }
    pub static INITIALIZATIONS: AtomicUsize = AtomicUsize::new(0);
    pub unsafe fn __init_rwsem(p: *mut rw_semaphore, _: *const i8, _: *mut lock_class_key) {
        // Stand-in for non-sleeping __init_rwsem; exercise the real publication protocol.
        unsafe { p.write(rw_semaphore { held: AtomicBool::new(false) }) };
        INITIALIZATIONS.fetch_add(1, Ordering::Relaxed);
    }
    pub unsafe fn down_write(p: *mut rw_semaphore) {
        while unsafe { &*p }.held.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() { std::hint::spin_loop(); }
    }
    pub unsafe fn up_write(p: *mut rw_semaphore) { unsafe { &*p }.held.store(false, Ordering::Release); }
    pub unsafe fn down_read(p: *mut rw_semaphore) { unsafe { down_write(p) }; }
    pub unsafe fn up_read(p: *mut rw_semaphore) { unsafe { up_write(p) }; }
}
pub mod sync {
    // Host threads are not preempted onto each other's stacks; the kernel implementation
    // additionally disables local IRQs/preemption around the non-sleeping initializer.
    pub struct IrqPreemptGuard;
    impl IrqPreemptGuard { pub fn new() -> Self { Self } }
    #[path = "RWSEM_PATH"] mod static_rwsem;
    pub use static_rwsem::StaticRwsem;
}
#[path = "OUT_PATH"] mod output;
mod miscdevice {
    use super::*;
    use crate::{prelude::*, str::CStr};
    use std::ptr;
    type c_int = i32;
    #[derive(Clone, Copy)] pub struct UserArg(pub *mut c_void);
    #[derive(Clone, Copy)] pub struct Handler(pub Option<unsafe extern "C" fn(*mut c_void) -> i32>);
    impl Handler { fn call(self, arg: UserArg) -> i32 { unsafe { self.0.unwrap()(arg.0) } } }
    #[derive(Clone, Copy)] pub struct ForeignHandler(pub Handler);
    impl ForeignHandler {
        pub fn is_null(self) -> bool { self.0.0.is_none() }
        pub fn as_raw(self) -> Option<unsafe extern "C" fn(*mut c_void) -> i32> { self.0.0 }
    }
REGISTRY_SOURCE
}
#[test]
fn uninitialized_outputs_can_be_written_or_left_untouched() {
    let mut ret = std::mem::MaybeUninit::<i32>::uninit();
    let mut skip = std::mem::MaybeUninit::<bool>::uninit();
    unsafe { output::Out::from_raw(ret.as_mut_ptr()) }.set(17);
    unsafe { output::Out::from_raw(skip.as_mut_ptr()) }.set(true);
    assert_eq!(unsafe { ret.assume_init() }, 17);
    assert!(unsafe { skip.assume_init() });
    let mut untouched = std::mem::MaybeUninit::<bool>::uninit();
    let _output = unsafe { output::Out::from_raw(untouched.as_mut_ptr()) };
}
#[test]
fn providers_register_before_init_and_race_to_initialize_once() {
    use std::sync::atomic::Ordering;
    static FIRST: miscdevice::Registry<42> = miscdevice::Registry::new();
    static SECOND: miscdevice::Registry<12> = miscdevice::Registry::new();
    unsafe extern "C" fn handler(_: *mut c_void) -> i32 { 19 }
    let start = std::sync::Arc::new(std::sync::Barrier::new(32));
    std::thread::scope(|scope| {
        for _ in 0..32 {
            let start = start.clone();
            scope.spawn(move || {
                start.wait();
                FIRST.register(0x7801, miscdevice::ForeignHandler(miscdevice::Handler(Some(handler)))).unwrap();
                SECOND.register(0x7801, miscdevice::ForeignHandler(miscdevice::Handler(Some(handler)))).unwrap();
            });
        }
    });
    assert_eq!(bindings::INITIALIZATIONS.load(Ordering::Relaxed), 2);
    FIRST.init(c_str!("first_after_registration")).unwrap();
    SECOND.init(c_str!("second_after_registration")).unwrap();
    assert_eq!(bindings::INITIALIZATIONS.load(Ordering::Relaxed), 2);
    assert_eq!(FIRST.call(0x7801, miscdevice::UserArg(std::ptr::null_mut())).unwrap(), 19);
    assert_eq!(SECOND.call(0x7801, miscdevice::UserArg(std::ptr::null_mut())).unwrap(), 19);
}
'''
source = (root / 'src/sys/miscdevice.rs').read_text()
registry = source[source.index('pub struct Registry<const N: usize>'):source.index('/// Instantiates module-owned registrations')]
source = prelude.replace('REGISTRY_SOURCE', registry)
for label, path in [('RWSEM_PATH', 'src/sync/static_rwsem.rs'), ('OUT_PATH', 'src/sys/hooks/out.rs')]:
    source = source.replace(label, str(root / path))
with tempfile.TemporaryDirectory(prefix='lunar-native-boundaries-') as scratch:
    scratch = Path(scratch)
    main = scratch / 'main.rs'
    binary = scratch / 'tests'
    for layout in ['nested', 'facade']:
        code = source
        if layout == 'facade':
            # r75 keeps StaticRwsem at the crate root and re-exports it through sync.
            declaration = f'#[path = "{root}/src/sync/static_rwsem.rs"] mod static_rwsem;'
            code = code.replace(declaration, '').replace(
                'pub use static_rwsem::StaticRwsem;',
                'pub use crate::static_rwsem::StaticRwsem;')
            code += '\n' + declaration + '\n'
        main.write_text(code)
        print(f'Lock module layout: {layout}', flush=True)
        subprocess.run(['rustc', '--edition=2021', '--test', str(main), '-o', str(binary)], check=True)
        subprocess.run([str(binary)], check=True)
    main.write_text(f'#[path = "{root}/src/sys/hooks/out.rs"] mod output;\nfn main() {{ let mut x = 0; let out = unsafe {{ output::Out::from_raw(&mut x) }}; let _ = out.get(); }}\n')
    result = subprocess.run(['rustc', '--edition=2021', str(main), '-o', str(binary)], capture_output=True, text=True)
    assert result.returncode != 0 and 'no method named `get`' in result.stderr, result.stderr
    print('write-only output read negative: PASS')
