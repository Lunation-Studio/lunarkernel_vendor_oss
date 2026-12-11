/* SPDX-License-Identifier: GPL-2.0-only */
/* The Rust timer body and its C entry for the generated glue. */
#ifndef LUNAR_OEMS_XIAOMI_BLOCK_CPQ_TWO_GROUP_BINDINGS_H
#define LUNAR_OEMS_XIAOMI_BLOCK_CPQ_TWO_GROUP_BINDINGS_H

#include <linux/hrtimer.h>

#ifdef __BINDGEN__
#include <linux/blk-mq.h>
#include <../block/blk-mq-sched.h>
#include <../block/elevator.h>
#endif

enum hrtimer_restart lunar_cpq_timer_fn_rust(struct hrtimer *timer);

enum hrtimer_restart lunar_cpq_timer_fn(struct hrtimer *timer);

#endif
