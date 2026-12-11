// SPDX-License-Identifier: GPL-2.0
/*
 * lz4l: the zram compressor of lz4l/lz4l.c, for whole pages. Its blocks are
 * not LZ4 blocks, so the NEON lz4 decoder does not apply to them.
 */

#include <linux/kernel.h>
#include <linux/slab.h>

#include "backend_lz4l.h"
#include "lz4l/lz4l.h"

static void lz4l_release_params(struct zcomp_params *params)
{
}

static int lz4l_setup_params(struct zcomp_params *params)
{
	return 0;
}

static void lz4l_destroy(struct zcomp_ctx *ctx)
{
	kvfree(ctx->context);
}

static int lz4l_create(struct zcomp_params *params, struct zcomp_ctx *ctx)
{
	ctx->context = kvmalloc(sizeof(struct lz4l_state), GFP_KERNEL);
	if (!ctx->context)
		return -ENOMEM;

	lz4l_init(ctx->context);
	return 0;
}

static int lz4l_compress(struct zcomp_params *params, struct zcomp_ctx *ctx,
			 struct zcomp_req *req)
{
	if (req->src_len != PAGE_SIZE || req->dst_len < LZ4L_ENCODE_BOUND)
		return -EINVAL;

	/* PAGE_SIZE or more: zram stores the page as it is */
	req->dst_len = lz4l_encode(ctx->context, req->src, req->dst);
	return 0;
}

static int lz4l_decompress(struct zcomp_params *params, struct zcomp_ctx *ctx,
			   struct zcomp_req *req)
{
	return lz4l_decode(req->src, req->src_len, req->dst, req->dst_len);
}

const struct zcomp_ops backend_lz4l = {
	.compress	= lz4l_compress,
	.decompress	= lz4l_decompress,
	.create_ctx	= lz4l_create,
	.destroy_ctx	= lz4l_destroy,
	.setup_params	= lz4l_setup_params,
	.release_params	= lz4l_release_params,
	.name		= "lz4l",
};
