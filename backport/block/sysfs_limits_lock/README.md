# backport/block/sysfs_limits_lock

Mainline 6e51a1279cd6 (block queue sysfs reads take `q->limits_lock`), android16-6.12 only (r66 already has it). It is split out of `backport/block/block_fixes` because the Xiaomi `oems/xiaomi/block/sfi_tag_limit` patch rewrites the same `max_discard_segments` attribute line in `block/blk-sysfs.c`, so the two patches cannot both apply. The Xiaomi feature's manifest declares the symmetric conflict. Put it after `backport/block/block_fixes` in a profile. Off by default (`[preset] enable = false`): a profile turns it on by listing it and setting `CONFIG_LUNAR_BACKPORT_BLOCK_SYSFS_LIMITS_LOCK=y`. One patch per upstream commit, patch only, no object.<br>
<sub>回移主线提交 6e51a1279cd6（读取块设备队列的 sysfs 属性时获取 `q->limits_lock`），仅适用于 android16-6.12（r66 已包含此提交）。小米 `oems/xiaomi/block/sfi_tag_limit` 补丁也会改写 `block/blk-sysfs.c` 中 `max_discard_segments` 属性所在的同一行，两个补丁无法同时应用，因此将此补丁从 `backport/block/block_fixes` 中拆出。小米特性的清单也声明了这项冲突。在 profile 中将此特性放在 `backport/block/block_fixes` 之后。默认关闭（`[preset] enable = false`），在 profile 中列出此特性并设置 `CONFIG_LUNAR_BACKPORT_BLOCK_SYSFS_LIMITS_LOCK=y` 即可启用。每个上游提交对应一个补丁，只有补丁，不生成目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [6e51a1279cd6](https://git.kernel.org/torvalds/c/6e51a1279cd6) | block: acquire q->limits_lock while reading sysfs attributes | yes<br><sub>是</sub> | — |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡不只是调整上下文的补丁，都带有一行 `[lunar: …]` 说明。</sub>

- 6e51a1279cd6 (6.12): Apply limit-read locking to the ACK attribute set while retaining its module-loader signature and attribute ordering.<br>
  <sub>6e51a1279cd6（6.12）为 ACK 属性集加上读取限制值时的锁保护，保留其模块加载器签名和属性顺序。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change; no on-disk format change.<br>
<sub>改动涉及的文件均未丢失厂商钩子调用点。结构体、导出符号、钩子原型和磁盘格式均无变化。</sub>
