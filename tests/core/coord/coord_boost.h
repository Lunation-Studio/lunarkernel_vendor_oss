/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Boost half of the core coordination test, which drives core/boost
 * through /proc/lunar_coord_boost, for the C half.
 */
#ifndef LUNAR_TESTS_CORE_COORD_COORD_BOOST_H
#define LUNAR_TESTS_CORE_COORD_COORD_BOOST_H

/* Creates /proc/lunar_coord_boost; process context. */
int lunar_coord_boost_init(void);

#endif /* LUNAR_TESTS_CORE_COORD_COORD_BOOST_H */
