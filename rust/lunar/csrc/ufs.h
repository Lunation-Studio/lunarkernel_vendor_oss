/* SPDX-License-Identifier: GPL-2.0 */
/*
 * UFS command helpers of lunar::block::ufs, built on both branches. A
 * separate translation unit, so that the DWARF and CRCs of the other helper
 * exports stay as they are. Every function is exported GPL-only as
 * lunar_rust_helper_<name>; bindgen strips the prefix.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_UFS_H
#define LUNAR_RUST_LUNAR_CSRC_UFS_H

#include <linux/types.h>

struct ufshcd_lrb;

/*
 * The SCSI command of a UFS request block: its first CDB byte
 * (lrb->cmd->cmnd[0]) and its data length (scsi_bufflen()). False, with
 * nothing written, when the block carries no SCSI command (a device
 * management or task management request). The caller keeps the block and
 * its command live, as the UFS send and completion hooks do.
 */
bool lunar_rust_helper_ufs_command(struct ufshcd_lrb *lrb, u8 *opcode,
				   u32 *len);

#endif
