/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_NET_H
#define LUNAR_RUST_LUNAR_CSRC_NET_H

#include <linux/types.h>

struct module;

int lunar_rust_helper_netlink_read_lock(void);
void lunar_rust_helper_netlink_read_unlock(int index);
void lunar_rust_helper_netlink_drain(void);
void *lunar_rust_helper_netlink_open(struct module *owner, int protocol,
				     unsigned int groups);
void lunar_rust_helper_netlink_close(void *sk);
void *lunar_rust_helper_netlink_alloc(unsigned int len, unsigned int port,
				      unsigned int seq, u16 type, u16 flags,
				      bool atomic, void **payload);
void lunar_rust_helper_netlink_free(void *skb);
int lunar_rust_helper_netlink_send(void *sk, void *skb, unsigned int port);
int lunar_rust_helper_netlink_multicast(void *sk, void *skb, unsigned int port,
					unsigned int group, bool atomic);
unsigned int lunar_rust_helper_netlink_uid(const void *skb);
unsigned int lunar_rust_helper_skb_len(const void *skb);

void *lunar_rust_helper_packet_hook_register(u8 family, unsigned int point,
					     int priority,
					     unsigned int (*run)(void *skb));
void lunar_rust_helper_packet_hook_unregister(void *handle);
int lunar_rust_helper_packet_ip_protocol(const void *packet, u8 family);
void *lunar_rust_helper_packet_socket(const void *skb);
unsigned int lunar_rust_helper_packet_socket_state(const void *sock);
void *lunar_rust_helper_packet_socket_listener(const void *sock, bool borrowed);
bool lunar_rust_helper_packet_socket_uid(void *sock, u32 *uid);

#endif
