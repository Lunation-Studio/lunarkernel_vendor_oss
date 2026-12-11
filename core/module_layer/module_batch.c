// SPDX-License-Identifier: GPL-2.0
/*
 * LunarKernel module layer: in-kernel batch loader.
 *
 * A boot-only install carries its modules in the kernel's built-in initramfs (the module layer,
 * unpacked over the bootloader's ramdisks with LUNAR_CORE_MODULE_LAYER_INITRAMFS_LAST). Android's
 * first-stage init loads /lib/modules/modules.load and treats any failure as fatal on user builds,
 * so that list holds only modules that must load. The rest -- what the stock second stage would
 * load from vendor_dlkm, whose stock images cannot load on this kernel -- is listed in
 * /lib/modules/lunar_batch.load and loaded here, while the initramfs is still the root: the last
 * entry of modules.load is a small module whose init calls lunar_module_batch_run().
 *
 * Each module goes through the normal load path (lunar_module_load_file(): signature, vermagic,
 * modversions, LSM file hooks); only a failure is not fatal. The batch runs once per boot.
 *
 * List format: one module per line, "<name>.ko [parameters]"; blank lines and lines starting with
 * '#' are ignored. Names are file names in /lib/modules, no '/'.
 */
#define pr_fmt(fmt) "lunar_module_batch: " fmt

#include <linux/atomic.h>
#include <linux/audit.h>
#include <linux/err.h>
#include <linux/export.h>
#include <linux/fs.h>
#include <linux/init.h>
#include <linux/kernel_read_file.h>
#include <linux/bio.h>
#include <linux/ctype.h>
#include <linux/blkdev.h>
#include <linux/kdebug.h>
#include <linux/kmsg_dump.h>
#include <linux/highmem.h>
#include <linux/uaccess.h>
#include <linux/kthread.h>
#include <linux/mm.h>
#include <linux/notifier.h>
#include <linux/utsname.h>
#include <linux/panic.h>
#include <linux/ptrace.h>
#include <linux/ktime.h>
#include <lunar/module_batch.h>
#if IS_ENABLED(CONFIG_LUNAR_CORE_BLOCKLIST)
#include <lunar/module_blocklist.h>
#endif
#include <linux/moduleparam.h>
#include <linux/reboot.h>
#include <linux/pid_namespace.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/sched/debug.h>
#include <linux/sched/signal.h>
#include <linux/slab.h>
#include <linux/stacktrace.h>
#include <linux/string.h>
#include <linux/vmalloc.h>
#include <linux/delay.h>
#include <linux/timer.h>
#include <linux/kallsyms.h>
#include <linux/srcu.h>
#include <linux/workqueue.h>
#include <linux/nmi.h>

/* devices_kset and struct device_private, for the deferred-probe dump */
#include <../drivers/base/base.h>
#include <../kernel/workqueue_internal.h>

#define BATCH_DIR "/lib/modules/"
#define BATCH_LIST_MAX (256 * 1024)
#define BATCH_NAME_MAX 128

static atomic_t batch_ran = ATOMIC_INIT(0);

/*
 * Bring-up diagnostics, set only from the kernel command line (permission 0; off by default).
 * A device without a console or persistent RAM cannot report where module loading stops, so
 * these turn the position into the time until a reboot:
 *   lists=a.load,b.load  load these lists from /lib/modules in order (default lunar_batch.load)
 *   stop_after=N         after the N-th module (counted over all lists) wait stop_delay seconds,
 *                        then restart: reaching that point is a reboot about stop_delay late
 *   stall_secs=S         if one module load takes longer than S seconds, wait 60 + 4 * k more
 *                        seconds (k = its 1-based position) and restart
 *   probe_secs=T         T seconds after the batch returns (without blocking it), count the
 *                        processes named in probe_comms that exist (by comm or executable
 *                        file name), wait 20 * n seconds, restart:
 *                        how far user space got becomes the time until the reboot; when all of
 *                        them run, it only logs that and leaves the system up
 *   probe_stop=comm      poll every 10 ms from the end of the batch; the moment a process named
 *                        comm (by comm or executable file name) exists, SIGSTOP it, log and
 *                        panic (a guard that stops the boot before that process gets far).
 *                        Without it within probe_secs, probe as usual
 *   die_panic=1          on an oops, panic at once with a string that names the oops, the faulting
 *                        pc/lr (with their module), the task and the module being loaded, so the
 *                        bootloader crash screen shows them
 *   die_log=1            (default) with die_panic and log_part: an oops in task context with
 *                        interrupts on does not panic inside the die chain; the kernel
 *                        finishes the oops report
 *                        (registers, stack, code), a kthread writes the whole log to the oops
 *                        partition and then panics with the same string; a timer panics
 *                        anyway 15 s later if the write does not finish
 *   recovery_panic=1     when user space restarts into recovery, panic instead, with the last
 *                        kernel log lines that contain any of recovery_grep (comma-separated,
 *                        case-insensitive) at the end of the string, where the crash screen
 *                        shows it
 *   log_part=oops        on that restart (and before a probe panic or restart), write the kernel
 *                        log to the start of the partition labelled "oops" -- the log partition
 *                        the stock kernel rewrites on every reboot; no other label is accepted
 *   hold_compat=c        before the lists load, keep every platform device whose device tree node
 *                        is compatible with c from matching any driver (driver_override); a
 *                        kthread releases and probes them hold_secs (default 60) seconds after
 *                        the batch returns, when adb and logd are up, so a probe that crashes
 *                        the kernel can be watched live with logcat -b kernel. Modules are still
 *                        loaded by the batch (a late module load would be refused by SELinux)
 *   log_every_ms=M       with log_part: from the start of the batch until 30 s after it returns,
 *                        write the kernel log every M ms into two of those slots, alternating
 *                        between two pairs, so a crash that cannot write (an oops with locks
 *                        held, a watchdog reset) still leaves the log from at most M ms before
 *   shut_watch=1         with log_part: watch the kernel log for init's "Reboot start" line,
 *                        then write a snapshot every 2 s while user space shuts down; when the
 *                        kernel restart starts, write the whole log; if the restart has not
 *                        finished shut_secs (default 30) seconds later, dump the blocked tasks,
 *                        write the log again and panic naming the last device shutdown lines
 *                        (the kernel prints them with initcall_debug), so a hung reboot shows
 *                        where it hangs instead of ending in init's sysrq crash minutes later.
 *                        While init's sync() before umount runs it also logs the dirty and
 *                        writeback page counts every 2 s, and after 6 s the stacks of the f2fs
 *                        threads and of all running or blocked tasks; once the reboot is seen
 *                        the probe watchdog stands down. If the shutdown then stalls (a
 *                        workqueue lockup, 10 s after sync, 60 s and 180 s after the reboot;
 *                        at most 3 times) it prints init, the blocked tasks, the tasks in
 *                        fsnotify/fanotify/srcu code, the srcu_struct process_srcu is stuck
 *                        on with its reader counts, and the CPU backtraces
 *   probe_panic=1        at that point, first log the user processes and the kernel stacks of
 *                        blocked and recently started ones, then panic instead of restarting,
 *                        so a crash dump (minidump) can carry the log
 *
 * dup_first (default on; dup_first=0 turns it off): a load whose module name is already loaded
 * returns -EEXIST before the version checks, so the stock second stage's modprobe of the stock
 * image of a module this layer already loaded counts as loaded instead of failing with -ENOEXEC.
 */
static char *batch_lists = "lunar_batch.load";
module_param_named(lists, batch_lists, charp, 0);
MODULE_PARM_DESC(
	lists,
	"Comma-separated module list files under /lib/modules to load in order.");
static unsigned int batch_stop_after;
module_param_named(stop_after, batch_stop_after, uint, 0);
MODULE_PARM_DESC(
	stop_after,
	"Restart stop_delay seconds after the N-th module of all lists has loaded; 0 is off.");
static unsigned int batch_stop_delay = 30;
module_param_named(stop_delay, batch_stop_delay, uint, 0);
MODULE_PARM_DESC(stop_delay,
		 "Seconds to wait before the restart that stop_after asks for.");
