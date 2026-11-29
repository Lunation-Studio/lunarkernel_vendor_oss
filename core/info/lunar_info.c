// SPDX-License-Identifier: GPL-2.0
/*
 * /sys/kernel/lunar: identification of the running LunarKernel.
 *
 * The build tool passes LUNAR_ANDROID_VERSION, LUNAR_KMI_GENERATION,
 * LUNAR_OGKI, LUNAR_SOURCE_ID and LUNAR_PRODUCT_VERSION; the fallbacks below
 * keep the file buildable without them. module_blocklist lists the names in
 * LUNAR_BLOCKED_MODULES, the kernel blocklist of the build, which the build
 * tool passes to this file in both forms, built in and as a module.
 */

#include <linux/init.h>
#include <linux/kobject.h>
#include <linux/module.h>
#include <linux/string.h>
#include <linux/sysfs.h>
#include <linux/version.h>
#include <lunar/info.h>

#ifndef LUNAR_ANDROID_VERSION
#define LUNAR_ANDROID_VERSION 0
#endif

#ifndef LUNAR_KMI_GENERATION
#define LUNAR_KMI_GENERATION 0
#endif

#ifndef LUNAR_OGKI
#define LUNAR_OGKI 0
#endif

#ifndef LUNAR_SOURCE_ID
#define LUNAR_SOURCE_ID "unknown"
#endif

#ifndef LUNAR_PRODUCT_VERSION
#define LUNAR_PRODUCT_VERSION "unknown"
#endif

#ifndef LUNAR_BLOCKED_MODULES
#define LUNAR_BLOCKED_MODULES ""
#endif

static const char module_blocklist_names[] = LUNAR_BLOCKED_MODULES;

static struct kobject *lunar_kobj;

struct kobject *lunar_info_kobj(void)
{
	return lunar_kobj;
}

static ssize_t version_show(struct kobject *kobj, struct kobj_attribute *attr,
			    char *buf)
{
	return sysfs_emit(buf, "%s\n", LUNAR_PRODUCT_VERSION);
}

static ssize_t flavor_show(struct kobject *kobj, struct kobj_attribute *attr,
			   char *buf)
{
	return sysfs_emit(buf, "%s\n", LUNAR_OGKI ? "ogki" : "gki");
}

static ssize_t kmi_show(struct kobject *kobj, struct kobj_attribute *attr,
			char *buf)
{
	return sysfs_emit(buf, "android%d-%d.%d:%d\n", LUNAR_ANDROID_VERSION,
			  LINUX_VERSION_CODE >> 16,
			  (LINUX_VERSION_CODE >> 8) & 0xff,
			  LUNAR_KMI_GENERATION);
}

static ssize_t source_show(struct kobject *kobj, struct kobj_attribute *attr,
			   char *buf)
{
	return sysfs_emit(buf, "%s\n", LUNAR_SOURCE_ID);
}

static ssize_t module_blocklist_show(struct kobject *kobj,
				     struct kobj_attribute *attr, char *buf)
{
	size_t i, len = strlen(module_blocklist_names);

	if (len > PAGE_SIZE - 2)
		len = PAGE_SIZE - 2;
	for (i = 0; i < len; i++)
		buf[i] = module_blocklist_names[i] == ',' ?
				 '\n' :
				 module_blocklist_names[i];
	if (len)
		buf[len++] = '\n';
	return len;
}

static struct kobj_attribute version_attr = __ATTR_RO(version);
static struct kobj_attribute flavor_attr = __ATTR_RO(flavor);
static struct kobj_attribute kmi_attr = __ATTR_RO(kmi);
static struct kobj_attribute source_attr = __ATTR_RO(source);
static struct kobj_attribute module_blocklist_attr =
	__ATTR_RO(module_blocklist);

static struct attribute *lunar_attrs[] = {
	&version_attr.attr, &flavor_attr.attr,		 &kmi_attr.attr,
	&source_attr.attr,  &module_blocklist_attr.attr, NULL,
};

static const struct attribute_group lunar_group = {
	.attrs = lunar_attrs,
};

static int __init lunar_info_init(void)
{
	int ret;

	lunar_kobj = kobject_create_and_add("lunar", kernel_kobj);
	if (!lunar_kobj)
		return -ENOMEM;

	ret = sysfs_create_group(lunar_kobj, &lunar_group);
	if (ret) {
		kobject_put(lunar_kobj);
		lunar_kobj = NULL;
	}
	return ret;
}

static void __exit lunar_info_exit(void)
{
	sysfs_remove_group(lunar_kobj, &lunar_group);
	kobject_put(lunar_kobj);
}

module_init(lunar_info_init);
module_exit(lunar_info_exit);
