// SPDX-License-Identifier: GPL-2.0
/*
 * lz4l: an LZ77 compressor for single zram pages.
 *
 * The match finder is a greedy one like LZ4's; the block format is our own
 * and not compatible with LZ4. zram pages never leave the device, so the
 * format only has to suit one 4 KiB page: every distance fits in 12 bits, a
 * near match takes one offset byte and a far one an offset byte and four
 * token bits, and nothing has to be kept literal at the end of the page.
 *
 * A block is a series of sequences, each
 *
 *	token [pair] [literal length ext] literals offset [match length ext]
 *
 * A near token (bit 0 set) holds both lengths; the distance is at most 256:
 *	bits 1-4	match length - 4; 15: an ext follows, added to 19
 *	bits 5-7	literal length; 7: an ext follows, added to 7
 *	offset		distance - 1
 * A far token (bit 0 clear) holds the high bits of the distance instead:
 *	bits 1-4	(distance - 1) >> 8
 *	bits 5-7	0-6: the lengths are far_pairs[] of this; 7: a pair follows
 *	pair		literal length << 4 | match length - 4, both as in a near
 *			token, so the literal length is at most 7
 *	offset		(distance - 1) & 0xff
 * In both,
 *	ext		v < 128: one byte v; else (v & 0x7f) | 0x80, v >> 7
 *
 * The last sequence has a near token and only literals; the block ends after
 * them. (The decoder also accepts a block that ends right after a match.) A
 * match may run to the end of the page and starts at least 8 bytes before it.
 *
 * After LZ4 (Copyright (c) Yann Collet): the multiplicative hash, the search
 * step that grows after every 2^SKIP misses, and the offset tables that copy
 * overlapping matches closer than 8 bytes.
 */

#include <linux/build_bug.h>
#include <linux/compiler.h>
#include <linux/errno.h>
#include <linux/string.h>
#include <linux/unaligned.h>

#include "lz4l.h"

/*
 * Far distances have 12 bits. A 4 KiB page also keeps the table entries in
 * 16 bits, ext values in 15 bits and literal runs within LZ4L_ENCODE_BOUND.
 */
static_assert(PAGE_SIZE == 4096);

#define PG ((unsigned int)PAGE_SIZE)
/* the last position a match may start at: 8 bytes can be read there */
#define ILIMIT (PG - 8)
/* the search step grows by one after 2^SKIP misses */
#define SKIP 5
/* no match in this many bytes from the start: store the page as it is */
#define GIVE_UP 1536

/*
 * The literal and match length pairs (literal length << 4 | match length - 4)
 * that a far token names without a pair byte: the seven most frequent ones of
 * far matches in a sample of process heap pages.
 */
static const u8 far_pairs[7] = { 0x00, 0x04, 0x01, 0x22, 0x13, 0x10, 0x02 };

/*
 * far_pairs[] the other way round, indexed by pair; 7: not one of them. The
 * initializer overrides entries of its range: build.toml passes
 * -Wno-override-init for this file.
 */
static const u8 far_codes[128] = {
	[0 ... 127] = 7, [0x00] = 0, [0x04] = 1, [0x01] = 2,
	[0x22] = 3,	 [0x13] = 4, [0x10] = 5, [0x02] = 6,
};

static __always_inline u32 rd32(const void *p)
{
	return get_unaligned_le32(p);
}

static __always_inline u64 rd64(const void *p)
{
	return get_unaligned_le64(p);
}

static __always_inline void cp8(void *d, const void *s)
{
	__builtin_memcpy(d, s, 8);
}

static __always_inline void cp16(void *d, const void *s)
{
	__builtin_memcpy(d, s, 16);
}

static __always_inline u32 hash4(u32 v)
{
	return (v * 2654435761U) >> (32 - LZ4L_HASH_LOG);
}

/*
 * The table holds page offsets 1..ILIMIT, never 0: the backward extension
 * reads src[r - 1] before it checks r. Entries from earlier pages are plain
 * candidates; the data compare and r < i reject the useless ones, so the
 * table is never cleared.
 */
void lz4l_init(struct lz4l_state *st)
{
	unsigned int k;

	for (k = 0; k < ARRAY_SIZE(st->table); k++)
		st->table[k] = 1;
}

