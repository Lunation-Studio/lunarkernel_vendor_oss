// SPDX-License-Identifier: GPL-2.0
//! Negative compilation fixture for the shared shim API.

use kernel::{
    c_str,
    error::Result, //
};
use lunar::procfs::Dir;

/// Must fail: the borrowed handle cannot survive its owning directory.
pub fn parent_lifetime() -> Result {
    let mut child;
    {
        let mut parent = Dir::new(c_str!("negative_parent"))?;
        child = parent.add_dir(c_str!("child"))?;
    }
    child.add_dir(c_str!("too_late"))?;
    Ok(())
}