static unsigned int batch_stall_secs;
module_param_named(stall_secs, batch_stall_secs, uint, 0);
MODULE_PARM_DESC(
	stall_secs,
	"Restart when one module load takes longer than this many seconds, after a wait that grows with its position; 0 is off.");

static unsigned int batch_probe_secs;
module_param_named(probe_secs, batch_probe_secs, uint, 0);
MODULE_PARM_DESC(
	probe_secs,
	"Seconds after the batch returns to count the probe_comms processes and restart after a wait that scales with how many exist; 0 is off.");
static char *batch_probe_comms =
	"ueventd,logd,servicemanager,vold,surfaceflinger,system_server,adbd";
module_param_named(probe_comms, batch_probe_comms, charp, 0);
MODULE_PARM_DESC(
	probe_comms,
	"Comma-separated process names that the user-space probe counts.");
static bool batch_probe_panic;
module_param_named(probe_panic, batch_probe_panic, bool, 0);
MODULE_PARM_DESC(
	probe_panic,
	"Log the user processes and kernel stacks, then panic instead of restarting when the probe fires.");
static char *batch_probe_stop;
module_param_named(probe_stop, batch_probe_stop, charp, 0);
MODULE_PARM_DESC(
	probe_stop,
	"Process name to stop with SIGSTOP and panic on the moment it appears after the batch.");
static bool batch_die_panic;
module_param_named(die_panic, batch_die_panic, bool, 0);
MODULE_PARM_DESC(
	die_panic,
	"Panic at once on an oops with a string that names the fault, so the bootloader crash screen shows it.");
static bool batch_die_log = true;
module_param_named(die_log, batch_die_log, bool, 0);
MODULE_PARM_DESC(
	die_log,
	"With die_panic and log_part, write the whole kernel log to the oops partition before panicking.");
static bool batch_recovery_panic;
module_param_named(recovery_panic, batch_recovery_panic, bool, 0);
MODULE_PARM_DESC(
	recovery_panic,
	"Panic with the last matching kernel log lines when user space restarts into recovery.");
static char *batch_recovery_grep =
	"fail,error,denied,invalid,crypt,qcom-ice,hwkm,keymint,wrapped";
module_param_named(recovery_grep, batch_recovery_grep, charp, 0);
MODULE_PARM_DESC(
	recovery_grep,
	"Comma-separated, case-insensitive strings that pick the kernel log lines recovery_panic shows.");
static char *batch_log_part;
module_param_named(log_part, batch_log_part, charp, 0);
MODULE_PARM_DESC(
	log_part,
	"Label of the partition that receives the kernel log on a restart or panic; only oops is accepted.");
static unsigned int batch_log_every_ms;
module_param_named(log_every_ms, batch_log_every_ms, uint, 0);
MODULE_PARM_DESC(
	log_every_ms,
	"With log_part, write the kernel log every this many milliseconds around the batch; 0 is off.");
static char *batch_hold_compat;
module_param_named(hold_compat, batch_hold_compat, charp, 0);
MODULE_PARM_DESC(
	hold_compat,
	"Compatible string of the platform devices to keep from matching any driver until hold_secs after the batch returns.");
static unsigned int batch_hold_secs = 60;
module_param_named(hold_secs, batch_hold_secs, uint, 0);
MODULE_PARM_DESC(
	hold_secs,
	"Seconds after the batch returns before the hold_compat devices are released and probed.");

static bool batch_shut_watch;
module_param_named(shut_watch, batch_shut_watch, bool, 0);
MODULE_PARM_DESC(
	shut_watch,
	"With log_part, watch the shutdown and dump the log and panic when it hangs.");
static unsigned int batch_shut_secs = 30;
module_param_named(shut_secs, batch_shut_secs, uint, 0);
MODULE_PARM_DESC(
	shut_secs,
	"Seconds after the kernel restart starts before a stalled shutdown is dumped and panics.");

static bool batch_dup_first = true;
module_param_named(dup_first, batch_dup_first, bool, 0);
MODULE_PARM_DESC(
	dup_first,
	"Return -EEXIST for a module that is already loaded before the version checks, so a repeated load counts as loaded.");

bool lunar_module_dup_first(void)
{
	return READ_ONCE(batch_dup_first);
}

/* position of the module being loaded */
static atomic_t batch_index = ATOMIC_INIT(0);
/* module being loaded, or last one */
static char batch_current[BATCH_NAME_MAX + 1];
/* jiffies when it started */
static unsigned long batch_since;

static int batch_stall_fn(void *unused)
{
	while (!kthread_should_stop()) {
		int k = atomic_read(&batch_index);

		if (k > 0 &&
		    time_after(jiffies, READ_ONCE(batch_since) +
						batch_stall_secs * HZ)) {
			int left = 60 + 4 * k;

			pr_emerg("stalled in module %d, restarting in %d s\n",
				 k, left);
			while (left-- > 0 && !kthread_should_stop() &&
			       atomic_read(&batch_index) == k)
				schedule_timeout_interruptible(HZ);
			if (left < 0)
				emergency_restart();
			pr_emerg(
				"module %d finished after the stall report, no restart\n",
				k);
			/* wait for the next module before checking again */
			while (!kthread_should_stop() &&
			       atomic_read(&batch_index) == k)
				schedule_timeout_interruptible(HZ);
			continue;
		}
		schedule_timeout_interruptible(HZ);
	}
	return 0;
}

/*
 * A process "is" name when its comm or the file name of its executable is name. The comm alone
 * is not enough: libbinder renames the thread that joins its pool (vold shows as binder:880_2).
 * Called under rcu_read_lock(); takes only spinlocks (task_lock, d_lock) and a file reference.
 */
static bool batch_task_named(struct task_struct *p, const char *name)
{
	struct name_snapshot snap;
	struct file *exe;
	bool match;

	if (!strncmp(p->comm, name, TASK_COMM_LEN - 1))
		return true;
	if (p->flags & PF_KTHREAD)
		return false;
	exe = get_task_exe_file(p);
	if (!exe)
		return false;
	/* a snapshot, so a concurrent rename cannot change the name under the compare */
	take_dentry_name_snapshot(&snap, exe->f_path.dentry);
	match = !strcmp(snap.name.name, name);
	release_dentry_name_snapshot(&snap);
	fput(exe);
	return match;
}

static bool batch_comm_exists(const char *comm)
{
	struct task_struct *p;
	bool found = false;

	rcu_read_lock();
	for_each_process(p) {
		if (batch_task_named(p, comm)) {
			found = true;
			break;
		}
	}
	rcu_read_unlock();
	return found;
}

#define BATCH_NEWEST 8

/* Log every user process, then the stacks of blocked ones and of the newest few. */
/*
 * Devices still waiting in deferred probe, with the reason (dev_err_probe() text or "wait for
 * supplier ..."), as debugfs devices_deferred shows them. Read without the deferred probe mutex
 * (static in dd.c): bring-up diagnostics, called late when probing has settled.
 */
static void batch_dump_deferred(void)
{
	struct kobject *k;
	char reason[160];
	int n = 0;

	spin_lock(&devices_kset->list_lock);
	list_for_each_entry(k, &devices_kset->list, entry) {
		struct device *dev = kobj_to_dev(k);
		const char *r;

		if (!dev->p || list_empty(&dev->p->deferred_probe))
			continue;
		r = READ_ONCE(dev->p->deferred_probe_reason);
		strscpy(reason, r ?: "-\n", sizeof(reason));
		pr_emerg("probe: deferred %s %s %s%s", dev_name(dev),
			 dev->bus ? dev->bus->name : "-", reason,
			 strchr(reason, '\n') ? "" : "\n");
		n++;
	}
	spin_unlock(&devices_kset->list_lock);
	pr_emerg("probe: %d devices in deferred probe\n", n);
}

