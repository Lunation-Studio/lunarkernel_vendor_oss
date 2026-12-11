// SPDX-License-Identifier: GPL-2.0-only
/*
 * The kernel half of lb: its parameters, the filemap and mmput hooks that
 * observe file pages, the page-table walk and advice of a target, and the
 * /dev/iorap_dev and /proc/iorap_node nodes. The policy is Rust.
 */

#include <linux/capability.h>
#include <linux/compat.h>
#include <linux/device.h>
#include <linux/file.h>
#include <linux/fs.h>
#include <linux/ktime.h>
#include <linux/mm.h>
#include <linux/mmap_lock.h>
#include <linux/module.h>
#include <linux/pagewalk.h>
#include <linux/pid.h>
#include <linux/proc_fs.h>
#include <linux/sched/mm.h>
#include <linux/sched/task.h>
#include <linux/seq_file.h>
#include <linux/sizes.h>
#include <linux/tracepoint.h>
#include <uapi/linux/fadvise.h>
#include <trace/hooks/mm.h>
#include <trace/hooks/sched.h>

#include "pages.h"

static unsigned int lb_max_pte_segment_count = 1638400;
module_param(lb_max_pte_segment_count, uint, 0644);
MODULE_PARM_DESC(lb_max_pte_segment_count,
		 "Maximum number of PTE segments the collector keeps.");

static unsigned int lb_pte_max_active_apps = 50;
module_param(lb_pte_max_active_apps, uint, 0644);
MODULE_PARM_DESC(lb_pte_max_active_apps,
		 "Maximum number of apps with active PTE collection.");

static bool lb_pte_anon_swapin_enable = true;
module_param(lb_pte_anon_swapin_enable, bool, 0644);
MODULE_PARM_DESC(
	lb_pte_anon_swapin_enable,
	"Allow swapping in anonymous pages from the collected PTE segments.");

static bool lb_pte_fadvise_enable;
module_param(lb_pte_fadvise_enable, bool, 0644);
MODULE_PARM_DESC(
	lb_pte_fadvise_enable,
	"Apply file advice to the collected mappings after revalidating them.");

static bool lb_pte_mark_file_anon_enable = true;
module_param(lb_pte_mark_file_anon_enable, bool, 0644);
MODULE_PARM_DESC(lb_pte_mark_file_anon_enable,
		 "Mark the collected file and anonymous pages.");

static unsigned long long lb_swapin_total_time_threshold = 30000;
module_param(lb_swapin_total_time_threshold, ullong, 0644);
MODULE_PARM_DESC(lb_swapin_total_time_threshold,
		 "Total time limit of one swap-in pass, in microseconds.");

static unsigned long long lb_rlock_acquire_threshold = 2000;
module_param(lb_rlock_acquire_threshold, ullong, 0644);
MODULE_PARM_DESC(lb_rlock_acquire_threshold,
		 "Time limit for acquiring the read lock, in microseconds.");

static bool lb_swapin_expire_interruput_enable = true;
module_param(lb_swapin_expire_interruput_enable, bool, 0644);
MODULE_PARM_DESC(lb_swapin_expire_interruput_enable,
		 "Stop a swap-in pass when its time limit expires.");

static bool lb_rlock_expire_interruput_enable = true;
module_param(lb_rlock_expire_interruput_enable, bool, 0644);
MODULE_PARM_DESC(
	lb_rlock_expire_interruput_enable,
	"Stop a pass when acquiring the read lock exceeds its time limit.");

static bool lb_debug_verbose;
module_param(lb_debug_verbose, bool, 0644);
MODULE_PARM_DESC(lb_debug_verbose, "Verbose debug logging.");

static bool lb_collect_pinfilee = true;
module_param(lb_collect_pinfilee, bool, 0644);
MODULE_PARM_DESC(lb_collect_pinfilee, "Collect pinned file pages.");

static bool lb_collect_specify_filetype;
module_param(lb_collect_specify_filetype, bool, 0644);
MODULE_PARM_DESC(lb_collect_specify_filetype,
		 "Collect only the specified file types.");

static bool lb_atrace_enable;
module_param(lb_atrace_enable, bool, 0644);
MODULE_PARM_DESC(lb_atrace_enable, "Emit atrace markers.");

static bool lb_only_collect;
module_param(lb_only_collect, bool, 0644);
MODULE_PARM_DESC(lb_only_collect,
		 "Only collect, without swapping in or advising.");

static int lb_debug = 3;
module_param(lb_debug, int, 0644);
MODULE_PARM_DESC(lb_debug, "Debug level.");

static struct proc_dir_entry *lb_proc;
static struct class *lb_class;
static int lb_major;

