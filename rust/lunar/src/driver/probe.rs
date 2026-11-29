// SPDX-License-Identifier: GPL-2.0

//! Bus probe errors, including positive legacy rejection statuses.

use core::num::NonZeroU16;
use kernel::error::Error;

/// A failed probe that must not publish driver data.
pub enum ProbeError {
    /// Standard negative kernel errno.
    Errno(Error),
    /// Nonzero positive status passed through to the bus core.
    Rejected(NonZeroU16),
}

impl ProbeError {
    pub(crate) fn status(self) -> i32 {
        match self {
            Self::Errno(error) => error.to_errno(),
            Self::Rejected(status) => i32::from(status.get()),
        }
    }
}

impl From<Error> for ProbeError {
    fn from(error: Error) -> Self {
        Self::Errno(error)
    }
}