static void batch_probe_dump(void)
{
	pid_t newest[BATCH_NEWEST] = { 0 };
	struct task_struct *p, *t;
	int i;

	rcu_read_lock();
	for_each_process(p) {
		if (p->flags & PF_KTHREAD)
			continue;
		pr_emerg("probe: ps %d %d %c %s\n", task_pid_nr(p),
			 task_ppid_nr(p), task_state_to_char(p), p->comm);
		/* keep the BATCH_NEWEST highest pids, smallest first */
		if (task_pid_nr(p) > newest[0]) {
			newest[0] = task_pid_nr(p);
			for (i = 1; i < BATCH_NEWEST; i++) {
				if (newest[i - 1] <= newest[i])
					break;
				swap(newest[i - 1], newest[i]);
			}
		}
	}
	for_each_process_thread(p, t) {
		bool show = READ_ONCE(t->__state) & TASK_UNINTERRUPTIBLE;

		if (p->flags & PF_KTHREAD)
			continue;
		for (i = 0; !show && i < BATCH_NEWEST; i++)
			show = newest[i] && task_pid_nr(p) == newest[i];
		if (show)
			sched_show_task(t);
	}
	rcu_read_unlock();
	/* blocked kernel threads too */
	show_state_filter(TASK_UNINTERRUPTIBLE);
	batch_dump_deferred();
}

/*
 * The crash screen of the bootloader prints the panic string, so put the gist in it: the blocked
 * (D) user threads with their top frames, the newest user processes as pid:comm/state (a
 * zombie adds its exit signal, e.g. /Z6 for SIGABRT), and where
 * pid 1 waits. Blocked threads first, as the screen may cut the end.
 */
static char batch_summary[640];

/* " pid:comm f1<f2<f3": the top frames outside the scheduler */
static size_t batch_frames(struct task_struct *t, char *buf, size_t len)
{
	unsigned long entries[16];
	unsigned int nr, i, shown = 0;
	size_t off;

	off = scnprintf(buf, len, " %d:%s", task_pid_nr(t), t->comm);
	nr = stack_trace_save_tsk(t, entries, ARRAY_SIZE(entries), 0);
	for (i = 0; i < nr && shown < 3; i++) {
		if (in_sched_functions(entries[i]))
			continue;
		off += scnprintf(buf + off, len - off, "%c%ps",
				 shown ? '<' : ' ', (void *)entries[i]);
		shown++;
	}
	return off;
}

static void batch_probe_summary(int n)
{
	pid_t newest[BATCH_NEWEST] = { 0 };
	struct task_struct *p, *t;
	size_t len = sizeof(batch_summary), off;
	char *buf = batch_summary;
	int i, d = 0;

	off = scnprintf(buf, len, "lunar probe n=%d D:", n);
	rcu_read_lock();
	for_each_process(p) {
		if (p->flags & PF_KTHREAD)
			continue;
		if (task_pid_nr(p) > newest[0]) {
			newest[0] = task_pid_nr(p);
			for (i = 1; i < BATCH_NEWEST; i++) {
				if (newest[i - 1] <= newest[i])
					break;
				swap(newest[i - 1], newest[i]);
			}
		}
	}
	for_each_process_thread(p, t) {
		if ((p->flags & PF_KTHREAD) ||
		    !(READ_ONCE(t->__state) & TASK_UNINTERRUPTIBLE))
			continue;
		if (d++ < 4)
			off += batch_frames(t, buf + off, len - off);
	}
	if (!d)
		off += scnprintf(buf + off, len - off, " none");
	off += scnprintf(buf + off, len - off, " NEW:");
	for (i = BATCH_NEWEST - 1; i >= 0; i--) {
		if (!newest[i])
			continue;
		p = find_task_by_pid_ns(newest[i], &init_pid_ns);
		if (p && p->exit_state)
			off += scnprintf(buf + off, len - off, " %d:%s/%c%d",
					 newest[i], p->comm,
					 task_state_to_char(p),
					 p->exit_code & 0x7f);
		else if (p)
			off += scnprintf(buf + off, len - off, " %d:%s/%c",
					 newest[i], p->comm,
					 task_state_to_char(p));
	}
	p = find_task_by_pid_ns(1, &init_pid_ns);
	if (p)
		scnprintf(buf + off, len - off, " INIT:%c:%ps",
			  task_state_to_char(p), (void *)get_wchan(p));
	rcu_read_unlock();
	pr_emerg("probe: summary: %s\n", buf);
}

/* SIGSTOP every process named comm; true when there was one */
static bool batch_comm_stop(const char *comm)
{
	struct task_struct *p;
	bool found = false;

	rcu_read_lock();
	for_each_process(p) {
		if (!(p->flags & PF_KTHREAD) && batch_task_named(p, comm)) {
			send_sig(SIGSTOP, p, 1);
			found = true;
		}
	}
	rcu_read_unlock();
	return found;
}

static void batch_log_to_part(const char *why);
static void batch_note_dev_tail(void);

/* shut_watch: 0 running, 1 user space reboot seen, 2 kernel restart started */
static atomic_t batch_shut_stage = ATOMIC_INIT(0);

/* a shutdown stops the services the probe looks for: that is not a hung boot */
static bool batch_probe_shutting_down(void)
{
	if (!atomic_read(&batch_shut_stage))
		return false;
	pr_emerg("probe: shutdown in progress, probe skipped\n");
	return true;
}

static int batch_probe_fn(void *unused)
{
	char *comms, *cur, *comm;
	int n = 0, total = 0;

	if (batch_probe_stop && *batch_probe_stop) {
		/*
		 * Stop as soon as the named process appears (polled every 10 ms), before it
		 * gets far: a bring-up guard, e.g. probe_stop=vold panics before vold can
		 * mount /data.
		 */
		unsigned long end = jiffies + batch_probe_secs * HZ;

		while (time_before(jiffies, end)) {
			if (batch_comm_stop(batch_probe_stop)) {
				/* stopped first, then the slower logging */
				pr_emerg("probe: %s appeared, stopped it\n",
					 batch_probe_stop);
				batch_probe_summary(-1);
				batch_probe_dump();
				batch_log_to_part("probe_stop");
				panic("STOP %s %s", batch_probe_stop,
				      batch_summary);
			}
			usleep_range(10000, 20000);
		}
		pr_emerg("probe: %s did not appear in %u s\n", batch_probe_stop,
			 batch_probe_secs);
	} else {
		ssleep(batch_probe_secs);
	}
	if (batch_probe_shutting_down())
		return 0;
	comms = kstrdup(batch_probe_comms, GFP_KERNEL);
	for (cur = comms; cur && (comm = strsep(&cur, ",")) != NULL;) {
		bool found = *comm && batch_comm_exists(comm);

		pr_emerg("probe: %s %s\n", comm, found ? "running" : "absent");
		n += found;
		total++;
	}
	kfree(comms);
	if (n && n == total) {
		pr_emerg("probe: all %d running, no restart\n", n);
		return 0;
	}
	if (batch_probe_panic)
		batch_probe_dump();
	pr_emerg("probe: %d running, %s in %d s\n", n,
		 batch_probe_panic ? "panic" : "restarting", 20 * n);
	ssleep(20 * n);
	if (batch_probe_shutting_down())
		return 0;
	batch_log_to_part("probe");
	if (batch_probe_shutting_down())
		return 0;
	if (batch_probe_panic) {
		batch_probe_summary(n);
		panic("%s", batch_summary);
	}
	emergency_restart();
	return 0;
}

static bool batch_list_name_ok(const char *name)
{
	size_t len = strlen(name);

	return len > 5 && len <= BATCH_NAME_MAX && !strchr(name, '/') &&
	       name[0] != '.' && !strcmp(name + len - 5, ".load");
}

static bool batch_name_ok(const char *name)
{
	size_t len = strlen(name);

	if (len < 4 || len > BATCH_NAME_MAX)
		return false;
	if (strchr(name, '/') || strcmp(name + len - 3, ".ko"))
		return false;
	return name[0] != '.';
}

/* module names compare with '-' and '_' as the same character, as modprobe does */
static bool batch_modname_eq(const char *a, size_t alen, const char *b,
			     size_t blen)
{
	size_t i;

	if (alen != blen)
		return false;
	for (i = 0; i < alen; i++) {
		char ca = a[i] == '-' ? '_' : a[i],
		     cb = b[i] == '-' ? '_' : b[i];

		if (ca != cb)
			return false;
	}
	return true;
}

static bool batch_has_space(const char *s)
{
	for (; *s; s++)
		if (isspace(*s))
			return true;
	return false;
}

