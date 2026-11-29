// SPDX-License-Identifier: GPL-2.0

//! Raw messages in a separate module to preserve the existing I2C export names.

use super::I2cClient;
use crate::{
    bindings,
    device::Bound,
    prelude::*, //
};
use kernel::error::to_result;

/// A borrowed raw message. The data stays exclusively borrowed through the transaction.
pub struct RawMessage<'a> {
    addr: u16,
    flags: u16,
    data: &'a mut [u8],
}

impl<'a> RawMessage<'a> {
    /// Describes a write without copying. Flags that require a different buffer contract are rejected.
    pub fn write(addr: u16, flags: u16, data: &'a mut [u8]) -> Self {
        Self {
            addr,
            flags: flags & !(bindings::I2C_M_RD as u16),
            data,
        }
    }

    /// Describes a read without copying. Flags that require a different buffer contract are rejected.
    pub fn read(addr: u16, flags: u16, data: &'a mut [u8]) -> Self {
        Self {
            addr,
            flags: flags | bindings::I2C_M_RD as u16,
            data,
        }
    }
}

impl I2cClient<Bound> {
    /// Executes raw messages in one adapter transaction, preserving repeated starts.
    /// Returns the number of completed messages, including a possible short transfer.
    pub fn transfer_raw<const N: usize>(
        &self,
        messages: &mut [RawMessage<'_>; N],
    ) -> Result<usize> {
        const INCOMPATIBLE: u16 = (bindings::I2C_M_DMA_SAFE | bindings::I2C_M_RECV_LEN) as u16;
        let count = i32::try_from(N).map_err(|_| EINVAL)?;
        let mut raw: [bindings::i2c_msg; N] = core::array::from_fn(|_| Default::default());
        for (message, desc) in messages.iter_mut().zip(raw.iter_mut()) {
            if message.flags & INCOMPATIBLE != 0 {
                return Err(EINVAL);
            }
            *desc = bindings::i2c_msg {
                addr: message.addr,
                flags: message.flags,
                len: message.data.len().try_into().map_err(|_| EINVAL)?,
                buf: message.data.as_mut_ptr(),
            };
        }
        let transferred =
            // SAFETY: the client retains the adapter, buffers are valid and exclusive, and
            // incompatible variable-length and DMA-safe flags were rejected above.
            unsafe { bindings::i2c_transfer((*self.as_raw()).adapter, raw.as_mut_ptr(), count) };
        to_result(transferred)?;
        Ok(transferred as usize)
    }
}
