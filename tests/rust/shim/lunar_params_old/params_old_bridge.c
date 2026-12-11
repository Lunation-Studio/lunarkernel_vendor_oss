// SPDX-License-Identifier: GPL-2.0
/* C reference descriptors for field, metadata, and runtime comparisons. */
#include <linux/moduleparam.h>

static bool flag = true;
module_param(flag, bool, 0644);
MODULE_PARM_DESC(flag,
		 "Boolean value for the comparison with lunar_params_old");

static int signed_value = -12;
module_param(signed_value, int, 0600);
MODULE_PARM_DESC(signed_value,
		 "Signed int value for the comparison with lunar_params_old");

static unsigned int unsigned_value = 12;
module_param(unsigned_value, uint, 0644);
MODULE_PARM_DESC(unsigned_value,
		 "Unsigned int value for the comparison with lunar_params_old");

static long long_value = -34;
module_param(long_value, long, 0644);
MODULE_PARM_DESC(long_value,
		 "Signed long value for the comparison with lunar_params_old");

static unsigned long ulong_value = 34;
module_param(ulong_value, ulong, 0644);
MODULE_PARM_DESC(ulong_value,
		 "Unsigned long value for the comparison with lunar_params_old");

static char *text = "hello";
module_param(text, charp, 0644);
MODULE_PARM_DESC(text, "String value for the comparison with lunar_params_old");

static unsigned int callback_value = 7;
module_param_cb(callback, &param_ops_uint, &callback_value, 0640);
MODULE_PARM_DESC(callback, "Comparison callback parameter");

static unsigned int values[4] = { 1, 2, 3, 4 };
module_param_array(values, uint, NULL, 0644);
MODULE_PARM_DESC(values,
		 "Array value for the comparison with lunar_params_old");
