/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Header that rust/Makefile runs bindgen on for the incremental bindings of the
 * lunar crate (rust/lunar/bindings_generated.rs).
 *
 * Only headers that rust/bindings/bindings_helper.h does not already cover go
 * here, and only the items listed in bindgen_allowlist are generated, without
 * the items they refer to (--no-recursive-allowlist): those come from the
 * bindings crate, so lunar and kernel share one bindings::device and so on.
 * A generated name that the bindings crate already has fails the build.
 */

#include <linux/completion.h>
#include <linux/device.h>
#include <linux/freezer.h>
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/ioport.h>
#include <linux/of_device.h>
#include <linux/platform_device.h>
#include <linux/property.h>
#include <linux/rcupdate.h>

#include <linux/clk.h>
#include <linux/debugfs.h>
#include <linux/i2c.h>
#include <linux/pwm.h>
#include <linux/regulator/consumer.h>

#include <linux/proc_fs.h>

/* Common helpers are visible to bindgen, independently of the legacy helper C TU. */
#include "../../csrc/common.h"
#include "../hooks_bindings.h"

#include "../../csrc/task_context.h"
#include "../../csrc/kernel_ext.h"
#include "../../csrc/sync.h"
#include "../../csrc/task_ref.h"
#include <linux/reboot.h>

#include "../../csrc/subsystems.h"

/* Always present: the build installs an empty slot unless a v2 consumer supplies metadata. */
#include <linux/lunar_optional_abi.h>

#include "../../csrc/sched.h"
#include "../../csrc/block.h"
#include "../block.h"
#include "../cpufreq_governor.h"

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
