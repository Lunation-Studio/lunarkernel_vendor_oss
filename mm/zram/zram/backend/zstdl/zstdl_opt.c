// SPDX-License-Identifier: GPL-2.0
/*
 * The zstdl encoder of level 4: a price-driven optimal parse of the page,
 * then the smallest of the entropy encodings it tries.
 */

#include "zstdl_internal.h"

/* tree nodes visited per position, and 3-byte chain links */
#define ZSTDL_OPT_DEPTH 5
#define ZSTDL_OPT_DEPTH3 4
/* a match this long is taken without parsing the bytes it covers */
#define ZSTDL_OPT_SUFFICIENT 22
/* parses after the level-3 seed, each with the prices of the previous */
#define ZSTDL_OPT_PASSES 2

#define ZSTDL_OPT_SLACK 256
#define ZSTDL_OPT_SCALE 256
#define ZSTDL_OPT_3_MAX 4096
#define ZSTDL_OPT_SHORT_LL 256

struct zstdl_arrival {
	u32 price;
	u16 ml, ll, off;
	u16 rep[3];
};

struct zstdl_opt {
	u16 literal[256];
	u16 ll[ZSTDL_LL_CODES];
	u16 ml[ZSTDL_ML_CODES];
	u16 of[ZSTDL_OF_CODES];
	s16 ll_delta[ZSTDL_OPT_SHORT_LL];
	u16 short_ml[ZSTDL_OPT_SUFFICIENT];
	struct zstdl_arrival node[];
};

struct zstdl_parse {
	struct zstdl_opt *opt;
	const u8 *src;
	u16 (*tree)[2];
	u16 *hash3, *chain3;
	u32 len, hash3_shift, min_match;
};

struct zstdl_sections {
	u8 *lit, *seq, *trial, *four;
	size_t cap;
};

static unsigned int zstdl_opt_pending(const struct zstdl_arrival *at)
{
	return at->ml ? 0 : at->ll;
}

static size_t zstdl_opt_hash3_size(size_t max_src)
{
	return max_src < ZSTDL_OPT_3_MAX ? 2u << zstdl_highbit(max_src | 1) :
					  ZSTDL_OPT_3_MAX;
}

size_t zstdl_opt_size(size_t max_src)
{
	return sizeof(struct zstdl_opt) +
	       (max_src + 1) * sizeof(struct zstdl_arrival) +
	       max_src * sizeof(u16[3]) +
	       zstdl_opt_hash3_size(max_src) * sizeof(u16) +
	       4 * (max_src + ZSTDL_OPT_SLACK);
}

static unsigned int zstdl_opt_log(u32 value)
{
	static const u8 fraction[16] = {
		0, 22, 43, 63, 82, 100, 118, 134,
		150, 165, 179, 193, 207, 220, 232, 244,
	};
	unsigned int log = zstdl_highbit(value);
	u32 mantissa = log >= 4 ? value >> (log - 4) : value << (4 - log);

	return log * ZSTDL_OPT_SCALE + fraction[mantissa & 15];
}

static void zstdl_opt_prices(u16 *price, const u32 *count, unsigned int symbols,
			     unsigned int total, const u8 *extra)
{
	unsigned int base = zstdl_opt_log(4 * total + symbols);
	unsigned int sym;

	for (sym = 0; sym < symbols; sym++) {
		unsigned int cost = base - zstdl_opt_log(4 * count[sym] + 1);

		if (symbols == 256) {
			if (cost > 8 * ZSTDL_OPT_SCALE)
				cost = 8 * ZSTDL_OPT_SCALE;
		} else {
			cost += (extra ? extra[sym] : sym) * ZSTDL_OPT_SCALE;
		}
		price[sym] = cost;
	}
}

