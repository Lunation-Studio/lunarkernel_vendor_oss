// SPDX-License-Identifier: GPL-2.0-only
//! The memcomp nodes that Pandora's tools read: `stat`, `compressor` and `events`.
//!
//! The same three read-only files appear in `/sys/kernel/mm/memcompress/`, the directory of the
//! production Pandora kernels, and in `/sys/kernel/mm/memcomp/`, the directory of the open-source
//! memcomp patches. Tools parse them with fixed patterns, so the text keeps the original formats
//! byte for byte.
//!
//! The text is written here without kernel dependencies: the host tests compile this file alone
//! and check `events` against the original's key list in `nodes/events.txt`. `sysfs::register`
//! creates the files, which read their numbers from `nodes/source.rs`.

#![forbid(unsafe_code)]

use core::fmt;
use core::fmt::Write;

#[cfg(not(test))]
use crate::engine::stats::Snapshot;

#[cfg(test)]
use stats::Snapshot;

#[cfg(not(test))]
mod source;

#[cfg(not(test))]
pub(crate) mod sysfs;

/// The numbers of `stat`, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stat {
    /// The size of the stored pages before compression, including pages written back.
    pub(crate) logical: u64,
    /// The size of the stored pages after compression, including pages written back.
    pub(crate) compressed: u64,
    /// The memory that the zsmalloc pool takes.
    pub(crate) pool: u64,
}

/// Writes `stat`: three decimal numbers and a newline, `"%llu %llu %llu\n"`.
pub(crate) fn stat(out: &mut impl Write, stat: Stat) -> fmt::Result {
    writeln!(out, "{} {} {}", stat.logical, stat.compressed, stat.pool)
}

/// Writes `compressor`: the name that `name` writes and a newline, `"%s\n"`.
pub(crate) fn compressor<W: Write>(
    out: &mut W,
    name: impl FnOnce(&mut W) -> fmt::Result,
) -> fmt::Result {
    name(out)?;
    out.write_char('\n')
}

/// Writes `events`: a `key value` line for each of the original's 71 keys, in its order.
///
/// The keys of parts that the engine does not have (memcomp's compression contexts, its token
/// path, asynchronous stores and shmem) are always 0. A value is clamped to the range of its
/// original format: `%u` for `enabled`, `comp_ctx_count` and `zs_huge_class_size`, `%lld` for
/// `samefill_pages` and `raw_pages`.
pub(crate) fn events(out: &mut impl Write, s: &Snapshot) -> fmt::Result {
    let lines = [
        ("enabled", small(s.enabled)),
        ("comp_ctx_count", small(s.comp_ctx_count)),
        ("comp_ctx_reserved", 0),
        ("comp_ctx_borrow_limit", 0),
        ("comp_ctx_free", 0),
        ("comp_ctx_wait", 0),
        ("comp_ctx_waiters", 0),
        ("comp_ctx_borrowed_active", 0),
        ("comp_ctx_borrowed_peak", 0),
        ("ctx_busy", 0),
        ("reclaim_ctx_busy_pages", 0),
        ("reclaim_ctx_busy_reserved_free_pages", 0),
        ("reclaim_ctx_busy_all_busy_pages", 0),
        ("reclaim_ctx_borrow_pages", 0),
        ("reclaim_ctx_borrow_limit_pages", 0),
        ("reclaim_ctx_borrow_waiter_pages", 0),
        ("compress_fail", s.compress_fail),
        ("incompressible", s.incompressible),
        ("zs_fast_fail", s.zs_fast_fail),
        ("zs_retry", s.zs_retry),
        ("zs_retry_success", s.zs_retry_success),
        ("zs_retry_fail", s.zs_retry_fail),
        ("zs_fail", s.zs_fail),
        ("zs_alloc_other_fail", s.zs_alloc_other_fail),
        ("zs_huge_class_size", small(s.huge_class)),
        ("raw_store", s.raw_store),
        ("raw_candidate_huge_class", 0),
        ("raw_candidate_ge_page", 0),
        ("raw_reject", 0),
        ("raw_reject_huge_class", 0),
        ("raw_reject_ge_page", 0),
        ("raw_reject_zs_fallback", 0),
        ("raw_reject_net", 0),
        ("async_payloads", 0),
        ("async_fail", 0),
        ("reserve_entry_alloc_fail", 0),
        ("refresh_state_fail", 0),
        ("refresh_payload_fail", 0),
        ("anon_unmap_fail_pages", 0),
        ("refresh_preflight_fail_pages", 0),
        ("refresh_folio_busy_fail_pages", 0),
        ("refresh_arch_fail_pages", 0),
        ("refresh_state_fail_pages", 0),
        ("refresh_payload_fail_pages", 0),
        ("anon_finish_fail_pages", 0),
        ("incompressible_marked_pages", 0),
        ("incompressible_changed_pages", 0),
        ("incompressible_folio_skip_pages", 0),
        ("shmem_store_ok_pages", 0),
        ("shmem_store_fail_pages", 0),
        ("shmem_eligibility_fail_pages", 0),
        ("shmem_payload_fail_pages", 0),
        ("shmem_arch_fail_pages", 0),
        ("folio_owner_pages", 0),
        ("samefill_pages", signed(s.samefill_pages)),
        ("raw_pages", signed(s.raw_pages)),
        ("shmem_pages", 0),
        ("pending_pages", 0),
        ("bg_store_ok", s.bg_store_ok),
        ("bg_store_fail", s.bg_store_fail),
        ("direct_store_ok", s.direct_store_ok),
        ("direct_store_fail", s.direct_store_fail),
        ("pageout_store_ok", s.pageout_store_ok),
        ("pageout_store_fail", s.pageout_store_fail),
        ("swapped_read_io", s.swapped_read_io),
        ("swapped_read_error", s.swapped_read_error),
        ("swapped_read_cached", 0),
        ("swapped_entries", s.swapped_entries),
        ("swapoff_entries", s.swapoff_entries),
        ("swapoff_read_io", s.swapoff_read_io),
        ("swapoff_fail", s.swapoff_fail),
    ];
    for (key, value) in lines {
        writeln!(out, "{key} {value}")?;
    }
    Ok(())
}

