// SPDX-License-Identifier: GPL-2.0
/*
 * The Huffman literals of zstdl.
 *
 * Codes are canonical and at most ZSTDL_HUF_MAX_BITS long. As in zstd, a
 * table is given by the weights of the symbols: log + 1 - length for a used
 * symbol and 0 for the others, log being the longest length. Its
 * description:
 *   byte: the largest symbol m, at least 1; its weight is left out, as the
 *     others give it (the code is complete);
 *   byte: 0, then the weights of symbols 0..m-1 in 4 bits each (an even
 *     symbol in the low half of its byte);
 *     or n, then a tANS header of those weights (1 bit for log 5 or 6, the
 *     counts as in zstdl_fse.c, to a byte) and their backward stream of n
 *     bytes, read in symbol order.
 *
 * The streams are forward, most significant bit first, so the decoder looks
 * up the next code in the top bits of a big-endian word. Each one ends at a
 * byte, the last where its literals do, so the size of the section is not
 * written. Four streams take a quarter of the literals each, rounded up, and
 * the last one the rest; the sizes of the first three come before them: 4
 * bits k, then each size in k bits, to a byte.
 */

#include <linux/errno.h>

#include "zstdl_internal.h"

/* the counting sort keys: counts from this one on share the top bucket */
#define ZSTDL_HUF_BUCKETS 64

/*
 * The used symbols of count[0..max_sym] in increasing count, as
 * count << 8 | symbol. Returns how many there are.
 */
static unsigned int zstdl_huf_sort(u32 *sorted, u32 *entries, u8 *list,
				   const u32 *count, unsigned int max_sym)
{
	u16 start[ZSTDL_HUF_BUCKETS];
	unsigned int s, b, n = 0, top, i, sum = 0;

	memset(start, 0, sizeof(start));
	for (s = 0; s <= max_sym; s++) {
		u32 c = count[s];

		entries[n] = c << 8 | s;
		n += c != 0;
		start[c < ZSTDL_HUF_BUCKETS ? c : ZSTDL_HUF_BUCKETS - 1]++;
	}
	for (b = 1; b < ZSTDL_HUF_BUCKETS; b++) {
		unsigned int t = start[b];

		start[b] = sum;
		sum += t;
	}
	top = start[ZSTDL_HUF_BUCKETS - 1];
	for (i = 0; i < n; i++) {
		u32 entry = entries[i];
		u32 c = entry >> 8;

		b = c < ZSTDL_HUF_BUCKETS ? c : ZSTDL_HUF_BUCKETS - 1;
		sorted[start[b]++] = entry;
		list[i] = entry;
	}
	/* the few large counts */
	for (i = top + 1; i < n; i++) {
		u32 v = sorted[i];
		unsigned int j = i;

		while (j > top && sorted[j - 1] > v) {
			sorted[j] = sorted[j - 1];
			j--;
		}
		sorted[j] = v;
	}
	return n;
}

/*
 * Code lengths of minimum redundancy for the increasing weights a[0..n-1],
 * n >= 2, using the algorithm of Moffat and Katajainen ("In-place
 * calculation of minimum-redundancy codes", 1995). a[n] is a sentinel.
 */
static unsigned int zstdl_huf_lengths(u32 *a, int n, u32 *nb, u8 *nodes)
{
	int root, leaf, next, depth;
	unsigned int deepest = 0;
	unsigned int excess = 0;

	memset(nodes, 0, 256);
	/* first pass, left to right: the weights of the internal nodes */
	a[n] = ~0u;
	a[0] += a[1];
	root = 0;
	leaf = 2;
	for (next = 1; next < n - 1; next++) {
		u32 weight;

		if (a[root] < a[leaf]) {
			weight = a[root];
			a[root++] = next;
		} else {
			weight = a[leaf++];
		}
		if (root < next && a[root] < a[leaf]) {
			weight += a[root];
			a[root++] = next;
		} else {
			weight += a[leaf++];
		}
		a[next] = weight;
	}
	/* second pass, right to left: the depths of the internal nodes */
	a[n - 2] = 0;
	nodes[0] = 1;
	for (next = n - 3; next >= 0; next--) {
		deepest = a[a[next]] + 1;
		a[next] = deepest;
		nodes[deepest]++;
	}
	/* The remaining children at each depth are leaves. */
	for (depth = 1; depth <= (int)deepest + 1; depth++) {
		unsigned int leaves = 2 * nodes[depth - 1] - nodes[depth];

		if (depth <= ZSTDL_HUF_MAX_BITS)
			nb[depth] = leaves;
		else
			excess += leaves;
	}
	nb[ZSTDL_HUF_MAX_BITS] += excess;
	return deepest + 1;
}

