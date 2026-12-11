/* SPDX-License-Identifier: GPL-2.0 */
/*
 * The default connect and disconnect callbacks of lunar::input::Handler, built
 * on both branches when the kernel has CONFIG_INPUT built in. A separate
 * translation unit, so that the DWARF and CRCs of the other helper exports
 * stay as they are. Every function is exported GPL-only as
 * lunar_rust_helper_<name>; bindgen strips the prefix.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_INPUT_H
#define LUNAR_RUST_LUNAR_CSRC_INPUT_H

struct input_dev;
struct input_device_id;
struct input_handle;
struct input_handler;

/*
 * struct input_handler.connect: allocates a handle, registers it and opens
 * the device, as the connect callback of a handler that only reads events
 * does. The handle is named after the handler, or takes the name in
 * handler->private when that is set: lunar::input::Handler keeps its
 * `handle:` name there and leaves it NULL otherwise.
 */
int lunar_rust_helper_shim_input_connect(struct input_handler *handler,
					 struct input_dev *dev,
					 const struct input_device_id *id);
/*
 * struct input_handler.disconnect: closes the device, unregisters the handle
 * and frees it.
 */
void lunar_rust_helper_shim_input_disconnect(struct input_handle *handle);

#endif /* LUNAR_RUST_LUNAR_CSRC_INPUT_H */
