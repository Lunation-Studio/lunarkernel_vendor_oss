// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Copyright (C) 2014 Sergey Senozhatsky.
 */

#include <linux/kernel.h>
#include <linux/string.h>
#include <linux/err.h>
#include <linux/slab.h>
#include <linux/wait.h>
#include <linux/sched.h>
#include <linux/cpu.h>
#include <linux/crypto.h>
#include <linux/vmalloc.h>
#include <linux/version.h>

#include "zcomp.h"

#include "backend_lzo.h"
#include "backend_lzorle.h"
#include "backend_lz4.h"
#include "backend_zstd.h"
#include "backend_lz4l.h"
#include "backend_zstdl.h"

#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
/* the names comp_algorithm lists */
static const char * const backends[] = {
#if IS_ENABLED(CONFIG_CRYPTO_LZO)
	"lzo",
	"lzo-rle",
#endif
#if IS_ENABLED(CONFIG_CRYPTO_LZ4)
	"lz4",
#endif
#if IS_ENABLED(CONFIG_CRYPTO_LZ4HC)
	"lz4hc",
#endif
#if IS_ENABLED(CONFIG_CRYPTO_842)
	"842",
#endif
#if IS_ENABLED(CONFIG_CRYPTO_ZSTD)
	"zstd",
#endif
#ifdef CONFIG_LUNAR_MM_ZRAM_ZRAM_LZ4L
	"lz4l",
#endif
#ifdef CONFIG_LUNAR_MM_ZRAM_ZRAM_ZSTDL
	"zstdl",
#endif
};
#endif

/*
 * Compressors called in the library directly. On 6.12 every other
 * compressor known to the crypto API still works, through backend_crypto;
 * 6.18 has no synchronous crypto_comp interface, so only these work there.
 */
static const struct zcomp_ops *lib_backends[] = {
#ifdef CONFIG_LUNAR_MM_ZRAM_ZRAM_BACKEND_LZO
	&backend_lzo,
	&backend_lzorle,
#endif
#ifdef CONFIG_LUNAR_MM_ZRAM_ZRAM_BACKEND_LZ4
	&backend_lz4,
#endif
#ifdef CONFIG_LUNAR_MM_ZRAM_ZRAM_BACKEND_ZSTD
	&backend_zstd,
#endif
#ifdef CONFIG_LUNAR_MM_ZRAM_ZRAM_LZ4L
	&backend_lz4l,
#endif
#ifdef CONFIG_LUNAR_MM_ZRAM_ZRAM_ZSTDL
	&backend_zstdl,
#endif
	NULL
};

#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
/* params->drv_data is the crypto API name of the algorithm */
static int crypto_setup_params(struct zcomp_params *params)
{
	return 0;
}

static void crypto_release_params(struct zcomp_params *params)
{
}

static int crypto_create(struct zcomp_params *params, struct zcomp_ctx *ctx)
{
	struct crypto_comp *tfm = crypto_alloc_comp(params->drv_data, 0, 0);

	if (IS_ERR(tfm))
		return PTR_ERR(tfm);
	ctx->context = tfm;
	return 0;
}

static void crypto_destroy(struct zcomp_ctx *ctx)
{
	if (ctx->context)
		crypto_free_comp(ctx->context);
}

static int crypto_compress(struct zcomp_params *params, struct zcomp_ctx *ctx,
			   struct zcomp_req *req)
{
	unsigned int dst_len = req->dst_len;
	int ret;

	ret = crypto_comp_compress(ctx->context, req->src, req->src_len,
				   req->dst, &dst_len);
	req->dst_len = dst_len;
	return ret;
}

static int crypto_decompress(struct zcomp_params *params,
			     struct zcomp_ctx *ctx, struct zcomp_req *req)
{
	unsigned int dst_len = req->dst_len;

	return crypto_comp_decompress(ctx->context, req->src, req->src_len,
				      req->dst, &dst_len);
}

static const struct zcomp_ops backend_crypto = {
	.compress	= crypto_compress,
	.decompress	= crypto_decompress,
	.create_ctx	= crypto_create,
	.destroy_ctx	= crypto_destroy,
	.setup_params	= crypto_setup_params,
	.release_params	= crypto_release_params,
	.name		= "crypto",
};
#endif

static void zcomp_strm_free(struct zcomp *comp, struct zcomp_strm *zstrm)
{
	comp->ops->destroy_ctx(&zstrm->ctx);
	vfree(zstrm->local_copy);
	vfree(zstrm->buffer);
	zstrm->ctx.context = NULL;
	zstrm->buffer = NULL;
}