/*
 * Lengths over ZSTDL_HUF_MAX_BITS become that, and each step then moves a
 * leaf one level down with one of the longest as its sibling, which takes
 * 2^-ZSTDL_HUF_MAX_BITS off the Kraft sum, until it is 1 again (as zlib
 * does). The shortest codes stay with the largest counts.
 */
static void zstdl_huf_limit(u32 *nb)
{
	u32 kraft = 0;
	unsigned int l;

	for (l = 1; l <= ZSTDL_HUF_MAX_BITS; l++)
		kraft += nb[l] << (ZSTDL_HUF_MAX_BITS - l);
	while (kraft > 1u << ZSTDL_HUF_MAX_BITS) {
		u32 excess = kraft - (1u << ZSTDL_HUF_MAX_BITS);
		u32 moves = nb[ZSTDL_HUF_MAX_BITS - 1];

		if (moves) {
			if (moves > excess)
				moves = excess;
			nb[ZSTDL_HUF_MAX_BITS - 1] -= moves;
			nb[ZSTDL_HUF_MAX_BITS] += moves;
			kraft -= moves;
		} else {
			l = ZSTDL_HUF_MAX_BITS - 2;
			while (!nb[l])
				l--;
			nb[l]--;
			nb[l + 1] += 2;
			nb[ZSTDL_HUF_MAX_BITS]--;
			kraft--;
		}
	}
}

/*
 * The code of count[0..max_sym]: at least two used symbols, the last one
 * used. Leaves the weights in wk->weight[]. Returns the bits of the literals.
 *
 * The codes are canonical: the longest first, each length in increasing
 * symbol order, as the decoder builds them from the weights.
 */
size_t zstdl_huf_build(struct zstdl_huf_ctable *ct, struct zstdl_huf_wksp *wk,
		       const u32 *count, unsigned int max_sym)
{
	unsigned int n =
		zstdl_huf_sort(wk->sorted, wk->a, wk->list, count, max_sym);
	u32 next[ZSTDL_HUF_WEIGHTS] = {}, pos = 0;
	u32 code[ZSTDL_HUF_WEIGHTS];
	unsigned int i, s, w, log;
	size_t bits = 0;

	for (i = 0; i < n; i++)
		wk->a[i] = wk->sorted[i] >> 8;
	log = zstdl_huf_lengths(wk->a, n, next, wk->weight);
	if (log > ZSTDL_HUF_MAX_BITS) {
		zstdl_huf_limit(next);
		log = ZSTDL_HUF_MAX_BITS;
	}

	memset(wk->weight, 0, max_sym + 1);
	memset(wk->weight_count, 0, sizeof(wk->weight_count));
	wk->weight_count[0] = max_sym + 1 - n;
	i = 0;
	for (w = 1; w <= log; w++) {
		u32 k = next[log + 1 - w];
		u32 length = log + 1 - w, sum = 0;
		unsigned int stop = i + k;

		wk->weight_count[w] = k;
		while (i < stop) {
			u32 symbol = wk->sorted[i++];

			wk->weight[symbol & 0xff] = w;
			sum += symbol >> 8;
		}
		bits += (size_t)sum * length;
		code[w] = ((pos >> (w - 1)) << 4) | length;
		pos += k << (w - 1);
	}
	for (i = 0; i < n; i++) {
		s = wk->list[i];
		w = wk->weight[s];
		ct->entry[s] = code[w];
		code[w] += 16;
	}
	return bits;
}