/*
 * The parameters of module file @name: @args from the list line, then every <module>.<param>[=val]
 * of the kernel command line (bootconfig kernel.* keys included), which a built-in parameter
 * gets from the kernel but a loadable module only gets from user space: Android's libmodprobe
 * adds them (ParseKernelCmdlineOptions), and so must the batch. The bootloader passes
 * msm_drm.dsi_display0 (the panel) and other module options there. Returns a kmalloc'd
 * string, or NULL on allocation failure; only the parameter names are logged, since some values
 * identify the unit.
 */
static char *batch_module_args(const char *name, const char *args)
{
	size_t mlen = strlen(name) - 3, cap, n;
	char *cmd, *rest, *param, *val, *out;
	char names[128] = "";
	int count = 0;

	cmd = kstrdup(saved_command_line, GFP_KERNEL);
	cap = strlen(args ?: "") + strlen(saved_command_line) * 2 + 2;
	out = kmalloc(cap, GFP_KERNEL);
	if (!cmd || !out) {
		kfree(cmd);
		kfree(out);
		return NULL;
	}
	n = scnprintf(out, cap, "%s", args ?: "");

	rest = skip_spaces(cmd);
	while (*rest) {
		char *dot;

		rest = next_arg(rest, &param, &val);
		dot = strchr(param, '.');
		if (!dot || dot == param || !dot[1] ||
		    !batch_modname_eq(param, dot - param, name, mlen))
			continue;
		if (val && strchr(val, '"')) {
			/* next_arg() cannot read a quote inside a quoted value back */
			pr_warn("%s: %s has a quote in its value, not passed\n",
				name, dot + 1);
			continue;
		}
		if (!val)
			n += scnprintf(out + n, cap - n, "%s%s", n ? " " : "",
				       dot + 1);
		else if (batch_has_space(val))
			n += scnprintf(out + n, cap - n, "%s%s=\"%s\"",
				       n ? " " : "", dot + 1, val);
		else
			n += scnprintf(out + n, cap - n, "%s%s=%s",
				       n ? " " : "", dot + 1, val);
		strlcat(names, count++ ? "," : "", sizeof(names));
		strlcat(names, dot + 1, sizeof(names));
	}
	kfree(cmd);
	if (count)
		pr_info("%s: %d parameter(s) from the kernel command line: %s\n",
			name, count, names);
	return out;
}

#if IS_ENABLED(CONFIG_LUNAR_CORE_BLOCKLIST)
/*
 * A list entry whose module name is on the kernel blocklist starts the builtin replacement
 * registered for that name, in list order, as the stock module's load would have. The layer then
 * needs no placeholder file for a module that only exists as a builtin. The file is not opened:
 * the layer is unpacked over the bootloader's ramdisks, so a stock copy of the module can still be
 * in /lib/modules, and a stock build for another kernel fails the ELF checks (-ENOEXEC) before
 * load_module() reaches the blocklist.
 */
static bool batch_start_builtin(const char *name)
{
	char modname[BATCH_NAME_MAX + 1];
	size_t i, len = strlen(name) - 3;

	for (i = 0; i < len; i++)
		modname[i] = name[i] == '-' ? '_' : name[i];
	modname[len] = '\0';
	if (!lunar_module_blocked(modname))
		return false;
	pr_info("%s: blocked, starting the builtin replacement for %s\n", name,
		modname);
	lunar_module_blocklist_run_init(modname);
	return true;
}
#endif

static int batch_load_one(const char *name, const char *args)
{
	char path[sizeof(BATCH_DIR) + BATCH_NAME_MAX];
	struct file *f;
	char *margs;
	int ret;

#if IS_ENABLED(CONFIG_LUNAR_CORE_BLOCKLIST)
	if (batch_start_builtin(name))
		return 0;
#endif
	snprintf(path, sizeof(path), BATCH_DIR "%s", name);
	f = filp_open(path, O_RDONLY, 0);
	if (IS_ERR(f))
		return PTR_ERR(f);
	margs = batch_module_args(name, args);
	ret = margs ? lunar_module_load_file(f, margs) : -ENOMEM;
	kfree(margs);
	fput(f);
	return ret;
}

/*
 * load_module() only fills the KERN_MODULE record of the current syscall (the
 * finit_module() of the trigger module), which keeps one name; log each batch
 * module as a standalone record.
 */
static void batch_audit(const char *name, int ret)
{
	struct audit_buffer *ab;

	ab = audit_log_start(NULL, GFP_KERNEL, AUDIT_KERN_MODULE);
	if (!ab)
		return;
	audit_log_format(ab, "op=lunar_batch name=");
	audit_log_untrustedstring(ab, name);
	audit_log_format(ab, " res=%d", ret == 0);
	audit_log_end(ab);
}

static int batch_run_list(const char *file)
{
	char path[sizeof(BATCH_DIR) + BATCH_NAME_MAX];
	void *buf = NULL;
	char *list, *line, *next;
	unsigned int loaded = 0, present = 0, failed = 0;
	ktime_t start = ktime_get();
	ssize_t len;

	snprintf(path, sizeof(path), BATCH_DIR "%s", file);
	len = kernel_read_file_from_path(path, 0, &buf, BATCH_LIST_MAX, NULL,
					 READING_UNKNOWN);
	if (len < 0) {
		pr_info("no %s (%zd), nothing to load\n", path, len);
		return len;
	}

	list = kmemdup_nul(buf, len, GFP_KERNEL);
	vfree(buf);
	if (!list)
		return -ENOMEM;

	for (line = list; line; line = next) {
		char *name, *args;
		int ret, k;

		next = strchr(line, '\n');
		if (next)
			*next++ = '\0';
		line = strim(line);
		if (!*line || *line == '#')
			continue;

		name = line;
		args = strpbrk(line, " \t");
		if (args) {
			*args++ = '\0';
			args = skip_spaces(args);
		}

		if (!batch_name_ok(name)) {
			pr_err("%s: not a module file name, skipped\n", name);
			failed++;
			continue;
		}

		WRITE_ONCE(batch_since, jiffies);
		k = atomic_inc_return(&batch_index);
		strscpy(batch_current, name, sizeof(batch_current));
		ret = batch_load_one(name, args);
		batch_audit(name, ret);
		if (batch_log_every_ms)
			batch_note_dev_tail();
		if (batch_stop_after && k == batch_stop_after) {
			pr_emerg(
				"stop_after=%d reached at %s (%d), restarting in %u s\n",
				k, name, ret, batch_stop_delay);
			ssleep(batch_stop_delay);
			emergency_restart();
		}
		if (!ret) {
			loaded++;
		} else if (ret == -EEXIST) {
			present++;
		} else {
			pr_err("%s: load failed (%d)\n", name, ret);
			failed++;
		}
	}
	kfree(list);

	pr_info("%s: %u loaded, %u already loaded, %u failed in %lld ms\n",
		file, loaded, present, failed,
		ktime_ms_delta(ktime_get(), start));
	return failed;
}

/*
 * log_part: write the kernel log to the "oops" partition, which the stock kernel uses for its own
 * mtdoops last-kmsg records (2 MiB each), so stock can read it after the reboot. Bios go straight
 * to the partition while storage is still up (before device shutdown).
 */
#define BATCH_LOG_MAX (2 * 1024 * 1024)
#define BATCH_MTDOOPS_MAGIC1 0x5d005d00
#define BATCH_MTDOOPS_MAGIC2 0x5d005e00

struct batch_part_match {
	const char *label;
	dev_t devt;
	int n;
};

static int batch_part_match(struct device *dev, void *data)
{
	struct batch_part_match *m = data;
	struct block_device *bdev = dev_to_bdev(dev);

	if (bdev_is_partition(bdev) && bdev->bd_meta_info &&
	    !strcmp(bdev->bd_meta_info->volname, m->label)) {
		m->devt = dev->devt;
		m->n++;
	}
	return 0;
}

static int batch_page_io(struct block_device *bdev, struct page *page,
			 loff_t pos, blk_opf_t op)
{
	struct bio *bio = bio_alloc(bdev, 1, op, GFP_KERNEL);
	int err;

	bio->bi_iter.bi_sector = pos >> SECTOR_SHIFT;
	__bio_add_page(bio, page, PAGE_SIZE, 0);
	err = submit_bio_wait(bio);
	bio_put(bio);
	return err;
}

