// SPDX-License-Identifier: GPL-2.0
/*
 * zstdl compresses each zram page into one block that only zstdl can read.
 * The block omits framing and sizes because zram supplies the lengths.
 */

#include <linux/compiler.h>
#include <linux/errno.h>
#include <linux/minmax.h>
#include <linux/mm.h>
#include <linux/moduleparam.h>
#include <linux/slab.h>

#include "backend_zstdl.h"
#include "zsmalloc.h"
#include "zstdl/zstdl.h"

static int zstdl_level = 2;
module_param(zstdl_level, int, 0644);
MODULE_PARM_DESC(zstdl_level,
		 "zstdl compression level: 1 (or lower), 2, 3 (or higher)");

static int zstdl_private;
module_param(zstdl_private, int, 0644);
MODULE_PARM_DESC(zstdl_private, "zstdl private encodings: 1 Golomb sequences");

struct zstdl_be_ctx {
	struct zstdl_cctx *cctx;
	struct zstdl_dctx *dctx;
	void *cmem;
	void *dmem;
	int level;
	unsigned int flags;
};

static void zstdl_be_release_params(struct zcomp_params *params)
{
}

static int zstdl_be_setup_params(struct zcomp_params *params)
{
	/* Level 4 only comes from algorithm_params; zstdl_level stops at 3. */
	if (params->level == ZCOMP_PARAM_NO_LEVEL)
		params->level = min(READ_ONCE(zstdl_level), 3);
	return 0;
}

static void zstdl_be_destroy(struct zcomp_ctx *ctx)
{
	struct zstdl_be_ctx *zctx = ctx->context;

	if (!zctx)
		return;

	kvfree(zctx->cmem);
	kvfree(zctx->dmem);
	kfree(zctx);
	ctx->context = NULL;
}

static int zstdl_be_create(struct zcomp_params *params, struct zcomp_ctx *ctx)
{
	int level = clamp(params->level, 1, 4);
	size_t cctx_size = zstdl_cctx_size(PAGE_SIZE, level);
	size_t dctx_size = zstdl_dctx_size(PAGE_SIZE);
	struct zstdl_be_ctx *zctx;
	int ret = -ENOMEM;

	if (!cctx_size || !dctx_size)
		return -EINVAL;

	zctx = kzalloc(sizeof(*zctx), GFP_KERNEL);
	if (!zctx)
		return -ENOMEM;
	ctx->context = zctx;

	zctx->cmem = kvzalloc(cctx_size, GFP_KERNEL);
	if (!zctx->cmem)
		goto error;

	zctx->dmem = kvzalloc(dctx_size, GFP_KERNEL);
	if (!zctx->dmem)
		goto error;

	zctx->cctx = zstdl_init_cctx(zctx->cmem, cctx_size, PAGE_SIZE, level);
	zctx->dctx = zstdl_init_dctx(zctx->dmem, dctx_size, PAGE_SIZE);
	if (!zctx->cctx || !zctx->dctx) {
		ret = -EINVAL;
		goto error;
	}

	zctx->level = level;
	zctx->flags = READ_ONCE(zstdl_private) & ZSTDL_FORCE_GOLOMB;
	return 0;

error:
	zstdl_be_destroy(ctx);
	return ret;
}

static int zstdl_be_compress(struct zcomp_params *params, struct zcomp_ctx *ctx,
			     struct zcomp_req *req)
{
	struct zstdl_be_ctx *zctx = ctx->context;
	size_t comp_len;

	comp_len = zstdl_compress(zctx->cctx, zctx->level, zctx->flags,
				  req->dst, req->dst_len, req->src,
				  req->src_len, zs_huge_class_size(NULL));
	req->dst_len = comp_len ?: PAGE_SIZE;
	return 0;
}

static int zstdl_be_decompress(struct zcomp_params *params,
			       struct zcomp_ctx *ctx, struct zcomp_req *req)
{
	struct zstdl_be_ctx *zctx = ctx->context;

	return zstdl_decompress(zctx->dctx, req->dst, req->dst_len, req->src,
				req->src_len);
}

const struct zcomp_ops backend_zstdl = {
	.compress = zstdl_be_compress,
	.decompress = zstdl_be_decompress,
	.create_ctx = zstdl_be_create,
	.destroy_ctx = zstdl_be_destroy,
	.setup_params = zstdl_be_setup_params,
	.release_params = zstdl_be_release_params,
	.name = "zstdl",
};
