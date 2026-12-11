// SPDX-License-Identifier: GPL-2.0

//! Symmetric ciphers, key material and fscrypt provisioning keys (android16-6.12,
//! `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`).
//!
//! Key bytes live in a [`Secret`], which zeroes them when it is cleared or dropped and never
//! prints them. Fill one in place ([`Secret::fill_random`], [`provisioning_key`]) and clear it
//! where it lies once the key is handed over: moving a filled secret (returning it, boxing
//! it) leaves the old copy behind.
//!
//! ```ignore
//! use lunar::crypto::{Secret, Skcipher};
//!
//! let mut key = Secret::<64>::new();
//! key.fill_random()?;
//! let mut tfm = Skcipher::new(c"xts(aes)")?;
//! tfm.set_key(key.as_bytes())?;
//! key.clear();
//!
//! let mut req = tfm.request()?;
//! let mut iv = [0u8; 16];
//! iv[..8].copy_from_slice(&page_number.to_le_bytes());
//! req.encrypt(&plain, &cipher, &mut iv)?;
//! ```
//!
//! The same in C:
//!
//! ```c
//! u8 key[64];
//! tfm = crypto_alloc_skcipher("xts(aes)", 0, 0);
//! get_random_bytes_wait(key, sizeof(key));
//! crypto_skcipher_setkey(tfm, key, sizeof(key));
//! memzero_explicit(key, sizeof(key));
//!
//! req = skcipher_request_alloc(tfm, GFP_NOIO);
//! sg_init_table(&src, 1);
//! sg_set_page(&src, plain, PAGE_SIZE, 0);
//! sg_init_table(&dst, 1);
//! sg_set_page(&dst, cipher, PAGE_SIZE, 0);
//! skcipher_request_set_callback(req, CRYPTO_TFM_REQ_MAY_BACKLOG |
//!                               CRYPTO_TFM_REQ_MAY_SLEEP, crypto_req_done, &wait);
//! skcipher_request_set_crypt(req, &src, &dst, PAGE_SIZE, iv);
//! ret = crypto_wait_req(crypto_skcipher_encrypt(req), &wait);
//! skcipher_request_free(req);
//! ```

use crate::{
    bindings,
    error::{
        from_err_ptr,
        to_result, //
    },
    mm::Page,
    prelude::*, //
};
use core::{
    ptr::NonNull,
    sync::atomic::{
        compiler_fence,
        Ordering, //
    }, //
};
use kernel::page::PAGE_SIZE;

/// Up to `N` bytes of key material, zeroed when cleared or dropped (C `memzero_explicit()`). It
/// has no `Clone`, `Copy` or `Debug`: key bytes are neither duplicated nor printed.
pub struct Secret<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Secret<N> {
    /// An empty secret.
    pub const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    /// Fills all `N` bytes with random bytes once the random pool is seeded (C
    /// `get_random_bytes_wait()`); `ERESTARTSYS`, and an empty secret, when a signal interrupts
    /// the wait. May sleep.
    pub fn fill_random(&mut self) -> Result {
        self.clear();
        // SAFETY: the buffer is writable for N bytes.
        let ret = unsafe { bindings::secret_random(self.bytes.as_mut_ptr().cast(), N) };
        if ret != 0 {
            self.clear();
            return to_result(ret);
        }
        self.len = N;
        Ok(())
    }

    /// Zeroes the bytes and empties the secret, as dropping it does.
    pub fn clear(&mut self) {
        for byte in self.bytes.iter_mut() {
            // SAFETY: a valid, aligned byte of the buffer; volatile, so the store stays.
            unsafe { core::ptr::write_volatile(byte, 0) };
        }
        compiler_fence(Ordering::SeqCst);
        self.len = 0;
    }

    /// The bytes held.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// The number of bytes held.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the secret holds no bytes.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<const N: usize> Default for Secret<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Drop for Secret<N> {
    fn drop(&mut self) {
        self.clear();
    }
}

/// The fscrypt key specifier type that a provisioning key was added for (the `type` of C
/// `struct fscrypt_provisioning_key_payload`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySpec {
    /// A v1 policy key (`FSCRYPT_KEY_SPEC_TYPE_DESCRIPTOR`).
    Descriptor,
    /// A v2 policy key (`FSCRYPT_KEY_SPEC_TYPE_IDENTIFIER`).
    Identifier,
}

/// The error of [`provisioning_key`] for a key that it does not take (C `-EKEYREJECTED`, which
/// [`code`](crate::error::code) does not list).
pub fn key_rejected() -> Error {
    Error::from_errno(-(bindings::EKEYREJECTED as i32))
}

