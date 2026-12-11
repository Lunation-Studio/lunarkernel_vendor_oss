/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * What features hooked into the zram host may call: the object pool and the
 * compression streams of a device. The host passes the struct zram in its
 * calls to the feature. Built in only, like the host: nothing here is
 * exported.
 */
#ifndef LUNAR_ZRAM_H
#define LUNAR_ZRAM_H

#include <linux/types.h>

struct block_device;
struct zcomp_strm;
struct zram;

/*
 * Objects in the device's pool. zram_pool_alloc() returns a handle or an
 * ERR_PTR value: -ENOMEM when the pool is over mem_limit afterwards (the
 * object is freed again), and it updates mem_used_max like a store. Freeing,
 * the reads and the write never sleep; the code between
 * zram_pool_read_begin() and zram_pool_read_end() may.
 *
 * An object that spans two pool pages is copied to local_copy (len bytes) by
 * zram_pool_read_begin(); the pool page cannot move until
 * zram_pool_read_end().
 */
unsigned long zram_pool_alloc(struct zram *zram, size_t len, gfp_t gfp);
void zram_pool_free(struct zram *zram, unsigned long handle);
void *zram_pool_read_begin(struct zram *zram, unsigned long handle, size_t len,
			   void *local_copy);
void zram_pool_read_end(struct zram *zram, unsigned long handle, size_t len,
			void *mem);
void zram_pool_write(struct zram *zram, unsigned long handle, const void *mem,
		     size_t len);
/* Compressed sizes from this one up are stored as the page itself */
size_t zram_pool_huge_size(struct zram *zram);
/* Memory the pool holds, in bytes */
u64 zram_pool_bytes(struct zram *zram);

/*
 * The per-cpu compression streams of the algorithm of priority prio (0 is
 * comp_algorithm). zram_comp_name() returns NULL when the device has no
 * algorithm at that priority. The streams exist only while the device is
 * set up (init_done(), between disksize and reset) and only for a priority
 * with an algorithm; the stream calls do not check either. zram_stream_get()
 * may sleep, and it holds the stream's mutex until zram_stream_put().
 */
const char *zram_comp_name(struct zram *zram, u32 prio);
struct zcomp_strm *zram_stream_get(struct zram *zram, u32 prio);
void zram_stream_put(struct zcomp_strm *strm);
/* Compresses one page; the result is zram_stream_buffer(), *len bytes */
int zram_stream_compress(struct zram *zram, u32 prio, struct zcomp_strm *strm,
			 const void *src, unsigned int *len);
const void *zram_stream_buffer(struct zcomp_strm *strm);
/* Room for zram_pool_read_begin() of an object read with this stream */
void *zram_stream_local_copy(struct zcomp_strm *strm);
int zram_stream_decompress(struct zram *zram, u32 prio, struct zcomp_strm *strm,
			   const void *src, unsigned int len, void *dst);

/*
 * The device of bdev if it is a zram disk, else NULL; the caller keeps bdev
 * open. For a feature that serves the device's I/O without a bio (a swap
 * hook): it counts its failed reads and writes in io_stat as the bio path
 * does.
 */
struct zram *zram_of_bdev(struct block_device *bdev);
void zram_read_failed(struct zram *zram);
void zram_write_failed(struct zram *zram);

#endif
