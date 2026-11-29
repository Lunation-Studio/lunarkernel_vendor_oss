// SPDX-License-Identifier: GPL-2.0
/*
 * C helpers of the lunar Rust crate (see helpers.h).
 */

#include <linux/export.h>

#include "v6_12.h"

/* linux/clk.h */

struct clk *lunar_rust_helper_clk_get_optional(struct device *dev,
					       const char *id)
{
	return clk_get_optional(dev, id);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_clk_get_optional);

int lunar_rust_helper_clk_prepare_enable(struct clk *clk)
{
	return clk_prepare_enable(clk);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_clk_prepare_enable);

void lunar_rust_helper_clk_disable_unprepare(struct clk *clk)
{
	clk_disable_unprepare(clk);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_clk_disable_unprepare);

/* linux/completion.h */

void lunar_rust_helper_init_completion(struct completion *x)
{
	init_completion(x);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_init_completion);

/* linux/debugfs.h */

/*
 * The full proxy, with removal protection. A macro from 6.14 on, so bindgen
 * cannot see it there; never debugfs_create_file_unsafe().
 */
struct dentry *
lunar_rust_helper_debugfs_create_file(const char *name, umode_t mode,
				      struct dentry *parent, void *data,
				      const struct file_operations *fops)
{
	return debugfs_create_file(name, mode, parent, data, fops);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_debugfs_create_file);

/* linux/delay.h */

void lunar_rust_helper_fsleep(unsigned long usecs)
{
	fsleep(usecs);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_fsleep);

/* linux/device.h */

