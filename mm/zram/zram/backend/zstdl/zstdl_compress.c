// SPDX-License-Identifier: GPL-2.0
/*
 * The zstdl encoder: the match finder of zstd's fast strategy for a single
 * input, then literals and sequences as zstdl.h describes them.
 */

#include <linux/errno.h>

#include "zstdl_internal.h"

/*
 * The largest table log a sequence code gets from its count. More used
 * symbols raise it, to 8 at most (zstdl_fse_log()).
 */
#define ZSTDL_SEQ_MAX_LOG 6

/* sequences: the codes cost a byte, whatever the table */
#define ZSTDL_GOLOMB_MAX_SEQ 64
#define ZSTDL_L1_MIN_FSE_SEQ 384

enum zstdl_seq_rule {
	ZSTDL_SEQ_DEFAULT,
	ZSTDL_SEQ_PREFER_GOLOMB,
};

static size_t zstdl_align(size_t n)
{
	return (n + 7) & ~(size_t)7;
}

/* Levels 1-3 match at least 4 bytes, level 4 at least 3. */
static size_t zstdl_max_seq(size_t max_src, int level)
{
	return max_src / (level >= 4 ? ZSTDL_MIN_MATCH_TANS : ZSTDL_MIN_MATCH) +
	       1;
}

size_t zstdl_cctx_size(size_t max_src, int level)
{
	if (max_src > ZSTDL_MAX_SRC)
		return 0;
	return zstdl_align(sizeof(struct zstdl_cctx)) +
	       zstdl_align(sizeof(u16) << ZSTDL_HASH_LOG_MAX) +
	       sizeof(u64) * zstdl_max_seq(max_src, level) +
	       zstdl_align(max_src + ZSTDL_CLIT_SLACK) +
	       (level >= 4 ? zstdl_opt_size(max_src) : 0);
}

struct zstdl_cctx *zstdl_init_cctx(void *mem, size_t size, size_t max_src,
				 int level)
{
	struct zstdl_cctx *c = mem;
	u8 *p = mem;

	if (!max_src || max_src > ZSTDL_MAX_SRC ||
	    size < zstdl_cctx_size(max_src, level) || ((uintptr_t)mem & 7))
		return NULL;
	memset(c, 0, sizeof(*c));
	c->max_src = max_src;
	c->has_opt = level >= 4;
	p += zstdl_align(sizeof(*c));
	c->hash = (u16 *)p;
	p += zstdl_align(sizeof(u16) << ZSTDL_HASH_LOG_MAX);
	memset(c->hash, 0, sizeof(u16) << ZSTDL_HASH_LOG_MAX);
	c->seq = (u64 *)p;
	p += sizeof(u64) * zstdl_max_seq(max_src, level);
	c->lit = p;
	return c;
}

static __always_inline u32 zstdl_hash(u64 word, unsigned int log,
				      unsigned int mls)
{
	if (mls == 4)
		return ((u32)word * 2654435761u) >> (32 - log);
	return ((word << 24) * 889523592379ULL) >> (64 - log);
}

static __always_inline u64 zstdl_match_word(const u8 *p, unsigned int mls)
{
	return mls == 4 ? get_unaligned_le32(p) : get_unaligned_le64(p);
}

/*
 * The match word at hash candidate m XOR word; a candidate that is not before
 * cur (stale or forward) reads cur instead and is forced to mismatch, so the
 * validity check is a select and not a branch.
 */
static __always_inline u64 zstdl_hash_diff(const u8 *src, u32 cur, u32 m,
					   u64 word)
{
	bool valid = m < cur;
	u64 diff = get_unaligned_le64(src + (valid ? m : cur)) ^ word;

	return diff | !valid;
}

/* Common prefix length with ip <= iend and an input of at least 16 bytes. */
static __always_inline size_t zstdl_count(const u8 *ip, const u8 *match,
					  const u8 *iend)
{
	const u8 *start = ip;

	while (ip <= iend - 8) {
		u64 d = get_unaligned_le64(ip) ^ get_unaligned_le64(match);

		if (d)
			return ip - start + (__builtin_ctzll(d) >> 3);
		ip += 8;
		match += 8;
	}
	while (ip < iend && *ip == *match) {
		ip++;
		match++;
	}
	return ip - start;
}

