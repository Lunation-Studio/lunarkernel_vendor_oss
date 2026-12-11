// SPDX-License-Identifier: GPL-2.0-only

//! The writeback, its completion, readback and fault reads of written objects; sequential
//! cases first, then their races under the model scheduler.

use std::sync::atomic::AtomicBool;

use super::super::writeback::Wrote;
use super::model::{
    self,
    explore,
    Body, //
};
use super::*;

const BOUND: usize = 2;

/// Bytes of a [`runs`] page compressed.
const RUNS_LEN: usize = 128;

/// An engine, whether its teardown found I/O in flight and the extents read when it stopped
/// the gate.
struct Stopping {
    e: Test,
    busy: AtomicBool,
    reads: AtomicUsize,
}

fn stopping(e: Test) -> Stopping {
    Stopping {
        e,
        busy: AtomicBool::new(false),
        reads: AtomicUsize::new(0),
    }
}

fn body<S>(f: impl Fn(&S) + Send + Sync + 'static) -> Body<S> {
    Box::new(move |s: &S| {
        f(s);
        balanced();
    })
}

/// Stores `runs(seed + i)` in slots `first..first + count` for cgroup `memcg`.
fn fill(e: &Test, first: usize, count: usize, memcg: Option<u32>) {
    for i in 0..count {
        e.store(first + i, &runs(i as u8), memcg.as_ref(), Source::Other)
            .unwrap();
    }
}

/// Every slot of `first..first + count` reads back as [`fill`] stored it.
fn reads_back(e: &Test, first: usize, count: usize) {
    for i in 0..count {
        let out = blank();
        e.load(first + i, &out).unwrap();
        assert_eq!(bytes(&out), bytes(&runs(i as u8)), "slot {}", first + i);
    }
}

/// A writeback inside the gate, as the kernel side runs it.
fn wb(e: &Test, memcg: Option<u32>, bytes: u64, sync: bool) -> Wrote {
    assert!(e.gate().enter());
    let wrote = e.writeback(memcg.as_ref(), bytes, sync, || false);
    e.exit();
    wrote
}

/// A synchronous writeback of the root's objects inside the gate that asks `stop`.
fn wb_stop(e: &Test, bytes: u64, stop: impl FnMut() -> bool) -> Wrote {
    assert!(e.gate().enter());
    let wrote = e.writeback(None, bytes, true, stop);
    e.exit();
    wrote
}

/// A readback inside the gate.
fn rb(e: &Test, memcg: Option<u32>, bytes: u64) -> u64 {
    assert!(e.gate().enter());
    let read = e.readback(memcg.as_ref(), bytes);
    e.exit();
    read
}

fn states(e: &Test, first: usize, count: usize) -> Vec<State> {
    (first..first + count)
        .map(|i| e.slots.get(i).unwrap().entry().state)
        .collect()
}

fn fake_disk(e: &Test) -> &FakeDisk {
    e.env.disk.as_ref().unwrap()
}

/// Frees every slot of the table and checks that every extent went back.
fn free_all(e: &Test) {
    for index in 0..e.slots.len() {
        e.free(index);
    }
    check(e);
    assert_eq!(fake_disk(e).in_use(), 0, "extents left");
}

#[test]
fn writes_a_cgroup_back_in_one_extent_and_reads_each_object_from_it() {
    let e = engine(1);
    e.env.cgroup(1, 0);
    fill(&e, 0, 10, Some(1));
    e.store(10, &runs(9), None, Source::Other).unwrap();
    let wrote = wb(&e, Some(1), u64::MAX, true);
    assert_eq!(
        wrote,
        Wrote {
            bytes: 10 * RUNS_LEN as u64,
            io: SIZE as u64,
        }
    );
    assert_eq!(states(&e, 0, 10), vec![State::Disk; 10]);
    assert_eq!(
        e.slots.get(10).unwrap().entry().state,
        State::Pool,
        "another owner"
    );
    let stat = e.owner_stat(Some(&1));
    assert_eq!(
        (stat.comp_pages, stat.wb_pages, stat.wb_size, stat.wb_exts),
        (0, 10, 10 * RUNS_LEN as u64, 1)
    );
    // Back to back from offset 0; the tail after the last object is zeroed.
    let positions: Vec<u64> = (0..10)
        .map(|i| e.slots.get(i).unwrap().entry().handle)
        .collect();
    assert_eq!(
        positions,
        (0..10).map(|i| i * RUNS_LEN as u64).collect::<Vec<_>>()
    );
    let data = fake_disk(&e).data.lock().unwrap()[0].clone();
    assert!(
        data[10 * RUNS_LEN..].iter().all(|&b| b == 0),
        "tail not zeroed"
    );
    check(&e);
    reads_back(&e, 0, 10);
    let snap = e.snapshot();
    assert_eq!(
        (snap.swapped_read_io, snap.swapped_entries, snap.wb_extents),
        (10, 10, 1)
    );
    assert_eq!(e.owner_stat(Some(&1)).wb_fault, 10);
    free_all(&e);
    assert_eq!(fake_disk(&e).released.lock().unwrap()[0], 1);
    assert_eq!(e.owner_stat(Some(&1)).wb_drop, 10 * RUNS_LEN as u64);
}

