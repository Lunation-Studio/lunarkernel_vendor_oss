/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_OEMS_XIAOMI_SCHED_MPAM_MPAM_ARCH_SCMI_H
#define LUNAR_OEMS_XIAOMI_SCHED_MPAM_MPAM_ARCH_SCMI_H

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

/* Defined by the generated export unit of mpam_arch (INITD in ffi/mod.rs). */
extern int mpam_arch_initd;

#endif