struct zstdl_store {
	u64 *sp;
	u8 *lp;
	const u8 *iend;
};

static __always_inline void zstdl_store_seq(struct zstdl_store *st,
					    const u8 *anchor, size_t ll,
					    u32 off_base, size_t ml)
{
	if (likely(ll <= 16 && anchor <= st->iend - 16)) {
		u64 lo = get_unaligned_le64(anchor);
		u64 hi = get_unaligned_le64(anchor + 8);

		put_unaligned_le64(lo, st->lp);
		put_unaligned_le64(hi, st->lp + 8);
	} else {
		memcpy(st->lp, anchor, ll);
	}
	st->lp += ll;
	*st->sp++ = ll | (u64)ml << 16 | (u64)off_base << 32;
}

/*
 * zstd's fast strategy (ZSTD_compressBlock_fast), for one input and no
 * window: a hash of min_match bytes, the first repeat offset tried one byte
 * ahead, the step growing while nothing matches, and after a match the
 * second repeat offset. Positions are 16 bits; the table is not cleared
 * between inputs, so an entry may point anywhere before the current
 * position, and the bytes there are compared like any candidate.
 */
static __always_inline size_t zstdl_match_fast(struct zstdl_cctx *c,
					       const u8 *src, size_t len,
					       unsigned int hlog,
					       unsigned int mls,
					       unsigned int shift, bool lazy,
					       bool last_only, size_t *nlit)
{
	const u8 *const iend = src + len;
	struct zstdl_store st = { c->seq, c->lit, iend };
	u16 *const table = c->hash;
	u32 cur = 0, anchor = 0, limit;
	u32 rep1 = 0, off2 = 4;

	if (len < 16)
		goto last;
	limit = len - 8;
	while (cur < limit) {
		const u8 *ip = src + cur;
		u64 word = get_unaligned_le64(ip);
		u32 h = zstdl_hash(word, hlog, mls);
		u32 m = table[h];
		u32 pos = cur, off_base;
		u64 diff;
		size_t ml;

		table[h] = cur;
		/* Bias the first repeat by one to compare at ip + 1. */
		diff = get_unaligned_le64(ip - rep1) ^ (word >> 8);
		if (!(u32)diff) {
			diff &= (1ULL << 56) - 1;
			if (diff)
				ml = __builtin_ctzll(diff) >> 3;
			else
				ml = 7 +
				     zstdl_count(ip + 8, ip + 7 - rep1, iend);
			pos++;
			off_base = 1;
		} else if (!(u32)(diff = zstdl_hash_diff(src, cur, m, word))) {
			const u8 *match = src + m;

			if (diff)
				ml = __builtin_ctzll(diff) >> 3;
			else
				ml = 8 + zstdl_count(ip + 8, match + 8, iend);
			if (lazy && ml < 16 && cur + 1 < limit) {
				u64 next = get_unaligned_le64(ip + 1);
				u32 cand = table[zstdl_hash(next, hlog, mls)];

				if (cand <= cur &&
				    (u32)next ==
					    get_unaligned_le32(src + cand)) {
					size_t length =
						4 + zstdl_count(ip + 5,
								src + cand + 4,
								iend);

					if (length > ml + 1) {
						pos++;
						m = cand;
						ml = length;
					}
				}
			}
			while (pos > anchor && m &&
			       src[pos - 1] == src[m - 1]) {
				pos--;
				m--;
				ml++;
			}
			off2 = rep1 + 1;
			rep1 = pos - m - 1;
			off_base = rep1 + 1 + ZSTDL_REP_NUM;
		} else {
			cur += ((cur - anchor) >> shift) + 1;
			continue;
		}

		zstdl_store_seq(&st, src + anchor, pos - anchor, off_base, ml);
		pos += ml;
		if (pos <= limit) {
			u64 last = zstdl_match_word(src + pos - 2, mls);

			if (!last_only) {
				u64 first = zstdl_match_word(ip + 2, mls);

				table[zstdl_hash(first, hlog, mls)] = cur + 2;
			}
			table[zstdl_hash(last, hlog, mls)] = pos - 2;
			/* the second repeat offset, right after the match */
			do {
				u64 next = get_unaligned_le64(src + pos);
				u32 rep = pos - off2, next_off2 = rep1 + 1;
				size_t rl;

				diff = next ^ get_unaligned_le64(src + rep);
				if ((u32)diff)
					break;
				if (diff)
					rl = __builtin_ctzll(diff) >> 3;
				else
					rl = 8 + zstdl_count(src + pos + 8,
							     src + rep + 8,
							     iend);
				table[zstdl_hash(next, hlog, mls)] = pos;
				rep1 = off2 - 1;
				off2 = next_off2;
				*st.sp++ = (u64)rl << 16 | 1ULL << 32;
				pos += rl;
			} while (pos <= limit);
		}
		cur = anchor = pos;
	}
last:
	memcpy(st.lp, src + anchor, len - anchor);
	st.lp += len - anchor;
	*nlit = st.lp - c->lit;
	return st.sp - c->seq;
}

