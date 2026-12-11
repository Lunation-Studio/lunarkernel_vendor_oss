/* SPDX-License-Identifier: GPL-2.0 */
/*
 * zstdl: an LZ77 + entropy compressor for single memory pages, for zram.
 * It follows zstd (sequences with three repeat offsets, Huffman literals,
 * tANS sequence codes) with a format of its own that only zstdl reads:
 * one block per page and nothing that zram already knows (the sizes) or
 * does not need (frames, checksums, dictionaries, windows).
 *
 * An object, the compressed page:
 *   header byte: bits 0-1 literals (0 raw, 1 one repeated byte, 2 Huffman
 *     in one stream, 3 Huffman in four streams), bits 2-3 sequences
 *     (0 none, 1 tANS, 2 Golomb codes), bits 4-7 zero.
 *   the literal count (varint), then the sequence count (varint) unless
 *     there are no sequences, at most a third of the bytes that are not
 *     literals;
 *   tANS: the three tables (zstdl_fse.c); Golomb: a code byte per sequence
 *     (zstdl_seq.c);
 *   the literals: raw, the bytes; repeated, the byte; Huffman, the table,
 *     then for four streams the sizes of the first three, then the streams;
 *     the last stream ends where its literals do (zstdl_huf.c);
 *   the sequence bitstream, read backward from the end of the object.
 *   The literals after the last sequence fill the page.
 * Varints hold 7 bits per byte, low bits first.
 */
#ifndef ZSTDL_H
#define ZSTDL_H

#include <linux/types.h>

/* the largest input: positions, lengths and offsets fit 16 bits */
#define ZSTDL_MAX_SRC 32768

/* zstdl_compress() flags */
#define ZSTDL_FORCE_GOLOMB 1 /* sequences always in Golomb codes */

struct zstdl_cctx;
struct zstdl_dctx;

/* Level 4 and above reserve additional optimal-parse workspace. */
size_t zstdl_cctx_size(size_t max_src, int level);
struct zstdl_cctx *zstdl_init_cctx(void *mem, size_t size, size_t max_src,
				 int level);
size_t zstdl_dctx_size(size_t max_dst);
struct zstdl_dctx *zstdl_init_dctx(void *mem, size_t size, size_t max_dst);

/*
 * Compresses src_len bytes into at most cap bytes. Returns the size, or 0
 * when the output would reach giveup bytes or more (then zram keeps the page
 * as it is): pass the store-as-is threshold or a larger value, or 0 for none.
 * It also returns 0 when the output does not fit cap, and when cap (or
 * giveup - 1) is under 16 bytes. It may write all of dst[0, cap).
 *
 * Level 1 and below use hash log 12, min match 5, and step shift 6.
 * They insert only the end-of-match position and use tANS only from 384
 * sequences when it saves at least two bits per sequence over Golomb.
 * Level 2 uses hash log 13, min match 4, and step shift 7.
 * Level 3 uses hash log 14, min match 4, step shift 8, and a
 * one-byte lazy probe for short matches. Levels 2 and 3 insert both
 * match positions and prefer tANS when its tables fit, comparing costs
 * with Golomb for fewer than 64 sequences.
 * Level 4 and above use a price-driven parse. A context initialized for
 * a lower level uses level 3 instead.
 */
size_t zstdl_compress(struct zstdl_cctx *c, int level, unsigned int flags,
		      void *dst, size_t cap, const void *src, size_t src_len,
		      size_t giveup);

/* 0, or -EINVAL when src is not an object of exactly dst_len bytes */
int zstdl_decompress(struct zstdl_dctx *d, void *dst, size_t dst_len,
		     const void *src, size_t src_len);

#endif /* ZSTDL_H */
