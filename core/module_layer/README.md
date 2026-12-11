# Boot-only module layer · 仅刷 boot 的模块层

Lets a boot-only install carry its modules in the kernel's built-in initramfs:
the built-in initramfs is unpacked after the bootloader's ramdisks, and an
in-kernel batch loader loads the modules after first stage through the normal
module load path.<br>
<sub>允许仅刷 boot 的安装将模块放在内核内建的 initramfs 中。内建 initramfs 在 bootloader 的 ramdisk 之后解包，内核中的批量加载器在第一阶段结束后沿正常的模块加载路径加载这些模块。</sub>