/* the sequences in c->seq, the literals in c->lit; returns how many */
size_t zstdl_find_matches(struct zstdl_cctx *c, const u8 *src, size_t len,
			  int level, size_t *nlit)
{
	if (level <= 1)
		return zstdl_match_fast(c, src, len, 12, 5, 6, false, true,
					nlit);
	if (level == 2)
		return zstdl_match_fast(c, src, len, 13, 4, 7, false, false,
					nlit);
	return zstdl_match_fast(c, src, len, 14, 4, 8, true, false, nlit);
}

u8 *zstdl_put_varint(u8 *p, u32 v)
{
	while (v >= 0x80) {
		*p++ = v | 0x80;
		v >>= 7;
	}
	*p++ = v;
	return p;
}

/* Direct maps avoid splitting the common page loop at the short-code cutoff. */
// clang-format off: direct maps, 16 entries a row
static const u8 zstdl_ll_page[4096] = {
	0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
	[16 ... 17] = 16,
	[18 ... 19] = 17,
	[20 ... 21] = 18,
	[22 ... 23] = 19,
	[24 ... 27] = 20,
	[28 ... 31] = 21,
	[32 ... 39] = 22,
	[40 ... 47] = 23,
	[48 ... 63] = 24,
	[64 ... 127] = 25,
	[128 ... 255] = 26,
	[256 ... 511] = 27,
	[512 ... 1023] = 28,
	[1024 ... 2047] = 29,
	[2048 ... 4095] = 30,
};

static const u8 zstdl_ml_page[4096] = {
	[3] = 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
	16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
	[35 ... 36] = 32,
	[37 ... 38] = 33,
	[39 ... 40] = 34,
	[41 ... 42] = 35,
	[43 ... 46] = 36,
	[47 ... 50] = 37,
	[51 ... 58] = 38,
	[59 ... 66] = 39,
	[67 ... 82] = 40,
	[83 ... 98] = 41,
	[99 ... 130] = 42,
	[131 ... 258] = 43,
	[259 ... 514] = 44,
	[515 ... 1026] = 45,
	[1027 ... 2050] = 46,
	[2051 ... 4095] = 47,
};
// clang-format on

/* the codes of the sequences and their counts */
static __always_inline void zstdl_seq_codes_body(struct zstdl_cctx *c,
						 size_t nseq, bool page)
{
	size_t i;

	memset(c->count, 0, sizeof(c->count));
	for (i = 0; i < nseq; i++) {
		u64 seq = c->seq[i];
		unsigned int ll = (u16)seq, ml = (u16)(seq >> 16);
		unsigned int l = page ? zstdl_ll_page[ll] : zstdl_ll_code(ll);
		unsigned int o = zstdl_highbit((u16)(seq >> 32));
		unsigned int m = page ? zstdl_ml_page[ml] : zstdl_ml_code(ml);

		c->seq[i] = (seq & ((1ULL << 48) - 1)) |
			    (u64)(l | m << 6 | o << 12) << 48;
		c->count[0][l]++;
		c->count[1][o]++;
		c->count[2][m]++;
	}
}

