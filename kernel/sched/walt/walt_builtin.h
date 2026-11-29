/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_BUILTIN_H
#define _WALT_BUILTIN_H

#ifndef MODULE
/*
 * The SoC name for walt_config() and early_walt_config(), read from the SoC
 * bus at each call; NULL selects the SoC defaults.
 */
const char *walt_builtin_soc_name(void);
#endif

#endif /* _WALT_BUILTIN_H */
