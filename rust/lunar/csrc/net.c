// SPDX-License-Identifier: GPL-2.0
#include <linux/ip.h>
#include <linux/init.h>
#include <linux/module.h>
#include <linux/netfilter.h>
#include <linux/slab.h>
#include <linux/srcu.h>
#include <net/ipv6.h>
#include <net/netlink.h>
#include <net/request_sock.h>
#include <net/sock.h>

#include "net.h"

void lunar_rust_netlink_input(void *skb, void *sk, unsigned int protocol);

static struct srcu_struct netlink_readers;
static bool netlink_ready;

static int __init lunar_netlink_init(void)
{
	int error = init_srcu_struct(&netlink_readers);

	if (error)
		return error;
	/* Publish the initialized SRCU domain before accepting open or read. */
	smp_store_release(&netlink_ready, true);
	return 0;
}
subsys_initcall(lunar_netlink_init);

int lunar_rust_helper_netlink_read_lock(void)
{
	/* Pairs with lunar_netlink_init() before touching netlink_readers. */
	if (!smp_load_acquire(&netlink_ready))
		return -ENODEV;
	return srcu_read_lock(&netlink_readers);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_read_lock);

void lunar_rust_helper_netlink_read_unlock(int index)
{
	srcu_read_unlock(&netlink_readers, index);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_read_unlock);

void lunar_rust_helper_netlink_drain(void)
{
	synchronize_srcu(&netlink_readers);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_drain);

static void netlink_input(struct sk_buff *skb)
{
	struct sock *sk = skb->sk;

	lunar_rust_netlink_input(skb, sk, sk->sk_protocol);
}

void *lunar_rust_helper_netlink_open(struct module *owner, int protocol,
				     unsigned int groups)
{
	struct netlink_kernel_cfg cfg = { .input = netlink_input,
					  .groups = groups };

	/* Pairs with lunar_netlink_init() before publishing a socket. */
	if (!smp_load_acquire(&netlink_ready))
		return NULL;
	return __netlink_kernel_create(&init_net, protocol, owner, &cfg);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_open);

void lunar_rust_helper_netlink_close(void *sk)
{
	netlink_kernel_release(sk);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_close);

void *lunar_rust_helper_netlink_alloc(unsigned int len, unsigned int port,
				      unsigned int seq, u16 type, u16 flags,
				      bool atomic, void **payload)
{
	struct sk_buff *skb;
	struct nlmsghdr *header;

	skb = alloc_skb(nlmsg_total_size(len),
			atomic ? GFP_ATOMIC : GFP_KERNEL);
	if (!skb)
		return NULL;
	header = nlmsg_put(skb, port, seq, type, len, flags);
	if (!header) {
		kfree_skb(skb);
		return NULL;
	}
	*payload = nlmsg_data(header);
	memset(*payload, 0, len);
	return skb;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_alloc);

void lunar_rust_helper_netlink_free(void *skb)
{
	kfree_skb(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_free);

int lunar_rust_helper_netlink_send(void *sk, void *skb, unsigned int port)
{
	return netlink_unicast(sk, skb, port, MSG_DONTWAIT);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_send);

int lunar_rust_helper_netlink_multicast(void *sk, void *skb, unsigned int port,
					unsigned int group, bool atomic)
{
	NETLINK_CB((struct sk_buff *)skb).dst_group = group;
	return netlink_broadcast(sk, skb, port, group,
				 atomic ? GFP_ATOMIC : GFP_KERNEL);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_multicast);

unsigned int lunar_rust_helper_netlink_uid(const void *skb)
{
	return __kuid_val(NETLINK_CREDS((const struct sk_buff *)skb)->uid);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netlink_uid);

unsigned int lunar_rust_helper_skb_len(const void *skb)
{
	return ((const struct sk_buff *)skb)->len;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_len);

struct lunar_nf_hook {
	struct nf_hook_ops ops;
	unsigned int (*run)(void *skb);
};

static unsigned int packet_hook(void *priv, struct sk_buff *skb,
				const struct nf_hook_state *state)
{
	struct lunar_nf_hook *hook = priv;

	return hook->run(skb);
}

void *lunar_rust_helper_packet_hook_register(u8 family, unsigned int point,
					     int priority,
					     unsigned int (*run)(void *skb))
{
	struct lunar_nf_hook *hook;
	int error;

	hook = kmalloc(sizeof(*hook), GFP_KERNEL);
	if (!hook)
		return ERR_PTR(-ENOMEM);
	hook->run = run;
	hook->ops = (struct nf_hook_ops){ .hook = packet_hook,
					  .priv = hook,
					  .pf = family,
					  .hooknum = point,
					  .priority = priority };
	error = nf_register_net_hook(&init_net, &hook->ops);
	if (error) {
		kfree(hook);
		return ERR_PTR(error);
	}
	return hook;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_packet_hook_register);

void lunar_rust_helper_packet_hook_unregister(void *handle)
{
	struct lunar_nf_hook *hook = handle;

	nf_unregister_net_hook(&init_net, &hook->ops);
	synchronize_net();
	kfree(hook);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_packet_hook_unregister);

int lunar_rust_helper_packet_ip_protocol(const void *packet, u8 family)
{
	const struct sk_buff *skb = packet;
	struct iphdr header, *ip;
	unsigned int offset = 0;
	unsigned short frag = 0;

	if (family == NFPROTO_IPV6)
		return ipv6_find_hdr(skb, &offset, -1, &frag, NULL);
	ip = skb_header_pointer(skb, skb_network_offset(skb), sizeof(header),
				&header);
	return ip ? ip->protocol : -1;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_packet_ip_protocol);

void *lunar_rust_helper_packet_socket(const void *skb)
{
	return READ_ONCE(((const struct sk_buff *)skb)->sk);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_packet_socket);

unsigned int lunar_rust_helper_packet_socket_state(const void *sock)
{
	return READ_ONCE(((const struct sock *)sock)->sk_state);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_packet_socket_state);

void *lunar_rust_helper_packet_socket_listener(const void *sock, bool borrowed)
{
	const struct request_sock *request = inet_reqsk(sock);

	if (!borrowed && request->syncookie)
		return NULL;
	return READ_ONCE(request->rsk_listener);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_packet_socket_listener);

bool lunar_rust_helper_packet_socket_uid(void *sock, u32 *uid)
{
	struct sock *sk = sock;
	struct socket *socket;
	bool present;

	read_lock_bh(&sk->sk_callback_lock);
	socket = READ_ONCE(sk->sk_socket);
	present = !!socket;
	if (present)
		*uid = __kuid_val(SOCK_INODE(socket)->i_uid);
	read_unlock_bh(&sk->sk_callback_lock);
	return present;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_packet_socket_uid);
