// SPDX-License-Identifier: GPL-2.0
/*
 * Modules the kernel carries a replacement for. load_module() asks
 * lunar_module_swap() once it knows the module name; for an allowlisted
 * stock image it gets the replacement, unpacked into vmalloc memory, to
 * load instead. The build tool generates the table (generated_table.h)
 * and the zstd compressed images (generated_blobs.S).
 *
 * Replacements come in groups that are swapped all or nothing, because a
 * replacement may depend on its siblings in ways symbol versions do not
 * catch (QMI message tables, private structures). The first member of a
 * group that loads decides the group: an allowlisted stock image makes it
 * "replaced", anything else makes it "stock". In a replaced group every
 * later member must be an allowlisted stock image of a firmware that all
 * members so far were allowlisted for, or its load is refused; in a stock
 * group every member loads unchanged. The decision holds until reboot.
 */

#define pr_fmt(fmt) "lunar: " fmt

#include <crypto/sha2.h>
#include <linux/atomic.h>
#include <linux/err.h>
#include <linux/kernel.h>
#include <linux/lunar_module_swap.h>
#include <linux/mm.h>
#include <linux/printk.h>
#include <linux/string.h>
#include <linux/vmalloc.h>
#include <linux/zstd.h>
#include <uapi/linux/module.h>

struct lunar_swap_group {
	const char *name;
	/* LUNAR_SWAP_* phase in the low bits, then the module set mask */
	atomic64_t state;
};

struct lunar_swap_stock {
	/*
	 * sha256 of a stock image that may be replaced, without the module
	 * signature: module_sig_check() has cut it off info->len
	 */
	u8 sha256[SHA256_DIGEST_SIZE];
	/* the module sets (bit i: lunar_swap_sets[i]) that ship this image */
	u32 sets;
};

struct lunar_swap {
	const char *name;
	unsigned int group;
	/* zstd frame of the replacement image and its unpacked size */
	const u8 *start;
	const u8 *end;
	unsigned long size;
	const struct lunar_swap_stock *stock;
	unsigned int nr_stock;
};

#define LUNAR_SWAP_UNDECIDED 0
#define LUNAR_SWAP_REPLACED 1
#define LUNAR_SWAP_STOCK 2
#define LUNAR_SWAP_PHASE_MASK 3
#define LUNAR_SWAP_SETS_SHIFT 2
#define LUNAR_SWAP_MAX_SETS 30

/*
 * Defines lunar_swap_sets[], lunar_swap_groups[] and lunar_swaps[]. Group
 * and member counts may be zero (the placeholder of the first build pass).
 */
#include "generated_table.h"

static_assert(ARRAY_SIZE(lunar_swap_sets) <= LUNAR_SWAP_MAX_SETS);

static const struct lunar_swap *lunar_swap_find(const char *name)
{
	const struct lunar_swap *s;

	if (!name)
		return NULL;
	for (s = lunar_swaps; s < lunar_swaps + ARRAY_SIZE(lunar_swaps); s++)
		if (!strcmp(s->name, name))
			return s;
	return NULL;
}

bool lunar_module_swap_has(const char *name)
{
	return !!lunar_swap_find(name);
}

/* The module sets that ship @image as the stock image of @s, 0 if none. */
static u32 lunar_swap_sets_of(const struct lunar_swap *s, const void *image,
			      unsigned long len)
{
	u8 digest[SHA256_DIGEST_SIZE];
	unsigned int i;

	sha256(image, len, digest);
	for (i = 0; i < s->nr_stock; i++)
		if (!memcmp(digest, s->stock[i].sha256, SHA256_DIGEST_SIZE))
			return s->stock[i].sets;
	return 0;
}

