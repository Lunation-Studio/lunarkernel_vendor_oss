/* SPDX-License-Identifier: GPL-2.0-only */
/* The calls of device.c that the Rust half makes (the bindgen input). */

#ifndef LUNAR_OEMS_XIAOMI_HW_MI_MEMORY_DEVICE_H
#define LUNAR_OEMS_XIAOMI_HW_MI_MEMORY_DEVICE_H

#include <linux/types.h>

struct mi_memory_hba_stats;
struct scsi_device;
struct ufs_data;
struct ufs_hba;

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