void *lunar_rust_helper_dev_get_drvdata(const struct device *dev)
{
	return dev_get_drvdata(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_dev_get_drvdata);

void lunar_rust_helper_dev_set_drvdata(struct device *dev, void *data)
{
	dev_set_drvdata(dev, data);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_dev_set_drvdata);

/* linux/hrtimer.h */

/* 6.13's hrtimer_setup(), which 6.12 does not have. */
void lunar_rust_helper_hrtimer_setup(
	struct hrtimer *timer,
	enum hrtimer_restart (*function)(struct hrtimer *), clockid_t clock_id,
	enum hrtimer_mode mode)
{
	hrtimer_init(timer, clock_id, mode);
	timer->function = function;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_hrtimer_setup);

/* linux/interrupt.h */

int lunar_rust_helper_request_irq(unsigned int irq, irq_handler_t handler,
				  unsigned long flags, const char *name,
				  void *dev)
{
	return request_irq(irq, handler, flags, name, dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_request_irq);

/* linux/io.h */

void __iomem *lunar_rust_helper_ioremap(phys_addr_t offset, size_t size)
{
	return ioremap(offset, size);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ioremap);

void __iomem *lunar_rust_helper_ioremap_np(phys_addr_t offset, size_t size)
{
	return ioremap_np(offset, size);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ioremap_np);

u8 lunar_rust_helper_readb(const void __iomem *addr)
{
	return readb(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readb);

u8 lunar_rust_helper_readb_relaxed(const void __iomem *addr)
{
	return readb_relaxed(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readb_relaxed);

u32 lunar_rust_helper_readl(const void __iomem *addr)
{
	return readl(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readl);

u32 lunar_rust_helper_readl_relaxed(const void __iomem *addr)
{
	return readl_relaxed(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readl_relaxed);

#ifdef CONFIG_64BIT
u64 lunar_rust_helper_readq(const void __iomem *addr)
{
	return readq(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readq);
#endif

#ifdef CONFIG_64BIT
u64 lunar_rust_helper_readq_relaxed(const void __iomem *addr)
{
	return readq_relaxed(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readq_relaxed);
#endif

u16 lunar_rust_helper_readw(const void __iomem *addr)
{
	return readw(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readw);

u16 lunar_rust_helper_readw_relaxed(const void __iomem *addr)
{
	return readw_relaxed(addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_readw_relaxed);

void lunar_rust_helper_writeb(u8 value, void __iomem *addr)
{
	writeb(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writeb);

void lunar_rust_helper_writeb_relaxed(u8 value, void __iomem *addr)
{
	writeb_relaxed(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writeb_relaxed);

void lunar_rust_helper_writel(u32 value, void __iomem *addr)
{
	writel(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writel);

void lunar_rust_helper_writel_relaxed(u32 value, void __iomem *addr)
{
	writel_relaxed(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writel_relaxed);

#ifdef CONFIG_64BIT
void lunar_rust_helper_writeq(u64 value, void __iomem *addr)
{
	writeq(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writeq);
#endif

#ifdef CONFIG_64BIT
void lunar_rust_helper_writeq_relaxed(u64 value, void __iomem *addr)
{
	writeq_relaxed(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writeq_relaxed);
#endif

void lunar_rust_helper_writew(u16 value, void __iomem *addr)
{
	writew(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writew);

void lunar_rust_helper_writew_relaxed(u16 value, void __iomem *addr)
{
	writew_relaxed(value, addr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_writew_relaxed);

/* linux/ioport.h */

void lunar_rust_helper_release_mem_region(resource_size_t start,
					  resource_size_t size)
{
	release_mem_region(start, size);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_release_mem_region);

void lunar_rust_helper_release_region(resource_size_t start,
				      resource_size_t size)
{
	release_region(start, size);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_release_region);

resource_size_t lunar_rust_helper_resource_size(struct resource *res)
{
	return resource_size(res);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_resource_size);

/* linux/kthread.h */

struct task_struct *
lunar_rust_helper_kthread_run_get(int (*threadfn)(void *data), void *data,
				  const char *name)
{
	struct task_struct *task = kthread_create(threadfn, data, "%s", name);

	if (!IS_ERR(task)) {
		get_task_struct(task);
		wake_up_process(task);
	}
	return task;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_kthread_run_get);

/* linux/ktime.h */

s64 lunar_rust_helper_ktime_to_us(const ktime_t kt)
{
	return ktime_to_us(kt);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ktime_to_us);

s64 lunar_rust_helper_ktime_to_ms(const ktime_t kt)
{
	return ktime_to_ms(kt);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ktime_to_ms);

/* linux/math64.h */

s64 lunar_rust_helper_div64_s64(s64 a, s64 b)
{
	return div64_s64(a, b);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_div64_s64);

s64 lunar_rust_helper_div_s64_rem(s64 a, s32 b, s32 *r)
{
	return div_s64_rem(a, b, r);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_div_s64_rem);

/* linux/of.h */

bool lunar_rust_helper_is_of_node(const struct fwnode_handle *fwnode)
{
	return is_of_node(fwnode);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_is_of_node);

/* linux/platform_device.h */

bool lunar_rust_helper_dev_is_platform(const struct device *dev)
{
	return dev_is_platform(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_dev_is_platform);

struct device *
lunar_rust_helper_platform_device_dev(struct platform_device *pdev)
{
	return &pdev->dev;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_platform_device_dev);

struct platform_device *lunar_rust_helper_to_platform_device(struct device *dev)
{
	return to_platform_device(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_to_platform_device);

/* linux/property.h */

void lunar_rust_helper_fwnode_handle_put(struct fwnode_handle *fwnode)
{
	fwnode_handle_put(fwnode);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_fwnode_handle_put);

bool lunar_rust_helper_fwnode_property_read_bool(
	const struct fwnode_handle *fwnode, const char *propname)
{
	return fwnode_property_read_bool(fwnode, propname);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_fwnode_property_read_bool);

/* linux/pwm.h */

/*
 * struct pwm_chip is opaque to Rust (bindgen_allowlist), so its fields are
 * reached through these accessors.
 */

struct device *lunar_rust_helper_pwmchip_dev(struct pwm_chip *chip)
{
	return &chip->dev;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_pwmchip_dev);

struct pwm_chip *lunar_rust_helper_pwmchip_from_dev(struct device *dev)
{
	return container_of(dev, struct pwm_chip, dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_pwmchip_from_dev);

void *lunar_rust_helper_pwmchip_get_drvdata(struct pwm_chip *chip)
{
	return pwmchip_get_drvdata(chip);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_pwmchip_get_drvdata);

unsigned int lunar_rust_helper_pwmchip_npwm(struct pwm_chip *chip)
{
	return chip->npwm;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_pwmchip_npwm);

/* Sleeping callbacks only: lunar's PWM ops may sleep. */
void lunar_rust_helper_pwmchip_set_ops(struct pwm_chip *chip,
				       const struct pwm_ops *ops)
{
	chip->ops = ops;
	chip->atomic = false;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_pwmchip_set_ops);

/* linux/rcupdate.h */

void lunar_rust_helper_rcu_read_lock(void)
{
	rcu_read_lock();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_rcu_read_lock);

void lunar_rust_helper_rcu_read_unlock(void)
{
	rcu_read_unlock();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_rcu_read_unlock);

/* linux/sched.h */

void lunar_rust_helper_set_current_state(unsigned int state)
{
	set_current_state(state);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_set_current_state);

/* linux/timekeeping.h */

ktime_t lunar_rust_helper_ktime_get_real(void)
{
	return ktime_get_real();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ktime_get_real);

ktime_t lunar_rust_helper_ktime_get_boottime(void)
{
	return ktime_get_boottime();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ktime_get_boottime);

ktime_t lunar_rust_helper_ktime_get_clocktai(void)
{
	return ktime_get_clocktai();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ktime_get_clocktai);
