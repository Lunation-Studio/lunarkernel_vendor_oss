/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Internals of zstdl, the page compressor of zram: shared by the encoder and
 * the decoder. The format is described in zstdl.h.
 */
#ifndef ZSTDL_INTERNAL_H
#define ZSTDL_INTERNAL_H

#include <linux/build_bug.h>
#include <linux/compiler.h>
#include <linux/string.h>
#include <linux/types.h>
#include <linux/unaligned.h>

#include "zstdl.h"

/* the bits of the first byte of an object */
#define ZSTDL_LIT_RAW 0
#define ZSTDL_LIT_RLE 1
#define ZSTDL_LIT_HUF1 2 /* Huffman, one stream */
#define ZSTDL_LIT_HUF4 3 /* Huffman, four streams */
#define ZSTDL_SEQ_NONE (0 << 2)
#define ZSTDL_SEQ_FSE (1 << 2)
#define ZSTDL_SEQ_GOLOMB (2 << 2)
#define ZSTDL_SEQ_MASK (3 << 2)
#define ZSTDL_HDR_RESERVED 0xf0

/* Huffman codes of the literals */
#define ZSTDL_HUF_MAX_BITS 9
#define ZSTDL_HUF_WEIGHTS (ZSTDL_HUF_MAX_BITS + 1) /* 0: unused */

/* the tANS tables: sequences and the Huffman weights */
#define ZSTDL_FSE_MIN_LOG 5
#define ZSTDL_FSE_MAX_LOG 9
#define ZSTDL_SEQ_TABLE_MAX_LOG 8
#define ZSTDL_LL_CODES 35 /* litLength <= 32768 */
#define ZSTDL_ML_CODES 52 /* matchLength <= 32768 */
#define ZSTDL_OF_CODES 16 /* offBase <= 32770 */
#define ZSTDL_MAX_CODES ZSTDL_ML_CODES

/* Golomb codes match at least 4 bytes, tANS codes at least 3. */
#define ZSTDL_MIN_MATCH 4
#define ZSTDL_MIN_MATCH_TANS 3
#define ZSTDL_REP_NUM 3

/* a sequence: litLength literals, then matchLength bytes at offBase */
struct zstdl_seq {
	u16 lit_len;
	u16 match_len;
	/* 1..3: repeat offsets, otherwise offset + ZSTDL_REP_NUM */
	u16 off_base;
};

static __always_inline unsigned int zstdl_highbit(u32 v)
{
	return 31 - __builtin_clz(v);
}

/*
 * The codes of litLength and matchLength, with their extra bits, as in zstd:
 * the code of a value v is the largest c with base[c] <= v.
 */
extern const u8 zstdl_ll_bits[ZSTDL_LL_CODES];
extern const u32 zstdl_ll_base[ZSTDL_LL_CODES];
extern const u8 zstdl_ml_bits[ZSTDL_ML_CODES];
extern const u32 zstdl_ml_base[ZSTDL_ML_CODES];

#ifdef ZSTDL_STATS
/* encoder statistics for the userspace tests; the kernel never defines it */
extern size_t zstdl_stat_seq, zstdl_stat_lit, zstdl_stat_n;
extern double zstdl_st[16];
#endif

static __always_inline unsigned int zstdl_ll_code(u32 ll)
{
	// clang-format off: a code table, 16 entries a row
	static const u8 small[64] = {
		0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
		16, 16, 17, 17, 18, 18, 19, 19, 20, 20, 20, 20, 21, 21, 21, 21,
		22, 22, 22, 22, 22, 22, 22, 22, 23, 23, 23, 23, 23, 23, 23, 23,
		24, 24, 24, 24, 24, 24, 24, 24, 24, 24, 24, 24, 24, 24, 24, 24,
	};
	// clang-format on

	return ll < 64 ? small[ll] : zstdl_highbit(ll) + 19;
}

/* matchLength - 3, as zstd counts it */
static __always_inline unsigned int zstdl_ml_code(u32 ml)
{
	// clang-format off: a code table, 16 entries a row
	static const u8 small[128] = {
		0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
		16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
		32, 32, 33, 33, 34, 34, 35, 35, 36, 36, 36, 36, 37, 37, 37, 37,
		38, 38, 38, 38, 38, 38, 38, 38, 39, 39, 39, 39, 39, 39, 39, 39,
		40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40,
		41, 41, 41, 41, 41, 41, 41, 41, 41, 41, 41, 41, 41, 41, 41, 41,
		42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42,
		42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42,
	};
	// clang-format on

	ml -= 3;
	return ml < 128 ? small[ml] : zstdl_highbit(ml) + 36;
}

