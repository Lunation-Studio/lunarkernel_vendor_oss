// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <crypto/skcipher.h>
#include <linux/bio.h>
#include <linux/blk-crypto.h>
#include <linux/blkdev.h>
#include <linux/export.h>
#include <linux/fs.h>
#include <linux/highmem.h>
#include <linux/key-type.h>
#include <linux/key.h>
#include <linux/mutex.h>
#include <linux/printk.h>
#include <linux/random.h>
#include <linux/scatterlist.h>
#include <linux/sched.h>
#include <linux/slab.h>
#include <linux/wait_bit.h>
#include <linux/workqueue.h>
#include <uapi/linux/fscrypt.h>

#include "block_io.h"

/*
 * The pool and the queues are set up by the first block device that opens
 * and kept for good: lunar is built in, so nothing unloads them.
 */
static DEFINE_MUTEX(bio_lock);
static struct bio_set bio_pool;
static unsigned int bio_front_pad;
static bool bio_ready;
static struct workqueue_struct *bio_read_wq;
static struct workqueue_struct *bio_write_wq;

int lunar_rust_helper_bio_setup(unsigned int front_pad)
{
	int ret = 0;

	mutex_lock(&bio_lock);
	if (bio_ready) {
		if (front_pad != bio_front_pad)
			ret = -EINVAL;
		goto out;
	}

	/* faults and reclaim wait on both, so each keeps a rescuer thread */
	bio_read_wq = alloc_workqueue(
		"lunar_bio_read", WQ_MEM_RECLAIM | WQ_HIGHPRI | WQ_UNBOUND, 0);
	bio_write_wq = alloc_workqueue("lunar_bio_write", WQ_MEM_RECLAIM, 0);
	if (!bio_read_wq || !bio_write_wq) {
		ret = -ENOMEM;
		goto fail;
	}
	/*
	 * The rescuer keeps an allocation inside a stacked driver's submission
	 * (current->bio_list) from waiting for bios that sit on that list.
	 */
	ret = bioset_init(&bio_pool, BIO_POOL_SIZE, front_pad,
			  BIOSET_NEED_BVECS | BIOSET_NEED_RESCUER);
	if (ret)
		goto fail;
	bio_front_pad = front_pad;
	/* publishes the pool and the queues to the lockless readers below */
	smp_store_release(&bio_ready, true);
	goto out;

fail:
	if (bio_read_wq)
		destroy_workqueue(bio_read_wq);
	if (bio_write_wq)
		destroy_workqueue(bio_write_wq);
	bio_read_wq = NULL;
	bio_write_wq = NULL;
out:
	mutex_unlock(&bio_lock);
	return ret;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_setup);

struct bio *lunar_rust_helper_bio_alloc(struct block_device *bdev,
					unsigned short nr_vecs, bool write)
{
	/* pairs with the release in lunar_rust_helper_bio_setup() */
	if (WARN_ON_ONCE(!smp_load_acquire(&bio_ready)))
		return NULL;
	return bio_alloc_bioset(bdev, nr_vecs,
				write ? REQ_OP_WRITE : REQ_OP_READ, GFP_NOIO,
				&bio_pool);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_alloc);

void lunar_rust_helper_bio_defer(struct work_struct *work, work_func_t func,
				 bool write)
{
	INIT_WORK(work, func);
	queue_work(write ? bio_write_wq : bio_read_wq, work);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_defer);

void lunar_rust_helper_bio_flush(void)
{
	/* pairs with the release in lunar_rust_helper_bio_setup() */
	if (!smp_load_acquire(&bio_ready))
		return;
	flush_workqueue(bio_read_wq);
	flush_workqueue(bio_write_wq);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_flush);

struct nested_wait {
	struct work_struct work;
	struct bio *bio;
	int ret;
};

static void nested_wait_work(struct work_struct *work)
{
	struct nested_wait *wait = container_of(work, struct nested_wait, work);

	wait->ret = submit_bio_wait(wait->bio);
}

int lunar_rust_helper_bio_submit_wait(struct bio *bio)
{
	struct nested_wait wait = { .bio = bio };

	if (!current->bio_list)
		return submit_bio_wait(bio);

	/*
	 * submit_bio() only queues the bio on current->bio_list while another
	 * submission runs, so waiting for it here would never return.
	 */
	INIT_WORK_ONSTACK(&wait.work, nested_wait_work);
	queue_work(bio_read_wq, &wait.work);
	flush_work(&wait.work);
	destroy_work_on_stack(&wait.work);
	return wait.ret;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_submit_wait);

