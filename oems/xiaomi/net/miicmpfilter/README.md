# Xiaomi ICMP unreachable notifications · 小米 ICMP 不可达通知

`miicmpfilter` creates the `icmp_unreach` generic netlink family in the initial
network namespace. Its `events` group delivers IPv4 unreachable notifications.
Commands 1 and 2 enable and disable its IPv4 post-routing hook respectively.<br>
<sub>`miicmpfilter` 在初始网络命名空间里创建 `icmp_unreach` generic netlink 族。它的 `events` 组下发 IPv4 不可达通知。命令 1 和 2 分别启用和停用它的 IPv4 post-routing 钩子。</sub>

Rust checks packet boundaries and assembles the address text. The native
adapter registers the hook and family and copies from linear or fragmented
skbs. A normal unload drains the hook before removing the family.<br>
<sub>Rust 检查包边界并拼出地址文本。原生适配层注册钩子和族，并从线性或分片的 skb 里拷贝数据。正常卸载会先排空钩子，再移除族。</sub>

## Interface · 接口

- Netlink: icmp_unreach v1, init_net, events multicast group<br>
  <sub>Netlink：icmp_unreach v1，init_net，events 多播组</sub>
- Netlink: 1 open and 2 close, both GENL_ADMIN_PERM<br>
  <sub>Netlink：1 打开、2 关闭，均为 GENL_ADMIN_PERM</sub>
- Netlink: 3 unreachable event: 1 native u16 port, 2 IPv4 text, 3 interface text, neither text NUL-terminated<br>
  <sub>Netlink：3 不可达事件：1 原生 u16 端口，2 IPv4 文本，3 接口文本，两段文本都不以 NUL 结尾</sub>
