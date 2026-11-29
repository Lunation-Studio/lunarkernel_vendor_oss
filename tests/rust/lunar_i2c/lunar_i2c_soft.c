// SPDX-License-Identifier: GPL-2.0
/*
 * C half of the lunar_i2c sample: a fake I2C adapter with one client.
 *
 * The adapter implements master_xfer over a 256-byte register file at address
 * 0x50; the I2C core emulates SMBus on top of it. A write message sets the
 * register pointer with its first byte and writes the rest from there; a read
 * message reads from the pointer. The pointer advances by one per byte and
 * wraps at 256, so SMBus words come out little-endian.
 *
 * The client "lunar_i2c_dev" at 0x50 matches the Rust driver's i2c id table.
 * Removal deletes only the adapter: the I2C core unregisters its clients itself,
 * which unbinds the Rust driver while the adapter is being removed (the path
 * where lunar::i2c::Registration must not unregister a client twice).
 */

#include <linux/err.h>
#include <linux/i2c.h>
#include <linux/module.h>
#include <linux/slab.h>
#include "lunar_i2c_soft.h"

#define LUNAR_I2C_ADDR 0x50

struct lunar_i2c_soft {
	struct i2c_adapter adap;
	struct i2c_client *client;
	u8 regs[256];
	u8 ptr;
};

static int lunar_i2c_xfer(struct i2c_adapter *adap, struct i2c_msg *msgs,
			  int num)
{
	struct lunar_i2c_soft *soft = i2c_get_adapdata(adap);
	int i, j;

	for (i = 0; i < num; i++) {
		struct i2c_msg *m = &msgs[i];

		if (m->addr != LUNAR_I2C_ADDR)
			return -ENXIO;
		if (m->flags & I2C_M_RD) {
			for (j = 0; j < m->len; j++)
				m->buf[j] = soft->regs[soft->ptr++];
		} else if (m->len) {
			soft->ptr = m->buf[0];
			for (j = 1; j < m->len; j++)
				soft->regs[soft->ptr++] = m->buf[j];
		}
	}
	return num;
}

/* SMBus is emulated with master_xfer; no SMBus quick (zero-length messages). */
static u32 lunar_i2c_func(struct i2c_adapter *adap)
{
	return I2C_FUNC_I2C | (I2C_FUNC_SMBUS_EMUL & ~I2C_FUNC_SMBUS_QUICK);
}

static const struct i2c_algorithm lunar_i2c_algo = {
	.master_xfer = lunar_i2c_xfer,
	.functionality = lunar_i2c_func,
};

void *lunar_i2c_soft_add(void)
{
	struct i2c_board_info info = { I2C_BOARD_INFO("lunar_i2c_dev",
						      LUNAR_I2C_ADDR) };
	struct lunar_i2c_soft *soft;
	int ret;

	soft = kzalloc(sizeof(*soft), GFP_KERNEL);
	if (!soft)
		return ERR_PTR(-ENOMEM);

	soft->adap.owner = THIS_MODULE;
	soft->adap.algo = &lunar_i2c_algo;
	strscpy(soft->adap.name, "lunar_i2c fake adapter",
		sizeof(soft->adap.name));
	i2c_set_adapdata(&soft->adap, soft);
	ret = i2c_add_adapter(&soft->adap);
	if (ret) {
		kfree(soft);
		return ERR_PTR(ret);
	}

	soft->client = i2c_new_client_device(&soft->adap, &info);
	if (IS_ERR(soft->client)) {
		ret = PTR_ERR(soft->client);
		i2c_del_adapter(&soft->adap);
		kfree(soft);
		return ERR_PTR(ret);
	}
	pr_info("lunar_i2c: adapter i2c-%d, client 0x%02x added\n",
		soft->adap.nr, LUNAR_I2C_ADDR);
	return soft;
}

int lunar_i2c_soft_nr(void *p)
{
	struct lunar_i2c_soft *soft = p;

	return soft->adap.nr;
}

void lunar_i2c_soft_del(void *p)
{
	struct lunar_i2c_soft *soft = p;

	i2c_del_adapter(&soft->adap);
	pr_info("lunar_i2c: adapter removed (the core unregistered its clients)\n");
	kfree(soft);
}
