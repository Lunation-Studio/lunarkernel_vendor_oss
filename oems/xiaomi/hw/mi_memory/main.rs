// SPDX-License-Identifier: GPL-2.0-only

//! Format the Xiaomi DDR and UFS diagnostic interfaces.

#![deny(unsafe_code)]

use core::fmt::{
    self,
    Write, //
};

use lunar::prelude::*;

use lunar::procfs::{
    self,
    seq_print,
    ProcFile,
    SeqFile, //
};

use ffi::{
    Host,
    DESC_MAX, //
};

mod ffi;
mod health;

lunar::module! {
    type: MemoryInfo,
    name: "mi_memory",
    description: "Interface for xiaomi memory",
}

const DEVICE_DESC: u8 = 0;

const STRING_DESC: u8 = 5;

const GEOMETRY_DESC: u8 = 7;

const HEALTH_DESC: u8 = 9;

const HEALTH_FIELDS: &[(usize, usize, &str)] = &[
    (0, 1, "bLength"),
    (1, 1, "bDescriptorType"),
    (2, 1, "bPreEOLInfo"),
    (3, 1, "bDeviceLifeTimeEstA"),
    (4, 1, "bDeviceLifeTimeEstB"),
];

const DEVICE_FIELDS: &[(usize, usize, &str)] = &[
    (0x00, 1, "bLength"),
    (0x01, 1, "bDescriptorType"),
    (0x02, 1, "bDevice"),
    (0x03, 1, "bDeviceClass"),
    (0x04, 1, "bDeviceSubClass"),
    (0x05, 1, "bProtocol"),
    (0x06, 1, "bNumberLU"),
    (0x07, 1, "bNumberWLU"),
    (0x08, 1, "bBootEnable"),
    (0x09, 1, "bDescrAccessEn"),
    (0x0a, 1, "bInitPowerMode"),
    (0x0b, 1, "bHighPriorityLUN"),
    (0x0c, 1, "bSecureRemovalType"),
    (0x0d, 1, "bSecurityLU"),
    (0x0e, 1, "Reserved"),
    (0x0f, 1, "bInitActiveICCLevel"),
    (0x10, 2, "wSpecVersion"),
    (0x12, 2, "wManufactureDate"),
    (0x14, 1, "iManufactureName"),
    (0x15, 1, "iProductName"),
    (0x16, 1, "iSerialNumber"),
    (0x17, 1, "iOemID"),
    (0x18, 2, "wManufactureID"),
    (0x1a, 1, "bUD0BaseOffset"),
    (0x1b, 1, "bUDConfigPLength"),
    (0x1c, 1, "bDeviceRTTCap"),
    (0x1d, 2, "wPeriodicRTCUpdate"),
    (0x1f, 1, "bUFSFeaturesSupport"),
    (0x20, 1, "bFFUTimeout"),
    (0x21, 1, "bQueueDepth"),
    (0x22, 2, "wDeviceVersion"),
    (0x24, 1, "bNumSecureWpArea"),
    (0x25, 4, "dPSAMaxDataSize"),
    (0x29, 1, "bPSAStateTimeout"),
    (0x2a, 1, "iProductRevisionLevel"),
];

const HBA_FIELDS: &[(&str, bool)] = &[
    ("outstanding_tasks", true),
    ("outstanding_reqs", true),
    ("capabilities", true),
    ("nutrs", false),
    ("nutmrs", false),
    ("ufs_version", true),
    ("irq", true),
    ("auto_bkops_enabled", false),
    ("ufshcd_state", true),
    ("clk_gating.state", true),
    ("eh_flags", true),
    ("intr_mask", true),
    ("ee_ctrl_mask", true),
    ("errors", true),
    ("uic_error", true),
    ("saved_err", true),
    ("saved_uic_err", true),
];

const EVENTS: &[&str] = &[
    "pa_error",
    "dl_error",
    "nl_error",
    "tl_error",
    "dme_error",
    "auto_hibern8",
    "fatal_error",
    "link_startup_fail",
    "resume_error",
    "suspend_error",
    "device_reset",
    "host_reset",
    "abort",
];

