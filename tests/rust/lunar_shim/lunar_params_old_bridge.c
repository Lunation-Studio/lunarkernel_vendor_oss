// SPDX-License-Identifier: GPL-2.0
/* C reference descriptors for field, metadata, and runtime comparisons. */
#include <linux/lunar_rust_param.h>

LUNAR_RUST_PARAM(bool, flag, params_old_flag, true, 0644);
LUNAR_RUST_PARAM(int, signed_value, params_old_int, -12, 0600);
LUNAR_RUST_PARAM(uint, unsigned_value, params_old_uint, 12, 0644);
LUNAR_RUST_PARAM(long, long_value, params_old_long, -34, 0644);
LUNAR_RUST_PARAM(ulong, ulong_value, params_old_ulong, 34, 0644);
LUNAR_RUST_PARAM(charp, text, params_old_text, "hello", 0644);
LUNAR_RUST_PARAM_CB(params_old_callback, callback, 0640);
MODULE_PARM_DESC(callback, "Comparison callback parameter");
