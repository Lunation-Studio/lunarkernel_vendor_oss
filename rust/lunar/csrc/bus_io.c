// SPDX-License-Identifier: GPL-2.0

#include <linux/jiffies.h>
#include <linux/module.h>
#include <linux/slab.h>

#include "bus_io.h"

int lunar_rust_helper_spi_sync_transfers(struct spi_device *spi,
					 struct spi_transfer *transfers,
					 unsigned int count,
					 unsigned int *actual_length)
{
	struct spi_message message;
	int ret;

	spi_message_init_with_transfers(&message, transfers, count);
	ret = spi_sync(spi, &message);
	*actual_length = message.actual_length;
	return ret;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_spi_sync_transfers);

void *lunar_rust_helper_kzalloc_dma(size_t size)
{
	return kzalloc(size, GFP_KERNEL | GFP_DMA);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_kzalloc_dma);

unsigned int lunar_rust_helper_tick_millis(void)
{
	return jiffies_to_msecs(jiffies);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_tick_millis);