static void *lunar_swap_unpack(const struct lunar_swap *s)
{
	size_t ws_size = zstd_dctx_workspace_bound();
	zstd_dctx *dctx;
	void *ws, *out;
	size_t ret;

	/* load_module() rewrites the section headers in place */
	out = vmalloc(s->size);
	if (!out)
		return ERR_PTR(-ENOMEM);
	ws = kvmalloc(ws_size, GFP_KERNEL);
	if (!ws) {
		vfree(out);
		return ERR_PTR(-ENOMEM);
	}
	dctx = zstd_init_dctx(ws, ws_size);
	ret = dctx ? zstd_decompress_dctx(dctx, out, s->size, s->start,
					  s->end - s->start) :
		     0;
	kvfree(ws);
	if (!dctx || zstd_is_error(ret) || ret != s->size) {
		pr_err("cannot unpack the built-in image of module %s\n",
		       s->name);
		vfree(out);
		return ERR_PTR(-EINVAL);
	}
	return out;
}

/*
 * Returns the replacement image (vmalloc'd, the caller owns it) and its
 * length in *swap_len, NULL to load @image unchanged, or an ERR_PTR to
 * fail the load.
 *
 * @flags are the finit_module() flags. A load that asks to ignore the
 * symbol versions or the vermagic is a "mangled" module to
 * module_sig_check(): it does not cut the signature off, so @len would not
 * match the allowlist, and the replacement would keep its signature
 * unchecked. Such a load is treated as an image that is not on the
 * allowlist.
 */
void *lunar_module_swap(const char *name, const void *image, unsigned long len,
			int flags, unsigned long *swap_len)
{
	const struct lunar_swap *s = lunar_swap_find(name);
	struct lunar_swap_group *g;
	s64 old, new, cur;
	u32 sets = 0;
	void *copy;

	if (!s)
		return NULL;
	g = &lunar_swap_groups[s->group];
	old = atomic64_read(&g->state);
	/* A stock group never changes again: skip hashing the image. */
	if ((old & LUNAR_SWAP_PHASE_MASK) == LUNAR_SWAP_STOCK)
		return NULL;
	if (!(flags &
	      (MODULE_INIT_IGNORE_MODVERSIONS | MODULE_INIT_IGNORE_VERMAGIC)) &&
	    len <= UINT_MAX)
		sets = lunar_swap_sets_of(s, image, len);

	old = atomic64_read(&g->state);
	for (;;) {
		u32 allowed = (u64)old >> LUNAR_SWAP_SETS_SHIFT;

		switch (old & LUNAR_SWAP_PHASE_MASK) {
		case LUNAR_SWAP_UNDECIDED:
			new = sets ? LUNAR_SWAP_REPLACED |
					      ((s64)sets
					       << LUNAR_SWAP_SETS_SHIFT) :
				     LUNAR_SWAP_STOCK;
			break;
		case LUNAR_SWAP_REPLACED:
			if (!(allowed & sets)) {
				pr_err("refusing module %s: group %s is replaced and this image is not on its allowlist\n",
				       name, g->name);
				return ERR_PTR(-EPERM);
			}
			new = LUNAR_SWAP_REPLACED |
			      ((s64)(allowed & sets) << LUNAR_SWAP_SETS_SHIFT);
			break;
		default:
			/* stock: every member loads unchanged */
			return NULL;
		}
		if (new == old)
			break;
		cur = atomic64_cmpxchg(&g->state, old, new);
		if (cur == old)
			break;
		old = cur;
	}

	if ((old & LUNAR_SWAP_PHASE_MASK) == LUNAR_SWAP_UNDECIDED) {
		if (sets)
			pr_info("module group %s is replaced (first member: %s, stock image of %s)\n",
				g->name, name, lunar_swap_sets[__ffs(sets)]);
		else
			pr_info("module group %s stays stock (first member %s is not an allowlisted image)\n",
				g->name, name);
	}
	if (!sets)
		return NULL;

	copy = lunar_swap_unpack(s);
	if (IS_ERR(copy))
		return copy;
	*swap_len = s->size;
	pr_info("module %s is replaced by the built-in image (%lu bytes)\n",
		name, s->size);
	return copy;
}
