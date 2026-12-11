<!-- Generated from the root README.md. Edit that file instead. -->

<div align="center">

# LunarKernel

### Vendor

**今夜月色真美，风也温柔**

![License: GPL-2.0-only](https://img.shields.io/badge/license-GPL--2.0--only-7aa2f7?style=flat-square&labelColor=2b2d42)
![Status: in development](https://img.shields.io/badge/status-in%20development-e0af68?style=flat-square&labelColor=2b2d42)
![Rust in the kernel](https://img.shields.io/badge/Rust-in%20the%20kernel-dea584?style=flat-square&labelColor=2b2d42&logo=rust&logoColor=white)

[Bilingual · 双语](../../README.md) | [English](../en/README.md) | [简体中文](README.md)

</div>

> [!NOTE]
> LunarKernel 目前还在开发中, 构建工具 `lunar` 在 [lunarkernel_build_oss](https://github.com/Lunation-Studio/lunarkernel_build_oss) 公开, 编译发布内核所使用的项目配置不公开

## 简介

此仓库用于存放 LunarKernel 的内核特性源码与这些特性需要的内核补丁, 以及 `lunar` Rust crate

源码随每次发布更新, 每次发布内核, 都会按 GPL 公开完整内核源码

## 设备

| 设备 | 内核分支 |
| --- | --- |
| 小米 14 Ultra | `android14-6.1` |
| 小米 17 Pro Max | `android16-6.12` |

这两台是我自用的设备, 大部分特性面向 `android16-6.12` 与 `android17-6.18`, 其余版本或机型未进行过充分测试, 不保证稳定性

## 反馈

遇到问题欢迎提 [issues](https://github.com/Lunation-Studio/lunarkernel_vendor_oss/issues), 这里的 pull request 不会被合并, 从 issue 里采纳的改动会出现在下一次发布里, 如果你愿意, 我可以带上 Co-authored-by

## 许可证

GPL-2.0-only ([LICENSE](../../LICENSE)).
