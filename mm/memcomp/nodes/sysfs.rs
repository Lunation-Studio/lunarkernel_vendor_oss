// SPDX-License-Identifier: GPL-2.0-only
//! The two node directories in `/sys/kernel/mm`.

use lunar::prelude::*;
use lunar::sysfs::Group;
use lunar::sysfs::KObj;
use lunar::sysfs::Parent;
use lunar::sysfs::SysfsBuf;

use super::source;

/// A node directory and the three files in it.
struct Dir {
    _files: Group<Files>,
    _kobj: KObj,
}

/// The two node directories; dropping it removes them.
pub(crate) struct Nodes {
    _memcompress: Dir,
    _memcomp: Dir,
}

/// Creates `/sys/kernel/mm/memcompress/` and `/sys/kernel/mm/memcomp/`.
pub(crate) fn register() -> Result<Nodes> {
    let kobj = KObj::new(c"memcompress", Parent::Mm)?;
    let memcompress = Dir {
        _files: Group::new(&kobj, &())?,
        _kobj: kobj,
    };
    let kobj = KObj::new(c"memcomp", Parent::Mm)?;
    let memcomp = Dir {
        _files: Group::new(&kobj, &())?,
        _kobj: kobj,
    };
    Ok(Nodes {
        _memcompress: memcompress,
        _memcomp: memcomp,
    })
}

fn show_stat(_: &(), out: &mut SysfsBuf<'_>) -> Result<usize> {
    super::stat(out, source::stat()).map_err(|_| EINVAL)?;
    Ok(out.len())
}

fn show_compressor(_: &(), out: &mut SysfsBuf<'_>) -> Result<usize> {
    super::compressor(out, source::compressor).map_err(|_| EINVAL)?;
    Ok(out.len())
}

fn show_events(_: &(), out: &mut SysfsBuf<'_>) -> Result<usize> {
    super::events(out, &source::events()).map_err(|_| EINVAL)?;
    Ok(out.len())
}

lunar::sysfs! {
    Files {
        stat {
            perm: read_only,
            show: show_stat,
        },
        compressor {
            perm: read_only,
            show: show_compressor,
        },
        events {
            perm: read_only,
            show: show_events,
        },
    },
}
