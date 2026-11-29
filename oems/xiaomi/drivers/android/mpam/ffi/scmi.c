// SPDX-License-Identifier: GPL-2.0-only

#include <linux/lunar_rust_export.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/scmi_protocol.h>

#include "mpam.h"

#define QCOM_SCMI_VENDOR_PROTOCOL 0x80
#define MPAM_ALGO 0x4d50414d4558544eULL
#define MPAM_CACHE_PORTION 1

struct qcom_scmi_vendor_ops {
	int (*set_param)(const struct scmi_protocol_handle *handle, void *buf,
			 u64 algo, u32 param, size_t size);
	int (*get_param)(const struct scmi_protocol_handle *handle, void *buf,
			 u64 algo, u32 param, size_t tx_size, size_t rx_size);
};

/* Set by the Rust half once the CPU limit, the transport and sysfs are ready. */
LUNAR_RUST_EXPORT_VAR_GPL(int, mpam_arch_initd, 0);

/* Serializes requests and percent updates against transport removal. */
static DEFINE_MUTEX(xiaomi_mpam_scmi_lock);
static const struct qcom_scmi_vendor_ops *mpam_ops;
static struct scmi_protocol_handle *mpam_handle;

void xiaomi_mpam_lock(void)
{
	mutex_lock(&xiaomi_mpam_scmi_lock);
}

void xiaomi_mpam_unlock(void)
{
	mutex_unlock(&xiaomi_mpam_scmi_lock);
}

int xiaomi_mpam_xfer(u8 *payload, bool set)
{
	lockdep_assert_held(&xiaomi_mpam_scmi_lock);
	if (!mpam_ops)
		return -ENODEV;
	if (set)
		return mpam_ops->set_param(mpam_handle, payload, MPAM_ALGO,
					   MPAM_CACHE_PORTION, 16);
	return mpam_ops->get_param(mpam_handle, payload, MPAM_ALGO,
				   MPAM_CACHE_PORTION, sizeof(u32),
				   sizeof(u64));
}

static int mpam_scmi_probe(struct scmi_device *sdev)
{
	struct scmi_protocol_handle *handle;
	const struct qcom_scmi_vendor_ops *ops;
	struct device_node *mailbox;
	bool cpucp;

	mailbox = of_parse_phandle(sdev->handle->dev->of_node, "mboxes", 0);
	cpucp = of_device_is_compatible(mailbox, "qcom,cpucp");
	of_node_put(mailbox);
	if (!cpucp)
		return -ENODEV;
	ops = sdev->handle->devm_protocol_get(sdev, QCOM_SCMI_VENDOR_PROTOCOL,
					      &handle);
	if (IS_ERR(ops))
		return PTR_ERR(ops);

	guard(mutex)(&xiaomi_mpam_scmi_lock);
	if (mpam_ops)
		return -EBUSY;
	mpam_ops = ops;
	mpam_handle = handle;
	xiaomi_mpam_defaults();
	return 0;
}

static void mpam_scmi_remove(struct scmi_device *sdev)
{
	guard(mutex)(&xiaomi_mpam_scmi_lock);
	mpam_ops = NULL;
	mpam_handle = NULL;
}

static const struct scmi_device_id mpam_scmi_ids[] = {
	{ .protocol_id = QCOM_SCMI_VENDOR_PROTOCOL,
	  .name = "xiaomi-mpam-cache" },
	{}
};

static struct scmi_driver mpam_scmi_driver = {
	.name = "xiaomi-mpam-cache",
	.probe = mpam_scmi_probe,
	.remove = mpam_scmi_remove,
	.id_table = mpam_scmi_ids,
	.driver.suppress_bind_attrs = true,
};

int xiaomi_mpam_register_scmi(void)
{
	return scmi_driver_register(&mpam_scmi_driver, THIS_MODULE,
				    KBUILD_MODNAME);
}

void xiaomi_mpam_unregister_scmi(void)
{
	scmi_driver_unregister(&mpam_scmi_driver);
}

MODULE_SOFTDEP("pre: qcom_scmi_vendor");
