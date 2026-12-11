/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Field layouts that Rust reads through bindgen (installed as
 * include/lunar/layout.h by the vendor feature rust/lunar). One
 * LUNAR_FIELD() per line in an enum hands bindgen the offset and the size
 * of one field of a struct that Rust cannot name:
 *
 *	enum lunar_rq_layout {
 *		LUNAR_FIELD(RQ_NR_RUNNING, rq, nr_running),
 *		LUNAR_FIELD(RQ_CFS_H_NR_QUEUED, rq, cfs.h_nr_queued),
 *	};
 *
 * gives LUNAR_RQ_NR_RUNNING, the offset of nr_running in struct rq, and
 * LUNAR_RQ_NR_RUNNING_SIZE, its size.
 */
#ifndef LUNAR_LAYOUT_H
#define LUNAR_LAYOUT_H

#include <linux/stddef.h>

/* checkpatch: allow COMPLEX_MACRO, MACRO_ARG_REUSE: two enumerators of names */
#define LUNAR_FIELD(name, type, field)               \
	LUNAR_##name = offsetof(struct type, field), \
	LUNAR_##name##_SIZE = sizeof_field(struct type, field)

#endif
