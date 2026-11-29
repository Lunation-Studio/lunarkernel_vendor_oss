/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Interface of the Qualcomm panel_event_notifier module as its binaries
 * implement it. The kernel never links these functions: the panel state
 * source binds panel_event_notifier_register and _unregister at run time
 * with LUNAR_LATE_SYMBOL_LEGACY(), and a test fixture defines them. The tag
 * and client enum names and the notification struct name are part of the
 * kCFI type of the calls, so they must stay exactly as they are.
 */
#ifndef _LUNAR_PANEL_STATE_H
#define _LUNAR_PANEL_STATE_H

#include <linux/build_bug.h>
#include <linux/stddef.h>
#include <linux/types.h>

struct drm_panel;

enum panel_event_notifier_tag {
	PANEL_EVENT_NOTIFICATION_NONE = 0,
	PANEL_EVENT_NOTIFICATION_PRIMARY = 1,
	PANEL_EVENT_NOTIFICATION_SECONDARY = 2,
};

/* Client slots 0 to 8; which client uses which slot differs between builds. */
enum panel_event_notifier_client {
	PANEL_EVENT_NOTIFIER_CLIENT_MAX = 9,
};

/* Values above FPS_CHANGE are vendor extensions. */
enum panel_event_notification_type {
	DRM_PANEL_EVENT_NONE = 0,
	DRM_PANEL_EVENT_BLANK = 1,
	DRM_PANEL_EVENT_UNBLANK = 2,
	DRM_PANEL_EVENT_BLANK_LP = 3,
	DRM_PANEL_EVENT_FPS_CHANGE = 4,
};

struct panel_event_notifier_data {
	u32 old_fps;
	u32 new_fps;
	bool early_trigger;
};

struct panel_event_notification {
	enum panel_event_notification_type notif_type;
	struct panel_event_notifier_data notif_data;
	struct drm_panel *panel;
};

static_assert(offsetof(struct panel_event_notification, notif_type) == 0);
static_assert(offsetof(struct panel_event_notification,
		       notif_data.early_trigger) == 12);
static_assert(offsetof(struct panel_event_notification, panel) == 16);
static_assert(sizeof(struct panel_event_notification) == 24);

typedef void (*panel_event_notifier_handler)(
	enum panel_event_notifier_tag tag,
	struct panel_event_notification *notification, void *pvt_data);

/*
 * Returns a cookie, ERR_PTR(-EINVAL) for a bad tag, client or handler, or
 * ERR_PTR(-EEXIST) when the client slot is taken.
 */
void *panel_event_notifier_register(enum panel_event_notifier_tag tag,
				    enum panel_event_notifier_client client,
				    struct drm_panel *panel,
				    panel_event_notifier_handler handler,
				    void *pvt_data);
/* Does not wait for a handler that is already running. */
void panel_event_notifier_unregister(void *cookie);
/* Calls the handler of every slot registered for this tag and panel. */
void panel_event_notification_trigger(
	enum panel_event_notifier_tag tag,
	struct panel_event_notification *notification);

#endif /* _LUNAR_PANEL_STATE_H */
