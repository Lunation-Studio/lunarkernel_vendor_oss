// SPDX-License-Identifier: GPL-2.0
//! Negative compilation fixture for the shared shim API.

use lunar::procfs::Dir;
use lunar::{
    error::Result, //
};

/// Must fail: the borrowed handle cannot survive its owning directory.
pub fn parent_lifetime() -> Result {
    let mut child;
    {
        let mut parent = Dir::new(c"negative_parent")?;
        child = parent.add_dir(c"child")?;
    }
    child.add_dir(c"too_late")?;
    Ok(())
}