void lunar_rust_helper_bio_io_put(atomic_t *inflight)
{
	/*
	 * A drain may return and free the count as soon as it reaches zero:
	 * wake_up_var() only hashes the address and does not read it.
	 */
	if (atomic_dec_and_test(inflight))
		wake_up_var(inflight);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_io_put);

void lunar_rust_helper_bio_drain(atomic_t *inflight, struct block_device *bdev)
{
	/*
	 * Bios are counted from their submission to their completion, so a
	 * long wait means a stalled device: warn every 30 s instead of hanging
	 * silently. Inside a submission, bios of this task wait on
	 * current->bio_list until it returns, so a drain there never ends.
	 */
	WARN_ON_ONCE(current->bio_list);
	while (!wait_var_event_timeout(inflight, !atomic_read_acquire(inflight),
				       30 * HZ))
		pr_warn("%pg: waiting for %d bios\n", bdev,
			atomic_read(inflight));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_drain);

struct file *lunar_rust_helper_bdev_open(const char *path, bool exclusive)
{
	int flags = O_RDWR | O_LARGEFILE;

	/*
	 * The path is resolved and checked with the credentials, root and
	 * mount namespace of the current task: a kernel thread would open it
	 * with the kernel's.
	 */
	if (current->flags & PF_KTHREAD) {
		pr_warn_once(
			"lunar: block device opened from a kernel thread\n");
		return ERR_PTR(-EPERM);
	}
	if (exclusive)
		flags |= O_EXCL;
	return filp_open_block(path, flags, 0);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bdev_open);

void lunar_rust_helper_bdev_close(struct file *file)
{
	/*
	 * Gives up the exclusive claim and write access now; a plain fput()
	 * of the last reference would leave them to task_work or to the
	 * delayed fput worker.
	 */
	bdev_fput(file);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bdev_close);