void lunar_lb_options(struct lb_options *options)
{
	*options = (struct lb_options){
		.swapin_us = READ_ONCE(lb_swapin_total_time_threshold),
		.lock_us = READ_ONCE(lb_rlock_acquire_threshold),
		.segments = READ_ONCE(lb_max_pte_segment_count),
		.apps = READ_ONCE(lb_pte_max_active_apps),
		.fadvise = READ_ONCE(lb_pte_fadvise_enable),
		.mark_anon = READ_ONCE(lb_pte_mark_file_anon_enable),
		.stop_swapin = READ_ONCE(lb_swapin_expire_interruput_enable),
		.stop_lock = READ_ONCE(lb_rlock_expire_interruput_enable),
		.only_collect = READ_ONCE(lb_only_collect),
		.pinfile = READ_ONCE(lb_collect_pinfilee),
		.filetype = READ_ONCE(lb_collect_specify_filetype),
	};
}

static void lb_file_range(struct file *file, pgoff_t first, pgoff_t end)
{
	struct lb_observation obs = {};
	struct timespec64 mtime;
	struct inode *inode;
	char buf[sizeof(obs.path)];
	char *path;
	u32 pid = task_tgid_nr(current);
	u32 uid = __kuid_val(current_uid());
	loff_t size;

	if (!file || first >= end || !lunar_lb_collecting(pid, uid))
		return;
	inode = file_inode(file);
	if (!S_ISREG(inode->i_mode))
		return;
	size = i_size_read(inode);
	if (size <= 0)
		return;
	path = file_path(file, buf, sizeof(buf));
	if (IS_ERR(path) || *path != '/')
		return;
	mtime = inode_get_mtime(inode);
	obs.ino = inode->i_ino;
	obs.dev = inode->i_sb->s_dev;
	obs.sec = mtime.tv_sec;
	obs.nsec = mtime.tv_nsec;
	obs.pages = DIV_ROUND_UP_ULL(min_t(u64, size, SZ_2G), PAGE_SIZE);
	obs.first = first;
	obs.end = min_t(u64, end, obs.pages);
	if (obs.first >= obs.end)
		return;
	strscpy(obs.path, path);
	lunar_lb_observe(pid, uid, &obs);
}

static void lb_on_read(void *unused, struct file *file, loff_t pos, size_t size)
{
	u64 limit;

	if (pos < 0 || !size || check_add_overflow((u64)pos, size - 1, &limit))
		return;
	lb_file_range(file, pos >> PAGE_SHIFT, (limit >> PAGE_SHIFT) + 1);
}

static void lb_on_map(void *unused, struct file *file, pgoff_t original,
		      pgoff_t first, pgoff_t last, vm_fault_t ret)
{
	if (last >= first && last != ULONG_MAX && !(ret & VM_FAULT_ERROR))
		lb_file_range(file, first, last + 1);
}

static void lb_on_mmput(void *unused, struct mm_struct *mm)
{
	lunar_lb_mm_dead(mm);
}

int lunar_lb_target_get(u32 pid, u32 uid, struct lb_target *target)
{
	struct task_struct *task;
	int ret = -ESRCH;

	if (!pid || pid > PID_MAX_LIMIT)
		return ret;
	rcu_read_lock();
	task = get_pid_task(find_vpid(pid), PIDTYPE_PID);
	rcu_read_unlock();
	if (!task)
		return ret;
	if (__kuid_val(task_uid(task)) != uid || !capable(CAP_SYS_PTRACE)) {
		ret = -EPERM;
		goto out;
	}
	target->start = task->start_boottime;
	target->exec = READ_ONCE(task->self_exec_id);
	target->mm = get_task_mm(task);
	if (target->mm)
		ret = 0;
out:
	put_task_struct(task);
	return ret;
}

void lunar_lb_target_put(struct mm_struct *mm)
{
	mmput(mm);
}

struct lb_walk {
	void *snapshot;
	bool mark_anon;
};

static int lb_pud(pud_t *entry, unsigned long addr, unsigned long next,
		  struct mm_walk *walk)
{
	if (pud_leaf(pudp_get(entry)))
		walk->action = ACTION_CONTINUE;
	return 0;
}

static int lb_pmd(pmd_t *entry, unsigned long addr, unsigned long next,
		  struct mm_walk *walk)
{
	if (pmd_leaf(pmdp_get_lockless(entry)))
		walk->action = ACTION_CONTINUE;
	return 0;
}

static int lb_pte(pte_t *entry, unsigned long addr, unsigned long next,
		  struct mm_walk *walk)
{
	struct lb_walk *scan = walk->private;
	struct file *file = walk->vma->vm_file;
	pte_t pte = ptep_get(entry);
	struct lb_mapping range = { .addr = addr, .end = next };
	struct page *page;
	bool anon;

	if (!pte_present(pte))
		return 0;
	page = vm_normal_page(walk->vma, addr, pte);
	if (!page)
		return 0;
	anon = !file || (scan->mark_anon && PageAnon(page));
	if (!anon) {
		range.ino = file_inode(file)->i_ino;
		range.dev = file_inode(file)->i_sb->s_dev;
		range.pgoff = walk->vma->vm_pgoff +
			      ((addr - walk->vma->vm_start) >> PAGE_SHIFT);
	}
	return lunar_lb_add_mapping(scan->snapshot, &range, anon);
}

static int lb_vma_filter(unsigned long addr, unsigned long next,
			 struct mm_walk *walk)
{
	return !!(walk->vma->vm_flags &
		  (VM_PFNMAP | VM_MIXEDMAP | VM_HUGETLB | VM_IO));
}

