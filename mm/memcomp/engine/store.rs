// SPDX-License-Identifier: GPL-2.0-only

//! Storing pages.
//!
//! A page that is one word repeated is kept as that word. Any other page is compressed in the
//! CPU's stream and copied into a zsmalloc object; a page that does not compress below the huge
//! class size is stored raw. The object is allocated first without sleeping, inside the stream;
//! if that fails, the stream is dropped, the allocation is retried allowed to sleep, and the
//! page is compressed again into the new object (as zram does).

use super::meta::{
    Entry,
    State, //
};
use super::stats::{
    add,
    inc, //
};
use super::{
    Engine,
    Env,
    Error,
    Source, //
};

/// What a page becomes before it goes into a slot.
enum Packed {
    Same(u64),
    Object { handle: u64, len: usize, algo: u8 },
}

/// The first pass over a page, inside its mapping and the stream.
enum First {
    Done(Packed),
    /// The object of this length could not be had without sleeping.
    Retry {
        len: usize,
        raw: bool,
        algo: u8,
    },
    Failed(Error),
}

impl<E: Env> Engine<E> {
    /// Stores `page` in slot `index` for `memcg`, replacing what the slot held.
    pub(crate) fn store(
        &self,
        index: usize,
        page: &E::Page,
        memcg: Option<&E::Memcg>,
        source: Source,
    ) -> Result<(), Error> {
        let result = self.store_one(index, page, memcg);
        self.count_stores(source, 1, result.is_ok());
        result
    }

