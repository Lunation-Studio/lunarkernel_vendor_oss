/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Testing only: injection point of the Qualcomm panel state source, defined
 * only with CONFIG_LUNAR_PLATFORM_PANEL_STATE_TEST_HOOKS, which only test
 * fixtures select.
 */
#ifndef LUNAR_PANEL_STATE_TEST_H
#define LUNAR_PANEL_STATE_TEST_H

/*
 * Testing only. Use these clients and DT node names instead of the boot
 * parameters (NULL name: none, which leaves the secondary slot without a
 * panel; negative client: slot off) for the slots that are not registered,
 * failed ones included, which are cleared, and scan now. The names are
 * copied. Process context.
 */
void lunar_panel_state_test_configure(int primary_client,
				      const char *primary_panel,
				      int secondary_client,
				      const char *secondary_panel);

#endif /* LUNAR_PANEL_STATE_TEST_H */
