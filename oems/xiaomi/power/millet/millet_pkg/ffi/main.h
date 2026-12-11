/* SPDX-License-Identifier: GPL-2.0 */
/*
 * The glue entries of millet_pkg.
 * These headers give the glue unit the complete types it needs to
 * preserve the export CRCs.
 */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_PKG_MAIN_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_PKG_MAIN_H

#include <linux/ip.h>
#include <linux/ipv6.h>
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/netfilter.h>
#include <linux/netfilter_ipv4.h>
#include <linux/netfilter_ipv6.h>
#include <net/ipv6.h>
#include <net/net_namespace.h>
#include <net/request_sock.h>
#include <net/sock.h>

#include "../../common/abi.h"

int find_and_clear_piduid(u32 srcuid, struct task_struct *src, u32 dstuid);

int mp_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
void mp_init_rust(struct millet_sock *sock);

/* Trampolines that the generated glue defines (#[lunar::c_fn]). */
int mp_send(struct task_struct *t, struct millet_data *d,
	    struct millet_sock *s);
void mp_init(struct millet_sock *s);

#endif
