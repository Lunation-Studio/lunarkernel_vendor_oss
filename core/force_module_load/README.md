# Force module loading · 强制加载模块

Loads every module without the modversions and vermagic checks: a load_module()
patch plus CONFIG_MODULE_FORCE_LOAD. Unsafe; a profile turns it on with [unsafe]
force_module_load = true.<br>
<sub>加载所有模块时跳过 modversions 和 vermagic 检查，由 `load_module()` 补丁和 `CONFIG_MODULE_FORCE_LOAD` 实现。此操作不安全，可在 profile 的 `[unsafe]` 中设置 `force_module_load = true` 启用。</sub>