/* write len bytes (a multiple of PAGE_SIZE) of a vmalloc buffer, up to BIO_MAX_VECS pages a bio */
static int batch_buf_write(struct block_device *bdev, char *buf, loff_t pos,
			   size_t len)
{
	size_t off = 0;
	int err = 0;

	flush_kernel_vmap_range(buf, len);
	while (off < len && !err) {
		unsigned int i, nr = min_t(size_t, BIO_MAX_VECS,
					   (len - off) >> PAGE_SHIFT);
		struct bio *bio = bio_alloc(bdev, nr, REQ_OP_WRITE | REQ_SYNC,
					    GFP_KERNEL);

		bio->bi_iter.bi_sector = (pos + off) >> SECTOR_SHIFT;
		for (i = 0; i < nr; i++, off += PAGE_SIZE)
			__bio_add_page(bio, vmalloc_to_page(buf + off),
				       PAGE_SIZE, 0);
		err = submit_bio_wait(bio);
		bio_put(bio);
	}
	return err;
}

/*
 * Pick the first of BATCH_LOG_SLOTS 2 MiB slots that stock mtdoops will overwrite last:
 * the slots just before its newest record (stock writes after the newest, round robin). Slot 0
 * if no record is readable.
 */
#define BATCH_LOG_SLOTS 4

static int batch_oops_slot(struct block_device *bdev, struct page *page,
			   int slots, int n)
{
	int i, newest = -1;
	u32 best = 0;

	for (i = 0; i < slots; i++) {
		u32 *hdr = page_address(page);

		if (batch_page_io(bdev, page, (loff_t)i * BATCH_LOG_MAX,
				  REQ_OP_READ))
			return 0;
		if (hdr[0] == 0xffffffff || (hdr[1] != BATCH_MTDOOPS_MAGIC1 &&
					     hdr[1] != BATCH_MTDOOPS_MAGIC2))
			continue;
		if (newest < 0 || hdr[0] > best) {
			best = hdr[0];
			newest = i;
		}
	}
	if (newest < 0)
		return 0;
	return (newest + slots - n) % slots;
}

/*
 * The whole log, oldest first, up to BATCH_LOG_SLOTS slots: when it does not fit, the
 * oldest half and the newest half (bring-up needs the early boot as much as the end).
 */
static size_t batch_collect_kmsg(char *all, size_t cap, size_t keep)
{
	struct kmsg_dump_iter iter;
	size_t len = 0, l;

	kmsg_dump_rewind(&iter);
	while (len + 1024 <= cap &&
	       kmsg_dump_get_line(&iter, false, all + len, 1024, &l))
		len += l;
	if (len <= keep)
		return len;
	memmove(all + keep / 2, all + len - keep / 2, keep / 2);
	memcpy(all + keep / 2 - 32, "\n[... lunar: log cut here ...]\n", 31);
	return keep;
}

/* serialises the writers; after the final write (probe, restart) the snapshots stop */
static DEFINE_MUTEX(batch_log_lock);
static bool batch_log_final;
static char *batch_log_all; /* 32 MiB, kept once allocated: diagnostics only */
static char *batch_log_buf; /* one slot */

/*
 * snap < 0: the final log, up to BATCH_LOG_SLOTS slots before stock's newest record.
 * snap >= 0: a periodic snapshot into pair snap % 2 of those slots (up to 2 slots), so the
 * previous snapshot survives a crash in the middle of this one.
 */
static void batch_log_write(const char *why, int snap)
{
	struct batch_part_match m = { .label = "oops" };
	const size_t room = BATCH_LOG_MAX - PAGE_SIZE;
	struct block_device *bdev;
	size_t len, off, chunk;
	struct page *page = NULL;
	int slots, n, first, k, err = 0;
	struct file *f;
	char *all, *buf;

	if (!batch_log_part || strcmp(batch_log_part, "oops")) {
		if (batch_log_part)
			pr_emerg("log: only the oops partition is accepted\n");
		return;
	}
	mutex_lock(&batch_log_lock);
	if (batch_log_final && snap >= 0)
		goto unlock;
	class_for_each_device(&block_class, NULL, &m, batch_part_match);
	if (m.n != 1) {
		pr_emerg("log: %d partitions labelled oops, not writing\n",
			 m.n);
		goto unlock;
	}
	f = bdev_file_open_by_dev(m.devt, BLK_OPEN_WRITE, NULL, NULL);
	if (IS_ERR(f)) {
		pr_emerg("log: open: %ld\n", PTR_ERR(f));
		goto unlock;
	}
	bdev = file_bdev(f);
	if (bdev_nr_bytes(bdev) < BATCH_LOG_MAX ||
	    bdev_nr_bytes(bdev) > (64LL << 20)) {
		pr_emerg("log: oops partition is %lld bytes, not writing\n",
			 bdev_nr_bytes(bdev));
		goto out;
	}
	slots = bdev_nr_bytes(bdev) / BATCH_LOG_MAX;
	/* leave stock at least half of its slots */
	n = clamp(slots / 2, 1, BATCH_LOG_SLOTS);
	if (snap >= 0 && n < 4) {
		pr_emerg("log: %d slots, too few for snapshots\n", slots);
		batch_log_final = true;
		goto out;
	}
	if (!batch_log_all)
		batch_log_all = vzalloc(32 << 20);
	if (!batch_log_buf)
		batch_log_buf = vzalloc(BATCH_LOG_MAX);
	page = alloc_page(GFP_KERNEL);
	all = batch_log_all;
	buf = batch_log_buf;
	if (!all || !buf || !page)
		goto out_free;
	if (snap < 0) {
		len = batch_collect_kmsg(all, 32 << 20, n * room);
		n = max_t(int, 1, DIV_ROUND_UP(len, room));
		first = batch_oops_slot(bdev, page, slots, n);
		pr_emerg(
			"log: writing %zu bytes of kernel log to oops slots %d+%d (%s)\n",
			len, first, n, why);
	} else {
		len = batch_collect_kmsg(all, 32 << 20, 2 * room);
		first = (batch_oops_slot(bdev, page, slots, n) +
			 2 * (snap % 2)) %
			slots;
		n = max_t(int, 1, DIV_ROUND_UP(len, room));
	}
	for (k = 0; k < n && !err; k++) {
		loff_t base = (loff_t)((first + k) % slots) * BATCH_LOG_MAX;
		size_t hdr;

		hdr = scnprintf(buf, 256, "LUNAR618-KMSG v1 %s %s part %d/%d\n",
				init_utsname()->release, why, k + 1, n);
		chunk = min(room, len - min(len, k * room));
		memcpy(buf + hdr, all + k * room, chunk);
		off = round_up(hdr + chunk, PAGE_SIZE);
		memset(buf + hdr + chunk, 0, off - hdr - chunk);
		err = batch_buf_write(bdev, buf, base, off);
	}
	if (!err)
		err = blkdev_issue_flush(bdev);
	if (snap < 0) {
		batch_log_final = true;
		pr_emerg("log: wrote %d slots to oops: %d\n", n, err);
	} else if (err || !snap) {
		pr_emerg("log: snapshot %d to oops slots %d+%d: %d\n", snap,
			 first, n, err);
	}
out_free:
	if (page)
		__free_page(page);
out:
	bdev_fput(f);
unlock:
	mutex_unlock(&batch_log_lock);
}

static void batch_log_to_part(const char *why)
{
	batch_log_write(why, -1);
}

static unsigned long batch_log_until; /* jiffies; 0 while the batch runs */

/*
 * Log the newest entry of devices_kset (the device added last) when it changes, read with
 * nofault accessors: if a driver frees a device it never deleted, the next device_add trips
 * over that entry, and its name in the snapshots tells who it was.
 */
static void batch_note_dev_tail(void)
{
	static struct list_head *last;
	struct list_head *t, *tnext = NULL;
	const char *namep = NULL;
	char name[64] = "?";

	spin_lock(&devices_kset->list_lock);
	t = devices_kset->list.prev;
	if (t != last && t != &devices_kset->list) {
		struct kobject *kobj = container_of(t, struct kobject, entry);

		if (get_kernel_nofault(tnext, &t->next) ||
		    get_kernel_nofault(namep, &kobj->name) || !namep ||
		    strncpy_from_kernel_nofault(name, namep, sizeof(name)) < 0)
			strscpy(name, "?");
	}
	spin_unlock(&devices_kset->list_lock);
	if (t == last || t == &devices_kset->list)
		return;
	last = t;
	pr_info("log: newest device %s (%p, next %s)\n", name, t,
		tnext == &devices_kset->list ? "ok" : "BAD");
}