/* the weights in 4 bits each */
static size_t zstdl_huf_write_raw(u8 *dst, u8 *end, const u8 *weight,
				  unsigned int max_sym)
{
	size_t size = 2 + (max_sym + 1) / 2;
	unsigned int s;

	if (end - dst < size)
		return 0;
	dst[0] = max_sym;
	dst[1] = 0;
	for (s = 0; s + 1 < max_sym; s += 2)
		dst[2 + s / 2] = weight[s] | weight[s + 1] << 4;
	if (s < max_sym)
		dst[2 + s / 2] = weight[s];
	return size;
}

size_t zstdl_huf_write_table(u8 *dst, u8 *end, struct zstdl_huf_wksp *wk,
			     unsigned int max_sym)
{
	const u8 *weight = wk->weight;
	u32 count[ZSTDL_HUF_WEIGHTS];
	s16 norm[ZSTDL_HUF_WEIGHTS];
	unsigned int s, w, max_w = 0, used = 0, log;
	size_t raw = 2 + (max_sym + 1) / 2;
	struct zstdl_fse_cstate st;
	struct zstdl_bw bw;
	size_t hsize, ssize;

	/* tANS does not pay below about this many weights */
	if (max_sym < 24)
		return zstdl_huf_write_raw(dst, end, weight, max_sym);

	memcpy(count, wk->weight_count, sizeof(count));
	count[weight[max_sym]]--;
	for (w = 0; w < ZSTDL_HUF_WEIGHTS; w++) {
		if (count[w]) {
			used++;
			max_w = w;
		}
	}
	if (used < 2)
		return zstdl_huf_write_raw(dst, end, weight, max_sym);
	log = zstdl_fse_log(max_sym, used, 6);
	if (zstdl_fse_normalize(norm, log, count, max_sym, max_w))
		return zstdl_huf_write_raw(dst, end, weight, max_sym);
	if (end - dst < raw)
		return 0;

	dst[0] = max_sym;
	zstdl_bw_init(&bw, dst + 2, end);
	zstdl_bw_add(&bw, log - 5, 1);
	zstdl_fse_write_norm(&bw, norm, log, max_w);
	hsize = zstdl_bw_close_forward(&bw);
	if (!hsize)
		return zstdl_huf_write_raw(dst, end, weight, max_sym);

	zstdl_fse_build_ctable(&wk->fse, norm, log, max_w);
	zstdl_bw_init(&bw, dst + 2 + hsize, end);
	zstdl_fse_cinit(&st, &wk->fse, weight[max_sym - 1]);
	s = max_sym - 1;
	while (s >= 8) {
		zstdl_fse_encode(&bw, &st, weight[s - 1]);
		zstdl_fse_encode(&bw, &st, weight[s - 2]);
		zstdl_fse_encode(&bw, &st, weight[s - 3]);
		zstdl_fse_encode(&bw, &st, weight[s - 4]);
		zstdl_fse_encode(&bw, &st, weight[s - 5]);
		zstdl_fse_encode(&bw, &st, weight[s - 6]);
		zstdl_fse_encode(&bw, &st, weight[s - 7]);
		zstdl_fse_encode(&bw, &st, weight[s - 8]);
		s -= 8;
		zstdl_bw_flush(&bw);
	}
	if (s) {
		while (s)
			zstdl_fse_encode(&bw, &st, weight[--s]);
		zstdl_bw_flush(&bw);
	}
	zstdl_fse_cflush(&bw, &st);
	ssize = zstdl_bw_close_backward(&bw);
	if (!ssize || ssize > 255 || 2 + hsize + ssize >= raw)
		return zstdl_huf_write_raw(dst, end, weight, max_sym);
	dst[1] = ssize;
	return 2 + hsize + ssize;
}

/* forward writer, most significant bit first */
struct zstdl_hw {
	u64 acc;
	unsigned int n;
	u8 *p;
	u8 *limit; /* end - 8 */
};

