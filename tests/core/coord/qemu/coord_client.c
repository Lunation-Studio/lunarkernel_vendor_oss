// SPDX-License-Identifier: GPL-2.0
/*
 * QEMU client for the read-only layer of the lunar core (core/stats,
 * core/state, core/ctx, core/boost) and its fixtures tests/core/coord and
 * tests/core/coord_mod. Static, no libc: build it with
 * tests/compare/lib/build-nolibc.sh and run it as root in the guest.
 *
 *   coord_client [SECTION...] [module=PATH] [stress=N]
 *
 * Sections: nodes overhead display charging groups newtask top_app visible
 * asleep freeze trace mask hints boost module; none means all of them in
 * this order, module only with module=PATH (the lunar_coord_mod.ko to
 * load). stress=N sets the number of migrations of the newtask stress run
 * (default 10000). The nodes, hints
 * and module sections unload lunar_coord_mod first if it is loaded (two
 * extra checks). ../run.sh runs the client in QEMU; see ../README.md.
 *
 * Output: one "COORD test <label> PASS|FAIL [detail]" line per check and a
 * last line "COORD done checks=<n> failures=<n>". Nodes that change are
 * polled every 10 ms for at most 5 s; a timeout is a failure.
 */
#include <asm/unistd.h>
#include <linux/fcntl.h>
#include <linux/sched.h>

#define ARRAY_SIZE(array) (sizeof(array) / sizeof((array)[0]))

#define STATE "/sys/kernel/lunar/core/state/"
#define STATE_STATS STATE "stats"
#define CTX_STATS "/sys/kernel/lunar/core/ctx/stats"
#define CTX_VISIBLE "/sys/kernel/lunar/core/ctx/visible"
#define COORD_STATS "/sys/kernel/lunar/test/coord/stats"
#define OVERHEAD "/proc/sys/lunar/core/stats/overhead"
#define STATE_SYSCTL "/proc/sys/lunar/core/state/"
#define SETTLE STATE_SYSCTL "display/settle_ms"
#define DISPLAY_MASK STATE_SYSCTL "display/provider_mask"
#define THERMAL_MASK STATE_SYSCTL "thermal/provider_mask"
#define FIXTURE "/proc/lunar_coord_test"
#define CPUSET "/dev/cpuset"
#define CGROUP2 "/sys/fs/cgroup"
#define TRACING "/sys/kernel/tracing"

#define PR_SET_NAME_VALUE 15 /* PR_SET_NAME */

#define POLL_MS 10
#define POLL_LIMIT_MS 5000
#define RECENT_SKIP "301000"

static unsigned int checks, failures;

/* Small formatting helpers: nolibc on 6.12 has no snprintf. */

struct buf {
	char text[256];
	unsigned int len;
};

static struct buf *b_s(struct buf *b, const char *s)
{
	while (*s && b->len < sizeof(b->text) - 1)
		b->text[b->len++] = *s++;
	b->text[b->len] = 0;
	return b;
}

static struct buf *b_u(struct buf *b, unsigned long v)
{
	char digits[24];
	int n = 0;

	do {
		digits[n++] = '0' + v % 10;
		v /= 10;
	} while (v);
	while (n && b->len < sizeof(b->text) - 1)
		b->text[b->len++] = digits[--n];
	b->text[b->len] = 0;
	return b;
}

static struct buf *b_new(struct buf *b, const char *s)
{
	b->len = 0;
	b->text[0] = 0;
	return b_s(b, s);
}

static void check(const char *label, int ok, const char *detail)
{
	checks++;
	if (ok) {
		printf("COORD test %s PASS\n", label);
		return;
	}
	failures++;
	printf("COORD test %s FAIL %s\n", label, detail ? detail : "");
}

static int load(const int *p)
{
	return __atomic_load_n(p, __ATOMIC_SEQ_CST);
}

static void store(int *p, int v)
{
	__atomic_store_n(p, v, __ATOMIC_SEQ_CST);
}

/* Sleeps ms milliseconds; nolibc on 6.12 has no usleep. */
static void nap(unsigned long ms)
{
	struct timespec ts = { ms / 1000, (ms % 1000) * 1000000 };

	my_syscall2(__NR_nanosleep, &ts, 0);
}

/* File access */

/* Reads a whole small file without its trailing newline; -errno on error. */
static long rd(const char *path, char *data, unsigned long size)
{
	long fd = my_syscall4(__NR_openat, AT_FDCWD, path, O_RDONLY | O_CLOEXEC,
			      0);
	long len = 0, ret;

	if (fd < 0)
		return fd;
	while (len < (long)size - 1) {
		ret = my_syscall3(__NR_read, fd, data + len, size - 1 - len);
		if (ret < 0) {
			my_syscall1(__NR_close, fd);
			return ret;
		}
		if (!ret)
			break;
		len += ret;
	}
	my_syscall1(__NR_close, fd);
	if (len && data[len - 1] == '\n')
		len--;
	data[len] = 0;
	return len;
}

/* Writes s in one write(); 0 or -errno. */
static long wr(const char *path, const char *s)
{
	long fd = my_syscall4(__NR_openat, AT_FDCWD, path, O_WRONLY | O_CLOEXEC,
			      0);
	long ret;

	if (fd < 0)
		return fd;
	ret = my_syscall3(__NR_write, fd, s, strlen(s));
	my_syscall1(__NR_close, fd);
	return ret < 0 ? ret : 0;
}

static long truncate_file(const char *path)
{
	long fd = my_syscall4(__NR_openat, AT_FDCWD, path,
			      O_WRONLY | O_TRUNC | O_CLOEXEC, 0);

	if (fd < 0)
		return fd;
	my_syscall1(__NR_close, fd);
	return 0;
}

static int starts(const char *s, const char *prefix)
{
	return !strncmp(s, prefix, strlen(prefix));
}

/* Polls until the file reads expect; on failure detail holds the last read. */
static int poll_same(const char *path, const char *expect, char *detail,
		     unsigned long size)
{
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (rd(path, detail, size) >= 0 && !strcmp(detail, expect))
			return 1;
		nap(POLL_MS);
	}
	return 0;
}

static void expect_poll(const char *label, const char *path, const char *expect)
{
	char seen[256];

	check(label, poll_same(path, expect, seen, sizeof(seen)), seen);
}

static void expect_now(const char *label, const char *path, const char *expect)
{
	char seen[256];

	if (rd(path, seen, sizeof(seen)) < 0)
		b_new((struct buf *)seen, "(unreadable)");
	check(label, !strcmp(seen, expect), seen);
}

/* "name value" lines */

static long field_in(const char *text, const char *name, char *out,
		     unsigned long size)
{
	unsigned long n = strlen(name), i;
	const char *line = text;

	while (*line) {
		if (!strncmp(line, name, n) && line[n] == ' ') {
			line += n + 1;
			for (i = 0; i + 1 < size && line[i] && line[i] != '\n';
			     i++)
				out[i] = line[i];
			out[i] = 0;
			return i;
		}
		while (*line && *line != '\n')
			line++;
		if (*line)
			line++;
	}
	out[0] = 0;
	return -1;
}

static unsigned long to_ul(const char *s)
{
	unsigned long v = 0;

	while (*s >= '0' && *s <= '9')
		v = v * 10 + (*s++ - '0');
	return v;
}

static char big[65536];

/* One counter of a stats file, or -1 when missing. */
static long stat_of(const char *path, const char *name)
{
	char value[32];

	if (rd(path, big, sizeof(big)) < 0 ||
	    field_in(big, name, value, sizeof(value)) < 0)
		return -1;
	return to_ul(value);
}

/* Every line is ^[a-z0-9_]+ [0-9]+$. */
static int stats_well_formed(const char *path)
{
	const char *p = big;
	int lines = 0;

	if (rd(path, big, sizeof(big)) <= 0)
		return 0;
	while (*p) {
		const char *start = p;

		while ((*p >= 'a' && *p <= 'z') || (*p >= '0' && *p <= '9') ||
		       *p == '_')
			p++;
		if (p == start || *p++ != ' ')
			return 0;
		start = p;
		while (*p >= '0' && *p <= '9')
			p++;
		if (p == start || (*p && *p != '\n'))
			return 0;
		if (*p)
			p++;
		lines++;
	}
	return lines > 0;
}

/* The names of the last n lines of a stats file, joined by spaces. */
static void stats_tail(const char *path, unsigned int n, char *out,
		       unsigned long size)
{
	const char *p = big, *start[64];
	unsigned int lines = 0, i;
	struct buf *b = (struct buf *)out;

	b_new(b, "");
	if (rd(path, big, sizeof(big)) <= 0)
		return;
	while (*p && lines < ARRAY_SIZE(start)) {
		start[lines++] = p;
		while (*p && *p != '\n')
			p++;
		if (*p)
			p++;
	}
	for (i = lines > n ? lines - n : 0; i < lines; i++) {
		const char *q = start[i];

		if (b->len)
			b_s(b, " ");
		while (*q && *q != ' ' && b->len < size - 1)
			b->text[b->len++] = *q++;
		b->text[b->len] = 0;
	}
}

/* Fixture */

static long ctl(const char *cmd)
{
	long ret = wr(FIXTURE, cmd);

	if (ret)
		printf("COORD note: command '%s' returned %ld\n", cmd, ret);
	return ret;
}

static long ctl_n(const char *cmd, unsigned long n)
{
	struct buf b;

	b_new(&b, cmd);
	b_s(&b, " ");
	b_u(&b, n);
	return ctl(b.text);
}

static long fixture_num(const char *name)
{
	char value[64];

	if (rd(FIXTURE, big, sizeof(big)) < 0 ||
	    field_in(big, name, value, sizeof(value)) < 0)
		return -1;
	return to_ul(value);
}

/* One field of the context of tid. */
static void ctx_field(int tid, const char *name, char *out, unsigned long size)
{
	ctl_n("pid", tid);
	if (rd(FIXTURE, big, sizeof(big)) < 0 ||
	    field_in(big, name, out, size) < 0)
		b_new((struct buf *)out, "(none)");
}

static unsigned long ctx_num(int tid, const char *name)
{
	char value[32];

	ctx_field(tid, name, value, sizeof(value));
	return to_ul(value);
}

static int poll_ctx(int tid, const char *name, const char *expect, char *seen,
		    unsigned long size)
{
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		ctx_field(tid, name, seen, size);
		if (!strcmp(seen, expect))
			return 1;
		nap(POLL_MS);
	}
	return 0;
}

static void expect_ctx(const char *label, int tid, const char *name,
		       const char *expect)
{
	char seen[64];

	check(label, poll_ctx(tid, name, expect, seen, sizeof(seen)), seen);
}

static int poll_stat_above(const char *path, const char *name, long base)
{
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (stat_of(path, name) > base)
			return 1;
		nap(POLL_MS);
	}
	return 0;
}

/* Processes and threads */

#define CLONE_THREAD_FLAGS                                                  \
	(CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | \
	 CLONE_SYSVSEM | CLONE_CHILD_CLEARTID)

#define STACKS 16
#define STACK_SIZE 16384

/* checkpatch: allow PREFER_DEFINED_ATTRIBUTE_MACRO: nolibc defines no __aligned. */
static char stacks[STACKS][STACK_SIZE] __attribute__((aligned(16)));
/* Cleared by the kernel when the thread exits (CLONE_CHILD_CLEARTID). */
static int thread_alive[STACKS];

/*
 * Starts fn(arg) on a new thread on stack slot; returns its tid. The kernel
 * clears thread_alive[slot] when the thread exits.
 */
static long spawn_thread(int (*fn)(void *), void *arg, int slot)
{
	register long x0 __asm__("x0") = CLONE_THREAD_FLAGS;
	register long x1 __asm__("x1") = (long)(stacks[slot] + STACK_SIZE);
	register long x2 __asm__("x2") = 0;
	register long x3 __asm__("x3") = 0;
	register long x4 __asm__("x4") = (long)&thread_alive[slot];
	register long x8 __asm__("x8") = __NR_clone;

	store(&thread_alive[slot], 1);
	__asm__ volatile("mov x19, %[fn]\n\t"
			 "mov x20, %[arg]\n\t"
			 "svc #0\n\t"
			 "cbnz x0, 1f\n\t"
			 "mov x0, x20\n\t"
			 "blr x19\n\t"
			 "mov x0, #0\n\t"
			 "mov x8, #93\n\t" /* __NR_exit: this thread only */
			 "svc #0\n\t"
			 "1:\n\t"
			 : "+r"(x0)
			 : "r"(x1), "r"(x2), "r"(x3), "r"(x4),
			   "r"(x8), [fn] "r"(fn), [arg] "r"(arg)
			 : "x19", "x20", "x30", "memory", "cc");
	if (x0 < 0)
		store(&thread_alive[slot], 0);
	return x0;
}

