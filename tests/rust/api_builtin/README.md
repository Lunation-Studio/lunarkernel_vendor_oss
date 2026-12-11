# Lunar Rust permanent module check, built in · Lunar Rust 常驻模块检查（内建）

Test fixture for the built-in arm of a permanent lunar::module!: at boot it
attaches a permanent vendor hook, checks that other data gets EBUSY and prints
lunar_api_builtin: ok.<br>
<sub>测试常驻 `lunar::module!` 的内建分支。启动时挂接一个永久 vendor hook，检查其他数据是否收到 `EBUSY`，并打印 `lunar_api_builtin: ok`。</sub>
