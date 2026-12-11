# Module swap · 模块替换

The `core/module_swap` feature is built-in only and supports only android14-6.1. Userspace loads `/vendor/lib/modules/<name>.ko` according to the stock `modules.load`. In `load_module()`, the kernel matches the name and the hash of the stock image, substitutes the replacement built into Image, and reruns the signature, ELF, and modinfo checks. This lets you replace a vendor module group, such as WLAN, by flashing only boot.<br>
<sub>特性 `core/module_swap` 只能内建，只支持 android14-6.1。用户态按原厂 `modules.load` 加载 `/vendor/lib/modules/<名>.ko`。内核在 `load_module()` 中匹配名字和原厂镜像的哈希，换成编进 Image 的替换件，再检查签名、ELF 和 modinfo。这样只刷 boot 就能替换一组厂商模块，例如 WLAN 模块组。</sub>

## Rules · 规则

- **All or nothing per group**. The first member loaded determines the state of the entire group. If it is a stock image on the allowlist, the group enters the "swapping" state. Each subsequent member must also be an allowlisted image from the same firmware set, or the kernel rejects the load (`-EPERM`). If the first member is absent from the allowlist, the group enters the "stock" state and the kernel loads all subsequent members unchanged. The state stays fixed until the next boot. The group can be unavailable, but it must never mix old and new modules.<br>
  <sub>**按组全有或全无**：组里第一个加载的成员决定整组。它是白名单里的原厂镜像，组就「替换中」，之后的成员也必须是同一批固件的白名单镜像，否则拒绝加载（`-EPERM`）；它不在白名单里，组就「原厂」，之后的成员一律原样加载。到下次开机前不变。宁可没有这组模块，也不新旧混用。</sub>
- The allowlist matches the "sha256 after stripping the signature trailer". If `finit_module()` passes `MODULE_INIT_IGNORE_MODVERSIONS` or `MODULE_INIT_IGNORE_VERMAGIC`, the kernel leaves the signature trailer in place and treats the image as absent from the allowlist.<br>
  <sub>白名单按「去掉签名尾后的 sha256」比对；`finit_module()` 带 `MODULE_INIT_IGNORE_MODVERSIONS` 或 `MODULE_INIT_IGNORE_VERMAGIC` 时内核不去签名尾，这种加载一律算不在白名单。</sub>
- The kernel sets the group state before the first load succeeds. The first member still determines the state if it fails to load (init returns an error, or the signature or modinfo check fails). If the name appears in `module_blacklist=`, the kernel skips the table lookup and leaves the group state unchanged.<br>
  <sub>组状态在这次加载成功之前就定了：第一个成员加载失败（init 报错、签名或 modinfo 检查不过）也会把组定下来。名字在 `module_blacklist=` 里时不查表、不动组状态。</sub>
- A replacement must have the same name as the stock module. The kernel checks the name again after substitution and returns `-ENOEXEC` if it differs.<br>
  <sub>替换件必须和原厂同名，内核换完再核对一次，不同就 `-ENOEXEC`。</sub>
- If a module with the same name is already loaded (`MODULE_STATE_LIVE`), the kernel immediately returns `-EEXIST` without hashing or decompressing it. If the module is not loaded, including after a failed load attempt, the kernel goes through the swap process again without loading the stock image.<br>
  <sub>同名模块已经加载（`MODULE_STATE_LIVE`）时直接 `-EEXIST`，不算哈希、不解压；没加载（包括上次加载失败）就重走替换，不会把原厂镜像放进来。</sub>
- The build signs replacements with the signing key for the current kernel build (the same trust level as Image). With GKI's `CONFIG_MODULE_SIG_PROTECT`, the kernel treats them as GKI modules. They can use and export protected symbols. Stock unsigned vendor modules cannot do either. If an unsigned module outside the group imports a symbol that a group member exports and that is absent from the KMI symbol list, its load fails with `-EACCES` once the signed replacement takes over. The group must therefore be closed, with no outside modules depending on its exports. The vendor plugin `module-swap` runs check N3 on every allowlisted stock module set and fails the build if a set fails the check.<br>
  <sub>替换件用本次内核构建的签名密钥签（和 Image 同一个信任级别），所以在 GKI 的 `CONFIG_MODULE_SIG_PROTECT` 下按 GKI 自己的模块对待：可以使用、也可以导出受保护的符号，原厂的未签名厂商模块不行。后果：组外的未签名模块如果导入了某个成员导出、又不在 KMI 符号表里的符号，成员换成签名件后它会因 `-EACCES` 加载失败。所以组必须闭合，组外模块不能依赖组内的导出。供应商插件 `module-swap` 对白名单中的每个原厂模块集执行 N3 检查，任一模块集未通过都会导致构建失败。</sub>
- The feature adds no sysfs nodes and reports its state only in dmesg (prefix `lunar:`). This log is the only way to tell whether a swap took place. GKI enables `CONFIG_MODULE_SIG_PROTECT`, so even unsigned modules do not carry the `E` taint. `srcversion` differs only when the source code differs.<br>
  <sub>不加 sysfs 节点，状态只打 dmesg（前缀 `lunar:`），这是判断换没换的唯一依据：GKI 开了 `CONFIG_MODULE_SIG_PROTECT`，未签名模块也不带 `E` 污点；源码不同时 `srcversion` 才不同。</sub>
- Once the group is in the "stock" state, the kernel skips hashing when loading its members.<br>
  <sub>组已定为「原厂」后，成员加载时不再算哈希。</sub>

## Components · 组成

```
manifest.toml / config.toml / build.toml    config LUNAR_CORE_MODULE_SWAP (depends on CRYPTO_LIB_SHA256 and ZSTD_DECOMPRESS)
module_swap.c                  Table lookup, group state, decompression
include/module_swap.h          Installed as include/lunar/module_swap.h
patches/android14-6.1/               Call site in kernel/module/main.c
```

The feature names its plugin, `module-swap` (`plugin` in manifest.toml): only that plugin selects it, when the profile's device has a lunar-built module group, and writes its generated files; profiles and board layers do not name it. The stock module set list comes from that device's stock snapshots. The plugin generates `generated_table.h` and `generated_blobs.S`, and lunar writes the signed, compressed replacements to `blobs/<name>.ko.zst`. These outputs go in the staging directory (`lunar/core/module_swap/` in the kernel tree). Without a lunar-built group, the feature stays disabled.<br>
<sub>本特性点名它的插件 `module-swap`（manifest.toml 的 `plugin`）：只有这个插件选入本特性（profile 对应的设备有由 lunar 构建的模块组时）并写它的生成文件，profile 和板层不写它。原厂模块集列表来自该设备的原厂快照。插件生成 `generated_table.h` 和 `generated_blobs.S`，lunar 将签名并压缩后的替换件写入 `blobs/<名>.ko.zst`。这些产物位于暂存目录（内核树里的 `lunar/core/module_swap/`）。没有由 lunar 构建的模块组时，本特性保持关闭。</sub>
