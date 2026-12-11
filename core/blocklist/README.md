# Kernel-side module blocklist · 内核模块阻止列表

load_module() skips the modules on the list and returns 0, so user space that
loads every vendor module keeps working.<br>
<sub>`load_module()` 跳过列表中的模块并返回 0，使逐个加载所有 vendor 模块的用户空间程序仍能正常运行。</sub>

The feature names its plugin, `module-blocklist` (`plugin` in manifest.toml): only
that plugin selects it and sets the list, from the profile's blocked modules,
the shared lists and the stock modules that built-in features replace. Profiles
and board layers do not name it.<br>
<sub>本特性点名它的插件 `module-blocklist`（manifest.toml 的 `plugin`）：只有这个插件选入本特性并设定列表，列表来自 profile 屏蔽的模块、公共列表和内建特性替换的原厂模块。profile 和板层不写它。</sub>