    /// Stores the pages of a large folio in the slots from `first` on; if one fails, the pages
    /// stored before it are taken out again and the whole folio fails.
    ///
    /// The slots are the folio's while it is in the swap cache, and a failed folio is written
    /// to the same slots again, so taking out whatever is in them loses no swap data. A raw
    /// write to zram0 that races the folio into the same slots may be taken out, and a raw read
    /// before the folio is written again reads zeroes. The cumulative counters (`raw_store`,
    /// the owner's `comp_drop`) keep the pages taken out.
    pub(crate) fn store_folio<'p>(
        &self,
        first: usize,
        pages: impl ExactSizeIterator<Item = &'p E::Page>,
        memcg: Option<&E::Memcg>,
        source: Source,
    ) -> Result<(), Error>
    where
        E::Page: 'p,
    {
        let len = pages.len() as u64;
        let mut result = Ok(());
        for (i, page) in pages.enumerate() {
            if let Err(err) = self.store_one(first + i, page, memcg) {
                for done in first..first + i {
                    self.remove(done);
                }
                result = Err(err);
                break;
            }
        }
        self.count_stores(source, len, result.is_ok());
        result
    }

    fn count_stores(&self, source: Source, pages: u64, ok: bool) {
        let stats = &self.stats;
        let counter = match (source, ok) {
            (Source::Kswapd, true) => &stats.bg_store_ok,
            (Source::Kswapd, false) => &stats.bg_store_fail,
            (Source::Direct, true) => &stats.direct_store_ok,
            (Source::Direct, false) => &stats.direct_store_fail,
            (Source::Other, true) => &stats.pageout_store_ok,
            (Source::Other, false) => &stats.pageout_store_fail,
        };
        add(counter, pages);
    }

    fn store_one(
        &self,
        index: usize,
        page: &E::Page,
        memcg: Option<&E::Memcg>,
    ) -> Result<(), Error> {
        if index >= self.slots.len() {
            return Err(Error::Range);
        }
        let Ok(slot) = self.slots.grow(index) else {
            inc(&self.stats.leaf_fail);
            return Err(Error::NoMem);
        };
        let packed = self.pack(page)?;
        let owner = self.owner_for(memcg);
        let entry = match packed {
            Packed::Same(word) => Entry {
                state: State::Same,
                handle: word,
                len: 0,
                algo: 0,
                owner,
                age: self.env.now(),
            },
            Packed::Object { handle, len, algo } => Entry {
                state: State::Pool,
                handle,
                len,
                algo,
                owner,
                age: self.env.now(),
            },
        };
        let lock = self.lock(slot);
        let old = lock.replace(entry);
        self.drop_entry(old);
        // Counted before the unlock, which may free the entry at once.
        self.count_entry(&entry);
        drop(lock);
        Ok(())
    }

    /// Counts a new entry; its object reference is the owner reference the store took.
    fn count_entry(&self, entry: &Entry) {
        let stats = &self.stats;
        let len = entry.len as u64;
        inc(&stats.pages);
        add(&stats.compressed, len);
        if entry.state == State::Same {
            inc(&stats.samefill_pages);
        } else if entry.len == E::PAGE {
            inc(&stats.raw_pages);
            inc(&stats.raw_store);
            inc(&stats.incompressible);
        }
        if let Some(owner) = self.owners.get(entry.owner) {
            inc(&owner.comp_pages);
            add(&owner.comp_size, len);
        }
    }

    fn pack(&self, page: &E::Page) -> Result<Packed, Error> {
        let env = &self.env;
        let stats = &self.stats;
        let huge = env.huge_class();
        let first = env.read_page(page, |src| {
            if let Some(word) = same_word(src) {
                return First::Done(Packed::Same(word));
            }
            env.compress(src, |out| {
                let Some(out) = out else {
                    inc(&stats.compress_fail);
                    return First::Failed(Error::Compress);
                };
                let raw = out.data.len() >= huge;
                let (data, len) = if raw {
                    (src, E::PAGE)
                } else {
                    (out.data, out.data.len())
                };
                match env.alloc(len, false) {
                    Some(handle) => {
                        env.write_object(handle, data);
                        First::Done(Packed::Object {
                            handle,
                            len,
                            algo: out.algo,
                        })
                    }
                    None => {
                        inc(&stats.zs_fast_fail);
                        First::Retry {
                            len,
                            raw,
                            algo: out.algo,
                        }
                    }
                }
            })
        });
        let (len, raw, algo) = match first {
            First::Done(packed) => return Ok(packed),
            First::Failed(err) => return Err(err),
            First::Retry { len, raw, algo } => (len, raw, algo),
        };
        inc(&stats.zs_retry);
        let Some(handle) = env.alloc(len, true) else {
            inc(&stats.zs_retry_fail);
            inc(&stats.zs_fail);
            return Err(Error::NoMem);
        };
        inc(&stats.zs_retry_success);
        if raw {
            env.read_page(page, |src| env.write_object(handle, src));
            return Ok(Packed::Object { handle, len, algo });
        }
        let result = env.read_page(page, |src| {
            env.compress(src, |out| {
                let Some(out) = out else {
                    inc(&stats.compress_fail);
                    return Err(Error::Compress);
                };
                // The same page compresses to the same length; anything longer does not fit.
                if out.data.len() > len {
                    inc(&stats.zs_alloc_other_fail);
                    return Err(Error::NoMem);
                }
                env.write_object(handle, out.data);
                Ok(Packed::Object {
                    handle,
                    len: out.data.len(),
                    algo: out.algo,
                })
            })
        });
        if result.is_err() {
            env.drop_object(handle);
        }
        result
    }
}

/// The word that `src` repeats, if it is one word repeated.
fn same_word(src: &[u8]) -> Option<u64> {
    let word = |at: usize| {
        let mut word = [0; 8];
        word.copy_from_slice(src.get(at..at + 8)?);
        Some(u64::from_ne_bytes(word))
    };
    let first = word(0)?;
    // The last word first: most pages differ there already.
    if word(src.len() - 8)? != first {
        return None;
    }
    let bytes = first.to_ne_bytes();
    src.chunks_exact(8)
        .all(|chunk| chunk == bytes)
        .then_some(first)
}
