# mm/direct_map_uncached

Adds back `set_direct_map_range_uncached(addr, numpages)` on android17-6.18. android14-6.1 had it as an ANDROID helper; 6.18 dropped it.<br>
<sub>在 android17-6.18 上恢复 `set_direct_map_range_uncached(addr, numpages)`。android14-6.1 曾提供这个 ANDROID 辅助函数，6.18 将其移除。</sub>

## Why · 原因

The Qualcomm UBWC-P driver (`ubwcp.ko`) maps its 2 GiB ULA aperture into the linear map while a non-linear buffer exists. Before unmapping the aperture and powering off the block, the driver marks the aperture Normal Non-Cacheable and cleans its cache lines. This prevents writeback after power-off. Without the helper the driver cannot be built for 6.18.<br>
<sub>只要有非线性缓冲区，高通 UBWC-P 驱动（`ubwcp.ko`）就把 2 GiB 的 ULA 窗口放入线性映射。解除映射并给硬件块断电前，驱动把窗口标记为普通不可缓存内存，并清理窗口的缓存行。断电后这些缓存行不会回写。缺少这个辅助函数，驱动就无法为 6.18 构建。</sub>

## What the patch does · 补丁内容

- `arch/arm64/mm/pageattr.c`: sets `ATTRINDX(MT_NORMAL_NC)` on the range through `__change_memory_common()` and flushes the TLB, as 6.1 did. Returns 0 without changes when `can_set_direct_map()` is false (the linear map uses block mappings), also as 6.1 did.<br>
  <sub>`arch/arm64/mm/pageattr.c` 通过 `__change_memory_common()` 为该范围设置 `ATTRINDX(MT_NORMAL_NC)`，并刷新 TLB，做法与 6.1 一致。当 `can_set_direct_map()` 为 false（线性映射使用块映射）时，同样沿用 6.1 的做法，不做任何修改，直接返回 0。</sub>
- `arch/arm64/include/asm/set_memory.h`: the prototype.<br>
  <sub>`arch/arm64/include/asm/set_memory.h` 声明函数原型。</sub>
- `EXPORT_SYMBOL_GPL` adds `set_direct_map_range_uncached()` to the KMI. Existing exports and CRCs stay the same.<br>
  <sub>`EXPORT_SYMBOL_GPL` 把 `set_direct_map_range_uncached()` 加入 KMI。现有导出符号和 CRC 保持不变。</sub>

## Known differences and risks · 已知差异与风险

- The caller must own the range: the helper does not check that the pages are unused. UBWC-P only passes its hot-added, never-onlined aperture.<br>
  <sub>调用者必须拥有该范围，因为辅助函数不检查其中的页面是否未被使用。UBWC-P 只传入自己热添加且从未上线的窗口。</sub>
