// SPDX-License-Identifier: GPL-2.0
/*
 * The zstdl decoder. An object may come back from a backing device, so it is
 * untrusted: every read is bounded, every match is checked against what was
 * already written, and the output must be exactly dst_len bytes.
 */

#include <linux/errno.h>

#include "zstdl_internal.h"

/* the largest table log of a sequence code (2 bits of header) */
#define ZSTDL_SEQ_LOG_LIMIT 8

#define ZSTDL_LIT_SLACK 32

#define ZSTDL_SEQ_STATES (1 << ZSTDL_SEQ_LOG_LIMIT)
/* Packed entries use absolute next states so all three codes share one base. */
#define ZSTDL_SEQ_NEXT 16
#define ZSTDL_SEQ_EXTRA 32
#define ZSTDL_SEQ_NBITS 40

struct zstdl_dctx {
	size_t max_dst;
	u8 *lit;
	unsigned int log[3];
	unsigned int extra_bits;
	u64 seq[3 * ZSTDL_SEQ_STATES];
	struct zstdl_huf_dtable huf;
};

size_t zstdl_dctx_size(size_t max_dst)
{
	if (max_dst > ZSTDL_MAX_SRC)
		return 0;
	return ((sizeof(struct zstdl_dctx) + 7) & ~(size_t)7) + max_dst +
	       ZSTDL_LIT_SLACK;
}

struct zstdl_dctx *zstdl_init_dctx(void *mem, size_t size, size_t max_dst)
{
	struct zstdl_dctx *d = mem;

	if (!max_dst || max_dst > ZSTDL_MAX_SRC ||
	    size < zstdl_dctx_size(max_dst) || ((uintptr_t)mem & 7))
		return NULL;
	memset(d, 0, sizeof(*d));
	d->max_dst = max_dst;
	d->lit = (u8 *)mem + ((sizeof(*d) + 7) & ~(size_t)7);
	return d;
}

/* at most 3 bytes */
static int zstdl_get_varint(const u8 *src, size_t size, size_t *pos, u32 *v)
{
	size_t p = *pos;
	u32 x = 0;
	int i;

	for (i = 0; i < 3; i++) {
		u8 b;

		if (p >= size)
			return -EINVAL;
		b = src[p++];
		x |= (u32)(b & 0x7f) << (7 * i);
		if (!(b & 0x80)) {
			*pos = p;
			*v = x;
			return 0;
		}
	}
	return -EINVAL;
}

/*
 * The decoding table of a sequence code, the extra bits resolved: for
 * offBase, codes 0 and 1 are the repeat offsets and the others give the
 * offset itself.
 */
static const u32 zstdl_of_base[ZSTDL_OF_CODES] = {
	0,    1,     1,	    5,	   0xd,	  0x1d,	  0x3d,	  0x7d,
	0xfd, 0x1fd, 0x3fd, 0x7fd, 0xffd, 0x1ffd, 0x3ffd, 0x7ffd,
};

static const u8 zstdl_of_bits[ZSTDL_OF_CODES] = {
	0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
};

static void zstdl_seq_build_large(u64 *dt, const s16 *norm, unsigned int first,
				  unsigned int log, unsigned int max_sym,
				  const u32 *base, const u8 *bits)
{
	u32 size = 1u << log, mask = size - 1, inv = zstdl_fse_inv_step(log);
	u8 lin[ZSTDL_SEQ_STATES + 8];
	u64 proto[ZSTDL_MAX_CODES];
	unsigned int sym, state, index = 0;

	for (sym = 0; sym <= max_sym; sym++)
		proto[sym] = base[sym] | (u64)norm[sym] << ZSTDL_SEQ_NEXT |
			     (u64)bits[sym] << ZSTDL_SEQ_EXTRA;
	zstdl_fse_lay(lin, norm, max_sym);
	for (state = 0; state < size; state++) {
		u64 code;
		u32 next, nb, new_state;

		sym = lin[index];
		index = (index + inv) & mask;
		code = proto[sym];
		proto[sym] += 1ULL << ZSTDL_SEQ_NEXT;
		next = (u16)(code >> ZSTDL_SEQ_NEXT);
		nb = log - zstdl_highbit(next);
		new_state = first + (next << nb) - size;
		dt[state] = (code & ~(0xffffULL << ZSTDL_SEQ_NEXT)) |
			    (u64)new_state << ZSTDL_SEQ_NEXT |
			    (u64)nb << ZSTDL_SEQ_NBITS;
	}
}

