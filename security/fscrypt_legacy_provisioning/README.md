# fscrypt legacy provisioning keys · fscrypt 旧版配置密钥

Lets Android 14 and older vold store hardware-wrapped keys as
"fscrypt-provisioning" keys on a 6.18 kernel: that vold leaves the payload flag
at 0, which 6.18 reads as a raw key of at most 64 bytes.<br>
<sub>让 Android 14 及更早版本的 vold 能在 6.18 内核上以 `fscrypt-provisioning` 类型保存硬件封装的密钥。旧版 vold 将载荷标志留为 0，而 6.18 将其读取为最长 64 字节的原始密钥。</sub>