#[test]
fn an_async_write_keeps_its_slots_moving_until_it_ends() {
    let e = engine(1);
    fill(&e, 0, 4, None);
    let wrote = wb(&e, None, u64::MAX, false);
    assert_eq!(wrote.bytes, 4 * RUNS_LEN as u64);
    assert_eq!(states(&e, 0, 4), vec![State::Moving; 4]);
    assert!(e.slots.get(0).unwrap().peek().busy());
    assert!(!e.gate().idle(), "the write holds the gate");
    check(&e);
    // Reads use the pool copy meanwhile.
    reads_back(&e, 0, 4);
    assert_eq!(e.env.reads.load(SeqCst), 0);
    assert!(finish(&e, true));
    assert_eq!(states(&e, 0, 4), vec![State::Disk; 4]);
    assert!(e.gate().idle());
    check(&e);
    reads_back(&e, 0, 4);
    free_all(&e);
}

#[test]
fn a_failed_write_puts_its_slots_back_in_the_pool() {
    for sync in [true, false] {
        let e = engine(1);
        fill(&e, 0, 4, None);
        e.env.write_fail.store(true, SeqCst);
        let wrote = wb(&e, None, u64::MAX, sync);
        if !sync {
            assert_eq!(wrote.io, SIZE as u64, "sent");
            assert!(finish(&e, false));
        } else {
            assert_eq!(wrote, Wrote::default());
        }
        assert_eq!(states(&e, 0, 4), vec![State::Pool; 4]);
        assert!(!e.slots.get(0).unwrap().peek().busy());
        assert_eq!(fake_disk(&e).in_use(), 0);
        check(&e);
        reads_back(&e, 0, 4);
        // A later writeback takes them again.
        e.env.write_fail.store(false, SeqCst);
        assert_eq!(wb(&e, None, u64::MAX, true).bytes, 4 * RUNS_LEN as u64);
        free_all(&e);
    }
}

/// An object that cannot be copied into its extent fails that extent as a write error, unsent:
/// the objects packed before it go back to the pool and the extent goes back.
#[test]
fn an_object_that_cannot_be_copied_into_its_extent_fails_the_write() {
    for sync in [true, false] {
        let e = engine(1);
        fill(&e, 0, 4, None);
        e.env.fill_ok.store(2, SeqCst);
        assert_eq!(wb(&e, None, u64::MAX, sync), Wrote::default());
        assert_eq!(e.env.sent.load(SeqCst), 0, "sent");
        assert_eq!(states(&e, 0, 4), vec![State::Pool; 4]);
        assert!((0..4).all(|i| !e.slots.get(i).unwrap().peek().busy()));
        assert_eq!(fake_disk(&e).in_use(), 0);
        assert_eq!(fake_disk(&e).released.lock().unwrap()[0], 1);
        assert!(e.gate().idle());
        check(&e);
        reads_back(&e, 0, 4);
        e.env.fill_ok.store(usize::MAX, SeqCst);
        assert_eq!(wb(&e, None, u64::MAX, true).bytes, 4 * RUNS_LEN as u64);
        free_all(&e);
    }
}

/// A fault read that cannot copy its object out of the extent read, raw or compressed, fails
/// as an I/O error rather than leaving the page as it was.
#[test]
fn a_fault_read_that_cannot_copy_its_object_out_fails() {
    let e = engine(1);
    e.store(0, &noise(1), None, Source::Other).unwrap();
    e.store(1, &runs(1), None, Source::Other).unwrap();
    wb(&e, None, u64::MAX, true);
    assert_eq!(states(&e, 0, 2), vec![State::Disk; 2]);
    e.env.copy_fail.store(true, SeqCst);
    for index in 0..2 {
        let out = blank();
        assert_eq!(e.load(index, &out), Err(Error::Io), "slot {index}");
    }
    assert_eq!(e.snapshot().swapped_read_error, 2);
    e.env.copy_fail.store(false, SeqCst);
    let out = blank();
    e.load(0, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&noise(1)));
    e.load(1, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&runs(1)));
    check(&e);
    free_all(&e);
}