static void quit(int status)
{
	for (;;)
		my_syscall1(__NR_exit_group, status);
}

static long set_uid(long uid)
{
	return my_syscall3(__NR_setresuid, uid, uid, uid);
}

static void sleep_forever(void)
{
	for (;;)
		nap(1000);
}

/*
 * A single-threaded process of uid that sleeps until killed. Returns once
 * the child runs as uid: top-app records the uid when the process enters.
 */
static int sleeper(long uid)
{
	int ready[2], pid;
	char c = 0;

	if (pipe(ready))
		return -1;
	pid = fork();
	if (!pid) {
		close(ready[0]);
		if (uid && set_uid(uid))
			quit(1);
		write(ready[1], &c, 1);
		close(ready[1]);
		sleep_forever();
	}
	close(ready[1]);
	if (pid > 0 && read(ready[0], &c, 1) != 1)
		pid = -1;
	close(ready[0]);
	return pid;
}

static void reap(int pid)
{
	int status;

	if (pid <= 0)
		return;
	kill(pid, SIGKILL);
	waitpid(pid, &status, 0);
}

/*
 * The app process P: uid 10001, a main thread and three idle threads T1-T3,
 * driven through a pipe. Commands, each answered with one int:
 *   'r' T1 renames itself RenderThread (prctl, once)
 *   'c' the main thread renames T2 through /proc/self/task/<T2>/comm
 *   't' start one more idle thread, answers its tid
 *   'f' fork an idle child process, answers its pid
 *   's' / 'S' start / stop churning short threads and short processes
 *   'F' T1 forks an idle child process, answers its pid
 */
struct app {
	int pid;
	int tid[4];
	int cmd_fd;
	int res_fd;
};

/* Shared by the threads of P; accessed with __atomic builtins. */
static int t1_rename;
static int t1_fork;
static int t1_child;
static int churning;
static int app_tids[4];

static int idle_thread(void *arg)
{
	long index = (long)arg;

	for (;;) {
		if (index == 1 && load(&t1_rename) == 1) {
			my_syscall5(__NR_prctl, PR_SET_NAME_VALUE,
				    "RenderThread", 0, 0, 0);
			store(&t1_rename, 2);
		}
		if (index == 1 && load(&t1_fork) == 1) {
			int pid = fork();

			if (!pid)
				sleep_forever();
			store(&t1_child, pid);
			store(&t1_fork, 2);
		}
		nap(5);
	}
	return 0;
}

static int short_thread(void *arg)
{
	(void)arg;
	return 0;
}

#define CHURN_FIRST 8
#define CHURN_LAST 11

static int churn_thread(void *arg)
{
	int slot = CHURN_FIRST, status;

	(void)arg;
	while (load(&churning)) {
		int pid = fork();

		if (!pid)
			quit(0);
		if (!load(&thread_alive[slot]))
			spawn_thread(short_thread, 0, slot);
		slot = slot == CHURN_LAST ? CHURN_FIRST : slot + 1;
		while (waitpid(-1, &status, WNOHANG) > 0)
			;
		nap(1);
	}
	while (waitpid(-1, &status, WNOHANG) > 0)
		;
	return 0;
}

static void app_main(int cmd_fd, int res_fd, long uid)
{
	int slot = 4, i, answer;
	char cmd;

	if (set_uid(uid))
		quit(1);
	app_tids[0] = gettid();
	for (i = 1; i < 4; i++)
		app_tids[i] = spawn_thread(idle_thread, (void *)(long)i, i);
	write(res_fd, app_tids, sizeof(app_tids));
	while (read(cmd_fd, &cmd, 1) == 1) {
		answer = 0;
		switch (cmd) {
		case 'r':
			store(&t1_rename, 1);
			while (load(&t1_rename) != 2)
				nap(5);
			break;
		case 'c': {
			struct buf path;

			b_new(&path, "/proc/self/task/");
			b_u(&path, app_tids[2]);
			b_s(&path, "/comm");
			answer = wr(path.text, "RenderThread");
			break;
		}
		case 't':
			answer = slot < CHURN_FIRST ?
					 spawn_thread(idle_thread, (void *)4L,
						      slot++) :
					 -1;
			break;
		case 'f':
			answer = fork();
			if (!answer)
				sleep_forever();
			break;
		case 'F':
			store(&t1_fork, 1);
			while (load(&t1_fork) != 2)
				nap(5);
			answer = load(&t1_child);
			store(&t1_fork, 0);
			break;
		case 's':
			store(&churning, 1);
			answer = spawn_thread(churn_thread, 0, 7);
			break;
		case 'S':
			store(&churning, 0);
			while (load(&thread_alive[7]))
				nap(5);
			break;
		default:
			answer = -1;
		}
		write(res_fd, &answer, sizeof(answer));
	}
	quit(0);
}

static int app_start(struct app *app, long uid)
{
	int cmd[2], res[2];

	if (pipe(cmd) || pipe(res))
		return -1;
	app->pid = fork();
	if (!app->pid) {
		close(cmd[1]);
		close(res[0]);
		app_main(cmd[0], res[1], uid);
	}
	close(cmd[0]);
	close(res[1]);
	app->cmd_fd = cmd[1];
	app->res_fd = res[0];
	if (app->pid < 0 ||
	    read(app->res_fd, app->tid, sizeof(app->tid)) != sizeof(app->tid))
		return -1;
	return 0;
}

static int app_cmd(struct app *app, char cmd)
{
	int answer = -1;

	if (write(app->cmd_fd, &cmd, 1) != 1 ||
	    read(app->res_fd, &answer, sizeof(answer)) != sizeof(answer))
		return -1;
	return answer;
}

static void app_stop(struct app *app)
{
	reap(app->pid);
	close(app->cmd_fd);
	close(app->res_fd);
	app->pid = 0;
}

/* cgroups */

static long move_to(const char *root, const char *group, int pid)
{
	struct buf path, num;

	b_new(&path, root);
	if (*group) {
		b_s(&path, "/");
		b_s(&path, group);
	}
	b_s(&path, "/cgroup.procs");
	b_new(&num, "");
	b_u(&num, pid);
	return wr(path.text, num.text);
}

static long cpuset_move(const char *group, int pid)
{
	long ret = move_to(CPUSET, group, pid);

	if (ret)
		printf("COORD note: move %d to %s returned %ld\n", pid,
		       *group ? group : "/", ret);
	return ret;
}

static int cpuset_ready;

static int cpuset_setup(void)
{
	static const char *const groups[] = {
		"top-app",	     "foreground", "background",
		"system-background", "restricted", "foreground_window",
		"audio-app",
	};
	char cpus[64], mems[64];
	unsigned int i;

	if (cpuset_ready)
		return 1;
	mkdir(CPUSET, 0755);
	if (mount("none", CPUSET, "cgroup", 0, "cpuset") &&
	    rd(CPUSET "/cpuset.cpus", cpus, sizeof(cpus)) < 0)
		return 0;
	if (rd(CPUSET "/cpuset.cpus", cpus, sizeof(cpus)) < 0 ||
	    rd(CPUSET "/cpuset.mems", mems, sizeof(mems)) < 0)
		return 0;
	for (i = 0; i < ARRAY_SIZE(groups); i++) {
		struct buf path;

		b_new(&path, CPUSET "/");
		b_s(&path, groups[i]);
		mkdir(path.text, 0755);
		b_s(&path, "/cpuset.cpus");
		if (wr(path.text, cpus))
			return 0;
		b_new(&path, CPUSET "/");
		b_s(&path, groups[i]);
		b_s(&path, "/cpuset.mems");
		if (wr(path.text, mems))
			return 0;
	}
	cpuset_ready = 1;
	return 1;
}

/*
 * lunar_coord_mod claims the scene hint and reports the category. Without
 * --defer-module, the boot check of the runner loads it before the client
 * starts; the sections that need it absent unload it first.
 */
static void module_absent(const char *section)
{
	struct buf label;
	struct stat st;

	if (stat("/sys/module/lunar_coord_mod", &st))
		return;
	b_new(&label, section);
	b_s(&label, ".absent.unload");
	check(label.text,
	      !my_syscall2(__NR_delete_module, "lunar_coord_mod", O_NONBLOCK),
	      NULL);
	b_new(&label, section);
	b_s(&label, ".absent.category");
	expect_poll(label.text, STATE "category/value", "unknown");
}

/* Sections */

static void section_nodes(void)
{
	static const char *const items[] = {
		"display", "charging", "thermal",
		"top_app", "category", "power_mode",
	};
	static const char *const files[] = { "value", "source", "transitions" };
	static const char *const stats[] = { STATE_STATS, CTX_STATS,
					     COORD_STATS };
	struct stat st;
	unsigned int i, j;

	module_absent("nodes");
	for (i = 0; i < ARRAY_SIZE(items); i++) {
		for (j = 0; j < ARRAY_SIZE(files); j++) {
			struct buf path, label;

			b_new(&path, STATE);
			b_s(&path, items[i]);
			b_s(&path, "/");
			b_s(&path, files[j]);
			b_new(&label, "nodes.mode.");
			b_s(&label, items[i]);
			b_s(&label, ".");
			b_s(&label, files[j]);
			check(label.text,
			      !stat(path.text, &st) &&
				      (st.st_mode & 0777) == 0400,
			      path.text);
		}
	}
	for (i = 0; i < ARRAY_SIZE(stats); i++) {
		struct buf label;

		b_new(&label, "nodes.mode.stats.");
		b_u(&label, i);
		check(label.text,
		      !stat(stats[i], &st) && (st.st_mode & 0777) == 0400,
		      stats[i]);
		b_new(&label, "nodes.format.stats.");
		b_u(&label, i);
		check(label.text, stats_well_formed(stats[i]), stats[i]);
	}
	check("nodes.mode.ctx.visible",
	      !stat(CTX_VISIBLE, &st) && (st.st_mode & 0777) == 0400,
	      CTX_VISIBLE);
	check("nodes.mode.overhead",
	      !stat(OVERHEAD, &st) && (st.st_mode & 0777) == 0644, OVERHEAD);
	check("nodes.mode.settle_ms",
	      !stat(SETTLE, &st) && (st.st_mode & 0777) == 0644, SETTLE);
	expect_now("nodes.overhead.default", OVERHEAD, "0");
	expect_now("nodes.settle_ms.default", SETTLE, "500");
	check("nodes.settle_ms.range", wr(SETTLE, "10001") == -EINVAL, NULL);
	expect_now("nodes.display", STATE "display/value", "unknown");
	expect_now("nodes.thermal", STATE "thermal/value", "unknown");
	expect_now("nodes.category", STATE "category/value", "unknown");
	expect_now("nodes.power_mode", STATE "power_mode/value", "unknown");
	expect_now("nodes.power_mode.source", STATE "power_mode/source",
		   "none");
	expect_now("nodes.top_app", STATE "top_app/value", "unknown");
	expect_poll("nodes.charging", STATE "charging/value", "none 0");
	expect_now("nodes.charging.source", STATE "charging/source",
		   "power_supply");
	expect_now("nodes.display.source", STATE "display/source", "none");
	check("nodes.c_half", fixture_num("c_category_events") >= 0, NULL);

	for (i = 0; i < ARRAY_SIZE(items); i++) {
		struct buf path, label;

		b_new(&path, STATE);
		b_s(&path, items[i]);
		b_s(&path, "/providers");
		b_new(&label, "nodes.mode.providers.");
		b_s(&label, items[i]);
		check(label.text,
		      !stat(path.text, &st) && (st.st_mode & 0777) == 0400,
		      path.text);

		b_new(&path, STATE_SYSCTL);
		b_s(&path, items[i]);
		b_s(&path, "/provider_mask");
		b_new(&label, "nodes.mode.provider_mask.");
		b_s(&label, items[i]);
		check(label.text,
		      !stat(path.text, &st) && (st.st_mode & 0777) == 0644,
		      path.text);
		b_new(&label, "nodes.provider_mask.default.");
		b_s(&label, items[i]);
		expect_now(label.text, path.text, "15");
		b_new(&label, "nodes.provider_mask.range.");
		b_s(&label, items[i]);
		check(label.text,
		      wr(path.text, "16") == -EINVAL &&
			      wr(path.text, "-1") == -EINVAL,
		      path.text);
		b_new(&label, "nodes.provider_mask.kept.");
		b_s(&label, items[i]);
		expect_now(label.text, path.text, "15");
	}
	{
		static const char *const ctx_tail[] = {
			"top_app_evicted",  "hint_calls",
			"hint_sets",	    "hint_clears",
			"hint_clear_alls",  "visible_enter",
			"visible_leave",    "visible_evicted",
			"top_leave_asleep",
		};
		struct buf want;
		char tail[256];
		unsigned int k;

		stats_tail(STATE_STATS, 2, tail, sizeof(tail));
		check("nodes.stats.state.tail",
		      !strcmp(tail, "settle_runs mask_changes"), tail);
		b_new(&want, "");
		for (k = 0; k < ARRAY_SIZE(ctx_tail); k++) {
			if (want.len)
				b_s(&want, " ");
			b_s(&want, ctx_tail[k]);
		}
		stats_tail(CTX_STATS, ARRAY_SIZE(ctx_tail), tail, sizeof(tail));
		check("nodes.stats.ctx.tail", !strcmp(tail, want.text), tail);
	}
}

