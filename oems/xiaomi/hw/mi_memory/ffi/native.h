/* SPDX-License-Identifier: GPL-2.0-only */

#ifndef _MI_MEMORY_NATIVE_H
#define _MI_MEMORY_NATIVE_H

#include <linux/types.h>
#include <ufs/ufshcd.h>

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
int mi_memory_register(void);
void mi_memory_unregister(void);
void mi_memory_ddr(u32 fields[3]);
struct ufs_hba *mi_memory_hba_get(void);
void mi_memory_hba_put(struct ufs_hba *hba);
int mi_memory_query(struct ufs_hba *hba, u8 id, u8 index, u8 *data, int *len);
int mi_memory_read_param(struct ufs_hba *hba, u8 id, u8 index, u8 offset,
			 u8 *data, u8 len);
void mi_memory_hba_stats(struct ufs_hba *hba, struct mi_memory_hba_stats *out);
void mi_memory_errors(struct ufs_data *out);
struct scsi_device *mi_memory_lun_get(struct ufs_hba *hba);
void mi_memory_lun_put(struct scsi_device *sdev);
void mi_memory_lun_info(struct scsi_device *sdev, u8 vendor[8], u16 *spec,
			u32 *version);
int mi_memory_scsi(struct scsi_device *sdev, const u8 cdb[16], u8 *data,
		   size_t len, bool write);

#endif