/* n + nb <= 64 */
static __always_inline void zstdl_hw_add(struct zstdl_hw *w, u32 entry)
{
	unsigned int nb = entry & 15;

	w->acc = (w->acc << nb) | (entry >> 4);
	w->n += nb;
}

/* n <= 63 */
static __always_inline void zstdl_hw_flush(struct zstdl_hw *w)
{
	unsigned int bytes = w->n >> 3;

	put_unaligned_be64(w->acc << ((-w->n) & 63), w->p);
	w->p += bytes;
	w->n &= 7;
}

/* one stream; returns its size, 0 when it does not fit */
static size_t zstdl_huf_encode1(u8 *dst, u8 *end, const u8 *src, size_t n,
				const struct zstdl_huf_ctable *ct)
{
	struct zstdl_hw w = { .p = dst };
	const size_t group = 6 * ZSTDL_HUF_MAX_BITS <= 56 ? 6 : 4;
	size_t i = 0;

	if (end - dst < 8)
		return 0;
	w.limit = end - 8;
	for (; i + group <= n; i += group) {
		zstdl_hw_add(&w, ct->entry[src[i]]);
		zstdl_hw_add(&w, ct->entry[src[i + 1]]);
		zstdl_hw_add(&w, ct->entry[src[i + 2]]);
		zstdl_hw_add(&w, ct->entry[src[i + 3]]);
		if (group == 6) {
			zstdl_hw_add(&w, ct->entry[src[i + 4]]);
			zstdl_hw_add(&w, ct->entry[src[i + 5]]);
		}
		if (unlikely(w.p > w.limit))
			return 0;
		zstdl_hw_flush(&w);
	}
	for (; i < n; i++)
		zstdl_hw_add(&w, ct->entry[src[i]]);
	if (unlikely(w.p > w.limit))
		return 0;
	zstdl_hw_flush(&w);
	return w.p - dst + (w.n > 0);
}

/* the most bytes before the streams: k and three sizes of 15 bits */
#define ZSTDL_HUF4_HDR 7

size_t zstdl_huf_encode(u8 *dst, u8 *end, const u8 *src, size_t n,
			const struct zstdl_huf_ctable *ct, bool four)
{
	size_t seg = (n + 3) / 4, size[3], total = 0, k;
	struct zstdl_bw bw;
	u8 hdr[16], *p;
	int i;

	if (!four)
		return zstdl_huf_encode1(dst, end, src, n, ct);
	if (end - dst < ZSTDL_HUF4_HDR)
		return 0;
	p = dst + ZSTDL_HUF4_HDR;
	for (i = 0; i < 4; i++) {
		size_t len = i < 3 ? seg : n - 3 * seg;
		size_t sz = zstdl_huf_encode1(p, end, src + i * seg, len, ct);

		if (!sz)
			return 0;
		if (i < 3)
			size[i] = sz;
		p += sz;
		total += sz;
	}
	k = zstdl_highbit(size[0] | size[1] | size[2]) + 1;
	zstdl_bw_init(&bw, hdr, hdr + sizeof(hdr));
	zstdl_bw_add(&bw, k, 4);
	for (i = 0; i < 3; i++)
		zstdl_bw_add(&bw, size[i], k);
	k = zstdl_bw_close_forward(&bw);
	memmove(dst + k, dst + ZSTDL_HUF4_HDR, total);
	memcpy(dst, hdr, k);
	return k + total;
}

static __always_inline unsigned int zstdl_huf_read_weight(struct zstdl_br *br,
							  const u32 *fse,
							  unsigned int state,
							  u8 *weight, u32 *rank)
{
	u32 entry = fse[state];
	unsigned int symbol = (u8)entry;

	*weight = symbol;
	rank[symbol]++;
	return (u16)(entry >> ZSTDL_FSE_DSTATE_SHIFT) +
	       zstdl_br_read(br, entry >> ZSTDL_FSE_DBITS_SHIFT);
}

