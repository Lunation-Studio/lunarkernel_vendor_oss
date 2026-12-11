/* SPDX-License-Identifier: GPL-2.0-only */
/* The records and calls shared by pages.c and the Rust half. */

#ifndef LUNAR_OEMS_XIAOMI_MM_LB_PAGES_H
#define LUNAR_OEMS_XIAOMI_MM_LB_PAGES_H

#include <linux/types.h>

#ifdef __BINDGEN__
#include <linux/seq_file.h>
#include <linux/timekeeping.h>
#endif

struct mm_struct;
struct seq_file;

struct lb_observation {
	u64 ino;
	u64 dev;
	s64 sec;
	s64 nsec;
	u64 pages;
	u64 first;
	u64 end;
	u8 path[256];
};

struct lb_mapping {
	u64 addr;
	u64 end;
	u64 ino;
	u64 dev;
	u64 pgoff;
};

struct lb_target {
	struct mm_struct *mm;
	u64 start;
	u64 exec;
};

struct lb_options {
	u64 swapin_us;
	u64 lock_us;
	u32 segments;
	u32 apps;
	bool fadvise;
	bool mark_anon;
	bool stop_swapin;
	bool stop_lock;
	bool only_collect;
	bool pinfile;
	bool filetype;
};

int lunar_lb_start(void);
void lunar_lb_stop(void);
void lunar_lb_options(struct lb_options *options);
int lunar_lb_target_get(u32 pid, u32 uid, struct lb_target *target);
void lunar_lb_target_put(struct mm_struct *mm);
int lunar_lb_walk(struct mm_struct *mm, void *snapshot, bool mark_anon);
int lunar_lb_advise(struct mm_struct *mm, const struct lb_mapping *range,
		    u64 lock_limit_us, u64 *lock_elapsed_ns);
int lunar_lb_add_mapping(void *snapshot, const struct lb_mapping *range,
			 bool anon);
bool lunar_lb_collecting(u32 pid, u32 uid);
void lunar_lb_observe(u32 pid, u32 uid, const struct lb_observation *obs);
void lunar_lb_mm_dead(struct mm_struct *mm);
long lunar_lb_ioctl(u32 nr, void __user *arg);
int lunar_lb_show(struct seq_file *seq, bool hot);

#endif