u64 lunar_rust_helper_bdev_nr_bytes(struct block_device *bdev)
{
	return bdev_nr_bytes(bdev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bdev_nr_bytes);

#ifdef CONFIG_BLK_INLINE_ENCRYPTION
void *lunar_rust_helper_crypto_key_start(struct block_device *bdev,
					 const u8 *raw, size_t raw_size,
					 unsigned int key_type,
					 unsigned int mode,
					 unsigned int dun_bytes,
					 unsigned int unit)
{
	struct blk_crypto_key *key;
	int ret;

	key = kzalloc(sizeof(*key), GFP_KERNEL);
	if (!key)
		return ERR_PTR(-ENOMEM);
	ret = blk_crypto_init_key(key, raw, raw_size, key_type, mode, dun_bytes,
				  unit);
	if (!ret)
		ret = blk_crypto_start_using_key(bdev, key);
	if (ret) {
		kfree_sensitive(key);
		return ERR_PTR(ret);
	}
	return key;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_crypto_key_start);

void lunar_rust_helper_crypto_key_stop(struct block_device *bdev, void *key)
{
	blk_crypto_evict_key(bdev, key);
	kfree_sensitive(key);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_crypto_key_stop);

void lunar_rust_helper_bio_crypt(struct bio *bio, const void *key, u64 dun)
{
	u64 dun_array[BLK_CRYPTO_DUN_ARRAY_SIZE] = { dun };

	/* a mempool allocation that may sleep: it does not fail */
	bio_crypt_set_ctx(bio, key, dun_array, GFP_NOIO);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bio_crypt);
#endif

void *lunar_rust_helper_skcipher_alloc(const char *name)
{
	return crypto_alloc_skcipher(name, 0, 0);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skcipher_alloc);

void lunar_rust_helper_skcipher_free(void *tfm)
{
	crypto_free_skcipher(tfm);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skcipher_free);

int lunar_rust_helper_skcipher_setkey(void *tfm, const u8 *key,
				      unsigned int len)
{
	return crypto_skcipher_setkey(tfm, key, len);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skcipher_setkey);

unsigned int lunar_rust_helper_skcipher_ivsize(void *tfm)
{
	return crypto_skcipher_ivsize(tfm);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skcipher_ivsize);

void *lunar_rust_helper_skcipher_request_alloc(void *tfm)
{
	return skcipher_request_alloc(tfm, GFP_NOIO);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skcipher_request_alloc);

void lunar_rust_helper_skcipher_request_free(void *req)
{
	skcipher_request_free(req);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skcipher_request_free);

/*
 * Calls crypto_req_done() instead of passing its address, which would emit
 * a global CFI type symbol without the helper prefix.
 */
static void skcipher_done(void *wait, int err)
{
	crypto_req_done(wait, err);
}

int lunar_rust_helper_skcipher_crypt_page(void *req, struct page *src,
					  struct page *dst, unsigned int len,
					  u8 *iv, bool encrypt)
{
	struct scatterlist sg_src, sg_dst;
	DECLARE_CRYPTO_WAIT(wait);

	if (WARN_ON_ONCE(len > PAGE_SIZE))
		return -EINVAL;
	sg_init_table(&sg_src, 1);
	sg_init_table(&sg_dst, 1);
	sg_set_page(&sg_src, src, len, 0);
	sg_set_page(&sg_dst, dst, len, 0);
	skcipher_request_set_callback(
		req, CRYPTO_TFM_REQ_MAY_BACKLOG | CRYPTO_TFM_REQ_MAY_SLEEP,
		skcipher_done, &wait);
	skcipher_request_set_crypt(req, &sg_src, &sg_dst, len, iv);
	if (encrypt)
		return crypto_wait_req(crypto_skcipher_encrypt(req), &wait);
	return crypto_wait_req(crypto_skcipher_decrypt(req), &wait);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skcipher_crypt_page);

int lunar_rust_helper_key_provisioning(s32 id, u32 type, u8 *out, size_t cap,
				       size_t *len)
{
	const struct fscrypt_provisioning_key_payload *payload;
	struct key *key;
	key_ref_t ref;
	size_t size;
	int ret = -EKEYREJECTED;

	/* the special ids (< 0) would create or install keyrings */
	if (id <= 0)
		return -EINVAL;
	/* the lookup uses the credentials of the current task */
	if (current->flags & PF_KTHREAD) {
		pr_warn_once("lunar: key looked up from a kernel thread\n");
		return -EPERM;
	}
	ref = lookup_user_key(id, 0, KEY_NEED_SEARCH);
	if (IS_ERR(ref))
		return PTR_ERR(ref);
	key = key_ref_to_ptr(ref);

	/*
	 * The type is static in fs/crypto (built in: the Kconfig option
	 * depends on FS_ENCRYPTION), so it is matched by its name, which
	 * register_key_type() keeps unique. key->sem keeps the garbage
	 * collector from turning a key of an unregistered type dead under us;
	 * the provisioning type has no update method, so its payload stays.
	 */
	down_read(&key->sem);
	if (strcmp(key->type->name, "fscrypt-provisioning"))
		goto out;
	payload = key->payload.data[0];
	/* Don't allow fscrypt v1 keys to be used as v2 keys and vice versa. */
	if (key->datalen < sizeof(*payload) || payload->type != type)
		goto out;
	size = key->datalen - sizeof(*payload);
	if (size > cap)
		goto out;
	memcpy(out, payload->raw, size);
	*len = size;
	ret = 0;
out:
	up_read(&key->sem);
	key_ref_put(ref);
	return ret;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_key_provisioning);

int lunar_rust_helper_secret_random(void *buf, size_t len)
{
	/* waits until the random pool is seeded; fails only on a signal */
	return get_random_bytes_wait(buf, len);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_secret_random);

struct page *lunar_rust_helper_page_alloc(void)
{
	return alloc_page(GFP_NOIO | __GFP_ZERO);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_page_alloc);

unsigned long lunar_rust_helper_page_alloc_bulk(struct page **pages,
						unsigned long nr)
{
	return alloc_pages_bulk_array(GFP_NOIO | __GFP_ZERO, nr, pages);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_page_alloc_bulk);

void lunar_rust_helper_page_free(struct page *page)
{
	__free_page(page);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_page_free);

static bool page_range_bad(size_t offset, size_t len)
{
	return WARN_ON_ONCE(offset > PAGE_SIZE || len > PAGE_SIZE - offset);
}

void lunar_rust_helper_page_read(struct page *page, size_t offset, void *dst,
				 size_t len)
{
	if (!page_range_bad(offset, len))
		memcpy_from_page(dst, page, offset, len);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_page_read);

void lunar_rust_helper_page_write(struct page *page, size_t offset,
				  const void *src, size_t len)
{
	if (!page_range_bad(offset, len))
		memcpy_to_page(page, offset, src, len);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_page_write);

void lunar_rust_helper_page_zero(struct page *page, size_t offset, size_t len)
{
	if (!page_range_bad(offset, len))
		memzero_page(page, offset, len);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_page_zero);