static __always_inline u64 zstdl_seq_fill(u64 *dt, u64 states, u64 entry,
					  u32 nb, u32 count)
{
	u64 stride = 1ULL << (ZSTDL_SEQ_NEXT + nb);

	while (count--) {
		dt[__builtin_ctzll(states)] = entry;
		states &= states - 1;
		entry += stride;
	}
	return states;
}

/*
 * Entry n - 1 has bits (i * step) & (size - 1) for 0 <= i < n, with
 * step = size / 2 + size / 8 + 3. Duplicate the 32-state masks to rotate
 * both sizes with the same 64-bit operation.
 */
static const u64 zstdl_seq_spread5[] = {
	0x0000000100000001ULL, 0x0080000100800001ULL, 0x0080400100804001ULL,
	0x0080402100804021ULL, 0x1080402110804021ULL, 0x1088402110884021ULL,
	0x1088442110884421ULL, 0x1088442310884423ULL, 0x1188442311884423ULL,
	0x1188c4231188c423ULL, 0x1188c4631188c463ULL, 0x3188c4633188c463ULL,
	0x3198c4633198c463ULL, 0x3198cc633198cc63ULL, 0x3198cc673198cc67ULL,
	0x3398cc673398cc67ULL, 0x3399cc673399cc67ULL, 0x3399cce73399cce7ULL,
	0x7399cce77399cce7ULL, 0x73b9cce773b9cce7ULL, 0x73b9dce773b9dce7ULL,
	0x73b9dcef73b9dcefULL, 0x77b9dcef77b9dcefULL, 0x77bbdcef77bbdcefULL,
	0x77bbddef77bbddefULL, 0xf7bbddeff7bbddefULL, 0xf7fbddeff7fbddefULL,
	0xf7fbfdeff7fbfdefULL, 0xf7fbfdfff7fbfdffULL, 0xfffbfdfffffbfdffULL,
	0xfffffdfffffffdffULL, 0xffffffffffffffffULL,
};

static const u64 zstdl_seq_spread6[] = {
	0x0000000000000001ULL, 0x0000080000000001ULL, 0x0000080000400001ULL,
	0x0000080000400003ULL, 0x0000180000400003ULL, 0x0000180000c00003ULL,
	0x0000180000c00007ULL, 0x0000380000c00007ULL, 0x0000380001c00007ULL,
	0x0000380001c0000fULL, 0x0000780001c0000fULL, 0x0000780003c0000fULL,
	0x0000780003c0001fULL, 0x0000f80003c0001fULL, 0x0000f80007c0001fULL,
	0x0000f80007c0003fULL, 0x0001f80007c0003fULL, 0x0001f8000fc0003fULL,
	0x0001f8000fc0007fULL, 0x0003f8000fc0007fULL, 0x0003f8001fc0007fULL,
	0x0003f8001fc000ffULL, 0x0007f8001fc000ffULL, 0x0007f8003fc000ffULL,
	0x0007f8003fc001ffULL, 0x000ff8003fc001ffULL, 0x000ff8007fc001ffULL,
	0x000ff8007fc003ffULL, 0x001ff8007fc003ffULL, 0x001ff800ffc003ffULL,
	0x001ff800ffc007ffULL, 0x003ff800ffc007ffULL, 0x003ff801ffc007ffULL,
	0x003ff801ffc00fffULL, 0x007ff801ffc00fffULL, 0x007ff803ffc00fffULL,
	0x007ff803ffc01fffULL, 0x00fff803ffc01fffULL, 0x00fff807ffc01fffULL,
	0x00fff807ffc03fffULL, 0x01fff807ffc03fffULL, 0x01fff80fffc03fffULL,
	0x01fff80fffc07fffULL, 0x03fff80fffc07fffULL, 0x03fff81fffc07fffULL,
	0x03fff81fffc0ffffULL, 0x07fff81fffc0ffffULL, 0x07fff83fffc0ffffULL,
	0x07fff83fffc1ffffULL, 0x0ffff83fffc1ffffULL, 0x0ffff87fffc1ffffULL,
	0x0ffff87fffc3ffffULL, 0x1ffff87fffc3ffffULL, 0x1ffff8ffffc3ffffULL,
	0x1ffff8ffffc7ffffULL, 0x3ffff8ffffc7ffffULL, 0x3ffff9ffffc7ffffULL,
	0x3ffff9ffffcfffffULL, 0x7ffff9ffffcfffffULL, 0x7ffffbffffcfffffULL,
	0x7ffffbffffdfffffULL, 0xfffffbffffdfffffULL, 0xffffffffffdfffffULL,
	0xffffffffffffffffULL,
};

