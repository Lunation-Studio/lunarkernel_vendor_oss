// SPDX-License-Identifier: GPL-2.0-only
/*
 * The mi_memory class device and its attributes, the DDR device-tree read,
 * and the UFS host, LUN and SCSI accesses that the Rust half calls.
 */

#include <linux/blk-mq.h>
#include <linux/debugfs.h>
#include <linux/device.h>
#include <linux/fs.h>
#include <linux/of.h>
#include <linux/pm_runtime.h>
#include <linux/slab.h>
#include <scsi/scsi.h>
#include <scsi/scsi_cmnd.h>
#include <scsi/scsi_common.h>
#include <scsi/scsi_device.h>
#include <scsi/scsi_host.h>

#include "ufs.h"

#define MI_MEMORY_CHRDEV "mi_memory_module"
#define MI_MEMORY_DEVICE "mi_memory_device"

static struct class *mi_memory_class;
static struct dentry *mi_memory_debugfs;
static int mi_memory_major;

#define MI_MEMORY_ATTR(name, id)                                             \
	static ssize_t name##_show(struct device *dev,                       \
				   struct device_attribute *attr, char *buf) \
	{                                                                    \
		return mi_memory_show(id, buf, PAGE_SIZE);                   \
	}                                                                    \
	static DEVICE_ATTR_RO(name)

MI_MEMORY_ATTR(dump_health_desc, MI_HEALTH);
MI_MEMORY_ATTR(dump_string_desc_serial, MI_SERIAL);
MI_MEMORY_ATTR(dump_device_desc, MI_DEVICE);
MI_MEMORY_ATTR(show_hba, MI_HBA);
MI_MEMORY_ATTR(hr, MI_HR);
MI_MEMORY_ATTR(err_state, MI_ERR_STATE);
MI_MEMORY_ATTR(err_reason, MI_ERR_REASON);
MI_MEMORY_ATTR(ddr_size, MI_DDR_SIZE);
MI_MEMORY_ATTR(ddr_id, MI_DDR_ID);
MI_MEMORY_ATTR(ddr_vendor, MI_DDR_VENDOR);
MI_MEMORY_ATTR(ddr_type, MI_DDR_TYPE);

static struct attribute *mi_memory_ufs_attrs[] = {
	&dev_attr_dump_health_desc.attr,
	&dev_attr_dump_string_desc_serial.attr,
	&dev_attr_dump_device_desc.attr,
	&dev_attr_show_hba.attr,
	&dev_attr_hr.attr,
	&dev_attr_err_state.attr,
	&dev_attr_err_reason.attr,
	NULL,
};

static struct attribute *mi_memory_ddr_attrs[] = {
	&dev_attr_ddr_size.attr,
	&dev_attr_ddr_id.attr,
	&dev_attr_ddr_vendor.attr,
	&dev_attr_ddr_type.attr,
	NULL,
};

static const struct attribute_group mi_memory_ufs_group = {
	.name = "ufshcd0",
	.attrs = mi_memory_ufs_attrs,
};

static const struct attribute_group mi_memory_ddr_group = {
	.name = "ddr",
	.attrs = mi_memory_ddr_attrs,
};

static const struct attribute_group *mi_memory_groups[] = {
	&mi_memory_ufs_group,
	&mi_memory_ddr_group,
	NULL,
};

static const struct file_operations mi_memory_fops = {
	.owner = THIS_MODULE,
};

int mi_memory_register(void)
{
	struct device *dev;
	int ret;

	mi_memory_class = class_create("mi_memory");
	if (IS_ERR(mi_memory_class))
		return PTR_ERR(mi_memory_class);

	mi_memory_major = register_chrdev(0, MI_MEMORY_CHRDEV, &mi_memory_fops);
	if (mi_memory_major < 0) {
		ret = mi_memory_major;
		goto destroy_class;
	}

	dev = device_create_with_groups(mi_memory_class, NULL,
					MKDEV(mi_memory_major, 1), NULL,
					mi_memory_groups, MI_MEMORY_DEVICE);
	if (IS_ERR(dev)) {
		ret = PTR_ERR(dev);
		goto unregister_chrdev;
	}

	mi_memory_debugfs = debugfs_create_symlink(
		"ufshcd0", NULL,
		"../../class/mi_memory/mi_memory_device/ufshcd0");
	return 0;

unregister_chrdev:
	unregister_chrdev(mi_memory_major, MI_MEMORY_CHRDEV);
destroy_class:
	class_destroy(mi_memory_class);
	return ret;
}