/*
 * Initialize zcomp_strm structure with ->ctx initialized by backend, and
 * ->buffer. Return a negative value on error.
 */
static int zcomp_strm_init(struct zcomp *comp, struct zcomp_strm *zstrm)
{
	int ret;

	ret = comp->ops->create_ctx(&comp->params, &zstrm->ctx);
	if (ret)
		return ret;

	/*
	 * allocate 2 pages. 1 for compressed data, plus 1 extra for the
	 * case when compressed size is larger than the original one
	 */
	zstrm->buffer = vzalloc(2 * PAGE_SIZE);
	zstrm->local_copy = vzalloc(PAGE_SIZE);
	if (!zstrm->buffer || !zstrm->local_copy) {
		zcomp_strm_free(comp, zstrm);
		return -ENOMEM;
	}
	return 0;
}

static const struct zcomp_ops *lookup_backend_ops(const char *comp)
{
	int i = 0;

	while (lib_backends[i] && strcmp(comp, lib_backends[i]->name))
		i++;
	return lib_backends[i];
}

bool zcomp_available_algorithm(const char *comp)
{
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	return lookup_backend_ops(comp);
#else
	/*
	 * Crypto does not ignore a trailing new line symbol,
	 * so make sure you don't supply a string containing
	 * one.
	 * This also means that we permit zcomp initialisation
	 * with any compressing algorithm known to crypto api.
	 */
	return lookup_backend_ops(comp) || crypto_has_comp(comp, 0, 0) == 1;
#endif
}

/* show available compressors */
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
/* 6.18 takes the library backends only, so they are the list */
ssize_t zcomp_available_show(const char *comp, char *buf)
{
	const char *name;
	ssize_t sz = 0;
	int i;

	for (i = 0; lib_backends[i]; i++) {
		name = lib_backends[i]->name;
		if (!strcmp(comp, name))
			sz += scnprintf(buf + sz, PAGE_SIZE - sz - 2,
					"[%s] ", name);
		else
			sz += scnprintf(buf + sz, PAGE_SIZE - sz - 2,
					"%s ", name);
	}

	sz += scnprintf(buf + sz, PAGE_SIZE - sz, "\n");
	return sz;
}
#else
ssize_t zcomp_available_show(const char *comp, char *buf)
{
	bool known_algorithm = false;
	ssize_t sz = 0;
	int i;

	for (i = 0; i < ARRAY_SIZE(backends); i++) {
		if (!strcmp(comp, backends[i])) {
			known_algorithm = true;
			sz += scnprintf(buf + sz, PAGE_SIZE - sz - 2,
					"[%s] ", backends[i]);
		} else {
			sz += scnprintf(buf + sz, PAGE_SIZE - sz - 2,
					"%s ", backends[i]);
		}
	}

	/*
	 * Out-of-tree module known to crypto api or a missing
	 * entry in `backends'.
	 */
	if (!known_algorithm && crypto_has_comp(comp, 0, 0) == 1)
		sz += scnprintf(buf + sz, PAGE_SIZE - sz - 2,
				"[%s] ", comp);

	sz += scnprintf(buf + sz, PAGE_SIZE - sz, "\n");
	return sz;
}
#endif

struct zcomp_strm *zcomp_stream_get(struct zcomp *comp)
{
	for (;;) {
		struct zcomp_strm *zstrm = raw_cpu_ptr(comp->stream);

		/*
		 * Inspired by zswap
		 *
		 * stream is returned with ->mutex locked which prevents
		 * cpu_dead() from releasing this stream under us, however
		 * there is still a race window between raw_cpu_ptr() and
		 * mutex_lock(), during which we could have been migrated
		 * from a CPU that has already destroyed its stream.  If
		 * so then unlock and re-try on the current CPU.
		 */
		mutex_lock(&zstrm->lock);
		if (likely(zstrm->buffer))
			return zstrm;
		mutex_unlock(&zstrm->lock);
	}
}

void zcomp_stream_put(struct zcomp_strm *zstrm)
{
	mutex_unlock(&zstrm->lock);
}