static void zstdl_seq_build(u64 *dt, const s16 *norm, unsigned int first,
			    unsigned int log, unsigned int max_sym,
			    const u32 *base, const u8 *bits)
{
	u32 size = 1u << log, mask = size - 1, step = size / 2 + size / 8 + 3;
	const u64 *spread = log == 5 ? zstdl_seq_spread5 : zstdl_seq_spread6;
	unsigned int sym, state = 0;

	if (log > 6) {
		zstdl_seq_build_large(dt, norm, first, log, max_sym, base,
				      bits);
		return;
	}
	for (sym = 0; sym <= max_sym; sym++) {
		u32 count = norm[sym], end, nb, boundary;
		u64 code, states;

		if (!count)
			continue;
		code = base[sym] | (u64)bits[sym] << ZSTDL_SEQ_EXTRA;
		if (count == 1) {
			dt[state] = code | (u64)first << ZSTDL_SEQ_NEXT |
				    (u64)log << ZSTDL_SEQ_NBITS;
			state = (state + step) & mask;
			continue;
		}

		/* Visit the spread positions of this symbol in table order. */
		states = spread[count - 1];
		states = (states << state) | (states >> ((-state) & 63));
		if (log == 5)
			states = (u32)states;
		state = (state + step * count) & mask;
		end = 2 * count;
		nb = log - zstdl_highbit(count);
		boundary = (2 * size) >> nb;
		/* The next-state stride only changes at a power of two. */
		if (boundary < end) {
			u32 start = first + (count << nb) - size;

			states = zstdl_seq_fill(
				dt, states,
				code | (u64)start << ZSTDL_SEQ_NEXT |
					(u64)nb << ZSTDL_SEQ_NBITS,
				nb, boundary - count);
			count = boundary;
			nb--;
		}
		code |= (u64)(first + (count << nb) - size) << ZSTDL_SEQ_NEXT;
		zstdl_seq_fill(dt, states, code | (u64)nb << ZSTDL_SEQ_NBITS,
			       nb, end - count);
	}
}

/* Keep the sequence scratch frame separate from the Huffman table builder. */
static noinline int zstdl_read_seq_tables(struct zstdl_dctx *d, const u8 *src,
					  size_t size, size_t *pos)
{
	static const unsigned int alphabet[3] = {
		ZSTDL_LL_CODES,
		ZSTDL_OF_CODES,
		ZSTDL_ML_CODES,
	};
	struct zstdl_fr fr;
	s16 norm[ZSTDL_MAX_CODES];
	int t;

	d->extra_bits = 0;
	zstdl_fr_init(&fr, src + *pos, src + size);
	for (t = 0; t < 3; t++) {
		unsigned int log = ZSTDL_FSE_MIN_LOG + zstdl_fr_read(&fr, 2);
		unsigned int max_sym;
		const u8 *bits = t == 0 ? zstdl_ll_bits :
				 t == 1 ? zstdl_of_bits :
					  zstdl_ml_bits;

		if (zstdl_fse_read_norm(&fr, norm, log, &max_sym, alphabet[t]))
			return -EINVAL;
		zstdl_seq_build(d->seq + t * ZSTDL_SEQ_STATES, norm,
				t * ZSTDL_SEQ_STATES, log, max_sym,
				t == 0 ? zstdl_ll_base :
				t == 1 ? zstdl_of_base :
					 zstdl_ml_base,
				bits);
		d->log[t] = log;
		d->extra_bits += bits[max_sym];
	}
	*pos = zstdl_fr_pos(&fr) - src;
	return 0;
}

static __always_inline void zstdl_copy8(u8 *d, const u8 *s)
{
	put_unaligned_le64(get_unaligned_le64(s), d);
}