#[test]
fn a_write_that_cannot_start_gives_its_extent_back() {
    let e = engine(1);
    fill(&e, 0, 4, None);
    e.env.no_write.store(true, SeqCst);
    assert_eq!(wb(&e, None, u64::MAX, true), Wrote::default());
    assert_eq!(fake_disk(&e).in_use(), 0);
    assert_eq!(fake_disk(&e).released.lock().unwrap()[0], 1);
    check(&e);
}

#[test]
fn a_free_or_a_store_during_the_write_wins_over_its_completion() {
    let e = engine(1);
    fill(&e, 0, 4, None);
    wb(&e, None, u64::MAX, false);
    // A free of a moving slot frees the pool copy; a store after it is a later entry.
    e.free(1);
    e.free(2);
    e.store(2, &runs(42), None, Source::Other).unwrap();
    assert!(
        e.slots.get(2).unwrap().peek().busy(),
        "busy until the completion"
    );
    check(&e);
    assert!(finish(&e, true));
    assert_eq!(
        states(&e, 0, 4),
        vec![State::Disk, State::Empty, State::Pool, State::Disk]
    );
    assert!(!e.slots.get(2).unwrap().peek().busy());
    assert_eq!(fake_disk(&e).word(0), (2, 0, ROOT));
    check(&e);
    let out = blank();
    e.load(2, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&runs(42)));
    free_all(&e);
}

#[test]
fn a_write_whose_slots_all_went_gives_its_extent_back_at_its_end() {
    let e = engine(1);
    fill(&e, 0, 2, None);
    wb(&e, None, u64::MAX, false);
    e.free(0);
    e.free(1);
    assert_eq!(fake_disk(&e).word(0), (0, 1, ROOT), "the writer holds it");
    assert!(finish(&e, true));
    assert_eq!(fake_disk(&e).in_use(), 0);
    assert_eq!(fake_disk(&e).released.lock().unwrap()[0], 1);
    check(&e);
}

#[test]
fn objects_fill_extents_to_their_size_and_their_slot_count() {
    // 300 objects of 128 bytes: 256 fill the first extent.
    let e = engine(32);
    fill(&e, 0, 300, None);
    let wrote = wb(&e, None, u64::MAX, true);
    assert_eq!(
        wrote,
        Wrote {
            bytes: 300 * RUNS_LEN as u64,
            io: 2 * SIZE as u64,
        }
    );
    assert_eq!(fake_disk(&e).word(0).0, 256);
    assert_eq!(fake_disk(&e).word(1).0, 44);
    assert_eq!(e.owner_stat(None).wb_exts, 2);
    check(&e);
    reads_back(&e, 0, 300);
    free_all(&e);
    // At most `per_write` slots per extent.
    let e = engine(32);
    e.env.per_write.store(100, SeqCst);
    fill(&e, 0, 300, None);
    assert_eq!(wb(&e, None, u64::MAX, true).io, 3 * SIZE as u64);
    check(&e);
    reads_back(&e, 0, 300);
    free_all(&e);
}

#[test]
fn raw_objects_are_written_and_read_whole() {
    let e = engine(1);
    for i in 0..9 {
        e.store(i, &noise(i as u64 + 1), None, Source::Other)
            .unwrap();
    }
    assert_eq!(e.snapshot().raw_pages, 9);
    let wrote = wb(&e, None, u64::MAX, true);
    assert_eq!(wrote.io, 2 * SIZE as u64, "8 raw pages fill an extent");
    assert_eq!(e.snapshot().raw_pages, 0);
    check(&e);
    for i in 0..9 {
        let out = blank();
        e.load(i, &out).unwrap();
        assert_eq!(bytes(&out), bytes(&noise(i as u64 + 1)));
    }
    free_all(&e);
}

