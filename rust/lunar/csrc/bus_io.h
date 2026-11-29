/* SPDX-License-Identifier: GPL-2.0 */
#ifndef _LUNAR_BUS_IO_H
#define _LUNAR_BUS_IO_H

#include <linux/spi/spi.h>

int lunar_rust_helper_spi_sync_transfers(struct spi_device *spi,
					 struct spi_transfer *transfers,
					 unsigned int count,
					 unsigned int *actual_length);
void *lunar_rust_helper_kzalloc_dma(size_t size);
unsigned int lunar_rust_helper_tick_millis(void);

#endif
