# backport/mm/zram_fixes

Mainline fixes for builds that use the stock zram driver. Builds that select built-in `mm/zram/zram` block the stock zram module. For android16-6.12 (r73) and android17-6.18 (r66). One patch per upstream commit, patch only, no object.<br>
<sub>用于采用原厂 zram 驱动的构建，包含主线修复。选择内建 `mm/zram/zram` 的构建会屏蔽原厂 zram 模块。适用版本为 android16-6.12（r73）和 android17-6.18（r66）。每个上游提交对应一个补丁，仅提供补丁，无目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [7cbce1eaeb78](https://git.kernel.org/torvalds/c/7cbce1eaeb78) | zram: protect recomp_algorithm_show() with ->init_lock | yes<br><sub>是</sub> | — |
| [45214458d6b5](https://git.kernel.org/torvalds/c/45214458d6b5) | zram: do not release zstd global params from error paths | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [dc711106a0bc](https://git.kernel.org/torvalds/c/dc711106a0bc) | zsmalloc: return -EBUSY for zspage migration lock contention | — | yes<br><sub>是</sub> |
| [e3668b371329](https://git.kernel.org/torvalds/c/e3668b371329) | zram: do not forget to endio for partial discard requests | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [732fd9f0b9c1](https://git.kernel.org/torvalds/c/732fd9f0b9c1) | zram: fix use-after-free in zram_bvec_write_partial() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>除单纯调整上下文的补丁外，每个补丁都有一行 `[lunar: …]`：</sub>

- 7cbce1eaeb78 (6.12): Retain ACK two-argument zcomp_available_show and existing buffer offsets and formatting while widening init_lock coverage.<br>
  <sub>7cbce1eaeb78（6.12）扩大 init_lock 的保护范围，同时保留 ACK 中带两个参数的 zcomp_available_show，以及现有的缓冲区偏移和格式。</sub>

## Checked and left out · 已检查但未纳入

- 3e8d8eb8d7f5 zram: do not leak blk idx at the end of writeback (r73, r66): fixes the writeback bio batching, which neither kernel has.<br>
  <sub>3e8d8eb8d7f5 zram: do not leak blk idx at the end of writeback（r73、r66）修的是回写 bio 批处理，两个内核都没有这段代码。</sub>
- 3bf1c285dc40 zram: clear trailing bytes of compressed writeback pages (r73, r66): fixes compressed writeback, which neither kernel has.<br>
  <sub>3bf1c285dc40 zram: clear trailing bytes of compressed writeback pages（r73、r66）修的是压缩数据回写，两个内核都没有这段代码。</sub>
- 241f9005b1c8 zram: do not permit params change after init (r73): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>241f9005b1c8 zram: do not permit params change after init（r73）会改变用户可见的结果，改为回移到 `backport/mm/uabi_fixes`（默认关闭）。</sub>
- 2f529e73d720 zram: reject unrecognized type= values in recompress_store() (r73): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>2f529e73d720 zram: reject unrecognized type= values in recompress_store()（r73）会改变用户可见的结果，改为回移到 `backport/mm/uabi_fixes`（默认关闭）。</sub>
- 702c5a799db2 zram: reset per-priority params when changing algorithm before init (r73): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>702c5a799db2 zram: reset per-priority params when changing algorithm before init（r73）会改变用户可见的结果，改为回移到 `backport/mm/uabi_fixes`（默认关闭）。</sub>
- 241f9005b1c8 zram: do not permit params change after init (r66): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>241f9005b1c8 zram: do not permit params change after init（r66）会改变用户可见的结果，改为回移到 `backport/mm/uabi_fixes`（默认关闭）。</sub>
- 2f529e73d720 zram: reject unrecognized type= values in recompress_store() (r66): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>2f529e73d720 zram: reject unrecognized type= values in recompress_store()（r66）会改变用户可见的结果，改为回移到 `backport/mm/uabi_fixes`（默认关闭）。</sub>
- 702c5a799db2 zram: reset per-priority params when changing algorithm before init (r66): changes a user-visible result; ported in `backport/mm/uabi_fixes` instead (off by default).<br>
  <sub>702c5a799db2 zram: reset per-priority params when changing algorithm before init（r66）会改变用户可见的结果，改为回移到 `backport/mm/uabi_fixes`（默认关闭）。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change.<br>
<sub>修改涉及的文件均保留了原有的厂商钩子调用点，结构体、导出符号和钩子原型均未变更。</sub>