static int batch_logw_fn(void *unused)
{
	char why[48];
	int seq = 0;

	pr_info("log: snapshot writer started, every %u ms\n",
		batch_log_every_ms);
	for (;;) {
		unsigned long until = READ_ONCE(batch_log_until);

		if ((until && time_after(jiffies, until)) ||
		    READ_ONCE(batch_log_final))
			break;
		msleep(batch_log_every_ms);
		batch_note_dev_tail();
		scnprintf(why, sizeof(why), "snapshot#%d t=%llums", seq,
			  ktime_to_ms(ktime_get_boottime()));
		batch_log_write(why, seq++);
	}
	pr_info("log: writer stopped after %d snapshots\n", seq);
	return 0;
}

/*
 * recovery_panic: user space restarting into recovery means a fatal boot error (e.g. file
 * encryption). Put the last matching log lines into the panic string, kernel lines last
 * because the crash screen shows only the tail of the panic string.
 */
#define BATCH_GREP_KERN 2

static bool batch_line_matches(const char *line)
{
	char low[256], word[32];
	const char *p = batch_recovery_grep;
	size_t i;

	/* skip our own lines and init-time noise such as "Key type fscrypt registered" */
	if (strstr(line, "lunar_module_batch") || strstr(line, " registered"))
		return false;
	for (i = 0; line[i] && i < sizeof(low) - 1; i++)
		low[i] = tolower(line[i]);
	low[i] = 0;
	while (p && *p) {
		const char *e = strchrnul(p, ',');
		size_t n = min_t(size_t, e - p, sizeof(word) - 1);

		memcpy(word, p, n);
		word[n] = 0;
		for (i = 0; i < n; i++)
			word[i] = tolower(word[i]);
		if (n && strstr(low, word))
			return true;
		p = *e ? e + 1 : NULL;
	}
	return false;
}

static char batch_rb_msg[640];

/*
 * Quote the last matching user-space line (init, written through /dev/kmsg with a non-zero
 * syslog facility) and then the last BATCH_GREP_KERN matching kernel lines.
 */
static void batch_grep_kmsg(char *out, size_t outlen)
{
	static char kern[BATCH_GREP_KERN][200], user[200];
	struct kmsg_dump_iter iter;
	char line[256], *s;
	size_t l, off = 0;
	int nk = 0, i;
	unsigned int pri;

	user[0] = 0;
	kmsg_dump_rewind(&iter);
	while (kmsg_dump_get_line(&iter, true, line, sizeof(line) - 1, &l)) {
		line[l] = 0;
		if (l && line[l - 1] == '\n')
			line[l - 1] = 0;
		pri = 0;
		s = line;
		if (*s == '<') {
			for (s++; isdigit(*s); s++)
				pri = pri * 10 + (*s - '0');
			if (*s == '>')
				s++;
		}
		/* drop the "[time][Tpid] " prefixes */
		while (*s == '[') {
			char *e = strchr(s, ']');

			if (!e)
				break;
			s = skip_spaces(e + 1);
		}
		if (!batch_line_matches(s))
			continue;
		if (pri >> 3)
			strscpy(user, s, sizeof(user));
		else
			strscpy(kern[nk++ % BATCH_GREP_KERN], s,
				sizeof(kern[0]));
	}
	if (user[0])
		off += scnprintf(out + off, outlen - off, " | U: %s", user);
	for (i = max(0, nk - BATCH_GREP_KERN); i < nk; i++)
		off += scnprintf(out + off, outlen - off, " | %s",
				 kern[i % BATCH_GREP_KERN]);
	if (!off)
		scnprintf(out, outlen, " | no match");
}

/*
 * init's sync() before umount: log the dirty and writeback page counts on every tick, and
 * once it has run for 6 s, the stacks of the f2fs threads and of every running or blocked
 * task, so a slow sync shows whether writeback moves and who it waits for.
 */
static void batch_sync_note(unsigned long since, bool *dumped)
{
	struct task_struct *g, *t;

	pr_emerg("shut: sync %u ms, dirty %lu kB, writeback %lu kB\n",
		 jiffies_to_msecs(jiffies - since),
		 global_node_page_state(NR_FILE_DIRTY) << (PAGE_SHIFT - 10),
		 global_node_page_state(NR_WRITEBACK) << (PAGE_SHIFT - 10));
	if (*dumped || time_before(jiffies, since + 6 * HZ))
		return;
	*dumped = true;
	pr_emerg("shut: sync slow, f2fs and running/blocked tasks:\n");
	rcu_read_lock();
	for_each_process_thread(g, t) {
		unsigned int st = READ_ONCE(t->__state);

		if (t == current)
			continue;
		if (!strncmp(t->comm, "f2fs", 4) || st == TASK_RUNNING ||
		    ((st & TASK_UNINTERRUPTIBLE) && !(st & TASK_NOLOAD)))
			sched_show_task(t);
	}
	rcu_read_unlock();
	/* a task running on another CPU has no saved stack: ask the CPUs themselves */
	pr_emerg("shut: sync slow, CPU backtraces:\n");
	trigger_all_cpu_backtrace();
}

/* true when one of the task's saved stack frames is in fsnotify, fanotify or srcu code */
static bool batch_stack_has(struct task_struct *t)
{
	unsigned long entries[32];
	char sym[KSYM_SYMBOL_LEN];
	unsigned int n, i;

	n = stack_trace_save_tsk(t, entries, ARRAY_SIZE(entries), 0);
	for (i = 0; i < n; i++) {
		sprint_symbol_no_offset(sym, entries[i]);
		if (strstr(sym, "fsnotify") || strstr(sym, "fanotify") ||
		    strstr(sym, "srcu"))
			return true;
	}
	return false;
}

/*
 * Name the srcu_struct a running process_srcu works on and print its reader counts: a
 * non-zero locks - unlocks on the index the grace period waits for is a reader that never
 * left, and the CPU it entered on.
 */
static void batch_srcu_note(struct task_struct *t)
{
	struct worker *worker;
	struct work_struct *work;
	struct srcu_usage *sup;
	struct srcu_struct *ssp;
	struct srcu_data __percpu *sda;
	struct srcu_ctr __percpu *ctrp;
	work_func_t fn, fn2;
	char sym[KSYM_SYMBOL_LEN];
	unsigned long gp_seq;
	long d[2] = { 0, 0 };
	int cpu, idx;

	if (!(t->flags & PF_WQ_WORKER))
		return;
	worker = kthread_probe_data(t);
	/*
	 * The worker can move on or the srcu_struct be cleaned up while we look: sample
	 * current_func around current_work, and read everything else with nofault accessors.
	 * Diagnostics only; in the stall this is for, process_srcu does not finish.
	 */
	if (!worker || get_kernel_nofault(fn, &worker->current_func))
		return;
	sprint_symbol_no_offset(sym, (unsigned long)fn);
	if (strcmp(sym, "process_srcu"))
		return;
	if (get_kernel_nofault(work, &worker->current_work) || !work ||
	    get_kernel_nofault(fn2, &worker->current_func) || fn2 != fn)
		return;
	sup = container_of(to_delayed_work(work), struct srcu_usage, work);
	if (get_kernel_nofault(ssp, &sup->srcu_ssp) || !ssp ||
	    get_kernel_nofault(gp_seq, &sup->srcu_gp_seq) ||
	    get_kernel_nofault(sda, &ssp->sda) || !sda ||
	    get_kernel_nofault(ctrp, &ssp->srcu_ctrp))
		return;
	/* the grace period waits for the index readers no longer take */
	idx = !((unsigned long)ctrp - (unsigned long)&sda->srcu_ctrs[0]) ? 1 :
									   0;
	pr_emerg(
		"hang: %s/%d runs process_srcu on %ps (%p), gp_seq %lu, waits on idx %d\n",
		t->comm, task_pid_nr(t), ssp, ssp, gp_seq, idx);
	for_each_possible_cpu(cpu) {
		struct srcu_data *sdp = per_cpu_ptr(sda, cpu);
		long c[2];
		s64 v[2];
		int i;

		for (i = 0; i < 2; i++) {
			if (get_kernel_nofault(
				    v[0],
				    &sdp->srcu_ctrs[i].srcu_locks.counter) ||
			    get_kernel_nofault(
				    v[1],
				    &sdp->srcu_ctrs[i].srcu_unlocks.counter))
				return;
			c[i] = v[0] - v[1];
			d[i] += c[i];
		}
		if (c[0] || c[1])
			pr_emerg(
				"hang:   cpu%d locks-unlocks idx0 %ld idx1 %ld\n",
				cpu, c[0], c[1]);
	}
	pr_emerg(
		"hang:   total idx0 %ld idx1 %ld; a non-zero total on idx %d is a reader that never left\n",
		d[0], d[1], idx);
	mem_dump_obj(ssp);
}