int zstdl_huf_read_table(struct zstdl_huf_dtable *dt, const u8 *src,
			 size_t size, size_t *pos)
{
	u8 weight[256];
	u32 rank[ZSTDL_HUF_WEIGHTS] = { 0 };
	u32 total = 0, rest;
	size_t p = *pos;
	unsigned int max_sym, s, w, log;

	if (size - p < 2)
		return -EINVAL;
	max_sym = src[p];
	if (!max_sym)
		return -EINVAL;
	if (!src[p + 1]) {
		size_t len = (max_sym + 1) / 2;

		p += 2;
		if (size - p < len)
			return -EINVAL;
		for (s = 0; s < max_sym; s++) {
			w = src[p + s / 2] >> (s & 1 ? 4 : 0) & 15;
			if (w >= ZSTDL_HUF_WEIGHTS)
				return -EINVAL;
			weight[s] = w;
			rank[w]++;
		}
		p += len;
	} else {
		size_t ssize = src[p + 1];
		u32 fse[1 << 6];
		struct zstdl_fr fr;
		struct zstdl_br br;
		unsigned int max_w;
		s16 norm[ZSTDL_HUF_WEIGHTS];
		u8 tail[8];
		u32 state;

		p += 2;
		zstdl_fr_init(&fr, src + p, src + size);
		log = 5 + zstdl_fr_read(&fr, 1);
		if (zstdl_fse_read_norm(&fr, norm, log, &max_w,
					ZSTDL_HUF_WEIGHTS))
			return -EINVAL;
		zstdl_fse_build_dtable(fse, norm, log, max_w);
		p = zstdl_fr_pos(&fr) - src;
		if (size - p < ssize ||
		    !zstdl_br_init(&br, src + p, ssize, tail))
			return -EINVAL;
		state = zstdl_br_read(&br, log);
		/* The final weight has no state update. */
		for (s = 0; s + 4 < max_sym; s += 4) {
			if (br.used > 64 - 4 * 6)
				zstdl_br_reload(&br);
			state = zstdl_huf_read_weight(&br, fse, state,
						      weight + s, rank);
			state = zstdl_huf_read_weight(&br, fse, state,
						      weight + s + 1, rank);
			state = zstdl_huf_read_weight(&br, fse, state,
						      weight + s + 2, rank);
			state = zstdl_huf_read_weight(&br, fse, state,
						      weight + s + 3, rank);
		}
		for (; s + 1 < max_sym; s++) {
			if (br.used > 64 - 6)
				zstdl_br_reload(&br);
			state = zstdl_huf_read_weight(&br, fse, state,
						      weight + s, rank);
		}
		weight[s] = (u8)fse[state];
		rank[weight[s]]++;
		if (!zstdl_br_done(&br))
			return -EINVAL;
		p += ssize;
	}

	/* the last weight makes the total a power of 2 */
	for (w = 1; w < ZSTDL_HUF_WEIGHTS; w++)
		total += rank[w] << (w - 1);
	if (!total)
		return -EINVAL;
	log = zstdl_highbit(total) + 1;
	if (log > ZSTDL_HUF_MAX_BITS)
		return -EINVAL;
	rest = (1u << log) - total;
	if (rest & (rest - 1))
		return -EINVAL;
	w = zstdl_highbit(rest) + 1;
	weight[max_sym] = w;
	rank[w]++;

	/* the codes as zstdl_huf_codes() makes them */
	{
		u32 pos = 0;

		for (w = 1; w <= log; w++) {
			u32 n = rank[w];

			rank[w] = pos;
			pos += n << (w - 1);
		}
	}
	dt->log = log;
	for (s = 0; s <= max_sym; s++) {
		u16 entry;
		u32 start, len, i;

		w = weight[s];
		if (!w)
			continue;
		entry = s | (log + 1 - w) << 8;
		start = rank[w];
		len = 1u << (w - 1);
		rank[w] += len;
		if (len == 1) {
			dt->e[start] = entry;
		} else if (len == 2) {
			u32 pair = entry * 0x00010001U;

			memcpy(&dt->e[start], &pair, sizeof(pair));
		} else {
			u64 v = entry * 0x0001000100010001ULL;

			for (i = 0; i < len; i += 4)
				memcpy(&dt->e[start + i], &v, 8);
		}
	}
	*pos = p;
	return 0;
}

