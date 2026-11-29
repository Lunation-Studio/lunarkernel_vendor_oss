/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Testing only: injection points of core/boost, defined only with
 * CONFIG_LUNAR_CORE_BOOST_TEST_HOOKS, which only test fixtures select.
 */
#ifndef _LUNAR_BOOST_TEST_H
#define _LUNAR_BOOST_TEST_H

#include <linux/types.h>

/*
 * Testing only. Adds us to the clock of every later boost change, so a
 * test can hold a boost for an exact time.
 */
void lunar_boost_test_advance_us(u32 us);

#endif /* _LUNAR_BOOST_TEST_H */
