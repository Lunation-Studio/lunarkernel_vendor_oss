/* SPDX-License-Identifier: GPL-2.0 */

#ifndef LUNAR_RUST_LUNAR_CSRC_NET_EXT_H
#define LUNAR_RUST_LUNAR_CSRC_NET_EXT_H

#include <linux/types.h>

struct genl_family;
struct genl_info;
struct net;
struct net_device;
struct sk_buff;
struct sock;

struct net *lunar_rust_helper_genl_net(struct genl_info *info);
struct sk_buff *lunar_rust_helper_genl_alloc(size_t len, gfp_t flags);
void lunar_rust_helper_genl_free(struct sk_buff *skb);
void lunar_rust_helper_genl_end(struct sk_buff *skb, void *header);
int lunar_rust_helper_genl_multicast(const struct genl_family *family,
				     struct net *net, struct sk_buff *skb,
				     u32 port, u32 group, gfp_t flags);
int lunar_rust_helper_genl_unicast(struct net *net, struct sk_buff *skb,
				   u32 port);

int lunar_rust_helper_skb_network_offset(const struct sk_buff *skb);
bool lunar_rust_helper_skb_is_gso(const struct sk_buff *skb);
u32 lunar_rust_helper_skb_mark(const struct sk_buff *skb);
const struct net_device *
lunar_rust_helper_skb_device(const struct sk_buff *skb);
struct sock *lunar_rust_helper_skb_full_socket(struct sk_buff *skb);
bool lunar_rust_helper_sock_owner(const struct sock *sk, bool stream_or_dgram,
				  u32 *uid);
void lunar_rust_helper_netdev_name(const struct net_device *dev, u8 *name);
bool lunar_rust_helper_netdev_copy_addr(const struct net_device *dev, u8 *addr,
					size_t len);
u32 lunar_rust_helper_network_cpu(void);
void *lunar_rust_helper_skb_conntrack(const struct sk_buff *skb, u32 *info);
u64 lunar_rust_helper_conntrack_oem_read(const void *conn);
void lunar_rust_helper_conntrack_oem_write(void *conn, u64 value);

#endif
