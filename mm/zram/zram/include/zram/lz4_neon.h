/* SPDX-License-Identifier: GPL-2.0 */

#ifndef __LZ4_NEON_H__
#define __LZ4_NEON_H__

/* LZ4_decompress_safe() with the arm64 NEON loop */
int lz4_neon_decompress_safe(const char *src, char *dst, int src_len,
			     int dst_len);

#endif /* __LZ4_NEON_H__ */
