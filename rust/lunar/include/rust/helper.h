/* SPDX-License-Identifier: GPL-2.0 */
/*
 * The marker of a helper: a function in a feature's private header whose body
 * stays in C and that Rust calls by its own name (installed as
 * include/lunar/rust/helper.h by the vendor feature rust/lunar).
 *
 *	#include <lunar/rust/helper.h>
 *
 *	LUNAR_RUST_HELPER bool walt_pipeline_cpu(int cpu)
 *	{
 *		return cpumask_test_cpu(cpu, &cpus_for_pipeline);
 *	}
 *
 * In the C files of the feature the marker is static inline, so they call the
 * helper. The object's generated glue unit defines
 * LUNAR_RUST_HELPER_DEFINE before its includes, which makes the marker empty
 * there: the unit defines every helper of the feature once, with external
 * linkage. Bindgen sees the prototypes (__BINDGEN__). The build tool reads
 * every top-level definition that starts with the marker; see the glue section
 * of the build repository's docs/reference/features.md.
 *
 * Use the marker only in a header that no other feature includes: the glue
 * unit of that feature would define the helper too, and two built-in
 * definitions do not link.
 */
#ifndef LUNAR_RUST_HELPER_H
#define LUNAR_RUST_HELPER_H

#if defined(LUNAR_RUST_HELPER_DEFINE) || defined(__BINDGEN__)
#define LUNAR_RUST_HELPER
#else
/* checkpatch: allow COMPLEX_MACRO: the marker is a storage class, which parentheses would break. */
#define LUNAR_RUST_HELPER static inline
#endif

#endif /* LUNAR_RUST_HELPER_H */
