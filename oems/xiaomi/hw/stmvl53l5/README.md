# oems/xiaomi/hw/stmvl53l5: Xiaomi ST VL53L5 and VL53L8 time-of-flight sensor (Rust) · 小米 ST VL53L5 与 VL53L8 飞行时间传感器（Rust）

Xiaomi stock ranging ioctl ABI and ST VL53L5/L8 SPI and I2C sensor control.<br>
<sub>小米原厂测距 ioctl ABI，以及 ST VL53L5/L8 传感器的 SPI 和 I2C 控制。</sub>

## Interface · 接口

- `STMVL53L5_IOCTL_WRITE` = `0x40087001` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_WRITE` = `0x40087001`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_READ` = `0xc0087002` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_READ` = `0xc0087002`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_ROM_BOOT` = `0x80087003` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_ROM_BOOT` = `0x80087003`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_FW_LOAD` = `0x00007004` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_FW_LOAD` = `0x00007004`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_POWER` = `0xc0087006` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_POWER` = `0xc0087006`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_VERSION` = `0x80087007` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_VERSION` = `0x80087007`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_GET_ERROR` = `0x80087008` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_GET_ERROR` = `0x80087008`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_IRQ_OWNED` = `0x80087009` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_IRQ_OWNED` = `0x80087009`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_SET_SPEED` = `0x4008700a` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_SET_SPEED` = `0x4008700a`，用于 `/dev/stmvl53l5`</sub>
- `STMVL53L5_IOCTL_GET_REVID` = `0x8008700b` on `/dev/stmvl53l5`<br>
  <sub>`STMVL53L5_IOCTL_GET_REVID` = `0x8008700b`，用于 `/dev/stmvl53l5`</sub>