/*
 * Writes ll literals from lp and a match of ml bytes at offset off at op,
 * with room for 15 bytes more than that: the copies may run over.
 */
static __always_inline void zstdl_exec_wide(u8 *op, const u8 *lp, size_t ll,
					    size_t ml, size_t off)
{
	u8 *const mend = op + ll + ml;
	const u8 *match;
	size_t i;

	memcpy(op, lp, 16);
	if (unlikely(ll > 16)) {
		for (i = 16; i < ll; i += 16) {
			memcpy(op + i, lp + i, 16);
		}
	}
	op += ll;
	match = op - off;
	if (likely(off >= 16)) {
		do {
			memcpy(op, match, 16);
			op += 16;
			match += 16;
		} while (op < mend);
		return;
	}
	if (off < 8) {
		/*
		 * The first 8 bytes one by one; then the bytes repeat with the
		 * least multiple of off from 8 on, no further back than match.
		 */
		static const u8 period[8] = { 0, 8, 8, 9, 8, 10, 12, 14 };

		for (i = 0; i < 8; i++)
			op[i] = match[i];
		op += 8;
		match = op - period[off];
	}
	for (; op < mend; op += 8, match += 8)
		zstdl_copy8(op, match);
}

static noinline void zstdl_exec_exact(u8 *op, const u8 *lp, size_t ll,
				      size_t ml, size_t off)
{
	const u8 *match;
	size_t i;

	memcpy(op, lp, ll);
	op += ll;
	match = op - off;
	for (i = 0; i < ml; i++)
		op[i] = match[i];
}

struct zstdl_exec {
	u8 *dst;
	u8 *op;
	u8 *oend;
	const u8 *lp;
	u32 lit_left;
	u64 reps; /* three 16-bit offsets, newest in the low bits */
};

/* ll literals and a match of ml bytes at offset off, all checked here */
static __always_inline int zstdl_exec(struct zstdl_exec *x, u32 ll, u32 ml,
				      u32 off)
{
	u8 *op = x->op;
	u32 written = op - x->dst;
	u32 room = x->oend - op;
	u32 span = ll + ml;

	if (unlikely(ll > x->lit_left || off - 1 >= written + ll))
		return -EINVAL;
	if (likely(room >= span + 15)) {
		/* one 16-byte copy each for short literals and matches */
		if (likely((ll <= 16) & (ml <= 16) & (off >= 16))) {
			const u8 *match = op + ll - off;

			memcpy(op, x->lp, 16);
			memcpy(op + ll, match, 16);
		} else {
			zstdl_exec_wide(op, x->lp, ll, ml, off);
		}
	} else {
		if (span > room)
			return -EINVAL;
		zstdl_exec_exact(op, x->lp, ll, ml, off);
	}
	x->op = op + span;
	x->lp += ll;
	x->lit_left -= ll;
	return 0;
}

/* the offset of offBase 1..3, as in zstd; ll0: litLength is 0 */
static __always_inline u32 zstdl_repeat(struct zstdl_exec *x, u32 r, u32 ll0)
{
	u64 reps = x->reps;
	u32 off;

	r += ll0;
	if (!r)
		return (u16)reps;
	if (r == 1) {
		off = (u16)(reps >> 16);
		x->reps = (reps & ~0xffffffffULL) | (u64)(u16)reps << 16 | off;
	} else {
		off = r == 2 ? (u16)(reps >> 32) : (u16)reps - 1u;
		x->reps = (reps << 16) | off;
	}
	return off;
}

static __always_inline u32 zstdl_new_offset(struct zstdl_exec *x, u32 off)
{
	x->reps = (x->reps << 16) | off;
	return off;
}

