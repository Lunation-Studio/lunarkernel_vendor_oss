#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0
"""Exercise the real blocklist C with pthread-backed mutex/completion shims.

This checks callback ordering and once-only behavior, not kernel-loader or
hardware integration. The loader patch and kernel syntax need separate checks.
"""

import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
SHIMS = {
    "types.h": "#include <stdbool.h>\n#include <stddef.h>\n",
    "errno.h": "#define EIO 5\n#define ENOENT 2\n#define EEXIST 17\n"
    "#define EINVAL 22\n",
    "string.h": "#include <string.h>\n",
    "printk.h": "#include <stdatomic.h>\nextern atomic_int errors;\n"
    "#define pr_err(...) ((void)atomic_fetch_add(&errors, 1))\n",
    "mutex.h": r"""
#include <pthread.h>
#define DEFINE_MUTEX(name) pthread_mutex_t name = PTHREAD_MUTEX_INITIALIZER
#define mutex_lock(m) ((void)pthread_mutex_lock(m))
#define mutex_unlock(m) ((void)pthread_mutex_unlock(m))
""",
    "completion.h": r"""
#include <pthread.h>
extern void test_waiter_entered(void);
struct completion {
    pthread_mutex_t lock;
    pthread_cond_t cond;
    int done;
};
static inline void init_completion(struct completion *c)
{
    pthread_mutex_init(&c->lock, NULL);
    pthread_cond_init(&c->cond, NULL);
    c->done = 0;
}
static inline void complete_all(struct completion *c)
{
    pthread_mutex_lock(&c->lock);
    c->done = 1;
    pthread_cond_broadcast(&c->cond);
    pthread_mutex_unlock(&c->lock);
}
static inline void wait_for_completion(struct completion *c)
{
    pthread_mutex_lock(&c->lock);
    if (!c->done)
        test_waiter_entered();
    while (!c->done)
        pthread_cond_wait(&c->cond, &c->lock);
    pthread_mutex_unlock(&c->lock);
}
""",
}

