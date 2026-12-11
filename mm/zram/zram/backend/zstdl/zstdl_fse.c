// SPDX-License-Identifier: GPL-2.0
/*
 * The tANS tables of zstdl: the coder of zstd's FSE (Yann Collet), rewritten
 * for the small tables of a page.
 *
 * A table of 2^log states holds norm[s] states of each symbol s, spread by a
 * fixed step. The header of a table is its log (outside, see zstdl_seq.c)
 * and the counts: each one in the truncated binary code of the values
 * 0..remaining, where remaining is what the earlier counts left of 2^log;
 * after a zero count, 2-bit chunks give how many more zeros follow (3: three
 * and another chunk). The counts stop once nothing remains, so the last one
 * read belongs to the largest symbol.
 */

#include <linux/errno.h>

#include "zstdl_internal.h"

static __always_inline unsigned int zstdl_fse_step(unsigned int size)
{
	return (size >> 1) + (size >> 3) + 3;
}

/*
 * The table log for total symbols of which used are distinct: small tables
 * build and describe faster, and a page has a few hundred sequences.
 */
unsigned int zstdl_fse_log(unsigned int total, unsigned int used,
			   unsigned int max_log)
{
	unsigned int log = zstdl_highbit(total) - 1;
	unsigned int min = zstdl_highbit(used) + 2;

	if (log > max_log)
		log = max_log;
	if (log < min)
		log = min;
	if (log < ZSTDL_FSE_MIN_LOG)
		log = ZSTDL_FSE_MIN_LOG;
	return log;
}

/*
 * Scales count[0..max_sym] (total of them, total >= 1) to norm[], summing to
 * 2^log, each used symbol at least 1. 2^log must exceed twice the number of
 * used symbols (zstdl_fse_log() makes sure of that).
 */
int zstdl_fse_normalize(s16 *norm, unsigned int log, const u32 *count,
			unsigned int total, unsigned int max_sym)
{
	u32 size = 1u << log;
	u64 scale = ((u64)size << 32) / total;
	unsigned int s, big = 0, largest = 0;
	s32 left = size;

	for (s = 0; s <= max_sym; s++) {
		u32 freq = count[s];
		u32 n = (freq * scale + (1ULL << 31)) >> 32;

		if (!n)
			n = freq != 0;
		norm[s] = n;
		left -= n;
		if (n > largest) {
			largest = n;
			big = s;
		}
	}
	/* Adjust the largest count to absorb the rounding error. */
	if ((s32)largest + left >= (s32)(largest + 1) / 2) {
		norm[big] += left;
		return 0;
	}
	/* Take excess states back from the largest counts. */
	while (left < 0) {
		unsigned int m = 0;
		s16 best = norm[0];

		for (s = 0; s <= max_sym; s++)
			if (norm[s] > best) {
				best = norm[s];
				m = s;
			}
		if (best <= 1)
			return -EINVAL;
		norm[m] = best - 1;
		left++;
	}
	return 0;
}

/* log2(n) in 1/16 bits for n in 16..31 */
static const u8 zstdl_log2_frac[16] = {
	0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 13, 14, 15,
};

static __always_inline unsigned int zstdl_log2_16(u32 n)
{
	// clang-format off: a log table, 13 entries a row
	static const u8 small[] = {
		0, 0, 16, 25, 32, 37, 41, 45, 48, 51, 53, 55, 57,
		59, 61, 62, 64, 65, 67, 68, 69, 70, 71, 72, 73, 74,
		75, 76, 77, 77, 78, 79, 80, 80, 81, 81, 83, 83, 84,
		84, 85, 85, 86, 86, 87, 87, 88, 88, 89, 89, 90, 90,
		91, 91, 92, 92, 93, 93, 93, 93, 94, 94, 95, 95, 96,
	};
	// clang-format on
	unsigned int h = zstdl_highbit(n);
	u32 m = h >= 4 ? n >> (h - 4) : n << (4 - h);

	if (n < sizeof(small))
		return small[n];
	return (h << 4) + zstdl_log2_frac[m & 15];
}

