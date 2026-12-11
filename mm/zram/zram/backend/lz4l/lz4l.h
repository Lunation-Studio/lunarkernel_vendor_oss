/* SPDX-License-Identifier: GPL-2.0 */
/*
 * lz4l: an LZ77 compressor for single zram pages. The format is described
 * in lz4l.c; it is not LZ4's.
 */
#ifndef LZ4L_H
#define LZ4L_H

#include <linux/types.h>
#include <linux/mm.h>

#define LZ4L_HASH_LOG 13

/* The per-stream match finder table, set up once by lz4l_init(). */
struct lz4l_state {
	u16 table[1 << LZ4L_HASH_LOG];
};

/* What lz4l_encode() may write for a page, scratch bytes included. */
#define LZ4L_ENCODE_BOUND (PAGE_SIZE + PAGE_SIZE / 128 + 16)

void lz4l_init(struct lz4l_state *st);

/*
 * Compresses the page at src into dst (LZ4L_ENCODE_BOUND bytes) and returns
 * the compressed length. A page that does not compress gives PAGE_SIZE or
 * more, and zram stores it as it is: exactly PAGE_SIZE when the encoder gave
 * up early and dst holds no block, more when dst holds a block that is longer
 * than the page.
 */
unsigned int lz4l_encode(struct lz4l_state *st, const u8 *src, u8 *dst);

/*
 * Decompresses slen bytes at src into exactly dlen bytes at dst. Returns 0,
 * or -EINVAL for a block that is not valid or does not decode to dlen bytes;
 * it never reads or writes outside the two buffers.
 */
int lz4l_decode(const u8 *src, size_t slen, u8 *dst, size_t dlen);

#endif /* LZ4L_H */
