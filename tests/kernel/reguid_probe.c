/* The reguid rig's probe (M3.5): run by skyzfs-reguid-launch in the
 * tool's place, as `/reguid run /config ...`, so that the rig sees the
 * isolation the tool gets from inside it (design §5.4, "The offline
 * session can open the clone and nothing else"; reguid_check.py's
 * premise_isolation). After pivot_root there is no /proc, so it asks
 * the kernel directly:
 *
 *   root OPTIONS        statfs("/")'s flags: ro|rw, nosuid, nodev, noexec
 *   CapBnd:\tHEX        the bounding set, from PR_CAPBSET_READ
 *   CapPrm:\tHEX        capget's permitted set
 *   CapEff:\tHEX        capget's effective set
 *   CapInh:\tHEX        capget's inheritable set
 *   NoNewPrivs:\tN      PR_GET_NO_NEW_PRIVS
 *   opens N             how many of the paths in OPENS open for reading
 *
 * The Cap lines have /proc/PID/status's form, which the check reads.
 * Built static (gcc -static): the root holds no library. Exit 0 when
 * every line was printed, 1 when a call failed (its line says which).
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/capability.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/statvfs.h>
#include <sys/syscall.h>
#include <unistd.h>

/* Host paths the namespace must not hold: none should open. */
static const char *const OPENS[] = {"/proc/self/status", "/sys/kernel", "/dev/null",
                                    "/etc/passwd", "/bin/sh", "/tmp"};

int main(void)
{
    int rc = 0;
    struct statvfs sv;
    if (statvfs("/", &sv) == 0) {
        printf("root %s%s%s%s\n", (sv.f_flag & ST_RDONLY) ? "ro" : "rw",
               (sv.f_flag & ST_NOSUID) ? ",nosuid" : "", (sv.f_flag & ST_NODEV) ? ",nodev" : "",
               (sv.f_flag & ST_NOEXEC) ? ",noexec" : "");
    } else {
        printf("root failed: statvfs: %s\n", strerror(errno));
        rc = 1;
    }
    uint64_t bnd = 0;
    int cap;
    for (cap = 0; cap < 64; cap++) {
        int r = prctl(PR_CAPBSET_READ, cap, 0, 0, 0);
        if (r < 0) {
            if (errno == EINVAL)
                break; /* past CAP_LAST_CAP */
            printf("CapBnd failed: PR_CAPBSET_READ %d: %s\n", cap, strerror(errno));
            rc = 1;
            break;
        }
        if (r == 1)
            bnd |= (uint64_t)1 << cap;
    }
    printf("CapBnd:\t%016llx\n", (unsigned long long)bnd);
    struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0};
    struct __user_cap_data_struct d[2];
    memset(d, 0, sizeof d);
    if (syscall(SYS_capget, &h, d) == 0) {
        printf("CapPrm:\t%016llx\n", (unsigned long long)d[0].permitted | (unsigned long long)d[1].permitted << 32);
        printf("CapEff:\t%016llx\n", (unsigned long long)d[0].effective | (unsigned long long)d[1].effective << 32);
        printf("CapInh:\t%016llx\n",
               (unsigned long long)d[0].inheritable | (unsigned long long)d[1].inheritable << 32);
    } else {
        printf("CapPrm failed: capget: %s\n", strerror(errno));
        rc = 1;
    }
    int nnp = prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0);
    if (nnp >= 0) {
        printf("NoNewPrivs:\t%d\n", nnp);
    } else {
        printf("NoNewPrivs failed: %s\n", strerror(errno));
        rc = 1;
    }
    int n = 0;
    size_t i;
    for (i = 0; i < sizeof OPENS / sizeof OPENS[0]; i++) {
        int fd = open(OPENS[i], O_RDONLY | O_CLOEXEC);
        if (fd >= 0) {
            printf("opened %s\n", OPENS[i]);
            close(fd);
            n++;
        }
    }
    printf("opens %d\n", n);
    return rc;
}
