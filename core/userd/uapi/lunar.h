/* SPDX-License-Identifier: GPL-2.0 WITH Linux-syscall-note */
/*
 * User-space interface of /dev/lunar, the single node through which the
 * LunarKernel daemon talks to the kernel. The kernel does not include this
 * header; it is for the daemon and the tests, and the kernel side checks
 * the same values at compile time.
 *
 * Commands are grouped by number: 0x01-0x0f concern the node, 0x10-0x1f
 * the system state that the daemon reports (STATE), 0x20-0x2f are reserved
 * for per-app profiles (PROFILE). Every command counts against a limit of 64 per
 * second on the open file; one over it fails with EAGAIN before anything
 * else and changes nothing. Otherwise: a number that is not defined here
 * fails with ENOTTY. Send LUNAR_HELLO first: the STATE commands fail with
 * EPROTO until a HELLO with abi == LUNAR_ABI succeeded on the open file,
 * and a HELLO that is not throttled but fails drops the handshake again.
 * Closing the last descriptor of the file removes everything the daemon
 * reported.
 *
 * The node installs compat_ptr_ioctl, so 32-bit callers use the same
 * numbers and structures. Every structure therefore holds only __u32 and
 * __u64 fields with no implicit padding, and a pointer in a later
 * structure is passed as a __u64.
 *
 * Open the node with O_CLOEXEC and never hand the descriptor to another
 * process: a descriptor that another process holds keeps the session and
 * its values alive after the daemon dies, so the fallback does not happen,
 * and a restarted daemon gets EBUSY.
 */
#ifndef LUNAR_CORE_USERD_UAPI_LUNAR_H
#define LUNAR_CORE_USERD_UAPI_LUNAR_H

#include <linux/ioctl.h>
#include <linux/types.h>

#define LUNAR_ABI 1

/* Bits of lunar_hello.features: the commands this kernel takes. */
#define LUNAR_FEAT_STATE_CATEGORY 0x1U
#define LUNAR_FEAT_STATE_THERMAL 0x2U
#define LUNAR_FEAT_STATE_VISIBLE 0x4U
#define LUNAR_FEAT_STATE_SYSAPP 0x8U
#define LUNAR_FEAT_STATE_POWER_MODE 0x10U

struct lunar_hello {
	__u32 abi; /* in: LUNAR_ABI */
	__u32 flags; /* in: 0 */
	__u32 kabi; /* out: the kernel's ABI version */
	__u32 features; /* out: LUNAR_FEAT_* */
	__u32 max_displays; /* out: LUNAR_STATE_VISIBLE_MAX_DISPLAYS */
	__u32 max_entries; /* out: LUNAR_STATE_VISIBLE_MAX_ENTRIES */
};

/*
 * The visible tasks on every logical display, as a whole table that
 * replaces the previous one. An entry names a process by its thread group
 * ID in the caller's PID namespace, or only an app by its uid (tgid 0).
 * The uid is the kernel uid, not mapped through any user namespace. GKI
 * kernels have a single PID namespace.
 *
 * The kernel refuses the whole table (EINVAL) when nr or reserved is out
 * of range, an entry breaks a rule given at its field, or the table has
 * more than LUNAR_STATE_VISIBLE_MAX_DISPLAYS displays. Then it looks each
 * entry up: an entry whose tgid names no thread group leader with that
 * real uid is dropped and counted, and the command still succeeds. A
 * zombie that is not reaped yet still counts as the process.
 *
 * A later layout, for example one with a field per entry, gets a new
 * command number and a new LUNAR_FEAT_* bit.
 */
#define LUNAR_STATE_VISIBLE_MAX_DISPLAYS 4
#define LUNAR_STATE_VISIBLE_MAX_ENTRIES 32

/* lunar_state_visible_entry.mode */
#define LUNAR_STATE_VISIBLE_MODE_UNKNOWN 0
#define LUNAR_STATE_VISIBLE_MODE_FULLSCREEN 1
#define LUNAR_STATE_VISIBLE_MODE_SPLIT 2
#define LUNAR_STATE_VISIBLE_MODE_FREEFORM 3
#define LUNAR_STATE_VISIBLE_MODE_PIP 4

/* lunar_state_visible_entry.flags */
/* The focused task of its display; at most one entry per display. */
#define LUNAR_STATE_VISIBLE_FOCUS 0x1U
/* The focused task of the system; at most one entry, which also has FOCUS. */
#define LUNAR_STATE_VISIBLE_FOCUS_GLOBAL 0x2U

struct lunar_state_visible_entry {
	__u32 display; /* the logical display ID; not 0xffffffff */
	__u32 tgid; /* the process, or 0 when only the uid is known */
	__u32 uid; /* the process's real uid; not 0xffffffff */
	__u32 mode; /* LUNAR_STATE_VISIBLE_MODE_* */
	__u32 flags; /* LUNAR_STATE_VISIBLE_* */
};

struct lunar_state_visible {
	__u32 nr; /* entries in use, 0 to LUNAR_STATE_VISIBLE_MAX_ENTRIES */
	__u32 reserved; /* 0 */
	/* Only the first nr entries are read. */
	struct lunar_state_visible_entry entry[LUNAR_STATE_VISIBLE_MAX_ENTRIES];
};

/*
 * The system apps among appIds 10000 to 19999 (appId = uid % 100000), as a
 * whole bitmap that replaces the previous one. Bit i of the array, bit
 * i % 32 of bits[i / 32], is set when appId 10000 + i is a system app; the
 * bits from 10000 on must be 0.
 */
#define LUNAR_STATE_SYSAPP_FIRST 10000
#define LUNAR_STATE_SYSAPP_COUNT 10000
#define LUNAR_STATE_SYSAPP_WORDS 313

struct lunar_state_sysapp {
	__u32 reserved; /* 0 */
	__u32 bits[LUNAR_STATE_SYSAPP_WORDS];
};

#define LUNAR_IOC_MAGIC 'Y'

/* Node: 0x01-0x0f. */
#define LUNAR_HELLO _IOWR(LUNAR_IOC_MAGIC, 0x01, struct lunar_hello)

/* STATE: 0x10-0x1f. */
/* In: the category in the encoding of core/state, 0 (unknown) to 5 (other). */
#define LUNAR_STATE_SET_CATEGORY _IOW(LUNAR_IOC_MAGIC, 0x10, __u32)
/* In: 0 for unknown, or the thermal level + 1, 1 to 7. */
#define LUNAR_STATE_SET_THERMAL _IOW(LUNAR_IOC_MAGIC, 0x11, __u32)
/* In: the visible tasks; entries that name no process are dropped. */
#define LUNAR_STATE_SET_VISIBLE \
	_IOW(LUNAR_IOC_MAGIC, 0x12, struct lunar_state_visible)
/* In: the system apps. */
#define LUNAR_STATE_SET_SYSAPP \
	_IOW(LUNAR_IOC_MAGIC, 0x13, struct lunar_state_sysapp)
/*
 * In: the power mode that the user chose for the focused app, in the encoding
 * of core/state: 0 (unknown), 1 (powersave), 2 (balance) or 3 (performance,
 * reserved for later).
 */
#define LUNAR_STATE_SET_POWER_MODE _IOW(LUNAR_IOC_MAGIC, 0x14, __u32)

/* PROFILE: 0x20-0x2f, reserved; nothing is defined yet. */

#endif /* LUNAR_CORE_USERD_UAPI_LUNAR_H */
