# backport/fs/f2fs_fixes

Mainline f2fs fixes: corruption checks (NAT entries, node footers, dentry name lengths), GC, quota, freeze and resize, unlink and sync error handling. No on-disk format, mount option, sysfs, ioctl or tracepoint change. For android16-6.12 (r73) and android17-6.18 (r66). Off by default (`[preset] enable = false`): a profile turns it on by listing it and setting `CONFIG_LUNAR_BACKPORT_FS_F2FS_FIXES=y`. One patch per upstream commit, patch only, no object.<br>
<sub>回移主线 f2fs 修复，涵盖损坏检查（NAT 条目、节点尾部、dentry 名称长度）、GC、配额、冻结与调整大小，以及 unlink 和同步的错误处理。磁盘格式、挂载选项、sysfs、ioctl 和 tracepoint 均无变化。适用于 android16-6.12（r73）和 android17-6.18（r66）。默认关闭（`[preset] enable = false`），在 profile 中列出该特性并设置 `CONFIG_LUNAR_BACKPORT_FS_F2FS_FIXES=y` 即可启用。每个上游提交对应一个补丁，仅包含补丁，无目标文件。</sub>

## Commits · 提交

| Upstream<br><sub>上游</sub> | Subject<br><sub>主题</sub> | 6.12 | 6.18 |
|---|---|---|---|
| [1afe9e7da8c0](https://git.kernel.org/torvalds/c/1afe9e7da8c0) | f2fs: fix freezing filesystem during resize | yes<br><sub>是</sub> | — |
| [1773f63d108b](https://git.kernel.org/torvalds/c/1773f63d108b) | f2fs: handle nat.blkaddr corruption in f2fs_get_node_info() | yes<br><sub>是</sub> | — |
| [d738f7085647](https://git.kernel.org/torvalds/c/d738f7085647) | f2fs: don't allow unaligned truncation to smaller/equal size on pinned file | yes<br><sub>是</sub> | — |
| [76bb6a72bc1d](https://git.kernel.org/torvalds/c/76bb6a72bc1d) | f2fs: add error checking in do_write_page() | yes<br><sub>是</sub> | — |
| [f37981edcd06](https://git.kernel.org/torvalds/c/f37981edcd06) | f2fs: Add sanity checks before unlinking and loading inodes | yes<br><sub>是</sub> | — |
| [3cb396a2c790](https://git.kernel.org/torvalds/c/3cb396a2c790) | f2fs: fix to do sanity check on nat entry of quota inode | yes<br><sub>是</sub> | — |
| [026d7aeadf27](https://git.kernel.org/torvalds/c/026d7aeadf27) | f2fs: fix to return -EFSCORRUPTED in f2fs_get_node_info() correctly | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [0a736109c9d2](https://git.kernel.org/torvalds/c/0a736109c9d2) | f2fs: fix to do sanity check on node footer in __write_node_folio() | yes<br><sub>是</sub> | — |
| [7e188e9f9437](https://git.kernel.org/torvalds/c/7e188e9f9437) | f2fs: fix to pass folio->index to f2fs_sanity_check_node_footer() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [93ffb6c28ff1](https://git.kernel.org/torvalds/c/93ffb6c28ff1) | f2fs: detect more inconsistent cases in sanity_check_node_footer() | yes<br><sub>是</sub> | — |
| [570e2ccc7cb3](https://git.kernel.org/torvalds/c/570e2ccc7cb3) | f2fs: avoid reading already updated pages during GC | yes<br><sub>是</sub> | — |
| [8979bc3d2a25](https://git.kernel.org/torvalds/c/8979bc3d2a25) | f2fs: invalidate block device page cache on umount | yes<br><sub>是</sub> | — |
| [5909bedbed38](https://git.kernel.org/torvalds/c/5909bedbed38) | f2fs: protect extension_list reading with sb_lock in f2fs_sbi_show() | yes<br><sub>是</sub> | — |
| [dd3114870771](https://git.kernel.org/torvalds/c/dd3114870771) | f2fs: fix potential deadlock in f2fs_balance_fs() | yes<br><sub>是</sub> | — |
| [cfcd0e49a178](https://git.kernel.org/torvalds/c/cfcd0e49a178) | f2fs: validate inline dentry name lengths before conversion | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [90e02a8e1b68](https://git.kernel.org/torvalds/c/90e02a8e1b68) | f2fs: validate dentry name length before lookup compares it | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [6dc2b804a042](https://git.kernel.org/torvalds/c/6dc2b804a042) | f2fs: reject invalid recovered filename lengths | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [dafb84f092a6](https://git.kernel.org/torvalds/c/dafb84f092a6) | f2fs: fix to propagate error from f2fs_sync_fs() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3b2c5d35cf43](https://git.kernel.org/torvalds/c/3b2c5d35cf43) | f2fs: use adjusted write range after f2fs_write_checks() | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [24c1a47f1ed2](https://git.kernel.org/torvalds/c/24c1a47f1ed2) | f2fs: don't leave the hashed inode while it's unlinked | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [3f140a60c92a](https://git.kernel.org/torvalds/c/3f140a60c92a) | f2fs: quota: fix stale lock holder on remount failure | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [4faeea625cf7](https://git.kernel.org/torvalds/c/4faeea625cf7) | f2fs: quota: fix unused-label warning | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [e398da0b9131](https://git.kernel.org/torvalds/c/e398da0b9131) | f2fs: fix livelock in syncing dirty inodes | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [f6f8f34480c7](https://git.kernel.org/torvalds/c/f6f8f34480c7) | f2fs: quota: fix quota flush failure during filesystem freeze | yes<br><sub>是</sub> | yes<br><sub>是</sub> |
| [5dfb768326b9](https://git.kernel.org/torvalds/c/5dfb768326b9) | f2fs: optimize representative type determination in GC | — | yes<br><sub>是</sub> |
| [a2c73a7a677a](https://git.kernel.org/torvalds/c/a2c73a7a677a) | f2fs: return symlink writeback errors | — | yes<br><sub>是</sub> |

## Changes against upstream · 与上游的差异

Each patch that differs from a plain context fix carries a `[lunar: …]` line:<br>
<sub>凡是涉及上下文调整之外改动的补丁，都有一行 `[lunar: …]` 说明。</sub>

- 1afe9e7da8c0 (6.12): Use the existing two-argument freeze/thaw API to preserve ACK interfaces.<br>
  <sub>1afe9e7da8c0（6.12）使用现有的双参数冻结和解冻 API，保留 ACK 接口。</sub>
- 1773f63d108b (6.12): Keep ACK page-based NAT reads and page release while adding upstream corruption handling.<br>
  <sub>1773f63d108b（6.12）加入上游的损坏处理，同时保留 ACK 基于 page 的 NAT 读取和 page 释放方式。</sub>
- d738f7085647 (6.12): Use F2FS_I_SB(inode) for the existing section-capacity helper and retain ACK setattr validation order.<br>
  <sub>d738f7085647（6.12）向现有的 section 容量辅助函数传入 F2FS_I_SB(inode)，保留 ACK 的 setattr 校验顺序。</sub>
- 76bb6a72bc1d (6.12): Keep the page argument required by ACK f2fs_allocate_data_block while adding the upstream diagnostic.<br>
  <sub>76bb6a72bc1d（6.12）加入上游的诊断信息，同时保留 ACK 的 f2fs_allocate_data_block 所需的 page 参数。</sub>
- f37981edcd06 (6.12): Use ACK page release in the shared unlink corruption path and retain its lock context.<br>
  <sub>f37981edcd06（6.12）在 unlink 共用的损坏处理路径中沿用 ACK 的 page 释放方式，并保留该路径的持锁上下文。</sub>
- 3cb396a2c790 (6.12): Update the quota-file call in ACK f2fs_mapping_set_large_folio to match the private helper signature.<br>
  <sub>3cb396a2c790（6.12）调整 ACK 的 f2fs_mapping_set_large_folio 中处理配额文件的调用，使其匹配私有辅助函数的签名。</sub>
- 0a736109c9d2 (6.12): Call ACK page-based sanity_check_node_footer without importing the folio conversion.<br>
  <sub>0a736109c9d2（6.12）调用 ACK 基于 page 的 sanity_check_node_footer，无需引入 folio 转换。</sub>
- 7e188e9f9437 (6.12): Pass the mapping index to the existing page-based checker while retaining ACK critical-error handling.<br>
  <sub>7e188e9f9437（6.12）向现有基于 page 的检查函数传入映射索引，同时保留 ACK 的严重错误处理。</sub>
- 93ffb6c28ff1 (6.12): Enhance the existing page-based condition for ACK node types without adding the absent NODE_TYPE_NON_INODE enum value.<br>
  <sub>93ffb6c28ff1（6.12）完善现有基于 page 的判断条件，使其适用于 ACK 的节点类型，无需补加 ACK 中缺少的枚举值 NODE_TYPE_NON_INODE。</sub>
- 570e2ccc7cb3 (6.12): Check PageUptodate on ACK encrypted_page and preserve its COW inode references and page cleanup.<br>
  <sub>570e2ccc7cb3（6.12）检查 ACK 中的 encrypted_page 是否满足 PageUptodate，并保留其 COW inode 引用及 page 清理逻辑。</sub>
- dd3114870771 (6.12): Declare the helper beside ACK page APIs and submit cached BIOs before both GC_MERGE waiting and direct GC.<br>
  <sub>dd3114870771（6.12）在 ACK 的 page API 旁声明辅助函数，在进入 GC_MERGE 等待或直接执行 GC 之前都提交缓存的 BIO。</sub>
- 6dc2b804a042 (6.12): Use %lu for the recovered inode diagnostic because ACK inode->i_ino is unsigned long.<br>
  <sub>6dc2b804a042（6.12）在恢复 inode 的诊断信息中使用 %lu，因为 ACK 的 inode->i_ino 类型为 unsigned long。</sub>
- 6dc2b804a042 (6.18): Use %lu for the recovered inode number because ACK inode.i_ino is unsigned long.<br>
  <sub>6dc2b804a042（6.18）用 %lu 输出恢复的 inode 编号，因为 ACK 的 inode.i_ino 类型为 unsigned long。</sub>
- dafb84f092a6 (6.12): Adapt ACK integer mkdir and existing unlink/symlink paths, and clear SBI_IS_CLOSE before remount error rollback restores GC and options.<br>
  <sub>dafb84f092a6（6.12）适配 ACK 返回整数的 mkdir 和现有的 unlink、symlink 路径，并在重新挂载出错后回滚 GC 和挂载选项之前清除 SBI_IS_CLOSE。</sub>
- dafb84f092a6 (6.18): Clear SBI_IS_CLOSE before remount error rollback so a failed sync cannot leave ACK in close mode.<br>
  <sub>dafb84f092a6（6.18）在重新挂载出错后回滚之前清除 SBI_IS_CLOSE，避免同步失败后 ACK 留在关闭模式。</sub>
- 24c1a47f1ed2 (6.12): Keep ACK page-based unlink and integer mkdir APIs, existing alias behavior and lock contexts while adding the private unlink helper and orphan ownership argument.<br>
  <sub>24c1a47f1ed2（6.12）添加私有 unlink 辅助函数和孤儿 inode 归属参数，同时保留 ACK 基于 page 的 unlink API、返回整数的 mkdir API，以及现有的别名行为和持锁上下文。</sub>
- 24c1a47f1ed2 (6.18): Adapt unlink extraction to ACK existing checks and unsigned-long inode numbers.<br>
  <sub>24c1a47f1ed2（6.18）抽取 unlink 逻辑时，适配 ACK 现有的检查和 unsigned long 类型的 inode 编号。</sub>

## Checked and left out · 已核查但未纳入

- 3fc5d5a182f6 f2fs: fix to shrink read extent node in batches (r73, skipped-present): Already in the pre-feature tree e1b243167302: fs/f2fs/extent_cache.c:381 limits each free batch; :632 drops/reacquires et->lock per batch; :976 limits zombie reclaim; :812 and :1147 destroy outside the update/drop lock. The original node-co<br>
  <sub>3fc5d5a182f6 f2fs: fix to shrink read extent node in batches（r73，skipped-present）已在加入特性前的源码树 e1b243167302 中。fs/f2fs/extent_cache.c:381 限制每批释放的数量，:632 每批释放并重新获取 et->lock，:976 限制僵尸条目的回收，:812 和 :1147 在更新和移除操作所用的锁之外执行销毁。原有的 node-co</sub>
- 3fc5d5a182f6 f2fs: fix to shrink read extent node in batches (r66, skipped-present): Already batched: fs/f2fs/extent_cache.c:381, :632, :985, :1156. ACK also already matches the final correction 1f70ddb28a3; see the extent analysis below.<br>
  <sub>3fc5d5a182f6 f2fs: fix to shrink read extent node in batches（r66，skipped-present）已按批次处理，见 fs/f2fs/extent_cache.c:381、:632、:985、:1156。ACK 也已与最终修正 1f70ddb28a3 一致，见下文的 extent 分析。</sub>
- 3cb396a2c790 f2fs: fix to do sanity check on nat entry of quota inode (r66, skipped-present): Quota inode NAT validation already at fs/f2fs/node.c:649; helper at fs/f2fs/f2fs.h:5054 and caller in inode.c:580. Added only the missing error-return follow-up 026d7aeadf2.<br>
  <sub>3cb396a2c790 f2fs: fix to do sanity check on nat entry of quota inode（r66，skipped-present）配额 inode 的 NAT 校验已在 fs/f2fs/node.c:649 中，辅助函数在 fs/f2fs/f2fs.h:5054，调用点在 inode.c:580。仅补入缺失的错误返回后续修复 026d7aeadf2。</sub>
- 0a736109c9d2 f2fs: fix to do sanity check on node footer in __write_node_folio() (r66, skipped-present): Equivalent node-footer check and checkpoint stop already at fs/f2fs/node.c:1780, using ACK f2fs_sanity_check_node_footer()/f2fs_stop_checkpoint(). Added only 7e188e9f943 to compare against folio->index.<br>
  <sub>0a736109c9d2 f2fs: fix to do sanity check on node footer in __write_node_folio()（r66，skipped-present）fs/f2fs/node.c:1780 已使用 ACK 的 f2fs_sanity_check_node_footer()/f2fs_stop_checkpoint() 执行等效的节点尾部检查并在出错时停止检查点。仅补入 7e188e9f943，以便与 folio->index 比较。</sub>

## Known differences · 已知差异

- 6.12: upstream ed78aeebef05 (follow-up of 3fc5d5a182f6, which r73 already has) and its revert 1f70ddb28a3c cancel out on r73, so neither is carried.<br>
  <sub>在 6.12 的 r73 上，上游提交 ed78aeebef05（r73 已有的 3fc5d5a182f6 的后续提交）与其回退提交 1f70ddb28a3c 相互抵消，因此两者均未纳入。</sub>
- 24c1a47f1ed2 moves the body of `f2fs_unlink()` into `__do_unlink()`. It also applies on top of a private OEM patch that changes `f2fs_unlink()`; checked by applying both.<br>
  <sub>24c1a47f1ed2 将 `f2fs_unlink()` 的函数体移入 `__do_unlink()`。与一个修改 `f2fs_unlink()` 的私有 OEM 补丁同时应用也成立，已应用两个补丁验证。</sub>
- dafb84f092a6 (both trees): rename, exchange and unlink on a DIRSYNC directory now return the error of the following `f2fs_sync_fs()` after the directory entries have changed, so the VFS skips its dcache update for that call; remount to read-only now fails and restores the options when the checkpoint fails. Upstream behaviour (still in mainline 7.4-rc); only after a checkpoint failure.<br>
  <sub>dafb84f092a6（两棵源码树）在 DIRSYNC 目录中执行 rename、exchange 和 unlink 时，目录项变更后会返回随后调用的 `f2fs_sync_fs()` 的错误，因此 VFS 会跳过该次调用的 dcache 更新。重新挂载为只读时，如果检查点失败，重新挂载也会失败并恢复挂载选项。这一行为与上游一致（主线 7.4-rc 仍如此），仅在检查点失败后出现。</sub>
- 24c1a47f1ed2 (both trees): a symlink whose data writeback fails is still reported as created (upstream keeps the created symlink on purpose); on 6.18 this replaces the earlier a2c73a7a677a behaviour, as upstream does.<br>
  <sub>24c1a47f1ed2（两棵源码树）即使符号链接的数据回写失败，仍会报告创建成功（上游有意保留已创建的符号链接）。在 6.18 上，这一行为与上游一样，取代了先前 a2c73a7a677a 的行为。</sub>
- Results change only for corrupt images or odd input: corrupt NAT, node footer, dentry name and recovery data give `-EFSCORRUPTED`; on 6.12, truncating a pinned file to a smaller or equal size that is not section-aligned returns `-EINVAL` (android17-6.18 ACK already does this); write range checks use the range after `f2fs_write_checks()`; resize freezes as a kernel holder, so `FITHAW` cannot thaw it.<br>
  <sub>仅在镜像损坏或输入异常时，结果才会变化。NAT、节点尾部、dentry 名称或恢复数据损坏时返回 `-EFSCORRUPTED`。在 6.12 上，将固定文件截断到不大于原大小且未按 section 对齐的长度时返回 `-EINVAL`（android17-6.18 ACK 已有此行为）。写入范围检查使用 `f2fs_write_checks()` 调整后的范围。调整大小时以内核持有者身份冻结文件系统，因此 `FITHAW` 无法将其解冻。</sub>

## Checks · 检查

No vendor hook call site lost in the touched files; no struct, export or hook prototype change; no on-disk format change.<br>
<sub>涉及的文件未丢失任何厂商钩子调用点，结构体、导出符号、钩子原型和磁盘格式均无变化。</sub>
