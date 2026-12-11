# oems/xiaomi/hw/wifi_gpio: Xiaomi Wi-Fi SAR GPIO (Rust) · 小米 Wi-Fi SAR GPIO（Rust）

Platform driver for xiaomi,xiaomi-wifi. Publishes raw SAR GPIO level through
wifi_sar.<br>
<sub>`xiaomi,xiaomi-wifi` 的平台驱动，通过 `wifi_sar` 发布 SAR GPIO 的原始电平。</sub>

## Interface · 接口

- Netlink: wifi_sar v1: admin command 1; command 2, u32 attribute 1, sar_event multicast<br>
  <sub>Netlink：wifi_sar v1：管理命令 1；命令 2，u32 属性 1，sar_event 组播组</sub>
