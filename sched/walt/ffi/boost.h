/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_BOOST_H
#define LUNAR_SCHED_WALT_BOOST_H

#include <linux/types.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

enum walt_boost_abi {
	WALT_BOOST_CONSERVATIVE_TOPAPP =
		SOC_ENABLE_CONSERVATIVE_BOOST_TOPAPP_BIT,
	WALT_BOOST_CONSERVATIVE_FG = SOC_ENABLE_CONSERVATIVE_BOOST_FG_BIT,
};

void rust_do_trace_sched_set_boost(int type);

#ifndef __BINDGEN__
#include "../trace.h"
#include "../walt_lunar_boost.h"

LUNAR_RUST_HELPER struct walt_task_group *
walt_boost_group(struct task_group *tg)
{
	return (struct walt_task_group *)tg->android_vendor_data1;
}

LUNAR_RUST_HELPER bool walt_boost_soc_feat(unsigned long feat)
{
	return soc_feat(feat);
}

LUNAR_RUST_HELPER bool walt_boost_hmp_capable(void)
{
	return hmp_capable();
}

LUNAR_RUST_HELPER void walt_boost_frequency_aggregation(bool enable)
{
	walt_enable_frequency_aggregation(enable);
}

LUNAR_RUST_HELPER unsigned int walt_boost_report(unsigned int prev,
						 unsigned int next)
{
	return walt_lunar_boost_sched_boost(prev, next);
}
#endif

#endif
