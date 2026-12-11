# backport/mm/uabi_fixes

Mainline mm and zram fixes that change what user space sees for bad input. Off by default (`[preset] enable = false`). Turn it on in a profile to use it. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>主线 mm 和 zram 的修复，改变用户空间在输入无效时看到的结果。默认关闭（`[preset] enable = false`）。在 profile 中启用即可使用。适用于 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅提供补丁，无目标文件。</sub>

## Commits · 提交

Requires `backport/mm/zram_fixes`: the 6.12 algorithm-reset patch expects
`comp_algorithm_set()` immediately before `__comp_algorithm_store()`, after
zram_fixes moves `__comp_algorithm_show()`. Existing backport profiles select
both features, including on 6.18 where this context dependency is absent.<br>
<sub>依赖 `backport/mm/zram_fixes`。6.12 的算法重置补丁要求`comp_algorithm_set()` 紧挨在 `__comp_algorithm_store()` 前面，这是 zram_fixes 移动 `__comp_algorithm_show()` 后的布局。现有回移 profile均选中这两项特性，包括没有这项上下文依赖的 6.18。</sub>

| Upstream<br><sub>上游</sub> | Subject<br><sub>标题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [72797d218b43](https://git.kernel.org/torvalds/c/72797d218b43) | mm/memcg: v1: account event registrations and drop world-writable cgroup.event_control | yes<br><sub>是</sub> | — |
| [0fd66c343ce7](https://git.kernel.org/torvalds/c/0fd66c343ce7) | mm/fadvise: validate offset in generic_fadvise | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [241f9005b1c8](https://git.kernel.org/torvalds/c/241f9005b1c8) | zram: do not permit params change after init | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [2f529e73d720](https://git.kernel.org/torvalds/c/2f529e73d720) | zram: reject unrecognized type= values in recompress_store() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [702c5a799db2](https://git.kernel.org/torvalds/c/702c5a799db2) | zram: reset per-priority params when changing algorithm before init | yes<br><sub>是</sub> | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是改动超出单纯上下文调整的补丁，都有一行 `[lunar: …]` 说明。</sub>

- 241f9005b1c8 (6.12): Use ACK init_lock instead of upstream dev_lock to serialize parameter writes with device initialization and algorithm changes.<br>
  <sub>241f9005b1c8（6.12）用 ACK 的 init_lock 替代上游的 dev_lock，将参数写入与设备初始化、算法切换串行化。</sub>
- 241f9005b1c8 (6.18): Use ACK's existing init_lock in place of dev_lock to serialize parameter updates with device initialization and algorithm changes without changing struct zram.<br>
  <sub>241f9005b1c8（6.18）用 ACK 现有的 init_lock 替代 dev_lock，在保持 struct zram 不变的情况下，将参数更新与设备初始化、算法切换串行化。</sub>
- 702c5a799db2 (6.12): Reset ACK existing level and dictionary parameters under init_lock, retaining ZCOMP_PARAM_NO_LEVEL and omitting upstream-only deflate fields to avoid layout changes.<br>
  <sub>702c5a799db2（6.12）持有 init_lock 时重置 ACK 现有的级别和字典参数，保留 ZCOMP_PARAM_NO_LEVEL，省略上游独有的 deflate 字段，以免改变结构体布局。</sub>
- 702c5a799db2 (6.18): Reset parameters after installing ACK's allocated compressor under init_lock while retaining ACK's algorithm validation and ownership handling.<br>
  <sub>702c5a799db2（6.18）持有 init_lock 时装入 ACK 分配的压缩器，再重置参数，同时沿用 ACK 的算法校验和所有权处理。</sub>

## Checked and left out · 核查后跳过的提交

- 72797d218b43 mm/memcg: v1: account event registrations and drop world-writable cgroup.event_control (r66, skipped-present): All four changes already existed at starting HEAD: threshold allocation `mm/memcontrol-v1.c:764`, OOM event allocation `:927`, and event-control allocation `:1090` use `GFP_KERNEL_ACCOUNT`; the `cgroup.event_control` ent<br>
  <sub>72797d218b43 mm/memcg: v1: account event registrations and drop world-writable cgroup.event_control（r66，skipped-present）。起始 HEAD 已包含全部四处改动。阈值分配（`mm/memcontrol-v1.c:764`）、OOM 事件分配（`:927`）和事件控制分配（`:1090`）均使用 `GFP_KERNEL_ACCOUNT`，而 `cgroup.event_control` 条目</sub>

## Known differences · 已知差异

- 72797d218b43 (6.12): `cgroup.event_control` of a v1 memcg becomes owner-writable only (0200 instead of 0222). A process that registers memory threshold, OOM or `memory.pressure_level` events on a v1 memcg it does not own now gets `-EACCES` unless it has `CAP_DAC_OVERRIDE` or init changes the mode. Android lmkd uses PSI by default, and its lmkd.rc grants `DAC_OVERRIDE` for the vmpressure fallback (not checked on device). r66 already carries this commit.<br>
  <sub>72797d218b43（6.12）将 v1 memcg 的 `cgroup.event_control` 改为仅所有者可写（权限从 0222 改为 0200）。进程在自己不拥有的 v1 memcg 上注册内存阈值、OOM 或 `memory.pressure_level` 事件时，现在会收到 `-EACCES`，除非该进程具有 `CAP_DAC_OVERRIDE`，或 init 修改了权限。Android lmkd 默认使用 PSI，其 lmkd.rc 为回退到 vmpressure 的情况授予 `DAC_OVERRIDE`（未在真机上验证）。r66 已包含此提交。</sub>
- The zram changes affect only the stock zram driver; the built-in zram of `mm/zram/zram` is separate.<br>
  <sub>zram 的改动仅影响原厂 zram 驱动。`mm/zram/zram` 内建的 zram 是独立的特性。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>改动涉及的文件未丢失任何厂商钩子调用点，结构体、导出符号和钩子原型均未变更。</sub>
