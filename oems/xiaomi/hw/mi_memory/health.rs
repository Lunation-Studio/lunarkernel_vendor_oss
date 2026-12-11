// SPDX-License-Identifier: GPL-2.0-only

//! Issue the fixed diagnostic CDB sequences and format the vendor report.

use core::fmt::{
    self,
    Write, //
};
use lunar::prelude::*;

use crate::ffi::{
    Host,
    Lun, //
};

const REPORT_SIZE: usize = 512;
const READ_BUFFER: [u8; 16] = [0x3c, 0xc1, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0];

fn samsung(lun: &Lun<'_>, data: &mut [u8]) -> Result {
    let osv = [0xc0, 0x40, 0, 0, 1, 0x0c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 28];
    let enter = [
        0xc0, 0, 0x5c, 0x38, 0x23, 0xae, 0x67, 0x68, 0x72, 0, 0, 0, 0, 0, 0, 0,
    ];
    let key = [0xc0, 3, 0x67, 0x68, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let report = [0xc0, 0x40, 0, 0, 1, 0x0a, 0, 0, 0, 0, 0, 0, 0, 0, 0, 76];
    let exit = [0xc0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    lun.execute(&osv, &mut data[..28], false)?;
    if lun.execute(&enter, &mut [], true).is_err() {
        lun.execute(&key, &mut [], true)?;
        lun.execute(&enter, &mut [], true)?;
    }
    let result = lun.execute(&report, &mut data[128..204], false);
    let exit_result = lun.execute(&exit, &mut [], true);
    result.and(exit_result)
}

fn micron(lun: &Lun<'_>, data: &mut [u8]) -> Result {
    let cdb = [0x3b, 0xe1, 0, 0, 0, 0, 0, 44, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut request = [0; 44];
    request[..5].copy_from_slice(&[0xe7, 0x40, 0, 0x10, 1]);
    lun.execute(&cdb, &mut request, true)?;
    lun.execute(&READ_BUFFER, data, false)
}

fn hynix(host: &Host, lun: &Lun<'_>, spec: u16, version: u32, data: &mut [u8]) -> Result {
    host.read_param(9, 0, &mut data[..37])?;
    let mut cdb = [0; 16];
    cdb[0] = 0xd0;
    if spec < 0x400 {
        cdb[1] = 3;
        cdb[2] = b'X';
        cdb[11] = 82;
    } else {
        cdb[1] = 15;
        cdb[2] = b'S';
        cdb[11] = 110;
    }
    let len = if version < 0x400 { 82 } else { 110 };
    let _ = lun.execute(&cdb, &mut data[128..128 + len], false);
    Ok(())
}

fn read_report(
    host: &Host,
    lun: &Lun<'_>,
    vendor: &[u8],
    spec: u16,
    version: u32,
    data: &mut [u8; REPORT_SIZE],
) -> Option<Result> {
    if vendor.starts_with(b"WDC") {
        let cdb = [0x3c, 1, 1, 0x7d, 0x9c, 0x69, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0];
        Some(lun.execute(&cdb, data, false))
    } else if vendor.starts_with(b"TOSHIBA") || vendor.starts_with(b"KIOXIA") {
        let cdb = [0x12, 0x69, 0xc0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        Some(lun.execute(&cdb, data, false).and_then(|()| {
            if data[1] == 0xc0 {
                Ok(())
            } else {
                Err(EIO)
            }
        }))
    } else if vendor.starts_with(b"SAMSUNG") {
        Some(samsung(lun, data))
    } else if vendor.starts_with(b"MICRON") {
        Some(micron(lun, data))
    } else if vendor.starts_with(b"SKhynix") {
        Some(hynix(host, lun, spec, version, data))
    } else if vendor.starts_with(b"XBSTOR") {
        Some(lun.execute(&READ_BUFFER, data, false))
    } else {
        None
    }
}

pub(crate) fn show(out: &mut impl Write) -> fmt::Result {
    let host = match Host::get() {
        Ok(host) => host,
        Err(err) => return writeln!(out, "Fail to get hr, err is: {}", err.to_errno()),
    };
    let lun = match host.lun() {
        Ok(lun) => lun,
        Err(err) => return writeln!(out, "Fail to get hr, err is: {}", err.to_errno()),
    };
    let (vendor, spec, version) = lun.info();
    let mut data = [0u8; REPORT_SIZE];
    match read_report(&host, &lun, &vendor, spec, version, &mut data) {
        Some(Ok(())) => {
            for byte in data {
                write!(out, "{byte:02x}")?;
            }
            writeln!(out)
        }
        Some(Err(err)) => writeln!(out, "Fail to get hr, err is: {}", err.to_errno()),
        None => writeln!(out, "NOT SUPPORTED {}", super::text(&vendor)),
    }
}
