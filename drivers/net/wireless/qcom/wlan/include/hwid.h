/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * hwid.h - interface of Xiaomi's hwid.ko, for the WLAN drivers that call it
 * (cnss2, icnss2 and qca_cld3).
 *
 * The declarations below match the symbols hwid.ko exports: each one's
 * genksyms CRC equals the module's, and the kCFI type hashes agree
 * (uint32_t(void) = 0x837de525, const char *(void) = 0x9b32cf31).
 *
 * Exported-symbol CRCs of hwid.ko (KBUILD_EXTRA_SYMBOLS must carry these):
 *   get_hw_build_adc        0x5729f0d4   get_hw_version_build    0x090a7fa1
 *   get_hw_country_version  0x1b138c6d   get_hw_version_major    0xae8bbffd
 *   get_hw_id_value         0x89a009ef   get_hw_version_minor    0x5d6bcb5d
 *   get_hw_project_adc      0xd2fa4265   get_hw_version_platform 0x4766f8d8
 *   product_name_get        0x0f12f8be
 */
#ifndef _XIAOMI_HWID_H
#define _XIAOMI_HWID_H

#include <linux/types.h>

/*
 * hwid.ko has four read-only (0444) module parameters.  It reads nothing from
 * the device tree or socinfo for them, so the boot chain has to pass them in
 * (kernel command line "hwid.<name>=" or modprobe options):
 *
 *   hwid_value   (u32)  packed hardware version, see below
 *   project      (u32)  project / platform number, see enum hw_project
 *   build_adc    (u32)  ADC reading of the build resistor
 *   project_adc  (u32)  ADC reading of the project resistor
 *
 * hwid.ko also creates /sys/hwid/{hwid_value,hwid_project,hwid_build_adc,
 * hwid_project_adc}; hwid_value and hwid_project print "0x%x\n", the two adc
 * files print "%d\n".
 *
 * hwid_value layout, as the getters read it:
 *   bits 31:20  country   get_hw_country_version() = value >> 20
 *   bits 19:16  build     get_hw_version_build()   = (value >> 16) & 0xf
 *   bits 31:16  "major"   get_hw_version_major()   = value >> 16
 *                         (a 16 bit read; it still contains the two fields above)
 *   bits 15:0   minor     get_hw_version_minor()   = value & 0xffff
 */
uint32_t get_hw_id_value(void);
uint32_t get_hw_version_platform(void); /* = module parameter "project" */
uint32_t get_hw_version_major(void);
uint32_t get_hw_version_minor(void);
uint32_t get_hw_version_build(void);
uint32_t get_hw_country_version(void);
uint32_t get_hw_project_adc(void);
uint32_t get_hw_build_adc(void);

/*
 * Project name for the current SoC, from a table inside hwid.ko:
 * socinfo_get_id() selects the table, "project" indexes it, "unknown" when
 * out of range.  The returned string is static (never freed).
 */
const char *product_name_get(void);

/* get_hw_country_version() values the WLAN drivers test for */
enum hw_country_version {
	/* checkpatch: allow CAMELCASE: This is a stock country enum name. */
	CountryCN = 0, /* "not CN build" log text of cld: value != 0 */
	/* checkpatch: allow CAMELCASE: This is a stock country enum name. */
	CountryGlobal = 1, /* BDF suffix "gl" */
	/* checkpatch: allow CAMELCASE: This is a stock country enum name. */
	CountryIndia = 2, /* BDF suffix "in" */
};

/*
 * get_hw_version_platform() values.  The numbers are the ones the WLAN
 * drivers compare against.  HARDWARE_PROJECT_N1 is the
 * identifier Xiaomi's open-source cnss2 uses and it is aurora (= 4, also the
 * index of "aurora" in the SM8650 table of product_name_get()); all other
 * identifiers are invented here from the BDF file name the drivers pick, so
 * rename freely.  The comments give the codename hwid.ko prints for that number
 * on the SoC whose table has an entry; the same number space is shared by
 * several SoCs, so a codename is only meaningful together with its SoC.
 *
 * product_name_get() tables in hwid.ko (socinfo id -> project number):
 *   557 PINEAPPLE (SM8650): 1 shennong 2 houji 3 manet 4 aurora 5 suiren 6 ruyi
 *                           7 goku 8..12 unknown 13 zorn
 *   614 CLIFFS    (SM8635): 8 peridot 9 chenfeng 10 muyu 11 uke
 *   636 VOLCANO   (SM7675): 12 amethyst 14 flourite
 *   519 KALAMA    (SM8550): 1 nuwa 2 fuxi 3 wangshu 4 socrates 5 ishtar 6 babylon
 *   457 SM8450    (waipio): 1 zeus 2 cupid 3 katyusha 4 ingres 5 zizhan 6 thor
 *                           7 loki 8 unicorn 9 ziyi 10 diting 11 caiwei 12 mayfly
 *
 * cnss2 special-cases 1..7, 10 and 13; icnss2 special-cases 8, 9 and 11..14
 * (everything else loads bdwlan.elf).
 */
enum hw_project {
	HARDWARE_PROJECT_UNKNOWN = 0,
	HARDWARE_PROJECT_N2 = 1, /* cnss2  bd_n2*   (SM8650: shennong) */
	HARDWARE_PROJECT_N3 = 2, /* cnss2  bd_n3*   (SM8650: houji) */
	HARDWARE_PROJECT_N11U = 3, /* cnss2  bd_n11u* (SM8650: manet) */
	HARDWARE_PROJECT_N1 = 4, /* cnss2  bd_n1*   (SM8650: aurora) */
	HARDWARE_PROJECT_N801 = 5, /* cnss2  bd_n801  (SM8650: suiren) */
	HARDWARE_PROJECT_N8 = 6, /* cnss2  bd_n8*   (SM8650: ruyi) */
	HARDWARE_PROJECT_N18 = 7, /* cnss2  bd_n18*  (SM8650: goku) */
	HARDWARE_PROJECT_N16T = 8, /* icnss2 bd_n16t* (SM8635: peridot) */
	HARDWARE_PROJECT_N9 = 9, /* icnss2 bd_n9*   (SM8635: chenfeng) */
	HARDWARE_PROJECT_O81 =
		10, /* cnss2  bd_o81*  (SM8635: muyu; icnss2: default) */
	HARDWARE_PROJECT_O82 = 11, /* icnss2 bd_o82*  (SM8635: uke) */
	HARDWARE_PROJECT_O16U = 12, /* icnss2 bd_o16u* (SM7675: amethyst) */
	HARDWARE_PROJECT_O11 =
		13, /* cnss2  bd_o11*  (SM8650: zorn); cld: no 6 GHz */
	HARDWARE_PROJECT_P16U = 14, /* icnss2 bd_p16u* (SM7675: flourite) */
};

#endif /* _XIAOMI_HWID_H */