static void cgroup2_setup(void)
{
	mkdir(CGROUP2, 0755);
	if (stat(CGROUP2 "/cgroup.procs", &(struct stat){}) &&
	    mount("none", CGROUP2, "cgroup2", 0, 0))
		printf("COORD note: cgroup2 mount failed\n");
}

static long cg_freeze(const char *group, const char *value)
{
	struct buf path;

	b_new(&path, CGROUP2 "/");
	b_s(&path, group);
	b_s(&path, "/cgroup.freeze");
	return wr(path.text, value);
}

/*
 * One round of every timed path: notify, supply, attach, newtask, rename,
 * frozen (an empty cgroup v2 group) and exit.
 */
static void event_round(void)
{
	int pid;

	wr(SETTLE, "0");
	ctl("display on");
	ctl("display off");
	ctl("usb 1");
	nap(100);
	ctl("usb 0");
	pid = sleeper(0);
	if (cpuset_setup())
		cpuset_move("background", pid);
	reap(pid);
	my_syscall5(__NR_prctl, PR_SET_NAME_VALUE, "coord_rename", 0, 0, 0);
	my_syscall5(__NR_prctl, PR_SET_NAME_VALUE, "coord_client", 0, 0, 0);
	cgroup2_setup();
	mkdir(CGROUP2 "/coord_round", 0755);
	cg_freeze("coord_round", "1");
	cg_freeze("coord_round", "0");
	rmdir(CGROUP2 "/coord_round");
	nap(200);
	wr(SETTLE, "500");
}

/* The timed pairs: supply and notify of core/state, the rest of core/ctx. */
static const char *const timed_names[] = {
	"supply_ns", "supply_timed", "notify_ns",  "notify_timed",
	"attach_ns", "attach_timed", "newtask_ns", "newtask_timed",
	"rename_ns", "rename_timed", "frozen_ns",  "frozen_timed",
	"exit_ns",   "exit_timed",
};

static void timed_read(long *values)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(timed_names); i++)
		values[i] = stat_of(i < 4 ? STATE_STATS : CTX_STATS,
				    timed_names[i]);
}

/* Each timed counter grew (grow) or stayed (!grow) since before. */
static void timed_check(const char *label, const long *before, int grow)
{
	long after[ARRAY_SIZE(timed_names)];
	struct buf bad;
	unsigned int i;
	int ok = 1;

	timed_read(after);
	b_new(&bad, "");
	for (i = 0; i < ARRAY_SIZE(timed_names); i++) {
		if (after[i] >= 0 &&
		    (grow ? after[i] > before[i] : after[i] == before[i]))
			continue;
		ok = 0;
		b_s(&bad, timed_names[i]);
		b_s(&bad, " ");
	}
	check(label, ok, bad.text);
}

static void section_overhead(void)
{
	long before[ARRAY_SIZE(timed_names)];

	wr(OVERHEAD, "0");
	timed_read(before);
	event_round();
	timed_check("overhead.off", before, 0);
	check("overhead.on.write", !wr(OVERHEAD, "1"), NULL);
	timed_read(before);
	event_round();
	timed_check("overhead.on", before, 1);
	wr(OVERHEAD, "0");
	timed_read(before);
	event_round();
	timed_check("overhead.off.again", before, 0);
	expect_poll("overhead.display.reset", STATE "display/value", "off");
}

static void section_display(void)
{
	long raw, trans, subs, rearms, runs;
	char seen[64];

	/* Start from unknown: the event rounds may have left off. */
	wr(SETTLE, "0");
	ctl("display unknown");
	expect_poll("display.start", STATE "display/value", "unknown");

	check("display.settle.3000", !wr(SETTLE, "3000"), NULL);
	raw = stat_of(STATE_STATS, "raw_changes");
	rd(STATE "display/transitions", seen, sizeof(seen));
	trans = to_ul(seen);
	subs = fixture_num("sub_display_count");
	ctl("display on");
	check("display.raw_change",
	      poll_stat_above(STATE_STATS, "raw_changes", raw), NULL);
	nap(500);
	expect_now("display.settling.value", STATE "display/value", "unknown");
	rd(STATE "display/transitions", seen, sizeof(seen));
	check("display.settling.transitions",
	      to_ul(seen) == (unsigned long)trans, seen);
	expect_poll("display.settled", STATE "display/value", "on");
	rd(STATE "display/transitions", seen, sizeof(seen));
	check("display.settled.transitions",
	      to_ul(seen) == (unsigned long)trans + 1, seen);
	check("display.settled.notified",
	      fixture_num("sub_display_count") == subs + 1, NULL);
	check("display.settled.last", fixture_num("sub_display_last") == 3,
	      NULL);

	wr(SETTLE, "1000");
	rearms = stat_of(STATE_STATS, "settle_rearms");
	runs = stat_of(STATE_STATS, "settle_runs");
	rd(STATE "display/transitions", seen, sizeof(seen));
	trans = to_ul(seen);
	subs = fixture_num("sub_display_count");
	ctl("display doze");
	ctl("display on");
	check("display.rearm",
	      stat_of(STATE_STATS, "settle_rearms") == rearms + 1, NULL);
	check("display.bounce.run",
	      poll_stat_above(STATE_STATS, "settle_runs", runs), NULL);
	expect_now("display.bounce.value", STATE "display/value", "on");
	rd(STATE "display/transitions", seen, sizeof(seen));
	check("display.bounce.transitions", to_ul(seen) == (unsigned long)trans,
	      seen);
	check("display.bounce.notified",
	      fixture_num("sub_display_count") == subs, NULL);

	wr(SETTLE, "0");
	ctl("display off");
	expect_poll("display.immediate", STATE "display/value", "off");

	ctl("provider del");
	expect_poll("display.provider.del", STATE "display/value", "unknown");
	expect_now("display.provider.del.source", STATE "display/source",
		   "none");
	ctl("low add");
	ctl("low doze");
	expect_poll("display.low", STATE "display/value", "doze");
	expect_now("display.low.source", STATE "display/source", "test_low");
	ctl("provider add");
	ctl("display on");
	expect_poll("display.test.again", STATE "display/value", "on");
	expect_now("display.test.again.source", STATE "display/source", "test");
	ctl("provider del");
	expect_poll("display.fallback", STATE "display/value", "doze");
	expect_now("display.fallback.source", STATE "display/source",
		   "test_low");

	ctl("low del");
	ctl("provider add");
	expect_poll("display.cleanup", STATE "display/value", "unknown");
	wr(SETTLE, "500");
}

struct supply_base {
	long events, queries, gets, gone, trans;
};

static void supply_base(struct supply_base *b)
{
	char seen[32];

	b->events = stat_of(STATE_STATS, "supply_events");
	b->queries = stat_of(STATE_STATS, "supply_queries");
	b->gone = stat_of(STATE_STATS, "supply_gone");
	b->gets = fixture_num("supply_get_property");
	rd(STATE "charging/transitions", seen, sizeof(seen));
	b->trans = to_ul(seen);
}

/*
 * Runs cmd, waits for its power_supply event (none when event is 0) and
 * checks the value and that core/state queried exactly queries properties.
 */
static void charging_step(const char *label, const char *cmd, int event,
			  const char *value, long queries)
{
	struct supply_base b, a;
	struct buf l, d;
	char seen[64];

	supply_base(&b);
	ctl(cmd);
	if (event) {
		b_new(&l, label);
		b_s(&l, ".event");
		check(l.text,
		      poll_stat_above(STATE_STATS, "supply_events", b.events),
		      NULL);
	} else {
		nap(200);
	}
	nap(20);
	b_new(&l, label);
	b_s(&l, ".value");
	expect_poll(l.text, STATE "charging/value", value);
	supply_base(&a);
	b_new(&l, label);
	b_s(&l, ".queries");
	b_new(&d, "supply_queries +");
	b_u(&d, a.queries - b.queries);
	b_s(&d, " get_property +");
	b_u(&d, a.gets - b.gets);
	check(l.text,
	      a.queries - b.queries == queries && a.gets - b.gets == queries,
	      d.text);
	rd(STATE "charging/source", seen, sizeof(seen));
	b_new(&l, label);
	b_s(&l, ".source");
	check(l.text, !strcmp(seen, "power_supply"), seen);
}

/* Waits until the fixture's subscriber has seen more than base events of name. */
static int poll_fixture_above(const char *name, long base)
{
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (fixture_num(name) > base)
			return 1;
		nap(POLL_MS);
	}
	return 0;
}

/* Whether the fixture prints expect as the value of name. */
static int fixture_is(const char *name, const char *expect, char *seen,
		      unsigned long size)
{
	if (rd(FIXTURE, big, sizeof(big)) < 0 ||
	    field_in(big, name, seen, size) < 0)
		return 0;
	return !strcmp(seen, expect);
}

static const char *mode_label(struct buf *b, const char *mode, const char *what)
{
	b_new(b, "power_mode.");
	b_s(b, mode);
	b_s(b, what);
	return b->text;
}

/*
 * power_mode: each report of the fixture's provider is a transition that the
 * subscriber sees with its raw and its typed value, state::power_mode() reads
 * the same mode, and a repeated report is no transition.
 */
static void section_power_mode(void)
{
	static const struct {
		const char *name;
		long raw;
	} modes[] = {
		{ "powersave", 1 },
		{ "balance", 2 },
		{ "performance", 3 },
		{ "unknown", 0 },
	};
	long subs, trans;
	char seen[64];
	unsigned int i;
	struct buf label, cmd;

	ctl("power_mode unknown");
	expect_poll("power_mode.start", STATE "power_mode/value", "unknown");
	for (i = 0; i < ARRAY_SIZE(modes); i++) {
		const char *mode = modes[i].name;

		rd(STATE "power_mode/transitions", seen, sizeof(seen));
		trans = to_ul(seen);
		subs = fixture_num("sub_power_mode_count");
		b_new(&cmd, "power_mode ");
		b_s(&cmd, mode);
		ctl(cmd.text);
		expect_poll(mode_label(&label, mode, ""),
			    STATE "power_mode/value", mode);
		expect_now(mode_label(&label, mode, ".source"),
			   STATE "power_mode/source",
			   modes[i].raw ? "test" : "none");
		check(mode_label(&label, mode, ".notified"),
		      poll_fixture_above("sub_power_mode_count", subs), NULL);
		check(mode_label(&label, mode, ".last"),
		      fixture_num("sub_power_mode_last") == modes[i].raw, NULL);
		check(mode_label(&label, mode, ".typed"),
		      fixture_is("sub_power_mode_typed", mode, seen,
				 sizeof(seen)),
		      seen);
		check(mode_label(&label, mode, ".read"),
		      fixture_is("power_mode_typed", mode, seen, sizeof(seen)),
		      seen);
		rd(STATE "power_mode/transitions", seen, sizeof(seen));
		check(mode_label(&label, mode, ".transitions"),
		      to_ul(seen) == (unsigned long)trans + 1, seen);
		if (i != ARRAY_SIZE(modes) - 2)
			continue;

		/* The same report again is no transition. */
		subs = fixture_num("sub_power_mode_count");
		trans = to_ul(seen);
		ctl(cmd.text);
		nap(200);
		check("power_mode.repeat.notified",
		      fixture_num("sub_power_mode_count") == subs, NULL);
		rd(STATE "power_mode/transitions", seen, sizeof(seen));
		check("power_mode.repeat.transitions",
		      to_ul(seen) == (unsigned long)trans, seen);
	}
}

