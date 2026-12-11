/* SPDX-License-Identifier: GPL-2.0 */
/*
 * C helpers of the lunar Rust crate: functions that wrap C macros and static
 * inline functions so that Rust can call them.
 *
 * Every helper is named lunar_rust_helper_<C name>, is exported GPL-only (Rust
 * generics and inline functions of the lunar crate are instantiated in
 * modules), and is not inlined into Rust. The prefix keeps them apart from the
 * rust_helper_* of the kernel crate; rust/lunar/Makefile checks it.
 *
 * rust/Makefile runs bindgen on this header to produce
 * rust/lunar/bindings_helpers_generated.rs, which strips the prefix.
 *
 * Sorted by header, then alphabetically.
 */

#ifndef LUNAR_RUST_LUNAR_CSRC_V6_12_H
#define LUNAR_RUST_LUNAR_CSRC_V6_12_H

#include <linux/clk.h>
#include <linux/completion.h>
#include <linux/debugfs.h>
#include <linux/delay.h>
#include <linux/device.h>
#include <linux/hrtimer.h>

#include "net.h"
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/ioport.h>
#include <linux/kthread.h>
#include <linux/ktime.h>
#include <linux/math64.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/property.h>
#include <linux/pwm.h>
#include <linux/rcupdate.h>
#include <linux/regulator/consumer.h>
#include <linux/sched.h>
#include <linux/sched/task.h>
#include <linux/timekeeping.h>

/* linux/clk.h */
struct clk *lunar_rust_helper_clk_get_optional(struct device *dev,
					       const char *id);
int lunar_rust_helper_clk_prepare_enable(struct clk *clk);
void lunar_rust_helper_clk_disable_unprepare(struct clk *clk);

/* linux/completion.h */
void lunar_rust_helper_init_completion(struct completion *x);

/* linux/debugfs.h */
struct dentry *
lunar_rust_helper_debugfs_create_file(const char *name, umode_t mode,
				      struct dentry *parent, void *data,
				      const struct file_operations *fops);

/* linux/delay.h */
void lunar_rust_helper_fsleep(unsigned long usecs);

/* linux/device.h */
void *lunar_rust_helper_dev_get_drvdata(const struct device *dev);
void lunar_rust_helper_dev_set_drvdata(struct device *dev, void *data);

/* linux/hrtimer.h */
void lunar_rust_helper_hrtimer_setup(
	struct hrtimer *timer,
	enum hrtimer_restart (*function)(struct hrtimer *), clockid_t clock_id,
	enum hrtimer_mode mode);

/* linux/interrupt.h */
int lunar_rust_helper_request_irq(unsigned int irq, irq_handler_t handler,
				  unsigned long flags, const char *name,
				  void *dev);

/* linux/io.h */
void __iomem *lunar_rust_helper_ioremap(phys_addr_t offset, size_t size);
void __iomem *lunar_rust_helper_ioremap_np(phys_addr_t offset, size_t size);
u8 lunar_rust_helper_readb(const void __iomem *addr);
u8 lunar_rust_helper_readb_relaxed(const void __iomem *addr);
u32 lunar_rust_helper_readl(const void __iomem *addr);
u32 lunar_rust_helper_readl_relaxed(const void __iomem *addr);
#ifdef CONFIG_64BIT
u64 lunar_rust_helper_readq(const void __iomem *addr);
#endif
#ifdef CONFIG_64BIT
u64 lunar_rust_helper_readq_relaxed(const void __iomem *addr);
#endif
u16 lunar_rust_helper_readw(const void __iomem *addr);
u16 lunar_rust_helper_readw_relaxed(const void __iomem *addr);
void lunar_rust_helper_writeb(u8 value, void __iomem *addr);
void lunar_rust_helper_writeb_relaxed(u8 value, void __iomem *addr);
void lunar_rust_helper_writel(u32 value, void __iomem *addr);
void lunar_rust_helper_writel_relaxed(u32 value, void __iomem *addr);
#ifdef CONFIG_64BIT
void lunar_rust_helper_writeq(u64 value, void __iomem *addr);
#endif
#ifdef CONFIG_64BIT
void lunar_rust_helper_writeq_relaxed(u64 value, void __iomem *addr);
#endif
void lunar_rust_helper_writew(u16 value, void __iomem *addr);
void lunar_rust_helper_writew_relaxed(u16 value, void __iomem *addr);

/* linux/ioport.h */
void lunar_rust_helper_release_mem_region(resource_size_t start,
					  resource_size_t size);
void lunar_rust_helper_release_region(resource_size_t start,
				      resource_size_t size);
resource_size_t lunar_rust_helper_resource_size(struct resource *res);

/*
 * linux/kthread.h
 *
 * kthread_run_get() (no C counterpart) is kthread_run() that also takes a
 * reference on the new task, for kthread_stop_put().
 */
struct task_struct *
lunar_rust_helper_kthread_run_get(int (*threadfn)(void *data), void *data,
				  const char *name);

/* linux/ktime.h */
s64 lunar_rust_helper_ktime_to_us(const ktime_t kt);
s64 lunar_rust_helper_ktime_to_ms(const ktime_t kt);

/* linux/math64.h */
s64 lunar_rust_helper_div64_s64(s64 a, s64 b);
s64 lunar_rust_helper_div_s64_rem(s64 a, s32 b, s32 *r);

/* linux/of.h */
bool lunar_rust_helper_is_of_node(const struct fwnode_handle *fwnode);

/*
 * linux/platform_device.h
 *
 * struct platform_device is opaque in the bindings crate, so
 * platform_device_dev() (no C counterpart) returns &pdev->dev.
 */
bool lunar_rust_helper_dev_is_platform(const struct device *dev);
struct device *
lunar_rust_helper_platform_device_dev(struct platform_device *pdev);
struct platform_device *
lunar_rust_helper_to_platform_device(struct device *dev);

/* linux/property.h */
void lunar_rust_helper_fwnode_handle_put(struct fwnode_handle *fwnode);
bool lunar_rust_helper_fwnode_property_read_bool(
	const struct fwnode_handle *fwnode, const char *propname);

/* linux/pwm.h */
struct device *lunar_rust_helper_pwmchip_dev(struct pwm_chip *chip);
struct pwm_chip *lunar_rust_helper_pwmchip_from_dev(struct device *dev);
void *lunar_rust_helper_pwmchip_get_drvdata(struct pwm_chip *chip);
unsigned int lunar_rust_helper_pwmchip_npwm(struct pwm_chip *chip);
void lunar_rust_helper_pwmchip_set_ops(struct pwm_chip *chip,
				       const struct pwm_ops *ops);

/* linux/rcupdate.h */
void lunar_rust_helper_rcu_read_lock(void);
void lunar_rust_helper_rcu_read_unlock(void);

/* linux/sched.h */
void lunar_rust_helper_set_current_state(unsigned int state);

/* linux/timekeeping.h */
ktime_t lunar_rust_helper_ktime_get_real(void);
ktime_t lunar_rust_helper_ktime_get_boottime(void);
ktime_t lunar_rust_helper_ktime_get_clocktai(void);

/* Only bindgen sees the aggregate input; legacy helper DWARF/CRCs stay isolated. */
#ifdef __BINDGEN__
#include "../bindgen/v6_12/bindings_helper.h"
#endif

#endif /* LUNAR_RUST_LUNAR_CSRC_V6_12_H */
