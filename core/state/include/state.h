/* SPDX-License-Identifier: GPL-2.0 */
/*
 * State center of the lunar core: six system-wide state items (display,
 * charging, thermal, top_app, category, power_mode), each fed by up to four
 * providers of different priorities, read in any context (top_app not in
 * NMI), and announced to subscribers in process context once the value is
 * stable.
 */
#ifndef LUNAR_STATE_H
#define LUNAR_STATE_H

#include <linux/bits.h>
#include <linux/notifier.h>
#include <linux/types.h>

enum lunar_state_topic {
	LUNAR_STATE_DISPLAY = 0,
	LUNAR_STATE_CHARGING = 1,
	LUNAR_STATE_THERMAL = 2,
	LUNAR_STATE_TOP_APP = 3,
	LUNAR_STATE_CATEGORY = 4,
	LUNAR_STATE_POWER_MODE = 5,
	LUNAR_STATE_NR_TOPICS = 6,
};

/* Every topic: 0 means unknown. */
#define LUNAR_STATE_UNKNOWN 0

/* display */
#define LUNAR_DISPLAY_OFF 1
#define LUNAR_DISPLAY_DOZE 2
#define LUNAR_DISPLAY_ON 3

/* charging: bits 0-7 kind, bit 8 battery charging */
#define LUNAR_CHARGING_NONE 1
#define LUNAR_CHARGING_WIRED 2
#define LUNAR_CHARGING_WIRELESS 3
#define LUNAR_CHARGING_KIND_MASK 0xffULL
#define LUNAR_CHARGING_ACTIVE BIT_ULL(8)

/* thermal: level + 1 */
#define LUNAR_THERMAL_LEVEL(v) ((v) - 1)

/* top_app: bits 0-31 tgid, bits 32-62 uid; NONE = known, no top app */
#define LUNAR_TOP_APP_NONE BIT_ULL(63)
#define LUNAR_TOP_APP_TGID(v) ((pid_t)((v) & 0xffffffffULL))
#define LUNAR_TOP_APP_UID(v) ((uid_t)(((v) >> 32) & 0x7fffffffULL))

/* category */
#define LUNAR_CATEGORY_GAME 1
#define LUNAR_CATEGORY_VIDEO 2
#define LUNAR_CATEGORY_CAMERA 3
#define LUNAR_CATEGORY_NAVIGATION 4
/* Known to be none of the above, as user space reports it. */
#define LUNAR_CATEGORY_OTHER 5

/* power_mode: the power mode that the user chose for the focused app */
#define LUNAR_POWER_MODE_POWERSAVE 1
#define LUNAR_POWER_MODE_BALANCE 2
/* Reserved for later: the daemon does not report it yet. */
#define LUNAR_POWER_MODE_PERFORMANCE 3

/* GENERIC 0-9: sources that are not vendor-specific. */
#define LUNAR_STATE_PRIO_GENERIC 0
/* The user-space state daemon (core/userd), in the GENERIC class. */
#define LUNAR_STATE_PRIO_USERSPACE 5
#define LUNAR_STATE_PRIO_SOC 10
#define LUNAR_STATE_PRIO_OEM 20
#define LUNAR_STATE_PRIO_TEST 30

/* Passed as data to notifier_call; action is the topic. */
struct lunar_state_event {
	u32 topic;
	u32 since_ms;
	u64 value;
	u64 prev;
};

struct lunar_state_top_app {
	pid_t tgid;
	uid_t uid;
	u32 since_ms;
};

struct lunar_state_provider {
	/* [a-z0-9_]{1,15}; copied by provider_add, not referenced after it. */
	const char *name;
	u8 priority;
	/* Private to core/state. */
	u8 topic;
	bool reported;
	char name_copy[16];
	u64 value;
};

/* Any context. */
u64 lunar_state_get(enum lunar_state_topic topic);
u64 lunar_state_get_raw(enum lunar_state_topic topic);
u32 lunar_state_since_ms(enum lunar_state_topic topic);
/*
 * Any context but NMI: it retries a sequence count that the work item
 * writes with interrupts off, which an NMI on that CPU would wait for
 * forever.
 */
bool lunar_state_top_app(struct lunar_state_top_app *out);

/*
 * Process context; callbacks run in process context and may sleep. A
 * callback must not unregister a block of its own topic: unregistering
 * waits for the running callbacks, its own included.
 */
int lunar_state_register(enum lunar_state_topic topic,
			 struct notifier_block *nb);
int lunar_state_unregister(enum lunar_state_topic topic,
			   struct notifier_block *nb);

/*
 * add/remove: process context; add returns -EINVAL for a bad name and
 * -ENOSPC when the topic has four providers already.
 * report: any context except NMI, and not with a runqueue lock or a
 * task's pi_lock held (scheduler hooks): a change queues a work item,
 * which may wake a worker.
 */
int lunar_state_provider_add(enum lunar_state_topic topic,
			     struct lunar_state_provider *p);
void lunar_state_provider_remove(struct lunar_state_provider *p);
void lunar_state_report(struct lunar_state_provider *p, u64 value);

#endif /* LUNAR_STATE_H */
