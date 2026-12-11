// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/export.h>
#include <linux/input.h>
#include <linux/slab.h>

#include "input.h"

#ifdef CONFIG_INPUT
int lunar_rust_helper_shim_input_connect(struct input_handler *handler,
					 struct input_dev *dev,
					 const struct input_device_id *id)
{
	struct input_handle *handle;
	int error;

	handle = kzalloc(sizeof(*handle), GFP_KERNEL);
	if (!handle)
		return -ENOMEM;

	handle->dev = dev;
	handle->handler = handler;
	/* lunar::input_handler! keeps the handle name in private. */
	handle->name = handler->private ? handler->private : handler->name;

	error = input_register_handle(handle);
	if (error)
		goto err_free;

	error = input_open_device(handle);
	if (error)
		goto err_unregister;

	return 0;
err_unregister:
	input_unregister_handle(handle);
err_free:
	kfree(handle);
	return error;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_input_connect);

void lunar_rust_helper_shim_input_disconnect(struct input_handle *handle)
{
	input_close_device(handle);
	input_unregister_handle(handle);
	kfree(handle);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_input_disconnect);
#endif /* CONFIG_INPUT */
