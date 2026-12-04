/* A stand-in for skyzfs-reguid, run by tests/in_namespace.rs through
 * skyzfs-reguid-launch: it prints what it sees, one "key value" line
 * each, and exits 0. Built with `cc -static`, since the launcher's root
 * holds no library. */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/capability.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <unistd.h>

extern char **environ;

static void entries(const char *key, const char *path) {
	DIR *d = opendir(path);
	printf("%s", key);
	if (!d) {
		printf(" error:%d\n", errno);
		return;
	}
	/* Sorted by the reader: the order of readdir is not fixed. */
	struct dirent *e;
	while ((e = readdir(d)))
		if (strcmp(e->d_name, ".") && strcmp(e->d_name, ".."))
			printf(" %s", e->d_name);
	printf("\n");
	closedir(d);
}

static const char *err(long r) {
	static char b[32];
	if (r == 0)
		return "0";
	snprintf(b, sizeof b, "%s", errno == EPERM ? "EPERM" : errno == ESRCH ? "ESRCH" : "other");
	if (errno != EPERM && errno != ESRCH)
		snprintf(b, sizeof b, "errno:%d", errno);
	return b;
}

int main(int argc, char **argv) {
	printf("pid %d\nppid %d\nuid %d\n", getpid(), getppid(), getuid());
	struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0};
	struct __user_cap_data_struct c[2];
	memset(c, 0, sizeof c);
	if (syscall(SYS_capget, &h, c) != 0)
		printf("capget error:%d\n", errno);
	printf("effective %x%08x\npermitted %x%08x\ninheritable %x%08x\n", c[1].effective,
	       c[0].effective, c[1].permitted, c[0].permitted, c[1].inheritable, c[0].inheritable);
	int bounding = 0, ambient = 0;
	for (int n = 0; n < 64; n++) {
		if (prctl(PR_CAPBSET_READ, n, 0, 0, 0) == 1)
			bounding++;
		if (prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_IS_SET, n, 0, 0) == 1)
			ambient++;
	}
	printf("bounding %d\nambient %d\n", bounding, ambient);
	printf("no_new_privs %d\n", prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0));
	printf("descriptors");
	for (int fd = 3; fd < 4096; fd++)
		if (fcntl(fd, F_GETFD) >= 0)
			printf(" %d", fd);
	printf("\n");
	entries("root", "/");
	entries("dev", "/dev");
	printf("kill_1 %s\n", err(kill(1, 0)));
	printf("kill_all %s\n", err(kill(-1, 0)));
	printf("init_module %s\n", err(syscall(SYS_init_module, "", 0UL, "")));
	int env = 0;
	for (char **e = environ; *e; e++)
		env++;
	printf("environment %d\nargv", env);
	for (int i = 0; i < argc; i++)
		printf(" %s", argv[i]);
	printf("\n");
	return 0;
}
