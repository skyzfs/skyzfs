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
 *   CapAmb:\tHEX        the ambient set, from PR_CAP_AMBIENT_IS_SET
 *   NoNewPrivs:\tN      PR_GET_NO_NEW_PRIVS
 *   opens N             how many of the paths in OPENS open for reading
 *   pid P ppid Q        getpid and getppid (1 and 0 as the first process
 *                       of a PID namespace whose parent is outside it)
 *   uid R E S           getresuid
 *   gid R E S           getresgid
 *   groups N            how many supplementary groups (getgroups)
 *   fd N TYPE           each open descriptor below the larger of the two
 *                       RLIMIT_NOFILE limits (at most 2^20, the kernel's
 *                       default nr_open), so that one above the soft limit
 *                       is seen too: pipe, chr:M:N,
 *                       blk:M:N, dir, reg, sock or other (fstat)
 *   fds N               how many
 *   env N               how many environment strings
 *   pdeathsig N         PR_GET_PDEATHSIG
 *   netifs NAME:up|down,...  the network devices it sees (if_nameindex,
 *                       SIOCGIFFLAGS)
 *   ipc_queue present|absent  whether the System V message queue of key
 *                       IPC_KEY, which the rig makes on the host first
 *                       (`reguid-probe ipc-make`), is seen: absent in an
 *                       IPC namespace of its own
 *
 * `reguid-probe ipc-make` makes that queue and `reguid-probe ipc-remove`
 * removes it, on the host; each exits 0 when it did.
 *
 * The Cap lines have /proc/PID/status's form, which the check reads.
 * Built static (gcc -static): the root holds no library. Exit 0 when
 * every line was printed, 1 when a call failed (its line says which).
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/capability.h>
#include <net/if.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/ipc.h>
#include <sys/msg.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/syscall.h>
#include <sys/sysmacros.h>
#include <unistd.h>

extern char **environ;

/* "SKZQ": the rig's queue, made on the host before the probe runs. */
#define IPC_KEY ((key_t)0x534b5a51)

/* Host paths the namespace must not hold: none should open. */
static const char *const OPENS[] = {"/proc/self/status", "/sys/kernel", "/dev/null",
                                    "/etc/passwd", "/bin/sh", "/tmp"};

int main(int argc, char **argv)
{
    int rc = 0;
    if (argc == 2 && strcmp(argv[1], "ipc-make") == 0) {
        if (msgget(IPC_KEY, IPC_CREAT | IPC_EXCL | 0600) < 0) {
            printf("ipc-make failed: msgget: %s\n", strerror(errno));
            return 1;
        }
        return 0;
    }
    if (argc == 2 && strcmp(argv[1], "ipc-remove") == 0) {
        int q = msgget(IPC_KEY, 0);
        if (q < 0 || msgctl(q, IPC_RMID, NULL) < 0) {
            printf("ipc-remove failed: %s\n", strerror(errno));
            return 1;
        }
        return 0;
    }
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
    /* The ambient set, up to the last capability the bounding loop found. */
    uint64_t amb = 0;
    int c;
    for (c = 0; c < cap; c++) {
        int r = prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_IS_SET, c, 0, 0);
        if (r < 0) {
            printf("CapAmb failed: PR_CAP_AMBIENT_IS_SET %d: %s\n", c, strerror(errno));
            rc = 1;
            break;
        }
        if (r == 1)
            amb |= (uint64_t)1 << c;
    }
    if (c == cap)
        printf("CapAmb:\t%016llx\n", (unsigned long long)amb);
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
    printf("pid %ld ppid %ld\n", (long)getpid(), (long)getppid());
    uid_t ru, eu, su;
    gid_t rg, eg, sg;
    if (getresuid(&ru, &eu, &su) == 0)
        printf("uid %lu %lu %lu\n", (unsigned long)ru, (unsigned long)eu, (unsigned long)su);
    else {
        printf("uid failed: getresuid: %s\n", strerror(errno));
        rc = 1;
    }
    if (getresgid(&rg, &eg, &sg) == 0)
        printf("gid %lu %lu %lu\n", (unsigned long)rg, (unsigned long)eg, (unsigned long)sg);
    else {
        printf("gid failed: getresgid: %s\n", strerror(errno));
        rc = 1;
    }
    int ng = getgroups(0, NULL);
    if (ng >= 0)
        printf("groups %d\n", ng);
    else {
        printf("groups failed: getgroups: %s\n", strerror(errno));
        rc = 1;
    }
    /* The descriptors, before this program opens any of its own below. */
    int fd, nfd = 0, top = 1 << 20;
    struct rlimit rl;
    if (getrlimit(RLIMIT_NOFILE, &rl) == 0) {
        rlim_t m = rl.rlim_max > rl.rlim_cur ? rl.rlim_max : rl.rlim_cur;
        if (m != RLIM_INFINITY && m < (rlim_t)top)
            top = (int)m;
    }
    for (fd = 0; fd < top; fd++) {
        struct stat st;
        if (fstat(fd, &st) != 0)
            continue;
        nfd++;
        if (S_ISFIFO(st.st_mode))
            printf("fd %d pipe\n", fd);
        else if (S_ISCHR(st.st_mode))
            printf("fd %d chr:%u:%u\n", fd, major(st.st_rdev), minor(st.st_rdev));
        else if (S_ISBLK(st.st_mode))
            printf("fd %d blk:%u:%u\n", fd, major(st.st_rdev), minor(st.st_rdev));
        else if (S_ISDIR(st.st_mode))
            printf("fd %d dir\n", fd);
        else if (S_ISREG(st.st_mode))
            printf("fd %d reg\n", fd);
        else if (S_ISSOCK(st.st_mode))
            printf("fd %d sock\n", fd);
        else
            printf("fd %d other\n", fd);
    }
    printf("fds %d\n", nfd);
    int ne = 0;
    char **e;
    for (e = environ; e && *e; e++)
        ne++;
    printf("env %d\n", ne);
    int sig = -1;
    if (prctl(PR_GET_PDEATHSIG, &sig, 0, 0, 0) == 0)
        printf("pdeathsig %d\n", sig);
    else {
        printf("pdeathsig failed: %s\n", strerror(errno));
        rc = 1;
    }
    struct if_nameindex *ifs = if_nameindex();
    int sk = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
    if (ifs == NULL || sk < 0) {
        printf("netifs failed: %s: %s\n", ifs == NULL ? "if_nameindex" : "socket", strerror(errno));
        rc = 1;
    } else {
        struct if_nameindex *ni;
        printf("netifs ");
        for (ni = ifs; ni->if_index != 0; ni++) {
            struct ifreq ifr;
            memset(&ifr, 0, sizeof ifr);
            strncpy(ifr.ifr_name, ni->if_name, IFNAMSIZ - 1);
            const char *state = "unknown";
            if (ioctl(sk, SIOCGIFFLAGS, &ifr) == 0)
                state = (ifr.ifr_flags & IFF_UP) ? "up" : "down";
            printf("%s%s:%s", ni == ifs ? "" : ",", ni->if_name, state);
        }
        printf("\n");
    }
    if (ifs != NULL)
        if_freenameindex(ifs);
    if (sk >= 0)
        close(sk);
    if (msgget(IPC_KEY, 0) >= 0)
        printf("ipc_queue present\n");
    else if (errno == ENOENT)
        printf("ipc_queue absent\n");
    else {
        printf("ipc_queue failed: msgget: %s\n", strerror(errno));
        rc = 1;
    }
    return rc;
}