#[test]
fn a_busy_owner_writes_nothing_and_orphans_are_not_picked() {
    let e = engine(1);
    e.env.cgroup(1, 0);
    e.env.cgroup(2, 1);
    fill(&e, 0, 3, Some(1));
    fill(&e, 3, 3, Some(2));
    let id = e.env.owner_of(1).unwrap();
    assert!(e.owners.busy(id));
    assert_eq!(wb(&e, Some(1), u64::MAX, true), Wrote::default());
    e.owners.idle(id);
    // The child's owner becomes an orphan of 1: its objects count for 1 and stay.
    e.env.kill(2);
    e.offline(&2);
    assert_eq!(e.owner_stat(Some(&1)).comp_pages, 6);
    let wrote = wb(&e, Some(1), u64::MAX, true);
    assert_eq!(wrote.bytes, 3 * RUNS_LEN as u64, "less than asked");
    assert_eq!(states(&e, 3, 3), vec![State::Pool; 3]);
    // An offline cgroup or one without objects has nothing to write.
    assert_eq!(wb(&e, Some(2), u64::MAX, true), Wrote::default());
    check(&e);
    free_all(&e);
    assert_eq!(
        e.owners.inspect(id).0,
        1,
        "the writebacks left no reference"
    );
}

#[test]
fn a_full_disk_ends_the_writeback() {
    let e = engine(2);
    e.env.per_write.store(1, SeqCst);
    fill(&e, 0, EXTENTS + 4, None);
    let wrote = wb(&e, None, u64::MAX, true);
    assert_eq!(wrote.io, (EXTENTS * SIZE) as u64);
    assert_eq!(fake_disk(&e).in_use(), EXTENTS);
    check(&e);
    reads_back(&e, 0, EXTENTS + 4);
    free_all(&e);
}

#[test]
fn stop_ends_the_writeback_at_an_extent_and_is_asked_only_while_bytes_remain() {
    let e = engine(2);
    e.env.per_write.store(2, SeqCst);
    fill(&e, 0, 8, None);
    let mut asked = 0;
    assert!(e.gate().enter());
    let wrote = e.writeback(None, u64::MAX, true, || {
        asked += 1;
        asked == 3
    });
    e.exit();
    assert_eq!((wrote.io, asked), (2 * SIZE as u64, 3));
    check(&e);
    // Bytes covered by the first extent: stop is asked once, before it.
    asked = 0;
    assert!(e.gate().enter());
    let wrote = e.writeback(None, 2 * RUNS_LEN as u64, true, || {
        asked += 1;
        false
    });
    e.exit();
    assert_eq!((wrote.io, asked), (SIZE as u64, 1));
    check(&e);
    free_all(&e);
}

/// A stop request is taken at the start of each extent attempt while bytes remain: after the
/// last extent and with nothing to pick too, but not once the bytes are written, and not by a
/// writeback that finds its owner busy.
#[test]
fn a_stop_request_is_taken_while_bytes_remain_even_with_nothing_left_to_pick() {
    let e = engine(2);
    e.env.per_write.store(2, SeqCst);
    fill(&e, 0, 4, None);
    let bit = Cell::new(false);
    let mut asked = 0;
    // A request comes in while the last extent is written, and nothing is left to pick after.
    let wrote = wb_stop(&e, u64::MAX, || {
        asked += 1;
        let set = bit.replace(false);
        if asked == 2 {
            bit.set(true);
        }
        set
    });
    assert_eq!((wrote.io, asked), (2 * SIZE as u64, 3));
    assert!(!bit.get(), "left for the next writeback");
    // Nothing to pick at all.
    bit.set(true);
    asked = 0;
    let wrote = wb_stop(&e, u64::MAX, || {
        asked += 1;
        bit.replace(false)
    });
    assert_eq!((wrote, asked), (Wrote::default(), 1));
    assert!(!bit.get(), "not taken without a candidate");
    // A request that comes in once the bytes are written stays.
    fill(&e, 4, 4, None);
    asked = 0;
    let wrote = wb_stop(&e, 2 * RUNS_LEN as u64, || {
        asked += 1;
        let set = bit.replace(false);
        bit.set(true);
        set
    });
    assert_eq!((wrote.io, asked), (SIZE as u64, 1));
    assert!(bit.get(), "taken with the bytes written");
    // Nor does a writeback that finds its owner busy take it.
    assert!(e.owners.busy(ROOT));
    asked = 0;
    let wrote = wb_stop(&e, u64::MAX, || {
        asked += 1;
        bit.replace(false)
    });
    e.owners.idle(ROOT);
    assert_eq!((wrote, asked), (Wrote::default(), 0));
    assert!(bit.get());
    check(&e);
    free_all(&e);
}

#[test]
fn a_writeback_of_a_cgroup_with_no_owner_takes_a_stop_request_once() {
    let e = engine(2);
    e.env.cgroup(7, 0);
    let bit = Cell::new(true);
    let mut asked = 0;
    assert!(e.gate().enter());
    let wrote = e.writeback(Some(&7), u64::MAX, true, || {
        asked += 1;
        bit.replace(false)
    });
    // Nothing is asked for no bytes.
    let none = e.writeback(Some(&7), 0, true, || {
        asked += 1;
        false
    });
    e.exit();
    assert_eq!(
        (wrote, none, asked),
        (Wrote::default(), Wrote::default(), 1)
    );
    assert!(
        !bit.get(),
        "taken as the zgroup writeback of an empty cgroup takes it"
    );
}

