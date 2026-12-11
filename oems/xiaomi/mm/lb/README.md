# Xiaomi launch booster · 小米启动加速器

`lb` provides `/dev/iorap_dev` and the read-only `collect` and `hot_collect`
reports under `/proc/iorap_node`. `abi/surface.txt` lists the stock ioctl numbers
that `lunar vendor bless` reads from the handler; the Interface section names them.
The commands use little-endian app keys and profile records on arm64.<br>
<sub>`lb` 提供 `/dev/iorap_dev`，以及 `/proc/iorap_node` 下只读的 `collect` 和 `hot_collect` 报告。`abi/surface.txt` 列出 `lunar vendor bless` 从处理函数里读出的原厂 ioctl 号；接口一节给出了它们。这些命令在 arm64 上使用小端的应用键和 profile 记录。</sub>

The cold collector records file pages observed by the filemap read and map
hooks during collection. Clients can retrieve the resulting path and bitmap
records. The hot collector records present file-backed pages in a live target
and revalidates the mappings before file advice. Set `lb_pte_fadvise_enable=Y`
to request `POSIX_FADV_WILLNEED` during replay.<br>
<sub>冷采集器记录采集期间 filemap 读和映射钩子观察到的文件页，客户端可以取回得到的路径和位图记录。热采集器记录活动目标里已驻留的文件页，并在文件建议之前重新校验映射。回放时设置 `lb_pte_fadvise_enable=Y` 以请求 `POSIX_FADV_WILLNEED`。</sub>

The 6.18 port skips special mappings and large page-table leaves. It preserves
the anonymous swap-in parameter names and defaults and omits the original
swap-in policy. Capture and replay storage are bounded.<br>
<sub>6.18 的移植跳过特殊映射和大页表叶子项；保留匿名 swap-in 的参数名和默认值，省略原来的 swap-in 策略。采集和回放的存储都有上限。</sub>

## Interface · 接口

- `/dev/iorap_dev` (dynamic major, minor 0, default devtmpfs mode 0600)<br>
  <sub>`/dev/iorap_dev`（动态主设备号，次设备号 0，默认 devtmpfs 权限 0600）</sub>
- `/proc/iorap_node/collect` (0444)<br>
  <sub>`/proc/iorap_node/collect`（0444）</sub>
- `/proc/iorap_node/hot_collect` (0444)<br>
  <sub>`/proc/iorap_node/hot_collect`（0444）</sub>
- `COLLECT_START` = `0xc1084c01` on `/dev/iorap_dev`<br>
  <sub>`COLLECT_START` = `0xc1084c01`，作用于 `/dev/iorap_dev`</sub>
- `DEBUG_OWNER` = `0xc1084c02` on `/dev/iorap_dev`<br>
  <sub>`DEBUG_OWNER` = `0xc1084c02`，作用于 `/dev/iorap_dev`</sub>
- `CLEAR` = `0xc1084c03` on `/dev/iorap_dev`<br>
  <sub>`CLEAR` = `0xc1084c03`，作用于 `/dev/iorap_dev`</sub>
- `COLLECT_FINISH` = `0xc1084c05` on `/dev/iorap_dev`<br>
  <sub>`COLLECT_FINISH` = `0xc1084c05`，作用于 `/dev/iorap_dev`</sub>
- `COLLECT_ABORT` = `0xc1084c06` on `/dev/iorap_dev`<br>
  <sub>`COLLECT_ABORT` = `0xc1084c06`，作用于 `/dev/iorap_dev`</sub>
- `GET_PREREAD_INFO_SIZE` = `0xc1084c07` on `/dev/iorap_dev`<br>
  <sub>`GET_PREREAD_INFO_SIZE` = `0xc1084c07`，作用于 `/dev/iorap_dev`</sub>
- `GET_PREREAD_INFO` = `0xc1084c08` on `/dev/iorap_dev`<br>
  <sub>`GET_PREREAD_INFO` = `0xc1084c08`，作用于 `/dev/iorap_dev`</sub>
- `GET_APP_NAMES` = `0xc1084c09` on `/dev/iorap_dev`<br>
  <sub>`GET_APP_NAMES` = `0xc1084c09`，作用于 `/dev/iorap_dev`</sub>
- `PTE_SNAPSHOT` = `0xc1084c10` on `/dev/iorap_dev`<br>
  <sub>`PTE_SNAPSHOT` = `0xc1084c10`，作用于 `/dev/iorap_dev`</sub>
- `PTE_PREREAD` = `0xc1084c11` on `/dev/iorap_dev`<br>
  <sub>`PTE_PREREAD` = `0xc1084c11`，作用于 `/dev/iorap_dev`</sub>
- `PTE_INTERRUPT` = `0xc1084c13` on `/dev/iorap_dev`<br>
  <sub>`PTE_INTERRUPT` = `0xc1084c13`，作用于 `/dev/iorap_dev`</sub>
