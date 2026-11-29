/* SPDX-License-Identifier: GPL-2.0 */
/* Declarations for the local C and Rust boundary. */
#ifndef LUNAR_TESTS_RUST_LUNAR_PLATFORM_LUNAR_PLATFORM_SOFT_H
#define LUNAR_TESTS_RUST_LUNAR_PLATFORM_LUNAR_PLATFORM_SOFT_H

struct platform_device;

struct platform_device *lunar_platform_soft_add(void);
void lunar_platform_soft_del(struct platform_device *pdev);
int lunar_platform_soft_kick(unsigned int irq);

#endif