/*
 * Forward bit writer, least significant bit first: the stream reads
 * backward (struct zstdl_br) or forward (the table headers, read with
 * struct zstdl_fr). It writes 8 bytes at a time, so it stops 8 bytes
 * before the end of the buffer; zstdl_bw_close() reports an overflow.
 */
struct zstdl_bw {
	u64 acc;
	unsigned int n;
	u8 *p;
	u8 *start;
	u8 *end;
	bool overflow;
};

static inline void zstdl_bw_init(struct zstdl_bw *w, u8 *start, u8 *end)
{
	w->acc = 0;
	w->n = 0;
	w->p = start;
	w->start = start;
	w->end = end;
	w->overflow = end - start < 8;
}

/* nb <= 56 - w->n: the caller flushes often enough */
static __always_inline void zstdl_bw_add(struct zstdl_bw *w, u64 v,
					 unsigned int nb)
{
	w->acc |= v << w->n;
	w->n += nb;
}

static __always_inline void zstdl_bw_flush(struct zstdl_bw *w)
{
	unsigned int bytes = w->n >> 3;

	if (unlikely(w->end - w->p < 8)) {
		w->overflow = true;
	} else {
		put_unaligned_le64(w->acc, w->p);
		w->p += bytes;
	}
	w->acc = bytes == 8 ? 0 : w->acc >> (bytes * 8);
	w->n &= 7;
}

static __always_inline bool zstdl_bw_flush_seq(struct zstdl_bw *w, u8 *limit)
{
	unsigned int bytes = w->n >> 3;

	if (unlikely(w->p > limit))
		return false;
	put_unaligned_le64(w->acc, w->p);
	w->p += bytes;
	w->acc >>= bytes * 8;
	w->n &= 7;
	return true;
}

/*
 * The end of a backward stream: a 1 bit after the last one written, so the
 * reader finds where the bits start. Returns the size, 0 on overflow.
 */
static inline size_t zstdl_bw_close_backward(struct zstdl_bw *w)
{
	zstdl_bw_add(w, 1, 1);
	zstdl_bw_flush(w);
	if (w->overflow)
		return 0;
	return w->p - w->start + (w->n > 0);
}

/* the end of a forward stream, padded to a byte; 0 on overflow */
static inline size_t zstdl_bw_close_forward(struct zstdl_bw *w)
{
	zstdl_bw_flush(w);
	if (w->overflow)
		return 0;
	return w->p - w->start + (w->n > 0);
}

/*
 * Backward bit reader: it starts at the last byte and reads the bits in the
 * reverse order of their writing, each field as it was written. Reads stay
 * within [start, start + size): when fewer than 8 bytes are left, it loads
 * the first 8 bytes and counts the bits past them as already read.
 */
struct zstdl_br {
	u64 c;
	unsigned int used; /* bits read from the top of c */
	const u8 *p;
	const u8 *start;
};

/*
 * Returns false when the stream is empty or lacks its end bit. A stream of
 * fewer than 8 bytes is read from a copy in tail, zero-padded to 8 bytes,
 * so that every load stays inside a buffer.
 */
static inline bool zstdl_br_init(struct zstdl_br *r, const u8 *start,
				 size_t size, u8 *tail)
{
	u8 last;

	if (!size)
		return false;
	last = start[size - 1];
	if (!last)
		return false;
	r->used = 8 - zstdl_highbit(last);
	if (size < 8) {
		memset(tail, 0, 8);
		memcpy(tail, start, size);
		r->used += (8 - size) * 8;
		start = tail;
		size = 8;
	}
	r->start = start;
	r->p = start + size - 8;
	r->c = get_unaligned_le64(r->p);
	return true;
}

/* nb bits, 1 <= nb <= 64 - r->used when the stream has enough bits */
static __always_inline u32 zstdl_br_peek(const struct zstdl_br *r,
					 unsigned int nb)
{
	return ((r->c << (r->used & 63)) >> 1) >> ((63 - nb) & 63);
}

/* Like zstdl_br_peek(), also allowing a zero-width field. */
static __always_inline u32 zstdl_br_read(struct zstdl_br *r, unsigned int nb)
{
	u32 v = zstdl_br_peek(r, nb);

	r->used += nb;
	return v;
}

/* Like zstdl_br_read(), for nonzero widths. */
static __always_inline u32 zstdl_br_read_fast(struct zstdl_br *r,
					      unsigned int nb)
{
	u32 v = (r->c << (r->used & 63)) >> ((64 - nb) & 63);

	r->used += nb;
	return v;
}

