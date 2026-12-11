/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_XIAOMI_MI_THERMAL_PROVIDERS_H
#define LUNAR_XIAOMI_MI_THERMAL_PROVIDERS_H
#include <linux/build_bug.h>
#include <linux/stddef.h>
#include <linux/types.h>
struct drm_panel;
/* Names are part of the panel kCFI type; numeric values follow the stock API.
 * Provider entry hashes (popsicle vendor_boot): register 0x9157a80f,
 * unregister 0x0ef81b7d; scene 0x454a91cb, event 0x8e87571f.
 * The MCA declarations are void, NOT int.
 */
enum panel_event_notifier_tag {
	PANEL_EVENT_NOTIFICATION_NONE = 0,
	PANEL_EVENT_NOTIFICATION_PRIMARY = 1,
	PANEL_EVENT_NOTIFICATION_SECONDARY = 2,
};

enum panel_event_notifier_client {
	PANEL_EVENT_NOTIFIER_CLIENT_MHT_THERMAL = 6,
};

/*
 * Event 1 turns the panel off and 2 turns it on, as in the stock callback
 * and <lunar/panel_state.h>. That header declares the same stock types with
 * other contents, so the two headers never share a compilation unit.
 */
enum panel_event_notification_type {
	DRM_PANEL_EVENT_NONE = 0,
	DRM_PANEL_EVENT_BLANK = 1,
	DRM_PANEL_EVENT_UNBLANK = 2,
	DRM_PANEL_EVENT_BLANK_LP = 3,
};

struct panel_event_notifier_data {
	int old_fps;
	int new_fps;
	bool early_trigger;
};

struct panel_event_notification {
	enum panel_event_notification_type notif_type;
	struct panel_event_notifier_data notif_data;
	struct drm_panel *panel;
};

/* Only these fields are accessed; they must match the ARM64 stock layout. */
static_assert(offsetof(struct panel_event_notification, notif_type) == 0);
static_assert(offsetof(struct panel_event_notification,
		       notif_data.early_trigger) == 12);
static_assert(offsetof(struct panel_event_notification, panel) == 16);
typedef void (*panel_event_notifier_handler)(enum panel_event_notifier_tag,
					     struct panel_event_notification *,
					     void *);
void *panel_event_notifier_register(enum panel_event_notifier_tag tag,
				    enum panel_event_notifier_client client,
				    struct drm_panel *panel,
				    panel_event_notifier_handler handler,
				    void *data);
void panel_event_notifier_unregister(void *cookie);
void mca_smartchg_set_scene(int scene);
void mca_event_block_notify(unsigned int type, unsigned long event, void *data);
#endif