/* forward reader, most significant bit first, within [src, src + size) */
struct zstdl_hr {
	size_t pos;
	unsigned int used; /* bits of c consumed */
	u64 c; /* the 8 bytes from pos, big-endian */
};

static __always_inline void zstdl_hr_decode6(u8 *op, u64 window,
					     unsigned int *used,
					     const u16 *entries,
					     unsigned int shift)
{
	unsigned int idx;

	for (idx = 0; idx < 6; idx++) {
		u16 entry = entries[(window << *used) >> shift];

		*used += entry >> 8;
		op[idx] = entry;
	}
}

static noinline u64 zstdl_hr_load_tail(const u8 *src, size_t size, size_t pos)
{
	u64 v = 0;
	unsigned int i;

	for (i = 0; i < 8; i++)
		v = v << 8 | (pos + i < size ? src[pos + i] : 0);
	return v;
}

static __always_inline void zstdl_hr_refill(struct zstdl_hr *r, const u8 *src,
					    size_t size)
{
	r->pos += r->used >> 3;
	r->used &= 7;
	if (likely(r->pos + 8 <= size))
		r->c = get_unaligned_be64(src + r->pos);
	else
		r->c = zstdl_hr_load_tail(src, size, r->pos);
}

static __always_inline u8 zstdl_hr_decode(struct zstdl_hr *r, const u16 *e,
					  unsigned int log)
{
	u16 entry = e[(r->c << r->used) >> (64 - log)];

	r->used += entry >> 8;
	return entry;
}

/* the bytes from the start of the stream to its end */
static __always_inline size_t zstdl_hr_end(const struct zstdl_hr *r)
{
	return r->pos + (r->used + 7) / 8;
}

static void zstdl_huf_decode_stream(u8 *op, u8 *oend, struct zstdl_hr *r,
				    const u8 *src, size_t size,
				    const struct zstdl_huf_dtable *dt)
{
	const unsigned int log = dt->log;
	const u16 *entries = dt->e;

	/* Six 9-bit codes fit even when the first byte is partly consumed. */
	while (ZSTDL_HUF_MAX_BITS <= 9 && oend - op >= 6) {
		r->pos += r->used >> 3;
		r->used &= 7;
		if (unlikely(r->pos + 8 > size))
			break;
		r->c = get_unaligned_be64(src + r->pos);
		op[0] = zstdl_hr_decode(r, entries, log);
		op[1] = zstdl_hr_decode(r, entries, log);
		op[2] = zstdl_hr_decode(r, entries, log);
		op[3] = zstdl_hr_decode(r, entries, log);
		op[4] = zstdl_hr_decode(r, entries, log);
		op[5] = zstdl_hr_decode(r, entries, log);
		op += 6;
	}

	while (op < oend) {
		const unsigned int batch = ZSTDL_HUF_MAX_BITS <= 9 ? 5 : 4;
		unsigned int i, k = oend - op < batch ? oend - op : batch;

		zstdl_hr_refill(r, src, size);
		for (i = 0; i < k; i++)
			*op++ = zstdl_hr_decode(r, dt->e, log);
	}
}

