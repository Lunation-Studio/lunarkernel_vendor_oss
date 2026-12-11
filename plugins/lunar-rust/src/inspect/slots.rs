// SPDX-License-Identifier: GPL-2.0

//! [`records`] reads the slot records of an object.
//! lunar compares the records with the feature's
//! `[kmi] slots`.
//!
//! `lunar::oem_slot!` records each reserved field it binds as a NUL-terminated
//! `<struct>.<field>[<index>]` string in the section `.rodata.lunar_slots` of the object that
//! uses it.

use object::{
    Object,
    ObjectSection, //
};

use crate::error::Result;

/// The section `lunar::oem_slot!` writes its records to.
pub const SECTION: &str = ".rodata.lunar_slots";

/// The slot records of one object file, in section order. A record is the text before a NUL;
/// an empty one (padding between records) is skipped.
pub fn records(data: &[u8]) -> Result<Vec<String>> {
    let file = object::File::parse(data)?;
    let mut found = Vec::new();
    for section in file.sections().filter(|s| s.name() == Ok(SECTION)) {
        let data = section.data()?;
        ensure!(
            data.last().is_none_or(|b| *b == 0),
            "{SECTION} ends in an unterminated record"
        );
        found.extend(
            data.split(|b| *b == 0)
                .filter(|record| !record.is_empty())
                .map(|record| String::from_utf8_lossy(record).into_owned()),
        );
    }
    Ok(found)
}

#[cfg(test)]
pub(crate) mod tests {
    use object::write::{
        Object as WriteObject,
        StandardSection, //
    };

    use super::*;

    /// An arm64 object with `records` in `.rodata.lunar_slots`, one section per entry, and some
    /// unrelated read-only data.
    pub(crate) fn object(records: &[&[u8]]) -> Vec<u8> {
        let mut obj = WriteObject::new(
            object::BinaryFormat::Elf,
            object::Architecture::Aarch64,
            object::Endianness::Little,
        );
        let rodata = obj.section_id(StandardSection::ReadOnlyData);
        obj.append_section_data(rodata, b"task_struct.android_oem_data1[9]\0", 1);
        for record in records {
            let section = obj.add_section(
                Vec::new(),
                SECTION.as_bytes().to_vec(),
                object::SectionKind::ReadOnlyData,
            );
            obj.append_section_data(section, record, 1);
        }
        obj.write().unwrap()
    }

    const SLOT5: &str = "task_struct.android_oem_data1[5]";

    #[test]
    fn records_are_split_at_nul_and_padding_is_skipped() {
        let data = object(&[
            b"task_struct.android_oem_data1[5]\0\0\0\0",
            b"task_struct.android_oem_data1[6]\0task_struct.android_oem_data1[5]\0",
        ]);
        assert_eq!(
            records(&data).unwrap(),
            [SLOT5, "task_struct.android_oem_data1[6]", SLOT5]
        );
        assert!(records(&object(&[])).unwrap().is_empty());
        let err = records(&object(&[b"task_struct.android_oem_data1[5]"]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("unterminated"), "{err}");
    }

    #[test]
    fn records_are_text_as_written_and_not_judged_here() {
        // A malformed record is a fact for lunar to judge, not an error of the reader.
        let data = object(&[b"task_struct.android_oem_data1\0\xff\0"]);
        assert_eq!(
            records(&data).unwrap(),
            ["task_struct.android_oem_data1", "\u{fffd}"]
        );
        assert!(records(b"not an object").is_err());
    }
}
