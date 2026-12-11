// SPDX-License-Identifier: GPL-2.0

/// Unix permission bits for a kernel interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Perm(u16);

impl Perm {
    /// Everyone can read.
    pub const READ_ONLY: Self = Self(0o444);
    /// Only root can read or write.
    pub const ROOT_ONLY: Self = Self(0o600);
    /// Only root can read.
    pub const ROOT_READ: Self = Self(0o400);
    /// Only root can write.
    pub const ROOT_WRITE: Self = Self(0o200);
    /// Root and the group can read or write.
    pub const GROUP_RW: Self = Self(0o660);
    /// Root can read or write, and the group can read.
    pub const GROUP_READ: Self = Self(0o640);
    /// Everyone can read, and only root can write.
    pub const DEFAULT: Self = Self(0o644);

    /// Preserves explicit mode bits, including special bits on interfaces that accepted them.
    pub const fn octal(mode: u16) -> Self {
        Self(mode)
    }

    /// Returns the mode bits passed to the kernel.
    pub const fn mode(self) -> u16 {
        self.0
    }

    /// Applies C's `VERIFY_OCTAL_PERMISSIONS` checks for module parameters.
    pub(crate) const fn verified(self) -> Self {
        let mode = self.0;
        assert!(mode <= 0o777);
        assert!(((mode >> 6) & 4) >= ((mode >> 3) & 4));
        assert!(((mode >> 3) & 4) >= (mode & 4));
        assert!(((mode >> 6) & 2) >= ((mode >> 3) & 2));
        assert!(mode & 2 == 0);
        self
    }
}