static const struct mm_walk_ops lb_walk_ops = {
	.pud_entry = lb_pud,
	.pmd_entry = lb_pmd,
	.pte_entry = lb_pte,
	.test_walk = lb_vma_filter,
	.walk_lock = PGWALK_RDLOCK,
};

int lunar_lb_walk(struct mm_struct *mm, void *snapshot, bool mark_anon)
{
	struct lb_walk scan = { .snapshot = snapshot, .mark_anon = mark_anon };
	int ret;

	ret = mmap_read_lock_killable(mm);
	if (ret)
		return ret;
	ret = walk_page_range(mm, 0, mm->task_size, &lb_walk_ops, &scan);
	mmap_read_unlock(mm);
	return ret;
}

int lunar_lb_advise(struct mm_struct *mm, const struct lb_mapping *range,
		    u64 lock_limit_us, u64 *lock_elapsed_ns)
{
	u64 start = ktime_get_ns();
	struct vm_area_struct *vma;
	struct file *file = NULL;
	struct inode *inode;
	int ret;

	ret = mmap_read_lock_killable(mm);
	*lock_elapsed_ns = ktime_get_ns() - start;
	if (ret)
		return ret;
	if (*lock_elapsed_ns / NSEC_PER_USEC > lock_limit_us) {
		ret = -ETIMEDOUT;
		goto unlock;
	}
	vma = find_vma(mm, range->addr);
	if (!vma || vma->vm_start > range->addr || range->end > vma->vm_end ||
	    !vma->vm_file ||
	    vma->vm_pgoff + ((range->addr - vma->vm_start) >> PAGE_SHIFT) !=
		    range->pgoff)
		goto unlock;
	inode = file_inode(vma->vm_file);
	if (inode->i_ino == range->ino && inode->i_sb->s_dev == range->dev)
		file = get_file(vma->vm_file);
unlock:
	mmap_read_unlock(mm);
	if (file) {
		ret = vfs_fadvise(file, (loff_t)range->pgoff << PAGE_SHIFT,
				  range->end - range->addr,
				  POSIX_FADV_WILLNEED);
		fput(file);
		return ret ?: 1;
	}
	return ret;
}

static long lb_ioctl(struct file *file, unsigned int cmd, unsigned long arg)
{
	return lunar_lb_ioctl(cmd, (void __user *)arg);
}

static const struct file_operations lb_fops = {
	.owner = THIS_MODULE,
	.unlocked_ioctl = lb_ioctl,
	.compat_ioctl = compat_ptr_ioctl,
};

static int lb_proc_show(struct seq_file *seq, void *unused)
{
	return lunar_lb_show(seq, !!seq->private);
}

int lunar_lb_start(void)
{
	struct device *dev;
	int ret;

	ret = register_trace_android_vh_filemap_read(lb_on_read, NULL);
	if (ret)
		return ret;
	ret = register_trace_android_vh_filemap_map_pages(lb_on_map, NULL);
	if (ret)
		goto unregister_read;
	ret = register_trace_android_vh_mmput(lb_on_mmput, NULL);
	if (ret)
		goto unregister_map;
	lb_proc = proc_mkdir("iorap_node", NULL);
	ret = -ENOMEM;
	if (!lb_proc ||
	    !proc_create_single("collect", 0444, lb_proc, lb_proc_show) ||
	    !proc_create_single_data("hot_collect", 0444, lb_proc, lb_proc_show,
				     (void *)1))
		goto remove_proc;
	ret = register_chrdev(0, "iorap_dev", &lb_fops);
	if (ret < 0)
		goto remove_proc;
	lb_major = ret;
	lb_class = class_create("iorap");
	if (IS_ERR(lb_class)) {
		ret = PTR_ERR(lb_class);
		goto unregister_device;
	}
	dev = device_create(lb_class, NULL, MKDEV(lb_major, 0), NULL,
			    "iorap_dev");
	if (IS_ERR(dev)) {
		ret = PTR_ERR(dev);
		goto destroy_class;
	}
	return 0;

destroy_class:
	class_destroy(lb_class);
unregister_device:
	unregister_chrdev(lb_major, "iorap_dev");
remove_proc:
	proc_remove(lb_proc);
	unregister_trace_android_vh_mmput(lb_on_mmput, NULL);
unregister_map:
	unregister_trace_android_vh_filemap_map_pages(lb_on_map, NULL);
unregister_read:
	unregister_trace_android_vh_filemap_read(lb_on_read, NULL);
	tracepoint_synchronize_unregister();
	return ret;
}

void lunar_lb_stop(void)
{
	device_destroy(lb_class, MKDEV(lb_major, 0));
	class_destroy(lb_class);
	unregister_chrdev(lb_major, "iorap_dev");
	proc_remove(lb_proc);
	unregister_trace_android_vh_mmput(lb_on_mmput, NULL);
	unregister_trace_android_vh_filemap_map_pages(lb_on_map, NULL);
	unregister_trace_android_vh_filemap_read(lb_on_read, NULL);
	tracepoint_synchronize_unregister();
}