#[test]
fn a_stopped_gate_ends_the_writeback_at_the_next_extent() {
    let e = engine(2);
    e.env.per_write.store(2, SeqCst);
    fill(&e, 0, 8, None);
    let mut asked = 0;
    assert!(e.gate().enter());
    let wrote = e.writeback(None, u64::MAX, true, || {
        asked += 1;
        if asked == 2 {
            e.gate().stop();
        }
        false
    });
    assert_eq!(wrote.io, SIZE as u64);
    e.exit();
    assert!(e.gate().idle());
    assert_eq!(e.env.drained.load(SeqCst), 1);
    check(&e);
}

#[test]
fn a_readback_inside_a_stopped_gate_reads_nothing() {
    let e = engine(1);
    fill(&e, 0, 2, None);
    wb(&e, None, u64::MAX, true);
    assert!(e.gate().enter());
    assert!(!e.gate().stop());
    e.env.rescheds.store(0, SeqCst);
    assert_eq!(e.readback(None, u64::MAX), 0);
    assert_eq!(
        (e.env.reads.load(SeqCst), e.env.rescheds.load(SeqCst)),
        (0, 0),
        "a scan or a read after the stop"
    );
    assert_eq!(fake_disk(&e).word(0), (2, 0, ROOT), "pinned");
    e.exit();
    assert!(e.gate().idle());
    check(&e);
}

#[test]
fn nothing_is_written_or_read_without_a_disk() {
    let e = engine_with(1, None);
    fill(&e, 0, 2, None);
    assert_eq!(wb(&e, None, u64::MAX, true), Wrote::default());
    assert_eq!(rb(&e, None, u64::MAX), 0);
    check(&e);
}

#[test]
fn readback_puts_whole_extents_back_into_the_pool() {
    let e = engine(32);
    e.env.cgroup(1, 0);
    fill(&e, 0, 300, Some(1));
    wb(&e, Some(1), u64::MAX, true);
    assert_eq!(e.owner_stat(Some(&1)).wb_exts, 2);
    // One byte asks for one extent: its objects come back, the other extent stays.
    assert_eq!(rb(&e, Some(1), 1), SIZE as u64);
    assert_eq!(e.env.reads.load(SeqCst), 1);
    assert_eq!(states(&e, 0, 256), vec![State::Pool; 256]);
    assert_eq!(states(&e, 256, 44), vec![State::Disk; 44]);
    let stat = e.owner_stat(Some(&1));
    assert_eq!((stat.comp_pages, stat.wb_pages, stat.wb_exts), (256, 44, 1));
    assert_eq!(stat.wb_drop, 0, "a readback is not a free");
    assert_eq!(fake_disk(&e).released.lock().unwrap()[0], 1);
    check(&e);
    reads_back(&e, 0, 300);
    // The rest, and nothing more to read after.
    assert_eq!(rb(&e, Some(1), u64::MAX), SIZE as u64);
    assert_eq!(rb(&e, Some(1), u64::MAX), 0);
    assert_eq!(e.owner_stat(Some(&1)).wb_pages, 0);
    check(&e);
    reads_back(&e, 0, 300);
    // Restored objects can be written back again.
    assert_eq!(wb(&e, Some(1), u64::MAX, true).io, 2 * SIZE as u64);
    check(&e);
    free_all(&e);
}

#[test]
fn readback_leaves_objects_it_cannot_place_or_read() {
    let e = engine(1);
    fill(&e, 0, 4, None);
    wb(&e, None, u64::MAX, true);
    e.env.fail_fast.store(2, SeqCst);
    assert_eq!(rb(&e, None, 1), SIZE as u64);
    assert_eq!(
        states(&e, 0, 4),
        vec![State::Disk, State::Disk, State::Pool, State::Pool]
    );
    check(&e);
    // A batch that places nothing still reads each extent once.
    e.env.fail_fast.store(1000, SeqCst);
    assert_eq!(rb(&e, None, u64::MAX), SIZE as u64);
    e.env.fail_fast.store(0, SeqCst);
    check(&e);
    e.env.disk_fail.store(true, SeqCst);
    assert_eq!(rb(&e, None, u64::MAX), 0);
    assert_eq!(fake_disk(&e).word(0), (2, 0, ROOT), "unpinned");
    e.env.disk_fail.store(false, SeqCst);
    check(&e);
    reads_back(&e, 0, 4);
    free_all(&e);
}