/*
 * Refills c so that at least 57 bits are unread, as long as the stream has
 * them. Reading past the start of the stream gives junk, but no read leaves
 * the stream: the callers check zstdl_br_done() at the end.
 */
static __always_inline void zstdl_br_reload(struct zstdl_br *r)
{
	unsigned int bytes = r->used >> 3;

	/* Callers consume at most 64 bits per refill away from the start. */
	if (likely(r->p >= r->start + 8)) {
		r->p -= bytes;
		r->used &= 7;
	} else {
		size_t left = r->p - r->start;

		/* A short stream has only the partial word built by init. */
		if (!left)
			return;
		if (bytes > left)
			bytes = left;
		r->p -= bytes;
		r->used -= bytes * 8;
	}
	r->c = get_unaligned_le64(r->p);
}

/* every bit was read, and no more */
static inline bool zstdl_br_done(struct zstdl_br *r)
{
	zstdl_br_reload(r);
	return r->p == r->start && r->used == 64;
}

/*
 * Forward bit reader for the table headers: reads within [p, end), and
 * reading past the end sets overrun (and reads zeros).
 */
struct zstdl_fr {
	u64 c;
	unsigned int n; /* valid bits in c */
	const u8 *p;
	const u8 *end;
	bool overrun;
};

static inline void zstdl_fr_init(struct zstdl_fr *r, const u8 *p, const u8 *end)
{
	r->c = 0;
	r->n = 0;
	r->p = p;
	r->end = end;
	r->overrun = false;
}

/* nb <= 32. Prefetching does not consume padding or mark an overrun. */
static __always_inline void zstdl_fr_fill(struct zstdl_fr *r, unsigned int nb)
{
	if (r->n >= nb)
		return;
	if (r->n <= 8 && r->end - r->p >= 8) {
		r->c |= (get_unaligned_le64(r->p) & ((1ULL << 56) - 1)) << r->n;
		r->p += 7;
		r->n += 56;
		return;
	}
	if (likely(r->end - r->p >= 4)) {
		r->c |= (u64)get_unaligned_le32(r->p) << r->n;
		r->p += 4;
		r->n += 32;
		return;
	}
	while (r->n < nb && r->p < r->end) {
		r->c |= (u64)*r->p++ << r->n;
		r->n += 8;
	}
}

static __always_inline void zstdl_fr_skip(struct zstdl_fr *r, unsigned int nb)
{
	if (unlikely(r->n < nb)) {
		r->overrun = true;
		r->n = 0;
	} else {
		r->n -= nb;
	}
	r->c >>= nb;
}

/* nb <= 32 */
static inline u32 zstdl_fr_read(struct zstdl_fr *r, unsigned int nb)
{
	u32 v;

	zstdl_fr_fill(r, nb);
	v = r->c & ((1ULL << nb) - 1);
	zstdl_fr_skip(r, nb);
	return v;
}

/* the position after the last byte that was used */
static inline const u8 *zstdl_fr_pos(const struct zstdl_fr *r)
{
	return r->p - (r->n >> 3);
}

/* tANS (finite state entropy, after zstd's FSE) */
struct zstdl_fse_ctable {
	unsigned int log;
	u16 state[1 << ZSTDL_FSE_MAX_LOG];
	/* delta_nb_bits above the signed 12-bit state delta */
	u32 sym[ZSTDL_MAX_CODES];
};

#define ZSTDL_FSE_DSTATE_SHIFT 8
#define ZSTDL_FSE_DBITS_SHIFT 24

unsigned int zstdl_fse_log(unsigned int total, unsigned int used,
			   unsigned int max_log);
int zstdl_fse_normalize(s16 *norm, unsigned int log, const u32 *count,
			unsigned int total, unsigned int max_sym);
size_t zstdl_fse_cost(const s16 *norm, unsigned int log, const u32 *count,
		      unsigned int max_sym);
void zstdl_fse_write_norm(struct zstdl_bw *w, const s16 *norm, unsigned int log,
			  unsigned int max_sym);
int zstdl_fse_read_norm(struct zstdl_fr *r, s16 *norm, unsigned int log,
			unsigned int *max_sym, unsigned int alphabet);
void zstdl_fse_build_ctable(struct zstdl_fse_ctable *ct, const s16 *norm,
			    unsigned int log, unsigned int max_sym);
void zstdl_fse_lay(u8 *lin, const s16 *norm, unsigned int max_sym);
u32 zstdl_fse_inv_step(unsigned int log);
void zstdl_fse_build_dtable(u32 *dt, const s16 *norm, unsigned int log,
			    unsigned int max_sym);

