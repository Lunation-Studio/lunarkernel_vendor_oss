# Read-only layer test of the lunar core · lunar core 只读层测试

The built-in fixture `lunar_coord_test` (this directory) and the module
`lunar_coord_mod` (`tests/core/coord_mod`) drive core/stats, core/state and
core/ctx through `/proc/lunar_coord_test`; the fixture's C half
`coord_boost.c` drives core/boost on a kernel thread of its own,
`lunar_coord_bst`, through `/proc/lunar_coord_boost` and moves the boost
clock with the test hook of core/boost, so held times are exact up to the
real time of the commands. The nolibc client `qemu/coord_client.c` checks
the nodes, state items, provider masks, ctx facts (the visible table and
the Recent rule of a leave with the display off included), hints, boost accounting
and the module; `qemu/coord-section.sh` is its QEMU section.
The fixture's `fill thermal|category|power_mode|del` command, which fills an
item with generic providers named `fill`, and its `category <name>` and
`power_mode <name>` commands, which report through the fixture's category and
power_mode providers, serve the client of `tests/core/userd`.
Both profiles that build the fixture with the module run it:
`test/gki-android16-6.12-core` and `test/gki-android17-6.18-core`.<br>
<sub>内建夹具 `lunar_coord_test`（本目录）和模块 `lunar_coord_mod`（`tests/core/coord_mod`）通过 `/proc/lunar_coord_test` 驱动 core/stats、core/state 和 core/ctx；夹具的 C 部分 `coord_boost.c` 在自己的内核线程 `lunar_coord_bst` 上驱动 core/boost，经由 `/proc/lunar_coord_boost`，并用 core/boost 的测试钩子拨动 boost 时钟，所以持有时间在命令的真实耗时误差内是精确的。nolibc 客户端 `qemu/coord_client.c` 检查节点、状态项、提供方掩码、ctx 事实（包括可见表和灭屏离开的 Recent 规则）、提示、boost 计账和模块；`qemu/coord-section.sh` 是它的 QEMU 段。夹具的 `fill thermal|category|power_mode|del` 命令用名为 `fill` 的通用提供方填充一个状态项，它的 `category <name>` 和 `power_mode <name>` 命令则通过夹具的 category 和 power_mode 提供方上报，这些供 `tests/core/userd` 的客户端使用。带模块构建夹具的两个 profile 都会运行它：`test/gki-android16-6.12-core` 和 `test/gki-android17-6.18-core`。</sub>

```sh
run.sh BUILD_ID OUT            # deferred: the client's module section loads the module
run.sh BUILD_ID OUT loaded     # the boot check loads the module first
```

`run.sh` builds the client with `tests/compare/lib/build-nolibc.sh` and runs,
using the build checkout (or `LUNAR_BUILD_REPO`) and the configuration project
next to it (or `LUNAR_PROJECT`):<br>
<sub>`run.sh` 用 `tests/compare/lib/build-nolibc.sh` 构建客户端并运行，使用构建检出（或 `LUNAR_BUILD_REPO`）和它旁边的配置项目（或 `LUNAR_PROJECT`）：</sub>

```sh
lunar --project "$LUNAR_PROJECT" --runner host qemu run BUILD_ID --section qemu/coord-section.sh \
  --file OUT/coord_client --defer-module lunar_coord_mod.ko \
  --extra-timeout 400 --jobs all --out OUT/qemu
```

`loaded` leaves out `--defer-module`. The boot check then loads
`lunar_coord_mod.ko`, which claims the scene hint and reports the category,
so the client unloads it at the start of the `nodes`, `hints` and `module`
sections (checks `<section>.absent.unload` and `<section>.absent.category`,
two more than a deferred run). `lunar_coord_mod` fails its load when the
boost kinds it reads back do not match, so `module.load` fails then. Across
the load and the unload the `module` section also expects `vip_grants`,
`game_floor_grants` and `clear_alls` to grow by 1 and `drop_calls` by at
least 2, and `game_floor_us` not to grow after the unload, so that each
boost function the module calls is checked. While the module holds the scene
hint, the fixture's own scene source turns the hint off on the client and the
section expects the bit and `hint_calls` unchanged, because only the holder of
a claim changes a hint. The client prints one
`COORD test <label> PASS|FAIL` line per check and `COORD done checks=<n>
failures=<n>`; `run.sh` prints the other lines and fails unless the client
reports no failure.<br>
<sub>`loaded` 省略 `--defer-module`。此时启动检查先加载 `lunar_coord_mod.ko`，它占用 scene 提示并上报 category，所以客户端在 `nodes`、`hints` 和 `module` 段开头卸载它（检查项 `<section>.absent.unload` 和 `<section>.absent.category`，比 deferred 运行多两项）。当 `lunar_coord_mod` 读回的 boost 种类不匹配时，它的加载失败，此时 `module.load` 失败。在加载和卸载前后，`module` 段还期望 `vip_grants`、`game_floor_grants` 和 `clear_alls` 增加 1，`drop_calls` 至少增加 2，且 `game_floor_us` 在卸载后不再增长，这样模块调用的每个 boost 函数都被检查到。模块持有 scene 提示期间，夹具自己的 scene 来源在客户端上把该提示关掉，段里期望该位和 `hint_calls` 不变，因为只有占用者才能改变提示。客户端每项检查打印一行 `COORD test <label> PASS|FAIL`，最后打印 `COORD done checks=<n> failures=<n>`；`run.sh` 打印其余各行，除非客户端报告无失败，否则失败。</sub>