static void section_charging(void)
{
	struct supply_base b, a;
	char seen[32];

	expect_poll("charging.start", STATE "charging/value", "none 0");
	supply_base(&b);
	charging_step("charging.bat_unplugged", "bat charging", 1, "none 0", 0);
	supply_base(&a);
	check("charging.bat_unplugged.events", a.events == b.events + 1, NULL);
	check("charging.bat_unplugged.transitions", a.trans == b.trans, NULL);
	charging_step("charging.usb_on", "usb 1", 1, "wired 1", 2);
	charging_step("charging.bat_full", "bat full", 1, "wired 0", 1);
	charging_step("charging.wls_on", "wls 1", 1, "wireless 0", 1);
	charging_step("charging.usb_off", "usb 0", 1, "wireless 0", 1);
	charging_step("charging.wls_off", "wls 0", 1, "none 0", 1);
	charging_step("charging.wls_again", "wls 1", 1, "wireless 0", 2);
	charging_step("charging.wls_gone", "wls gone", 0, "wireless 0", 0);
	supply_base(&b);
	charging_step("charging.prune", "usb 0", 1, "none 0", 1);
	supply_base(&a);
	check("charging.prune.gone", a.gone == b.gone + 1, NULL);
	charging_step("charging.wls_back", "wls back", 1, "none 0", 1);

	/* An event that changes nothing adds no transition. */
	supply_base(&b);
	charging_step("charging.same", "usb 0", 1, "none 0", 1);
	rd(STATE "charging/transitions", seen, sizeof(seen));
	check("charging.same.transitions",
	      to_ul(seen) == (unsigned long)b.trans, seen);
	ctl("bat discharging");
	nap(100);
}

static const char *const tier_label[] = { "main", "t1", "t2", "t3" };

static void expect_threads(const char *prefix, struct app *app,
			   const char *name, const char *const expect[4])
{
	unsigned int i;

	for (i = 0; i < 4; i++) {
		struct buf l;

		b_new(&l, prefix);
		b_s(&l, ".");
		b_s(&l, tier_label[i]);
		expect_ctx(l.text, app->tid[i], name, expect[i]);
	}
}

static int copy_self(const char *to)
{
	long in = my_syscall4(__NR_openat, AT_FDCWD, "/proc/self/exe",
			      O_RDONLY | O_CLOEXEC, 0);
	long out, n;

	if (in < 0)
		return -1;
	out = my_syscall4(__NR_openat, AT_FDCWD, to,
			  O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0755);
	if (out < 0) {
		close(in);
		return -1;
	}
	while ((n = read(in, big, sizeof(big))) > 0)
		if (write(out, big, n) != n)
			n = -1;
	close(in);
	close(out);
	return n < 0 ? -1 : 0;
}

/*
 * Starts path (a copy of this client) as uid; it only sleeps. Returns once
 * the exec has renamed the child.
 */
static int exec_as(const char *path, long uid)
{
	struct buf comm;
	char seen[32];
	int pid = fork(), waited;

	if (!pid) {
		char *const argv[] = { (char *)path, "sleep", 0 };
		char *const envp[] = { 0 };

		if (set_uid(uid))
			quit(1);
		execve(path, argv, envp);
		quit(1);
	}
	b_new(&comm, "/proc/");
	b_u(&comm, pid);
	b_s(&comm, "/comm");
	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (rd(comm.text, seen, sizeof(seen)) >= 0 &&
		    starts(seen, "surfaceflinger"))
			break;
		nap(POLL_MS);
	}
	return pid;
}

static void section_groups(void)
{
	static const char *const top[4] = { "top_app", "top_app", "top_app",
					    "top_app" };
	static const char *const tiers_top[4] = { "critical", "foreground",
						  "foreground", "foreground" };
	static const char *const recent[4] = { "recent", "recent", "recent",
					       "recent" };
	static const char *const background[4] = { "background", "background",
						   "background", "background" };
	struct app app;
	int pid;

	check("groups.cpuset", cpuset_setup(), NULL);
	check("groups.app", !app_start(&app, 10001), NULL);
	cpuset_move("top-app", app.pid);
	expect_threads("groups.top.group", &app, "group", top);
	check("groups.top.enter", ctx_num(app.pid, "top_enter_ms") != 0, NULL);
	expect_threads("groups.top.tier", &app, "tier", tiers_top);

	check("groups.render.prctl", !app_cmd(&app, 'r'), NULL);
	expect_ctx("groups.render.t1", app.tid[1], "render", "1");
	expect_ctx("groups.render.t1.tier", app.tid[1], "tier", "critical");
	check("groups.render.other.write", !app_cmd(&app, 'c'), NULL);
	expect_ctx("groups.render.t2", app.tid[2], "render", "1");
	expect_ctx("groups.render.t3", app.tid[3], "render", "0");

	cpuset_move("foreground", app.pid);
	expect_ctx("groups.foreground.group", app.tid[0], "group",
		   "foreground");
	cpuset_move("top-app", app.pid);
	expect_ctx("groups.back.group", app.tid[0], "group", "top_app");
	expect_ctx("groups.back.render.t1", app.tid[1], "render", "1");
	expect_ctx("groups.back.render.t2", app.tid[2], "render", "1");

	cpuset_move("background", app.pid);
	expect_ctx("groups.leave.group", app.tid[0], "group", "background");
	check("groups.leave.time", ctx_num(app.pid, "top_leave_ms") != 0, NULL);
	expect_threads("groups.leave.tier", &app, "tier", recent);
	ctl("advance " RECENT_SKIP);
	expect_threads("groups.old.tier", &app, "tier", background);
	app_stop(&app);

	pid = sleeper(0);
	expect_ctx("groups.uid0", pid, "tier", "system");
	reap(pid);
	expect_ctx("groups.kthread", 2, "tier", "system");
	pid = sleeper(1001000);
	expect_ctx("groups.uid1001000", pid, "tier", "system");
	reap(pid);
	pid = sleeper(1010001);
	expect_ctx("groups.uid1010001", pid, "tier", "background");
	reap(pid);

	mkdir("/tmp", 01777);
	check("groups.sf.copy",
	      !copy_self("/tmp/surfaceflinger") &&
		      !copy_self("/tmp/surfaceflinger.bin"),
	      NULL);
	pid = exec_as("/tmp/surfaceflinger", 1003);
	cpuset_move("background", pid);
	expect_ctx("groups.sf.system", pid, "tier", "critical");
	reap(pid);
	pid = exec_as("/tmp/surfaceflinger", 10001);
	expect_ctx("groups.sf.app", pid, "tier", "background");
	reap(pid);
	pid = exec_as("/tmp/surfaceflinger.bin", 1003);
	expect_ctx("groups.sf.suffix", pid, "tier", "system");
	reap(pid);
}

static int same_snapshot(const char *a, const char *b)
{
	static const char *const names[] = { "proc_group", "top_enter_ms",
					     "top_leave_ms", "frozen_ms" };
	char va[32], vb[32];
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(names); i++) {
		field_in(a, names[i], va, sizeof(va));
		field_in(b, names[i], vb, sizeof(vb));
		if (strcmp(va, vb))
			return 0;
	}
	return 1;
}

struct linux_dirent64_coord {
	unsigned long d_ino;
	long d_off;
	unsigned short d_reclen;
	unsigned char d_type;
	char d_name[];
};

/* "/top-app" -> "top_app", "/" -> "other". */
static void cpuset_to_group(const char *path, char *out, unsigned long size)
{
	unsigned long i = 0;

	if (*path == '/')
		path++;
	if (!*path) {
		b_new((struct buf *)out, "other");
		return;
	}
	for (; i + 1 < size && path[i] && path[i] != '/'; i++)
		out[i] = path[i] == '-' ? '_' : path[i];
	out[i] = 0;
}

/* Every thread of pid has the group of its /proc/<tid>/cpuset. */
static void expect_threads_match(int pid)
{
	static char dents[8192];
	struct buf dir;
	unsigned int good = 0, bad = 0;
	long fd, n, off;

	b_new(&dir, "/proc/");
	b_u(&dir, pid);
	b_s(&dir, "/task");
	fd = my_syscall4(__NR_openat, AT_FDCWD, dir.text,
			 O_RDONLY | O_DIRECTORY | O_CLOEXEC, 0);
	if (fd < 0) {
		check("newtask.stress.threads", 0, dir.text);
		return;
	}
	while ((n = my_syscall3(__NR_getdents64, fd, dents, sizeof(dents))) >
	       0) {
		for (off = 0; off < n;) {
			struct linux_dirent64_coord *d = (void *)(dents + off);
			char path[64], want[32], seen[32];
			struct buf p;
			int tid;

			off += d->d_reclen;
			if (d->d_name[0] < '0' || d->d_name[0] > '9')
				continue;
			tid = to_ul(d->d_name);
			b_new(&p, dir.text);
			b_s(&p, "/");
			b_s(&p, d->d_name);
			b_s(&p, "/cpuset");
			if (rd(p.text, path, sizeof(path)) < 0)
				continue; /* exited meanwhile */
			cpuset_to_group(path, want, sizeof(want));
			ctx_field(tid, "group", seen, sizeof(seen));
			if (!strcmp(want, seen)) {
				good++;
			} else {
				bad++;
				printf("COORD note: tid %d cpuset %s group %s\n",
				       tid, path, seen);
			}
		}
	}
	close(fd);
	check("newtask.stress.threads", good && !bad, NULL);
}

/* Polls until the top_app head is "<pid> <uid> <since_ms>". */
static void expect_head(const char *label, int pid, long uid)
{
	char seen[64];
	struct buf head;
	int waited;

	b_new(&head, "");
	b_u(&head, pid);
	b_s(&head, " ");
	b_u(&head, uid);
	b_s(&head, " ");
	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (rd(STATE "top_app/value", seen, sizeof(seen)) >= 0 &&
		    starts(seen, head.text) && seen[head.len] >= '1' &&
		    seen[head.len] <= '9')
			break;
		nap(POLL_MS);
	}
	check(label, waited <= POLL_LIMIT_MS, seen);
}

static unsigned long stress_moves = 10000;

static void section_newtask(void)
{
	struct app app;
	char before[512], after[512];
	long enter, leave, changes;
	int tid, child;
	unsigned long i;

	check("newtask.cpuset", cpuset_setup(), NULL);
	check("newtask.app", !app_start(&app, 10001), NULL);
	cpuset_move("top-app", app.pid);
	expect_ctx("newtask.app.top", app.tid[0], "group", "top_app");

	tid = app_cmd(&app, 't');
	check("newtask.thread.start", tid > 0, NULL);
	expect_ctx("newtask.thread.group", tid, "group", "top_app");
	child = app_cmd(&app, 'f');
	check("newtask.fork.start", child > 0, NULL);
	expect_ctx("newtask.fork.group", child, "group", "top_app");
	check("newtask.fork.enter", ctx_num(child, "top_enter_ms") == 0, NULL);
	/* The head is the stable value, set by a work item: poll for it. */
	expect_head("newtask.fork.table", app.pid, 10001);
	cpuset_move("background", child);
	expect_ctx("newtask.fork.moved", child, "group", "background");
	check("newtask.fork.leave", ctx_num(child, "top_leave_ms") == 0, NULL);
	reap(child);

	/* The seed path must not overwrite a group that attach wrote. */
	ctl_n("pid", app.pid);
	rd(FIXTURE, big, sizeof(big));
	memcpy(before, big, sizeof(before) - 1);
	before[sizeof(before) - 1] = 0;
	enter = stat_of(CTX_STATS, "top_enter");
	leave = stat_of(CTX_STATS, "top_leave");
	changes = stat_of(CTX_STATS, "group_changes");
	{
		struct buf cmd;

		b_new(&cmd, "seed ");
		b_u(&cmd, app.tid[0]);
		b_s(&cmd, " background");
		check("newtask.seed.main", !ctl(cmd.text), NULL);
		b_new(&cmd, "seed ");
		b_u(&cmd, app.tid[3]);
		b_s(&cmd, " background");
		check("newtask.seed.t3", !ctl(cmd.text), NULL);
	}
	expect_ctx("newtask.seed.main.group", app.tid[0], "group", "top_app");
	expect_ctx("newtask.seed.t3.group", app.tid[3], "group", "top_app");
	ctl_n("pid", app.pid);
	rd(FIXTURE, big, sizeof(big));
	memcpy(after, big, sizeof(after) - 1);
	after[sizeof(after) - 1] = 0;
	check("newtask.seed.snapshot", same_snapshot(before, after), NULL);
	check("newtask.seed.counters",
	      stat_of(CTX_STATS, "top_enter") == enter &&
		      stat_of(CTX_STATS, "top_leave") == leave &&
		      stat_of(CTX_STATS, "group_changes") == changes,
	      NULL);

	/* Stress smoke run: migrations while threads and processes churn. */
	check("newtask.stress.churn", app_cmd(&app, 's') > 0, NULL);
	for (i = 0; i < stress_moves; i++)
		move_to(CPUSET, i & 1 ? "top-app" : "background", app.pid);
	app_cmd(&app, 'S');
	nap(100);
	expect_threads_match(app.pid);
	check("newtask.stress.retries",
	      stat_of(CTX_STATS, "proc_retry_exhausted") == 0, NULL);
	app_stop(&app);
}