static void zstdl_opt_model(struct zstdl_opt *opt, const struct zstdl_cctx *c,
			    size_t nseq, size_t nlit, bool seed)
{
	unsigned int ml, ll;

	zstdl_opt_prices(opt->literal, c->lit_count, 256, nlit, NULL);
	zstdl_opt_prices(opt->ll, c->count[0], ZSTDL_LL_CODES, nseq,
			 zstdl_ll_bits);
	for (ll = 0; ll < ZSTDL_OPT_SHORT_LL; ll++)
		opt->ll_delta[ll] = opt->ll[zstdl_ll_code(ll + 1)] -
				    opt->ll[zstdl_ll_code(ll)];
	zstdl_opt_prices(opt->of, c->count[1], ZSTDL_OF_CODES, nseq, NULL);
	zstdl_opt_prices(opt->ml, c->count[2], ZSTDL_ML_CODES, nseq,
			 zstdl_ml_bits);
	/* The level-3 seed has no 3-byte matches: price them as 4-byte ones. */
	if (seed)
		opt->ml[0] = opt->ml[1];
	for (ml = 3; ml < ZSTDL_OPT_SUFFICIENT; ml++)
		opt->short_ml[ml] = opt->ml[zstdl_ml_code(ml)];
}

static __always_inline u32 zstdl_opt_match(const u8 *src, u32 pos,
					  u32 prev, u32 len, u32 known)
{
	while (known + 8 <= len - pos) {
		u64 diff = get_unaligned_le64(src + pos + known) ^
			   get_unaligned_le64(src + prev + known);

		if (diff)
			return known + (__builtin_ctzll(diff) >> 3);
		known += 8;
	}
	while (pos + known < len && src[pos + known] == src[prev + known])
		known++;
	return known;
}

static __always_inline void zstdl_opt_offer(struct zstdl_opt *opt, u32 pos,
					    u32 first, u32 last, u32 off,
					    u32 distance, u32 base)
{
	const struct zstdl_arrival *from = &opt->node[pos];
	u32 ll = zstdl_opt_pending(from);
	u32 rep_index = off - 1 + !ll;
	u32 ml;
	u32 long_price = 0;
	bool long_match = last >= ZSTDL_OPT_SUFFICIENT;

	base += opt->of[zstdl_highbit(off)];
	if (long_match) {
		first = last;
		long_price = opt->ml[zstdl_ml_code(last)];
	}
	for (ml = first; ml <= last; ml++) {
		struct zstdl_arrival *to = &opt->node[pos + ml];
		u32 price = base + (long_match ? long_price : opt->short_ml[ml]);

		if (price >= to->price)
			continue;
		to->price = price;
		to->ll = ll;
		to->ml = ml;
		to->off = off;
		to->rep[0] = distance;
		to->rep[1] = from->rep[rep_index == 0];
		to->rep[2] = from->rep[off <= 3 && rep_index < 2 ? 2 : 1];
	}
}

static u32 zstdl_opt_reps(const struct zstdl_parse *parse, u32 pos, u32 base)
{
	struct zstdl_opt *opt = parse->opt;
	const struct zstdl_arrival *from = &opt->node[pos];
	u32 off, longest = 0;

	for (off = 1; off <= 3; off++) {
		u32 index = off - 1 + !zstdl_opt_pending(from);
		u32 distance = index < 3 ? from->rep[index] : from->rep[0] - 1u;
		u32 ml;

		if (!distance || distance > pos)
			continue;
		ml = zstdl_opt_match(parse->src, pos, pos - distance, parse->len, 0);
		if (ml < parse->min_match)
			continue;
		zstdl_opt_offer(opt, pos, parse->min_match, ml, off, distance, base);
		if (ml > longest)
			longest = ml;
	}
	return longest;
}

static __always_inline u32 zstdl_opt_key3(const u8 *src)
{
	return src[0] | (u32)src[1] << 8 | (u32)src[2] << 16;
}

static __always_inline u32 zstdl_opt_chain(const struct zstdl_parse *parse,
					  u32 pos, u32 base, bool search)
{
	u32 key = zstdl_opt_key3(parse->src + pos);
	u16 *slot = &parse->hash3[(key * 506832829u) >> parse->hash3_shift];
	u32 entry = *slot, depth = ZSTDL_OPT_DEPTH3;

	parse->chain3[pos] = entry;
	*slot = pos + 1;
	while (search && entry && depth--) {
		u32 prev = entry - 1;

		if (zstdl_opt_key3(parse->src + prev) == key) {
			u32 distance = pos - prev;

			zstdl_opt_offer(parse->opt, pos, 3, 3, distance + 3,
					distance, base);
			return 3;
		}
		entry = parse->chain3[prev];
	}
	return 2;
}

