# oems/xiaomi/hw/mi_t1: Xiaomi T1 GPIO control (Rust) · 小米 T1 GPIO 控制（Rust）

Xiaomi T1 GPIO sysfs, proc and native ioctl interfaces for mdm,mi_t1_chip.<br>
<sub>小米 T1 为 `mdm,mi_t1_chip` 提供的 GPIO sysfs、proc 和原生 ioctl 接口。</sub>

## Interface · 接口

- `/sys/bus/platform/drivers/gpio-mi-t1/*/satellite_ctl`
- `/sys/bus/platform/drivers/gpio-mi-t1/*/wwan_wlan_1`
- `/sys/bus/platform/drivers/gpio-mi-t1/*/wwan_wlan_2`
- `/sys/bus/platform/drivers/gpio-mi-t1/*/gpio174`
- `MI_T1_IOCTL_GPIO_SATELLITE_CTL_SET` = `0xc0047900` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_SATELLITE_CTL_SET` = `0xc0047900`，用于 `/dev/mi_t1_chip`</sub>
- `MI_T1_IOCTL_GPIO_WWAN_WLAN_1_SET` = `0xc0047901` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_WWAN_WLAN_1_SET` = `0xc0047901`，用于 `/dev/mi_t1_chip`</sub>
- `MI_T1_IOCTL_GPIO_WWAN_WLAN_2_SET` = `0xc0047902` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_WWAN_WLAN_2_SET` = `0xc0047902`，用于 `/dev/mi_t1_chip`</sub>
- `MI_T1_IOCTL_GPIO_SATELLITE_CTL_GET` = `0xc0047903` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_SATELLITE_CTL_GET` = `0xc0047903`，用于 `/dev/mi_t1_chip`</sub>
- `MI_T1_IOCTL_GPIO_WWAN_WLAN_1_GET` = `0xc0047904` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_WWAN_WLAN_1_GET` = `0xc0047904`，用于 `/dev/mi_t1_chip`</sub>
- `MI_T1_IOCTL_GPIO_WWAN_WLAN_2_GET` = `0xc0047905` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_WWAN_WLAN_2_GET` = `0xc0047905`，用于 `/dev/mi_t1_chip`</sub>
- `MI_T1_IOCTL_GPIO_QM13111_SET` = `0xc0047906` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_QM13111_SET` = `0xc0047906`，用于 `/dev/mi_t1_chip`</sub>
- `MI_T1_IOCTL_GPIO_QM13111_GET` = `0xc0047907` on `/dev/mi_t1_chip`<br>
  <sub>`MI_T1_IOCTL_GPIO_QM13111_GET` = `0xc0047907`，用于 `/dev/mi_t1_chip`</sub>
