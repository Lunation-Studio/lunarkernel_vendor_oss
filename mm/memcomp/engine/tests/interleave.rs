// SPDX-License-Identifier: GPL-2.0-only

//! The engine's protocols under every schedule with up to two preemptions.

use std::sync::atomic::{
    AtomicBool,
    Ordering::SeqCst, //
};

use super::model::{
    self,
    explore,
    Body, //
};
use super::*;

const BOUND: usize = 2;

/// An engine and whether its teardown found I/O in flight.
struct Stopping {
    e: Test,
    busy: AtomicBool,
}

fn body<S>(f: impl Fn(&S) + Send + Sync + 'static) -> Body<S> {
    Box::new(move |s: &S| {
        f(s);
        balanced();
    })
}

fn stored(index: usize, seed: u8) -> Test {
    let e = engine(1);
    e.store(index, &runs(seed), None, Source::Other).unwrap();
    e
}

/// Reads the slot; it holds `seed`'s page or nothing.
fn read_either(e: &Test, index: usize, seed: u8) {
    let out = blank();
    e.load(index, &out).unwrap();
    let got = bytes(&out);
    assert!(
        got == bytes(&runs(seed)) || got == vec![0; PAGE],
        "torn read"
    );
}

#[test]
fn a_free_racing_a_read_frees_once() {
    let runs = explore(
        BOUND,
        || stored(0, 1),
        vec![
            body(|e: &Test| read_either(e, 0, 1)),
            body(|e: &Test| e.free(0)),
        ],
        |e| {
            check(e);
            assert_eq!(e.env.live_objects(), 0);
        },
    );
    assert!(runs > 10, "{runs} schedules");
}

#[test]
fn a_free_racing_a_discard_frees_once() {
    explore(
        BOUND,
        || stored(0, 1),
        vec![body(|e: &Test| e.free(0)), body(|e: &Test| e.discard(0, 1))],
        |e| {
            check(e);
            assert_eq!(e.env.live_objects(), 0);
        },
    );
}

#[test]
fn a_slot_freed_under_a_holder_keeps_its_next_page() {
    // The holder is an engine work with the slot locked; the swap core frees the slot,
    // returns, allocates it again and stores a new page.
    explore(
        BOUND,
        || stored(0, 1),
        vec![
            body(|e: &Test| {
                let lock = e.lock(e.slots.get(0).unwrap());
                model::point();
                drop(lock);
            }),
            body(|e: &Test| {
                e.free(0);
                e.store(0, &runs(2), None, Source::Other).unwrap();
            }),
        ],
        |e| {
            check(e);
            assert_eq!(e.env.live_objects(), 1);
            let out = blank();
            e.load(0, &out).unwrap();
            assert_eq!(bytes(&out), bytes(&runs(2)), "the new page was freed");
        },
    );
}

#[test]
fn a_free_during_an_update_under_the_lock_is_not_lost() {
    explore(
        BOUND,
        || stored(0, 1),
        vec![
            body(|e: &Test| {
                let lock = e.lock(e.slots.get(0).unwrap());
                let entry = lock.entry();
                if entry.state == State::Pool {
                    lock.replace(Entry { age: 5, ..entry });
                }
                drop(lock);
            }),
            body(|e: &Test| e.free(0)),
        ],
        |e| {
            check(e);
            let state = e.slots.get(0).unwrap().entry().state;
            assert_eq!(state, State::Empty, "the free was lost");
        },
    );
}

#[test]
fn a_free_racing_an_overwrite_leaves_counts_right() {
    explore(
        BOUND,
        || stored(0, 1),
        vec![
            body(|e: &Test| e.store(0, &runs(2), None, Source::Other).unwrap()),
            body(|e: &Test| e.free(0)),
        ],
        |e| {
            check(e);
            read_either(e, 0, 2);
        },
    );
}

