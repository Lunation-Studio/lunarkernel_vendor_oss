/* SPDX-License-Identifier: GPL-2.0 */
/*
 * C helpers of the lunar Rust crate on android17-6.18. Same rules as
 * ../helpers.h (android16-6.12): lunar_rust_helper_<C name>, exported GPL-only,
 * prefix checked by rust/lunar/Makefile; rust/Makefile runs bindgen on this
 * header. Only what the kernel crate's helpers do not already provide.
 *
 * Sorted by header, then alphabetically.
 */

#ifndef LUNAR_RUST_LUNAR_CSRC_V6_18_H
#define LUNAR_RUST_LUNAR_CSRC_V6_18_H

#include <linux/debugfs.h>
#include <linux/platform_device.h>
#include <linux/pwm.h>

#include "net.h"

/* linux/debugfs.h */
struct dentry *
lunar_rust_helper_debugfs_create_file(const char *name, umode_t mode,
				      struct dentry *parent, void *data,
				      const struct file_operations *fops);

/*
 * linux/platform_device.h
 *
 * The shared platform port reaches &pdev->dev and to_platform_device()
 * through these, as on android16-6.12, where struct platform_device is
 * opaque; platform_device_dev() has no C counterpart.
 */
struct device *
lunar_rust_helper_platform_device_dev(struct platform_device *pdev);
struct platform_device *
lunar_rust_helper_to_platform_device(struct device *dev);

/* linux/pwm.h */
struct device *lunar_rust_helper_pwmchip_dev(struct pwm_chip *chip);
struct pwm_chip *lunar_rust_helper_pwmchip_from_dev(struct device *dev);
void *lunar_rust_helper_pwmchip_get_drvdata(struct pwm_chip *chip);
unsigned int lunar_rust_helper_pwmchip_npwm(struct pwm_chip *chip);
void lunar_rust_helper_pwmchip_set_ops(struct pwm_chip *chip,
				       const struct pwm_ops *ops);

/* Only bindgen sees the aggregate input; legacy helper DWARF/CRCs stay isolated. */
#ifdef __BINDGEN__
#include "../bindgen/v6_18/bindings_helper.h"
#include "net_ext.h"
#endif

#endif /* LUNAR_RUST_LUNAR_CSRC_V6_18_H */