/*
 * A shutdown that stops after sync (seen with a stuck SRCU grace period, init silent after
 * swapoff): print init, the blocked tasks, every task whose stack is in fsnotify, fanotify
 * or srcu code, the srcu_struct process_srcu is stuck on, and the CPU backtraces.
 */
static void batch_hang_dump(const char *why)
{
	struct task_struct *g, *t;

	pr_emerg("hang: dump (%s)\n", why);
	rcu_read_lock();
	for_each_process_thread(g, t) {
		unsigned int st = READ_ONCE(t->__state);

		if (t == current)
			continue;
		batch_srcu_note(t);
		if (task_pid_nr(t) == 1 ||
		    ((st & TASK_UNINTERRUPTIBLE) && !(st & TASK_NOLOAD)) ||
		    batch_stack_has(t))
			sched_show_task(t);
	}
	rcu_read_unlock();
	pr_emerg("hang: CPU backtraces:\n");
	trigger_all_cpu_backtrace();
	pr_emerg("hang: dump end\n");
}

static int batch_syncw_fn(void *unused)
{
	struct kmsg_dump_iter iter;
	char line[256];
	unsigned long since = 0, start = jiffies, synced = 0, last = 0;
	bool dumped = false, lockup = false, at60 = false, at180 = false;
	int dumps = 0;
	u64 seq = 0;
	size_t l;
	int ticks;

	for (ticks = 0; ticks < 150 && atomic_read(&batch_shut_stage) < 2;
	     ticks++) {
		kmsg_dump_rewind(&iter);
		if (seq > iter.cur_seq)
			iter.cur_seq = seq;
		while (kmsg_dump_get_line(&iter, false, line, sizeof(line) - 1,
					  &l)) {
			line[l] = 0;
			if (strstr(line, "init: sync() before umount took")) {
				if (since)
					pr_emerg("shut: sync done\n");
				since = 0;
				synced = jiffies;
			} else if (strstr(line,
					  "init: sync() before umount...")) {
				since = jiffies;
			} else if (strstr(line, "BUG: workqueue lockup")) {
				lockup = true;
			}
		}
		seq = iter.cur_seq;
		if (since)
			batch_sync_note(since, &dumped);
		/*
		 * at most 3 dumps, 20 s apart: the first lockup, 10 s after sync,
		 * 60 s and 180 s in
		 */
		if (dumps < 3 &&
		    (!last || time_after(jiffies, last + 20 * HZ))) {
			const char *why = NULL;

			if (lockup)
				why = "workqueue lockup";
			else if (synced &&
				 time_after(jiffies, synced + 10 * HZ))
				why = "10 s after sync";
			else if (!at180 &&
				 time_after(jiffies, start + 180 * HZ))
				why = "180 s after reboot", at180 = at60 = true;
			else if (!at60 && time_after(jiffies, start + 60 * HZ))
				why = "60 s after reboot", at60 = true;
			if (why) {
				batch_hang_dump(why);
				last = jiffies;
				dumps++;
				lockup = false;
				synced = 0;
			}
		}
		msleep(2000);
	}
	return 0;
}

static int batch_shutw_fn(void *unused)
{
	struct kmsg_dump_iter iter;
	char line[256];
	u64 seq = 0;
	size_t l;
	int snap = 0;

	for (;;) {
		msleep(2000);
		if (atomic_read(&batch_shut_stage) >= 2)
			break;
		if (!atomic_read(&batch_shut_stage)) {
			kmsg_dump_rewind(&iter);
			if (seq > iter.cur_seq)
				iter.cur_seq = seq;
			while (kmsg_dump_get_line(&iter, false, line,
						  sizeof(line) - 1, &l)) {
				line[l] = 0;
				if (strstr(line, "init: Reboot start") ||
				    strstr(line, "init: Got shutdown_command"))
					atomic_cmpxchg(&batch_shut_stage, 0, 1);
			}
			seq = iter.cur_seq;
			if (!atomic_read(&batch_shut_stage))
				continue;
			pr_emerg(
				"shut: user space reboot seen, snapshots every 2 s\n");
			/* its own thread: the snapshots below can stall on the same storage */
			kthread_run(batch_syncw_fn, NULL, "lunar_batch_sync");
		}
		if (snap >=
		    150) { /* 5 min: init's own reboot timeout has fired by then */
			pr_emerg("shut: %d snapshots, stopping\n", snap);
			break;
		}
		mutex_lock(&batch_log_lock);
		batch_log_final = false;
		mutex_unlock(&batch_log_lock);
		scnprintf(line, sizeof(line), "shutdown#%d t=%llums", snap,
			  ktime_to_ms(ktime_get_boottime()));
		batch_log_write(line, snap++);
	}
	return 0;
}

/* the last few kernel log lines that name a device shutdown step */
#define BATCH_SHUT_LINES 3
static void batch_grep_shutdown(char *out, size_t outlen)
{
	static char last[BATCH_SHUT_LINES][160];
	struct kmsg_dump_iter iter;
	char line[256], *s;
	size_t l, off = 0;
	int n = 0, i;

	kmsg_dump_rewind(&iter);
	while (kmsg_dump_get_line(&iter, false, line, sizeof(line) - 1, &l)) {
		line[l] = 0;
		if (l && line[l - 1] == '\n')
			line[l - 1] = 0;
		s = line;
		while (*s == '[') {
			char *e = strchr(s, ']');

			if (!e)
				break;
			s = skip_spaces(e + 1);
		}
		if (strstr(s, "lunar_module_batch") ||
		    (!strstr(s, ": shutdown") && !strstr(s, "reboot: ")))
			continue;
		strscpy(last[n++ % BATCH_SHUT_LINES], s, sizeof(last[0]));
	}
	for (i = max(0, n - BATCH_SHUT_LINES); i < n; i++)
		off += scnprintf(out + off, outlen - off, " | %s",
				 last[i % BATCH_SHUT_LINES]);
	if (!n)
		scnprintf(out, outlen, " | no device shutdown line yet");
}

static int batch_shutlog_fn(void *unused)
{
	batch_log_to_part("restart stalled");
	return 0;
}

static int batch_shutp_fn(void *unused)
{
	size_t off;

	ssleep(batch_shut_secs);
	pr_emerg("shut: restart not done after %u s, blocked tasks:\n",
		 batch_shut_secs);
	show_state_filter(TASK_UNINTERRUPTIBLE);
	/* storage may already be shut down: write from another thread, panic regardless */
	kthread_run(batch_shutlog_fn, NULL, "lunar_batch_shutl");
	ssleep(10);
	off = scnprintf(batch_rb_msg, sizeof(batch_rb_msg), "SHUT %us",
			batch_shut_secs);
	batch_grep_shutdown(batch_rb_msg + off, sizeof(batch_rb_msg) - off);
	panic("%s", batch_rb_msg);
	return 0;
}

