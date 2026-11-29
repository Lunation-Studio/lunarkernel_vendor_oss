// SPDX-License-Identifier: GPL-2.0

#include <linux/export.h>
#include <linux/netdevice.h>
#include <net/genetlink.h>
#include <net/netfilter/nf_conntrack.h>
#include <net/sock.h>
#include <net/tcp.h>

#include "net_ext.h"

struct net *lunar_rust_helper_genl_net(struct genl_info *info)
{
	return genl_info_net(info);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_genl_net);

struct sk_buff *lunar_rust_helper_genl_alloc(size_t len, gfp_t flags)
{
	return genlmsg_new(len, flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_genl_alloc);

void lunar_rust_helper_genl_free(struct sk_buff *skb)
{
	nlmsg_free(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_genl_free);

void lunar_rust_helper_genl_end(struct sk_buff *skb, void *header)
{
	genlmsg_end(skb, header);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_genl_end);

int lunar_rust_helper_genl_multicast(const struct genl_family *family,
				     struct net *net, struct sk_buff *skb,
				     u32 port, u32 group, gfp_t flags)
{
	return genlmsg_multicast_netns(family, net, skb, port, group, flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_genl_multicast);

int lunar_rust_helper_genl_unicast(struct net *net, struct sk_buff *skb,
				   u32 port)
{
	return genlmsg_unicast(net, skb, port);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_genl_unicast);

int lunar_rust_helper_skb_network_offset(const struct sk_buff *skb)
{
	return skb_network_offset(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_network_offset);

bool lunar_rust_helper_skb_is_gso(const struct sk_buff *skb)
{
	return skb_is_gso(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_is_gso);

u32 lunar_rust_helper_skb_mark(const struct sk_buff *skb)
{
	return READ_ONCE(skb->mark);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_mark);

const struct net_device *lunar_rust_helper_skb_device(const struct sk_buff *skb)
{
	return skb->dev;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_device);

struct sock *lunar_rust_helper_skb_full_socket(struct sk_buff *skb)
{
#ifdef CONFIG_INET
	struct sock *sk = READ_ONCE(skb->sk);

	if (sk && READ_ONCE(sk->sk_state) == TCP_NEW_SYN_RECV &&
	    inet_reqsk(sk)->syncookie)
		return NULL;
#endif
	return skb_to_full_sk(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_full_socket);

bool lunar_rust_helper_sock_owner(const struct sock *sk, bool stream_or_dgram,
				  u32 *uid)
{
	if (!sk_fullsock(sk) ||
	    (stream_or_dgram && sk->sk_type != SOCK_STREAM &&
	     sk->sk_type != SOCK_DGRAM))
		return false;
	*uid = __kuid_val(READ_ONCE(sk->sk_uid));
	return true;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sock_owner);

void lunar_rust_helper_netdev_name(const struct net_device *dev, u8 *name)
{
	if (dev)
		strscpy_pad(name, dev->name, IFNAMSIZ);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_name);

bool lunar_rust_helper_netdev_copy_addr(const struct net_device *dev, u8 *addr,
					size_t len)
{
	if (!dev || dev->addr_len != len)
		return false;
	memcpy(addr, dev->dev_addr, len);
	return true;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_copy_addr);

u32 lunar_rust_helper_network_cpu(void)
{
	return raw_smp_processor_id();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_network_cpu);

void *lunar_rust_helper_skb_conntrack(const struct sk_buff *skb, u32 *info)
{
#if IS_ENABLED(CONFIG_NF_CONNTRACK)
	enum ip_conntrack_info ctinfo;
	struct nf_conn *conn = nf_ct_get(skb, &ctinfo);

	*info = ctinfo;
	return conn;
#else
	return NULL;
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_conntrack);

u64 lunar_rust_helper_conntrack_oem_read(const void *conn)
{
#if IS_ENABLED(CONFIG_NF_CONNTRACK) && defined(CONFIG_ANDROID_VENDOR_OEM_DATA)
	return READ_ONCE(((const struct nf_conn *)conn)->android_oem_data1);
#else
	return 0;
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_conntrack_oem_read);

void lunar_rust_helper_conntrack_oem_write(void *conn, u64 value)
{
#if IS_ENABLED(CONFIG_NF_CONNTRACK) && defined(CONFIG_ANDROID_VENDOR_OEM_DATA)
	WRITE_ONCE(((struct nf_conn *)conn)->android_oem_data1, value);
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_conntrack_oem_write);
