/* SPDX-License-Identifier: GPL-2.0 */
/*
 * The background check of the Xiaomi SFI tag limit. block/blk.h
 * (patches/android16-6.12/0001) declares lunar_sfi_background_task() for
 * blk_mq_get_tag(); the generated glue defines it and calls the Rust body.
 * Including block/blk.h makes the compiler check that both prototypes agree.
 */
#ifndef LUNAR_OEMS_XIAOMI_BLOCK_SFI_TAG_LIMIT_SFI_H
#define LUNAR_OEMS_XIAOMI_BLOCK_SFI_TAG_LIMIT_SFI_H

#include <linux/types.h>
#include <../block/blk.h>

bool lunar_sfi_background_task(void);

bool lunar_sfi_background_task_rust(void);

#endif