/* the bits of count[] coded with norm[], in 1/16 bits, without the header */
size_t zstdl_fse_cost(const s16 *norm, unsigned int log, const u32 *count,
		      unsigned int max_sym)
{
	size_t cost = 0;
	unsigned int s;

	/* a zero count adds nothing; its log is taken of 1, not of 0 */
	for (s = 0; s <= max_sym; s++)
		cost += count[s] * ((log << 4) -
				    zstdl_log2_16((u32)norm[s] | !count[s]));
	return cost;
}

/* the value v in 0..max, in the truncated binary code of max + 1 values */
static __always_inline void zstdl_write_trunc(struct zstdl_bw *w, u32 v,
					      u32 max)
{
	unsigned int k = zstdl_highbit(max + 1);
	u32 u = (2u << k) - (max + 1);

	if (v < u) {
		zstdl_bw_add(w, v, k);
	} else {
		u32 t = v - u;

		zstdl_bw_add(w, (u + (t >> 1)) | ((t & 1) << k), k + 1);
	}
}

static __always_inline u32 zstdl_read_trunc(u64 look, u32 max, unsigned int *nb)
{
	unsigned int k = zstdl_highbit(max + 1);
	u32 u = (2u << k) - (max + 1);
	u32 y;

	y = (u32)look & ((1u << k) - 1);
	if (y >= u) {
		y = 2 * y - u + ((look >> k) & 1);
		k++;
	}
	*nb = k;
	return y;
}

void zstdl_fse_write_norm(struct zstdl_bw *w, const s16 *norm, unsigned int log,
			  unsigned int max_sym)
{
	u32 remaining = 1u << log;
	unsigned int s = 0;

	while (remaining) {
		u32 count = norm[s++];

		zstdl_write_trunc(w, count, remaining);
		remaining -= count;
		if (!count) {
			unsigned int run = 0;
			unsigned int bits;

			while (s + run <= max_sym && !norm[s + run])
				run++;
			s += run;
			bits = 2 * (run / 3);
			if (w->n + bits + 2 > 63)
				zstdl_bw_flush(w);
			/* Each full group contributes two low one bits. */
			zstdl_bw_add(w, ((u64)(run % 3 + 1) << bits) - 1,
				     bits + 2);
		}
		if (w->n >= 48)
			zstdl_bw_flush(w);
	}
	zstdl_bw_flush(w);
}

/*
 * Reads counts written by zstdl_fse_write_norm() for an alphabet of that many
 * symbols; a truncated header sets r->overrun and fails.
 */
int zstdl_fse_read_norm(struct zstdl_fr *r, s16 *norm, unsigned int log,
			unsigned int *max_sym, unsigned int alphabet)
{
	u32 remaining = 1u << log;
	unsigned int s = 0;

	if (r->overrun)
		return -EINVAL;
	while (remaining) {
		unsigned int nb;
		u32 v;

		if (s >= alphabet)
			return -EINVAL;
		zstdl_fr_fill(r, log + 1);
		v = zstdl_read_trunc(r->c, remaining, &nb);
		if (unlikely(r->n < nb))
			return -EINVAL;
		r->c >>= nb;
		r->n -= nb;
		norm[s] = v;
		remaining -= v;
		if (!v) {
			for (;;) {
				u32 chunk = zstdl_fr_read(r, 2), i;

				if (s + chunk >= alphabet || r->overrun)
					return -EINVAL;
				for (i = 0; i < chunk; i++)
					norm[++s] = 0;
				if (chunk != 3)
					break;
			}
		}
		s++;
	}
	*max_sym = s - 1;
	return 0;
}

/*
 * The spread puts the norm[s] states of each symbol in turn at positions
 * a fixed step apart: the i-th one, counting all symbols, at i * step mod
 * 2^log. zstdl_fse_lay() writes the symbols in that order of i, and state u
 * holds lin[u * step^-1 mod 2^log]: step is odd, so it has an inverse.
 * lin[] takes 2^log + 8 bytes.
 */