#[test]
fn readback_reads_a_batch_of_extents_per_scan() {
    let n = 2 * super::super::writeback::BATCH + 3;
    let e = engine_with(8, Some(FakeDisk::new(n)));
    e.env.per_write.store(1, SeqCst);
    fill(&e, 0, n, None);
    assert_eq!(wb(&e, None, u64::MAX, true).io, (n * SIZE) as u64);
    let leaves = e.slots.leaves().published();
    e.env.rescheds.store(0, SeqCst);
    assert_eq!(rb(&e, None, u64::MAX), (n * SIZE) as u64);
    assert_eq!(e.env.reads.load(SeqCst), n);
    // Three batches, each with one restoring scan of the table; the walks over the extent words
    // between them are short.
    assert!(
        e.env.rescheds.load(SeqCst) <= 3 * leaves,
        "{} scans of {leaves} leaves",
        e.env.rescheds.load(SeqCst)
    );
    check(&e);
    reads_back(&e, 0, n);
    free_all(&e);
}

/// A first batch whose objects all stay on the disk does not end the readback: the next batch
/// goes on with the later extents, and no extent is read twice.
#[test]
fn readback_goes_past_a_batch_that_restores_nothing_and_reads_each_extent_once() {
    let batch = super::super::writeback::BATCH;
    let n = batch + 3;
    let e = engine_with(8, Some(FakeDisk::new(n)));
    e.env.per_write.store(1, SeqCst);
    fill(&e, 0, n, None);
    assert_eq!(wb(&e, None, u64::MAX, true).io, (n * SIZE) as u64);
    // Every object of the first batch gets no memory.
    e.env.fail_fast.store(batch, SeqCst);
    assert_eq!(rb(&e, None, (n * SIZE) as u64), (n * SIZE) as u64);
    assert_eq!(e.env.reads.load(SeqCst), n, "an extent read twice");
    assert_eq!(states(&e, 0, batch), vec![State::Disk; batch]);
    assert_eq!(states(&e, batch, 3), vec![State::Pool; 3]);
    check(&e);
    // The next call reads the rest.
    assert_eq!(rb(&e, None, u64::MAX), (batch * SIZE) as u64);
    assert_eq!(states(&e, 0, n), vec![State::Pool; n]);
    check(&e);
    reads_back(&e, 0, n);
    free_all(&e);
}

#[test]
fn a_short_object_from_the_disk_leaves_no_old_bytes_in_the_page() {
    // An object of the device that decodes to half a page, as a forged one could.
    let e = engine(1);
    e.env.short_ok.store(true, SeqCst);
    let half: Vec<u8> = (0..PAGE / 2).map(|i| (i / 64) as u8 + 1).collect();
    let data = rle(&half);
    let entry = Entry {
        state: State::Disk,
        handle: 0,
        len: data.len(),
        algo: ALGO,
        owner: ROOT,
        age: 0,
    };
    plant(&e, 0, entry, &data);
    let out = blank();
    e.load(0, &out).unwrap();
    let got = bytes(&out);
    assert_eq!(&got[..PAGE / 2], &half[..]);
    assert!(got[PAGE / 2..].iter().all(|&b| b == 0), "old bytes left");
    // Put back into the pool by a readback, it reads the same.
    assert_eq!(rb(&e, None, u64::MAX), SIZE as u64);
    assert_eq!(e.slots.get(0).unwrap().entry().state, State::Pool);
    let out = blank();
    e.load(0, &out).unwrap();
    assert_eq!(bytes(&out), got);
    check(&e);
}

/// A fault read that finds its extent at the most readers fails and takes no reference off
/// the readers that hold it: the extent stays until the last of them is done.
#[test]
fn a_fault_read_of_an_extent_at_its_reader_limit_fails_and_takes_nothing() {
    let e = engine(1);
    fill(&e, 0, 1, None);
    wb(&e, None, u64::MAX, true);
    let disk = fake_disk(&e);
    let word = &disk.words[0];
    let readers = 0xffff;
    for _ in 0..readers {
        assert!(extent::get(word));
    }
    let out = blank();
    assert_eq!(e.load(0, &out), Err(Error::Io));
    assert_eq!(disk.word(0), (1, readers, ROOT), "references");
    assert_eq!(e.snapshot().swapped_read_error, 1);
    assert!(e.gate().idle());
    // The object goes while the readers still read its extent.
    e.free(0);
    for _ in 1..readers {
        e.changed(disk, 0, extent::put(word), None);
    }
    assert_eq!(disk.in_use(), 1, "given back under a reader");
    e.changed(disk, 0, extent::put(word), None);
    assert_eq!(disk.in_use(), 0);
    assert_eq!(disk.released.lock().unwrap()[0], 1);
    check(&e);
}