static void section_top_app(void)
{
	int p, q, s[5], i;
	long evicted, changes;

	check("top_app.cpuset", cpuset_setup(), NULL);
	p = sleeper(10001);
	q = sleeper(10002);
	cpuset_move("top-app", p);
	expect_head("top_app.p", p, 10001);
	expect_now("top_app.source", STATE "top_app/source", "cgroup");
	cpuset_move("top-app", q);
	expect_head("top_app.q", q, 10002);
	cpuset_move("background", q);
	expect_head("top_app.q_left", p, 10001);
	reap(p);
	expect_poll("top_app.p_killed", STATE "top_app/value", "none");
	reap(q);

	evicted = stat_of(CTX_STATS, "top_app_evicted");
	for (i = 0; i < 5; i++) {
		s[i] = sleeper(10011 + i);
		cpuset_move("top-app", s[i]);
		expect_head("top_app.fill", s[i], 10011 + i);
	}
	check("top_app.evicted",
	      stat_of(CTX_STATS, "top_app_evicted") == evicted + 1, NULL);
	/*
	 * The probe counts a head change before it reports it, in the write
	 * itself, so an unchanged count rules out a late report.
	 */
	changes = stat_of(CTX_STATS, "top_app_changes");
	cpuset_move("background", s[0]);
	check("top_app.evicted_left.changes",
	      stat_of(CTX_STATS, "top_app_changes") == changes, NULL);
	nap(100);
	expect_head("top_app.evicted_left", s[4], 10015);
	for (i = 0; i < 5; i++)
		reap(s[i]);
	expect_poll("top_app.empty", STATE "top_app/value", "none");
}

/* Splits line at spaces into at most max words; returns how many. */
static int split(char *line, char **word, int max)
{
	int n = 0;

	while (*line && n < max) {
		while (*line == ' ')
			line++;
		if (!*line)
			break;
		word[n++] = line;
		while (*line && *line != ' ')
			line++;
		if (*line)
			*line++ = 0;
	}
	return n;
}

/*
 * The visible table as "<tgid>:<flags>" words in table order, "@" after a
 * known display; the since_ms of pid (0 when absent) in *since.
 */
static void vis_summary(struct buf *out, int pid, unsigned long *since)
{
	char *line, *end, *word[6];

	b_new(out, "");
	if (since)
		*since = 0;
	if (rd(CTX_VISIBLE, big, sizeof(big)) < 0) {
		b_s(out, "(unreadable)");
		return;
	}
	for (line = big; *line; line = end) {
		for (end = line; *end && *end != '\n'; end++)
			;
		if (*end)
			*end++ = 0;
		if (split(line, word, 6) != 5) {
			b_s(out, "(bad)");
			continue;
		}
		if (out->len)
			b_s(out, " ");
		b_s(out, word[1]);
		b_s(out, ":");
		b_s(out, word[3]);
		if (strcmp(word[0], "-"))
			b_s(out, "@");
		if (since && to_ul(word[1]) == (unsigned long)pid)
			*since = to_ul(word[4]);
	}
}

/* Appends "<pid>:<flags>" to want. */
static void vis_want(struct buf *want, int pid, int flags)
{
	if (want->len)
		b_s(want, " ");
	b_u(want, pid);
	b_s(want, ":");
	b_u(want, flags);
}

static void expect_vis(const char *label, const char *want)
{
	struct buf seen;
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		vis_summary(&seen, 0, 0);
		if (!strcmp(seen.text, want))
			break;
		nap(POLL_MS);
	}
	check(label, waited <= POLL_LIMIT_MS, seen.text);
}

static void section_visible(void)
{
	unsigned long since, again;
	long enter, leave, evicted;
	struct buf want, last;
	char seen[64];
	int p, q, s[9], i;

	check("visible.cpuset", cpuset_setup(), NULL);
	expect_vis("visible.start", "");
	enter = stat_of(CTX_STATS, "visible_enter");
	leave = stat_of(CTX_STATS, "visible_leave");
	p = sleeper(10021);
	q = sleeper(10022);

	cpuset_move("foreground_window", p);
	expect_ctx("visible.window.group", p, "proc_group",
		   "foreground_window");
	expect_ctx("visible.window.tier", p, "tier", "foreground");
	b_new(&want, "");
	vis_want(&want, p, 2);
	expect_vis("visible.window", want.text);
	vis_summary(&last, p, &since);
	check("visible.window.since", since != 0, last.text);
	check("visible.window.enter",
	      stat_of(CTX_STATS, "visible_enter") == enter + 1, NULL);
	check("visible.window.rust.count", fixture_num("visible_count") == 1,
	      NULL);
	b_new(&last, "");
	b_u(&last, p);
	b_s(&last, ":10021:2:-1");
	rd(FIXTURE, big, sizeof(big));
	field_in(big, "visible_last", seen, sizeof(seen));
	check("visible.window.rust.last", !strcmp(seen, last.text), seen);

	nap(20);
	cpuset_move("top-app", p);
	b_new(&want, "");
	vis_want(&want, p, 1);
	expect_vis("visible.top", want.text);
	vis_summary(&last, p, &again);
	check("visible.top.since_kept", again == since, last.text);
	check("visible.top.no_enter",
	      stat_of(CTX_STATS, "visible_enter") == enter + 1, NULL);
	expect_head("visible.top.top_app", p, 10021);

	cpuset_move("foreground_window", q);
	vis_want(&want, q, 2);
	expect_vis("visible.two", want.text);

	/* Top-app to window: the entry moves to the tail. */
	cpuset_move("foreground_window", p);
	b_new(&want, "");
	vis_want(&want, q, 2);
	vis_want(&want, p, 2);
	expect_vis("visible.top_to_window", want.text);
	expect_poll("visible.top_to_window.top_app", STATE "top_app/value",
		    "none");
	expect_ctx("visible.top_to_window.tier", p, "tier", "foreground");

	/* A vendor group is other: the entry leaves. */
	cpuset_move("audio-app", q);
	expect_ctx("visible.vendor.group", q, "proc_group", "other");
	expect_ctx("visible.vendor.tier", q, "tier", "background");
	b_new(&want, "");
	vis_want(&want, p, 2);
	expect_vis("visible.vendor", want.text);
	cpuset_move("background", p);
	expect_vis("visible.empty", "");
	check("visible.leave", stat_of(CTX_STATS, "visible_leave") == leave + 2,
	      NULL);
	expect_ctx("visible.left_top.tier", p, "tier", "recent");
	reap(p);
	reap(q);

	/* A full table drops its oldest entry that is not top-app. */
	evicted = stat_of(CTX_STATS, "visible_evicted");
	for (i = 0; i < 9; i++) {
		s[i] = sleeper(10031 + i);
		cpuset_move(i ? "foreground_window" : "top-app", s[i]);
	}
	check("visible.full.evicted",
	      stat_of(CTX_STATS, "visible_evicted") == evicted + 1, NULL);
	b_new(&want, "");
	vis_want(&want, s[0], 1);
	for (i = 2; i < 9; i++)
		vis_want(&want, s[i], 2);
	expect_vis("visible.full", want.text);
	check("visible.full.rust.count", fixture_num("visible_count") == 8,
	      NULL);
	expect_head("visible.full.top_app", s[0], 10031);

	/* A dead process leaves. */
	reap(s[0]);
	b_new(&want, "");
	for (i = 2; i < 9; i++)
		vis_want(&want, s[i], 2);
	expect_vis("visible.dead", want.text);
	for (i = 1; i < 9; i++)
		reap(s[i]);
	expect_vis("visible.end", "");
}

/* Reports value through the test provider and waits until core/ctx saw it. */
static void display_to(const char *label, const char *value)
{
	struct buf cmd;

	b_new(&cmd, "display ");
	b_s(&cmd, value);
	ctl(cmd.text);
	expect_poll(label, STATE "display/value", value);
	/* core/ctx follows through the subscriber chain of the work item. */
	nap(100);
}

static void section_asleep(void)
{
	long marked;
	int p, q, r;

	check("asleep.cpuset", cpuset_setup(), NULL);
	wr(SETTLE, "0");
	display_to("asleep.on", "on");
	marked = stat_of(CTX_STATS, "top_leave_asleep");

	/* The display goes off first: the leave is marked. */
	p = sleeper(10041);
	cpuset_move("top-app", p);
	display_to("asleep.off", "off");
	cpuset_move("background", p);
	check("asleep.marked",
	      stat_of(CTX_STATS, "top_leave_asleep") == marked + 1, NULL);
	ctl("advance " RECENT_SKIP);
	expect_ctx("asleep.off.recent", p, "tier", "recent");
	display_to("asleep.on.again", "on");
	expect_ctx("asleep.woken.recent", p, "tier", "recent");
	ctl("advance " RECENT_SKIP);
	expect_ctx("asleep.woken.expired", p, "tier", "background");
	/* A later display cycle does not count. */
	display_to("asleep.later.off", "off");
	expect_ctx("asleep.later.cycle", p, "tier", "background");
	display_to("asleep.later.on", "on");

	/* Android moved the app before the panel reported. */
	q = sleeper(10042);
	cpuset_move("top-app", q);
	cpuset_move("background", q);
	check("asleep.slack.unmarked",
	      stat_of(CTX_STATS, "top_leave_asleep") == marked + 1, NULL);
	display_to("asleep.slack.off", "off");
	ctl("advance " RECENT_SKIP);
	expect_ctx("asleep.slack.recent", q, "tier", "recent");
	display_to("asleep.slack.on", "on");
	expect_ctx("asleep.slack.woken", q, "tier", "recent");
	ctl("advance " RECENT_SKIP);
	expect_ctx("asleep.slack.expired", q, "tier", "background");

	/*
	 * After the wake, another off in the 300 s keeps that window, also
	 * when the leave itself is more than 300 s ago.
	 */
	r = sleeper(10043);
	cpuset_move("top-app", r);
	cpuset_move("background", r);
	display_to("asleep.again.off", "off");
	ctl("advance 100000");
	display_to("asleep.again.on", "on");
	ctl("advance 10000");
	display_to("asleep.again.off2", "off");
	ctl("advance 280000");
	expect_ctx("asleep.again.recent", r, "tier", "recent");
	ctl("advance 11000");
	expect_ctx("asleep.again.expired", r, "tier", "background");
	display_to("asleep.again.on2", "on");
	reap(r);

	/*
	 * Off only before the debounce: the leave counts once the stable
	 * value follows, here 5 s later on the core/ctx clock.
	 */
	wr(SETTLE, "1000");
	r = sleeper(10044);
	cpuset_move("top-app", r);
	ctl("display off");
	cpuset_move("background", r);
	ctl("advance 5000");
	expect_poll("asleep.raw.off", STATE "display/value", "off");
	nap(100);
	check("asleep.raw.unmarked",
	      stat_of(CTX_STATS, "top_leave_asleep") == marked + 1, NULL);
	ctl("advance " RECENT_SKIP);
	expect_ctx("asleep.raw.recent", r, "tier", "recent");
	wr(SETTLE, "0");
	display_to("asleep.raw.on", "on");
	expect_ctx("asleep.raw.woken", r, "tier", "recent");
	reap(r);

	/* A raw off that goes back before the debounce is not one. */
	wr(SETTLE, "1000");
	r = sleeper(10045);
	cpuset_move("top-app", r);
	ctl("display off");
	cpuset_move("background", r);
	ctl("display on");
	nap(1500);
	expect_now("asleep.flicker.stable", STATE "display/value", "on");
	wr(SETTLE, "0");
	ctl("advance " RECENT_SKIP);
	display_to("asleep.flicker.off", "off");
	expect_ctx("asleep.flicker.later", r, "tier", "background");
	display_to("asleep.flicker.on", "on");
	expect_ctx("asleep.flicker.woken", r, "tier", "background");
	reap(r);

	/* A leave well before the display went off is not one. */
	cpuset_move("top-app", p);
	cpuset_move("background", p);
	ctl("advance 4000");
	display_to("asleep.early.off", "off");
	ctl("advance " RECENT_SKIP);
	expect_ctx("asleep.early.leave", p, "tier", "background");

	/* With the display unknown only the 300 s rule holds. */
	cpuset_move("top-app", p);
	cpuset_move("background", p);
	check("asleep.unknown.marked",
	      stat_of(CTX_STATS, "top_leave_asleep") == marked + 2, NULL);
	display_to("asleep.unknown", "unknown");
	expect_ctx("asleep.unknown.recent", p, "tier", "recent");
	ctl("advance " RECENT_SKIP);
	expect_ctx("asleep.unknown.expired", p, "tier", "background");

	reap(p);
	reap(q);
	wr(SETTLE, "500");
}

