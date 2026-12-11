/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * Extension points of the zram host for one OEM layer. The host calls them
 * only under CONFIG_LUNAR_MM_ZRAM_ZRAM_OEM_HOOKS; with it off the host runs
 * on its own.
 *
 * What the OEM layer owns in the host:
 * - CONFIG_LUNAR_MM_ZRAM_ZRAM_OEM_SLOT_BITS bits of the flags of every slot,
 *   from ZRAM_OEM_SHIFT up (zram_drv.h). The host never sets or clears them.
 * - oem_reserved of struct zram, CONFIG_LUNAR_MM_ZRAM_ZRAM_OEM_DEV_RESERVE
 *   bytes, zeroed when the device is added.
 * - zs_malloc(): with CONFIG_LUNAR_MM_ZRAM_ZRAM_OEM_ZS_MALLOC the OEM layer
 *   exports it in the form its stock modules were built against, and the
 *   host does not export it.
 *
 * "Slot lock held" means zram_slot_lock(); a hook called with it held
 * returns with it held.
 */
#ifndef LUNAR_ZRAM_OEM_HOOKS_H
#define LUNAR_ZRAM_OEM_HOOKS_H

#include <linux/types.h>

struct attribute_group;
struct mem_cgroup;
struct zram;

/*
 * Module init, after the devices are added. A failure undoes what the hook
 * did and fails the init. zram_oem_exit() runs before the devices are
 * removed.
 */
int zram_oem_init(void);
void zram_oem_exit(void);

/* Device attributes added to /sys/block/zram<id>/ after the host's */
extern const struct attribute_group zram_oem_attr_group;

/*
 * disksize: after the pool and the compression streams are set up and
 * memcomp decided whether it takes the device (zram->memcomp), and after the
 * slot table is allocated for a device that memcomp did not take; under the
 * init_lock held for writing. A device that memcomp took has no slot table,
 * and the hook must not fail for it. A failure fails the disksize write; the
 * host frees what it allocated.
 */
int zram_oem_meta_alloc(struct zram *zram, size_t nr_slots);
/*
 * reset: before the slots are freed, and after memcomp freed its objects and
 * cleared zram->memcomp; stops the OEM layer's users of them
 */
void zram_oem_meta_quiesce(struct zram *zram);
/* reset: after the pool and, if the device has one, the slot table are freed */
void zram_oem_meta_free(struct zram *zram);
/* reset: at the end, after the statistics are cleared */
void zram_oem_reset(struct zram *zram);

/* A page was stored in the slot (slot lock held); memcg may be NULL */
void zram_oem_slot_stored(struct zram *zram, u32 index,
			  struct mem_cgroup *memcg);
/*
 * Recompression replaced the slot's object (slot lock held). old_flags are
 * the slot's flags before the old object was freed.
 */
void zram_oem_slot_recompressed(struct zram *zram, u32 index,
				unsigned long old_flags);
/*
 * First step of every free of the slot (slot lock held). Returns the OEM
 * flags that stay set after the free: their owner clears them later.
 */
unsigned long zram_oem_slot_free(struct zram *zram, u32 index);
/*
 * Before a read of the slot (slot lock held). A negative errno fails the
 * read. *moved tells whether the object was away from the pool when the
 * read started (for the error messages only).
 */
int zram_oem_slot_read(struct zram *zram, u32 index, bool *moved);
/*
 * Whether writeback and recompression of the host skip the slot (slot lock
 * held): its object is away from the pool or on its way there.
 */
bool zram_oem_slot_busy(struct zram *zram, u32 index);

#endif