/// Copies the raw key of the `"fscrypt-provisioning"` key with serial `id` into `out`, as
/// fscrypt's own `get_keyring_key()` does: the key is looked up with the credentials of the
/// calling task (C `lookup_user_key(id, 0, KEY_NEED_SEARCH)`), so the caller must possess it or
/// be allowed to search it. `EINVAL` for an id below 1 (the special keyring ids), `EPERM` from
/// a kernel thread (a workqueue, [`Io::done`](crate::block::io::Io::done)), which would search
/// as the kernel. Fails with the error of the lookup (`ENOKEY`, `EKEYREVOKED`, `EACCES`, ...),
/// and with [`key_rejected`] for a key of another type, a key added for the other specifier
/// type (a v1 key is never used as a v2 key or the other way round) or a key longer than `N`
/// bytes. `out` is empty after a failure. May sleep.
///
/// ```ignore
/// // C: see get_keyring_key() in fs/crypto/keyring.c.
/// let mut raw = Secret::<128>::new();
/// lunar::crypto::provisioning_key(id, KeySpec::Identifier, &mut raw)?;
/// ```
pub fn provisioning_key<const N: usize>(id: i32, spec: KeySpec, out: &mut Secret<N>) -> Result {
    let spec = match spec {
        KeySpec::Descriptor => bindings::lunar_block_io_LUNAR_BLOCK_IO_SPEC_DESCRIPTOR,
        KeySpec::Identifier => bindings::lunar_block_io_LUNAR_BLOCK_IO_SPEC_IDENTIFIER,
    };
    out.clear();
    if id <= 0 {
        return Err(EINVAL);
    }
    let mut len = 0;
    // SAFETY: out is writable for N bytes; the helper writes at most N and sets len only on
    // success.
    to_result(unsafe {
        bindings::key_provisioning(id, spec, out.bytes.as_mut_ptr(), N, &mut len)
    })?;
    out.len = len.min(N);
    Ok(())
}

/// A symmetric key cipher handle (C `struct crypto_skcipher`), freed on drop
/// (C `crypto_free_skcipher()`).
pub struct Skcipher(NonNull<c_void>);

// SAFETY: a cipher handle has no task affinity.
unsafe impl Send for Skcipher {}

// SAFETY: the crypto API allows concurrent requests on one handle; set_key needs `&mut self`.
unsafe impl Sync for Skcipher {}

impl Skcipher {
    /// Allocates a handle of the algorithm `name`, such as `c"xts(aes)"` (C
    /// `crypto_alloc_skcipher(name, 0, 0)`); `ENOENT` when the kernel has no such algorithm.
    /// May sleep.
    pub fn new(name: &CStr) -> Result<Self> {
        // SAFETY: name is NUL-terminated; the helper returns an owned handle or an ERR_PTR.
        let tfm = from_err_ptr(unsafe { bindings::skcipher_alloc(name.as_ptr().cast()) })?;
        NonNull::new(tfm).map(Self).ok_or(ENOMEM)
    }

    /// Sets the key (C `crypto_skcipher_setkey()`); the cipher keeps its own copy.
    pub fn set_key(&mut self, key: &[u8]) -> Result {
        let len = u32::try_from(key.len()).map_err(|_| EINVAL)?;
        // SAFETY: no request uses the handle (requests borrow it); key is readable for len.
        to_result(unsafe { bindings::skcipher_setkey(self.0.as_ptr(), key.as_ptr(), len) })
    }

    /// The IV size of the algorithm in bytes (C `crypto_skcipher_ivsize()`).
    pub fn iv_size(&self) -> usize {
        // SAFETY: the handle is live.
        unsafe { bindings::skcipher_ivsize(self.0.as_ptr()) as usize }
    }

    /// Allocates a request on this handle with `GFP_NOIO` (C `skcipher_request_alloc()`).
    pub fn request(&self) -> Result<Request<'_>> {
        // SAFETY: the handle is live; the request is owned by the result.
        let req = unsafe { bindings::skcipher_request_alloc(self.0.as_ptr()) };
        let req = NonNull::new(req).ok_or(ENOMEM)?;
        Ok(Request { req, tfm: self })
    }
}

impl Drop for Skcipher {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and no request borrows it any more.
        unsafe { bindings::skcipher_free(self.0.as_ptr()) };
    }
}

/// A request of a [`Skcipher`], freed (and zeroed) on drop (C `skcipher_request_free()`).
pub struct Request<'a> {
    req: NonNull<c_void>,
    tfm: &'a Skcipher,
}

// SAFETY: a request has no task affinity; it is used by one task at a time (`&mut self`).
unsafe impl Send for Request<'_> {}

impl Request<'_> {
    /// Encrypts the page `src` into the page `dst` (which may be the same page) with `iv`,
    /// whose length must be [`Skcipher::iv_size`], and waits for the result. The cipher may
    /// update `iv`. May sleep.
    pub fn encrypt(&mut self, src: &Page, dst: &Page, iv: &mut [u8]) -> Result {
        self.crypt(src, dst, iv, true)
    }

    /// Decrypts the page `src` into the page `dst`, as [`Request::encrypt`] encrypts.
    pub fn decrypt(&mut self, src: &Page, dst: &Page, iv: &mut [u8]) -> Result {
        self.crypt(src, dst, iv, false)
    }

    fn crypt(&mut self, src: &Page, dst: &Page, iv: &mut [u8], encrypt: bool) -> Result {
        if iv.len() != self.tfm.iv_size() {
            return Err(EINVAL);
        }
        // SAFETY: the request, both pages and the IV stay borrowed until the helper has waited
        // for the cipher to finish with them.
        to_result(unsafe {
            bindings::skcipher_crypt_page(
                self.req.as_ptr(),
                src.as_ptr(),
                dst.as_ptr(),
                PAGE_SIZE as u32,
                iv.as_mut_ptr(),
                encrypt,
            )
        })
    }
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        // SAFETY: the request is ours and idle (crypt waits for completion).
        unsafe { bindings::skcipher_request_free(self.req.as_ptr()) };
    }
}