void zstdl_fse_lay(u8 *lin, const s16 *norm, unsigned int max_sym)
{
	unsigned int s;
	u32 pos = 0;

	for (s = 0; s <= max_sym; s++) {
		u64 v = s * 0x0101010101010101ULL;
		u32 n = norm[s], i;

		for (i = 0; i < n; i += 8)
			put_unaligned_le64(v, lin + pos + i);
		pos += n;
	}
}

u32 zstdl_fse_inv_step(unsigned int log)
{
	/* (size / 2 + size / 8 + 3)^-1 mod size, size = 2^5 .. 2^9 */
	static const u16 inv[ZSTDL_FSE_MAX_LOG - ZSTDL_FSE_MIN_LOG + 1] = {
		7, 3, 91, 11, 363,
	};

	return inv[log - ZSTDL_FSE_MIN_LOG];
}

/* Prefix masks of positions visited by the spread step for small tables. */
static const u64 zstdl_fse_prefix32[] = {
	0x0000000000000000ULL, 0x0000000000000001ULL, 0x0000000000800001ULL,
	0x0000000000804001ULL, 0x0000000000804021ULL, 0x0000000010804021ULL,
	0x0000000010884021ULL, 0x0000000010884421ULL, 0x0000000010884423ULL,
	0x0000000011884423ULL, 0x000000001188c423ULL, 0x000000001188c463ULL,
	0x000000003188c463ULL, 0x000000003198c463ULL, 0x000000003198cc63ULL,
	0x000000003198cc67ULL, 0x000000003398cc67ULL, 0x000000003399cc67ULL,
	0x000000003399cce7ULL, 0x000000007399cce7ULL, 0x0000000073b9cce7ULL,
	0x0000000073b9dce7ULL, 0x0000000073b9dcefULL, 0x0000000077b9dcefULL,
	0x0000000077bbdcefULL, 0x0000000077bbddefULL, 0x00000000f7bbddefULL,
	0x00000000f7fbddefULL, 0x00000000f7fbfdefULL, 0x00000000f7fbfdffULL,
	0x00000000fffbfdffULL, 0x00000000fffffdffULL, 0x00000000ffffffffULL,
};

static const u64 zstdl_fse_prefix64[] = {
	0x0000000000000000ULL, 0x0000000000000001ULL, 0x0000080000000001ULL,
	0x0000080000400001ULL, 0x0000080000400003ULL, 0x0000180000400003ULL,
	0x0000180000c00003ULL, 0x0000180000c00007ULL, 0x0000380000c00007ULL,
	0x0000380001c00007ULL, 0x0000380001c0000fULL, 0x0000780001c0000fULL,
	0x0000780003c0000fULL, 0x0000780003c0001fULL, 0x0000f80003c0001fULL,
	0x0000f80007c0001fULL, 0x0000f80007c0003fULL, 0x0001f80007c0003fULL,
	0x0001f8000fc0003fULL, 0x0001f8000fc0007fULL, 0x0003f8000fc0007fULL,
	0x0003f8001fc0007fULL, 0x0003f8001fc000ffULL, 0x0007f8001fc000ffULL,
	0x0007f8003fc000ffULL, 0x0007f8003fc001ffULL, 0x000ff8003fc001ffULL,
	0x000ff8007fc001ffULL, 0x000ff8007fc003ffULL, 0x001ff8007fc003ffULL,
	0x001ff800ffc003ffULL, 0x001ff800ffc007ffULL, 0x003ff800ffc007ffULL,
	0x003ff801ffc007ffULL, 0x003ff801ffc00fffULL, 0x007ff801ffc00fffULL,
	0x007ff803ffc00fffULL, 0x007ff803ffc01fffULL, 0x00fff803ffc01fffULL,
	0x00fff807ffc01fffULL, 0x00fff807ffc03fffULL, 0x01fff807ffc03fffULL,
	0x01fff80fffc03fffULL, 0x01fff80fffc07fffULL, 0x03fff80fffc07fffULL,
	0x03fff81fffc07fffULL, 0x03fff81fffc0ffffULL, 0x07fff81fffc0ffffULL,
	0x07fff83fffc0ffffULL, 0x07fff83fffc1ffffULL, 0x0ffff83fffc1ffffULL,
	0x0ffff87fffc1ffffULL, 0x0ffff87fffc3ffffULL, 0x1ffff87fffc3ffffULL,
	0x1ffff8ffffc3ffffULL, 0x1ffff8ffffc7ffffULL, 0x3ffff8ffffc7ffffULL,
	0x3ffff9ffffc7ffffULL, 0x3ffff9ffffcfffffULL, 0x7ffff9ffffcfffffULL,
	0x7ffffbffffcfffffULL, 0x7ffffbffffdfffffULL, 0xfffffbffffdfffffULL,
	0xffffffffffdfffffULL, 0xffffffffffffffffULL,
};