#[test]
fn a_teardown_waits_for_an_async_write_then_clears_the_slots() {
    let e = engine(1);
    fill(&e, 0, 4, None);
    wb(&e, None, u64::MAX, false);
    assert!(!e.gate().stop(), "a write in flight");
    assert!(finish(&e, true));
    assert_eq!(e.env.drained.load(SeqCst), 1);
    assert!(e.gate().idle());
    e.clear();
    assert_eq!(fake_disk(&e).in_use(), 0);
    check(&e);
}

// The races.

/// Two objects of the root in slots 0 and 1, sent asynchronously in extent 0 and not ended.
fn queued() -> Test {
    let e = engine(1);
    fill(&e, 0, 2, None);
    wb(&e, None, u64::MAX, false);
    e
}

/// Reads slot `index`: [`fill`]'s page, or zeroes once freed.
fn read_either(e: &Test, index: usize) {
    let out = blank();
    e.load(index, &out).unwrap();
    let got = bytes(&out);
    assert!(
        got == bytes(&runs(index as u8)) || got == vec![0; PAGE],
        "torn read of slot {index}"
    );
}

/// After a race: the state is consistent, the rest reads back, and freeing everything gives
/// every extent back exactly once.
fn settle(e: &Test) {
    check(e);
    for index in 0..2 {
        read_either(e, index);
    }
    free_all(e);
    let released = fake_disk(e).released.lock().unwrap().clone();
    assert!(released.iter().all(|&n| n <= 1), "released {released:?}");
}

/// The completion turns slot 0 live while it is freed and read: the extent stays until the
/// completion has handled slot 1 too.
#[test]
fn a_completion_racing_a_free_and_a_read_of_its_first_object() {
    let runs = explore(
        BOUND,
        queued,
        vec![
            body(|e: &Test| assert!(finish(e, true))),
            body(|e: &Test| e.free(0)),
            body(|e: &Test| read_either(e, 0)),
        ],
        |e| {
            assert_eq!(e.slots.get(1).unwrap().entry().state, State::Disk);
            let out = blank();
            e.load(1, &out).unwrap();
            assert_eq!(bytes(&out), bytes(&runs(1)));
            settle(e);
        },
    );
    assert!(runs > 100, "{runs} schedules");
}

/// The last two live objects of an extent go from two sides while one is read.
#[test]
fn two_frees_and_a_read_give_an_extent_back_once() {
    explore(
        BOUND,
        || {
            let e = queued();
            assert!(finish(&e, true));
            e
        },
        vec![
            body(|e: &Test| e.free(0)),
            body(|e: &Test| e.free(1)),
            body(|e: &Test| read_either(e, 0)),
        ],
        |e| {
            check(e);
            assert_eq!(fake_disk(e).in_use(), 0);
            assert_eq!(fake_disk(e).released.lock().unwrap()[0], 1);
        },
    );
}

/// The teardown of the kernel side: stop the gate, wait until it is idle, take every slot out
/// (the extents are still there), then free the backing state.
fn teardown(s: &Stopping) {
    s.busy.store(!s.e.gate().stop(), SeqCst);
    s.reads.store(s.e.env.reads.load(SeqCst), SeqCst);
    while !s.e.gate().idle() {
        model::spin();
    }
    s.e.clear();
    s.e.env.torn_down.store(true, SeqCst);
}

fn after_teardown(s: &Stopping) {
    check(&s.e);
    assert_eq!(s.e.snapshot().pages, 0);
    assert_eq!(fake_disk(&s.e).in_use(), 0);
    let busy = usize::from(s.busy.load(SeqCst));
    assert_eq!(s.e.env.drained.load(SeqCst), busy, "wakes");
}

#[test]
fn a_teardown_racing_the_end_of_an_async_write() {
    explore(
        BOUND,
        || stopping(queued()),
        vec![
            body(|s: &Stopping| assert!(finish(&s.e, true))),
            body(teardown),
        ],
        after_teardown,
    );
}

#[test]
fn a_teardown_racing_a_writeback_call() {
    explore(
        BOUND,
        || {
            let e = engine(1);
            fill(&e, 0, 2, None);
            stopping(e)
        },
        vec![
            body(|s: &Stopping| {
                if s.e.gate().enter() {
                    s.e.writeback(None, u64::MAX, true, || false);
                    s.e.exit();
                }
            }),
            body(teardown),
        ],
        after_teardown,
    );
}

