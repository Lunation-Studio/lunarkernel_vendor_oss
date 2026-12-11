# Qualcomm panel state source test, built in · 高通面板状态源测试（内建）

Test fixture for platform/panel_state: a built-in C feature that adds a
qcom,dsi-display node and two panel nodes to existing nodes of the QEMU device
tree, creates their platform devices, binds the display device, adds, removes
and swaps fake drm_panel objects, sets the clients through the test hook of the
feature, and calls the legacy lookup and symbol_get for the QEMU client, all
through /proc/lunar_panel_state_test. It lists three names for the legacy lookup
that the lookup must refuse and one GPL export that it must grant. To test a
long panel node name, it gives a panel node a long name for a while (the kernel
has no OF_DYNAMIC, so no node can be added).<br>
<sub>`platform/panel_state` 的测试特性。这个内建 C 特性在 QEMU 设备树的现有节点下添加一个 `qcom,dsi-display` 节点和两个面板节点，创建设备对应的平台设备，绑定显示设备，添加、移除和交换模拟的 `drm_panel` 对象，通过该特性的测试钩子设置客户端，并为 QEMU 客户端调用旧版查找和 `symbol_get`。`/proc/lunar_panel_state_test` 提供这些测试操作。它为旧版查找列出三个必须拒绝的名称和一个必须接受的 GPL 导出。为测试长面板节点名，它暂时给一个面板节点赋予长名称（内核没有 `OF_DYNAMIC`，无法添加节点）。</sub>