#[test]
fn two_stores_into_a_new_leaf_publish_one() {
    for spare in [false, true] {
        explore(
            BOUND,
            move || {
                let e = engine(2);
                if spare {
                    e.slots.leaves().give_spare();
                }
                e
            },
            vec![
                body(|e: &Test| e.store(0, &runs(1), None, Source::Other).unwrap()),
                body(|e: &Test| e.store(1, &runs(2), None, Source::Other).unwrap()),
            ],
            move |e| {
                check(e);
                let leaves = e.slots.leaves();
                assert_eq!(leaves.published(), 1);
                let made = leaves.allocs.load(SeqCst) + usize::from(spare);
                let kept = 1 + usize::from(leaves.has_spare()) + leaves.frees.load(SeqCst);
                assert_eq!(made, kept, "a leaf leaked");
            },
        );
    }
}

/// An engine with cgroup 1 under the root.
fn with_cgroup() -> Test {
    let e = engine(1);
    e.env.cgroup(1, 0);
    e
}

/// After a run: drop every object and the cgroup; no owner but the root may stay.
fn no_owner_leaks(e: &Test) {
    check(e);
    if e.env.owner_of(1).is_some() {
        e.env.kill(1);
        e.offline(&1);
    }
    e.clear();
    check(e);
    assert_eq!(used(e), 1, "an owner leaked");
}

#[test]
fn a_store_racing_the_offline_of_its_cgroup_leaks_no_owner() {
    explore(
        BOUND,
        with_cgroup,
        vec![
            body(|e: &Test| e.store(0, &runs(1), Some(&1), Source::Other).unwrap()),
            body(|e: &Test| {
                e.env.kill(1);
                e.offline(&1);
            }),
        ],
        |e| {
            // An offline cgroup keeps no owner.
            assert_eq!(e.env.owner_of(1), None);
            no_owner_leaks(e);
        },
    );
}

#[test]
fn two_first_stores_of_a_cgroup_share_one_owner() {
    explore(
        BOUND,
        with_cgroup,
        vec![
            body(|e: &Test| e.store(0, &runs(1), Some(&1), Source::Other).unwrap()),
            body(|e: &Test| e.store(1, &runs(2), Some(&1), Source::Other).unwrap()),
        ],
        |e| {
            let id = e.env.owner_of(1).unwrap();
            for index in 0..2 {
                assert_eq!(e.slots.get(index).unwrap().entry().owner, id);
            }
            assert_eq!(used(e), 2);
            no_owner_leaks(e);
        },
    );
}

#[test]
fn an_offline_racing_the_last_free_frees_the_owner_once() {
    explore(
        BOUND,
        || {
            let e = with_cgroup();
            e.store(0, &runs(1), Some(&1), Source::Other).unwrap();
            e
        },
        vec![
            body(|e: &Test| {
                e.env.kill(1);
                e.offline(&1);
            }),
            body(|e: &Test| e.free(0)),
        ],
        |e| {
            check(e);
            assert_eq!(used(e), 1, "the owner was not freed");
            let stat = e.owner_stat(None);
            assert_eq!((stat.comp_pages, stat.comp_drop), (0, 128));
        },
    );
}

/// A disk read racing a teardown: the teardown waits for it, and wakes once if it waited.
#[test]
fn no_disk_read_outlives_the_gate() {
    explore(
        BOUND,
        || {
            let e = engine(1);
            plant_disk(&e, 3, 6);
            Stopping {
                e,
                busy: AtomicBool::new(false),
            }
        },
        vec![
            body(|s: &Stopping| {
                let out = blank();
                if s.e.load(3, &out).is_ok() {
                    assert_eq!(bytes(&out), bytes(&runs(6)));
                }
            }),
            body(|s: &Stopping| {
                s.busy.store(!s.e.gate().stop(), SeqCst);
                while !s.e.gate().idle() {
                    model::spin();
                }
                s.e.env.torn_down.store(true, SeqCst);
            }),
        ],
        |s| {
            check(&s.e);
            let busy = usize::from(s.busy.load(SeqCst));
            assert_eq!(s.e.env.drained.load(SeqCst), busy);
        },
    );
}

/// Puts `seed`'s page into slot `index` as an object on the backing device at position 77.
fn plant_disk(e: &Test, index: usize, seed: u8) {
    let data = rle(&bytes(&runs(seed)));
    let entry = Entry {
        state: State::Disk,
        handle: 77,
        len: data.len(),
        algo: ALGO,
        owner: ROOT,
        age: 0,
    };
    plant(e, index, entry, &data);
}

