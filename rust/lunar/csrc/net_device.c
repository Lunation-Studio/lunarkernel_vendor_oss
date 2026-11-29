// SPDX-License-Identifier: GPL-2.0

#include <linux/etherdevice.h>
#include <net/sch_generic.h>

#include "net_device.h"

void lunar_rust_helper_link_ops_init(struct rtnl_link_ops *ops,
				     const char *kind, size_t priv_size,
				     const struct lunar_link_callbacks *cb)
{
	const struct rtnl_link_ops initial = {
		.kind = kind,
		.priv_size = priv_size,
		.setup = cb->setup,
		.validate = cb->validate,
		.newlink = cb->newlink,
		.dellink = cb->dellink,
	};

	memcpy(ops, &initial, sizeof(initial));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_link_ops_init);

void lunar_rust_helper_net_ops_init(void *storage,
				    const struct lunar_device_callbacks *cb)
{
	const struct net_device_ops ops = {
		.ndo_init = cb->init,
		.ndo_uninit = cb->uninit,
		.ndo_open = cb->open,
		.ndo_stop = cb->stop,
		.ndo_start_xmit = cb->start_xmit,
		.ndo_select_queue = cb->select_queue,
		.ndo_change_rx_flags = cb->change_rx_flags,
		.ndo_set_rx_mode = cb->set_rx_mode,
		.ndo_set_mac_address = cb->set_mac_address,
		.ndo_change_mtu = cb->change_mtu,
		.ndo_get_stats64 = cb->get_stats64,
		.ndo_fix_features = cb->fix_features,
		.ndo_change_carrier = cb->change_carrier,
		.ndo_features_check = cb->features_check,
	};

	memcpy(storage, &ops, sizeof(ops));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_net_ops_init);

void lunar_rust_helper_ethtool_ops_init(
	void *storage, const struct lunar_ethtool_callbacks *cb)
{
	const struct ethtool_ops ops = {
		.get_drvinfo = cb->get_drvinfo,
		.get_link = cb->get_link,
		.get_ts_info = cb->get_ts_info,
	};

	memcpy(storage, &ops, sizeof(ops));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ethtool_ops_init);

void lunar_rust_helper_netdev_set_ops(struct net_device *dev,
				      const struct rtnl_link_ops *link,
				      const struct net_device_ops *ops,
				      const struct ethtool_ops *ethtool)
{
	dev->netdev_ops = ops;
	dev->ethtool_ops = ethtool;
	dev->rtnl_link_ops = link;
	dev->needs_free_netdev = true;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_set_ops);

const struct rtnl_link_ops *
lunar_rust_helper_netdev_kind(const struct net_device *dev)
{
	return READ_ONCE(dev->rtnl_link_ops);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_kind);

