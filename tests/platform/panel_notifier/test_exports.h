/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Empty exports of the panel notifier fixture that the legacy lookup of
 * rust/lunar is tested with; they only exist to be looked up. Installed as
 * include/lunar/test_panel_notifier.h for the built-in fixture
 * tests/platform/panel_state, which lists some of them: built-in code never
 * links them, the list only needs the declarations.
 */
#ifndef LUNAR_TEST_PANEL_NOTIFIER_H
#define LUNAR_TEST_PANEL_NOTIFIER_H

/* EXPORT_SYMBOL, listed by no one. */
void lunar_test_panel_unlisted(void);
/* EXPORT_SYMBOL_GPL, listed by no one. */
void lunar_test_panel_gpl(void);
/* EXPORT_SYMBOL_GPL, listed for this module. */
void lunar_test_panel_gpl_listed(void);
/* EXPORT_SYMBOL, listed for another module. */
void lunar_test_panel_wrong_owner(void);
/* EXPORT_SYMBOL of a module with a proprietary license, listed for it. */
void lunar_test_panel_proprietary(void);

#endif /* LUNAR_TEST_PANEL_NOTIFIER_H */