void mi_memory_unregister(void)
{
	debugfs_remove(mi_memory_debugfs);
	device_destroy(mi_memory_class, MKDEV(mi_memory_major, 1));
	unregister_chrdev(mi_memory_major, MI_MEMORY_CHRDEV);
	class_destroy(mi_memory_class);
}

void mi_memory_ddr(u32 fields[3])
{
	struct device_node *node = of_find_node_by_path("/memory");

	if (!node)
		return;
	of_property_read_u32(node, "ddr_size", &fields[0]);
	of_property_read_u32(node, "ddr_manufacturer_id", &fields[1]);
	of_property_read_u32(node, "ddr_device_type", &fields[2]);
	of_node_put(node);
}

struct ufs_hba *mi_memory_hba_get(void)
{
	/* checkpatch: allow CAMELCASE: The kernel's SCSI host type. */
	struct Scsi_Host *host = scsi_host_lookup(0);
	struct ufs_hba *hba;
	struct device *parent;

	if (IS_ERR_OR_NULL(host))
		return NULL;
	if (!host->hostt->proc_name || strcmp(host->hostt->proc_name, UFSHCD))
		goto put_host;
	parent = host->shost_gendev.parent;
	if (!parent)
		goto put_host;
	device_lock(parent);
	hba = (struct ufs_hba *)shost_priv(host);
	if (parent->driver && dev_get_drvdata(parent) == hba &&
	    !READ_ONCE(hba->shutting_down))
		return hba;
	device_unlock(parent);
put_host:
	scsi_host_put(host);
	return NULL;
}

void mi_memory_hba_put(struct ufs_hba *hba)
{
	struct Scsi_Host *host = hba->host;

	device_unlock(host->shost_gendev.parent);
	scsi_host_put(host);
}

static struct scsi_device *mi_memory_get_lun(struct ufs_hba *hba, u64 lun)
{
	struct scsi_device *sdev = scsi_device_lookup(hba->host, 0, 0, lun);

	if (!sdev)
		return NULL;
	if (!scsi_device_online(sdev) || scsi_autopm_get_device(sdev)) {
		scsi_device_put(sdev);
		return NULL;
	}
	return sdev;
}

struct scsi_device *mi_memory_lun_get(struct ufs_hba *hba)
{
	return mi_memory_get_lun(hba, 0);
}

void mi_memory_lun_put(struct scsi_device *sdev)
{
	scsi_autopm_put_device(sdev);
	scsi_device_put(sdev);
}

static struct scsi_device *mi_memory_wlun_get(struct ufs_hba *hba)
{
	u64 lun = SCSI_W_LUN_BASE |
		  (UFS_UPIU_UFS_DEVICE_WLUN & ~UFS_UPIU_WLUN_ID);

	return mi_memory_get_lun(hba, lun);
}

int mi_memory_query(struct ufs_hba *hba, u8 id, u8 index, u8 *data, int *len)
{
	struct scsi_device *sdev = mi_memory_wlun_get(hba);
	int ret;

	if (!sdev)
		return -ENODEV;
	ret = mi_ufshcd_query_descriptor_retry(hba, UPIU_QUERY_OPCODE_READ_DESC,
					       id, index, 0, data, len);
	mi_memory_lun_put(sdev);
	return ret;
}

int mi_memory_read_param(struct ufs_hba *hba, u8 id, u8 index, u8 offset,
			 u8 *data, u8 len)
{
	struct scsi_device *sdev = mi_memory_wlun_get(hba);
	int ret;

	if (!sdev)
		return -ENODEV;
	ret = mi_ufshcd_read_desc_param(hba, id, index, offset, data, len);
	mi_memory_lun_put(sdev);
	return ret;
}

void mi_memory_lun_info(struct scsi_device *sdev, u8 vendor[8], u16 *spec,
			u32 *version)
{
	struct ufs_hba *hba = (struct ufs_hba *)shost_priv(sdev->host);

	if (sdev->vendor)
		memcpy(vendor, sdev->vendor, 8);
	*spec = READ_ONCE(hba->dev_info.wspecversion);
	*version = READ_ONCE(hba->ufs_version);
}

