# Xiaomi MiWiLL Ethernet multipath · 小米 MiWiLL 以太网多路径

`miwill` registers the `miwill` rtnetlink kind and creates `miw_oem%d` links at
load time. The `miwill_genl` family configures their lower Ethernet ports and
gateway and emits management and flow notifications. Stock calls the redundant
mode `redudancy`. The packet format uses EtherType `0xeee1` and an eight-byte
header.<br>
<sub>`miwill` 注册 `miwill` rtnetlink 类型，并在加载时创建 `miw_oem%d` 链路。`miwill_genl` 族配置它们的下层以太网口和网关，并发出管理和流通知。原厂把冗余模式叫作 `redudancy`。包格式使用 EtherType `0xeee1` 和八字节头。</sub>

Everything is Rust. `protocol.rs` encodes headers and keeps the duplicate
window, `mode.rs` holds the built-in modes and the duplicate state that all
links share, `link.rs` the per-link counters, addresses and mode,
`control.rs` parses the options that netlink sets, and `tracker.rs` is the
embedded application flow monitor. `ffi/` owns the kernel
objects: netdevices and their private area, lower ports and their RX handlers,
skb encapsulation, the management timer, generic netlink and the netfilter
hooks. Stock `miwill.ko` exports six symbols that let other modules register
modes and options; nothing used them, so this feature exports no symbols. The
embedded monitor registers its own local netfilter hooks and reports through
`miwill_genl` every 30 seconds.<br>
<sub>全部是 Rust。`protocol.rs` 编码头并维护去重窗口，`mode.rs` 保存内置模式和所有链路共用的去重状态，`link.rs` 保存每条链路的计数、地址和模式，`control.rs` 解析 netlink 设置的选项，`tracker.rs` 是内嵌的应用流监控。`ffi/` 管内核对象：网络设备及其私有区、下层端口及其 RX 处理函数、skb 封装、管理定时器、generic netlink 和 netfilter 钩子。原厂 `miwill.ko` 导出六个符号，供其他模块注册模式和选项；没有任何模块用过它们，所以本特性不导出符号。内嵌监控注册自己的本地 netfilter 钩子，每 30 秒通过 `miwill_genl` 上报。</sub>

## Interface · 接口

- Netlink: rtnetlink kind miwill, initial devices miw_oem%d with 16 TX and RX queues<br>
  <sub>Netlink：rtnetlink 类型 miwill，初始设备 miw_oem%d，16 个 TX 和 RX 队列</sub>
- Netlink: miwill_genl v1, init_net, miwill_event multicast group, maxattr=9<br>
  <sub>Netlink：miwill_genl v1，init_net，miwill_event 多播组，maxattr=9</sub>
- Netlink: 1 set options and 2 get (ACK only), both GENL_ADMIN_PERM<br>
  <sub>Netlink：1 设置选项、2 读取（仅 ACK），均为 GENL_ADMIN_PERM</sub>
- Netlink: 1 link name (string), 2 enable (u8), 3 mode (string), 4 gateway MAC (6 bytes), 5 and 6 lower device names (strings)<br>
  <sub>Netlink：1 链路名（字符串）、2 启用（u8）、3 模式（字符串）、4 网关 MAC（6 字节）、5 和 6 下层设备名（字符串）</sub>
- Netlink: 3 multicast event: 7 IPv4 address (4 wire bytes), 8 reset (u8), 9 flow report (12+56*n bytes)<br>
  <sub>Netlink：3 多播事件：7 IPv4 地址（4 个线路字节）、8 复位（u8）、9 流报告（12+56*n 字节）</sub>
- Netlink: 4 set monitored UIDs (GENL_ADMIN_PERM), attribute 9 (8+4*n native bytes)<br>
  <sub>Netlink：4 设置被监控 UID（GENL_ADMIN_PERM），属性 9（8+4*n 个原生字节）</sub>
