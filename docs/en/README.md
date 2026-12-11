<!-- Generated from the root README.md. Edit that file instead. -->

<div align="center">

# LunarKernel

### Vendor

**The moon is lovely tonight, and the wind is gentle.**

![License: GPL-2.0-only](https://img.shields.io/badge/license-GPL--2.0--only-7aa2f7?style=flat-square&labelColor=2b2d42)
![Status: in development](https://img.shields.io/badge/status-in%20development-e0af68?style=flat-square&labelColor=2b2d42)
![Rust in the kernel](https://img.shields.io/badge/Rust-in%20the%20kernel-dea584?style=flat-square&labelColor=2b2d42&logo=rust&logoColor=white)

[Bilingual · 双语](../../README.md) | [English](README.md) | [简体中文](../zh-CN/README.md)

</div>

> [!NOTE]
> LunarKernel is still in development. The build tool `lunar` is published in [lunarkernel_build_oss](https://github.com/Lunation-Studio/lunarkernel_build_oss); the project configuration used to build the released kernels is not public.

## About

This repository holds the source of LunarKernel's kernel features, the kernel patches they need, and the `lunar` Rust crate.

The source is updated with each release. Every kernel release comes with its complete kernel source, published under the GPL.

## Devices

| Device | Kernel branch |
| --- | --- |
| Xiaomi 14 Ultra (aurora) | `android14-6.1` |
| Xiaomi 17 Pro Max (popsicle) | `android16-6.12` |

These two are my own devices. Most features target `android16-6.12` and `android17-6.18`. Other kernel versions and devices have not been thoroughly tested, and their stability is not guaranteed.

## Feedback

If you run into a problem, [issues](https://github.com/Lunation-Studio/lunarkernel_vendor_oss/issues) are welcome. Pull requests here are not merged. Changes accepted from an issue appear in the next release, and if you like, I can credit you with a Co-authored-by trailer.

## License

GPL-2.0-only ([LICENSE](../../LICENSE)).
