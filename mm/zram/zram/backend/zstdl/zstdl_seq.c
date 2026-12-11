// SPDX-License-Identifier: GPL-2.0
/*
 * The sequences of zstdl, coded as in zstd: litLength, matchLength - 3 and
 * offBase each become a code and extra bits. The code of offBase is its top
 * bit, the extra bits the ones below; the others follow the tables below.
 * offBase is a repeat offset 1..3 or offset + 3, and the repeat offsets
 * move as in zstd (with litLength 0, 1 is the second offset, 2 the third and
 * 3 the first one minus 1), starting from 1, 4 and 8.
 *
 * tANS: the tables of litLength, offBase and matchLength, in that order,
 * each as 2 bits log - 5 and the counts (zstdl_fse.c), in one run of bits to
 * a byte. The backward bitstream, as in zstd: the three states of the last
 * sequence (matchLength, offBase, litLength, so the decoder reads litLength
 * first), then from the first sequence on its extra bits (offBase,
 * matchLength, litLength in the order read) and, but for the last sequence,
 * the state updates (litLength, matchLength, offBase).
 *
 * Golomb codes (after zstd_o of OPlus), cheaper to code and decode than
 * tANS: a byte per sequence, then a backward bitstream read in sequence
 * order:
 *   byte: bit 7  an offset other than repeat offset 1 follows in the bits
 *         6-4    litLength, 7: litLength - 7 follows as G(3)
 *         3-0    matchLength - 4, 15: matchLength - 19 follows as G(4)
 *   bits: G(3) litLength, G(4) matchLength, then for bit 7 a 3-bit n:
 *     n < 7: the low n + 4 bits of offset + 16, where the n = 0 value 0
 *     stands for repeat offsets 2 and 3 and 1 bit follows (repeat - 2);
 *     n = 7: G(12) of offset + 16 - 2048.
 *   G(k) of v is the value v + 2^(k-1) in h + 1 bits after h + 1 - k zero
 *   bits, h being its top bit.
 */

#include "zstdl_internal.h"

// clang-format off: the code tables of zstd, 16 entries a row
const u8 zstdl_ll_bits[ZSTDL_LL_CODES] = {
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11, 12,
	13, 14, 15,
};

const u32 zstdl_ll_base[ZSTDL_LL_CODES] = {
	0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
	16, 18, 20, 22, 24, 28, 32, 40, 48, 64, 0x80, 0x100, 0x200, 0x400,
	0x800, 0x1000, 0x2000, 0x4000, 0x8000,
};

const u8 zstdl_ml_bits[ZSTDL_ML_CODES] = {
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 7, 8, 9, 10, 11,
	12, 13, 14, 15,
};

const u32 zstdl_ml_base[ZSTDL_ML_CODES] = {
	3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
	19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34,
	35, 37, 39, 41, 43, 47, 51, 59, 67, 83, 99, 0x83, 0x103, 0x203,
	0x403, 0x803, 0x1003, 0x2003, 0x4003, 0x8003,
};
// clang-format on
