# Lunar Rust block I/O sample · Lunar Rust 块 I/O 示例

Rust module on the lunar crate (android16-6.12, needs
`CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`): looks up fscrypt-provisioning test keys
that its C half adds, runs xts(aes) on a page, and, when `/dev/lunar_blkio`
exists, writes an inline-encrypted extent with asynchronous bios and checks the
ciphertext on the device against xts(aes), then writes and reads back extents
with `lunar::block::extent`, plain and with software encryption.
`qemu/run.sh` is the QEMU section
that makes the device a loop device and reloads the module<br>
<sub>基于 lunar crate 的 Rust 模块（android16-6.12，需要 `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`）：查找 C 部分添加的 fscrypt-provisioning 测试密钥，对一页数据做 xts(aes)；`/dev/lunar_blkio` 存在时，用异步 bio 写入一段内联加密的数据，并用 xts(aes) 核对设备上的密文，然后用 `lunar::block::extent` 写入并读回 extent（不加密和软件加密各一遍）。`qemu/run.sh` 是 QEMU 段脚本，它把该设备设成环回设备并重新加载模块。</sub>
