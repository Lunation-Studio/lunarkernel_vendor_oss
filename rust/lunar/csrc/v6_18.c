// SPDX-License-Identifier: GPL-2.0
/*
 * C helpers of the lunar Rust crate on android17-6.18 (see helpers.h).
 */

#include <linux/export.h>

#include "v6_18.h"

/* linux/debugfs.h */

/*
 * The full proxy, with removal protection. A macro here (_Generic on the fops
 * type), so bindgen cannot see it; never debugfs_create_file_unsafe().
 */
struct dentry *
lunar_rust_helper_debugfs_create_file(const char *name, umode_t mode,
				      struct dentry *parent, void *data,
				      const struct file_operations *fops)
{
	return debugfs_create_file(name, mode, parent, data, fops);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_debugfs_create_file);

/* linux/platform_device.h */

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