const DL_FIELDS: &[&str] = &[
    "dl_nac_received_err_cnt",
    "dl_tcx_replay_timer_expired_err_cnt",
    "dl_afcx_request_timer_expired_err_cnt",
    "dl_fcx_protection_timer_expired_err_cnt",
    "dl_crc_err_cnt",
    "dll_rx_buffer_overflow_err_cnt",
    "dl_max_frame_length_exceeded_err_cnt",
    "dl_wrong_sequence_number_err_cnt",
    "dl_afc_frame_syntax_err_cnt",
    "dl_nac_frame_syntax_err_cnt",
    "dl_eof_syntax_err_cnt",
    "dl_frame_syntax_err_cnt",
    "dl_bad_ctrl_symbol_type_err_cnt",
    "dl_pa_init_err_cnt",
    "dl_pa_error_ind_received",
];

struct Page<'a> {
    bytes: &'a mut [u8],
    used: usize,
}

impl Write for Page<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.used.checked_add(text.len()).ok_or(fmt::Error)?;
        if end >= self.bytes.len() {
            return Err(fmt::Error);
        }
        self.bytes[self.used..end].copy_from_slice(text.as_bytes());
        self.used = end;
        Ok(())
    }
}

struct Ddr {
    size: u8,
    id: u8,
    device_type: u32,
}

impl Ddr {
    fn get() -> Self {
        let [size, id, device_type] = ffi::ddr();
        Self {
            size: size as u8,
            id: id as u8,
            device_type,
        }
    }

    fn vendor(&self) -> &'static str {
        match self.id {
            1 => "SAMSUNG",
            3 => "ELPIDA",
            5 => "NANYA",
            6 => "SKHYNIX",
            14 => "INTEL",
            19 => "CXMT",
            255 => "MICRON",
            _ => "UNKNOWN",
        }
    }
}

struct Descriptor {
    data: [u8; DESC_MAX],
    len: usize,
}

impl Descriptor {
    fn read(host: &Host, kind: u8, index: u8) -> Result<Self> {
        let mut data = [0; DESC_MAX];
        let received = host.query(kind, index, &mut data)?;
        let len = usize::from(data[0]);
        if len < 2 || len > received || received > data.len() || data[1] != kind {
            return Err(EINVAL);
        }
        Ok(Self { data, len })
    }

    fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }

    fn string(&self, host: &Host, offset: usize) -> Result<Self> {
        let index = *self.bytes().get(offset).ok_or(EINVAL)?;
        if index == 0 {
            return Err(EINVAL);
        }
        Self::read(host, STRING_DESC, index)
    }

    fn ascii(&self, output: &mut [u8]) {
        let units = self.bytes()[2..]
            .chunks_exact(2)
            .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]));
        let mut used = 0;
        for character in core::char::decode_utf16(units) {
            let Ok(character) = character else { continue };
            if character == '\0' || used + character.len_utf8() >= output.len() {
                break;
            }
            for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                output[used] = if (0x20..=0x7e).contains(&byte) {
                    byte
                } else {
                    b' '
                };
                used += 1;
            }
        }
    }
}

#[derive(Default)]
struct Inventory {
    manufacturer: u16,
    size: u32,
    model: [u8; 17],
    revision: [u8; 5],
}

impl Inventory {
    fn read() -> Self {
        let mut info = Self::default();
        let Ok(host) = Host::get() else { return info };
        if let Ok(device) = Descriptor::read(&host, DEVICE_DESC, 0) {
            if let Ok(model) = device.string(&host, 0x15) {
                model.ascii(&mut info.model);
            }
            if let Ok(revision) = device.string(&host, 0x2a) {
                revision.ascii(&mut info.revision);
            }
            if let Some(bytes) = device.bytes().get(0x18..0x1a) {
                info.manufacturer = u16::from_be_bytes([bytes[0], bytes[1]]);
            }
        }
        let mut size = [0; 8];
        if host.read_param(GEOMETRY_DESC, 4, &mut size).is_ok() {
            info.size = capacity(u64::from_be_bytes(size));
        }
        info
    }
}

struct Mv;

impl ProcFile for Mv {
    fn show(&self, seq: &SeqFile) -> Result {
        let ddr = Ddr::get();
        let ufs = Inventory::read();
        seq_print!(seq, "D: 0x{:02x} {}\n", ddr.id, ddr.size);
        seq_print!(
            seq,
            "U: 0x{:04x} {} {} {}\n",
            ufs.manufacturer,
            ufs.size,
            text(&ufs.model),
            text(&ufs.revision)
        );
        Ok(())
    }
}

static MV: Mv = Mv;

fn text(bytes: &[u8]) -> &str {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    core::str::from_utf8(&bytes[..end]).unwrap_or("")
}

