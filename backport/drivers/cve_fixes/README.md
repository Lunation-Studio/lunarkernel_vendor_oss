# backport/drivers/cve_fixes

Fixes for high-severity CVEs in USB gadget FunctionFS, DWC3, HID core, V4L2 controls and ALSA PCM that the android16-6.12 (r73, 6.12.69) and android17-6.18 (r66, 6.18.21) bases do not carry. No struct layout, export, syscall or sysctl change. On by default (`[preset] enable = true`): a profile turns it on by listing it. One patch per upstream commit, patch only, no object. A patch is the stable backport for that branch with the mainline commit message where it applies cleanly; otherwise it is hand-ported and carries a `[lunar: …]` line.<br>
<sub>USB gadget FunctionFS、DWC3、HID core、V4L2 控件和 ALSA PCM中高危 CVE 的修复，android16-6.12（r73，6.12.69）和android17-6.18（r66，6.18.21）的基线都没有带。结构体布局、导出符号、系统调用和 sysctl 均无变更。默认开启（`[preset] enable = true`），profile 里列出即生效。每笔上游提交对应一个补丁，仅提供补丁，不生成目标文件。能干净打上的用该分支的 stable 回移、提交说明用主线原文；打不上的手工移植，带 `[lunar: …]` 说明。</sub>

## Commits · 提交

| CVE | Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|---|
| [CVE-2026-80716](https://www.cve.org/CVERecord?id=CVE-2026-80716) | [f495b6c4c859](https://git.kernel.org/torvalds/c/f495b6c4c859) | ALSA: pcm: wake linked drain waiters on unlink | [e8315330e4ec](https://git.kernel.org/stable/c/e8315330e4ec) | [2940cc3cf43c](https://git.kernel.org/stable/c/2940cc3cf43c) |
| [CVE-2026-89979](https://www.cve.org/CVERecord?id=CVE-2026-89979) | [acac7b5e0734](https://git.kernel.org/torvalds/c/acac7b5e0734) | ALSA: pcm: Fix race between non-atomic ops and trigger-start | [5abeb4f9f202](https://git.kernel.org/stable/c/5abeb4f9f202) | [7ad2ea7c1004](https://git.kernel.org/stable/c/7ad2ea7c1004) |
| [CVE-2026-90030](https://www.cve.org/CVERecord?id=CVE-2026-90030) | [b58e6200450d](https://git.kernel.org/torvalds/c/b58e6200450d) | usb: dwc3: clear forceRM when issuing EndTransfer | hand port<br><sub>手工移植</sub> | [0afe5c31612d](https://git.kernel.org/stable/c/0afe5c31612d) |
| [CVE-2026-90044](https://www.cve.org/CVERecord?id=CVE-2026-90044) | [e78dcb1f7ec2](https://git.kernel.org/torvalds/c/e78dcb1f7ec2) | usb: gadget: f_fs: Fix Use-After-Free in AIO error path | mainline patch<br><sub>主线补丁</sub> | mainline patch<br><sub>主线补丁</sub> |
| [CVE-2026-90045](https://www.cve.org/CVERecord?id=CVE-2026-90045) | [5eb5c72c72fe](https://git.kernel.org/torvalds/c/5eb5c72c72fe) | USB: gadget: ffs: fix mm lifetime handling | [1625827648f4](https://git.kernel.org/stable/c/1625827648f4) | [f3d31484b3f2](https://git.kernel.org/stable/c/f3d31484b3f2) |
| [CVE-2026-90329](https://www.cve.org/CVERecord?id=CVE-2026-90329) | [207853d46f7e](https://git.kernel.org/torvalds/c/207853d46f7e) | HID: synchronize input before cleaning up a failed probe | [edd490b8ad85](https://git.kernel.org/stable/c/edd490b8ad85) | [01eeb601a162](https://git.kernel.org/stable/c/01eeb601a162) |
| [CVE-2026-93121](https://www.cve.org/CVERecord?id=CVE-2026-93121) | [621707dc67c9](https://git.kernel.org/torvalds/c/621707dc67c9) | usb: gadget: f_fs: Fix fence cleanup in ffs_dmabuf_transfer() error paths | [be539138d9a1](https://git.kernel.org/stable/c/be539138d9a1) | [5fd8baacc7dc](https://git.kernel.org/stable/c/5fd8baacc7dc) |
| [CVE-2026-93189](https://www.cve.org/CVERecord?id=CVE-2026-93189) | [a4bc41504690](https://git.kernel.org/torvalds/c/a4bc41504690) | HID: core: quiesce input in hid_hw_stop() to prevent use-after-free | [02246d8b462f](https://git.kernel.org/stable/c/02246d8b462f) | [544ebb25bd58](https://git.kernel.org/stable/c/544ebb25bd58) |
| [CVE-2026-97575](https://www.cve.org/CVERecord?id=CVE-2026-97575) | [439058ced617](https://git.kernel.org/torvalds/c/439058ced617) | media: v4l2-ctrls: validate AV1 tile counts | [85df9fc79b07](https://git.kernel.org/stable/c/85df9fc79b07) | [c8891da0186f](https://git.kernel.org/stable/c/c8891da0186f) |
| [CVE-2026-97576](https://www.cve.org/CVERecord?id=CVE-2026-97576) | [dc694a9929f7](https://git.kernel.org/torvalds/c/dc694a9929f7) | media: v4l2-ctrls: validate HEVC tile counts | [400cd78a63cc](https://git.kernel.org/stable/c/400cd78a63cc) | [c7b1ef6dc57f](https://git.kernel.org/stable/c/c7b1ef6dc57f) |
| [CVE-2026-98116](https://www.cve.org/CVERecord?id=CVE-2026-98116) | [9b110a9dcecc](https://git.kernel.org/torvalds/c/9b110a9dcecc) | ALSA: pcm: Serialize PCM mmap with buffer reallocation to fix page UAF | [cbc7ec97601d](https://git.kernel.org/stable/c/cbc7ec97601d) | [fd137bf8149b](https://git.kernel.org/stable/c/fd137bf8149b) |

A dash means the tree is not affected (the bug came in after that base).<br>
<sub>「—」表示该树不受影响（问题在该基线之后才引入）。</sub>

## Changes against upstream · 与上游的差异

- usb: dwc3: clear forceRM when issuing EndTransfer (6.12): This tree predates the dwc3_nostream_work() split, so the NoStream EndTransfer call is changed in place in dwc3_gadget_endpoint_stream_event() instead; all other hunks are unchanged.<br>
  <sub>usb: dwc3: clear forceRM when issuing EndTransfer（6.12）：This tree predates the dwc3_nostream_work() split, so the NoStream EndTransfer call is changed in place in dwc3_gadget_endpoint_stream_event() instead; all other hunks are unchanged.</sub>

## Checks · 检查

Build check results are in the PR.<br>
<sub>构建检查结果见 PR。</sub>