static __always_inline u8 *put_ext(u8 *op, unsigned int v)
{
	if (v < 128) {
		*op++ = v;
	} else {
		*op++ = v | 0x80;
		*op++ = v >> 7;
	}
	return op;
}

/*
 * The token, and the pair if it needs one, of a match at distance off. Two
 * bytes are written either way; without a pair, what follows overwrites the
 * second.
 */
static __always_inline u8 *put_token(u8 *op, unsigned int off, unsigned int ll,
				     unsigned int mc)
{
	unsigned int lc = ll < 7 ? ll : 7, pair = lc << 4 | mc;
	unsigned int code = far_codes[pair], far = off > 256, fm = 0u - far;

	/* masks, not a ?: that clang may turn back into a branch */
	op[0] = ((code << 5 | ((off - 1) >> 8) << 1) & fm) |
		((lc << 5 | mc << 1 | 1) & ~fm);
	op[1] = pair;
	return op + 1 + (far & (code == 7));
}

/* Match length at a and b, whose first 8 bytes are equal; lim bytes from a. */
static __always_inline unsigned int count_more(const u8 *a, const u8 *b,
					       unsigned int lim)
{
	unsigned int k = 8;
	u64 d;

	while (likely(k + 16 <= lim)) {
		d = rd64(a + k) ^ rd64(b + k);
		if (d)
			return k + (__builtin_ctzll(d) >> 3);
		d = rd64(a + k + 8) ^ rd64(b + k + 8);
		if (d)
			return k + 8 + (__builtin_ctzll(d) >> 3);
		k += 16;
	}
	if (k + 8 <= lim) {
		d = rd64(a + k) ^ rd64(b + k);
		if (d)
			return k + (__builtin_ctzll(d) >> 3);
		k += 8;
	}
	while (k < lim && a[k] == b[k])
		k++;
	return k;
}

/* Match length at i and r < i, i <= ILIMIT; at least 4. */
static __always_inline unsigned int count(const u8 *src, unsigned int i,
					  unsigned int r)
{
	u64 d = rd64(src + i) ^ rd64(src + r);

	if (likely(d))
		return __builtin_ctzll(d) >> 3;
	return count_more(src + i, src + r, PG - i);
}

unsigned int lz4l_encode(struct lz4l_state *st, const u8 *src, u8 *dst)
{
	u16 *const tab = st->table;
	u8 *op = dst;
	unsigned int i = 1, anchor = 0, r, ml, ll, off, n, step, mc;

search:
	/* the first run: step 1, two positions per 8-byte load */
	n = 1u << (SKIP - 1);
	if (unlikely(i + (2u << (SKIP - 1)) > ILIMIT)) {
		/* both positions of the last pair must be <= ILIMIT */
		if (i >= ILIMIT) {
			step = 1;
			goto tail;
		}
		n = (ILIMIT - 1 - i) / 2 + 1;
	}
	do {
		u64 w = rd64(src + i);
		u32 v0 = w, v1 = w >> 8, h0 = hash4(v0), h1 = hash4(v1);

		r = tab[h0];
		tab[h0] = i;
		if (unlikely(rd32(src + r) == v0) && likely(r < i))
			goto found;
		r = tab[h1];
		tab[h1] = i + 1;
		if (unlikely(rd32(src + r) == v1) && likely(r < i + 1)) {
			i++;
			goto found;
		}
		i += 2;
	} while (--n);
	/* the later runs: the step grows by one per run */
	for (step = 2;; step++) {
		if (!anchor && i > GIVE_UP)
			return PG;
tail:
		n = 1u << SKIP;
		if (unlikely(i + (n - 1) * step > ILIMIT)) {
			if (i > ILIMIT)
				goto last;
			n = (ILIMIT - i) / step + 1;
		}
		do {
			u32 v = rd32(src + i), h = hash4(v);

			r = tab[h];
			tab[h] = i;
			if (unlikely(rd32(src + r) == v) && likely(r < i))
				goto found;
			i += step;
		} while (--n);
	}

found:
	if (unlikely(src[i - 1] == src[r - 1]) && i > anchor) {
		do {
			i--;
			r--;
		} while (i > anchor && r > 0 && src[i - 1] == src[r - 1]);
	}
	ml = count(src, i, r);
	ll = i - anchor;
	off = i - r;
	mc = ml - 4 < 15 ? ml - 4 : 15;
	op = put_token(op, off, ll, mc);
	if (unlikely(ll >= 7))
		op = put_ext(op, ll - 7);
	/* 8-byte copies: may write up to 8 bytes past the run */
	cp8(op, src + anchor);
	if (unlikely(ll > 8)) {
		unsigned int k;

		for (k = 8; k < ll; k += 8)
			cp8(op + k, src + anchor + k);
	}
	op += ll;
	for (;;) {
		*op++ = off - 1;
		if (unlikely(mc == 15))
			op = put_ext(op, ml - 19);
		i += ml;
		anchor = i;
		if (unlikely(i > ILIMIT))
			goto last;
		/* a match right here needs no literals and no backward extension */
		{
			u32 v = rd32(src + i), h = hash4(v);

			r = tab[h];
			tab[h] = i;
			if (rd32(src + r) != v || r >= i)
				break;
		}
		ml = count(src, i, r);
		off = i - r;
		mc = ml - 4 < 15 ? ml - 4 : 15;
		op = put_token(op, off, 0, mc);
	}
	i++;
	goto search;

last:
	ll = PG - anchor;
	if (ll < 7) {
		*op++ = ll << 5 | 1;
	} else {
		*op++ = 7 << 5 | 1;
		op = put_ext(op, ll - 7);
	}
	memcpy(op, src + anchor, ll);
	op += ll;
	return op - dst;
}

