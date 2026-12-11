/* SPDX-License-Identifier: GPL-2.0 */
/* The glue entries of millet_hs. */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_HS_MAIN_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_HS_MAIN_H

#include "../../common/abi.h"

int mh_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
void mh_init_rust(struct millet_sock *sock);

/* Trampolines that the generated glue defines (#[lunar::c_fn]). */
int mh_send(struct task_struct *t, struct millet_data *d,
	    struct millet_sock *s);
void mh_init(struct millet_sock *s);

#endif
