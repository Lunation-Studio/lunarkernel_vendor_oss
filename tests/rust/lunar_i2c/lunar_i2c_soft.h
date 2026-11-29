/* SPDX-License-Identifier: GPL-2.0 */
/* Declarations for the local C and Rust boundary. */
#ifndef LUNAR_TESTS_RUST_LUNAR_I2C_LUNAR_I2C_SOFT_H
#define LUNAR_TESTS_RUST_LUNAR_I2C_LUNAR_I2C_SOFT_H

void *lunar_i2c_soft_add(void);
int lunar_i2c_soft_nr(void *soft);
void lunar_i2c_soft_del(void *soft);

#endif
