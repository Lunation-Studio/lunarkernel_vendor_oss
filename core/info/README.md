# core/info: LunarKernel version information in sysfs · sysfs 里的 LunarKernel 版本信息

Read-only files under /sys/kernel/lunar/ that tell which LunarKernel release is
running.<br>
<sub>在 `/sys/kernel/lunar/` 下提供只读文件，用于查看正在运行的 LunarKernel 发行版本。</sub>

## Interface · 接口

- `/sys/kernel/lunar/version`
- `/sys/kernel/lunar/flavor`
- `/sys/kernel/lunar/kmi`
- `/sys/kernel/lunar/source`
- `/sys/kernel/lunar/module_blocklist`

`module_blocklist` lists the kernel blocklist of the build, one name per line: the names in
`CONFIG_LUNAR_CORE_BLOCKLIST_NAMES`, which the module-blocklist plugin
([`plugins/module-blocklist`](../../plugins/module-blocklist/)) sets for
[`core/blocklist`](../blocklist/). It is empty when the build does not select `core/blocklist`.
The value comes from the kernel config, so the built-in and the module form read it alike.<br>
<sub>`module_blocklist` 列出构建的内核黑名单，每行一个名字：也就是 `CONFIG_LUNAR_CORE_BLOCKLIST_NAMES`里的名字，由 module-blocklist 插件（[`plugins/module-blocklist`](../../plugins/module-blocklist/)）为[`core/blocklist`](../blocklist/) 设置。构建没有选中 `core/blocklist` 时为空。这个值来自内核配置，所以内建和模块两种形态读到的一样。</sub>
