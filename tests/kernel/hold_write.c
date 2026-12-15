// hold_write.so: a write(2) that stands still once, for the agent rig's
// case notsent (agent-record.sh scen_notsent).
//
// Preloaded (LD_PRELOAD) into skyzfs-agent, run with --trace-points: the
// first write whose bytes contain SKZ_HOLD_MATCH sleeps SKZ_HOLD_S seconds
// before it is made. The agent writes the trace line of a point before
// the point's effect, so the agent stands at that point for that long.
// At `ask before` it stands between reading the record's time and the
// check of the slack (crates/skyzfs-agent/src/engine.rs, `ask`): past the
// slack, the request is not sent and the agent tells `not-sent` (#189).
//
// Each hold is written to SKZ_HOLD_LOG, when it is set, as one line:
// `held<TAB>start ns<TAB>end ns<TAB>seconds`, CLOCK_MONOTONIC, the
// trace's clock. Any other write is passed on as it is. With
// SKZ_HOLD_MATCH unset, nothing is held.
//
// Build: cc -shared -fPIC -O2 -o hold_write.so hold_write.c -ldl
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef ssize_t (*write_fn)(int, const void *, size_t);

static int held;

static unsigned long long now_ns(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (unsigned long long)t.tv_sec * 1000000000ULL + (unsigned long long)t.tv_nsec;
}

ssize_t write(int fd, const void *buf, size_t n)
{
    // Each process has its own copy of both (a child inherits LD_PRELOAD,
    // not this memory); within one, threads may race here, so the stand
    // is claimed with an atomic exchange and `real` read and set
    // atomically (dlsym gives every thread the same value).
    static write_fn real;
    write_fn w = __atomic_load_n(&real, __ATOMIC_ACQUIRE);
    if (!w) {
        w = (write_fn)dlsym(RTLD_NEXT, "write");
        if (!w) {
            errno = ENOSYS;
            return -1;
        }
        __atomic_store_n(&real, w, __ATOMIC_RELEASE);
    }
    const char *match = getenv("SKZ_HOLD_MATCH");
    if (!__atomic_load_n(&held, __ATOMIC_ACQUIRE) && match && *match && buf && memmem(buf, n, match, strlen(match))
        && !__atomic_exchange_n(&held, 1, __ATOMIC_ACQ_REL)) {
        int saved = errno;
        const char *s = getenv("SKZ_HOLD_S");
        unsigned secs = s ? (unsigned)strtoul(s, NULL, 10) : 0;
        unsigned long long t0 = now_ns();
        struct timespec left = {(time_t)secs, 0};
        while (nanosleep(&left, &left) == -1 && errno == EINTR) {
        }
        unsigned long long t1 = now_ns();
        const char *log = getenv("SKZ_HOLD_LOG");
        if (log && *log) {
            int l = open(log, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0644);
            if (l >= 0) {
                char line[128];
                int k = snprintf(line, sizeof line, "held\t%llu\t%llu\t%u\n", t0, t1, secs);
                if (k > 0 && (size_t)k < sizeof line)
                    w(l, line, (size_t)k);
                close(l);
            }
        }
        errno = saved;
    }
    return w(fd, buf, n);
}
