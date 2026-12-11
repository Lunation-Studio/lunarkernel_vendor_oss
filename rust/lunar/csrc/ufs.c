// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/export.h>
#include <scsi/scsi_cmnd.h>
#include <ufs/ufshcd.h>

#include "ufs.h"

bool lunar_rust_helper_ufs_command(struct ufshcd_lrb *lrb, u8 *opcode, u32 *len)
{
	struct scsi_cmnd *cmd = lrb->cmd;

	if (!cmd)
		return false;
	*opcode = cmd->cmnd[0];
	*len = scsi_bufflen(cmd);
	return true;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ufs_command);