void *lunar_rust_helper_netdev_private(const struct net_device *dev)
{
	return netdev_priv(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_private);

void lunar_rust_helper_netdev_ether_setup(
	struct net_device *dev, const struct lunar_ether_config *config)
{
	ether_setup(dev);
	eth_hw_addr_random(dev);
	dev->max_mtu = config->max_mtu;
	dev->flags = (dev->flags | config->flags_set) & ~config->flags_clear;
	dev->priv_flags = (dev->priv_flags | config->priv_set) &
			  ~config->priv_clear;
	dev->lltx = config->lltx;
	dev->netns_immutable = config->netns_immutable;
	dev->hw_features |= config->hw_features;
	dev->features |= config->features | dev->hw_features;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_ether_setup);

void lunar_rust_helper_netdev_state(const struct net_device *dev,
				    struct lunar_netdev_state *state)
{
	*state = (struct lunar_netdev_state){
		.priv_flags = dev->priv_flags,
		.features = READ_ONCE(dev->features),
		.flags = READ_ONCE(dev->flags),
		.mtu = READ_ONCE(dev->mtu),
		.num_tx_queues = dev->num_tx_queues,
		.type = dev->type,
		.addr_len = dev->addr_len,
	};
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_state);

void lunar_rust_helper_netdev_priv_flags(struct net_device *dev, u64 set,
					 u64 clear)
{
	dev->priv_flags = (dev->priv_flags | set) & ~clear;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_priv_flags);

void lunar_rust_helper_netdev_store_mtu(struct net_device *dev, u32 mtu)
{
	WRITE_ONCE(dev->mtu, mtu);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_store_mtu);

void lunar_rust_helper_netdev_get(struct net_device *dev)
{
	dev_hold(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_get);

void lunar_rust_helper_netdev_put(struct net_device *dev)
{
	dev_put(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_put);

bool lunar_rust_helper_netdev_oper_up(const struct net_device *dev)
{
	return netif_oper_up(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_oper_up);

void lunar_rust_helper_netdev_lower_state(struct net_device *dev, bool up,
					  bool enabled)
{
	struct netdev_lag_lower_state_info info = {
		.link_up = up,
		.tx_enabled = enabled,
	};

	netdev_lower_state_changed(dev, &info);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_lower_state);

void lunar_rust_helper_netdev_lock_addresses(struct net_device *dev)
{
	netif_addr_lock_bh(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_lock_addresses);

void lunar_rust_helper_netdev_unlock_addresses(struct net_device *dev)
{
	netif_addr_unlock_bh(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_unlock_addresses);

void lunar_rust_helper_netdev_tx_queues(struct net_device *dev, bool start)
{
	if (start)
		netif_tx_start_all_queues(dev);
	else
		netif_tx_stop_all_queues(dev);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_tx_queues);

u16 lunar_rust_helper_netdev_select_rx_queue(const struct net_device *dev,
					     struct sk_buff *skb)
{
	u16 queue = skb_rx_queue_recorded(skb) ? skb_get_rx_queue(skb) : 0;

	qdisc_skb_cb(skb)->slave_dev_queue_mapping = skb->queue_mapping;
	return queue % dev->real_num_tx_queues;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_select_rx_queue);

netdev_features_t
lunar_rust_helper_netdev_tso_features(netdev_features_t features,
				      netdev_features_t mask)
{
	return netdev_add_tso_features(features, mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_tso_features);

void *lunar_rust_helper_netdev_rx_data(const struct net_device *dev)
{
	return rcu_dereference_rtnl(dev->rx_handler_data);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_rx_data);

bool lunar_rust_helper_netdev_rx_matches(const struct net_device *dev,
					 rx_handler_func_t *fn)
{
	rx_handler_func_t *current_handler =
		rcu_dereference_rtnl(dev->rx_handler);

	return fn ? current_handler == fn : !!current_handler;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_rx_matches);

void lunar_rust_helper_netdev_assert_rtnl(void)
{
	ASSERT_RTNL();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_assert_rtnl);

void lunar_rust_helper_netdev_resched(void)
{
	cond_resched();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_netdev_resched);

void lunar_rust_helper_list_add_tail_rcu(struct list_head *node,
					 struct list_head *head)
{
	list_add_tail_rcu(node, head);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_list_add_tail_rcu);

void lunar_rust_helper_list_del_rcu(struct list_head *node)
{
	list_del_rcu(node);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_list_del_rcu);

void lunar_rust_helper_hlist_add_head_rcu(struct hlist_node *node,
					  struct hlist_head *head)
{
	hlist_add_head_rcu(node, head);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_hlist_add_head_rcu);

void lunar_rust_helper_hlist_del_rcu(struct hlist_node *node)
{
	hlist_del_rcu(node);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_hlist_del_rcu);

bool lunar_rust_helper_skb_make_head(struct sk_buff *skb, unsigned int linear,
				     unsigned int headroom)
{
	return pskb_may_pull(skb, linear) && !skb_cow_head(skb, headroom);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_make_head);

struct sk_buff *lunar_rust_helper_skb_unshare_descriptor(struct sk_buff *skb)
{
	return skb_share_check(skb, GFP_ATOMIC);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_unshare_descriptor);

void lunar_rust_helper_skb_free(struct sk_buff *skb, bool any_context)
{
	if (any_context)
		dev_kfree_skb_any(skb);
	else
		kfree_skb(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_free);

void lunar_rust_helper_skb_set_dev(struct sk_buff *skb, struct net_device *dev)
{
	skb->dev = dev;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_set_dev);

const struct net_device *lunar_rust_helper_skb_dev(const struct sk_buff *skb)
{
	return skb->dev;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_dev);

bool lunar_rust_helper_skb_has_ether_header(const struct sk_buff *skb)
{
	return skb_mac_header_was_set(skb) && skb_headroom(skb) >= ETH_HLEN &&
	       skb_mac_header(skb) == skb->data - ETH_HLEN;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_has_ether_header);

void lunar_rust_helper_skb_reset_headers(struct sk_buff *skb, int mac,
					 int network, int transport,
					 bool mac_len)
{
	skb_set_mac_header(skb, mac);
	skb_set_network_header(skb, network);
	skb_set_transport_header(skb, transport);
	if (mac_len)
		skb_reset_mac_len(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_reset_headers);

void lunar_rust_helper_skb_reset_mac(struct sk_buff *skb)
{
	skb_reset_mac_header(skb);
	skb_reset_mac_len(skb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_reset_mac);

void lunar_rust_helper_skb_clear_rx_csum(struct sk_buff *skb)
{
	if (skb->ip_summed != CHECKSUM_COMPLETE)
		skb->ip_summed = CHECKSUM_NONE;
	skb->csum_level = 0;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_clear_rx_csum);

u16 lunar_rust_helper_skb_protocol(const struct sk_buff *skb)
{
	return ntohs(skb->protocol);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_protocol);

void lunar_rust_helper_skb_set_protocol(struct sk_buff *skb, u16 protocol)
{
	skb->protocol = htons(protocol);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_set_protocol);

void lunar_rust_helper_skb_or_mark(struct sk_buff *skb, u32 mark)
{
	skb->mark |= mark;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_or_mark);

u8 lunar_rust_helper_skb_packet_type(const struct sk_buff *skb)
{
	return skb->pkt_type;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_skb_packet_type);