static void section_freeze(void)
{
	struct buf pgroup, path;
	long resolved, skipped, unresolved;
	struct app app;
	int waited;

	check("freeze.cpuset", cpuset_setup(), NULL);
	cgroup2_setup();
	check("freeze.app", !app_start(&app, 10001), NULL);
	cpuset_move("top-app", app.pid);
	expect_ctx("freeze.app.top", app.pid, "group", "top_app");
	cpuset_move("background", app.pid);
	expect_ctx("freeze.app.left", app.pid, "group", "background");

	mkdir(CGROUP2 "/uid_10001", 0755);
	b_new(&pgroup, "uid_10001/pid_");
	b_u(&pgroup, app.pid);
	b_new(&path, CGROUP2 "/");
	b_s(&path, pgroup.text);
	mkdir(path.text, 0755);
	check("freeze.move", !move_to(CGROUP2, pgroup.text, app.pid), NULL);

	resolved = stat_of(CTX_STATS, "frozen_resolved");
	check("freeze.write", !cg_freeze(pgroup.text, "1"), NULL);
	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (ctx_num(app.pid, "frozen_ms"))
			break;
		nap(POLL_MS);
	}
	check("freeze.frozen_ms", waited <= POLL_LIMIT_MS, NULL);
	check("freeze.resolved",
	      stat_of(CTX_STATS, "frozen_resolved") == resolved + 1, NULL);
	expect_ctx("freeze.live", app.pid, "frozen", "1");
	ctl("advance " RECENT_SKIP);
	expect_ctx("freeze.tier", app.pid, "tier", "frozen");
	cg_freeze(pgroup.text, "0");
	expect_ctx("freeze.thawed", app.pid, "frozen_ms", "0");
	expect_ctx("freeze.thawed.tier", app.pid, "tier", "background");

	resolved = stat_of(CTX_STATS, "frozen_resolved");
	skipped = stat_of(CTX_STATS, "frozen_skipped");
	unresolved = stat_of(CTX_STATS, "frozen_unresolved");
	cg_freeze("uid_10001", "1");
	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (ctx_num(app.pid, "frozen_ms"))
			break;
		nap(POLL_MS);
	}
	/* Both notifications have come; then give a third one time. */
	poll_stat_above(CTX_STATS, "frozen_skipped", skipped);
	nap(100);
	check("freeze.parent.resolved",
	      stat_of(CTX_STATS, "frozen_resolved") == resolved + 1, NULL);
	check("freeze.parent.skipped",
	      stat_of(CTX_STATS, "frozen_skipped") == skipped + 1, NULL);
	check("freeze.parent.unresolved",
	      stat_of(CTX_STATS, "frozen_unresolved") == unresolved, NULL);
	cg_freeze("uid_10001", "0");
	expect_ctx("freeze.parent.thawed", app.pid, "frozen_ms", "0");

	mkdir(CGROUP2 "/pid_999999", 0755);
	mkdir(CGROUP2 "/other", 0755);
	unresolved = stat_of(CTX_STATS, "frozen_unresolved");
	skipped = stat_of(CTX_STATS, "frozen_skipped");
	cg_freeze("pid_999999", "1");
	check("freeze.missing",
	      poll_stat_above(CTX_STATS, "frozen_unresolved", unresolved),
	      NULL);
	cg_freeze("other", "1");
	check("freeze.other",
	      poll_stat_above(CTX_STATS, "frozen_skipped", skipped), NULL);
	check("freeze.nobody", ctx_num(app.pid, "frozen_ms") == 0, NULL);
	cg_freeze("pid_999999", "0");
	cg_freeze("other", "0");
	expect_ctx("freeze.kthread", 2, "frozen", "0");

	app_stop(&app);
	nap(100);
	rmdir(path.text);
	rmdir(CGROUP2 "/uid_10001");
	rmdir(CGROUP2 "/pid_999999");
	rmdir(CGROUP2 "/other");
}

static int contains(const char *s, const char *needle)
{
	unsigned long n = strlen(needle);

	for (; *s; s++)
		if (!strncmp(s, needle, n))
			return 1;
	return 0;
}

/* Reads the trace buffer into big; returns whether needle occurs. */
static int trace_has(const char *needle)
{
	long fd = my_syscall4(__NR_openat, AT_FDCWD, TRACING "/trace",
			      O_RDONLY | O_CLOEXEC, 0);
	long len = 0, n, keep = strlen(needle);
	int found = 0;

	if (fd < 0)
		return 0;
	/* Scan in chunks, keeping a needle-sized overlap. */
	while ((n = read(fd, big + len, sizeof(big) - 1 - len)) > 0) {
		len += n;
		big[len] = 0;
		if (contains(big, needle)) {
			found = 1;
			break;
		}
		if (len > keep) {
			memmove(big, big + len - keep, keep);
			len = keep;
		}
	}
	close(fd);
	return found;
}

static void section_trace(void)
{
	static const char *const enables[] = {
		TRACING "/events/lunar/lunar_state_change/enable",
		TRACING "/events/lunar/lunar_ctx_change/enable",
	};
	struct buf needle;
	unsigned int i;
	int pid;

	mkdir(TRACING, 0755);
	if (stat(TRACING "/trace", &(struct stat){}))
		mount("tracefs", TRACING, "tracefs", 0, 0);
	check("trace.cpuset", cpuset_setup(), NULL);
	for (i = 0; i < ARRAY_SIZE(enables); i++)
		check(i ? "trace.enable.ctx" : "trace.enable.state",
		      !wr(enables[i], "1"), enables[i]);
	truncate_file(TRACING "/trace");

	wr(SETTLE, "0");
	ctl("display on");
	expect_poll("trace.display", STATE "display/value", "on");
	check("trace.state.raw",
	      trace_has("stable=0 value=3 prev=0 source=test"), NULL);
	check("trace.state.stable",
	      trace_has("stable=1 value=3 prev=0 source=test"), NULL);
	pid = sleeper(10001);
	cpuset_move("top-app", pid);
	expect_ctx("trace.top", pid, "group", "top_app");
	b_new(&needle, "lunar_ctx_change: pid=");
	b_u(&needle, pid);
	b_s(&needle, " tgid=");
	b_u(&needle, pid);
	b_s(&needle, " kind=3 old=0 new=");
	check("trace.ctx.enter", trace_has(needle.text), needle.text);
	b_new(&needle, "lunar_ctx_change: pid=");
	b_u(&needle, pid);
	b_s(&needle, " tgid=");
	b_u(&needle, pid);
	b_s(&needle, " kind=1 old=");
	check("trace.ctx.group", trace_has(needle.text), needle.text);

	for (i = 0; i < ARRAY_SIZE(enables); i++)
		wr(enables[i], "0");
	truncate_file(TRACING "/trace");
	ctl("display unknown");
	expect_poll("trace.off.display", STATE "display/value", "unknown");
	cpuset_move("background", pid);
	expect_ctx("trace.off.moved", pid, "group", "background");
	check("trace.off.state", !trace_has("lunar_state_change:"), NULL);
	check("trace.off.ctx", !trace_has("lunar_ctx_change:"), NULL);
	reap(pid);
	wr(SETTLE, "500");
}

/* Masks: test (30) over test_low (0) on display, settle_ms 0 unless set. */
static void section_mask(void)
{
	long mc, raw;

	wr(SETTLE, "0");
	ctl("low add");
	ctl("low doze");
	ctl("provider add");
	ctl("display on");
	expect_poll("mask.start", STATE "display/value", "on");
	expect_now("mask.start.source", STATE "display/source", "test");
	expect_now("mask.start.providers", STATE "display/providers",
		   "test_low 0 2 0\ntest 30 3 0");

	mc = stat_of(STATE_STATS, "mask_changes");
	check("mask.7.write", !wr(DISPLAY_MASK, "7"), NULL);
	expect_poll("mask.7.value", STATE "display/value", "doze");
	expect_now("mask.7.source", STATE "display/source", "test_low");
	check("mask.7.changes", stat_of(STATE_STATS, "mask_changes") == mc + 1,
	      NULL);
	expect_now("mask.7.providers", STATE "display/providers",
		   "test_low 0 2 0\ntest 30 3 1");

	/* A masked provider's report is kept but not chosen. */
	raw = stat_of(STATE_STATS, "raw_changes");
	ctl("display off");
	nap(200);
	expect_now("mask.masked.value", STATE "display/value", "doze");
	expect_now("mask.masked.providers", STATE "display/providers",
		   "test_low 0 2 0\ntest 30 1 1");
	check("mask.masked.raw", stat_of(STATE_STATS, "raw_changes") == raw,
	      NULL);

	check("mask.0.write", !wr(DISPLAY_MASK, "0"), NULL);
	expect_poll("mask.0.value", STATE "display/value", "unknown");
	expect_now("mask.0.source", STATE "display/source", "none");
	mc = stat_of(STATE_STATS, "mask_changes");
	check("mask.0.again", !wr(DISPLAY_MASK, "0"), NULL);
	check("mask.0.again.changes",
	      stat_of(STATE_STATS, "mask_changes") == mc, NULL);
	expect_now("mask.0.read", DISPLAY_MASK, "0");
	check("mask.15.write", !wr(DISPLAY_MASK, "15"), NULL);
	expect_poll("mask.15.value", STATE "display/value", "off");
	expect_now("mask.15.source", STATE "display/source", "test");

	/* A mask write is debounced like a report. */
	check("mask.settle.3000", !wr(SETTLE, "3000"), NULL);
	check("mask.settle.write", !wr(DISPLAY_MASK, "7"), NULL);
	nap(500);
	expect_now("mask.settle.early", STATE "display/value", "off");
	expect_poll("mask.settle.late", STATE "display/value", "doze");
	wr(SETTLE, "0");
	wr(DISPLAY_MASK, "15");
	expect_poll("mask.settle.back", STATE "display/value", "off");

	/* Items are independent: thermal has only the test provider (30). */
	ctl("thermal 2");
	expect_poll("mask.thermal.value", STATE "thermal/value", "2");
	check("mask.thermal.14", !wr(THERMAL_MASK, "14"), NULL);
	nap(200);
	expect_now("mask.thermal.14.value", STATE "thermal/value", "2");
	check("mask.thermal.7", !wr(THERMAL_MASK, "7"), NULL);
	expect_poll("mask.thermal.7.value", STATE "thermal/value", "unknown");
	expect_now("mask.thermal.7.source", STATE "thermal/source", "none");
	expect_now("mask.thermal.display", STATE "display/value", "off");
	expect_now("mask.thermal.display.source", STATE "display/source",
		   "test");
	expect_now("mask.thermal.display.mask", DISPLAY_MASK, "15");
	wr(THERMAL_MASK, "15");
	expect_poll("mask.thermal.back", STATE "thermal/value", "2");
	ctl("thermal unknown");
	expect_poll("mask.thermal.cleanup", STATE "thermal/value", "unknown");

	ctl("low del");
	ctl("display unknown");
	expect_poll("mask.cleanup", STATE "display/value", "unknown");
	wr(SETTLE, "500");
}

static long hint_cmd(int tid, const char *hint, const char *on)
{
	struct buf b;

	b_new(&b, "hint ");
	b_u(&b, tid);
	b_s(&b, " ");
	b_s(&b, hint);
	b_s(&b, " ");
	b_s(&b, on);
	return ctl(b.text);
}