static __always_inline u32 zstdl_opt_tree(const struct zstdl_parse *parse,
					 u16 *hash, u32 pos, u32 base,
					 bool search)
{
	const u8 *src = parse->src;
	u16 (*tree)[2] = parse->tree;
	u16 *left = &tree[pos][0], *right = &tree[pos][1];
	u32 below = 0, above = 0, depth = ZSTDL_OPT_DEPTH;
	u32 best = parse->min_match - 1, entry, word;

	if (parse->min_match == 3)
		best = zstdl_opt_chain(parse, pos, base, search);
	if (pos + 4 > parse->len)
		return best;
	word = get_unaligned_le32(src + pos);
	hash += (word * 2654435761u) >> (32 - ZSTDL_HASH_LOG_MAX);
	entry = *hash;
	*hash = pos + 1;
	while (entry && depth--) {
		u32 prev = entry - 1;
		u32 known = below < above ? below : above;
		u32 end = parse->len;
		u32 ml;

		if (!search && end - pos > ZSTDL_OPT_SUFFICIENT)
			end = pos + ZSTDL_OPT_SUFFICIENT;
		ml = zstdl_opt_match(src, pos, prev, end, known);

		if (search && ml > best) {
			u32 distance = pos - prev;

			zstdl_opt_offer(parse->opt, pos, best + 1, ml,
					distance + 3, distance, base);
			best = ml;
		}
		if (pos + ml == end || ml >= ZSTDL_OPT_SUFFICIENT) {
			*left = tree[prev][0];
			*right = tree[prev][1];
			return best;
		}
		if (src[prev + ml] < src[pos + ml]) {
			*left = entry;
			left = &tree[prev][1];
			entry = *left;
			below = ml;
		} else {
			*right = entry;
			right = &tree[prev][0];
			entry = *right;
			above = ml;
		}
	}
	*left = 0;
	*right = 0;
	return best;
}

static void zstdl_opt_trace(struct zstdl_cctx *c, const struct zstdl_parse *p,
			    size_t *nseq, size_t *nlit)
{
	const struct zstdl_arrival *node = p->opt->node;
	u32 tail = zstdl_opt_pending(&node[p->len]);
	u32 pos = p->len - tail, count = 0, literals = tail;
	u8 *lit;

	while (pos) {
		literals += node[pos].ll;
		count++;
		pos -= node[pos].ml + node[pos].ll;
	}
	*nseq = count;
	*nlit = literals;
	pos = p->len;
	lit = c->lit + literals - tail;
	pos -= tail;
	memcpy(lit, p->src + pos, tail);
	while (pos) {
		const struct zstdl_arrival *at = &node[pos];

		pos -= at->ml + at->ll;
		lit -= at->ll;
		memcpy(lit, p->src + pos, at->ll);
		c->seq[--count] = at->ll | (u64)at->ml << 16 | (u64)at->off << 32;
	}
}

static noinline void zstdl_opt_parse(struct zstdl_cctx *c,
				     const struct zstdl_parse *p,
				     size_t *nseq, size_t *nlit)
{
	struct zstdl_opt *opt = p->opt;
	u32 pos;

	memset(c->hash, 0, sizeof(u16) << ZSTDL_HASH_LOG_MAX);
	if (p->min_match == 3)
		memset(p->hash3, 0, sizeof(*p->hash3) << (32 - p->hash3_shift));
	memset(opt->node, 0xff, (p->len + 1) * sizeof(*opt->node));
	opt->node[0] = (struct zstdl_arrival){
		.price = opt->ll[0], .rep = { 1, 4, 8 },
	};
	for (pos = 0; pos < p->len;) {
		struct zstdl_arrival *from = &opt->node[pos];
		struct zstdl_arrival *to = from + 1;
		u32 ll = zstdl_opt_pending(from);
		u32 price = from->price + opt->literal[p->src[pos]];
		u32 longest = 0;

		if (ll < ZSTDL_OPT_SHORT_LL)
			price += opt->ll_delta[ll];
		else if (!((ll + 1) & ll))
			price += opt->ll[zstdl_ll_code(ll + 1)] -
				 opt->ll[zstdl_ll_code(ll)];
		if (price < to->price) {
			*to = *from;
			to->price = price;
			to->ll = ll + 1;
			to->ml = 0;
		}
		if (p->len - pos >= p->min_match) {
			u32 base = from->price + opt->ll[0] + 96;
			u32 normal;

			longest = zstdl_opt_reps(p, pos, base);
			normal = zstdl_opt_tree(p, c->hash, pos, base, true);
			if (normal > longest)
				longest = normal;
		}
		if (longest >= ZSTDL_OPT_SUFFICIENT) {
			u32 end = pos + longest;

			while (++pos < end)
				if (p->len - pos >= p->min_match)
					zstdl_opt_tree(p, c->hash, pos, 0, false);
		} else {
			pos++;
		}
	}
	zstdl_opt_trace(c, p, nseq, nlit);
}

