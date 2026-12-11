/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_BINDINGS_H
#define LUNAR_SCHED_WALT_BINDINGS_H

#include <linux/init.h>
#include "avg.h"
#include "boost.h"
#include "cfs.h"
#include "config.h"
#include "core_ctl.h"
#include "cycle_counter.h"
#include "cycles.h"
#include "debugfs.h"
#include "fixup.h"
#include "governor.h"
#include "halt.h"
#include "input_boost.h"
#include "lb.h"
#include "midpoint.h"
#include "mvp.h"
#include "mvp/locking.h"
#include "policy.h"
#include "rt.h"
#include "smart_freq.h"
#include "sysctl.h"
#include "tp.h"
#include "../trace.h"

#ifndef MODULE
extern struct module __this_module;
#endif

#endif
