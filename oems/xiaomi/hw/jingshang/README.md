# oems/xiaomi/hw/jingshang: Xiaomi Jingshang GPIO and power control (Rust) · 小米 Jingshang GPIO 与电源控制（Rust）

Jingshang satellite modem (tt_chip) GPIO, regulator, ioctl, fasync and uevent
interfaces.<br>
<sub>Jingshang 卫星调制解调器（`tt_chip`）的 GPIO、稳压器、ioctl、fasync 和 uevent 接口。</sub>

## Interface · 接口

- `/sys/bus/platform/drivers/gpio-jingshang/*/bp_sleep_ap`
- `/sys/bus/platform/drivers/gpio-jingshang/*/ap_sleep_bp`
- `/sys/bus/platform/drivers/gpio-jingshang/*/rst`
- `/sys/bus/platform/drivers/gpio-jingshang/*/sim_ctl0`
- `/sys/bus/platform/drivers/gpio-jingshang/*/sim_ctl1`
- `/sys/bus/platform/drivers/gpio-jingshang/*/sat_1p8_en`
- `/sys/bus/platform/drivers/gpio-jingshang/*/tt_uart_en`
- `/sys/bus/platform/drivers/gpio-jingshang/*/pwr_ctl_1p1`
- `/sys/bus/platform/drivers/gpio-jingshang/*/pwr_ctl_3p3`
- `TT_VOLTAGE_ENABLE` = `0xc0047900` on `/dev/tt_chip`<br>
  <sub>`TT_VOLTAGE_ENABLE` = `0xc0047900`，用于 `/dev/tt_chip`</sub>
- `TT_VOLTAGE_DISABLE` = `0xc0047901` on `/dev/tt_chip`<br>
  <sub>`TT_VOLTAGE_DISABLE` = `0xc0047901`，用于 `/dev/tt_chip`</sub>
- `TT_VOLTAGE_SET` = `0xc00c7902` on `/dev/tt_chip`<br>
  <sub>`TT_VOLTAGE_SET` = `0xc00c7902`，用于 `/dev/tt_chip`</sub>
- `TT_VOLTAGE_GET` = `0xc0087903` on `/dev/tt_chip`<br>
  <sub>`TT_VOLTAGE_GET` = `0xc0087903`，用于 `/dev/tt_chip`</sub>
- `TT_CLK_ENABLE` = `0xc0047904` on `/dev/tt_chip`<br>
  <sub>`TT_CLK_ENABLE` = `0xc0047904`，用于 `/dev/tt_chip`</sub>
- `TT_CLK_DISABLE` = `0xc0047905` on `/dev/tt_chip`<br>
  <sub>`TT_CLK_DISABLE` = `0xc0047905`，用于 `/dev/tt_chip`</sub>
- `TT_RST_GPIO_SET_VALUE` = `0xc0047906` on `/dev/tt_chip`<br>
  <sub>`TT_RST_GPIO_SET_VALUE` = `0xc0047906`，用于 `/dev/tt_chip`</sub>
- `TT_AP2CP_GPIO_SET_VALUE` = `0xc0047907` on `/dev/tt_chip`<br>
  <sub>`TT_AP2CP_GPIO_SET_VALUE` = `0xc0047907`，用于 `/dev/tt_chip`</sub>
- `TT_STATE_GET` = `0xc0087908` on `/dev/tt_chip`<br>
  <sub>`TT_STATE_GET` = `0xc0087908`，用于 `/dev/tt_chip`</sub>
- `TT_CP2AP_GPIO_GET_VALUE` = `0xc0047909` on `/dev/tt_chip`<br>
  <sub>`TT_CP2AP_GPIO_GET_VALUE` = `0xc0047909`，用于 `/dev/tt_chip`</sub>
- `TT_TT_UART_EN_SET_VALUE` = `0xc004790a` on `/dev/tt_chip`<br>
  <sub>`TT_TT_UART_EN_SET_VALUE` = `0xc004790a`，用于 `/dev/tt_chip`</sub>
- `TT_AP2CP_GPIO_GET_VALUE` = `0xc004790e` on `/dev/tt_chip`<br>
  <sub>`TT_AP2CP_GPIO_GET_VALUE` = `0xc004790e`，用于 `/dev/tt_chip`</sub>
- Netlink: NETLINK_KOBJECT_UEVENT KOBJ_CHANGE with STATUS=<stable raw level><br>
  <sub>Netlink：NETLINK_KOBJECT_UEVENT 的 KOBJ_CHANGE，带 STATUS=<稳定的原始电平></sub>
