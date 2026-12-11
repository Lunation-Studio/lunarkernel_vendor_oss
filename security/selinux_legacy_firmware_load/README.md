# SELinux firmware loads under an older policy · 旧版 SELinux 策略下的固件加载

Under a policy that does not define system:firmware_load (Android 14 and older),
skip that check as kernels of that time did, instead of denying every firmware
load as an unknown permission.<br>
<sub>如果策略没有定义 `system:firmware_load`（Android 14 及更早版本），就像当时的内核一样跳过这项检查，避免因权限未知而拒绝所有固件加载请求。</sub>