struct zstdl_fse_cstate {
	u32 value;
	const struct zstdl_fse_ctable *t;
};

static __always_inline void zstdl_fse_cinit(struct zstdl_fse_cstate *s,
					    const struct zstdl_fse_ctable *t,
					    unsigned int symbol)
{
	u32 tt = t->sym[symbol];
	u32 delta_bits = tt >> 12;
	s32 delta_state = (s32)(tt << 20) >> 20;
	u32 nb = (delta_bits + (1 << 15)) >> 16;
	u32 v = (nb << 16) - delta_bits;

	s->t = t;
	s->value = t->state[(v >> nb) + delta_state];
}

static __always_inline void zstdl_fse_encode(struct zstdl_bw *w,
					     struct zstdl_fse_cstate *s,
					     unsigned int symbol)
{
	u32 tt = s->t->sym[symbol];
	s32 delta_state = (s32)(tt << 20) >> 20;
	u32 nb = (tt + (s->value << 12)) >> 28;
	u32 prefix = s->value >> nb;

	zstdl_bw_add(w, s->value ^ (prefix << nb), nb);
	s->value = s->t->state[prefix + delta_state];
}

static __always_inline void zstdl_fse_cflush(struct zstdl_bw *w,
					     const struct zstdl_fse_cstate *s)
{
	zstdl_bw_add(w, s->value ^ (1u << s->t->log), s->t->log);
}

/* Huffman: canonical codes, most significant bit first (zstdl_huf.c) */
struct zstdl_huf_ctable {
#if ZSTDL_HUF_MAX_BITS <= 12
	u16 entry[256];
#else
	u32 entry[256];
#endif
};

struct zstdl_huf_dtable {
	unsigned int log;
	u16 e[1 << ZSTDL_HUF_MAX_BITS];
};

/* the workspace of the encoder's Huffman code */
struct zstdl_huf_wksp {
	u32 sorted[256];
	u32 a[257];
	u8 list[256];
	u8 weight[256];
	u32 weight_count[ZSTDL_HUF_WEIGHTS];
	struct zstdl_fse_ctable fse;
};

/* the literals in four streams from this many on */
#define ZSTDL_HUF4_MIN 16

size_t zstdl_huf_build(struct zstdl_huf_ctable *ct, struct zstdl_huf_wksp *wk,
		       const u32 *count, unsigned int max_sym);
size_t zstdl_huf_write_table(u8 *dst, u8 *end, struct zstdl_huf_wksp *wk,
			     unsigned int max_sym);
size_t zstdl_huf_encode(u8 *dst, u8 *end, const u8 *src, size_t n,
			const struct zstdl_huf_ctable *ct, bool four);
int zstdl_huf_read_table(struct zstdl_huf_dtable *dt, const u8 *src,
			 size_t size, size_t *pos);
int zstdl_huf_decode(u8 *dst, size_t n, const u8 *src, size_t size, size_t *pos,
		     const struct zstdl_huf_dtable *dt, bool four);

#define ZSTDL_HASH_LOG_MAX 14
#define ZSTDL_CLIT_SLACK 16

struct zstdl_cctx {
	u16 max_src;
	bool has_opt;
	u16 *hash;
	u64 *seq;
	u8 *lit;
	u32 lit_count[256];
	u32 count[3][ZSTDL_MAX_CODES];
	s16 norm[3][ZSTDL_MAX_CODES];
	unsigned int log[3];
	unsigned int max_sym[3];
	struct zstdl_fse_ctable fse[3];
	struct zstdl_huf_ctable huf;
	struct zstdl_huf_wksp hwk;
};

size_t zstdl_find_matches(struct zstdl_cctx *c, const u8 *src, size_t len,
			  int level, size_t *nlit);
u8 *zstdl_put_varint(u8 *p, u32 v);
void zstdl_seq_codes(struct zstdl_cctx *c, size_t nseq);
size_t zstdl_seq_golomb(const struct zstdl_cctx *c, size_t nseq,
		       u8 *codes, u8 *dst, u8 *end);
size_t zstdl_seq_write_tables(struct zstdl_cctx *c, u8 *dst, u8 *end);
size_t zstdl_seq_fse_wide(const struct zstdl_cctx *c, size_t nseq,
			u8 *dst, u8 *end);
void zstdl_count_literals(u32 *count, const u8 *lit, size_t nlit);
size_t zstdl_opt_size(size_t max_src);
size_t zstdl_compress_opt(struct zstdl_cctx *c, unsigned int flags, void *dst,
			  size_t room, const u8 *src, size_t len);

#endif /* ZSTDL_INTERNAL_H */
