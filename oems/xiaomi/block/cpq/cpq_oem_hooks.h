/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_OEMS_XIAOMI_BLOCK_CPQ_CPQ_OEM_HOOKS_H
#define LUNAR_OEMS_XIAOMI_BLOCK_CPQ_CPQ_OEM_HOOKS_H

struct task_struct;

/* Called once before the elevator registers. Returns 0 or a negative errno. */
int cpq_oem_start(void);
/* Called once after the elevator and policy unregister. May sleep. */
void cpq_oem_stop(void);
/*
 * The level, 0 to 4, that the extension gives task, or a negative value to
 * classify it as usual. Called in atomic context for the current task.
 */
int cpq_oem_task_level(struct task_struct *task);

#endif /* LUNAR_OEMS_XIAOMI_BLOCK_CPQ_CPQ_OEM_HOOKS_H */
