/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * memcomp: the storage engine behind zram0, called by the zram host; the
 * zram OEM layer reads its per memory cgroup numbers with
 * lunar_memcomp_owner_stat(), hands it a backing device with
 * lunar_memcomp_attach_disk() and moves objects of a memory cgroup to and
 * from that device with lunar_memcomp_writeback() and
 * lunar_memcomp_readback().
 *
 * The host calls each function under
 * if (IS_ENABLED(CONFIG_LUNAR_MM_MEMCOMP)), and every call after
 * lunar_memcomp_init() only for a device that it accepted. Between
 * lunar_memcomp_init() and lunar_memcomp_reset() the device's pool and
 * compression streams exist, and the device has a single engine.
 */
#ifndef LUNAR_MEMCOMP_H
#define LUNAR_MEMCOMP_H

#include <linux/mm_types.h>
#include <linux/types.h>
#include <lunar/zram.h>

/* What mm_stat and debug_stat show for a device that the engine serves. */
struct lunar_memcomp_stat {
	/* Pages stored, those written back included. */
	u64 pages;
	/* Compressed bytes stored; a page stored as it is counts a page. */
	u64 compressed;
	/* Pages stored as one repeated word. */
	u64 same_pages;
	/* Pages stored as they are, now and since the device was set up. */
	u64 huge_pages;
	u64 huge_pages_since;
	/* Stores that had to wait for pool memory (debug_stat writestall). */
	u64 writestall;
};

/*
 * The device's pool and streams were set up for disksize bytes. Returns
 * whether the engine serves the device: only device 0, with 4 KiB pages,
 * of at least one page, when its tables could be allocated. Process
 * context, under the host's init lock.
 */
bool lunar_memcomp_init(struct zram *zram, int device, u64 disksize);

/*
 * The device is being reset: frees every object before the pool goes.
 * Nothing else runs on the device. Process context.
 */
void lunar_memcomp_reset(struct zram *zram);

/*
 * Stores page in slot index, replacing what the slot held; returns 0 or a
 * negative errno. May sleep.
 */
int lunar_memcomp_write(struct zram *zram, u32 index, struct page *page);

/*
 * Reads slot index into page; a slot never stored reads as zeroes.
 * Returns 0 or a negative errno. May sleep.
 */
int lunar_memcomp_read(struct zram *zram, u32 index, struct page *page);

/*
 * Frees slot index for the swap core's free notification or a discard.
 * Does not sleep and never misses: a free that finds the slot busy is
 * done by the holder.
 */
void lunar_memcomp_free(struct zram *zram, u32 index);

/* Fills stat for mm_stat. */
void lunar_memcomp_stat(struct zram *zram, struct lunar_memcomp_stat *stat);

/* What zram0 holds for one memory cgroup, or for all of them. */
struct lunar_memcomp_owner_stat {
	/* Pages in memory (pool objects and same-filled pages), their bytes. */
	u64 comp_pages;
	u64 comp_size;
	/* Reads of objects in memory; bytes freed from memory, cumulative. */
	u64 comp_fault;
	u64 comp_drop;
	/* Extents, pages and bytes on the backing device. */
	u64 wb_exts;
	u64 wb_pages;
	u64 wb_size;
	/* Reads from the backing device; bytes freed from it, cumulative. */
	u64 wb_fault;
	u64 wb_drop;
};

/*
 * Fills stat with the numbers of memcg's owner, its orphans included, in
 * the engine that serves zram0; memcg NULL: the sums over all owners.
 * Returns false and leaves stat alone when no engine serves a device. The
 * caller keeps memcg for the call. A memory cgroup costs a walk over the
 * owner ids handed out, NULL a fixed number of reads. Any context: does
 * not sleep.
 */
bool lunar_memcomp_owner_stat(struct mem_cgroup *memcg,
			      struct lunar_memcomp_owner_stat *stat);

/*
 * Hands the engine that serves zram the backing device for its writeback.
 * disk is a reference to a lunar::block::extent::Disk that Arc::into_raw()
 * made; the caller keeps it for the call, and the engine takes its own
 * reference, which it drops when the device is reset. The disk's data is
 * encrypted as its owner set it up: in software, or with inline encryption
 * (not verified off-device). Returns false, taking nothing, when no engine
 * serves zram, when the engine already has a backing device (one per
 * setup of the device) or without CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK.
 * Process context: may sleep.
 */
bool lunar_memcomp_attach_disk(struct zram *zram, const void *disk);

/*
 * Writes up to about bytes of the oldest compressed objects of memcg (NULL:
 * the root memory cgroup) in the engine of zram0 to its backing device,
 * packed into extents of 32 KiB, and returns the bytes of objects written.
 * sync waits for each extent; otherwise the writes end in the background
 * and the slots stay readable meanwhile. If stop is not NULL, bit stop_bit
 * of *stop is tested and cleared atomically at the start of each extent
 * attempt while fewer than bytes are written: after the last extent and
 * when nothing is left to pick too, but not once bytes are written; a set
 * bit ends the writeback at that extent boundary. The caller changes *stop
 * only atomically. io, if not NULL, receives the bytes of I/O: a whole
 * extent for each extent sent. Returns 0 and sets *io to 0 when no engine
 * or no backing device serves zram0, when another writeback of the same
 * memory cgroup is running, or without
 * CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK. The caller keeps memcg for the call.
 * Process context: sleeps.
 */
long lunar_memcomp_writeback(struct mem_cgroup *memcg, u64 bytes, bool sync,
			     unsigned long *stop, unsigned int stop_bit,
			     u64 *io);

/*
 * Reads extents of memcg (NULL: the root memory cgroup) back from the
 * backing device of zram0 into memory until about bytes are read, and
 * returns the bytes read: a whole extent for each extent read. An object
 * that cannot get memory without waiting stays on the device. Returns 0 as
 * lunar_memcomp_writeback() does. The caller keeps memcg for the call.
 * Process context: sleeps.
 */
long lunar_memcomp_readback(struct mem_cgroup *memcg, u64 bytes);

#endif /* LUNAR_MEMCOMP_H */
