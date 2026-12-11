/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * C-only declarations of device.c: the attribute ids, the UFS snapshot
 * layouts, the stock UFS providers and the Rust show callback.
 */

#ifndef LUNAR_OEMS_XIAOMI_HW_MI_MEMORY_UFS_H
#define LUNAR_OEMS_XIAOMI_HW_MI_MEMORY_UFS_H

#include <linux/types.h>
#include <ufs/ufshcd.h>

#include "device.h"

enum mi_memory_attr {
	MI_HEALTH,
	MI_SERIAL,
	MI_DEVICE,
	MI_HBA,
	MI_HR,
	MI_ERR_STATE,
	MI_ERR_REASON,
	MI_DDR_SIZE,
	MI_DDR_ID,
	MI_DDR_VENDOR,
	MI_DDR_TYPE,
};

struct mi_memory_hba_stats {
	u32 state[18];
	u32 events[13];
	u32 pa[UFS_EVENT_HIST_LENGTH];
	u32 dl[UFS_EVENT_HIST_LENGTH];
};

struct ufs_data {
	u64 err_state;
	char err_reason[10][32];
};

struct ufs_data *get_ufs_data(void);
int mi_ufshcd_query_descriptor_retry(struct ufs_hba *hba,
				     enum query_opcode opcode,
				     enum desc_idn idn, u8 index, u8 selector,
				     u8 *buf, int *len);
int mi_ufshcd_read_desc_param(struct ufs_hba *hba, enum desc_idn id, int index,
			      u8 offset, u8 *buf, u8 len);

ssize_t mi_memory_show(u32 attr, char *buf, size_t len);

#endif