void zstdl_seq_codes(struct zstdl_cctx *c, size_t nseq)
{
	/* A match of exactly 4096 bytes is impossible with a preceding byte. */
	if (c->max_src <= 4096)
		zstdl_seq_codes_body(c, nseq, true);
	else
		zstdl_seq_codes_body(c, nseq, false);
}

/*
 * The normalized tables; returns the bits of the tables and the codes (an
 * estimate), or 0 when one does not fit. *low gets a lower bound of the
 * bits of the codes alone.
 */
static size_t zstdl_seq_tables(struct zstdl_cctx *c, size_t nseq, size_t *low)
{
	size_t bits = 0, cost;
	int t;

	*low = 0;

	for (t = 0; t < 3; t++) {
		const u32 *count = c->count[t];
		const u8 *width = t == 0 ? zstdl_ll_bits :
				  t == 2 ? zstdl_ml_bits :
					   NULL;
		unsigned int s, used = 0, max_sym = 0;
		size_t extra = 0;

		/* each table's own alphabet: width[] has no entries past it */
		for (s = 0; s < (t == 0 ? ZSTDL_LL_CODES : t == 1 ? ZSTDL_OF_CODES :
				  ZSTDL_ML_CODES); s++) {
			unsigned int nz = count[s] != 0, mz = 0u - nz;

			/* a zero count adds nothing: no branch on it */
			used += nz;
			max_sym = (s & mz) | (max_sym & ~mz);
			extra += count[s] * (width ? width[s] : s);
		}
		c->max_sym[t] = max_sym;
		c->log[t] = zstdl_fse_log(nseq, used, ZSTDL_SEQ_MAX_LOG);
		if (zstdl_fse_normalize(c->norm[t], c->log[t], count, nseq,
					max_sym))
			return 0;
		/* the header takes about 5 bits a count */
		cost = zstdl_fse_cost(c->norm[t], c->log[t], count, max_sym);
		bits += cost / 16 + 2 + 5 * (max_sym + 1) + c->log[t] + extra;
		/* the cost of the states is close, but not a bound: take 7/8 */
		*low += extra + cost * 7 / 128;
	}
	return bits;
}

static size_t zstdl_golomb_bits(u32 v, unsigned int k)
{
	unsigned int h = zstdl_highbit(v + (1u << (k - 1)));

	return 2 * h + 2 - k;
}

static size_t zstdl_seq_golomb_cost(const struct zstdl_cctx *c, size_t nseq)
{
	size_t i, bits = 8 * nseq;

	for (i = 0; i < nseq; i++) {
		u64 seq = c->seq[i];
		u32 ll = (u16)seq, ml = (u16)(seq >> 16),
		    off = (u16)(seq >> 32);

		if (ll >= 7)
			bits += zstdl_golomb_bits(ll - 7, 3);
		if (ml >= 19)
			bits += zstdl_golomb_bits(ml - 19, 4);
		if (off == 2 || off == 3) {
			bits += 8;
		} else if (off > 3) {
			u32 o = off - ZSTDL_REP_NUM + 16;
			unsigned int h = zstdl_highbit(o);

			bits += 3 +
				(h < 11 ? h : zstdl_golomb_bits(o - 2048, 12));
		}
	}
	return bits;
}

static __always_inline unsigned int
zstdl_choose_seq_mode(struct zstdl_cctx *c, size_t nseq, unsigned int flags,
		      enum zstdl_seq_rule rule, size_t *seq_low)
{
	size_t golomb_bits;

