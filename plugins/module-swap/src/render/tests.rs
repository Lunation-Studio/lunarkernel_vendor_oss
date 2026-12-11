// SPDX-License-Identifier: GPL-2.0

//! Renderer goldens built from tables that do not have stock facts.

use std::fs;
use std::path::Path;

use super::*;

fn compare(case: &str, table: &Table<'_>) {
    let expected =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{case}/expected"));
    for (file, text) in [
        (TABLE_FILE, table.render_table()),
        (BLOBS_FILE, table.render_blobs()),
        (
            "records.json",
            serde_json::to_string_pretty(&table.records()).unwrap() + "\n",
        ),
    ] {
        assert_eq!(
            text,
            fs::read_to_string(expected.join(file)).unwrap(),
            "{case}/{file}"
        );
    }
}

fn sample(case: &str, reverse: bool) {
    let context = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{case}/context.json")),
    )
    .unwrap();
    let context: Context = serde_json::from_slice(&context).unwrap();
    let mut stock = [
        ("cnss_utils", vec![(0b10, 0x22), (0b01, 0x33)]),
        ("cnss_nl", vec![(0b11, 0x11)]),
        ("btpower", vec![(0b01, 0x44)]),
    ]
    .into_iter()
    .map(|(name, images)| {
        let images = images
            .into_iter()
            .map(|(sets, byte)| Stock {
                sets,
                sha256: Digest([byte; 32]),
            })
            .collect();
        (name.to_string(), images)
    })
    .collect::<StockMap>();
    if reverse {
        stock.get_mut("cnss_utils").unwrap().reverse();
    }
    let table = Table::new(&context, stock).unwrap();
    compare(case, &table);
    assert_eq!(table.blobs(), ["btpower", "cnss_nl", "cnss_utils"]);
}

#[test]
fn sample_table() {
    sample("sample_table", false);
}

#[test]
fn sample_table_reverse() {
    sample("sample_table_reverse", true);
}

#[test]
fn placeholder() {
    compare("placeholder", &Table::default());
}
