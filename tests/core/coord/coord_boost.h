/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Boost half of the core coordination test, which drives core/boost
 * through /proc/lunar_coord_boost, for the C half.
 */
#ifndef _LUNAR_COORD_BOOST_H
#define _LUNAR_COORD_BOOST_H

/* Creates /proc/lunar_coord_boost; process context. */
int lunar_coord_boost_init(void);

#endif /* _LUNAR_COORD_BOOST_H */
