# Xiaomi network flow monitor · 小米网络流监控

`minet` publishes `minet_genl` independently of the MiWiLL device. The flow
monitor gathers TCP and UDP counters from the IPv4 and IPv6 local netfilter
paths, merges CPU-local observations, and multicasts snapshots every five
seconds. The stock family also carries traffic-control configuration and WLAN
activity events.<br>
<sub>`minet` 独立于 MiWiLL 设备发布 `minet_genl`。流监控从 IPv4 和 IPv6 的本地 netfilter 路径收集 TCP 和 UDP 计数，合并各 CPU 本地的观察，每五秒多播一次快照。原厂的族还承载流量控制配置和 WLAN 活动事件。</sub>

The native adapter provides bounded skb reads, socket and conntrack metadata,
generic netlink registration, delayed work, and a PM resume notification. Rust
owns the configuration and encodes netlink payloads without implicit padding.<br>
<sub>原生适配层提供有界的 skb 读取、socket 和 conntrack 元数据、generic netlink 注册、延迟工作和 PM 恢复通知。Rust 负责配置，并在不含隐式填充的情况下编码 netlink 载荷。</sub>

## Interface · 接口

- Netlink: minet_genl v1, init_net, minet_event multicast group, maxattr=4<br>
  <sub>Netlink：minet_genl v1，init_net，minet_event 多播组，maxattr=4</sub>
- Netlink: 1 set monitored UIDs, 3 set TC enable, 5 set TC list, 6 dump TC, all GENL_ADMIN_PERM and binary attribute 1<br>
  <sub>Netlink：1 设置被监控 UID、3 设置 TC 启用、5 设置 TC 列表、6 导出 TC，均为 GENL_ADMIN_PERM 和二进制属性 1</sub>
- Netlink: 2 flow notification (12-byte header plus 56 bytes per flow), 4 idle notification (48 bytes), attribute 1<br>
  <sub>Netlink：2 流通知（12 字节头加每流 56 字节）、4 空闲通知（48 字节），属性 1</sub>
- Netlink: 7 TC replies: attribute 1 enable status (12 bytes), 3 config (92 bytes), 4 UID list (8+5*n bytes), 2 dump status (native u32)<br>
  <sub>Netlink：7 TC 回复：属性 1 启用状态（12 字节）、3 配置（92 字节）、4 UID 列表（8+5*n 字节）、2 导出状态（原生 u32）</sub>