int zcomp_compress(struct zcomp *comp, struct zcomp_strm *zstrm,
		   const void *src, unsigned int *dst_len)
{
	/*
	 * Our dst memory (zstrm->buffer) is always `2 * PAGE_SIZE' sized
	 * because sometimes we can endup having a bigger compressed data
	 * due to various reasons: for example compression algorithms tend
	 * to add some padding to the compressed buffer. Speaking of padding,
	 * comp algorithm `842' pads the compressed length to multiple of 8
	 * and returns -ENOSP when the dst memory is not big enough, which
	 * is not something that ZRAM wants to see. We can handle the
	 * `compressed_size > PAGE_SIZE' case easily in ZRAM, but when we
	 * receive -ERRNO from the compressing backend we can't help it
	 * anymore. To make `842' happy we need to tell the exact size of
	 * the dst buffer, zram_drv will take care of the fact that
	 * compressed buffer is too big.
	 */
	struct zcomp_req req = {
		.src = src,
		.dst = zstrm->buffer,
		.src_len = PAGE_SIZE,
		.dst_len = 2 * PAGE_SIZE,
	};
	int ret;

	might_sleep();
	ret = comp->ops->compress(&comp->params, &zstrm->ctx, &req);
	if (!ret)
		*dst_len = req.dst_len;
	return ret;
}

int zcomp_decompress(struct zcomp *comp, struct zcomp_strm *zstrm,
		     const void *src, unsigned int src_len, void *dst)
{
	struct zcomp_req req = {
		.src = src,
		.dst = dst,
		.src_len = src_len,
		.dst_len = PAGE_SIZE,
	};

	might_sleep();
	return comp->ops->decompress(&comp->params, &zstrm->ctx, &req);
}

int zcomp_cpu_up_prepare(unsigned int cpu, struct hlist_node *node)
{
	struct zcomp *comp = hlist_entry(node, struct zcomp, node);
	struct zcomp_strm *zstrm = per_cpu_ptr(comp->stream, cpu);
	int ret;

	ret = zcomp_strm_init(comp, zstrm);
	if (ret)
		pr_err("Can't allocate a compression stream\n");
	return ret;
}

int zcomp_cpu_dead(unsigned int cpu, struct hlist_node *node)
{
	struct zcomp *comp = hlist_entry(node, struct zcomp, node);
	struct zcomp_strm *zstrm = per_cpu_ptr(comp->stream, cpu);

	mutex_lock(&zstrm->lock);
	zcomp_strm_free(comp, zstrm);
	mutex_unlock(&zstrm->lock);
	return 0;
}

static int zcomp_init(struct zcomp *comp)
{
	int ret, cpu;

	comp->stream = alloc_percpu(struct zcomp_strm);
	if (!comp->stream)
		return -ENOMEM;

	ret = comp->ops->setup_params(&comp->params);
	if (ret)
		goto cleanup;

	for_each_possible_cpu(cpu)
		mutex_init(&per_cpu_ptr(comp->stream, cpu)->lock);

	ret = cpuhp_state_add_instance(CPUHP_ZCOMP_PREPARE, &comp->node);
	if (ret < 0)
		goto cleanup;
	return 0;

cleanup:
	comp->ops->release_params(&comp->params);
	free_percpu(comp->stream);
	return ret;
}

void zcomp_destroy(struct zcomp *comp)
{
	cpuhp_state_remove_instance(CPUHP_ZCOMP_PREPARE, &comp->node);
	comp->ops->release_params(&comp->params);
	free_percpu(comp->stream);
	kfree(comp);
}

/*
 * search available compressors for requested algorithm.
 * allocate new zcomp and initialize it. return compressing
 * backend pointer or ERR_PTR if things went bad. ERR_PTR(-EINVAL)
 * if requested algorithm is not supported, ERR_PTR(-ENOMEM) in
 * case of allocation error, or any other error potentially
 * returned by zcomp_init(). The level and the dictionary come from
 * params, which must outlive the zcomp.
 */
struct zcomp *zcomp_create(const char *alg, const struct zcomp_params *params)
{
	struct zcomp *comp;
	int error;

	/*
	 * Crypto API will execute /sbin/modprobe if the compression module
	 * is not loaded yet. We must do it here, otherwise we are about to
	 * call /sbin/modprobe under CPU hot-plug lock.
	 */
	if (!zcomp_available_algorithm(alg))
		return ERR_PTR(-EINVAL);

	comp = kzalloc(sizeof(struct zcomp), GFP_KERNEL);
	if (!comp)
		return ERR_PTR(-ENOMEM);

	comp->params.level = params->level;
	comp->params.dict = params->dict;
	comp->params.dict_sz = params->dict_sz;
	comp->ops = lookup_backend_ops(alg);
#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
	if (!comp->ops) {
		comp->ops = &backend_crypto;
		comp->params.drv_data = (void *)alg;
	}
#endif

	error = zcomp_init(comp);
	if (error) {
		kfree(comp);
		return ERR_PTR(error);
	}
	return comp;
}
