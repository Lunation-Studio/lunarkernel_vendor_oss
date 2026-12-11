/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Block I/O, inline encryption, skcipher, keyring and I/O page helpers behind
 * lunar::block::io, lunar::crypto and lunar::mm::Page (android16-6.12,
 * built with CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO). A separate translation unit, so
 * that the DWARF and CRCs of the other helper exports stay as they are. Every
 * function is exported GPL-only as lunar_rust_helper_<name>; bindgen strips
 * the prefix.
 *
 * Context: every helper may sleep, except lunar_rust_helper_bio_io_put(),
 * lunar_rust_helper_bio_defer() and the page copies, which also run in the
 * completion context of a bio.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_BLOCK_IO_H
#define LUNAR_RUST_LUNAR_CSRC_BLOCK_IO_H

#include <linux/atomic.h>
#include <linux/types.h>
#include <linux/workqueue.h>

struct bio;
struct block_device;
struct file;
struct page;
struct work_struct;

/*
 * The inline encryption key, the skcipher handle and the skcipher request are
 * passed as void * (a struct blk_crypto_key *, struct crypto_skcipher * and
 * struct skcipher_request *): the bindings crate has none of the three types,
 * and the Rust side never looks inside them.
 */

/*
 * Sets up, once, the bio pool of lunar (front_pad bytes in front of each bio)
 * and its two completion workqueues. A later call with another front_pad
 * fails with -EINVAL.
 */
int lunar_rust_helper_bio_setup(unsigned int front_pad);
/*
 * bio_alloc_bioset() from the lunar pool with GFP_NOIO: never fails once
 * lunar_rust_helper_bio_setup() succeeded, as the pool is a mempool.
 */
struct bio *lunar_rust_helper_bio_alloc(struct block_device *bdev,
					unsigned short nr_vecs, bool write);
/*
 * INIT_WORK(work, func), then queue_work() on the read or the write
 * completion workqueue of lunar. Runs in the completion context of a bio.
 */
void lunar_rust_helper_bio_defer(struct work_struct *work, work_func_t func,
				 bool write);
/*
 * flush_workqueue() on both completion workqueues; nothing before the first
 * lunar_rust_helper_bio_setup().
 */
void lunar_rust_helper_bio_flush(void);
/*
 * submit_bio_wait(). Inside the submission of another bio (current->bio_list
 * set, as in a stacked block driver), the bio is submitted and waited for on
 * the read workqueue instead, where it can make progress.
 */
int lunar_rust_helper_bio_submit_wait(struct bio *bio);
/* One bio of a block device completed: drop it from the count, wake a drain. */
void lunar_rust_helper_bio_io_put(atomic_t *inflight);
/* Waits until the count is zero, warning every 30 s while it is not. */
void lunar_rust_helper_bio_drain(atomic_t *inflight, struct block_device *bdev);

/*
 * filp_open_block() of the path, read-write, O_EXCL when exclusive: the path
 * is opened as a file, with the permission and LSM checks of the caller.
 * -EPERM from a kernel thread, which has no caller to check.
 */
struct file *lunar_rust_helper_bdev_open(const char *path, bool exclusive);
/* bdev_fput() of a file from lunar_rust_helper_bdev_open(). */
void lunar_rust_helper_bdev_close(struct file *file);
/* bdev_nr_bytes(). */
u64 lunar_rust_helper_bdev_nr_bytes(struct block_device *bdev);

#ifdef CONFIG_BLK_INLINE_ENCRYPTION
/*
 * Allocates a blk_crypto_key, blk_crypto_init_key() and
 * blk_crypto_start_using_key() on bdev. Returns an ERR_PTR() on failure,
 * after freeing (and zeroing) the key.
 */
void *lunar_rust_helper_crypto_key_start(struct block_device *bdev,
					 const u8 *raw, size_t raw_size,
					 unsigned int key_type,
					 unsigned int mode,
					 unsigned int dun_bytes,
					 unsigned int unit);
/*
 * blk_crypto_evict_key(), then kfree_sensitive(). No I/O may use the key
 * any more.
 */
void lunar_rust_helper_crypto_key_stop(struct block_device *bdev, void *key);
/* bio_crypt_set_ctx() with the DUN { dun, 0, ... }; may sleep, never fails. */
void lunar_rust_helper_bio_crypt(struct bio *bio, const void *key, u64 dun);
#endif

/* crypto_alloc_skcipher(name, 0, 0). Returns an ERR_PTR() on failure. */
void *lunar_rust_helper_skcipher_alloc(const char *name);
/* crypto_free_skcipher(). */
void lunar_rust_helper_skcipher_free(void *tfm);
/* crypto_skcipher_setkey(). */
int lunar_rust_helper_skcipher_setkey(void *tfm, const u8 *key,
				      unsigned int len);
/* crypto_skcipher_ivsize(). */
unsigned int lunar_rust_helper_skcipher_ivsize(void *tfm);
/* skcipher_request_alloc(tfm, GFP_NOIO). NULL when out of memory. */
void *lunar_rust_helper_skcipher_request_alloc(void *tfm);
/* skcipher_request_free(). */
void lunar_rust_helper_skcipher_request_free(void *req);
/*
 * Encrypts or decrypts len bytes from the start of src into the start of dst
 * and waits for the result (crypto_wait_req()). iv holds ivsize bytes.
 */
int lunar_rust_helper_skcipher_crypt_page(void *req, struct page *src,
					  struct page *dst, unsigned int len,
					  u8 *iv, bool encrypt);

/*
 * Copies the raw key of the "fscrypt-provisioning" key id, of the given
 * fscrypt key specifier type, into out (cap bytes) and sets len. The key is
 * looked up with lookup_user_key(id, 0, KEY_NEED_SEARCH), with the
 * permissions of the caller, as fscrypt's own get_keyring_key() does.
 * -EKEYREJECTED for a key of another type, specifier or a key longer than
 * cap; -EINVAL for an id below 1 and -EPERM from a kernel thread.
 */
int lunar_rust_helper_key_provisioning(s32 id, u32 type, u8 *out, size_t cap,
				       size_t *len);

/* get_random_bytes_wait(): -ERESTARTSYS when interrupted. */
int lunar_rust_helper_secret_random(void *buf, size_t len);

/* alloc_page(GFP_NOIO | __GFP_ZERO); NULL when out of memory. */
struct page *lunar_rust_helper_page_alloc(void);
/*
 * alloc_pages_bulk_array(GFP_NOIO | __GFP_ZERO): fills the NULL entries of
 * pages[0..nr) with zeroed pages, from the first one on, and returns how many
 * of the entries are set; fewer than nr when out of memory.
 */
unsigned long lunar_rust_helper_page_alloc_bulk(struct page **pages,
						unsigned long nr);
/* __free_page(). */
void lunar_rust_helper_page_free(struct page *page);
/* memcpy_from_page(), memcpy_to_page() and memzero_page(). */
void lunar_rust_helper_page_read(struct page *page, size_t offset, void *dst,
				 size_t len);
void lunar_rust_helper_page_write(struct page *page, size_t offset,
				  const void *src, size_t len);
void lunar_rust_helper_page_zero(struct page *page, size_t offset, size_t len);

#endif /* LUNAR_RUST_LUNAR_CSRC_BLOCK_IO_H */