TEST = r"""
#include <assert.h>
#include <stdatomic.h>
#include <pthread.h>
#include <linux/errno.h>
#include <linux/lunar_module_blocklist.h>

atomic_int errors;
static atomic_int calls, second_calls, failed_calls, returned, published;
static pthread_mutex_t gate = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t gate_cond = PTHREAD_COND_INITIALIZER;
static int entered, waiters, release_callback;

void test_waiter_entered(void)
{
    pthread_mutex_lock(&gate);
    waiters++;
    pthread_cond_broadcast(&gate_cond);
    pthread_mutex_unlock(&gate);
}

static int second(void)
{
    atomic_fetch_add(&second_calls, 1);
    return 0;
}

static int first(void)
{
    atomic_fetch_add(&calls, 1);
    /* A different blocked name can initialize while this callback runs. */
    lunar_module_blocklist_run_init("second");
    pthread_mutex_lock(&gate);
    entered = 1;
    pthread_cond_broadcast(&gate_cond);
    while (!release_callback)
        pthread_cond_wait(&gate_cond, &gate);
    pthread_mutex_unlock(&gate);
    atomic_store(&published, 1);
    return 0;
}

static int failed(void)
{
    atomic_fetch_add(&failed_calls, 1);
    return -EIO;
}

static void *load_first(void *unused)
{
    lunar_module_blocklist_run_init("sched_walt");
    assert(atomic_load(&published));
    atomic_fetch_add(&returned, 1);
    return NULL;
}

static void *load_failed(void *unused)
{
    lunar_module_blocklist_run_init("failed");
    return NULL;
}

int main(void)
{
    enum { N = 32 };
    pthread_t threads[N];
    static struct lunar_module_blocklist_init a = { .name = "sched_walt", .init = first };
    static struct lunar_module_blocklist_init b = { .name = "second", .init = second };
    static struct lunar_module_blocklist_init f = { .name = "failed", .init = failed };
    static struct lunar_module_blocklist_init dup = { .name = "sched_walt", .init = second };
    struct lunar_module_blocklist_init invalid = { .name = "unlisted", .init = second };

    assert(lunar_module_blocked("sched_walt"));
    assert(!lunar_module_blocked("sched-walt"));
    assert(!lunar_module_blocked("sched_walt_extra"));
    assert(!lunar_module_blocked("sched"));
    assert(!lunar_module_blocked(""));
    assert(!lunar_module_blocked(NULL));
    lunar_module_blocklist_run_init(NULL);
    lunar_module_blocklist_run_init("second"); /* No callback registered. */
    assert(!atomic_load(&second_calls));
    assert(lunar_module_blocklist_register(NULL) == -EINVAL);
    assert(lunar_module_blocklist_register(&invalid) == -ENOENT);
    invalid.name = NULL;
    assert(lunar_module_blocklist_register(&invalid) == -EINVAL);
    invalid.name = "second";
    invalid.init = NULL;
    assert(lunar_module_blocklist_register(&invalid) == -EINVAL);
    assert(!lunar_module_blocklist_register(&a));
    assert(!lunar_module_blocklist_register(&b));
    assert(!lunar_module_blocklist_register(&f));
    assert(lunar_module_blocklist_register(&a) == -EEXIST);
    assert(lunar_module_blocklist_register(&dup) == -EEXIST);

    for (int i = 0; i < N; i++)
        assert(!pthread_create(&threads[i], NULL, load_first, NULL));
    pthread_mutex_lock(&gate);
    while (!entered || waiters != N - 1)
        pthread_cond_wait(&gate_cond, &gate);
    assert(!atomic_load(&returned));
    assert(atomic_load(&calls) == 1);
    assert(atomic_load(&second_calls) == 1);
    release_callback = 1;
    pthread_cond_broadcast(&gate_cond);
    pthread_mutex_unlock(&gate);
    for (int i = 0; i < N; i++)
        assert(!pthread_join(threads[i], NULL));
    assert(atomic_load(&returned) == N);
    lunar_module_blocklist_run_init("sched_walt");
    assert(atomic_load(&calls) == 1);

    for (int i = 0; i < N; i++)
        assert(!pthread_create(&threads[i], NULL, load_failed, NULL));
    for (int i = 0; i < N; i++)
        assert(!pthread_join(threads[i], NULL));
    lunar_module_blocklist_run_init("failed");
    assert(atomic_load(&failed_calls) == 1);
    assert(atomic_load(&errors) == 1);
    return 0;
}
"""

def main():
    with tempfile.TemporaryDirectory(prefix="lunar-blocklist-") as tmp:
        tmp = Path(tmp)
        inc = tmp / "include/linux"
        inc.mkdir(parents=True)
        for name, content in SHIMS.items():
            (inc / name).write_text(content)
        (inc / "lunar_module_blocklist.h").symlink_to(
            ROOT / "include/lunar_module_blocklist.h"
        )
        cc = [os.environ.get("CC", "cc"), "-std=gnu11", "-Wall", "-Wextra",
              "-Werror", "-Wno-unused-parameter", "-pthread", "-I", str(inc.parent)]
        test = tmp / "test.c"
        test.write_text(TEST)
        binary = tmp / "test"
        subprocess.run(cc + ["-DCONFIG_LUNAR_MODULE_BLOCKLIST=1",
                       '-DCONFIG_LUNAR_MODULE_BLOCKLIST_NAMES="sched_walt,second,failed"',
                       str(ROOT / "lunar_module_blocklist.c"), str(test), "-o", str(binary)],
                       check=True)
        subprocess.run([str(binary)], check=True, timeout=20)
    print("blocklist: concurrent/repeated loads, failure, nested different name, "
          "and registration errors passed")


if __name__ == "__main__":
    main()
