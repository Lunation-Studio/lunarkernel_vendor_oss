// SPDX-License-Identifier: GPL-2.0

//! The UFS request block that the UFS command hooks pass, and the SCSI command it carries.

use crate::{
    bindings,
    block::DataOp, //
};
use core::marker::PhantomData;

/// A UFS request block (`struct ufshcd_lrb`, one per tag), live for a hook call.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Lrb<'a>(*mut bindings::ufshcd_lrb, PhantomData<&'a ()>);

impl Lrb<'_> {
    /// Borrows a raw hook argument.
    ///
    /// # Safety
    /// The pointer is non-null, and the block and the SCSI command it carries stay live for
    /// `'a`.
    #[inline]
    pub unsafe fn from_raw(raw: *mut bindings::ufshcd_lrb) -> Self {
        Self(raw, PhantomData)
    }

    /// The block's address, as a key that is never followed. Blocks are per tag, so the key
    /// comes back for the next command on the same tag.
    #[inline]
    pub fn key(self) -> usize {
        self.0 as usize
    }

    /// The SCSI command of the block (`lrb->cmd`); `None` for a device or task management
    /// request, which carries none.
    #[inline]
    pub fn command(self) -> Option<Command> {
        let mut opcode = 0;
        let mut len = 0;
        // SAFETY: the view keeps the block and its command live; the helper writes both
        // outputs only when it returns true.
        unsafe { bindings::ufs_command(self.0, &mut opcode, &mut len) }
            .then_some(Command { opcode, len })
    }
}

/// The SCSI command of a UFS request block, as [`Lrb::command`] reads it.
#[derive(Clone, Copy, Debug)]
pub struct Command {
    /// The operation code, the first byte of the CDB (`cmd->cmnd[0]`).
    pub opcode: u8,
    /// The data length (C `scsi_bufflen()`).
    pub len: u32,
}

impl Command {
    /// The data operation of a `READ` or `WRITE` command of 6, 10 or 16 bytes; `None` for
    /// any other command.
    #[inline]
    pub fn data_op(self) -> Option<DataOp> {
        match u32::from(self.opcode) {
            bindings::lunar_scsi_op_LUNAR_SCSI_READ_6
            | bindings::lunar_scsi_op_LUNAR_SCSI_READ_10
            | bindings::lunar_scsi_op_LUNAR_SCSI_READ_16 => Some(DataOp::Read),
            bindings::lunar_scsi_op_LUNAR_SCSI_WRITE_6
            | bindings::lunar_scsi_op_LUNAR_SCSI_WRITE_10
            | bindings::lunar_scsi_op_LUNAR_SCSI_WRITE_16 => Some(DataOp::Write),
            _ => None,
        }
    }
}
