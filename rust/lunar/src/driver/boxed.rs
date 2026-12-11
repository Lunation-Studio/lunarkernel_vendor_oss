// SPDX-License-Identifier: GPL-2.0

use crate::{
    devres::Devres,
    io::mem::{
        IoMem,
        IoRequest, //
    },
    irq::{
        self,
        IrqRequest, //
    },
    prelude::*, //
};

/// Allocates and registers an interrupt handler, as with `request_irq()`.
pub fn register_irq<'a, T: irq::Handler + 'static>(
    request: IrqRequest<'a>,
    flags: irq::Flags,
    name: &'static CStr,
    handler: impl PinInit<T, Error> + 'a,
) -> Result<Pin<KBox<irq::Registration<T>>>> {
    KBox::pin_init(
        irq::Registration::new(request, flags, crate::compat::driver_name(name), handler),
        GFP_KERNEL,
    )
}

/// Allocates a pinned completion and runs `init_completion()`.
pub fn completion() -> Result<Pin<KBox<Completion>>> {
    Ok(KBox::pin_init(Completion::new(), GFP_KERNEL)?)
}

/// Allocates a device-managed mapping, as with `devm_ioremap_resource()`.
pub fn iomap<const SIZE: usize>(request: IoRequest<'_>) -> Result<Pin<KBox<Devres<IoMem<SIZE>>>>> {
    KBox::pin_init(request.iomap_sized::<SIZE>(), GFP_KERNEL)
}