	if (rule == ZSTDL_SEQ_PREFER_GOLOMB)
		golomb_bits = zstdl_seq_golomb_cost(c, nseq);
	if (!(flags & ZSTDL_FORCE_GOLOMB) &&
	    (rule != ZSTDL_SEQ_PREFER_GOLOMB || nseq >= ZSTDL_L1_MIN_FSE_SEQ)) {
		size_t fse_bits, fse_low;

		zstdl_seq_codes(c, nseq);
		fse_bits = zstdl_seq_tables(c, nseq, &fse_low);
		if (rule == ZSTDL_SEQ_PREFER_GOLOMB) {
			if (fse_bits + 2 * nseq > golomb_bits)
				fse_bits = 0;
		} else if (fse_bits && nseq < ZSTDL_GOLOMB_MAX_SEQ &&
			   zstdl_seq_golomb_cost(c, nseq) < fse_bits) {
			fse_bits = 0;
		}
		if (fse_bits) {
			*seq_low = fse_low / 8;
			return ZSTDL_SEQ_FSE;
		}
	}
	if (rule != ZSTDL_SEQ_PREFER_GOLOMB)
		golomb_bits = zstdl_seq_golomb_cost(c, nseq);
	*seq_low = golomb_bits / 8;
	return ZSTDL_SEQ_GOLOMB;
}

static __always_inline void zstdl_add_golomb(struct zstdl_bw *w, u32 code,
					     unsigned int h, unsigned int k)
{
	zstdl_bw_add(w, code, 2 * h + 2 - k);
}

/* the byte codes at codes[], the bitstream at dst; returns its size */
static __always_inline size_t zstdl_seq_golomb_body(const struct zstdl_cctx *c,
						    size_t nseq, u8 *codes,
						    u8 *dst, u8 *end, bool wide)
{
	struct zstdl_bw w;
	size_t n;
	u8 *limit;

	if (end - dst < 8)
		return 0;
	limit = end - 8;
	zstdl_bw_init(&w, dst, end);
	for (n = nseq; n-- > 0;) {
		u64 seq = c->seq[n];
		u32 ll = (u16)seq, ml = (u16)(seq >> 16) - 4,
		    off = (u16)(seq >> 32);
		u8 code = 0;

		if (off != 1) {
			if (off <= ZSTDL_REP_NUM) {
				zstdl_bw_add(&w, off - 2, 8);
			} else {
				u32 o = off - ZSTDL_REP_NUM + 16;
				unsigned int h = zstdl_highbit(o);

				if (h < 11) {
					zstdl_bw_add(&w, o + ((h - 5) << h),
						     h + 3);
				} else {
					unsigned int width = 2 * h - 10;

					zstdl_bw_add(&w, o | (7u << width),
						     width + 3);
				}
			}
			code = 0x80;
		}
		if (ml > 14) {
			u32 value = ml - 7;

			zstdl_add_golomb(&w, value, zstdl_highbit(value), 4);
			ml = 15;
		}
		if (ll > 6) {
			u32 value = ll - 3;

			if (wide && !zstdl_bw_flush_seq(&w, limit))
				return 0;
			zstdl_add_golomb(&w, value, zstdl_highbit(value), 3);
			ll = 7;
		}
		codes[n] = code | ll << 4 | ml;
		if (!zstdl_bw_flush_seq(&w, limit))
			return 0;
	}
	return zstdl_bw_close_backward(&w);
}

size_t zstdl_seq_golomb(const struct zstdl_cctx *c, size_t nseq,
			       u8 *codes, u8 *dst, u8 *end)
{
	/* A page needs at most 39 length bits and 17 offset bits per seq. */
	if (c->max_src <= 4096)
		return zstdl_seq_golomb_body(c, nseq, codes, dst, end, false);
	return zstdl_seq_golomb_body(c, nseq, codes, dst, end, true);
}

size_t zstdl_seq_write_tables(struct zstdl_cctx *c, u8 *dst, u8 *end)
{
	struct zstdl_bw w;
	int t;

	zstdl_bw_init(&w, dst, end);
	for (t = 0; t < 3; t++) {
		zstdl_bw_add(&w, c->log[t] - ZSTDL_FSE_MIN_LOG, 2);
		zstdl_fse_write_norm(&w, c->norm[t], c->log[t], c->max_sym[t]);
		zstdl_fse_build_ctable(&c->fse[t], c->norm[t], c->log[t],
				       c->max_sym[t]);
	}
	return zstdl_bw_close_forward(&w);
}

