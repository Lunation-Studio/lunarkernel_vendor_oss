// SPDX-License-Identifier: GPL-2.0-only
/*
 * CRC stub for hwid.ko: exports the nine functions declared in hwid.h so
 * that genksyms computes their CRCs from our header. lunar compares them
 * with the CRCs of the stock hwid.ko. Never linked into any image.
 */
#include <linux/module.h>
#include "hwid.h"

uint32_t get_hw_id_value(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_id_value);

uint32_t get_hw_version_platform(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_version_platform);

uint32_t get_hw_version_major(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_version_major);

uint32_t get_hw_version_minor(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_version_minor);

uint32_t get_hw_version_build(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_version_build);

uint32_t get_hw_country_version(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_country_version);

uint32_t get_hw_project_adc(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_project_adc);

uint32_t get_hw_build_adc(void)
{
	return 0;
}
EXPORT_SYMBOL(get_hw_build_adc);

const char *product_name_get(void)
{
	return "unknown";
}
EXPORT_SYMBOL(product_name_get);

MODULE_LICENSE("GPL");