static __always_inline int zstdl_decode_fse_loop(const struct zstdl_dctx *d,
						 struct zstdl_exec *xp,
						 const u8 *src, size_t size,
						 u32 nseq, bool split)
{
	const u64 *table = d->seq;
	const unsigned int state_limit =
		64 - (d->log[0] + d->log[1] + d->log[2]);
	struct zstdl_exec x = *xp;
	struct zstdl_br br;
	u32 sll, sof, sml;
	u8 tail[8];

	if (!zstdl_br_init(&br, src, size, tail))
		return -EINVAL;
	sll = zstdl_br_read(&br, d->log[0]);
	sof = ZSTDL_SEQ_STATES + zstdl_br_read(&br, d->log[1]);
	sml = 2 * ZSTDL_SEQ_STATES + zstdl_br_read(&br, d->log[2]);
	for (;;) {
		u64 el = table[sll], eo = table[sof], em = table[sml];
		unsigned int ol = (u8)(eo >> ZSTDL_SEQ_EXTRA);
		unsigned int ml_bits = (u8)(em >> ZSTDL_SEQ_EXTRA);
		unsigned int ll_bits = (u8)(el >> ZSTDL_SEQ_EXTRA);
		u32 ll, ml, off;

		/* every sequence: cheaper than a branch on the fill level */
		zstdl_br_reload(&br);
		if (likely(ol > 1)) {
			off = zstdl_new_offset(
				&x, (u16)eo + zstdl_br_read_fast(&br, ol));
		} else {
			u32 r = (u16)eo + zstdl_br_read(&br, ol);

			off = zstdl_repeat(&x, r, (u16)el == 0);
		}
		ml = (u16)em;
		if (ml_bits)
			ml += zstdl_br_read_fast(&br, ml_bits);
		ll = (u16)el;
		if (ll_bits)
			ll += zstdl_br_read_fast(&br, ll_bits);
		if (unlikely(zstdl_exec(&x, ll, ml, off)))
			return -EINVAL;
		if (!--nseq)
			break;
		if (split && br.used > state_limit)
			zstdl_br_reload(&br);
		sll = (u16)(el >> ZSTDL_SEQ_NEXT) +
		      zstdl_br_read(&br, el >> ZSTDL_SEQ_NBITS);
		sml = (u16)(em >> ZSTDL_SEQ_NEXT) +
		      zstdl_br_read(&br, em >> ZSTDL_SEQ_NBITS);
		sof = (u16)(eo >> ZSTDL_SEQ_NEXT) +
		      zstdl_br_read(&br, eo >> ZSTDL_SEQ_NBITS);
	}
	if (!zstdl_br_done(&br))
		return -EINVAL;
	*xp = x;
	return 0;
}

static noinline int zstdl_decode_fse_split(const struct zstdl_dctx *d,
					   struct zstdl_exec *xp, const u8 *src,
					   size_t size, u32 nseq)
{
	return zstdl_decode_fse_loop(d, xp, src, size, nseq, true);
}

static noinline int zstdl_decode_fse(const struct zstdl_dctx *d,
				     struct zstdl_exec *xp, const u8 *src,
				     size_t size, u32 nseq)
{
	/* A refill can leave up to seven bits consumed in its first byte. */
	if (d->extra_bits + d->log[0] + d->log[1] + d->log[2] > 57)
		return zstdl_decode_fse_split(d, xp, src, size, nseq);
	return zstdl_decode_fse_loop(d, xp, src, size, nseq, false);
}

/*
 * G(k), see zstdl_seq.c. The encoder writes at most 19 leading zeros, so
 * that a field fits after a reload; more give a wrong value, which the checks
 * of the sequence catch like any other.
 */
#define ZSTDL_GOLOMB_MAXZ 19

static __always_inline u32 zstdl_read_golomb(struct zstdl_br *br,
					     unsigned int k)
{
	u64 look = br->c << (br->used & 63);
	unsigned int z = __builtin_clzll(look | 1);

	if (z > ZSTDL_GOLOMB_MAXZ)
		z = ZSTDL_GOLOMB_MAXZ;
	br->used += 2 * z + k;
	return (look << z) >> (64 - z - k);
}

