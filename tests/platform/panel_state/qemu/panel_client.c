// SPDX-License-Identifier: GPL-2.0
/*
 * QEMU client for platform/panel_state and its fixtures
 * tests/platform/panel_state (built in) and tests/platform/panel_notifier (two
 * modules the boot check leaves to this client). Static, no libc: build it
 * with tests/compare/lib/build-nolibc.sh and run it as root in the guest.
 *
 *   panel_client [notifier=PATH] [proprietary=PATH]
 *
 * PATH defaults to /lib/modules/panel_event_notifier.ko and
 * /lib/modules/lunar_test_panel_proprietary.ko. The steps build on each
 * other and run in order; the proprietary module is loaded last because it
 * taints the kernel. Counters are absolute values since boot: nothing else
 * makes the source look for panels in QEMU.
 *
 * Output: one "PANEL test <label> PASS|FAIL [detail]" line per check and a
 * last line "PANEL done checks=<n> failures=<n>". What changes is polled
 * every 10 ms for at most 5 s; what must stay is checked after 1 s.
 */
#include <asm/unistd.h>
#include <linux/fcntl.h>

#define ARRAY_SIZE(array) (sizeof(array) / sizeof((array)[0]))

#define STATS "/sys/kernel/lunar/display/panel_state/stats"
#define DISPLAY "/sys/kernel/lunar/core/state/display/"
#define OVERHEAD "/proc/sys/lunar/core/stats/overhead"
#define SETTLE "/proc/sys/lunar/core/state/display/settle_ms"
#define FIXTURE "/proc/lunar_panel_state_test"
#define NOTIFIER "/proc/lunar_test_panel_notifier"
#define PROVIDER "/sys/module/panel_event_notifier"
#define PROPRIETARY "/sys/module/lunar_test_panel_proprietary"
#define TRACING "/sys/kernel/tracing"
#define STATE_EVENT TRACING "/events/lunar/lunar_state_change/enable"

#define SYSLOG_ACTION_READ_ALL 3
#define TAINT_PROPRIETARY_BIT 0x1UL
/* Loading a module that was not built in the kernel tree. */
#define TAINT_OOT_BIT 0x1000UL

#define POLL_MS 10
#define POLL_LIMIT_MS 5000
#define STAY_MS 1000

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

/* Copies s into out, a buffer of size bytes, cut short if it must. */
static void set_text(char *out, unsigned long size, const char *s)
{
	unsigned long i;

	for (i = 0; i + 1 < size && s[i]; i++)
		out[i] = s[i];
	out[i] = 0;
}

