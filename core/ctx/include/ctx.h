/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Task and process context of the lunar core: the cpuset group of every
 * thread and process, when a process entered and left top-app and was
 * frozen, the RenderThread and surfaceflinger name marks and render-chain
 * hints from providers, the processes that are visible now (top-app and
 * foreground_window), and a reference tier derived from them.
 */
#ifndef _LUNAR_CTX_H
#define _LUNAR_CTX_H

#include <linux/types.h>

struct task_struct;

enum lunar_ctx_group {
	LUNAR_CTX_GROUP_UNKNOWN = 0,
	LUNAR_CTX_GROUP_TOP_APP = 1,
	LUNAR_CTX_GROUP_FOREGROUND = 2,
	LUNAR_CTX_GROUP_BACKGROUND = 3,
	LUNAR_CTX_GROUP_SYSTEM_BACKGROUND = 4,
	LUNAR_CTX_GROUP_RESTRICTED = 5,
	LUNAR_CTX_GROUP_OTHER = 6,
	/* Visible freeform windows that are not top-app (Android 16). */
	LUNAR_CTX_GROUP_FOREGROUND_WINDOW = 7,
};

enum lunar_ctx_tier {
	LUNAR_CTX_TIER_CRITICAL = 0,
	LUNAR_CTX_TIER_FOREGROUND = 1,
	LUNAR_CTX_TIER_RECENT = 2,
	LUNAR_CTX_TIER_BACKGROUND = 3,
	LUNAR_CTX_TIER_FROZEN = 4,
	LUNAR_CTX_TIER_SYSTEM = 5,
};

#define LUNAR_CTX_RECENT_DEFAULT_S 300

/*
 * Process snapshot; 0 in a time field means never. frozen_ms is set only
 * while the process is frozen (lunar_ctx_frozen()). When no consistent
 * copy is read in 64 tries, which wait out a running write, group is
 * UNKNOWN and the times are 0.
 */
struct lunar_ctx_proc {
	enum lunar_ctx_group group;
	u32 top_enter_ms;
	u32 top_leave_ms;
	u32 frozen_ms;
};

/*
 * Render-chain hints, one bit per source, so that two sources never
 * overwrite each other. One more bit is free for a later source (such as
 * a scheduler thread group). One source at a time holds the claim of a
 * hint, and only it changes the hint's bits.
 */
enum lunar_ctx_hint {
	/* On the scene list that user space writes. */
	LUNAR_CTX_HINT_SCENE = 0,
	/* A key task of the performance HAL that produces frames. */
	LUNAR_CTX_HINT_KEYTASK = 1,
	/* A render thread of the game that the game scheduler drives. */
	LUNAR_CTX_HINT_GAME = 2,
	LUNAR_CTX_NR_HINTS = 3,
};

#define LUNAR_CTX_VISIBLE_MAX 8
#define LUNAR_CTX_DISPLAY_UNKNOWN 0xff
/* flags of struct lunar_ctx_visible; bits 2-7 are kept for providers. */
#define LUNAR_CTX_VISIBLE_TOP 0x01
#define LUNAR_CTX_VISIBLE_WINDOW 0x02

/*
 * A visible process: its process group is top-app (TOP) or
 * foreground_window (WINDOW). since_ms is when it became visible; moving
 * between the two groups keeps it. display is LUNAR_CTX_DISPLAY_UNKNOWN
 * until a provider can tell the display.
 */
struct lunar_ctx_visible {
	pid_t tgid;
	uid_t uid;
	u32 since_ms;
	u8 flags;
	u8 display;
};

/*
 * Any context. The caller holds a reference to p or is in an RCU
 * read-side section in which p is valid.
 */
enum lunar_ctx_group lunar_ctx_group(const struct task_struct *p);
/* Named RenderThread, or any hint set. */
bool lunar_ctx_render(const struct task_struct *p);
/* Bit h is set while hint h is on. */
u32 lunar_ctx_hints(const struct task_struct *p);
/*
 * CGRP_FREEZE or CGRP_FROZEN on p's default-hierarchy cgroup; takes RCU
 * itself. Not freezing(): PM freezing does not count. False for kthreads.
 */
bool lunar_ctx_frozen(const struct task_struct *p);
enum lunar_ctx_tier lunar_ctx_tier(const struct task_struct *p);
void lunar_ctx_proc(const struct task_struct *p, struct lunar_ctx_proc *out);
u32 lunar_ctx_now_ms(void);
/*
 * Any context but NMI, also with a runqueue lock or a pi_lock held. Copies
 * the newest min(max, count) visible processes to out, least recently
 * changed first, and returns how many it copied.
 */
int lunar_ctx_visible(struct lunar_ctx_visible *out, int max);

/*
 * Process context. Takes the claim of h for owner, any address that
 * identifies the source and stays valid while it holds the claim (such as
 * a static of the source); -EBUSY while any owner holds it or it is being
 * released.
 */
int lunar_ctx_hint_claim(enum lunar_ctx_hint h, const void *owner);
/*
 * Any context; the caller holds a reference to p or is in an RCU
 * read-side section in which p is valid. Changes only the bit of h, and
 * only while owner holds the claim of h; does nothing otherwise.
 */
void lunar_ctx_hint_set(struct task_struct *p, enum lunar_ctx_hint h,
			const void *owner, bool on);
/*
 * Process context; may sleep. Releases owner's claim of h: later
 * lunar_ctx_hint_set() calls of owner do nothing, the ones that already
 * passed the check finish, h is cleared on every thread, then h can be
 * claimed again. A source releases its claim before it unloads.
 */
void lunar_ctx_hint_release(enum lunar_ctx_hint h, const void *owner);

#endif /* _LUNAR_CTX_H */
