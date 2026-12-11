<div align="center">

# LunarKernel

### Vendor

**The moon is lovely tonight, and the wind is gentle.**<br>
<sub>今夜月色真美，风也温柔</sub>

![License: GPL-2.0-only](https://img.shields.io/badge/license-GPL--2.0--only-7aa2f7?style=flat-square&labelColor=2b2d42)
![Status: in development](https://img.shields.io/badge/status-in%20development-e0af68?style=flat-square&labelColor=2b2d42)
![Rust in the kernel](https://img.shields.io/badge/Rust-in%20the%20kernel-dea584?style=flat-square&labelColor=2b2d42&logo=rust&logoColor=white)

[Bilingual · 双语](README.md) | [English](docs/en/README.md) | [简体中文](docs/zh-CN/README.md)

</div>

> [!NOTE]
> LunarKernel is still in development. The build tool `lunar` is published in [lunarkernel_build_oss](https://github.com/Lunation-Studio/lunarkernel_build_oss); the project configuration used to build the released kernels is not public.<br>
> <sub>LunarKernel 目前还在开发中, 构建工具 `lunar` 在 [lunarkernel_build_oss](https://github.com/Lunation-Studio/lunarkernel_build_oss) 公开, 编译发布内核所使用的项目配置不公开</sub>

## About · 简介

This repository holds the source of LunarKernel's kernel features, the kernel patches they need, and the `lunar` Rust crate.<br>
<sub>此仓库用于存放 LunarKernel 的内核特性源码与这些特性需要的内核补丁, 以及 `lunar` Rust crate</sub>

The source is updated with each release. Every kernel release comes with its complete kernel source, published under the GPL.<br>
<sub>源码随每次发布更新, 每次发布内核, 都会按 GPL 公开完整内核源码</sub>

## Devices · 设备

| Device<br><sub>设备</sub> | Kernel branch<br><sub>内核分支</sub> |
| --- | --- |
| Xiaomi 14 Ultra (aurora)<br><sub>小米 14 Ultra</sub> | `android14-6.1` |
| Xiaomi 17 Pro Max (popsicle)<br><sub>小米 17 Pro Max</sub> | `android16-6.12` |

These two are my own devices. Most features target `android16-6.12` and `android17-6.18`. Other kernel versions and devices have not been thoroughly tested, and their stability is not guaranteed.<br>
<sub>这两台是我自用的设备, 大部分特性面向 `android16-6.12` 与 `android17-6.18`, 其余版本或机型未进行过充分测试, 不保证稳定性</sub>

## Feedback · 反馈

If you run into a problem, [issues](https://github.com/Lunation-Studio/lunarkernel_vendor_oss/issues) are welcome. Pull requests here are not merged. Changes accepted from an issue appear in the next release, and if you like, I can credit you with a Co-authored-by trailer.<br>
<sub>遇到问题欢迎提 [issues](https://github.com/Lunation-Studio/lunarkernel_vendor_oss/issues), 这里的 pull request 不会被合并, 从 issue 里采纳的改动会出现在下一次发布里, 如果你愿意, 我可以带上 Co-authored-by</sub>

## License · 许可证

GPL-2.0-only ([LICENSE](LICENSE)).