fn capacity(sectors: u64) -> u32 {
    match (sectors >> 21) & ((1 << 34) - 1) {
        513..=1024 => 1024,
        257.. => 512,
        129.. => 256,
        65.. => 128,
        33.. => 64,
        17.. => 32,
        9.. => 8,
        _ => 0,
    }
}

fn descriptor_show(out: &mut Page<'_>, kind: u8, fields: &[(usize, usize, &str)]) -> fmt::Result {
    let Ok(desc) = Host::get().and_then(|host| Descriptor::read(&host, kind, 0)) else {
        return if kind == HEALTH_DESC {
            writeln!(out, "get health info fail")
        } else {
            writeln!(out, "get desc info fail")
        };
    };
    for &(offset, size, name) in fields {
        if let Some(bytes) = desc.bytes().get(offset..offset + size) {
            let value = bytes
                .iter()
                .fold(0u32, |value, &byte| (value << 8) | u32::from(byte));
            writeln!(
                out,
                "Device Descriptor[Byte offset 0x{offset:x}]: {name} = 0x{value:x}"
            )?;
        }
    }
    Ok(())
}

fn serial(out: &mut Page<'_>) -> fmt::Result {
    let desc =
        Host::get().and_then(|host| Descriptor::read(&host, DEVICE_DESC, 0)?.string(&host, 0x16));
    if let Ok(desc) = desc {
        out.write_str("serial:")?;
        for byte in &desc.bytes()[2..] {
            write!(out, "{byte:02x}")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn count_bits(history: &[u32], bit: usize) -> usize {
    history
        .iter()
        .filter(|&value| value & (1 << bit) != 0)
        .count()
}

fn show_hba(out: &mut Page<'_>) -> fmt::Result {
    let Ok(host) = Host::get() else { return Ok(()) };
    let stats = host.stats();
    for (&(name, hex), value) in HBA_FIELDS.iter().zip(stats.state) {
        if hex {
            writeln!(out, "hba->{name} = 0x{value:x}")?;
        } else {
            writeln!(out, "hba->{name} = {}", value as i32)?;
        }
    }
    writeln!(out, "hibern8_exit_cnt = {}", stats.state[17] as i32)?;
    for (&name, value) in EVENTS.iter().zip(stats.events) {
        let space = if name == "fatal_error" { "" } else { " " };
        writeln!(out, "ufs_event_{name}_cnt{space}= 0x{value:x}")?;
    }
    writeln!(out, "pa_err_cnt_total = {}", stats.events[0] as i32)?;
    for lane in 0..4 {
        writeln!(
            out,
            "pa_lane_{lane}_err_cnt = {}",
            count_bits(&stats.pa, lane)
        )?;
    }
    writeln!(out, "pa_line_reset_err_cnt = {}", count_bits(&stats.pa, 4))?;
    writeln!(out, "dl_err_cnt_total = {}", stats.events[1] as i32)?;
    for (bit, name) in DL_FIELDS.iter().enumerate() {
        writeln!(out, "{name} = {}", count_bits(&stats.dl, bit))?;
    }
    writeln!(out, "dme_err_cnt = {}", stats.events[4] as i32)
}

fn show(attr: u32, bytes: &mut [u8]) -> Result<usize> {
    let mut out = Page { bytes, used: 0 };
    match attr {
        0 => descriptor_show(&mut out, HEALTH_DESC, HEALTH_FIELDS),
        1 => serial(&mut out),
        2 => descriptor_show(&mut out, DEVICE_DESC, DEVICE_FIELDS),
        3 => show_hba(&mut out),
        4 => health::show(&mut out),
        5 => writeln!(out, "{}", ffi::errors().count as i32),
        6 => ffi::errors()
            .reason
            .iter()
            .try_for_each(|reason| out.write_str(text(reason))),
        7 => writeln!(out, "{}", Ddr::get().size),
        8 => writeln!(out, "0x{:02x}", Ddr::get().id),
        9 => writeln!(out, "{}", Ddr::get().vendor()),
        10 => writeln!(out, "0x{:x}", Ddr::get().device_type),
        _ => return Err(EINVAL),
    }
    .map_err(|_| EOVERFLOW)?;
    Ok(out.used)
}

lunar::proc! {
    PROC_NODES {
        mv {
            file: Mv,
            data: &MV,
            perm: 0o555,
        },
    },
}

struct MemoryInfo {
    _proc: procfs::Root,
    _class: ffi::Registration,
}

impl Module for MemoryInfo {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let class = ffi::Registration::new()?;
        let proc = PROC_NODES.register()?;
        Ok(Self {
            _proc: proc,
            _class: class,
        })
    }
}