/* Header and tANS transition bits are additive across the three tables. */
static noinline size_t zstdl_opt_table_cost(struct zstdl_cctx *c,
				   unsigned int table, size_t nseq,
				   unsigned int shift)
{
	struct zstdl_fse_cstate state;
	struct zstdl_bw writer;
	u8 header[128];
	unsigned int log = c->log[table], max = c->max_sym[table];
	size_t bits;

	zstdl_bw_init(&writer, header, header + sizeof(header));
	zstdl_fse_write_norm(&writer, c->norm[table], log, max);
	bits = 2 + 8 * (writer.p - header) + writer.n + log;
	zstdl_fse_build_ctable(&c->fse[table], c->norm[table], log, max);
	zstdl_fse_cinit(&state, &c->fse[table], (c->seq[--nseq] >> shift) & 63);
	while (nseq) {
		unsigned int sym = (c->seq[--nseq] >> shift) & 63;
		u32 transform = state.t->sym[sym];
		u32 width = (transform + (state.value << 12)) >> 28;
		s32 delta = (s32)(transform << 20) >> 20;

		bits += width;
		state.value = state.t->state[(state.value >> width) + delta];
	}
	return bits;
}

static void zstdl_opt_tables(struct zstdl_cctx *c, size_t nseq)
{
	static const u8 shifts[] = { 48, 60, 54 };
	unsigned int table;

	for (table = 0; table < 3; table++) {
		unsigned int sym, used = 0, max = 0, log, best_log = 0;
		size_t best = (size_t)-1;

		for (sym = 0; sym < ZSTDL_MAX_CODES; sym++) {
			if (c->count[table][sym]) {
				used++;
				max = sym;
			}
		}
		c->max_sym[table] = max;
		for (log = ZSTDL_FSE_MIN_LOG; log <= ZSTDL_SEQ_TABLE_MAX_LOG; log++) {
			size_t bits;

			if (used > (1u << log) ||
			    zstdl_fse_normalize(c->norm[table], log,
						c->count[table], nseq, max))
				continue;
			c->log[table] = log;
			bits = zstdl_opt_table_cost(c, table, nseq, shifts[table]);
			if (bits < best) {
				best = bits;
				best_log = log;
			}
		}
		c->log[table] = best_log;
		zstdl_fse_normalize(c->norm[table], best_log, c->count[table],
				    nseq, max);
	}
}

static void zstdl_opt_literals(struct zstdl_cctx *c,
			       const struct zstdl_sections *s, size_t nlit,
			       size_t *sizes)
{
	unsigned int max = 255;
	size_t header, one, four;

	sizes[ZSTDL_LIT_RAW] = nlit;
	if (nlit < 2)
		return;
	while (!c->lit_count[max])
		max--;
	if (c->lit_count[max] == nlit) {
		sizes[ZSTDL_LIT_RLE] = 1;
		return;
	}
	if (zstdl_huf_build(&c->huf, &c->hwk, c->lit_count, max) / 8 + 2 >= nlit)
		return;
	header = zstdl_huf_write_table(s->lit, s->lit + s->cap, &c->hwk, max);
	if (!header)
		return;
	one = zstdl_huf_encode(s->lit + header, s->lit + s->cap,
			       c->lit, nlit, &c->huf, false);
	if (one && header + one < nlit)
		sizes[ZSTDL_LIT_HUF1] = header + one;
	if (nlit < ZSTDL_HUF4_MIN)
		return;
	four = zstdl_huf_encode(s->four + header, s->four + s->cap,
			       c->lit, nlit, &c->huf, true);
	if (four && header + four < nlit) {
		memcpy(s->four, s->lit, header);
		sizes[ZSTDL_LIT_HUF4] = header + four;
	}
}