/* P (uid 10001) in top-app; T1-T3 have plain names until T1 renames. */
static void section_hints(void)
{
	long calls, sets, clears, alls;
	struct buf needle;
	struct app app;
	int child;

	module_absent("hints");
	check("hints.cpuset", cpuset_setup(), NULL);
	check("hints.app", !app_start(&app, 10001), NULL);
	cpuset_move("top-app", app.pid);
	expect_ctx("hints.top", app.tid[1], "group", "top_app");
	check("hints.claim.scene", !ctl("claim scene"), NULL);
	check("hints.claim.keytask", !ctl("claim keytask"), NULL);
	check("hints.claim.busy", ctl("claim scene") == -EBUSY, NULL);

	expect_ctx("hints.t1.start", app.tid[1], "hints", "0");
	expect_ctx("hints.t1.start.render", app.tid[1], "render", "0");
	expect_ctx("hints.t1.start.tier", app.tid[1], "tier", "foreground");

	mkdir(TRACING, 0755);
	if (stat(TRACING "/trace", &(struct stat){}))
		mount("tracefs", TRACING, "tracefs", 0, 0);
	wr(TRACING "/events/lunar/lunar_ctx_change/enable", "1");
	truncate_file(TRACING "/trace");
	sets = stat_of(CTX_STATS, "hint_sets");
	check("hints.scene.on", !hint_cmd(app.tid[1], "scene", "on"), NULL);
	expect_ctx("hints.scene.on.hints", app.tid[1], "hints", "1");
	expect_ctx("hints.scene.on.render", app.tid[1], "render", "1");
	expect_ctx("hints.scene.on.tier", app.tid[1], "tier", "critical");
	check("hints.scene.on.sets",
	      stat_of(CTX_STATS, "hint_sets") == sets + 1, NULL);
	b_new(&needle, "lunar_ctx_change: pid=");
	b_u(&needle, app.tid[1]);
	b_s(&needle, " tgid=");
	b_u(&needle, app.pid);
	b_s(&needle, " kind=8 old=0 new=1 ");
	check("hints.scene.on.trace", trace_has(needle.text), needle.text);
	wr(TRACING "/events/lunar/lunar_ctx_change/enable", "0");
	truncate_file(TRACING "/trace");

	hint_cmd(app.tid[1], "keytask", "on");
	expect_ctx("hints.keytask.on", app.tid[1], "hints", "3");
	hint_cmd(app.tid[1], "scene", "off");
	expect_ctx("hints.scene.off", app.tid[1], "hints", "2");
	expect_ctx("hints.scene.off.tier", app.tid[1], "tier", "critical");
	calls = stat_of(CTX_STATS, "hint_calls");
	sets = stat_of(CTX_STATS, "hint_sets");
	hint_cmd(app.tid[1], "keytask", "on");
	check("hints.again.calls",
	      stat_of(CTX_STATS, "hint_calls") == calls + 1, NULL);
	check("hints.again.sets", stat_of(CTX_STATS, "hint_sets") == sets,
	      NULL);
	expect_ctx("hints.again.hints", app.tid[1], "hints", "2");

	/* attach and rename change only their own bits. */
	cpuset_move("foreground", app.pid);
	expect_ctx("hints.foreground", app.tid[1], "group", "foreground");
	expect_ctx("hints.foreground.hints", app.tid[1], "hints", "2");
	cpuset_move("top-app", app.pid);
	expect_ctx("hints.back", app.tid[1], "group", "top_app");
	expect_ctx("hints.back.hints", app.tid[1], "hints", "2");
	check("hints.rename", !app_cmd(&app, 'r'), NULL);
	expect_ctx("hints.rename.render", app.tid[1], "render", "1");
	expect_ctx("hints.rename.hints", app.tid[1], "hints", "2");

	/* Critical needs the top-app process. */
	cpuset_move("background", app.pid);
	expect_ctx("hints.background", app.tid[1], "group", "background");
	expect_ctx("hints.background.tier", app.tid[1], "tier", "recent");

	hint_cmd(app.tid[2], "scene", "on");
	hint_cmd(app.tid[3], "keytask", "on");
	expect_ctx("hints.t2", app.tid[2], "hints", "1");
	expect_ctx("hints.t3", app.tid[3], "hints", "2");
	clears = stat_of(CTX_STATS, "hint_clears");
	alls = stat_of(CTX_STATS, "hint_clear_alls");
	check("hints.release.scene", !ctl("release scene"), NULL);
	expect_ctx("hints.release.t2", app.tid[2], "hints", "0");
	expect_ctx("hints.release.t3", app.tid[3], "hints", "2");
	expect_ctx("hints.release.t1", app.tid[1], "hints", "2");
	check("hints.release.alls",
	      stat_of(CTX_STATS, "hint_clear_alls") == alls + 1, NULL);
	check("hints.release.clears",
	      stat_of(CTX_STATS, "hint_clears") == clears + 1, NULL);
	calls = stat_of(CTX_STATS, "hint_calls");
	hint_cmd(app.tid[2], "scene", "on");
	expect_ctx("hints.unclaimed", app.tid[2], "hints", "0");
	check("hints.unclaimed.calls",
	      stat_of(CTX_STATS, "hint_calls") == calls, NULL);

	/* Not inherited. */
	child = app_cmd(&app, 'F');
	check("hints.fork.start", child > 0, NULL);
	expect_ctx("hints.fork.parent", app.tid[1], "hints", "2");
	expect_ctx("hints.fork.child", child, "hints", "0");
	reap(child);

	check("hints.reclaim.scene", !ctl("claim scene"), NULL);
	check("hints.cleanup.scene", !ctl("release scene"), NULL);
	check("hints.cleanup.keytask", !ctl("release keytask"), NULL);
	expect_ctx("hints.cleanup.t1", app.tid[1], "hints", "0");
	expect_ctx("hints.cleanup.t3", app.tid[3], "hints", "0");
	app_stop(&app);
}

/* Boost accounting: a kernel thread of the fixture, the clock moved by the test hook. */

#define BOOST_STATS "/sys/kernel/lunar/core/boost/stats"
#define BOOST_CTL "/proc/lunar_coord_boost"
/* Real time that may pass between a grant and the read that closes it. */
#define BOOST_SLACK_US 3000000
/* rt reason: QS event 3 << 8 | RT priority 50. */
#define BOOST_RT "grant rt 818"

static const char *const boost_names[] = {
	"grant_calls",	     "drop_calls",	  "regrants",
	"drops_unheld",	     "calls_after_exit",  "exits_boosted",
	"clear_alls",	     "flushes",		  "boosted_us",
	"stacked_us",	     "mvp_grants",	  "mvp_us",
	"mvp_stacked_us",    "vip_grants",	  "vip_us",
	"vip_stacked_us",    "rt_grants",	  "rt_us",
	"rt_stacked_us",     "mvp_vip_us",	  "mvp_rt_us",
	"vip_rt_us",	     "mvp_vip_rt_us",	  "rt_reconciled",
	"global_boosted_us", "global_stacked_us", "sched_boost_grants",
	"sched_boost_us",    "input_grants",	  "input_us",
	"powersave_grants",  "powersave_us",	  "game_floor_grants",
	"game_floor_us",     "call_ns",		  "call_timed",
	"flush_ns",	     "flush_timed",	  "exit_ns",
	"exit_timed",
};

/* All counters from one read, which also flushes the open periods. */
struct boost_snap {
	long v[ARRAY_SIZE(boost_names)];
};

static void boost_read(struct boost_snap *snap)
{
	char value[32];
	unsigned int i;
	long ret = rd(BOOST_STATS, big, sizeof(big));

	for (i = 0; i < ARRAY_SIZE(boost_names); i++)
		snap->v[i] = ret < 0 || field_in(big, boost_names[i], value,
						 sizeof(value)) < 0 ?
				     -1 :
				     (long)to_ul(value);
}

static long boost_delta(const struct boost_snap *a, const struct boost_snap *b,
			const char *name)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(boost_names); i++)
		if (!strcmp(boost_names[i], name))
			return b->v[i] < 0 || a->v[i] < 0 ? -1 :
							    b->v[i] - a->v[i];
	return -1;
}

static void boost_detail(struct buf *b, const char *name, long d)
{
	b_new(b, name);
	b_s(b, d < 0 ? " -" : " ");
	b_u(b, d < 0 ? -d : d);
}

/* The counter grew by exactly want since a. */
static void expect_delta(const char *label, const struct boost_snap *a,
			 const struct boost_snap *b, const char *name,
			 long want)
{
	long d = boost_delta(a, b, name);
	struct buf detail;

	boost_detail(&detail, name, d);
	check(label, d == want, detail.text);
}

/*
 * The counter grew by at least want: counters that the MVP traffic of a
 * built-in WALT also moves.
 */
static void expect_grew(const char *label, const struct boost_snap *a,
			const struct boost_snap *b, const char *name, long want)
{
	long d = boost_delta(a, b, name);
	struct buf detail;

	boost_detail(&detail, name, d);
	check(label, d >= want, detail.text);
}

/* A held time: the clock moved by us, plus the real time of the commands. */
static void expect_span(const char *label, const struct boost_snap *a,
			const struct boost_snap *b, const char *name, long us)
{
	long d = boost_delta(a, b, name);
	struct buf detail;

	boost_detail(&detail, name, d);
	check(label, d >= us && d <= us + BOOST_SLACK_US, detail.text);
}

static long bctl(const char *cmd)
{
	long ret = wr(BOOST_CTL, cmd);

	if (ret)
		printf("COORD note: boost command '%s' returned %ld\n", cmd,
		       ret);
	return ret;
}

static long boost_num(const char *name)
{
	char value[32];

	if (rd(BOOST_CTL, big, sizeof(big)) < 0 ||
	    field_in(big, name, value, sizeof(value)) < 0)
		return -1;
	return to_ul(value);
}

static void expect_boost(const char *label, const char *name, long mask,
			 long want)
{
	long v = boost_num(name);
	struct buf detail;

	boost_detail(&detail, name, v);
	check(label, v >= 0 && (v & mask) == want, detail.text);
}

/* The names of the stats file, in the documented order. */
static int boost_names_in_order(struct buf *bad)
{
	const char *p = big;
	unsigned int i = 0;

	b_new(bad, "");
	if (rd(BOOST_STATS, big, sizeof(big)) <= 0)
		return 0;
	while (*p) {
		unsigned long n = 0;

		while (p[n] && p[n] != ' ' && p[n] != '\n')
			n++;
		if (i >= ARRAY_SIZE(boost_names) ||
		    strlen(boost_names[i]) != n ||
		    strncmp(p, boost_names[i], n)) {
			b_u(bad, i);
			return 0;
		}
		i++;
		while (*p && *p != '\n')
			p++;
		if (*p)
			p++;
	}
	b_u(bad, i);
	return i == ARRAY_SIZE(boost_names);
}

static void boost_needle(struct buf *b, const char *event, long tid,
			 const char *rest)
{
	b_new(b, event);
	b_s(b, ": global=0 pid=");
	b_u(b, tid);
	b_s(b, " tgid=");
	b_u(b, tid);
	b_s(b, rest);
}