void zstdl_fse_build_ctable(struct zstdl_fse_ctable *ct, const s16 *norm,
			    unsigned int log, unsigned int max_sym)
{
	u32 size = 1u << log, mask = size - 1;
	u32 step = zstdl_fse_step(size), inv = step * (2 - step * step);
	const u64 *prefix = log == 5 ? zstdl_fse_prefix32 :
			    log == 6 ? zstdl_fse_prefix64 :
				       NULL;
	/* Encoder logs are at most 8. The upper states hold spread scratch. */
	u8 *lin = (u8 *)(ct->state + (1 << ZSTDL_SEQ_TABLE_MAX_LOG));
	u16 cumul[ZSTDL_MAX_CODES + 1];
	unsigned int s, u, i = 0;
	s32 total = 0;

	/* An odd step is its own inverse mod 8. Two refinements suffice. */
	inv = (inv * (2 - step * inv)) & mask;
	ct->log = log;
	for (s = 0; s <= max_sym; s++) {
		u32 n = norm[s];
		u64 repeated = s * 0x0101010101010101ULL;
		u32 pos, delta_bits;

		if (!n)
			continue;
		if (prefix) {
			u64 positions = prefix[total + n] ^ prefix[total];
			u16 *state = ct->state + total;

			do {
				*state++ = size + __builtin_ctzll(positions);
				positions &= positions - 1;
			} while (positions);
		} else {
			cumul[s] = total;
			for (pos = 0; pos < n; pos += 8)
				put_unaligned_le64(repeated, lin + total + pos);
		}

		if (n == 1) {
			delta_bits = (log << 16) - size;
		} else {
			u32 max_bits = log - zstdl_highbit(n - 1);
			u32 min_state_plus = n << max_bits;

			delta_bits = (max_bits << 16) - min_state_plus;
		}
		ct->sym[s] = (delta_bits << 12) | ((total - n) & 4095);
		total += n;
	}
	if (prefix)
		return;
	for (u = size; u < 2 * size; u += 4) {
		unsigned int s0 = lin[i], s1 = lin[(i + inv) & mask];
		unsigned int s2 = lin[(i + 2 * inv) & mask],
			     s3 = lin[(i + 3 * inv) & mask];

		ct->state[cumul[s0]++] = u;
		ct->state[cumul[s1]++] = u + 1;
		ct->state[cumul[s2]++] = u + 2;
		ct->state[cumul[s3]++] = u + 3;
		i = (i + 4 * inv) & mask;
	}
}

/* The 2^log entries of the Huffman weight decoder (log 5 or 6). */
void zstdl_fse_build_dtable(u32 *dt, const s16 *norm, unsigned int log,
			    unsigned int max_sym)
{
	u32 size = 1u << log, mask = size - 1, inv = zstdl_fse_inv_step(log);
	u8 lin[(1 << 6) + 8];
	u16 next[ZSTDL_MAX_CODES];
	unsigned int s, u, index = 0;

	memcpy(next, norm, (max_sym + 1) * sizeof(*next));
	zstdl_fse_lay(lin, norm, max_sym);
	/* Assign each symbol's next states in table order. */
	for (u = 0; u < size; u++) {
		u32 ns, nb;

		s = lin[index];
		index = (index + inv) & mask;
		ns = next[s]++;
		nb = log - zstdl_highbit(ns);
		dt[u] = s | ((ns << nb) - size) << ZSTDL_FSE_DSTATE_SHIFT |
			nb << ZSTDL_FSE_DBITS_SHIFT;
	}
}
