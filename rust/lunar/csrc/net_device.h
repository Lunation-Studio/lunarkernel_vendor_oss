/* SPDX-License-Identifier: GPL-2.0 */

#ifndef LUNAR_RUST_LUNAR_CSRC_NET_DEVICE_H
#define LUNAR_RUST_LUNAR_CSRC_NET_DEVICE_H

#include <linux/ethtool.h>
#include <linux/if_arp.h>
#include <linux/netdevice.h>
#include <net/rtnetlink.h>

struct lunar_link_callbacks {
	void (*setup)(struct net_device *dev);
	int (*validate)(struct nlattr **tb, struct nlattr **data,
			struct netlink_ext_ack *ack);
	int (*newlink)(struct net_device *dev,
		       struct rtnl_newlink_params *params,
		       struct netlink_ext_ack *ack);
	void (*dellink)(struct net_device *dev, struct list_head *head);
};

struct lunar_device_callbacks {
	int (*init)(struct net_device *dev);
	void (*uninit)(struct net_device *dev);
	int (*open)(struct net_device *dev);
	int (*stop)(struct net_device *dev);
	netdev_tx_t (*start_xmit)(struct sk_buff *skb, struct net_device *dev);
	u16 (*select_queue)(struct net_device *dev, struct sk_buff *skb,
			    struct net_device *secondary);
	void (*change_rx_flags)(struct net_device *dev, int change);
	void (*set_rx_mode)(struct net_device *dev);
	int (*set_mac_address)(struct net_device *dev, void *address);
	int (*change_mtu)(struct net_device *dev, int mtu);
	void (*get_stats64)(struct net_device *dev,
			    struct rtnl_link_stats64 *stats);
	netdev_features_t (*fix_features)(struct net_device *dev,
					  netdev_features_t features);
	int (*change_carrier)(struct net_device *dev, bool carrier);
	netdev_features_t (*features_check)(struct sk_buff *skb,
					    struct net_device *dev,
					    netdev_features_t features);
};

struct lunar_ethtool_callbacks {
	void (*get_drvinfo)(struct net_device *dev,
			    struct ethtool_drvinfo *info);
	u32 (*get_link)(struct net_device *dev);
	int (*get_ts_info)(struct net_device *dev,
			   struct kernel_ethtool_ts_info *info);
};

struct lunar_ether_config {
	u64 hw_features;
	u64 features;
	u64 priv_set;
	u64 priv_clear;
	u32 flags_set;
	u32 flags_clear;
	u32 max_mtu;
	bool lltx;
	bool netns_immutable;
};

struct lunar_netdev_state {
	u64 priv_flags;
	u64 features;
	u32 flags;
	u32 mtu;
	u32 num_tx_queues;
	u16 type;
	u8 addr_len;
};

enum lunar_device_constants {
	LUNAR_NETDEV_ALIGN = NETDEV_ALIGN,
	LUNAR_NET_NAME_ENUM = NET_NAME_ENUM,
	LUNAR_IFLA_ADDRESS = IFLA_ADDRESS,
	LUNAR_ETH_MAX_MTU = ETH_MAX_MTU,
	LUNAR_FEATURE_GSO_ENCAP = NETIF_F_GSO_ENCAP_ALL,
	LUNAR_FEATURE_GSO_UDP_L4 = NETIF_F_GSO_UDP_L4,
	LUNAR_FEATURE_GRO = NETIF_F_GRO,
	LUNAR_FEATURE_LRO = NETIF_F_LRO,
	LUNAR_FEATURE_GSO_MASK = NETIF_F_GSO_MASK,
	LUNAR_FEATURE_CSUM_MASK = NETIF_F_CSUM_MASK,
	LUNAR_FEATURE_HW_VLAN_TX = NETIF_F_HW_VLAN_CTAG_TX |
				   NETIF_F_HW_VLAN_STAG_TX,
	LUNAR_FEATURE_ONE_FOR_ALL = NETIF_F_ONE_FOR_ALL,
	LUNAR_FEATURE_ALL_FOR_ALL = NETIF_F_ALL_FOR_ALL,
};