/* the tANS bitstream at dst; returns its size, 0 when it does not fit */
static __always_inline size_t zstdl_seq_fse_body(const struct zstdl_cctx *c,
						 size_t nseq, u8 *dst, u8 *end,
						 bool wide)
{
	struct zstdl_fse_cstate sll, sof, sml;
	struct zstdl_bw w;
	size_t n = nseq - 1;
	u64 seq = c->seq[n];
	unsigned int l = (seq >> 48) & 63, m = (seq >> 54) & 63, o = seq >> 60;
	u8 *limit;

	if (end - dst < 8)
		return 0;
	limit = end - 8;
	zstdl_bw_init(&w, dst, end);
	zstdl_fse_cinit(&sml, &c->fse[2], m);
	zstdl_fse_cinit(&sof, &c->fse[1], o);
	zstdl_fse_cinit(&sll, &c->fse[0], l);
	zstdl_bw_add(&w, (u16)seq - zstdl_ll_base[l], zstdl_ll_bits[l]);
	zstdl_bw_add(&w, (u16)(seq >> 16) - zstdl_ml_base[m], zstdl_ml_bits[m]);
	zstdl_bw_add(&w, (u16)(seq >> 32) - (1u << o), o);
	if (!zstdl_bw_flush_seq(&w, limit))
		return 0;
	while (n-- > 0) {
		unsigned int lb, mb;
		u64 extra;

		seq = c->seq[n];
		l = (seq >> 48) & 63;
		m = (seq >> 54) & 63;
		o = seq >> 60;
		zstdl_fse_encode(&w, &sof, o);
		zstdl_fse_encode(&w, &sml, m);
		zstdl_fse_encode(&w, &sll, l);
		extra = (u16)(seq >> 32) ^ (1u << o);
		if (seq & ((48ULL << 48) | (32ULL << 54))) {
			lb = zstdl_ll_bits[l];
			mb = zstdl_ml_bits[m];
			extra = (extra << mb) |
				((u16)(seq >> 16) - zstdl_ml_base[m]);
			extra = (extra << lb) | ((u16)seq - zstdl_ll_base[l]);
			o += lb + mb;
			if (wide && w.n + o > 63 &&
			    !zstdl_bw_flush_seq(&w, limit))
				return 0;
		}
		zstdl_bw_add(&w, extra, o);
		if (!zstdl_bw_flush_seq(&w, limit))
			return 0;
	}
	zstdl_fse_cflush(&w, &sml);
	zstdl_fse_cflush(&w, &sof);
	zstdl_fse_cflush(&w, &sll);
	return zstdl_bw_close_backward(&w);
}

static size_t zstdl_seq_fse(const struct zstdl_cctx *c, size_t nseq, u8 *dst,
			    u8 *end)
{
	/* A page needs at most 34 extra bits and 21 state bits per sequence. */
	if (c->max_src <= 4096 && ZSTDL_SEQ_MAX_LOG <= 7)
		return zstdl_seq_fse_body(c, nseq, dst, end, false);
	return zstdl_seq_fse_body(c, nseq, dst, end, true);
}

size_t zstdl_seq_fse_wide(const struct zstdl_cctx *c, size_t nseq,
			u8 *dst, u8 *end)
{
	return zstdl_seq_fse_body(c, nseq, dst, end, true);
}

/* literals: Huffman from this many on, four streams from that many */
#define ZSTDL_HUF_MIN 32
#define ZSTDL_HUF4_FROM 256

