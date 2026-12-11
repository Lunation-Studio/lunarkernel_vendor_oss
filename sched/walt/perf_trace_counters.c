// SPDX-License-Identifier: GPL-2.0-only
/*
 * Copyright (c) 2021, The Linux Foundation. All rights reserved.
 *
 * The perf_trace_counters trace events and the per-CPU counter state that
 * their records read and update.
 */

#include <linux/cpu.h>
#include <linux/percpu.h>
#include <linux/tracepoint.h>

#define CREATE_TRACE_POINTS
#include "perf_trace_counters.h"

DEFINE_PER_CPU(u32, cntenset_val);
DEFINE_PER_CPU(unsigned long, previous_ccnt);
DEFINE_PER_CPU(unsigned long[NUM_L1_CTRS], previous_l1_cnts);
DEFINE_PER_CPU(unsigned long[NUM_AMU_CTRS], previous_amu_cnts);