static void zstdl_huf_decode_four(u8 *dst, size_t count, size_t seg,
				  const u8 *src, const size_t *end,
				  struct zstdl_hr *r,
				  const struct zstdl_huf_dtable *dt)
{
	const unsigned int shift = 64 - dt->log;
	const u16 *entries = dt->e;
	size_t limit0 = end[0] - 8, limit1 = end[1] - 8;
	size_t limit2 = end[2] - 8, limit3 = end[3] - 8;
	size_t pos0 = r[0].pos, pos1 = r[1].pos, pos2 = r[2].pos,
	       pos3 = r[3].pos;
	unsigned int used0 = 0, used1 = 0, used2 = 0, used3 = 0;
	size_t done = 0;
	unsigned int stream;

	/* Each group fits in its stream's input window and output segment. */
	while (ZSTDL_HUF_MAX_BITS <= 9 && end[0] >= 8 &&
	       count - 3 * seg - done >= 6) {
		size_t next0 = pos0 + (used0 >> 3), next1 = pos1 + (used1 >> 3);
		size_t next2 = pos2 + (used2 >> 3), next3 = pos3 + (used3 >> 3);
		u64 window0, window1, window2, window3;

		if (next0 > limit0 || next1 > limit1 || next2 > limit2 ||
		    next3 > limit3)
			break;
		pos0 = next0;
		pos1 = next1;
		pos2 = next2;
		pos3 = next3;
		used0 &= 7;
		used1 &= 7;
		used2 &= 7;
		used3 &= 7;
		window0 = get_unaligned_be64(src + pos0);
		window1 = get_unaligned_be64(src + pos1);
		window2 = get_unaligned_be64(src + pos2);
		window3 = get_unaligned_be64(src + pos3);
		zstdl_hr_decode6(dst + done, window0, &used0, entries, shift);
		zstdl_hr_decode6(dst + seg + done, window1, &used1, entries,
				 shift);
		zstdl_hr_decode6(dst + 2 * seg + done, window2, &used2, entries,
				 shift);
		zstdl_hr_decode6(dst + 3 * seg + done, window3, &used3, entries,
				 shift);
		done += 6;
	}
	r[0] = (struct zstdl_hr){ .pos = pos0, .used = used0 };
	r[1] = (struct zstdl_hr){ .pos = pos1, .used = used1 };
	r[2] = (struct zstdl_hr){ .pos = pos2, .used = used2 };
	r[3] = (struct zstdl_hr){ .pos = pos3, .used = used3 };
	for (stream = 0; stream < 4; stream++) {
		u8 *op = dst + stream * seg;

		zstdl_huf_decode_stream(op + done,
					stream < 3 ? op + seg : dst + count,
					&r[stream], src, end[stream], dt);
	}
}

int zstdl_huf_decode(u8 *dst, size_t n, const u8 *src, size_t size, size_t *pos,
		     const struct zstdl_huf_dtable *dt, bool four)
{
	struct zstdl_hr r[4];
	size_t seg, start[4], end[4];
	struct zstdl_fr fr;
	unsigned int k;
	int i;

	if (!four) {
		r[0] = (struct zstdl_hr){ .pos = *pos };
		zstdl_huf_decode_stream(dst, dst + n, &r[0], src, size, dt);
		if (zstdl_hr_end(&r[0]) > size)
			return -EINVAL;
		*pos = zstdl_hr_end(&r[0]);
		return 0;
	}

	seg = (n + 3) / 4;
	if (n < 3 * seg)
		return -EINVAL;
	zstdl_fr_init(&fr, src + *pos, src + size);
	k = zstdl_fr_read(&fr, 4);
	start[0] = 0;
	for (i = 1; i < 4; i++)
		start[i] = start[i - 1] + zstdl_fr_read(&fr, k);
	if (fr.overrun || !k)
		return -EINVAL;
	for (i = 0; i < 4; i++)
		start[i] += zstdl_fr_pos(&fr) - src;
	if (start[3] > size)
		return -EINVAL;
	for (i = 0; i < 4; i++) {
		r[i] = (struct zstdl_hr){ .pos = start[i] };
		end[i] = i < 3 ? start[i + 1] : size;
	}
	zstdl_huf_decode_four(dst, n, seg, src, end, r, dt);
	for (i = 0; i < 4; i++)
		if (i < 3 ? zstdl_hr_end(&r[i]) != end[i] :
			    zstdl_hr_end(&r[i]) > end[i])
			return -EINVAL;
	*pos = zstdl_hr_end(&r[3]);
	return 0;
}