void zstdl_count_literals(u32 *count, const u8 *lit, size_t nlit)
{
	size_t i = 0;

	memset(count, 0, 256 * sizeof(*count));
	for (; i + 16 <= nlit; i += 16) {
		count[lit[i]]++;
		count[lit[i + 1]]++;
		count[lit[i + 2]]++;
		count[lit[i + 3]]++;
		count[lit[i + 4]]++;
		count[lit[i + 5]]++;
		count[lit[i + 6]]++;
		count[lit[i + 7]]++;
		count[lit[i + 8]]++;
		count[lit[i + 9]]++;
		count[lit[i + 10]]++;
		count[lit[i + 11]]++;
		count[lit[i + 12]]++;
		count[lit[i + 13]]++;
		count[lit[i + 14]]++;
		count[lit[i + 15]]++;
	}
	for (; i < nlit; i++)
		count[lit[i]]++;
}

static bool zstdl_huf_can_save(const u32 *count, unsigned int max_sym,
			       size_t nlit)
{
	unsigned int price_log, s;
	size_t bound = 0;

	if (nlit < 2048)
		return true;
	/*
	 * For each frequency, minimize freq * length + 2^(price_log - length).
	 * Subtract the price of a complete tree to bound its bits from below.
	 */
	price_log = zstdl_highbit(nlit) + 1;
	for (s = 0; s <= max_sym; s++) {
		u32 freq = count[s];
		unsigned int log;

		if (!freq)
			continue;
		log = freq > 1 ? zstdl_highbit(freq - 1) + 1 : 0;
		bound += freq * (price_log - log) + (1u << log);
	}
	return bound + 4 * max_sym + 64 < 8 * nlit + (1u << price_log);
}

