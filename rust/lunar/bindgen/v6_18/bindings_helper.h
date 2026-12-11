/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Header that rust/Makefile runs bindgen on for the incremental bindings of the
 * lunar crate on android17-6.18 (rust/lunar/bindings_generated.rs).
 *
 * Same rules as ../bindings_helper.h on android16-6.12: only headers that
 * rust/bindings/bindings_helper.h does not cover, only the items listed in
 * bindgen_allowlist (next to this file), without the items they refer to; a
 * generated name that the bindings crate already has fails the build.
 */
#ifndef LUNAR_RUST_LUNAR_BINDGEN_V6_18_BINDINGS_HELPER_H
#define LUNAR_RUST_LUNAR_BINDGEN_V6_18_BINDINGS_HELPER_H

#include <linux/cdev.h>
#include <linux/gpio.h>
#include <linux/gpio/consumer.h>
#include <linux/i2c.h>
#include <linux/of_gpio.h>
#include <linux/pm_wakeirq.h>
#include <linux/pwm.h>

#include <linux/proc_fs.h>

#ifdef CONFIG_LUNAR_RUST_LUNAR_BUS_IO
#include "../../csrc/bus_io.h"
#endif

#ifdef CONFIG_LUNAR_RUST_LUNAR_NETWORK
#include <linux/etherdevice.h>
#ifdef CONFIG_NETFILTER
#include <linux/netfilter.h>
#endif
#include <linux/rtnetlink.h>
#include <linux/vmalloc.h>
#include "../../csrc/net_device.h"
#endif

/* Common helpers are visible to bindgen, independently of the legacy helper C TU. */
#include "../../csrc/common.h"
#include "../hooks_bindings.h"
#include "../topology.h"

#include "../../csrc/task_context.h"
#include "../../csrc/kernel_ext.h"
#include "../../csrc/mm_ext.h"
#include "../../csrc/sync.h"
#include "../../csrc/bit_lock.h"
#include "../../csrc/kernel_inline.h"
#include <linux/input.h>
#include "../../csrc/input.h"
#include "../../csrc/task_ref.h"
#include "../../csrc/task_io.h"
#include "../../csrc/ufs.h"
#include <linux/reboot.h>

#include "../../csrc/subsystems.h"

#include "../../csrc/sched.h"
#include "../../csrc/block.h"
#include "../../csrc/block_ext.h"
#include "../block.h"
#include "../cpufreq_governor.h"

/* The core bindings intentionally make struct cdev opaque. */
struct lunar_cdev_storage {
	unsigned char
		bytes[sizeof(struct cdev)] __aligned(__alignof__(struct cdev));
};

enum lunar_cdev_layout {
	LUNAR_CDEV_OWNER_OFFSET = offsetof(struct cdev, owner),
};

/* Extension areas; core/ext installs the header only when it is selected. */
#ifdef CONFIG_LUNAR_CORE_EXT
#include <lunar/ext.h>
#endif

/* lunar core facades; each core feature installs its header only when selected. */
#include "../../csrc/core.h"
#ifdef CONFIG_LUNAR_CORE_STATS
#include <lunar/stats.h>
#endif
#ifdef CONFIG_LUNAR_CORE_STATE
#include <lunar/state.h>
#endif
#ifdef CONFIG_LUNAR_CORE_CTX
#include <lunar/ctx.h>
#endif
#ifdef CONFIG_LUNAR_CORE_BOOST
#include <lunar/boost.h>
#endif

/* Runqueue field layout; last, as it pulls in the scheduler internals. */
#include "../sched.h"

#endif
