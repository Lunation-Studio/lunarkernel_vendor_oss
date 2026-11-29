// SPDX-License-Identifier: GPL-2.0

//! I2C driver sample on the `lunar` crate.
//!
//! At load time the C half (`lunar_i2c_soft.c`) adds a fake adapter with a register file and
//! the client `lunar_i2c_dev` at 0x50; then the module registers the Rust I2C driver, which
//! binds the client. Probe runs every call of the `lunar::i2c` transfer API against the
//! register file and prints `i2c ok` when all results match (or the first mismatch):
//!
//! - SMBus byte data at 0x10, word data at 0x20 (read back byte by byte: little-endian), send
//!   and receive byte;
//! - I2C block write and read of 32 bytes at 0x40, and lengths 0 and 33 rejected with EINVAL;
//! - `transfer`: write the register address, then read 4 bytes, in one transaction.
//!
//! Probe also creates a second client, `lunar_i2c_aux` at 0x51, with `lunar::i2c::Registration`
//! and the bound client as its parent device, and prints `aux client 0x51 added`.
//!
//! On `rmmod` the C half removes only the adapter: the I2C core unregisters the clients, which
//! unbinds 0x50 (`unbind`, `drvdata dropped, unregistering the aux client`: dropping the
//! registration unregisters 0x51 before the core gets to it), then the driver is unregistered.
//! At power-off the core calls `shutdown` for the bound client.

use core::sync::atomic::{
    AtomicI32,
    Ordering, //
};
use kernel::{
    bindings,
    c_str, //
};
use lunar::ffi::c_void;
use lunar::{
    device::{
        self,
        Bound,
        Core, //
    },
    devres::Devres,
    driver,
    i2c::{
        self,
        I2cClient,
        Msg, //
    },
    prelude::*, //
};

lunar::module! {
    type: LunarI2c,
    name: "lunar_i2c",
    authors: ["LunarKernel Developers"],
    description: "I2C driver sample on the lunar crate",
    license: "GPL",
}

extern "C" {
    fn lunar_i2c_soft_add() -> *mut c_void;
    fn lunar_i2c_soft_nr(soft: *mut c_void) -> i32;
    fn lunar_i2c_soft_del(soft: *mut c_void);
}

/// The bus number of the C half's adapter, for probe's second client.
static ADAPTER_NR: AtomicI32 = AtomicI32::new(-1);

/// The adapter and client added by the C half.
struct Soft(*mut c_void);

// SAFETY: the pointer is only handed back to `lunar_i2c_soft_del`, from any thread.
unsafe impl Send for Soft {}

// SAFETY: `Soft` has no methods that use the pointer through `&self`.
unsafe impl Sync for Soft {}

impl Soft {
    fn add() -> Result<Self> {
        // SAFETY: an FFI call with no further requirements.
        let soft = unsafe { lunar_i2c_soft_add() };
        // SAFETY: `soft` is a pointer or an `ERR_PTR` from C.
        if unsafe { bindings::IS_ERR(soft) } {
            // SAFETY: `soft` is an `ERR_PTR`.
            let err = unsafe { bindings::PTR_ERR(soft) };
            return Err(Error::from_errno(err as i32));
        }
        // SAFETY: `soft` is a valid pointer from `lunar_i2c_soft_add`.
        ADAPTER_NR.store(unsafe { lunar_i2c_soft_nr(soft) }, Ordering::Relaxed);
        Ok(Soft(soft))
    }
}

impl Drop for Soft {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `lunar_i2c_soft_add` and is deleted only here.
        unsafe { lunar_i2c_soft_del(self.0) };
    }
}

/// Fails with EIO, printing `what`, unless `ok`.
fn check(ok: bool, what: &str) -> Result {
    if ok {
        Ok(())
    } else {
        pr_err!("mismatch: {}\n", what);
        Err(EIO)
    }
}