static void check(const char *label, int ok, const char *detail)
{
	checks++;
	if (ok) {
		printf("PANEL test %s PASS\n", label);
		return;
	}
	failures++;
	printf("PANEL test %s FAIL %s\n", label, detail ? detail : "");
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

static int exists(const char *path)
{
	struct stat st;

	return !stat(path, &st);
}

static unsigned long to_ul(const char *s)
{
	unsigned long v = 0;

	while (*s >= '0' && *s <= '9')
		v = v * 10 + (*s++ - '0');
	return v;
}

/* Copies the rest of the first line that starts with prefix; -1: none. */
static long line_after(const char *text, const char *prefix, char *out,
		       unsigned long size)
{
	unsigned long n = strlen(prefix), i;
	const char *line = text;

	while (*line) {
		if (!strncmp(line, prefix, n)) {
			line += n;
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

static char big[65536];

/* The value of "name value" in a file, or -1 when missing. */
static long num_in(const char *path, const char *name)
{
	struct buf prefix;
	char value[32];

	b_new(&prefix, name);
	b_s(&prefix, " ");
	if (rd(path, big, sizeof(big)) < 0 ||
	    line_after(big, prefix.text, value, sizeof(value)) < 0)
		return -1;
	return to_ul(value);
}

static long stat_of(const char *name)
{
	return num_in(STATS, name);
}

static long module_refs(const char *module_dir)
{
	struct buf path;
	char value[32];

	b_new(&path, module_dir);
	b_s(&path, "/refcnt");
	if (rd(path.text, value, sizeof(value)) <= 0)
		return -1;
	return to_ul(value);
}

/* The rest of the fixture line "<name> ...", or "(none)". */
static void fixture_field(const char *name, char *out, unsigned long size)
{
	struct buf prefix;

	b_new(&prefix, name);
	b_s(&prefix, " ");
	if (rd(FIXTURE, big, sizeof(big)) < 0 ||
	    line_after(big, prefix.text, out, size) < 0)
		set_text(out, size, "(none)");
}

/* Slot line "<used> <tag> <calls> <regs>" of the fake provider. */
static void slot_line(unsigned int client, char *out, unsigned long size)
{
	struct buf prefix;

	b_new(&prefix, "slot ");
	b_u(&prefix, client);
	b_s(&prefix, " ");
	if (rd(NOTIFIER, big, sizeof(big)) < 0 ||
	    line_after(big, prefix.text, out, size) < 0)
		set_text(out, size, "(none)");
}

/* The last number of a space-separated line. */
static unsigned long last_num(const char *line)
{
	const char *p = line, *last = line;

	for (; *p; p++)
		if (*p == ' ')
			last = p + 1;
	return to_ul(last);
}

/* Kernel log */

static char klog[1 << 20];

static long klog_read(void)
{
	long len = my_syscall3(__NR_syslog, SYSLOG_ACTION_READ_ALL, klog,
			       sizeof(klog) - 1);

	klog[len > 0 ? len : 0] = 0;
	return len;
}

/* Occurrences of needle in the kernel log. */
static unsigned long klog_count(const char *needle)
{
	unsigned long n = strlen(needle), count = 0;
	const char *s;

	klog_read();
	for (s = klog; *s; s++) {
		if (!strncmp(s, needle, n)) {
			count++;
			s += n - 1;
		}
	}
	return count;
}

/* Polling */

static int poll_file(const char *path, const char *expect, char *seen,
		     unsigned long size)
{
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		if (rd(path, seen, size) >= 0 && !strcmp(seen, expect))
			return 1;
		nap(POLL_MS);
	}
	return 0;
}

static void expect_poll(const char *label, const char *path, const char *expect)
{
	char seen[256];

	check(label, poll_file(path, expect, seen, sizeof(seen)), seen);
}

static void expect_now(const char *label, const char *path, const char *expect)
{
	char seen[256];

	if (rd(path, seen, sizeof(seen)) < 0)
		set_text(seen, sizeof(seen), "(unreadable)");
	check(label, !strcmp(seen, expect), seen);
}

static void expect_stays(const char *label, const char *path,
			 const char *expect)
{
	nap(STAY_MS);
	expect_now(label, path, expect);
}

static void stat_detail(struct buf *b, const char *name, long value)
{
	b_new(b, name);
	b_s(b, "=");
	if (value < 0)
		b_s(b, "(missing)");
	else
		b_u(b, value);
}

static void expect_stat(const char *label, const char *name, long expect)
{
	long value = -1;
	struct buf detail;
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		value = stat_of(name);
		if (value == expect)
			break;
		nap(POLL_MS);
	}
	stat_detail(&detail, name, value);
	check(label, value == expect, detail.text);
}

static void expect_stat_now(const char *label, const char *name, long expect)
{
	long value = stat_of(name);
	struct buf detail;

	stat_detail(&detail, name, value);
	check(label, value == expect, detail.text);
}

/* Polls until the counter reaches min or more. */
static void expect_stat_min(const char *label, const char *name, long min)
{
	long value = -1;
	struct buf detail;
	int waited;

	for (waited = 0; waited <= POLL_LIMIT_MS; waited += POLL_MS) {
		value = stat_of(name);
		if (value >= min)
			break;
		nap(POLL_MS);
	}
	stat_detail(&detail, name, value);
	check(label, value >= min, detail.text);
}

static void expect_stat_stays(const char *label, const char *name, long expect)
{
	nap(STAY_MS);
	expect_stat_now(label, name, expect);
}

static void expect_klog(const char *label, const char *needle,
			unsigned long expect)
{
	unsigned long count = klog_count(needle);
	struct buf detail;

	b_new(&detail, "count=");
	b_u(&detail, count);
	b_s(&detail, " of '");
	b_s(&detail, needle);
	b_s(&detail, "'");
	check(label, count == expect, detail.text);
}

/* Fixtures */

static long ctl_to(const char *path, const char *cmd)
{
	long ret = wr(path, cmd);

	if (ret)
		printf("PANEL note: command '%s' returned %ld\n", cmd, ret);
	return ret;
}

static long ctl(const char *cmd)
{
	return ctl_to(FIXTURE, cmd);
}

static long notifier(const char *cmd)
{
	return ctl_to(NOTIFIER, cmd);
}

static char node_d[64], node_p1[64], node_p2[64];

/* "clients <p> <s> <P1> <P2>" with the fixture's panel nodes. */
static long clients(const char *head)
{
	struct buf cmd;

	b_new(&cmd, head);
	b_s(&cmd, " ");
	b_s(&cmd, node_p1);
	b_s(&cmd, " ");
	b_s(&cmd, node_p2);
	return ctl(cmd.text);
}

/* "legacy <name>" or "plain <name>"; returns <kind>_last. */
static long lookup(const char *kind, const char *name)
{
	struct buf cmd, field;
	char value[64];

	b_new(&cmd, kind);
	b_s(&cmd, " ");
	b_s(&cmd, name);
	ctl(cmd.text);
	b_new(&field, kind);
	b_s(&field, "_last");
	fixture_field(field.text, value, sizeof(value));
	return value[0] == '(' ? -1 : (long)to_ul(value);
}

static void lookup_refcnt(const char *kind, char *out, unsigned long size)
{
	struct buf field;

	b_new(&field, kind);
	b_s(&field, "_refcnt");
	fixture_field(field.text, out, size);
}

static long load(const char *path, const char *params)
{
	long fd = my_syscall4(__NR_openat, AT_FDCWD, path, O_RDONLY | O_CLOEXEC,
			      0);
	long ret;

	if (fd < 0)
		return fd;
	ret = my_syscall3(__NR_finit_module, fd, params, 0);
	my_syscall1(__NR_close, fd);
	return ret;
}

static void fire(const char *args)
{
	struct buf cmd;

	b_new(&cmd, "trigger ");
	b_s(&cmd, args);
	notifier(cmd.text);
}

/* Steps */

static const char *const stat_names[] = {
	"scans",	   "provider_waits",  "provider_live", "display_bound",
	"panel_absent",	   "panel_ambiguous", "register_ok",   "register_busy",
	"register_errors", "reregisters",     "panel_lost",    "events",
	"early_ignored",   "type_ignored",    "stale_ignored", "reports",
	"event_ns",	   "event_timed",
};

/* Every line is ^[a-z0-9_]+ [0-9]+$ and the names are stat_names in order. */
static int stats_well_formed(void)
{
	const char *p = big;
	unsigned int lines = 0;

	if (rd(STATS, big, sizeof(big)) <= 0)
		return 0;
	while (*p) {
		const char *start = p;

		while ((*p >= 'a' && *p <= 'z') || (*p >= '0' && *p <= '9') ||
		       *p == '_')
			p++;
		if (lines >= ARRAY_SIZE(stat_names) ||
		    (unsigned long)(p - start) != strlen(stat_names[lines]) ||
		    strncmp(start, stat_names[lines], p - start))
			return 0;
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
	return lines == ARRAY_SIZE(stat_names);
}

static void step_nodes(void)
{
	struct stat st;

	check("nodes.stats.mode",
	      !stat(STATS, &st) && (st.st_mode & 0777) == 0400, STATS);
	check("nodes.stats.format", stats_well_formed(), big);
	expect_now("nodes.display", DISPLAY "value", "unknown");
	expect_now("nodes.display.source", DISPLAY "source", "none");
	expect_klog(
		"nodes.init_line",
		"lunar_panel_state: primary_client 7 primary_panel auto secondary_client -1 secondary_panel off",
		1);
	expect_stat("nodes.provider_waits", "provider_waits", 1);
	expect_stat_now("nodes.scans", "scans", 0);
	expect_stat_now("nodes.provider_live", "provider_live", 0);
	expect_stat_now("nodes.display_bound", "display_bound", 0);
	check("nodes.fixture", exists(FIXTURE), FIXTURE);
	check("nodes.provider_absent", !exists(PROVIDER), PROVIDER);
}

static void step_absent(void)
{
	unsigned long legacy = klog_count("failing legacy");
	unsigned long plain = klog_count("failing symbol_get");

	check("absent.legacy",
	      lookup("legacy", "panel_event_notifier_register") == 0, NULL);
	expect_klog("absent.legacy.silent", "failing legacy", legacy);
	check("absent.plain",
	      lookup("plain", "panel_event_notifier_register") == 0, NULL);
	expect_klog("absent.plain.silent", "failing symbol_get", plain);
}

/* Reads the fixture's node names into node_d, node_p1 and node_p2. */
static void read_nodes(char *nodes, unsigned long size)
{
	char *p, *outs[] = { node_d, node_p1, node_p2 };
	unsigned int i, j;

	fixture_field("nodes", nodes, size);
	p = nodes;
	for (i = 0; i < ARRAY_SIZE(outs); i++) {
		for (j = 0; *p && *p != ' ' && j + 1 < sizeof(node_d); j++)
			outs[i][j] = *p++;
		outs[i][j] = 0;
		if (*p)
			p++;
	}
	printf("PANEL note: nodes D=%s P1=%s P2=%s\n", node_d, node_p1,
	       node_p2);
}

static void step_setup(void)
{
	char nodes[200];
	struct buf path;
	char seen[64];

	check("setup.dt", !ctl("dt_setup"), NULL);
	expect_stat("setup.display_bound", "display_bound", 1);
	expect_stat("setup.provider_waits", "provider_waits", 2);
	read_nodes(nodes, sizeof(nodes));
	check("setup.nodes", node_d[0] != '-' && node_p1[0] && node_p2[0],
	      nodes);
	b_new(&path, "/proc/device-tree/");
	b_s(&path, node_p1);
	b_s(&path, "/qcom,mdss-dsi-panel-name");
	/* The property ends in a NUL, which rd() keeps out of the compare. */
	check("setup.dt.property",
	      rd(path.text, seen, sizeof(seen)) > 0 &&
		      !strcmp(seen, "lunar test panel 1"),
	      path.text);
	check("setup.panel_add", !ctl("panel_add 1"), NULL);
	clients("clients 7 8");
	expect_stat("setup.provider_waits.clients", "provider_waits", 3);
	expect_stat_now("setup.scans", "scans", 0);
	expect_stat_now("setup.register_ok", "register_ok", 0);
}

static void step_late(const char *path)
{
	char seen[64];
	long ret;

	ret = load(path, "occupy=8");
	check("late.load", !ret, path);
	expect_stat("late.provider_live", "provider_live", 1);
	expect_stat("late.scans", "scans", 1);
	expect_stat("late.register_ok", "register_ok", 1);
	expect_stat_now("late.panel_absent", "panel_absent", 1);
	slot_line(7, seen, sizeof(seen));
	check("late.slot7", starts(seen, "1 1 ") && last_num(seen) == 1, seen);
	slot_line(8, seen, sizeof(seen));
	check("late.slot8.occupied", starts(seen, "1 1 "), seen);
	expect_stat_stays("late.no_event.scans", "scans", 1);
	check("late.panel_add", !ctl("panel_add 2"), NULL);
	expect_stat_stays("late.panel_added.scans", "scans", 1);
	check("late.rebind", !ctl("rebind"), NULL);
	expect_stat("late.rebind.display_bound", "display_bound", 2);
	/* The unbind and the bind each start a lookup; they may run as one. */
	expect_stat_min("late.rebind.scans", "scans", 2);
	expect_stat("late.rebind.register_busy", "register_busy", 1);
	expect_klog("late.rebind.taken", "lunar_panel_state: client 8 is taken",
		    1);
	expect_now("late.display", DISPLAY "value", "unknown");
}

static void step_pin(void)
{
	long count = module_refs(PROVIDER), ret;
	struct buf detail;

	stat_detail(&detail, "refcnt", count);
	check("pin.refcnt", count >= 2, detail.text);
	ret = my_syscall2(__NR_delete_module, "panel_event_notifier",
			  O_NONBLOCK);
	b_new(&detail, "ret=");
	b_u(&detail, -ret);
	check("pin.rmmod", ret == -EAGAIN || ret == -EBUSY, detail.text);
	check("pin.still_loaded", exists(PROVIDER), PROVIDER);
}

/* A refused legacy lookup: one more matching log line, refcnt unchanged. */
static void legacy_refused(const char *label, const char *name,
			   const char *line, unsigned long lines)
{
	long before = module_refs(PROVIDER);
	struct buf l;

	b_new(&l, label);
	b_s(&l, ".refused");
	check(l.text, lookup("legacy", name) == 0, NULL);
	b_new(&l, label);
	b_s(&l, ".log");
	expect_klog(l.text, line, lines);
	b_new(&l, label);
	b_s(&l, ".refcnt");
	check(l.text, module_refs(PROVIDER) == before, NULL);
}

/* A lookup that resolves: "<n+1> <n>" while held and after the put. */
static void lookup_granted(const char *label, const char *kind,
			   const char *name)
{
	long before = module_refs(PROVIDER);
	char seen[64];
	struct buf l, expect;

	b_new(&l, label);
	b_s(&l, ".granted");
	check(l.text, lookup(kind, name) == 1, NULL);
	lookup_refcnt(kind, seen, sizeof(seen));
	b_new(&expect, "");
	b_u(&expect, before + 1);
	b_s(&expect, " ");
	b_u(&expect, before);
	b_new(&l, label);
	b_s(&l, ".refcnt");
	check(l.text, before > 0 && !strcmp(seen, expect.text), seen);
	b_new(&l, label);
	b_s(&l, ".refcnt.sysfs");
	check(l.text, module_refs(PROVIDER) == before, NULL);
}

static void step_legacy(void)
{
	static const char *const unlisted[] = {
		"lunar_test_panel_unlisted",
		"lunar_test_panel_gpl",
		"no_such_symbol_xyz",
	};
	struct buf label, line;
	unsigned long count;
	unsigned int i;
	long before;

	lookup_granted("legacy.register", "legacy",
		       "panel_event_notifier_register");
	lookup_granted("legacy.unregister", "legacy",
		       "panel_event_notifier_unregister");
	for (i = 0; i < ARRAY_SIZE(unlisted); i++) {
		b_new(&line, "failing legacy symbol_get of unlisted symbol ");
		b_s(&line, unlisted[i]);
		b_s(&line, ".");
		count = klog_count(line.text);
		b_new(&label, "legacy.unlisted.");
		b_u(&label, i);
		legacy_refused(label.text, unlisted[i], line.text, count + 1);
	}
	legacy_refused(
		"legacy.builtin", "of_drm_find_panel",
		"failing legacy symbol_get of built-in symbol of_drm_find_panel.",
		1);
	legacy_refused(
		"legacy.wrong_owner", "lunar_test_panel_wrong_owner",
		"failing legacy symbol_get of lunar_test_panel_wrong_owner from module panel_event_notifier, listed for lunar_test_no_such_module.",
		1);
	before = module_refs(PROVIDER);
	count = klog_count(
		"failing symbol_get of non-GPLONLY symbol panel_event_notifier_register.");
	check("legacy.plain.refused",
	      lookup("plain", "panel_event_notifier_register") == 0, NULL);
	expect_klog(
		"legacy.plain.log",
		"failing symbol_get of non-GPLONLY symbol panel_event_notifier_register.",
		count + 1);
	check("legacy.plain.refcnt", module_refs(PROVIDER) == before, NULL);
	lookup_granted("legacy.plain.gpl", "plain", "lunar_test_panel_gpl");
	lookup_granted("legacy.gpl_listed", "legacy",
		       "lunar_test_panel_gpl_listed");
}

static void step_events(void)
{
	long early = stat_of("early_ignored"), reports = stat_of("reports");
	long ignored, transitions;
	char seen[64];

	fire("7 2 1");
	expect_stat("events.early", "early_ignored", early + 1);
	expect_stays("events.early.display", DISPLAY "value", "unknown");
	fire("7 2 0");
	expect_poll("events.on", DISPLAY "value", "on");
	expect_now("events.on.source", DISPLAY "source", "qcom_panel");
	expect_stat("events.on.reports", "reports", reports + 1);
	fire("7 3 0");
	expect_poll("events.doze", DISPLAY "value", "doze");
	fire("7 1 0");
	expect_poll("events.off", DISPLAY "value", "off");
	ignored = stat_of("type_ignored");
	nap(100);
	rd(DISPLAY "transitions", seen, sizeof(seen));
	transitions = to_ul(seen);
	fire("7 4 0");
	fire("7 5 0");
	fire("7 6 0");
	fire("7 9 0");
	expect_stat("events.type_ignored", "type_ignored", ignored + 4);
	expect_stays("events.type_ignored.display", DISPLAY "value", "off");
	rd(DISPLAY "transitions", seen, sizeof(seen));
	check("events.type_ignored.transitions",
	      (long)to_ul(seen) == transitions, seen);
	reports = stat_of("reports");
	fire("7 1 0");
	expect_stat_stays("events.same.reports", "reports", reports);
}

static void step_swap(void)
{
	char seen[64];
	long ok;

	check("swap.panel_swap", !ctl("panel_swap 1"), NULL);
	expect_stat_stays("swap.no_event", "reregisters", 0);
	ctl("rebind");
	expect_stat("swap.reregisters", "reregisters", 1);
	slot_line(7, seen, sizeof(seen));
	check("swap.slot7", starts(seen, "1 1 ") && last_num(seen) == 2, seen);
	check("swap.stale.call", !notifier("trigger_stale 2"), NULL);
	expect_stat("swap.stale", "stale_ignored", 1);
	expect_stays("swap.stale.display", DISPLAY "value", "off");
	fire("7 2 0");
	expect_poll("swap.on", DISPLAY "value", "on");
	check("swap.panel_remove", !ctl("panel_remove 1"), NULL);
	ctl("rebind");
	expect_stat("swap.panel_lost", "panel_lost", 1);
	slot_line(7, seen, sizeof(seen));
	check("swap.lost.slot7", starts(seen, "0 "), seen);
	expect_poll("swap.lost.display", DISPLAY "value", "unknown");
	expect_poll("swap.lost.source", DISPLAY "source", "none");
	ok = stat_of("register_ok");
	ctl("panel_add 1");
	ctl("clients 7 -1 - -");
	expect_stat("swap.ambiguous", "panel_ambiguous", 1);
	expect_klog("swap.ambiguous.log", "lunar_panel_state: found 2 panels",
		    1);
	expect_stat_stays("swap.ambiguous.register_ok", "register_ok", ok);
	clients("clients 7 8");
	expect_stat("swap.back.register_ok", "register_ok", 2);
	expect_stat("swap.back.register_busy", "register_busy", 2);
}

static void step_dual(void)
{
	static const struct {
		const char *trigger;
		const char *display;
		int stays;
	} steps[] = {
		{ "7 1 0", "off", 0 }, { "8 2 0", "on", 0 },
		{ "8 1 0", "off", 0 }, { "7 3 0", "doze", 0 },
		{ "8 2 0", "on", 0 },  { "7 2 0", "on", 1 },
		{ "8 1 0", "on", 1 },  { "7 1 0", "off", 0 },
	};
	struct buf label;
	char seen[64];
	unsigned int i;

	check("dual.release", !notifier("release 8"), NULL);
	clients("clients 7 8");
	expect_stat("dual.register_ok", "register_ok", 3);
	slot_line(8, seen, sizeof(seen));
	check("dual.slot8", starts(seen, "1 2 "), seen);
	for (i = 0; i < ARRAY_SIZE(steps); i++) {
		b_new(&label, "dual.");
		b_u(&label, i);
		b_s(&label, ".");
		b_s(&label, steps[i].display);
		fire(steps[i].trigger);
		if (steps[i].stays)
			expect_stays(label.text, DISPLAY "value",
				     steps[i].display);
		else
			expect_poll(label.text, DISPLAY "value",
				    steps[i].display);
	}
}

/*
 * A trigger with the other tag for the panel of client 7: the provider
 * does not call the handler, so the source sees nothing.
 */
static void step_mismatch(void)
{
	long mismatch = num_in(NOTIFIER, "mismatch"),
	     events = stat_of("events");
	char display[32];

	if (rd(DISPLAY "value", display, sizeof(display)) < 0)
		display[0] = 0;
	check("mismatch.call", !notifier("trigger_as 7 2 2"), NULL);
	check("mismatch.counted", num_in(NOTIFIER, "mismatch") == mismatch + 1,
	      NULL);
	expect_stat_stays("mismatch.events", "events", events);
	expect_now("mismatch.display", DISPLAY "value", display);
}

/* The four events of the event step; the display ends off. */
static void event_round(void)
{
	fire("7 2 1");
	fire("7 2 0");
	fire("7 3 0");
	fire("7 1 0");
	nap(100);
}

static void timed_check(const char *label, long ns, long timed, int grow)
{
	long ns_now = stat_of("event_ns"), timed_now = stat_of("event_timed");
	struct buf detail;

	stat_detail(&detail, "event_timed", timed_now);
	check(label,
	      grow ? ns_now > ns && timed_now > timed :
		     ns_now == ns && timed_now == timed,
	      detail.text);
}

static void step_overhead(void)
{
	long ns, timed;

	check("overhead.off.write", !wr(OVERHEAD, "0"), NULL);
	ns = stat_of("event_ns");
	timed = stat_of("event_timed");
	event_round();
	timed_check("overhead.off", ns, timed, 0);
	check("overhead.on.write", !wr(OVERHEAD, "1"), NULL);
	event_round();
	timed_check("overhead.on", ns, timed, 1);
	wr(OVERHEAD, "0");
	ns = stat_of("event_ns");
	timed = stat_of("event_timed");
	event_round();
	timed_check("overhead.off.again", ns, timed, 0);
	expect_poll("overhead.display", DISPLAY "value", "off");
}

/* Reads the trace buffer; returns whether needle occurs. */
static int trace_has(const char *needle)
{
	long len = rd(TRACING "/trace", big, sizeof(big)), n = strlen(needle);
	const char *s;

	if (len <= 0)
		return 0;
	for (s = big; *s; s++)
		if (!strncmp(s, needle, n))
			return 1;
	return 0;
}

static void step_trace(void)
{
	mkdir(TRACING, 0755);
	if (!exists(TRACING "/trace"))
		mount("tracefs", TRACING, "tracefs", 0, 0);
	check("trace.enable", !wr(STATE_EVENT, "1"), STATE_EVENT);
	truncate_file(TRACING "/trace");
	fire("7 2 0");
	expect_poll("trace.display", DISPLAY "value", "on");
	check("trace.raw",
	      trace_has("stable=0 value=3 prev=1 source=qcom_panel"), NULL);
	check("trace.stable",
	      trace_has("stable=1 value=3 prev=1 source=qcom_panel"), NULL);
	wr(STATE_EVENT, "0");
	truncate_file(TRACING "/trace");
	fire("7 1 0");
	expect_poll("trace.off.display", DISPLAY "value", "off");
	check("trace.off", !trace_has("lunar_state_change:"), NULL);
}

static void expect_slot7(const char *label, const char *used)
{
	char seen[64];

	slot_line(7, seen, sizeof(seen));
	check(label, starts(seen, used), seen);
}

/*
 * Panels are told apart by their DT node: a node name longer than any
 * buffer, a wrong name, rebinds and a rename. In auto mode the primary slot
 * waits while the display device is unbound.
 */
static void step_names(void)
{
	long lost = stat_of("panel_lost"), ok = stat_of("register_ok"),
	     rereg = stat_of("reregisters"), bound = stat_of("display_bound"),
	     waits;
	char nodes[200], wrong[64];
	struct buf cmd;
	unsigned int len;

	check("names.panel_remove", !ctl("panel_remove 1"), NULL);
	check("names.unbind", !ctl("unbind"), NULL);
	expect_stat("names.unbind.panel_lost", "panel_lost", lost + 1);
	expect_slot7("names.unbind.slot7", "0 ");
	check("names.bind", !ctl("bind"), NULL);
	expect_stat("names.bind.display_bound", "display_bound", bound + 1);
	check("names.rename", !ctl("rename 1 long"), NULL);
	read_nodes(nodes, sizeof(nodes));
	len = strlen(node_p1);
	check("names.long", len > 40, node_p1);
	check("names.panel_add", !ctl("panel_add 1"), NULL);
	memcpy(wrong, node_p1, len + 1);
	wrong[len - 1] = wrong[len - 1] == 'x' ? 'y' : 'x';
	b_new(&cmd, "clients 7 8 ");
	b_s(&cmd, wrong);
	b_s(&cmd, " ");
	b_s(&cmd, node_p2);
	ctl(cmd.text);
	expect_stat_stays("names.wrong.register_ok", "register_ok", ok);
	expect_slot7("names.wrong.slot7", "0 ");
	clients("clients 7 8");
	expect_stat("names.right.register_ok", "register_ok", ok + 1);
	expect_slot7("names.right.slot7", "1 1 ");
	ctl("rebind");
	ctl("rebind");
	expect_stat_stays("names.rebind.panel_lost", "panel_lost", lost + 1);
	expect_stat_now("names.rebind.reregisters", "reregisters", rereg);
	expect_stat_now("names.rebind.register_ok", "register_ok", ok + 1);
	expect_slot7("names.rebind.slot7", "1 1 ");
	fire("7 2 0");
	expect_poll("names.on", DISPLAY "value", "on");
	/* The slot keeps its node when the node's name changes. */
	check("names.rename.orig", !ctl("rename 1 orig"), NULL);
	read_nodes(nodes, sizeof(nodes));
	ctl("rebind");
	expect_stat_stays("names.renamed.panel_lost", "panel_lost", lost + 1);
	expect_slot7("names.renamed.slot7", "1 1 ");
	/* Auto mode: the only panel besides the secondary one, once bound. */
	check("names.auto.panel_remove", !ctl("panel_remove 1"), NULL);
	check("names.auto.unbind", !ctl("unbind"), NULL);
	expect_stat("names.auto.panel_lost", "panel_lost", lost + 2);
	expect_poll("names.auto.lost.display", DISPLAY "value", "off");
	check("names.auto.panel_add", !ctl("panel_add 1"), NULL);
	waits = stat_of("provider_waits");
	b_new(&cmd, "clients 7 8 - ");
	b_s(&cmd, node_p2);
	ctl(cmd.text);
	expect_stat("names.auto.wait", "provider_waits", waits + 1);
	expect_stat_stays("names.auto.wait.register_ok", "register_ok", ok + 1);
	expect_slot7("names.auto.wait.slot7", "0 ");
	check("names.auto.bind", !ctl("bind"), NULL);
	expect_stat("names.auto.register_ok", "register_ok", ok + 2);
	expect_slot7("names.auto.slot7", "1 1 ");
	expect_stat_now("names.auto.ambiguous", "panel_ambiguous", 1);
}

static void step_proprietary(const char *path)
{
	long before, ret;

	ret = load(path, "");
	check("proprietary.load", !ret, path);
	before = module_refs(PROPRIETARY);
	check("proprietary.refused",
	      lookup("legacy", "lunar_test_panel_proprietary") == 0, NULL);
	expect_klog(
		"proprietary.log",
		"failing legacy symbol_get of lunar_test_panel_proprietary from proprietary module lunar_test_panel_proprietary.",
		1);
	check("proprietary.refcnt",
	      before >= 0 && module_refs(PROPRIETARY) == before, NULL);
}

static unsigned long taint_now(void)
{
	char value[32];

	if (rd("/proc/sys/kernel/tainted", value, sizeof(value)) <= 0)
		return ~0UL;
	return to_ul(value);
}

static void step_dmesg(unsigned long taint_before)
{
	static const char *const bad[] = {
		"WARNING:",    "BUG:",
		"CFI failure", "sleeping function called from invalid context",
		"Oops",
	};
	unsigned long now = taint_now(), added = now & ~taint_before;
	struct buf label, detail;
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(bad); i++) {
		b_new(&label, "dmesg.clean.");
		b_u(&label, i);
		expect_klog(label.text, bad[i], 0);
	}
	expect_klog("dmesg.proprietary.taint",
		    "module license 'Proprietary' taints kernel", 1);
	b_new(&detail, "before=");
	b_u(&detail, taint_before);
	b_s(&detail, " after=");
	b_u(&detail, now);
	check("dmesg.tainted",
	      (added & TAINT_PROPRIETARY_BIT) &&
		      !(added & ~(TAINT_PROPRIETARY_BIT | TAINT_OOT_BIT)),
	      detail.text);
}

int main(int argc, char **argv)
{
	const char *provider = "/lib/modules/panel_event_notifier.ko";
	const char *proprietary =
		"/lib/modules/lunar_test_panel_proprietary.ko";
	unsigned long taint;
	int i;

	for (i = 1; i < argc; i++) {
		if (starts(argv[i], "notifier="))
			provider = argv[i] + 9;
		else if (starts(argv[i], "proprietary="))
			proprietary = argv[i] + 12;
	}
	taint = taint_now();
	wr(SETTLE, "0");
	printf("PANEL section nodes\n");
	step_nodes();
	printf("PANEL section absent\n");
	step_absent();
	printf("PANEL section setup\n");
	step_setup();
	printf("PANEL section late\n");
	step_late(provider);
	printf("PANEL section pin\n");
	step_pin();
	printf("PANEL section legacy\n");
	step_legacy();
	printf("PANEL section events\n");
	step_events();
	printf("PANEL section swap\n");
	step_swap();
	printf("PANEL section dual\n");
	step_dual();
	printf("PANEL section mismatch\n");
	step_mismatch();
	printf("PANEL section overhead\n");
	step_overhead();
	printf("PANEL section trace\n");
	step_trace();
	printf("PANEL section names\n");
	step_names();
	printf("PANEL section proprietary\n");
	step_proprietary(proprietary);
	printf("PANEL section dmesg\n");
	step_dmesg(taint);
	printf("PANEL done checks=%u failures=%u\n", checks, failures);
	return failures ? 1 : 0;
}