static __always_inline int get_ext(const u8 **ipp, const u8 *iend, size_t *v)
{
	const u8 *ip = *ipp;
	unsigned int b;

	if (ip >= iend)
		return -1;
	b = *ip++;
	if (b & 0x80) {
		if (ip >= iend)
			return -1;
		b = (b & 0x7f) | (unsigned int)*ip++ << 7;
	}
	*v += b;
	*ipp = ip;
	return 0;
}

/*
 * For a match at distance off < 8: after copying 4 bytes one by one, the
 * source moves on by inc32[off] for the next 4, then back by dec64[off], so
 * that from op + 8 on it is at least 8 bytes behind and 8-byte copies work.
 */
static const u8 inc32[8] = { 0, 1, 2, 1, 0, 4, 4, 4 };
static const s8 dec64[8] = { 0, 0, 0, -1, -4, 1, 2, 3 };

/* A match closer than 8 bytes, at most 18 long: writes up to op + 24. */
static __always_inline void copy_short(u8 *op, const u8 *m, size_t off,
				       size_t ml)
{
	op[0] = m[0];
	op[1] = m[1];
	op[2] = m[2];
	op[3] = m[3];
	m += inc32[off];
	__builtin_memcpy(op + 4, m, 4);
	m -= dec64[off];
	cp8(op + 8, m);
	if (ml > 16)
		cp8(op + 16, m + 8);
}

/* Any match: writes up to op + ml + 15. */
static __always_inline void copy_match(u8 *op, const u8 *m, size_t off,
				       size_t ml)
{
	u8 *const e = op + ml;

	if (off >= 16) {
		do {
			cp16(op, m);
			op += 16;
			m += 16;
		} while (op < e);
		return;
	}
	if (off < 8) {
		op[0] = m[0];
		op[1] = m[1];
		op[2] = m[2];
		op[3] = m[3];
		m += inc32[off];
		__builtin_memcpy(op + 4, m, 4);
		m -= dec64[off];
	} else {
		cp8(op, m);
		m += 8;
	}
	op += 8;
	while (op < e) {
		cp8(op, m);
		op += 8;
		m += 8;
	}
}

