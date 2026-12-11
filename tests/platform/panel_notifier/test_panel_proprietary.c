// SPDX-License-Identifier: GPL-2.0-only
/*
 * Test fixture: a module with a proprietary license and one EXPORT_SYMBOL
 * export, which the legacy lookup must refuse although an entry lists it
 * for this module. Loading it taints the kernel. The license tag is
 * deliberately false: the source is GPL-2.0-only, as its SPDX line says.
 */

#include <linux/export.h>
#include <linux/module.h>

#include "test_exports.h"

void lunar_test_panel_proprietary(void)
{
}
EXPORT_SYMBOL(lunar_test_panel_proprietary);

MODULE_DESCRIPTION("Proprietary-license export for the legacy lookup test");
MODULE_AUTHOR("LunarKernel Developers");
/* The point of the module: what the lookup refuses. */
MODULE_LICENSE("Proprietary");
