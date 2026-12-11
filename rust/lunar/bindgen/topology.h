/* SPDX-License-Identifier: GPL-2.0 */
/* Bindgen input only: never include this in a legacy helpers translation unit. */
#ifndef LUNAR_RUST_LUNAR_BINDGEN_TOPOLOGY_H
#define LUNAR_RUST_LUNAR_BINDGEN_TOPOLOGY_H

#include <linux/energy_model.h>
#include <linux/stddef.h>
#include <../kernel/sched/sched.h>

/*
 * Field layout of the runqueue and root domain fields that lunar::sched reads.
 * struct rq and struct root_domain stay opaque in Rust; struct sched_domain
 * and the energy model types come complete from the bindings crate, but the
 * energy model flag is a function-like macro that bindgen does not expand.
 */
enum lunar_topology_layout {
	LUNAR_TOPO_RQ_SD = offsetof(struct rq, sd),
	LUNAR_TOPO_RQ_SD_SIZE = sizeof_field(struct rq, sd),
	LUNAR_TOPO_RQ_RD = offsetof(struct rq, rd),
	LUNAR_TOPO_RQ_RD_SIZE = sizeof_field(struct rq, rd),
	LUNAR_TOPO_RD_SPAN = offsetof(struct root_domain, span),
	LUNAR_TOPO_RD_SPAN_SIZE = sizeof_field(struct root_domain, span),
	LUNAR_TOPO_RD_OVERLOADED = offsetof(struct root_domain, overloaded),
	LUNAR_TOPO_RD_OVERLOADED_SIZE =
		sizeof_field(struct root_domain, overloaded),
	LUNAR_TOPO_RD_OVERUTILIZED = offsetof(struct root_domain, overutilized),
	LUNAR_TOPO_RD_OVERUTILIZED_SIZE =
		sizeof_field(struct root_domain, overutilized),
	LUNAR_TOPO_EM_INEFFICIENT = EM_PERF_STATE_INEFFICIENT,
};

#endif