fn exercise(client: &I2cClient<Bound>) -> Result {
    client.smbus_write_byte_data(0x10, 0xa5)?;
    check(client.smbus_read_byte_data(0x10)? == 0xa5, "byte data")?;

    client.smbus_write_word_data(0x20, 0x1234)?;
    check(client.smbus_read_word_data(0x20)? == 0x1234, "word data")?;
    check(
        client.smbus_read_byte_data(0x20)? == 0x34 && client.smbus_read_byte_data(0x21)? == 0x12,
        "word data little-endian",
    )?;

    // Send byte sets the register pointer; receive byte reads from it.
    client.smbus_write_byte(0x10)?;
    check(client.smbus_read_byte()? == 0xa5, "send/receive byte")?;

    let mut block = [0u8; 32];
    for (i, b) in block.iter_mut().enumerate() {
        *b = 0x80 + i as u8;
    }
    client.smbus_write_i2c_block_data(0x40, &block)?;
    let mut back = [0u8; 32];
    let n = client.smbus_read_i2c_block_data(0x40, &mut back)?;
    check(n == 32 && back == block, "i2c block 32")?;

    let mut big = [0u8; 33];
    check(
        client.smbus_read_i2c_block_data(0x40, &mut []) == Err(EINVAL)
            && client.smbus_read_i2c_block_data(0x40, &mut big) == Err(EINVAL)
            && client.smbus_write_i2c_block_data(0x40, &[]) == Err(EINVAL)
            && client.smbus_write_i2c_block_data(0x40, &big) == Err(EINVAL),
        "i2c block lengths 0 and 33",
    )?;

    let mut four = [0u8; 4];
    let n = client.transfer(&mut [Msg::Write(&[0x40]), Msg::Read(&mut four)])?;
    check(n == 2 && four == [0x80, 0x81, 0x82, 0x83], "transfer")?;

    Ok(())
}

#[pin_data(PinnedDrop)]
struct I2cDriver {
    /// The second client, unregistered when this is dropped or the client unbound.
    #[pin]
    aux: Devres<i2c::Registration>,
}

lunar::i2c_device_table!(
    I2C_TABLE,
    MODULE_I2C_TABLE,
    <I2cDriver as i2c::Driver>::IdInfo,
    [(i2c::DeviceId::new(c_str!("lunar_i2c_dev")), ())]
);

impl i2c::Driver for I2cDriver {
    type IdInfo = ();
    const I2C_ID_TABLE: Option<i2c::IdTable<Self::IdInfo>> = Some(&I2C_TABLE);

    fn probe(client: &I2cClient<Core>, info: Option<&Self::IdInfo>) -> Result<Pin<KBox<Self>>> {
        pr_info!(
            "probe 0x{:02x} (id table match: {})\n",
            client.addr(),
            info.is_some()
        );
        exercise(client)?;
        pr_info!("i2c ok\n");

        let dev: &device::Device<Bound> = client.as_ref();
        let adapter = i2c::I2cAdapter::get(ADAPTER_NR.load(Ordering::Relaxed))?;
        let aux = i2c::Registration::new(
            &adapter,
            &i2c::I2cBoardInfo::new(c_str!("lunar_i2c_aux"), 0x51),
            dev,
        )?;
        let this = KBox::pin_init(try_pin_init!(I2cDriver { aux <- aux }), GFP_KERNEL)?;
        pr_info!("aux client 0x51 added\n");
        Ok(this)
    }

    fn shutdown(client: &I2cClient<Core>, _this: Pin<&Self>) {
        pr_info!("shutdown 0x{:02x}\n", client.addr());
    }

    fn unbind(client: &I2cClient<Core>, _this: Pin<&Self>) {
        pr_info!("unbind 0x{:02x}\n", client.addr());
    }
}

#[pinned_drop]
impl PinnedDrop for I2cDriver {
    fn drop(self: Pin<&mut Self>) {
        pr_info!("drvdata dropped, unregistering the aux client\n");
    }
}

struct LunarI2c {
    // Fields drop in order: the C half removes the adapter (the core unregisters the clients,
    // which unbinds 0x50), then the driver is unregistered.
    _soft: Soft,
    _driver: Pin<KBox<driver::Registration<i2c::Adapter<I2cDriver>>>>,
}

impl kernel::Module for LunarI2c {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let soft = Soft::add()?;
        let driver = KBox::pin_init(
            driver::Registration::new(c_str!("lunar_i2c"), module),
            GFP_KERNEL,
        )?;
        Ok(LunarI2c {
            _soft: soft,
            _driver: driver,
        })
    }
}
