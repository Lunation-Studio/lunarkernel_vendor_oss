/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_XIAOMI_MPAM_H
#define LUNAR_XIAOMI_MPAM_H

#include <linux/types.h>

#include <asm/cpufeature.h>

/* The CPUCP cache portion transport of scmi.c. */
int xiaomi_mpam_register_scmi(void);
void xiaomi_mpam_unregister_scmi(void);
void xiaomi_mpam_lock(void);
void xiaomi_mpam_unlock(void);
int xiaomi_mpam_xfer(u8 *payload, bool set);

/* Defined in Rust. The probe sets the default portions with the lock held. */
void xiaomi_mpam_defaults(void);

#endif