size_t zstdl_compress(struct zstdl_cctx *c, int level, unsigned int flags,
		      void *dst, size_t cap, const void *src, size_t src_len,
		      size_t giveup)
{
	u8 *const ostart = dst;
	u8 *op = ostart, *end, *tables, *hdr;
	size_t room, nseq, nlit, low, lit_low, seq_low = 0;
	unsigned int lit_mode = ZSTDL_LIT_RAW, seq_mode = ZSTDL_SEQ_NONE;
	unsigned int max_lit = 255;

	if (!src_len || src_len > c->max_src)
		return 0;
	/* the writers may use all of dst; the size is checked at the end */
	room = giveup && giveup <= cap ? giveup - 1 : cap;
	if (room < 16)
		return 0;
	if (unlikely(level >= 4) && c->has_opt)
		return zstdl_compress_opt(c, flags, dst, room, src, src_len);
	end = ostart + cap;
	nseq = zstdl_find_matches(c, src, src_len, level, &nlit);
#ifdef ZSTDL_STATS
	{
		zstdl_stat_seq += nseq;
		zstdl_stat_lit += nlit;
		zstdl_stat_n++;
	}
#endif

	/* literals */
	zstdl_count_literals(c->lit_count, c->lit, nlit);
	while (max_lit && !c->lit_count[max_lit])
		max_lit--;
	lit_low = nlit;
	if (nlit > 1 && c->lit_count[max_lit] == nlit) {
		lit_mode = ZSTDL_LIT_RLE;
		lit_low = 1;
	} else if (nlit >= ZSTDL_HUF_MIN &&
		   zstdl_huf_can_save(c->lit_count, max_lit, nlit)) {
		size_t lit_bits = zstdl_huf_build(&c->huf, &c->hwk,
						  c->lit_count, max_lit);

		/* about 4 bits a weight for the table */
		if (lit_bits + 4 * max_lit + 64 < 8 * nlit) {
			lit_mode = nlit >= ZSTDL_HUF4_FROM ? ZSTDL_LIT_HUF4 :
							     ZSTDL_LIT_HUF1;
			/* Codes plus 2 table bytes, capped at raw size. */
			if (lit_bits / 8 + 2 < nlit)
				lit_low = lit_bits / 8 + 2;
		}
	}

	/* sequences */
	if (nseq) {
#ifdef ZSTDL_STATS
		{
			size_t i;
			int t;

			size_t pl;

			zstdl_seq_codes(c, nseq);
			zstdl_seq_tables(c, nseq, &pl);
			for (t = 0; t < 3; t++) {
				zstdl_st[t] += zstdl_fse_cost(c->norm[t],
							      c->log[t],
							      c->count[t],
							      c->max_sym[t]) /
					       16.0;
				zstdl_st[3 + t] +=
					2 + 5 * (c->max_sym[t] + 1) + c->log[t];
			}
			for (i = 0; i < nseq; i++) {
				u64 seq = c->seq[i];
				const struct zstdl_seq unpacked = { seq,
								    seq >> 16,
								    seq >> 32 };
				const struct zstdl_seq *q = &unpacked;
				unsigned int l = zstdl_ll_code(q->lit_len),
					     m = zstdl_ml_code(q->match_len);

				zstdl_st[6] += zstdl_ll_bits[l];
				zstdl_st[7] += zstdl_highbit(q->off_base);
				zstdl_st[8] += zstdl_ml_bits[m];
				/* golomb: ll, offset, ml */
				zstdl_st[9] +=
					3 +
					(q->lit_len >= 7 ?
						 zstdl_golomb_bits(
							 q->lit_len - 7, 3) :
						 0);
				zstdl_st[11] +=
					4 +
					(q->match_len >= 19 ?
						 zstdl_golomb_bits(
							 q->match_len - 19, 4) :
						 0);
				if (q->off_base == 1)
					zstdl_st[10] += 1;
				else if (q->off_base <= 3)
					zstdl_st[10] += 9;
				else {
					u32 o = q->off_base - ZSTDL_REP_NUM +
						16;
					unsigned int h = zstdl_highbit(o);

					zstdl_st[10] +=
						4 + (h < 11 ? h :
							      zstdl_golomb_bits(
								      o - 2048,
								      12));
				}
			}
			zstdl_st[12] += nseq;
		}
#endif

		if (level <= 1)
			seq_mode = zstdl_choose_seq_mode(
				c, nseq, flags, ZSTDL_SEQ_PREFER_GOLOMB,
				&seq_low);
		else
			seq_mode = zstdl_choose_seq_mode(
				c, nseq, flags, ZSTDL_SEQ_DEFAULT, &seq_low);
	}

	/*
	 * Give up early only when even a lower bound of the size does not fit,
	 * so that the result is the one a full run would give.
	 */
	low = 1 + (nlit >= 0x80) + (nlit >= 0x4000) + lit_low + seq_low;
	if (low > room)
		return 0;

	hdr = op++;
	op = zstdl_put_varint(op, nlit);
	if (nseq)
		op = zstdl_put_varint(op, nseq);
	tables = op;
	if (seq_mode == ZSTDL_SEQ_FSE) {
		size_t t = zstdl_seq_write_tables(c, op, end);

		if (!t)
			return 0;
		op += t;
	} else if (seq_mode == ZSTDL_SEQ_GOLOMB) {
		if (end - op < nseq)
			return 0;
		op += nseq;
	}

	if (lit_mode == ZSTDL_LIT_HUF1 || lit_mode == ZSTDL_LIT_HUF4) {
		size_t t = zstdl_huf_write_table(op, end, &c->hwk, max_lit);
		size_t h = t ? zstdl_huf_encode(op + t, end, c->lit, nlit,
						&c->huf,
						lit_mode == ZSTDL_LIT_HUF4) :
			       0;

		if (h && t + h < nlit)
			op += t + h;
		else
			lit_mode = ZSTDL_LIT_RAW;
	}
	if (lit_mode == ZSTDL_LIT_RLE) {
		if (op >= end)
			return 0;
		*op++ = c->lit[0];
	} else if (lit_mode == ZSTDL_LIT_RAW) {
		if (end - op < nlit)
			return 0;
		memcpy(op, c->lit, nlit);
		op += nlit;
	}

	if (seq_mode == ZSTDL_SEQ_FSE) {
		size_t t = zstdl_seq_fse(c, nseq, op, end);

		if (!t)
			return 0;
		op += t;
	} else if (seq_mode == ZSTDL_SEQ_GOLOMB) {
		size_t t = zstdl_seq_golomb(c, nseq, tables, op, end);

		if (!t)
			return 0;
		op += t;
	}
	if (op - ostart > room)
		return 0;
	*hdr = lit_mode | seq_mode;
	return op - ostart;
}
