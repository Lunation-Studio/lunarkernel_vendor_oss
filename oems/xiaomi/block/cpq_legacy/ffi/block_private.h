/* SPDX-License-Identifier: GPL-2.0-only */
/* Private block headers and the Rust timer body for the generated glue. */
#ifndef LUNAR_CPQ_LEGACY_BLOCK_PRIVATE_H
#define LUNAR_CPQ_LEGACY_BLOCK_PRIVATE_H

#include <linux/blk-mq.h>
#include <linux/cgroup.h>
#include <linux/hrtimer.h>

#include <../block/blk-mq-sched.h>
#include <../block/blk.h>

enum hrtimer_restart lunar_cpq_elapsed(struct hrtimer *timer);

#endif