/// A teardown stops the gate while a readback holds pins on two extents: the readback reads no
/// extent after the stop but the one it is reading, drops every pin, and the teardown that
/// waited for it takes the rest out.
#[test]
fn a_teardown_racing_a_readback_call() {
    explore(
        BOUND,
        || {
            let e = engine(1);
            e.env.per_write.store(1, SeqCst);
            fill(&e, 0, 2, None);
            wb(&e, None, u64::MAX, true);
            stopping(e)
        },
        vec![
            body(|s: &Stopping| {
                if s.e.gate().enter() {
                    s.e.readback(None, u64::MAX);
                    s.e.exit();
                }
            }),
            body(teardown),
        ],
        |s| {
            after_teardown(s);
            let after = s.e.env.reads.load(SeqCst) - s.reads.load(SeqCst);
            assert!(after <= 1, "{after} extents read after the stop");
        },
    );
}

/// A free and a store of another cgroup into a slot that a writeback of cgroup 1 picked: the
/// extent holds objects of one owner only.
#[test]
fn a_slot_that_changes_owner_after_the_pick_is_not_packed() {
    explore(
        BOUND,
        || {
            let e = engine(1);
            e.env.cgroup(1, 0);
            e.env.cgroup(2, 0);
            fill(&e, 0, 1, Some(1));
            e.store(1, &runs(1), Some(&2), Source::Other).unwrap();
            e
        },
        vec![
            body(|e: &Test| {
                wb(e, Some(1), u64::MAX, true);
            }),
            body(|e: &Test| {
                e.free(0);
                e.store(0, &runs(0), Some(&2), Source::Other).unwrap();
            }),
        ],
        |e| {
            check(e);
            let entry = e.slots.get(0).unwrap().entry();
            assert_eq!(entry.owner, e.env.owner_of(2).unwrap());
            assert_ne!(entry.state, State::Disk, "packed for cgroup 1");
            settle(e);
        },
    );
}

/// Slot 0, picked by a writeback of cgroup 1, is freed, stored by cgroup 2 and sent by its
/// writeback, then freed and stored by cgroup 1 again, all before the first writeback packs
/// it: the slot is busy until cgroup 2's write ends, so the first writeback passes over it, and
/// that end does not turn the new object into the old one on the disk. One preemption is
/// enough for every such order.
#[test]
fn a_slot_that_another_write_holds_after_the_pick_is_not_packed() {
    explore(
        1,
        || {
            let e = engine(1);
            e.env.cgroup(1, 0);
            e.env.cgroup(2, 0);
            fill(&e, 0, 2, Some(1));
            e
        },
        vec![
            body(|e: &Test| {
                wb(e, Some(1), u64::MAX, false);
            }),
            body(|e: &Test| {
                e.free(0);
                e.store(0, &runs(7), Some(&2), Source::Other).unwrap();
                wb(e, Some(2), u64::MAX, false);
                e.free(0);
                e.store(0, &runs(8), Some(&1), Source::Other).unwrap();
            }),
        ],
        |e| {
            while finish(e, true) {}
            check(e);
            let out = blank();
            e.load(0, &out).unwrap();
            assert_eq!(bytes(&out), bytes(&runs(8)), "slot 0");
            e.load(1, &out).unwrap();
            assert_eq!(bytes(&out), bytes(&runs(1)), "slot 1");
            free_all(e);
        },
    );
}

/// A synchronous writeback racing a free of one of its slots and a read of the other.
#[test]
fn a_sync_writeback_racing_a_free_and_a_read() {
    explore(
        BOUND,
        || {
            let e = engine(1);
            fill(&e, 0, 2, None);
            e
        },
        vec![
            body(|e: &Test| {
                wb(e, None, u64::MAX, true);
            }),
            body(|e: &Test| e.free(0)),
            body(|e: &Test| read_either(e, 1)),
        ],
        settle,
    );
}

/// A readback racing a free of an object it is putting back and a fault read of another.
#[test]
fn a_readback_racing_a_free_and_a_read() {
    explore(
        BOUND,
        || {
            let e = queued();
            assert!(finish(&e, true));
            e
        },
        vec![
            body(|e: &Test| {
                rb(e, None, u64::MAX);
            }),
            body(|e: &Test| e.free(0)),
            body(|e: &Test| read_either(e, 1)),
        ],
        settle,
    );
}