/// Clamps a value that the original prints with `%u`.
fn small(value: u64) -> u64 {
    value.min(u32::MAX.into())
}

/// Clamps a value that the original prints with `%lld`.
fn signed(value: u64) -> u64 {
    value.min(i64::MAX.unsigned_abs())
}

// The host tests compile this file as the crate root, so they include the snapshot's file.
#[cfg(test)]
#[path = "engine/stats.rs"]
mod stats;

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys that show an engine counter: the snapshot field of the same name.
    const COUNTED: [&str; 26] = [
        "enabled",
        "comp_ctx_count",
        "compress_fail",
        "incompressible",
        "zs_fast_fail",
        "zs_retry",
        "zs_retry_success",
        "zs_retry_fail",
        "zs_fail",
        "zs_alloc_other_fail",
        "zs_huge_class_size",
        "raw_store",
        "raw_pages",
        "samefill_pages",
        "bg_store_ok",
        "bg_store_fail",
        "direct_store_ok",
        "direct_store_fail",
        "pageout_store_ok",
        "pageout_store_fail",
        "swapped_read_io",
        "swapped_read_error",
        "swapped_entries",
        "swapoff_entries",
        "swapoff_read_io",
        "swapoff_fail",
    ];

    /// The original's keys and value formats, in order, from `nodes/events.txt`.
    fn golden() -> Vec<(&'static str, &'static str)> {
        let mut keys = Vec::new();
        for line in include_str!("nodes/events.txt").lines() {
            if line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(fields.len(), 3, "golden line {line:?}");
            let number = (keys.len() + 1).to_string();
            assert_eq!(fields[0], number, "golden line {line:?}");
            keys.push((fields[1], fields[2]));
        }
        keys
    }

    /// Splits `events` into its `key value` lines, checking the separators.
    fn lines(text: &str) -> Vec<(&str, &str)> {
        let body = text.strip_suffix('\n').expect("events ends with a newline");
        body.split('\n')
            .map(|line| {
                let (key, value) = line.split_once(' ').expect("a space after the key");
                assert!(!value.contains(char::is_whitespace), "line {line:?}");
                (key, value)
            })
            .collect()
    }

    /// Whether `value` is what the C format prints for some value: plain decimal digits, with a
    /// sign only for `%lld`, within the range of the format's type (`unsigned long` is 64-bit).
    fn printed(value: &str, format: &str) -> bool {
        let fits = match format {
            "%u" => value.parse::<u32>().is_ok(),
            "%llu" | "%lu" => value.parse::<u64>().is_ok(),
            "%lld" => value.parse::<i64>().is_ok(),
            _ => panic!("unknown format {format}"),
        };
        let digits = value.strip_prefix('-').unwrap_or(value);
        let canonical = value == "0" || !digits.starts_with('0');
        fits && !value.starts_with('+') && canonical
    }

    fn render(snapshot: &Snapshot) -> String {
        let mut text = String::new();
        events(&mut text, snapshot).unwrap();
        text
    }

    /// A snapshot whose counted fields hold distinct values, and those values by key.
    fn distinct() -> (Snapshot, Vec<(&'static str, u64)>) {
        let s = Snapshot {
            enabled: 1,
            comp_ctx_count: 8,
            compress_fail: 1003,
            incompressible: 1004,
            zs_fast_fail: 1005,
            zs_retry: 1006,
            zs_retry_success: 1007,
            zs_retry_fail: 1008,
            zs_fail: 1009,
            zs_alloc_other_fail: 1010,
            huge_class: 3264,
            raw_store: 1012,
            raw_pages: 1013,
            samefill_pages: 1014,
            bg_store_ok: 1015,
            bg_store_fail: 1016,
            direct_store_ok: 1017,
            direct_store_fail: 1018,
            pageout_store_ok: 1019,
            pageout_store_fail: 1020,
            swapped_read_io: 1021,
            swapped_read_error: 1022,
            swapped_entries: 1023,
            swapoff_entries: 1024,
            swapoff_read_io: 1025,
            swapoff_fail: 1026,
            // The fields that no key shows hold values too, so that a key wired to one shows it.
            pages: 2001,
            compressed: 2002,
            wb_bytes: 2003,
            wb_extents: 2004,
            decompress_fail: 2005,
            leaf_fail: 2006,
            free_delegated: 2007,
            owner_exhausted: 2008,
        };
        let values = vec![
            ("enabled", s.enabled),
            ("comp_ctx_count", s.comp_ctx_count),
            ("compress_fail", s.compress_fail),
            ("incompressible", s.incompressible),
            ("zs_fast_fail", s.zs_fast_fail),
            ("zs_retry", s.zs_retry),
            ("zs_retry_success", s.zs_retry_success),
            ("zs_retry_fail", s.zs_retry_fail),
            ("zs_fail", s.zs_fail),
            ("zs_alloc_other_fail", s.zs_alloc_other_fail),
            ("zs_huge_class_size", s.huge_class),
            ("raw_store", s.raw_store),
            ("raw_pages", s.raw_pages),
            ("samefill_pages", s.samefill_pages),
            ("bg_store_ok", s.bg_store_ok),
            ("bg_store_fail", s.bg_store_fail),
            ("direct_store_ok", s.direct_store_ok),
            ("direct_store_fail", s.direct_store_fail),
            ("pageout_store_ok", s.pageout_store_ok),
            ("pageout_store_fail", s.pageout_store_fail),
            ("swapped_read_io", s.swapped_read_io),
            ("swapped_read_error", s.swapped_read_error),
            ("swapped_entries", s.swapped_entries),
            ("swapoff_entries", s.swapoff_entries),
            ("swapoff_read_io", s.swapoff_read_io),
            ("swapoff_fail", s.swapoff_fail),
        ];
        (s, values)
    }

    /// A snapshot whose counted fields all hold the largest value.
    fn full() -> Snapshot {
        Snapshot {
            enabled: u64::MAX,
            comp_ctx_count: u64::MAX,
            compress_fail: u64::MAX,
            incompressible: u64::MAX,
            zs_fast_fail: u64::MAX,
            zs_retry: u64::MAX,
            zs_retry_success: u64::MAX,
            zs_retry_fail: u64::MAX,
            zs_fail: u64::MAX,
            zs_alloc_other_fail: u64::MAX,
            huge_class: u64::MAX,
            raw_store: u64::MAX,
            raw_pages: u64::MAX,
            samefill_pages: u64::MAX,
            bg_store_ok: u64::MAX,
            bg_store_fail: u64::MAX,
            direct_store_ok: u64::MAX,
            direct_store_fail: u64::MAX,
            pageout_store_ok: u64::MAX,
            pageout_store_fail: u64::MAX,
            swapped_read_io: u64::MAX,
            swapped_read_error: u64::MAX,
            swapped_entries: u64::MAX,
            swapoff_entries: u64::MAX,
            swapoff_read_io: u64::MAX,
            swapoff_fail: u64::MAX,
            ..Snapshot::default()
        }
    }

    #[test]
    fn golden_lists_the_original_keys() {
        let keys = golden();
        assert_eq!(keys.len(), 71);
        for (format, count) in [("%u", 9), ("%llu", 57), ("%lld", 4), ("%lu", 1)] {
            let found = keys.iter().filter(|(_, f)| *f == format).count();
            assert_eq!(found, count, "{format}");
        }
    }

    #[test]
    fn events_follow_the_golden_keys_and_formats() {
        let keys = golden();
        for snapshot in [Snapshot::default(), distinct().0, full()] {
            let text = render(&snapshot);
            let lines = lines(&text);
            let names: Vec<&str> = lines.iter().map(|(key, _)| *key).collect();
            let expected: Vec<&str> = keys.iter().map(|(key, _)| *key).collect();
            assert_eq!(names, expected);
            for ((key, value), (_, format)) in lines.iter().zip(&keys) {
                assert!(printed(value, format), "{key} {value} is not {format}");
            }
        }
    }

    #[test]
    fn events_show_each_counter_under_its_key() {
        let (snapshot, values) = distinct();
        let text = render(&snapshot);
        let lines = lines(&text);
        assert_eq!(values.len(), COUNTED.len());
        for (key, value) in &lines {
            match values.iter().find(|(name, _)| name == key) {
                Some((_, expected)) => assert_eq!(*value, expected.to_string(), "{key}"),
                None => assert_eq!(*value, "0", "{key} has no counter"),
            }
        }
        for key in COUNTED {
            assert!(lines.iter().any(|(name, _)| *name == key), "{key} missing");
        }
    }

    #[test]
    fn events_clamp_to_the_original_types() {
        let text = render(&full());
        let keys = golden();
        for ((key, value), (_, format)) in lines(&text).iter().zip(&keys) {
            if !COUNTED.contains(key) {
                continue;
            }
            let largest = match *format {
                "%u" => u32::MAX.to_string(),
                "%lld" => i64::MAX.to_string(),
                _ => u64::MAX.to_string(),
            };
            assert_eq!(*value, largest, "{key}");
        }
    }

    #[test]
    fn events_fit_one_sysfs_page() {
        // A sysfs show gets PAGE_SIZE bytes and keeps the last one for the NUL.
        assert!(render(&full()).len() < 4096);
    }

    #[test]
    fn stat_is_three_numbers() {
        for (numbers, expected) in [
            (Stat::default(), "0 0 0\n"),
            (
                Stat {
                    logical: 8192,
                    compressed: 2731,
                    pool: 4096,
                },
                "8192 2731 4096\n",
            ),
            (
                Stat {
                    logical: u64::MAX,
                    compressed: u64::MAX,
                    pool: u64::MAX,
                },
                "18446744073709551615 18446744073709551615 18446744073709551615\n",
            ),
        ] {
            let mut text = String::new();
            stat(&mut text, numbers).unwrap();
            assert_eq!(text, expected);

            // Pulse matches the line without its newline against `^\d+\s+\d+\s+\d+$`.
            let line = text.strip_suffix('\n').unwrap();
            let fields: Vec<&str> = line.split(' ').collect();
            assert_eq!(fields.len(), 3);
            assert!(fields
                .iter()
                .all(|field| !field.is_empty() && field.bytes().all(|b| b.is_ascii_digit())));
        }
    }

    #[test]
    fn compressor_is_the_name_and_a_newline() {
        let mut text = String::new();
        compressor(&mut text, |out| out.write_str("lz4l")).unwrap();
        assert_eq!(text, "lz4l\n");

        let mut text = String::new();
        compressor(&mut text, |out| out.write_str("zstdl")).unwrap();
        assert_eq!(text, "zstdl\n");
    }
}