int lz4l_decode(const u8 *src, size_t slen, u8 *dst, size_t dlen)
{
	const u8 *ip = src, *const iend = src + slen;
	u8 *op = dst, *const oend = dst + dlen;
	/*
	 * The fast loop runs while the token is 16 bytes or more before the end
	 * of the input and op 32 bytes or more before the end of the output.
	 * A sequence whose literal length fits in its token or pair then reads
	 * fewer than 16 bytes and writes fewer than 32, with the 8- and 16-byte
	 * copies; longer literal runs and matches check their own bounds.
	 */
	const u8 *const ifast = slen > 16 ? iend - 16 : src;
	u8 *const ofast = dlen > 32 ? oend - 32 : dst;

	while (likely(ip < ifast && op < ofast)) {
		unsigned int t = *ip;
		size_t ll = t >> 5, ml = ((t >> 1) & 15) + 4, off = 0;
		const u8 *p = ip + 1;
		const u8 *m;

		if (!(t & 1)) {
			unsigned int pair = ll < 7 ? far_pairs[ll] : *p++;

			off = (size_t)(t & 0x1e) << 7;
			ll = pair >> 4;
			ml = (pair & 15) + 4;
			if (unlikely(ll > 7))
				return -EINVAL;
		}
		if (likely(ll < 7)) {
			ip = p;
			cp8(op, ip);
		} else {
			unsigned int b = *p++;

			if (b & 0x80)
				b = (b & 0x7f) | (unsigned int)*p++ << 7;
			ll += b;
			/*
			 * The run with the 16-byte copies, and what follows it,
			 * must fit in both buffers; else the careful loop
			 * decodes this sequence again.
			 */
			if (unlikely(p > ifast || ll > (size_t)(ifast - p) ||
				     ll > (size_t)(ofast - op)))
				break;
			ip = p;
			{
				u8 *d = op, *e = op + ll;
				const u8 *a = ip;

				do {
					cp16(d, a);
					d += 16;
					a += 16;
				} while (d < e);
			}
		}
		op += ll;
		ip += ll;
		off += *ip++ + 1;
		/*
		 * In integers, not pointers, so that a distance beyond dst is no
		 * undefined pointer: kernel addresses are far above any distance,
		 * so the subtraction does not wrap. One instruction fewer than
		 * comparing off with op - dst.
		 */
		m = (const u8 *)((uintptr_t)op - off);
		if (unlikely((uintptr_t)m < (uintptr_t)dst))
			return -EINVAL;
		if (likely(ml < 19)) {
			/*
			 * 24 bytes whatever the length: no branch on it. With
			 * the distance 8 or more, each 8-byte step reads bytes
			 * that are already written.
			 */
			if (likely(off >= 8)) {
				cp8(op, m);
				cp8(op + 8, m + 8);
				cp8(op + 16, m + 16);
			} else {
				copy_short(op, m, off, ml);
			}
			op += ml;
			continue;
		}
		{
			unsigned int b = *ip++;

			if (b & 0x80)
				b = (b & 0x7f) | (unsigned int)*ip++ << 7;
			ml += b;
		}
		if (unlikely(ml + 16 > (size_t)(oend - op))) {
			if (ml > (size_t)(oend - op))
				return -EINVAL;
			while (ml--)
				*op++ = *m++;
			continue;
		}
		copy_match(op, m, off, ml);
		op += ml;
	}

	/* the careful loop: every read and write checked */
	while (ip < iend) {
		unsigned int t = *ip++;
		size_t ll = t >> 5, ml = ((t >> 1) & 15) + 4, off = 0;
		const u8 *m;

		if (!(t & 1)) {
			unsigned int pair;

			if (ll < 7) {
				pair = far_pairs[ll];
			} else {
				if (ip == iend)
					return -EINVAL;
				pair = *ip++;
			}
			off = (size_t)(t & 0x1e) << 7;
			ll = pair >> 4;
			ml = (pair & 15) + 4;
			if (ll > 7)
				return -EINVAL;
		}
		if (ll == 7 && get_ext(&ip, iend, &ll))
			return -EINVAL;
		if (ll > (size_t)(iend - ip) || ll > (size_t)(oend - op))
			return -EINVAL;
		memcpy(op, ip, ll);
		op += ll;
		ip += ll;
		if (ip == iend) {
			/* the last sequence: literals only, in a near token */
			if (!(t & 1))
				return -EINVAL;
			break;
		}
		off += *ip++ + 1;
		if (ml == 19 && get_ext(&ip, iend, &ml))
			return -EINVAL;
		if (off > (size_t)(op - dst) || ml > (size_t)(oend - op))
			return -EINVAL;
		m = op - off;
		while (ml--)
			*op++ = *m++;
	}
	return op == oend ? 0 : -EINVAL;
}