void lunar_rust_helper_link_ops_init(struct rtnl_link_ops *ops,
				     const char *kind, size_t priv_size,
				     const struct lunar_link_callbacks *cb);
void lunar_rust_helper_net_ops_init(void *storage,
				    const struct lunar_device_callbacks *cb);
void lunar_rust_helper_ethtool_ops_init(
	void *storage, const struct lunar_ethtool_callbacks *cb);
void lunar_rust_helper_netdev_set_ops(struct net_device *dev,
				      const struct rtnl_link_ops *link,
				      const struct net_device_ops *ops,
				      const struct ethtool_ops *ethtool);
const struct rtnl_link_ops *
lunar_rust_helper_netdev_kind(const struct net_device *dev);
void *lunar_rust_helper_netdev_private(const struct net_device *dev);
void lunar_rust_helper_netdev_ether_setup(
	struct net_device *dev, const struct lunar_ether_config *config);
void lunar_rust_helper_netdev_state(const struct net_device *dev,
				    struct lunar_netdev_state *state);
void lunar_rust_helper_netdev_priv_flags(struct net_device *dev, u64 set,
					 u64 clear);
void lunar_rust_helper_netdev_store_mtu(struct net_device *dev, u32 mtu);
void lunar_rust_helper_netdev_get(struct net_device *dev);
void lunar_rust_helper_netdev_put(struct net_device *dev);
bool lunar_rust_helper_netdev_oper_up(const struct net_device *dev);
void lunar_rust_helper_netdev_lower_state(struct net_device *dev, bool up,
					  bool enabled);
void lunar_rust_helper_netdev_lock_addresses(struct net_device *dev);
void lunar_rust_helper_netdev_unlock_addresses(struct net_device *dev);
void lunar_rust_helper_netdev_tx_queues(struct net_device *dev, bool start);
u16 lunar_rust_helper_netdev_select_rx_queue(const struct net_device *dev,
					     struct sk_buff *skb);
netdev_features_t
lunar_rust_helper_netdev_tso_features(netdev_features_t features,
				      netdev_features_t mask);
void *lunar_rust_helper_netdev_rx_data(const struct net_device *dev);
bool lunar_rust_helper_netdev_rx_matches(const struct net_device *dev,
					 rx_handler_func_t *fn);
void lunar_rust_helper_netdev_assert_rtnl(void);
void lunar_rust_helper_netdev_resched(void);
void lunar_rust_helper_list_add_tail_rcu(struct list_head *node,
					 struct list_head *head);
void lunar_rust_helper_list_del_rcu(struct list_head *node);
void lunar_rust_helper_hlist_add_head_rcu(struct hlist_node *node,
					  struct hlist_head *head);
void lunar_rust_helper_hlist_del_rcu(struct hlist_node *node);

bool lunar_rust_helper_skb_make_head(struct sk_buff *skb, unsigned int linear,
				     unsigned int headroom);
struct sk_buff *lunar_rust_helper_skb_unshare_descriptor(struct sk_buff *skb);
void lunar_rust_helper_skb_free(struct sk_buff *skb, bool any_context);
void lunar_rust_helper_skb_set_dev(struct sk_buff *skb, struct net_device *dev);
const struct net_device *lunar_rust_helper_skb_dev(const struct sk_buff *skb);
bool lunar_rust_helper_skb_has_ether_header(const struct sk_buff *skb);
void lunar_rust_helper_skb_reset_headers(struct sk_buff *skb, int mac,
					 int network, int transport,
					 bool mac_len);
void lunar_rust_helper_skb_reset_mac(struct sk_buff *skb);
void lunar_rust_helper_skb_clear_rx_csum(struct sk_buff *skb);
u16 lunar_rust_helper_skb_protocol(const struct sk_buff *skb);
void lunar_rust_helper_skb_set_protocol(struct sk_buff *skb, u16 protocol);
void lunar_rust_helper_skb_or_mark(struct sk_buff *skb, u32 mark);
u8 lunar_rust_helper_skb_packet_type(const struct sk_buff *skb);

#endif