static int zstdl_decode_golomb(struct zstdl_exec *xp, const u8 *codes,
			       const u8 *src, size_t size, u32 nseq)
{
	struct zstdl_exec x = *xp;
	struct zstdl_br br;
	u8 tail[8];
	u32 i;

	if (!zstdl_br_init(&br, src, size, tail))
		return -EINVAL;
	for (i = 0; i < nseq; i++) {
		u32 code = codes[i];
		u32 ll = code >> 4 & 7, ml = (code & 15) + 4, off;

		if (ll == 7) {
			if (br.used > 64 - (2 * ZSTDL_GOLOMB_MAXZ + 3))
				zstdl_br_reload(&br);
			ll = zstdl_read_golomb(&br, 3) + 3;
		}
		if (ml == 19) {
			if (br.used > 64 - (2 * ZSTDL_GOLOMB_MAXZ + 4))
				zstdl_br_reload(&br);
			ml = zstdl_read_golomb(&br, 4) + 11;
		}
		if (code & 0x80) {
			u32 h, o;

			if (br.used > 64 - (3 + 2 * ZSTDL_GOLOMB_MAXZ + 12))
				zstdl_br_reload(&br);
			h = zstdl_br_read_fast(&br, 3) + 4;

			if (h < 11)
				o = zstdl_br_read_fast(&br, h) + (1u << h);
			else
				o = zstdl_read_golomb(&br, 12);
			if (o > 16)
				off = zstdl_new_offset(&x, o - 16);
			else if (o == 16)
				off = zstdl_repeat(
					&x, 1 + zstdl_br_read_fast(&br, 1),
					ll == 0);
			else
				return -EINVAL;
		} else {
			off = zstdl_repeat(&x, 0, ll == 0);
		}
		if (unlikely(zstdl_exec(&x, ll, ml, off)))
			return -EINVAL;
	}
	if (!zstdl_br_done(&br))
		return -EINVAL;
	*xp = x;
	return 0;
}

int zstdl_decompress(struct zstdl_dctx *d, void *dst, size_t dst_len,
		     const void *src_, size_t src_len)
{
	const u8 *src = src_;
	struct zstdl_exec x;
	size_t pos = 1, codes = 0;
	unsigned int lit_mode, seq_mode;
	u32 nlit, nseq = 0;

	if (!src_len || !dst_len || dst_len > d->max_dst)
		return -EINVAL;
	lit_mode = src[0] & 3;
	seq_mode = src[0] & ZSTDL_SEQ_MASK;
	if (src[0] & ZSTDL_HDR_RESERVED || seq_mode == ZSTDL_SEQ_MASK)
		return -EINVAL;
	if (zstdl_get_varint(src, src_len, &pos, &nlit) || nlit > dst_len)
		return -EINVAL;
	if (seq_mode != ZSTDL_SEQ_NONE) {
		if (zstdl_get_varint(src, src_len, &pos, &nseq) || !nseq ||
		    nseq > (dst_len - nlit) / ZSTDL_MIN_MATCH_TANS)
			return -EINVAL;
	} else if (nlit != dst_len) {
		return -EINVAL;
	}
	if (seq_mode == ZSTDL_SEQ_FSE) {
		if (zstdl_read_seq_tables(d, src, src_len, &pos))
			return -EINVAL;
	} else if (seq_mode == ZSTDL_SEQ_GOLOMB) {
		if (src_len - pos < nseq)
			return -EINVAL;
		codes = pos;
		pos += nseq;
	}

	switch (lit_mode) {
	case ZSTDL_LIT_RAW:
		if (src_len - pos < nlit)
			return -EINVAL;
		memcpy(d->lit, src + pos, nlit);
		pos += nlit;
		break;
	case ZSTDL_LIT_RLE:
		if (pos >= src_len)
			return -EINVAL;
		memset(d->lit, src[pos++], nlit);
		break;
	default:
		if (zstdl_huf_read_table(&d->huf, src, src_len, &pos) ||
		    zstdl_huf_decode(d->lit, nlit, src, src_len, &pos, &d->huf,
				     lit_mode == ZSTDL_LIT_HUF4))
			return -EINVAL;
		break;
	}

	x.dst = dst;
	x.op = dst;
	x.oend = x.op + dst_len;
	x.lp = d->lit;
	x.lit_left = nlit;
	x.reps = 1 | (4ULL << 16) | (8ULL << 32);
	if (seq_mode == ZSTDL_SEQ_FSE) {
		if (zstdl_decode_fse(d, &x, src + pos, src_len - pos, nseq))
			return -EINVAL;
	} else if (seq_mode == ZSTDL_SEQ_GOLOMB) {
		if (zstdl_decode_golomb(&x, src + codes, src + pos,
					src_len - pos, nseq))
			return -EINVAL;
	} else if (pos != src_len) {
		return -EINVAL;
	}
	if (x.lit_left != x.oend - x.op)
		return -EINVAL;
	memcpy(x.op, x.lp, x.lit_left);
	return 0;
}