int mi_memory_scsi(struct scsi_device *sdev, const u8 cdb[16], u8 *data,
		   size_t len, bool write)
{
	struct request *req;
	struct scsi_cmnd *scmd;
	u8 *dma_buf = NULL;
	unsigned int residual;
	int ret;

	if (len) {
		dma_buf = write ? kmemdup(data, len, GFP_NOIO) :
				  kzalloc(len, GFP_NOIO);
		if (!dma_buf)
			return -ENOMEM;
	}
	req = scsi_alloc_request(sdev->request_queue,
				 write ? REQ_OP_DRV_OUT : REQ_OP_DRV_IN,
				 BLK_MQ_REQ_PM);
	if (IS_ERR(req)) {
		ret = PTR_ERR(req);
		goto free_buffer;
	}
	if (len) {
		ret = blk_rq_map_kern(req, dma_buf, len, GFP_NOIO);
		if (ret)
			goto free_request;
	}
	scmd = blk_mq_rq_to_pdu(req);
	scmd->cmd_len = COMMAND_SIZE(cdb[0]);
	if (cdb[0] == 0xc0 || cdb[0] == 0xd0)
		scmd->cmd_len = 16;
	memcpy(scmd->cmnd, cdb, scmd->cmd_len);
	scmd->allowed = 3;
	req->timeout = 30 * HZ;
	req->rq_flags |= RQF_QUIET;
	blk_execute_rq(req, true);
	ret = scmd->result;
	if (!ret && len && !write) {
		residual = scsi_get_resid(scmd);
		if (residual && residual <= len)
			memset(dma_buf + len - residual, 0, residual);
		memcpy(data, dma_buf, len);
	}

free_request:
	blk_mq_free_request(req);
free_buffer:
	kfree(dma_buf);
	return ret;
}

void mi_memory_hba_stats(struct ufs_hba *hba, struct mi_memory_hba_stats *out)
{
	static const enum ufs_event_type event_ids[] = {
		UFS_EVT_PA_ERR,	    UFS_EVT_DL_ERR,
		UFS_EVT_NL_ERR,	    UFS_EVT_TL_ERR,
		UFS_EVT_DME_ERR,    UFS_EVT_AUTO_HIBERN8_ERR,
		UFS_EVT_FATAL_ERR,  UFS_EVT_LINK_STARTUP_FAIL,
		UFS_EVT_RESUME_ERR, UFS_EVT_SUSPEND_ERR,
		UFS_EVT_DEV_RESET,  UFS_EVT_HOST_RESET,
		UFS_EVT_ABORT,
	};
	const struct ufs_event_hist *events = hba->ufs_stats.event;
	size_t index;

	out->state[0] = READ_ONCE(hba->outstanding_tasks);
	out->state[1] = READ_ONCE(hba->outstanding_reqs);
	out->state[2] = READ_ONCE(hba->capabilities);
	out->state[3] = READ_ONCE(hba->nutrs);
	out->state[4] = READ_ONCE(hba->nutmrs);
	out->state[5] = READ_ONCE(hba->ufs_version);
	out->state[6] = READ_ONCE(hba->irq);
	out->state[7] = READ_ONCE(hba->auto_bkops_enabled);
	out->state[8] = READ_ONCE(hba->ufshcd_state);
	out->state[9] = READ_ONCE(hba->clk_gating.state);
	out->state[10] = READ_ONCE(hba->eh_flags);
	out->state[11] = READ_ONCE(hba->intr_mask);
	out->state[12] = READ_ONCE(hba->ee_ctrl_mask);
	out->state[13] = READ_ONCE(hba->errors);
	out->state[14] = READ_ONCE(hba->uic_error);
	out->state[15] = READ_ONCE(hba->saved_err);
	out->state[16] = READ_ONCE(hba->saved_uic_err);
	out->state[17] = READ_ONCE(hba->ufs_stats.hibern8_exit_cnt);
	for (index = 0; index < ARRAY_SIZE(event_ids); index++)
		out->events[index] = READ_ONCE(events[event_ids[index]].cnt);
	for (index = 0; index < UFS_EVENT_HIST_LENGTH; index++) {
		out->pa[index] = READ_ONCE(events[UFS_EVT_PA_ERR].val[index]);
		out->dl[index] = READ_ONCE(events[UFS_EVT_DL_ERR].val[index]);
	}
}

void mi_memory_errors(struct ufs_data *out)
{
	const struct ufs_data *data = get_ufs_data();
	size_t column, row;

	if (!data)
		return;
	out->err_state = READ_ONCE(data->err_state);
	for (row = 0; row < ARRAY_SIZE(out->err_reason); row++)
		for (column = 0; column < sizeof(out->err_reason[row]);
		     column++)
			out->err_reason[row][column] =
				READ_ONCE(data->err_reason[row][column]);
}