#[test]
fn a_free_racing_a_disk_read_keeps_the_object_until_the_read() {
    let runs = explore(
        BOUND,
        || {
            let e = engine(1);
            plant_disk(&e, 3, 6);
            e
        },
        vec![
            body(|e: &Test| read_either(e, 3, 6)),
            body(|e: &Test| e.free(3)),
        ],
        |e| {
            check(e);
            assert_eq!(e.env.disk.as_ref().unwrap().in_use(), 0);
            assert_eq!(e.env.disk.as_ref().unwrap().released.lock().unwrap()[0], 1);
        },
    );
    assert!(runs > 10, "{runs} schedules");
}

/// The store's owner is an orphan whose last reference is the new entry, and a free takes
/// the entry at the store's unlock: the store counts before it unlocks.
#[test]
fn a_store_racing_an_offline_and_a_free_counts_before_its_unlock() {
    explore(
        BOUND,
        with_cgroup,
        vec![
            body(|e: &Test| e.store(0, &runs(1), Some(&1), Source::Other).unwrap()),
            body(|e: &Test| {
                e.env.kill(1);
                e.offline(&1);
            }),
            body(|e: &Test| e.free(0)),
        ],
        check,
    );
}

/// A store looks up its cgroup's owner; the cgroup goes offline and the id goes to another
/// cgroup before the store takes its reference.
#[test]
fn a_stale_owner_id_is_not_counted_for_the_cgroup_that_got_it_next() {
    explore(
        BOUND,
        || {
            let e = with_cgroup();
            e.env.cgroup(2, 0);
            // Cgroup 1 has an owner that only the cgroup's reference keeps.
            e.store(5, &runs(1), Some(&1), Source::Other).unwrap();
            e.free(5);
            e
        },
        vec![
            body(|e: &Test| e.store(0, &runs(1), Some(&1), Source::Other).unwrap()),
            body(|e: &Test| {
                e.env.kill(1);
                e.offline(&1);
                e.store(1, &runs(2), Some(&2), Source::Other).unwrap();
            }),
        ],
        |e| {
            check(e);
            let two = e.env.owner_of(2).unwrap();
            assert_ne!(e.slots.get(0).unwrap().entry().owner, two);
        },
    );
}

#[test]
fn two_reads_wait_for_one_holder() {
    let runs = explore(
        BOUND,
        || stored(0, 1),
        vec![
            body(|e: &Test| {
                let lock = e.lock(e.slots.get(0).unwrap());
                model::point();
                drop(lock);
            }),
            body(|e: &Test| read_either(e, 0, 1)),
            body(|e: &Test| read_either(e, 0, 1)),
        ],
        check,
    );
    assert!(runs > 10, "{runs} schedules");
}

/// The explorer reports a lock that is never released instead of spinning on it.
#[test]
#[should_panic(expected = "wait forever")]
fn the_explorer_reports_a_lost_unlock() {
    explore(
        BOUND,
        || stored(0, 1),
        vec![
            body(|e: &Test| {
                let lock = e.lock(e.slots.get(0).unwrap());
                std::mem::forget(lock);
                e.env.preempt_on();
            }),
            body(|e: &Test| read_either(e, 0, 1)),
        ],
        |_| {},
    );
}

/// Two claims, two freed ids: each claim gets its own id, by reuse or a new one.
#[test]
fn two_claims_get_two_ids() {
    explore(
        BOUND,
        || {
            let e = engine(1);
            for _ in 0..3 {
                e.owners.hold(ROOT);
                e.owners.claim(ROOT).unwrap();
            }
            for id in [1, 2] {
                e.owners.offline(id);
                e.owners.put(id);
            }
            e
        },
        vec![
            body(|e: &Test| {
                e.owners.hold(ROOT);
                assert!(e.owners.claim(ROOT).is_some());
            }),
            body(|e: &Test| {
                e.owners.hold(ROOT);
                assert!(e.owners.claim(ROOT).is_some());
            }),
        ],
        |e| {
            let online = (1..5).filter(|&id| e.owners.inspect(id).1 == 1).count();
            assert_eq!(online, 3);
            assert_eq!(used(e), 4);
            // Each claimed owner holds the root as its parent.
            assert_eq!(e.owners.inspect(ROOT).0, 4);
        },
    );
}
