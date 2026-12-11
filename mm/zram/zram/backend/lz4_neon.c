// SPDX-License-Identifier: GPL-2.0
/*
 * lz4 decompression with the arm64 NEON loop of lz4armv8.S, as Xiaomi's
 * lz4asm does it for EROFS: the loop decodes the sequences that stay
 * LZ4_NEON_MARGIN bytes away from the ends of both buffers, then
 * LZ4_decompress_safe_usingDict() decodes the rest, with what is already
 * decoded as its prefix.
 */

#include <linux/lz4.h>
#include <linux/moduleparam.h>
#include <linux/version.h>
#include <asm/neon.h>
#include <asm/simd.h>

#include "lz4_neon.h"

/* the loop copies up to 64 bytes past the end of a literal run or match */
#define LZ4_NEON_MARGIN	128

/*
 * Returns 0 when it stopped at a sequence it leaves to the C decoder, with
 * *dst_ptr and *src_ptr at that sequence, or -1 on a bad match offset. dip
 * must be 0: in-place decompression writes to the source.
 */
asmlinkage int _lz4_decompress_asm(u8 **dst_ptr, u8 *dst_begin, u8 *dst_end,
				   const u8 **src_ptr, const u8 *src_end,
				   unsigned long dip);

/* /sys/module/zram/parameters/lz4_neon: 0 decodes with lib/lz4 only */
static bool lz4_neon = true;
module_param(lz4_neon, bool, 0644);
MODULE_PARM_DESC(lz4_neon, "Decompress lz4 with the arm64 NEON loop");

int lz4_neon_decompress_safe(const char *src, char *dst, int src_len,
			     int dst_len)
{
	const u8 *sp = (const u8 *)src;
	u8 *dp = (u8 *)dst;
	int ret;

	if (!READ_ONCE(lz4_neon) || src_len <= LZ4_NEON_MARGIN ||
	    dst_len <= LZ4_NEON_MARGIN || !may_use_simd())
		return LZ4_decompress_safe(src, dst, src_len, dst_len);

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	/* 6.18's kernel_neon_begin() saves into a caller's buffer */
	scoped_ksimd()
		ret = _lz4_decompress_asm(&dp, (u8 *)dst,
					  (u8 *)dst + dst_len - LZ4_NEON_MARGIN,
					  &sp,
					  (const u8 *)src + src_len -
						  LZ4_NEON_MARGIN,
					  0);
#else
	kernel_neon_begin();
	ret = _lz4_decompress_asm(&dp, (u8 *)dst,
				  (u8 *)dst + dst_len - LZ4_NEON_MARGIN, &sp,
				  (const u8 *)src + src_len - LZ4_NEON_MARGIN,
				  0);
	kernel_neon_end();
#endif
	if (ret)
		return ret;

	ret = LZ4_decompress_safe_usingDict((const char *)sp, (char *)dp,
					    src + src_len - (const char *)sp,
					    dst + dst_len - (char *)dp,
					    dst, (char *)dp - dst);
	return ret < 0 ? ret : (char *)dp - dst + ret;
}
