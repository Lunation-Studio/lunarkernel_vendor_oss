// SPDX-License-Identifier: GPL-2.0
// Ported from ACK android17-6.18-2026-06_r75 (ca332eba048a) rust/kernel/irq.rs.
// Changes: crate paths only. `flags` and `request` stay private as in r75; their types are
// re-exported here (`irq::{Flags, Registration, ThreadedRegistration, ...}`).

//! IRQ abstractions.
//!
//! An IRQ is an interrupt request from a device. It is used to get the CPU's
//! attention so it can service a hardware event in a timely manner.
//!
//! The current abstractions handle IRQ requests and handlers, i.e.: it allows
//! drivers to register a handler for a given IRQ line.
//!
//! C header: [`include/linux/device.h`](srctree/include/linux/interrupt.h)

/// Flags to be used when registering IRQ handlers.
#[path = "irq/flags.rs"]
mod flags;

/// IRQ allocation and handling.
#[path = "irq/request.rs"]
mod request;

pub use crate::boxed::register_irq as register;
pub use flags::Flags;

pub use request::{
    Handler,
    IrqRequest,
    IrqReturn,
    Registration,
    ThreadedHandler,
    ThreadedIrqReturn,
    ThreadedRegistration, //
};
