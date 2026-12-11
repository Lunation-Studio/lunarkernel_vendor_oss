# mm/mglru_memcg_bypass

A fix to MGLRU's memcg walk in `shrink_many()` (`mm/vmscan.c`) for android16-6.12 (r73) and android17-6.18 (r66). It only matters when a vendor module registers `android_vh_should_memcg_bypass()`. On by default in profiles (`[preset] enable = true`).<br>
<sub>修 MGLRU 在 `shrink_many()`（`mm/vmscan.c`）里遍历 memcg 的问题，支持 android16-6.12（r73）和 android17-6.18（r66）。只有厂商模块挂了 `android_vh_should_memcg_bypass()` 时才有影响。profile 默认启用（`[preset] enable = true`）。</sub>

## The problem · 问题

Root reclaim under MGLRU (kswapd, and direct reclaim of the whole node) does not walk every memcg. `shrink_many()` walks the memcgs of the oldest generation of the memcg LRU (`pgdat->memcg_lru`). A memcg leaves that generation when `shrink_one()` asks for it to be rotated, for example to the young generation once its aging finishes, and the oldest generation advances (`memcg_lru.seq + 1`) once it is empty.<br>
<sub>MGLRU 下的根回收（kswapd，以及对整个节点的直接回收）并不遍历所有 memcg。`shrink_many()` 只遍历 memcg LRU（`pgdat->memcg_lru`）最老一代里的 memcg。`shrink_one()` 要求轮转时 memcg 才离开这一代，例如老化做完后转到新一代；最老一代空了，代号才前进（`memcg_lru.seq + 1`）。</sub>

ACK calls `android_vh_should_memcg_bypass()` for each memcg in that walk and skips the memcg if the vendor sets `bypass`. Two things go wrong:<br>
<sub>ACK 在遍历中对每个 memcg 调 `android_vh_should_memcg_bypass()`，厂商设了 `bypass` 就跳过它。这里有两个问题：</sub>

1. `bypass` is set to `false` once, before the walk, and never cleared. After the first bypassed memcg, every later memcg in the same walk is skipped too.<br>
   <sub>`bypass` 只在遍历开始前置一次 `false`，之后从不复位。碰到第一个被跳过的 memcg 后，同一轮里后面的 memcg 也全被跳过。</sub>
2. A bypassed memcg never reaches `shrink_one()`, so nothing rotates it. It stays in the oldest generation for good, the oldest generation never empties, and `memcg_lru.seq` stops advancing. The other memcgs move to the young generation one by one, and after that root reclaim only meets the bypassed memcgs. kswapd and direct reclaim scan nothing, kswapd gives up (`all_unreclaimable? yes`), and allocations go to the OOM killer with plenty of clean page cache on the LRU.<br>
   <sub>被跳过的 memcg 不会进 `shrink_one()`，没有谁去轮转它。它一直留在最老一代，最老一代永远不空，`memcg_lru.seq` 不再前进。其他 memcg 陆续转到新一代之后，根回收只看得到这些被跳过的 memcg。kswapd 和直接回收什么都扫不到，kswapd 放弃（`all_unreclaimable? yes`），分配走到 OOM killer，而 LRU 上还有大量干净的页缓存。</sub>

The current ACK branches (android16-6.12 and android17-6.18) still have both. They add `android_vh_should_memcg_bypass_ext()`, which lets the vendor choose a rotation, but r73 and r66 do not have it, and adding a hook would change the KMI.<br>
<sub>ACK 当前的 android16-6.12 和 android17-6.18 分支仍然两处都有。它们新增了 `android_vh_should_memcg_bypass_ext()`，让厂商自己选轮转方式；r73 和 r66 没有这个钩子，加钩子会改 KMI。</sub>

The classic LRU is not affected: `shrink_node_memcgs()` declares its `skip` flag inside the loop and walks every memcg with `mem_cgroup_iter()`.<br>
<sub>classic LRU 不受影响：`shrink_node_memcgs()` 的 `skip` 在循环里声明，并用 `mem_cgroup_iter()` 遍历所有 memcg。</sub>

## Where it was seen · 在哪里出现过

A vendor zram driver's smart cache bypasses its file cache memcgs (`mctrl.level` set) here and trims them from `android_vh_shrink_node()`. The stock `zram.ko` registers the same hook. In a test with that module and MGLRU enabled at runtime, `pgscan_kswapd` and `pgscan_direct` stopped increasing after about twelve minutes while `allocstall` kept climbing. The OOM killer fired with 9.6 GB of file pages on the LRU and 16 GB of swap free. The same kernel with the classic LRU did not stall.<br>
<sub>某厂商 zram 驱动的 smart cache 在这里跳过设有 `mctrl.level` 的文件缓存 memcg，由 `android_vh_shrink_node()` 回收。原厂 `zram.ko` 也挂同一个钩子。测试加载该模块并在运行时打开 MGLRU，约 12 分钟后，`pgscan_kswapd` 和 `pgscan_direct` 停止增长，`allocstall` 继续上涨。OOM killer 触发时 LRU 上有 9.6 GB 文件页，swap 还空着 16 GB。同一内核用经典 LRU 时没有停摆。</sub>

## What the patch does · 补丁做了什么

- `bypass` is cleared before the hook is called for each memcg.<br>
  <sub>每个 memcg 调钩子之前先把 `bypass` 清掉。</sub>
- A bypassed memcg gets `op = MEMCG_LRU_YOUNG`, which the walk applies on its next step (or after the loop), the same rotation `shrink_one()` returns for a memcg below `memory.min`. The memcg is still not reclaimed by `shrink_many()`.<br>
  <sub>被跳过的 memcg 设 `op = MEMCG_LRU_YOUNG`，遍历在下一步（或循环结束后）执行这个轮转，和 `shrink_one()` 对低于 `memory.min` 的 memcg 返回的轮转相同。`shrink_many()` 仍然不回收这个 memcg。</sub>
- No structure, exported symbol, CRC or vendor hook prototype changes.<br>
  <sub>不改结构体、导出符号、CRC 和厂商钩子原型。</sub>

## Known differences and risks · 已知差异和风险

- A vendor that bypasses a memcg only at some priorities now sees that memcg move to the young generation the first time it bypasses it, so later passes of the same reclaim reach it only after the oldest generation drains. This is how ACK already treats memcgs below `memory.min`.<br>
  <sub>只在部分优先级跳过某个 memcg 的厂商，第一次跳过时这个 memcg 就会转到新一代，同一次回收的后续几轮要等最老一代排空才轮到它。ACK 对低于 `memory.min` 的 memcg 本来就是这样处理的。</sub>
- If every memcg were bypassed, each walk would move them all to the young generation and the next walk would find them in the oldest one again. The walk still ends, as it visits each bin once.<br>
  <sub>如果所有 memcg 都被跳过，每次遍历会把它们全转到新一代，下一次遍历又在最老一代里遇到它们。遍历仍会结束，因为每个 bin 只走一遍。</sub>

## Checks · 检查

See the pull request for the build, KMI and QEMU results.<br>
<sub>构建、KMI 和 QEMU 结果见 PR。</sub>