static void section_boost(void)
{
	static const char *const enables[] = {
		TRACING "/events/lunar/lunar_boost_grant/enable",
		TRACING "/events/lunar/lunar_boost_drop/enable",
	};
	struct boost_snap a, b;
	struct buf needle;
	struct stat st;
	unsigned int i;
	long tid;

	check("boost.mode",
	      !stat(BOOST_STATS, &st) && (st.st_mode & 0777) == 0400,
	      BOOST_STATS);
	check("boost.format", stats_well_formed(BOOST_STATS), BOOST_STATS);
	check("boost.names", boost_names_in_order(&needle), needle.text);
	check("boost.start", !bctl("start"), NULL);
	tid = boost_num("tid");
	check("boost.tid", tid > 0, NULL);
	check("boost.fifo", !bctl("fifo 1"), NULL);
	expect_boost("boost.start.kinds", "kinds", -1, 0);

	mkdir(TRACING, 0755);
	if (stat(TRACING "/trace", &(struct stat){}))
		mount("tracefs", TRACING, "tracefs", 0, 0);
	for (i = 0; i < ARRAY_SIZE(enables); i++)
		check(i ? "boost.trace.drop" : "boost.trace.grant",
		      !wr(enables[i], "1"), enables[i]);
	truncate_file(TRACING "/trace");

	/* A grant, held across a read: the read closes the open period. */
	boost_read(&a);
	check("boost.grant", !bctl("grant vip 5"), NULL);
	expect_boost("boost.grant.kinds", "kinds", -1, 2);
	bctl("advance 1000000");
	boost_read(&b);
	expect_grew("boost.grant.calls", &a, &b, "grant_calls", 1);
	expect_delta("boost.grant.vip_grants", &a, &b, "vip_grants", 1);
	expect_span("boost.grant.vip_us", &a, &b, "vip_us", 1000000);
	expect_grew("boost.grant.boosted_us", &a, &b, "boosted_us", 1000000);
	expect_grew("boost.grant.flushes", &a, &b, "flushes", 1);
	boost_needle(&needle, "lunar_boost_grant", tid,
		     " kind=1 reason=5 old=0 new=2 comm=lunar_coord_bst");
	check("boost.grant.trace", trace_has(needle.text), needle.text);

	/* A grant of a held kind records the new reason only. */
	a = b;
	check("boost.regrant", !bctl("grant vip 30"), NULL);
	boost_read(&b);
	expect_grew("boost.regrant.regrants", &a, &b, "regrants", 1);
	expect_delta("boost.regrant.vip_grants", &a, &b, "vip_grants", 0);
	expect_boost("boost.regrant.kinds", "kinds", -1, 2);
	boost_needle(&needle, "lunar_boost_grant", tid,
		     " kind=1 reason=30 old=2 new=2 ");
	check("boost.regrant.trace", trace_has(needle.text), needle.text);

	/* Two kinds stacked; the thread is SCHED_FIFO, so rt stays. */
	a = b;
	check("boost.stack", !bctl(BOOST_RT), NULL);
	expect_boost("boost.stack.kinds", "kinds", -1, 6);
	bctl("advance 2000000");
	boost_read(&b);
	expect_delta("boost.stack.rt_grants", &a, &b, "rt_grants", 1);
	expect_span("boost.stack.vip_rt_us", &a, &b, "vip_rt_us", 2000000);
	expect_span("boost.stack.vip_stacked_us", &a, &b, "vip_stacked_us",
		    2000000);
	expect_span("boost.stack.rt_stacked_us", &a, &b, "rt_stacked_us",
		    2000000);
	expect_span("boost.stack.rt_us", &a, &b, "rt_us", 2000000);
	expect_span("boost.stack.vip_us", &a, &b, "vip_us", 2000000);
	expect_grew("boost.stack.stacked_us", &a, &b, "stacked_us", 2000000);
	expect_delta("boost.stack.rt_reconciled", &a, &b, "rt_reconciled", 0);
	check("boost.stack.le_boosted",
	      boost_delta(&a, &b, "stacked_us") <=
		      boost_delta(&a, &b, "boosted_us"),
	      NULL);

	/* A drop, then a drop of the kind no longer held. */
	check("boost.drop", !bctl("drop vip"), NULL);
	expect_boost("boost.drop.kinds", "kinds", -1, 4);
	boost_needle(&needle, "lunar_boost_drop", tid,
		     " kind=1 old=6 new=4 comm=lunar_coord_bst");
	check("boost.drop.trace", trace_has(needle.text), needle.text);
	boost_read(&a);
	check("boost.unheld", !bctl("drop vip"), NULL);
	boost_read(&b);
	expect_grew("boost.unheld.drops_unheld", &a, &b, "drops_unheld", 1);
	expect_grew("boost.unheld.drop_calls", &a, &b, "drop_calls", 1);
	expect_boost("boost.unheld.kinds", "kinds", -1, 4);

	/* rt reverted behind the source's back: the next read drops it. */
	a = b;
	bctl("fifo 0");
	boost_read(&b);
	expect_delta("boost.reconcile.flush", &a, &b, "rt_reconciled", 1);
	expect_boost("boost.reconcile.flush.kinds", "kinds", -1, 0);
	boost_needle(&needle, "lunar_boost_drop", tid, " kind=2 old=4 new=0 ");
	check("boost.reconcile.flush.trace", trace_has(needle.text),
	      needle.text);

	/* ... and so does an mvp grant, before any read. */
	bctl("fifo 1");
	bctl(BOOST_RT);
	boost_read(&a);
	bctl("fifo 0");
	check("boost.reconcile.mvp", !bctl("grant mvp 2"), NULL);
	expect_boost("boost.reconcile.mvp.kinds", "kinds", -1, 1);
	boost_read(&b);
	expect_delta("boost.reconcile.mvp.count", &a, &b, "rt_reconciled", 1);
	expect_grew("boost.reconcile.mvp.grants", &a, &b, "mvp_grants", 1);
	bctl("drop mvp");
	expect_boost("boost.reconcile.mvp.dropped", "kinds", -1, 0);

	/* Two global boosts stacked. */
	boost_read(&a);
	check("boost.global.grant", !bctl("ggrant powersave 1"), NULL);
	bctl("ggrant game_floor 1800000");
	expect_boost("boost.global.globals", "globals", 12, 12);
	bctl("advance 3000000");
	boost_read(&b);
	expect_delta("boost.global.powersave_grants", &a, &b,
		     "powersave_grants", 1);
	expect_delta("boost.global.game_floor_grants", &a, &b,
		     "game_floor_grants", 1);
	expect_span("boost.global.powersave_us", &a, &b, "powersave_us",
		    3000000);
	expect_span("boost.global.game_floor_us", &a, &b, "game_floor_us",
		    3000000);
	expect_span("boost.global.stacked_us", &a, &b, "global_stacked_us",
		    3000000);
	expect_grew("boost.global.boosted_us", &a, &b, "global_boosted_us",
		    3000000);
	check("boost.global.trace.grant",
	      trace_has(
		      "lunar_boost_grant: global=1 pid=-1 tgid=-1 kind=2 reason=1 old="),
	      NULL);
	a = b;
	bctl("ggrant game_floor 2000000");
	bctl("gdrop powersave");
	bctl("gdrop game_floor");
	expect_boost("boost.global.dropped", "globals", 12, 0);
	bctl("gdrop game_floor");
	boost_read(&b);
	expect_grew("boost.global.regrants", &a, &b, "regrants", 1);
	expect_delta("boost.global.game_floor_grants.again", &a, &b,
		     "game_floor_grants", 0);
	expect_grew("boost.global.drops_unheld", &a, &b, "drops_unheld", 1);
	check("boost.global.trace.drop",
	      trace_has(
		      "lunar_boost_drop: global=1 pid=-1 tgid=-1 kind=3 old="),
	      NULL);

	/* Clear-all drops the kind everywhere; not counted as a call. */
	bctl("fifo 1");
	bctl(BOOST_RT);
	expect_boost("boost.clear.held", "kinds", -1, 4);
	boost_read(&a);
	check("boost.clear", !bctl("clear rt"), NULL);
	expect_boost("boost.clear.kinds", "kinds", -1, 0);
	boost_read(&b);
	expect_delta("boost.clear.clear_alls", &a, &b, "clear_alls", 1);
	expect_delta("boost.clear.rt_reconciled", &a, &b, "rt_reconciled", 0);

	for (i = 0; i < ARRAY_SIZE(enables); i++)
		wr(enables[i], "0");
	truncate_file(TRACING "/trace");

	/* Timing pairs grow only while overhead timing is on. */
	wr(OVERHEAD, "1");
	boost_read(&a);
	bctl("grant vip 1");
	bctl("drop vip");
	boost_read(&b);
	wr(OVERHEAD, "0");
	expect_grew("boost.overhead.call", &a, &b, "call_timed", 2);
	expect_grew("boost.overhead.flush", &a, &b, "flush_timed", 1);

	/* Exit closes the last period; later calls change nothing. */
	bctl("grant vip 5");
	boost_read(&a);
	check("boost.exit", !bctl("exit"), NULL);
	boost_read(&b);
	expect_grew("boost.exit.boosted", &a, &b, "exits_boosted", 1);
	expect_boost("boost.exit.kinds", "kinds", -1, 0);
	a = b;
	bctl("grant vip 5");
	bctl("drop vip");
	boost_read(&b);
	expect_grew("boost.exit.after", &a, &b, "calls_after_exit", 2);
	expect_delta("boost.exit.vip_grants", &a, &b, "vip_grants", 0);
	expect_boost("boost.exit.after.kinds", "kinds", -1, 0);
}

/*
 * The boost counters across the load and the unload of lunar_coord_mod: its
 * init grants and revokes a VIP boost and the game floor, and its Drop
 * clears the VIP kind. The kinds check of the module itself covers only
 * grant, revoke and kinds; these cover grant_global, revoke_global and
 * clear_all of the facade. Built-in WALT MVP traffic also moves drop_calls.
 */
static void expect_module_boost(const struct boost_snap *before,
				const struct boost_snap *unloaded)
{
	struct boost_snap later;

	expect_delta("module.boost.vip_grants", before, unloaded, "vip_grants",
		     1);
	expect_delta("module.boost.game_floor_grants", before, unloaded,
		     "game_floor_grants", 1);
	expect_grew("module.boost.drop_calls", before, unloaded, "drop_calls",
		    2);
	expect_delta("module.boost.clear_alls", before, unloaded, "clear_alls",
		     1);
	/* Without the global revoke the floor would still hold, and count. */
	nap(10);
	boost_read(&later);
	expect_delta("module.boost.game_floor_us", unloaded, &later,
		     "game_floor_us", 0);
}

static void section_module(const char *path)
{
	struct boost_snap before, unloaded;
	long fd, ret, subs, cevents, calls;
	int self = getpid();

	module_absent("module");
	boost_read(&before);
	subs = fixture_num("sub_category_count");
	cevents = fixture_num("c_category_events");
	fd = my_syscall4(__NR_openat, AT_FDCWD, path, O_RDONLY | O_CLOEXEC, 0);
	ret = fd < 0 ? fd : my_syscall3(__NR_finit_module, fd, "", 0);
	if (fd >= 0)
		close(fd);
	check("module.load", !ret, path);
	expect_ctx("module.hint.self", self, "hints", "1");
	check("module.hint.busy", ctl("claim scene") == -EBUSY, NULL);
	/* Only the source that holds the claim changes the bit. */
	calls = stat_of(CTX_STATS, "hint_calls");
	hint_cmd(self, "scene", "off");
	expect_ctx("module.hint.foreign", self, "hints", "1");
	check("module.hint.foreign.calls",
	      stat_of(CTX_STATS, "hint_calls") == calls, NULL);
	expect_poll("module.category", STATE "category/value", "game");
	expect_now("module.source", STATE "category/source", "coord_mod");
	check("module.notified", fixture_num("sub_category_count") == subs + 1,
	      NULL);
	check("module.c_notified",
	      fixture_num("c_category_events") == cevents + 1, NULL);
	check("module.stats",
	      stat_of("/sys/kernel/lunar/test/coord_mod/stats",
		      "notifications") >= 1,
	      NULL);
	check("module.stats.timed",
	      stat_of("/sys/kernel/lunar/test/coord_mod/stats", "load_timed") >=
		      0,
	      NULL);
	ret = my_syscall2(__NR_delete_module, "lunar_coord_mod", O_NONBLOCK);
	check("module.unload", !ret, NULL);
	boost_read(&unloaded);
	expect_module_boost(&before, &unloaded);
	expect_ctx("module.hint.cleared", self, "hints", "0");
	check("module.hint.claim", !ctl("claim scene"), NULL);
	check("module.hint.release", !ctl("release scene"), NULL);
	expect_poll("module.category.after", STATE "category/value", "unknown");
	expect_now("module.source.after", STATE "category/source", "none");
	expect_now("module.source.again", STATE "category/source", "none");
	check("module.stats.removed",
	      stat_of("/sys/kernel/lunar/test/coord_mod/stats",
		      "notifications") < 0,
	      NULL);
}

static const struct {
	const char *name;
	void (*run)(void);
} sections[] = {
	{ "nodes", section_nodes },	      { "overhead", section_overhead },
	{ "display", section_display },	      { "charging", section_charging },
	{ "groups", section_groups },	      { "newtask", section_newtask },
	{ "top_app", section_top_app },	      { "visible", section_visible },
	{ "asleep", section_asleep },	      { "freeze", section_freeze },
	{ "trace", section_trace },	      { "mask", section_mask },
	{ "hints", section_hints },	      { "boost", section_boost },
	{ "power_mode", section_power_mode },
};

int main(int argc, char **argv)
{
	const char *module = 0;
	int named = 0, i;
	unsigned int j;

	if (argc > 1 && !strcmp(argv[1], "sleep"))
		sleep_forever();
	for (i = 1; i < argc; i++) {
		if (starts(argv[i], "module="))
			module = argv[i] + 7;
		else if (starts(argv[i], "stress="))
			stress_moves = to_ul(argv[i] + 7);
		else
			named++;
	}
	for (j = 0; j < ARRAY_SIZE(sections); j++) {
		int run = !named;

		for (i = 1; i < argc; i++)
			if (!strcmp(argv[i], sections[j].name))
				run = 1;
		if (!run)
			continue;
		printf("COORD section %s\n", sections[j].name);
		sections[j].run();
	}
	if (module) {
		printf("COORD section module\n");
		section_module(module);
	}
	printf("COORD done checks=%u failures=%u\n", checks, failures);
	return failures ? 1 : 0;
}
