# Stand-in for the Qualcomm panel notifier module · 高通 panel notifier 模块的替身

Test fixture for platform/panel_state: a module named panel_event_notifier that
exports the stock register, unregister and trigger functions with the stock
checks and nine client slots, and is driven through
/proc/lunar_test_panel_notifier by the QEMU client. It also exports empty
functions that the legacy lookup must refuse or, for one listed GPL export,
grant, and a second module with a proprietary license exports one more.<br>
<sub>`platform/panel_state` 的测试特性。名为 `panel_event_notifier` 的模块导出原厂的注册、注销和触发函数，保留原厂的检查和九个客户端槽位，由 QEMU 客户端通过 `/proc/lunar_test_panel_notifier` 驱动。它还导出一些空函数，旧版查找必须拒绝这些函数，但要接受其中一个列入清单的 GPL 导出。另一个采用专有许可证的模块还导出一个空函数。</sub>