static size_t zstdl_opt_huf_bound(const u32 *count, size_t nlit)
{
	unsigned int scale = zstdl_highbit(nlit) + 1, sym;
	size_t bound = 0;

	for (sym = 0; sym < 256; sym++) {
		u32 freq = count[sym];
		unsigned int log;

		if (!freq)
			continue;
		log = freq > 1 ? zstdl_highbit(freq - 1) + 1 : 0;
		bound += freq * (scale - log) + (1u << log);
	}
	return bound > (1u << scale) ? (bound - (1u << scale)) / 8 : 0;
}

static bool zstdl_opt_has_triples(const struct zstdl_parse *parse)
{
	u32 pos, hits = 0;

	memset(parse->hash3, 0,
	       sizeof(*parse->hash3) << (32 - parse->hash3_shift));
	for (pos = 0; pos + 3 <= parse->len; pos += 2) {
		u32 key = zstdl_opt_key3(parse->src + pos);
		u16 *slot = &parse->hash3[(key * 506832829u) >> parse->hash3_shift];
		u32 entry = *slot;

		*slot = pos + 1;
		if (entry && zstdl_opt_key3(parse->src + entry - 1) == key &&
		    ++hits > parse->len / 128)
			return true;
	}
	return false;
}

/*
 * Prefer the faster decode (rank) between sizes that likely share a
 * zsmalloc class, otherwise the smaller size. The choice does not depend
 * on the room, so a giveup only turns the same object into a 0.
 */
static __always_inline bool zstdl_opt_better(size_t size, unsigned int speed,
					    size_t best, unsigned int rank)
{
	if (rank &&
	    (size + 23) / 16 == (best + 23) / 16 &&
	    speed != rank)
		return speed > rank;
	return size < best || (size == best && speed > rank);
}

static noinline size_t zstdl_opt_encode(struct zstdl_cctx *c,
			       const struct zstdl_sections *s, unsigned int flags,
			       u8 *dst, size_t room, size_t nseq, size_t nlit,
			       size_t best, size_t raw, unsigned int *rank)
{
	unsigned int lit_mode = 0, seq_mode = 0, mode, coder;
	size_t literals[4] = { 0 }, heads[3] = { 0 }, bits[3] = { 0 };
	const u8 *seq, *lit;
	size_t size = best, idx;
	u8 header[8], *out = zstdl_put_varint(header + 1, nlit);
	bool golomb = true, selected = false;

	zstdl_opt_literals(c, s, nlit, literals);
	if (nseq) {
		out = zstdl_put_varint(out, nseq);
		for (idx = 0; idx < nseq; idx++)
			if ((u16)(c->seq[idx] >> 16) < ZSTDL_MIN_MATCH) {
				golomb = false;
				break;
			}
		if (golomb) {
			heads[2] = nseq;
			bits[2] = zstdl_seq_golomb(c, nseq, s->seq, s->seq + nseq,
						  s->seq + s->cap);
		}
		if (!(flags & ZSTDL_FORCE_GOLOMB)) {
			zstdl_opt_tables(c, nseq);
			heads[1] = zstdl_seq_write_tables(c, s->trial,
							s->trial + s->cap);
			if (heads[1])
				bits[1] = zstdl_seq_fse_wide(c, nseq,
							    s->trial + heads[1],
							    s->trial + s->cap);
		}
	}
	for (coder = !!nseq; coder <= (nseq ? 2u : 0u); coder++) {
		if (coder && !bits[coder])
			continue;
		for (mode = 0; mode < 4; mode++) {
			size_t total = out - header + heads[coder] + bits[coder] +
				       literals[mode];
			unsigned int speed = 1 + 2 * (coder != 1) +
					     (mode != ZSTDL_LIT_HUF1);

			if (total >= raw || (!literals[mode] && (nlit || mode)) ||
			    !zstdl_opt_better(total, speed, size, *rank))
				continue;
			selected = true;
			*rank = speed;
			size = total;
			lit_mode = mode;
			seq_mode = coder;
		}
	}
	if (!selected || size > room)
		return size;
	seq = seq_mode == 1 ? s->trial : s->seq;
	lit = lit_mode == ZSTDL_LIT_HUF4 ? s->four :
	      lit_mode == ZSTDL_LIT_HUF1 ? s->lit : c->lit;
	header[0] = lit_mode | (seq_mode << 2);
	memcpy(dst, header, out - header);
	dst += out - header;
	memcpy(dst, seq, heads[seq_mode]);
	dst += heads[seq_mode];
	memcpy(dst, lit, literals[lit_mode]);
	memcpy(dst + literals[lit_mode], seq + heads[seq_mode], bits[seq_mode]);
	return size;
}

