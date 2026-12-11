/* SPDX-License-Identifier: GPL-2.0 */
/* Declarations for the local C and Rust boundary. */
#ifndef LUNAR_TESTS_RUST_BLKIO_KEYS_H
#define LUNAR_TESTS_RUST_BLKIO_KEYS_H

#include <linux/types.h>

/* Byte i of every test key is LUNAR_BLKIO_KEY_BYTE(i). */
#define LUNAR_BLKIO_KEY_SIZE 64
#define LUNAR_BLKIO_KEY_BYTE(i) ((u8)((i) * 7 + 3))

/* Serial numbers of the keys that lunar_blkio_keys_add() adds. */
struct lunar_blkio_keys {
	/* "fscrypt-provisioning", FSCRYPT_KEY_SPEC_TYPE_IDENTIFIER */
	s32 v2;
	/* "fscrypt-provisioning", FSCRYPT_KEY_SPEC_TYPE_DESCRIPTOR */
	s32 v1;
	/* "user", the same bytes as v2's payload */
	s32 user;
};

/*
 * Adds a keyring owned by root with the three keys, searchable by root.
 * Returns a handle for lunar_blkio_keys_put() or an ERR_PTR(); process context.
 */
void *lunar_blkio_keys_add(struct lunar_blkio_keys *keys);
/* Revokes the three keys and the keyring of a lunar_blkio_keys_add() handle. */
void lunar_blkio_keys_put(void *handle);

#endif
