// SPDX-License-Identifier: GPL-2.0
/*
 * C half of the lunar_blkio sample: test keys for lunar::crypto.
 *
 * User space adds fscrypt-provisioning keys with add_key(); the test image has
 * no keyctl, so this adds the keys from the kernel instead, to a keyring of
 * its own that root (the insmod task) may search: one v2 key (identifier
 * specifier), one v1 key (descriptor specifier) and one "user" key with the
 * same bytes as the v2 key. Byte i of each key is LUNAR_BLKIO_KEY_BYTE(i).
 */

#include <linux/cred.h>
#include <linux/err.h>
#include <linux/key.h>
#include <linux/slab.h>
#include <linux/string.h>
#include <uapi/linux/fscrypt.h>
#include "keys.h"

#define KEY_PERM_TEST (KEY_POS_ALL | KEY_USR_ALL)

struct test_ring {
	struct key *ring;
	struct key *keys[3];
};

static struct key *test_key(struct key *ring, const char *type,
			    const char *desc, u32 spec)
{
	struct {
		struct fscrypt_provisioning_key_payload head;
		u8 raw[LUNAR_BLKIO_KEY_SIZE];
	} payload = { .head.type = spec };
	const void *data = &payload;
	size_t size = sizeof(payload);
	key_ref_t ref;
	int i;

	for (i = 0; i < LUNAR_BLKIO_KEY_SIZE; i++)
		payload.raw[i] = LUNAR_BLKIO_KEY_BYTE(i);
	if (!spec) {
		data = payload.raw;
		size = sizeof(payload.raw);
	}
	ref = key_create_or_update(make_key_ref(ring, true), type, desc, data,
				   size, KEY_PERM_TEST, KEY_ALLOC_NOT_IN_QUOTA);
	memzero_explicit(&payload, sizeof(payload));
	if (IS_ERR(ref))
		return ERR_CAST(ref);
	return key_ref_to_ptr(ref);
}

void *lunar_blkio_keys_add(struct lunar_blkio_keys *keys)
{
	struct test_ring *ring;
	struct key *key;
	int ret;

	ring = kzalloc(sizeof(*ring), GFP_KERNEL);
	if (!ring)
		return ERR_PTR(-ENOMEM);
	ring->ring = keyring_alloc("lunar_blkio", GLOBAL_ROOT_UID,
				   GLOBAL_ROOT_GID, current_cred(),
				   KEY_PERM_TEST, KEY_ALLOC_NOT_IN_QUOTA, NULL,
				   NULL);
	if (IS_ERR(ring->ring)) {
		ret = PTR_ERR(ring->ring);
		kfree(ring);
		return ERR_PTR(ret);
	}

	key = test_key(ring->ring, "fscrypt-provisioning", "lunar:v2",
		       FSCRYPT_KEY_SPEC_TYPE_IDENTIFIER);
	if (IS_ERR(key))
		goto fail;
	ring->keys[0] = key;
	keys->v2 = key->serial;

	key = test_key(ring->ring, "fscrypt-provisioning", "lunar:v1",
		       FSCRYPT_KEY_SPEC_TYPE_DESCRIPTOR);
	if (IS_ERR(key))
		goto fail;
	ring->keys[1] = key;
	keys->v1 = key->serial;

	key = test_key(ring->ring, "user", "lunar:user", 0);
	if (IS_ERR(key))
		goto fail;
	ring->keys[2] = key;
	keys->user = key->serial;
	return ring;

fail:
	ret = PTR_ERR(key);
	lunar_blkio_keys_put(ring);
	return ERR_PTR(ret);
}

void lunar_blkio_keys_put(void *handle)
{
	struct test_ring *ring = handle;
	int i;

	for (i = 0; i < ARRAY_SIZE(ring->keys); i++) {
		if (!ring->keys[i])
			continue;
		key_revoke(ring->keys[i]);
		key_put(ring->keys[i]);
	}
	key_revoke(ring->ring);
	key_put(ring->ring);
	kfree(ring);
}