size_t zstdl_compress_opt(struct zstdl_cctx *c, unsigned int flags, void *dst,
			  size_t room, const u8 *src, size_t len)
{
	size_t aligned_lit = (c->max_src + ZSTDL_CLIT_SLACK + 7) & ~(size_t)7;
	size_t hash3_size = zstdl_opt_hash3_size(c->max_src);
	struct zstdl_opt *opt = (void *)(c->lit + aligned_lit);
	struct zstdl_parse parse = {
		.opt = opt, .src = src, .len = len,
		.tree = (void *)(opt->node + c->max_src + 1),
		.hash3_shift = 32 - zstdl_highbit(hash3_size),
		.min_match = flags & ZSTDL_FORCE_GOLOMB ? ZSTDL_MIN_MATCH :
							ZSTDL_MIN_MATCH_TANS,
	};
	struct zstdl_sections sections = { .cap = c->max_src + ZSTDL_OPT_SLACK };
	size_t nlit, nseq, best, raw;
	unsigned int pass, rank = 0;
	u8 header[4], *end = zstdl_put_varint(header + 1, len);

	parse.hash3 = (void *)(parse.tree + c->max_src);
	parse.chain3 = parse.hash3 + hash3_size;
	sections.lit = (void *)(parse.chain3 + c->max_src);
	sections.seq = sections.lit + sections.cap;
	sections.trial = sections.seq + sections.cap;
	sections.four = sections.trial + sections.cap;
	memset(c->hash, 0, sizeof(u16) << ZSTDL_HASH_LOG_MAX);
	nseq = zstdl_find_matches(c, src, len, 3, &nlit);
	best = raw = end - header + len;
	for (pass = 0;; pass++) {
		zstdl_count_literals(c->lit_count, c->lit, nlit);
		if (!pass && len >= 1024 && nlit >= len - len / 64) {
			unsigned int sym;

			for (sym = 0; sym < 256 && c->lit_count[sym] <= len / 64; sym++)
				;
			if (sym == 256 && (parse.min_match != 3 ||
					   !zstdl_opt_has_triples(&parse))) {
				pass = ZSTDL_OPT_PASSES;
				if (!nseq && zstdl_opt_huf_bound(c->lit_count, nlit) +
				    (end - header) > room)
					break;
			}
		}
		zstdl_seq_codes(c, nseq);
		best = zstdl_opt_encode(c, &sections, flags, dst, room,
				nseq, nlit, best, raw, &rank);
		if (pass >= ZSTDL_OPT_PASSES)
			break;
		zstdl_opt_model(opt, c, nseq, nlit, !pass);
		zstdl_opt_parse(c, &parse, &nseq, &nlit);
	}
	if (best > room)
		return 0;
	if (best < raw)
		return best;
	header[0] = ZSTDL_LIT_RAW | ZSTDL_SEQ_NONE;
	memcpy(dst, header, end - header);
	memcpy((u8 *)dst + (end - header), src, len);
	return raw;
}