static int batch_reboot_notify(struct notifier_block *nb, unsigned long action,
			       void *data)
{
	const char *cmd = data;
	size_t off;

	if (batch_shut_watch && batch_log_part &&
	    atomic_xchg(&batch_shut_stage, 2) < 2 &&
	    !(action == SYS_RESTART && cmd && strstr(cmd, "recovery"))) {
		pr_emerg("shut: kernel %s (%s), writing the log\n",
			 action == SYS_RESTART ? "restart" : "halt/power off",
			 cmd ? cmd : "-");
		batch_log_to_part("restart");
		kthread_run(batch_shutp_fn, NULL, "lunar_batch_shutp");
		return NOTIFY_DONE;
	}
	if (action != SYS_RESTART || !cmd || !strstr(cmd, "recovery"))
		return NOTIFY_DONE;
	if (batch_log_part)
		batch_dump_deferred();
	batch_log_to_part("restart to recovery");
	if (!batch_recovery_panic)
		return NOTIFY_DONE;
	off = scnprintf(batch_rb_msg, sizeof(batch_rb_msg), "RB %s", cmd);
	batch_grep_kmsg(batch_rb_msg + off, sizeof(batch_rb_msg) - off);
	panic("%s", batch_rb_msg);
	return NOTIFY_DONE;
}

static struct notifier_block batch_reboot_nb = {
	.notifier_call = batch_reboot_notify,
	.priority = INT_MAX,
};

/*
 * die_panic: the generic "Fatal exception" panic after an oops tells the crash screen nothing.
 * Panic from the die chain instead, with what the screen needs to name the culprit.
 */
static char batch_die_msg[320];

/*
 * die_log: the die chain runs with die_lock held and interrupts off, where the log cannot be
 * written. Take no lock there: set a flag that a polling kthread picks up, arm a fallback
 * timer, and clear panic_on_oops so that die() returns and finishes the report.
 */
static atomic_t batch_die_pending = ATOMIC_INIT(0);
static struct task_struct *batch_diel_task;
static struct timer_list batch_die_timer;

static void batch_die_timer_fn(struct timer_list *t)
{
	panic("%s", batch_die_msg);
}

static int batch_diel_fn(void *unused)
{
	while (!atomic_read(&batch_die_pending))
		msleep_interruptible(200);
	batch_log_to_part("die");
	panic("%s", batch_die_msg);
	return 0;
}

static int batch_die_notify(struct notifier_block *nb, unsigned long val,
			    void *data)
{
	struct die_args *args = data;
	struct pt_regs *regs = args->regs;

	if (val != DIE_OOPS)
		return NOTIFY_DONE;
	snprintf(batch_die_msg, sizeof(batch_die_msg),
		 "DIE %s pc=%pS lr=%pS comm=%s pid=%d load=%d:%s",
		 args->str ? args->str : "?",
		 regs ? (void *)instruction_pointer(regs) : NULL,
		 regs ? (void *)regs->regs[30] : NULL, current->comm,
		 task_pid_nr(current), atomic_read(&batch_index),
		 batch_current);
	/*
	 * Only defer when the faulting code ran with interrupts on: code holding an irqsave
	 * spinlock (a timer base, a runqueue) would deadlock mod_timer() or the log writer.
	 */
	if (batch_diel_task && !in_interrupt() && regs &&
	    interrupts_enabled(regs) && !atomic_xchg(&batch_die_pending, 1)) {
		pr_emerg("die: %s\n", batch_die_msg);
		pr_emerg("die: writing the log to oops, then panic\n");
		mod_timer(&batch_die_timer, jiffies + 15 * HZ);
		panic_on_oops = 0;
		return NOTIFY_DONE;
	}
	panic("%s", batch_die_msg);
	return NOTIFY_DONE;
}

static struct notifier_block batch_die_nb = {
	.notifier_call = batch_die_notify,
	.priority = INT_MAX,
};

static int batch_run_lists(char *lists)
{
	char *cur, *file;
	int ret, failed = 0;

	for (cur = lists; (file = strsep(&cur, ",")) != NULL;) {
		if (!batch_list_name_ok(file)) {
			pr_err("%s: not a list file name, skipped\n", file);
			failed++;
			continue;
		}
		ret = batch_run_list(file);
		failed += ret > 0 ? ret : 0;
	}
	return failed;
}

#define BATCH_HOLD_MAX 8
#define BATCH_HOLD_NAME "lunar_hold"
static struct device *batch_held[BATCH_HOLD_MAX];
static int batch_nheld;

static int batch_hold_one(struct device *dev, void *data)
{
	int ret;

	if (!dev->of_node ||
	    !of_device_is_compatible(dev->of_node, batch_hold_compat))
		return 0;
	if (batch_nheld == BATCH_HOLD_MAX) {
		pr_emerg("hold: %s over the limit of %d, not held\n",
			 dev_name(dev), BATCH_HOLD_MAX);
		return 0;
	}
	/* under the device lock, so no probe can run between the check and the override */
	device_lock(dev);
	ret = dev->driver ? -EBUSY :
			    device_set_driver_override(dev, BATCH_HOLD_NAME);
	device_unlock(dev);
	if (ret) {
		pr_emerg("hold: %s not held (%s)\n", dev_name(dev),
			 ret == -EBUSY ? "already bound" : "override failed");
		return 0;
	}
	batch_held[batch_nheld++] = get_device(dev);
	pr_emerg("hold: %s held for %u s after the batch\n", dev_name(dev),
		 batch_hold_secs);
	return 0;
}

static int batch_release_fn(void *unused)
{
	int i;

	ssleep(batch_hold_secs);
	for (i = 0; i < batch_nheld; i++) {
		struct device *dev = batch_held[i];
		char drv[32] = "none";
		int ret;

		device_set_driver_override(dev, "");
		batch_note_dev_tail();
		pr_emerg("hold: releasing %s, probing\n", dev_name(dev));
		ret = device_attach(dev);
		batch_note_dev_tail();
		device_lock(dev);
		if (dev->driver)
			strscpy(drv, dev->driver->name);
		device_unlock(dev);
		pr_emerg("hold: %s: device_attach %d, driver %s\n",
			 dev_name(dev), ret, drv);
		put_device(dev);
	}
	WRITE_ONCE(batch_log_until, (jiffies + 30 * HZ) | 1);
	return 0;
}

int lunar_module_batch_run(void)
{
	struct task_struct *stall = NULL;
	char *lists;
	int failed;

	if (atomic_xchg(&batch_ran, 1)) {
		pr_warn("already ran this boot\n");
		return -EALREADY;
	}

	lists = kstrdup(batch_lists, GFP_KERNEL);
	if (!lists)
		return -ENOMEM;
	if (batch_die_panic && batch_die_log && batch_log_part) {
		struct task_struct *t;

		timer_setup(&batch_die_timer, batch_die_timer_fn, 0);
		t = kthread_run(batch_diel_fn, NULL, "lunar_batch_diel");
		batch_diel_task = IS_ERR(t) ? NULL : t;
	}
	if (batch_die_panic)
		register_die_notifier(&batch_die_nb);
	if (batch_recovery_panic || batch_log_part)
		register_reboot_notifier(&batch_reboot_nb);
	if (batch_log_part && batch_log_every_ms) {
		batch_log_every_ms = max(batch_log_every_ms, 100U);
		kthread_run(batch_logw_fn, NULL, "lunar_batch_logw");
	}
	if (batch_shut_watch && batch_log_part)
		kthread_run(batch_shutw_fn, NULL, "lunar_batch_shutw");
	if (batch_stall_secs) {
		stall = kthread_run(batch_stall_fn, NULL, "lunar_batch_stall");
		if (IS_ERR(stall))
			stall = NULL;
	}

	if (batch_hold_compat && *batch_hold_compat)
		bus_for_each_dev(&platform_bus_type, NULL, NULL,
				 batch_hold_one);
	failed = batch_run_lists(lists);
	atomic_set(&batch_index, 0);
	if (batch_nheld &&
	    IS_ERR(kthread_run(batch_release_fn, NULL, "lunar_batch_hold"))) {
		pr_emerg("hold: no release thread, releasing now\n");
		batch_hold_secs = 0;
		batch_release_fn(NULL);
	} else if (!batch_nheld) {
		WRITE_ONCE(batch_log_until, (jiffies + 30 * HZ) | 1);
	}
	if (stall)
		kthread_stop(stall);
	if (batch_probe_secs)
		kthread_run(batch_probe_fn, NULL, "lunar_batch_probe");
	kfree(lists);
	return failed;
}
EXPORT_SYMBOL_GPL(lunar_module_batch_run);
