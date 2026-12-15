// SPDX-License-Identifier: CDDL-1.0
/*
 * skyzfs-reguid: the offline session of a clone (design section 5.4,
 * the M3 notes N4), as a spike. It links libzpool from a pinned OpenZFS
 * release statically and is built against that tree (build.sh); no
 * SkyZFS code is linked with it.
 *
 *   skyzfs-reguid run CONFIG DEVICE_NUMBER EXPECTED_POOL_GUID NEW_POOL_GUID
 *	NEW_NAME
 *	Import the pool from CONFIG (a packed XDR nvlist written by its
 *	caller, never assembled here) with a missing log device allowed;
 *	remove every log device; let the import empty the pool's own lists
 *	of cache and spare devices; refuse unless the root vdev is then
 *	healthy; change the pool's GUID to NEW_POOL_GUID; wait for the
 *	sync; read back from the pool's MOS how many entries its log,
 *	cache and spare lists hold, and refuse unless none; export under
 *	NEW_NAME. Refuses a pool with a checkpoint, and a pool with an
 *	active feature this release does not know (spa_import's own
 *	check; zfeature_checks_disable is not set). Prints one line per
 *	step.
 *
 *	CONFIG must name one leaf, the clone, which is not a log device
 *	(every other top-level vdev "missing" or a hole), and give the root vdev empty "spares" and
 *	"l2cache" arrays. DEVICE_NUMBER is MAJOR:MINOR, the clone's
 *	device number: the leaf's path must lead to a block device with
 *	that st_rdev, checked with stat(2) before kernel_init, so a wrong
 *	file is refused before spa_import and is never opened (design
 *	section 5.4: the clone is identified by its device number, not by
 *	its path; ZFS cannot tell it from the original's data device).
 *
 *	libzpool opens files only through zfs_file_open, which this
 *	program wraps at link time (-Wl,--wrap=zfs_file_open): any path but
 *	the one leaf's is refused with ENOENT, before it is opened, and
 *	printed as "resolver\trefused\t<path>"; the leaf's path is opened
 *	with O_EXCL, which a block device refuses with EBUSY while anything
 *	holds it exclusively (a pool the kernel imported on it), then
 *	checked with fstat(2) against DEVICE_NUMBER and closed and refused
 *	with ENXIO if it differs. The pool's own configuration
 *	(MOS) names the original pool's devices, and libzpool opens the
 *	cache and spare devices it names during the load, before CONFIG's
 *	lists could replace them, so a configuration alone cannot keep
 *	them closed (N4, case E of trials.sh); this resolver does, inside
 *	the process, and the private mount namespace does outside it.
 *	The wrap covers leaf opens only: libzpool's own reads (a cache
 *	file at kernel_init, the random devices) are not made through
 *	zfs_file_open, and only the namespace guards those. The build
 *	named skyzfs-reguid-unguarded leaves the wrapper out (the checks
 *	before kernel_init stay); trials.sh uses it for its negative
 *	controls only.
 *
 * For the spike and its tests only, not for the agent, and only in the
 * build named skyzfs-reguid-trials (SKYZFS_REGUID_TRIALS, built without
 * the resolver): the builds skyzfs-reguid and skyzfs-reguid-unguarded
 * have no subcommand but run (design section 5.4: the agent writes
 * the configuration with its own codec), and the trials build has no
 * run (build.sh checks both).
 *
 *   skyzfs-reguid create NAME DATA LOG [CACHE [SPARE]]
 *	Create a pool in userland on DATA and LOG, the second as its log
 *	device, optionally with a cache and a spare device, and export it.
 *	A path that is a block device becomes a leaf of type "disk", any
 *	other a leaf of type "file". Prints the pool's and the devices'
 *	GUIDs.
 *
 *   skyzfs-reguid create-mirror NAME DATA OLD_LOG LOG_A LOG_B
 *	The same with DATA and OLD_LOG, then remove OLD_LOG (a hole at
 *	its id) and add a mirror of LOG_A and LOG_B as the log device
 *	(trial case M), and export it.
 *
 *   skyzfs-reguid config DEVICE OUT LEAF_PATH [ID:GUID:TYPE:PATH]
 *	Read DEVICE's label and write OUT: the configuration an import
 *	would assemble from it, with the data leaf's path set to LEAF_PATH
 *	and its phys_path, devid and enclosure path removed, and empty
 *	"spares" and "l2cache" arrays under the root vdev. Every other
 *	top-level vdev is the "missing" placeholder an import uses. The
 *	agent writes this configuration with its own codec
 *	(crates/skyzfs-nvlist); this subcommand is how the spike tries
 *	the forms, and what the codec's goldens of the configuration come
 *	from. ID:GUID:TYPE:PATH adds a second leaf there (TYPE "disk" or
 *	"file"), a configuration that run refuses: trial case L.
 *
 *   skyzfs-reguid golden OUT
 *	Write OUT: a list with every type crates/skyzfs-nvlist takes,
 *	packed by libnvpair, the golden its tests compare their encoding
 *	with (crates/skyzfs-nvlist/golden/README.md).
 *
 *   skyzfs-reguid repack IN OUT
 *	Unpack IN with libnvpair and pack it again into OUT; the codec's
 *	test libnvpair_reads_and_repacks_what_the_codec_writes uses it.
 *
 * Output lines: "<step>\tok\t..." or "<step>\tfailed\t<error>", and
 * the resolver's "resolver\trefused\t<path>[\t<why>]". Exit 0 when every
 * step was ok, 1 on a refusal or a failed step, 2 on a usage error (a
 * subcommand this build does not have, a wrong count of arguments, or a
 * GUID or MAJOR:MINOR that does not parse: MAJOR and MINOR are decimal
 * digits, each below 2^32, and a GUID is decimal digits below 2^64).
 *
 * The environment is cleared first: libzpool reads ZFS_HOSTID (the
 * hostid it writes), LIBZPOOL_PANIC_STOP (a panic then stops the whole
 * process group) and ZFS_STACK_SIZE, and none of the caller's may
 * reach the session.
 */

#include <sys/zfs_context.h>
#include <sys/spa.h>
#include <sys/spa_impl.h>
#include <sys/vdev_impl.h>
#include <sys/vdev_removal.h>
#include <sys/dmu.h>
#include <sys/zap.h>
#include <sys/txg.h>
#include <sys/fs/zfs.h>
#include <sys/nvpair.h>
#include <zfeature_common.h>
#include <libzutil.h>
#include <stdio.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>

static int
failed(const char *step, int err)
{
	(void) printf("%s\tfailed\t%s\n", step, strerror(err));
	(void) fflush(stdout);
	return (1);
}

#ifndef SKYZFS_REGUID_TRIALS
/*
 * A GUID, in decimal digits only, as zpool and zfs print one: a leading
 * zero does not make it octal ("010" is ten), and no 0x, sign or space
 * is taken (strtoull takes a sign and leading space, and would read "-1"
 * as 2^64 - 1).
 */
static int
parse_u64(const char *s, uint64_t *out)
{
	char *end;

	if (*s < '0' || *s > '9')
		return (EINVAL);
	errno = 0;
	*out = strtoull(s, &end, 10);
	return (errno != 0 || *end != '\0') ? EINVAL : 0;
}

/*
 * MAJOR:MINOR, two decimal numbers that each fit an unsigned int (what
 * major(3) and minor(3) give), digits only. sscanf's %u took a sign
 * and wrapped a number past UINT_MAX, so 4294967303:4 read as 7:4.
 */
static int
parse_dev(const char *s, unsigned int *maj, unsigned int *min)
{
	unsigned long long n[2];
	char *end;

	for (int i = 0; i < 2; i++) {
		if (*s < '0' || *s > '9')
			return (EINVAL);
		errno = 0;
		n[i] = strtoull(s, &end, 10);
		if (errno != 0 || n[i] > UINT_MAX ||
		    *end != (i == 0 ? ':' : '\0'))
			return (EINVAL);
		s = end + 1;
	}
	*maj = (unsigned int)n[0];
	*min = (unsigned int)n[1];
	return (0);
}
#endif

/*
 * Keeps libzpool away from every cache file. By default kernel_init
 * loads /etc/zfs/zpool.cache (or /boot/zfs/zpool.cache) into this
 * process's namespace, and each configuration change rewrites the
 * pool's cache files: /etc/zfs/zpool.cache is opened O_TRUNC and
 * written with this process's pools only, or unlinked when none of
 * them names it, which on a node outside a private mount namespace
 * drops the original pool from the host's cache file (seen in the
 * spike: one unlink and three stats with cachefile=none alone).
 *
 * Three layers: spa_config_path is the empty path, which no open,
 * write or unlink can reach; the import's altroot leaves the pool no
 * default cache-file entry; and cachefile=none adds none. The read
 * of /boot/zfs/zpool.cache when the first path fails is not avoided
 * (it is absent on Linux); the private mount namespace is what keeps
 * that file out of reach.
 */
static void
no_cache_file(void)
{
	spa_config_path = (char *)"";
}

/*
 * The resolver: the clone's path, the one leaf of the configuration the
 * caller wrote, may be opened, and only when what it opens is the block
 * device with the clone's device number.
 */
#ifndef SKYZFS_REGUID_TRIALS
/*
 * A copy, not a pointer into the configuration: run frees that as soon
 * as spa_import returns, and the wrapper compares every later open with
 * this path.
 */
static char *clone_path;
static unsigned int clone_major, clone_minor;

static boolean_t
is_clone(const struct stat *st)
{
	return (S_ISBLK(st->st_mode) && major(st->st_rdev) == clone_major &&
	    minor(st->st_rdev) == clone_minor);
}
#endif

extern int __real_zfs_file_open(const char *, int, int, zfs_file_t **);
int __wrap_zfs_file_open(const char *, int, int, zfs_file_t **);

int
__wrap_zfs_file_open(const char *path, int flags, int mode,
    zfs_file_t **fpp)
{
#ifndef SKYZFS_REGUID_UNGUARDED
	struct stat st;
	int err;

	if (clone_path == NULL || strcmp(path, clone_path) != 0) {
		(void) printf("resolver\trefused\t%s\n", path);
		return (ENOENT);
	}
	/*
	 * O_EXCL: on a block device, the open fails with EBUSY while
	 * anything holds the device exclusively, a pool the kernel has
	 * imported on it above all, so the session never writes under
	 * the kernel. libzpool opens the leaf once at a time, so its own
	 * opens do not conflict.
	 */
	if ((err = __real_zfs_file_open(path, flags | O_EXCL, mode, fpp)) != 0) {
		(void) printf("resolver\trefused\t%s\topen: %s\n", path,
		    strerror(err));
		return (err);
	}
	if (fstat((*fpp)->f_fd, &st) != 0 || !is_clone(&st)) {
		(void) printf("resolver\trefused\t%s\tnot the device %u:%u\n",
		    path, clone_major, clone_minor);
		zfs_file_close(*fpp);
		*fpp = NULL;
		return (ENXIO);
	}
	return (0);
#else
	int err = __real_zfs_file_open(path, flags, mode, fpp);
#ifdef SKYZFS_REGUID_TRIALS
	/*
	 * libzpool opens a block device with O_DIRECT, and aborts, saying
	 * nothing, when a read or write of it fails with EINVAL. Creating a
	 * pool reads 512 bytes into a buffer that is not 512-aligned, which
	 * some kernels refuse under O_DIRECT (the runners' do; 6.18 takes
	 * it). The trials build creates the original pool on loop devices
	 * (cases P and I), so it clears O_DIRECT and uses the page cache;
	 * libzpool's flushes are fsync(2) either way. Only `create` and
	 * `create-mirror` open devices in this build, which has no `run`;
	 * `run`, in the other two, keeps libzpool's O_DIRECT.
	 */
	if (err == 0) {
		int fl = fcntl((*fpp)->f_fd, F_GETFL);
		if (fl != -1 && (fl & O_DIRECT) != 0 &&
		    fcntl((*fpp)->f_fd, F_SETFL, fl & ~O_DIRECT) != 0) {
			err = errno;
			zfs_file_close(*fpp);
			*fpp = NULL;
		}
	}
#endif
	return (err);
#endif
}

#ifndef SKYZFS_REGUID_TRIALS
/*
 * The path of the configuration's one leaf: CONFIG's tree must have
 * exactly one vdev with a path, of type "disk" or "file", directly
 * under the root; every other top-level vdev is "missing" or a hole.
 * Anything else (a second leaf, an interior vdev, a tree whose own type
 * is not "root") is refused, so that the resolver's one path is the
 * clone's. So is a leaf with is_log set: the clone is a copy of the
 * pool's data device, and a configuration whose one leaf is a log names
 * a copy of the original's log (trial case O). *WHY says which.
 */
static const char *
one_leaf(nvlist_t *tree, const char **why)
{
	nvlist_t **child;
	uint_t children;
	const char *type, *path, *leaf = NULL;
	uint64_t is_log;

	*why = "not one leaf";
	if (nvlist_lookup_string(tree, ZPOOL_CONFIG_TYPE, &type) != 0 ||
	    strcmp(type, VDEV_TYPE_ROOT) != 0)
		return (NULL);
	if (nvlist_lookup_nvlist_array(tree, ZPOOL_CONFIG_CHILDREN, &child,
	    &children) != 0)
		return (NULL);
	for (uint_t c = 0; c < children; c++) {
		if (nvlist_lookup_string(child[c], ZPOOL_CONFIG_TYPE,
		    &type) != 0)
			return (NULL);
		if (strcmp(type, VDEV_TYPE_MISSING) == 0 ||
		    strcmp(type, VDEV_TYPE_HOLE) == 0)
			continue;
		if ((strcmp(type, VDEV_TYPE_DISK) != 0 &&
		    strcmp(type, VDEV_TYPE_FILE) != 0) ||
		    nvlist_exists(child[c], ZPOOL_CONFIG_CHILDREN) ||
		    nvlist_lookup_string(child[c], ZPOOL_CONFIG_PATH,
		    &path) != 0 || leaf != NULL)
			return (NULL);
		/*
		 * A top-level log is a disk or file vdev with is_log set: the
		 * one leaf is the pool's data device, never a log (trial
		 * case O).
		 */
		if (nvlist_lookup_uint64(child[c], ZPOOL_CONFIG_IS_LOG,
		    &is_log) == 0 && is_log != 0) {
			*why = "the leaf is a log device";
			return (NULL);
		}
		leaf = path;
	}
	return (leaf);
}

/* The root's NAME array is there and empty. */
static boolean_t
empty_array(nvlist_t *tree, const char *name)
{
	nvlist_t **list;
	uint_t n;

	return (nvlist_lookup_nvlist_array(tree, name, &list, &n) == 0 &&
	    n == 0);
}
#endif /* !SKYZFS_REGUID_TRIALS */

#ifdef SKYZFS_REGUID_TRIALS
/* A leaf of type "disk" for a block device, "file" for anything else. */
static nvlist_t *
leaf_of(const char *path)
{
	nvlist_t *leaf = fnvlist_alloc();
	struct stat st;

	fnvlist_add_string(leaf, ZPOOL_CONFIG_TYPE,
	    stat(path, &st) == 0 && S_ISBLK(st.st_mode) ?
	    VDEV_TYPE_DISK : VDEV_TYPE_FILE);
	fnvlist_add_string(leaf, ZPOOL_CONFIG_PATH, path);
	return (leaf);
}

static void
print_vdevs(spa_t *spa)
{
	vdev_t *rvd = spa->spa_root_vdev;

	for (uint64_t c = 0; c < rvd->vdev_children; c++) {
		vdev_t *tvd = rvd->vdev_child[c];
		(void) printf("vdev\tok\tid=%llu\tguid=%llu\tlog=%llu\t"
		    "hole=%d\ttype=%s\tpath=%s\n", (u_longlong_t)tvd->vdev_id,
		    (u_longlong_t)tvd->vdev_guid,
		    (u_longlong_t)tvd->vdev_islog, tvd->vdev_ishole,
		    tvd->vdev_ops->vdev_op_type,
		    tvd->vdev_path != NULL ? tvd->vdev_path : "-");
	}
}

static void
print_aux(const char *what, spa_aux_vdev_t *sav)
{
	for (int i = 0; i < sav->sav_count; i++) {
		vdev_t *vd = sav->sav_vdevs[i];
		(void) printf("%s	ok	guid=%llu	path=%s\n", what,
		    (u_longlong_t)vd->vdev_guid,
		    vd->vdev_path != NULL ? vd->vdev_path : "-");
	}
}

/*
 * A pool for the userland trials: a data device and a log device as
 * top-level vdevs, and optionally a cache and a spare device. With
 * MIRROR_A and MIRROR_B, the log is then removed (a hole at its id) and
 * a mirror of the two added as the log.
 */
static int
create(const char *name, const char *data, const char *log,
    const char *cache, const char *spare, const char *mirror_a,
    const char *mirror_b)
{
	nvlist_t *root, *child[2], *aux;
	spa_t *spa;
	int err;

	no_cache_file();
	kernel_init(SPA_MODE_READ | SPA_MODE_WRITE);
	for (int c = 0; c < 2; c++) {
		child[c] = leaf_of(c == 0 ? data : log);
		fnvlist_add_uint64(child[c], ZPOOL_CONFIG_ASHIFT, 12);
		fnvlist_add_uint64(child[c], ZPOOL_CONFIG_IS_LOG, c == 1);
	}
	root = fnvlist_alloc();
	fnvlist_add_string(root, ZPOOL_CONFIG_TYPE, VDEV_TYPE_ROOT);
	fnvlist_add_nvlist_array(root, ZPOOL_CONFIG_CHILDREN,
	    (const nvlist_t **)child, 2);
	if (cache != NULL) {
		aux = leaf_of(cache);
		fnvlist_add_nvlist_array(root, ZPOOL_CONFIG_L2CACHE,
		    (const nvlist_t **)&aux, 1);
		fnvlist_free(aux);
	}
	if (spare != NULL) {
		aux = leaf_of(spare);
		fnvlist_add_nvlist_array(root, ZPOOL_CONFIG_SPARES,
		    (const nvlist_t **)&aux, 1);
		fnvlist_free(aux);
	}
	err = spa_create(name, root, NULL, NULL, NULL);
	fnvlist_free(child[0]);
	fnvlist_free(child[1]);
	fnvlist_free(root);
	if (err != 0)
		return (failed("create", err));
	if ((err = spa_open(name, &spa, FTAG)) != 0)
		return (failed("open", err));
	(void) printf("create\tok\tpool_guid=%llu\n",
	    (u_longlong_t)spa_guid(spa));

	if (mirror_a != NULL) {
		uint64_t old = spa->spa_root_vdev->vdev_child[1]->vdev_guid;
		nvlist_t *mirror, *side[2];

		if ((err = spa_vdev_remove(spa, old, B_FALSE)) != 0)
			return (failed("remove-log", err));
		(void) printf("remove-log\tok\tguid=%llu\n", (u_longlong_t)old);
		side[0] = leaf_of(mirror_a);
		side[1] = leaf_of(mirror_b);
		mirror = fnvlist_alloc();
		fnvlist_add_string(mirror, ZPOOL_CONFIG_TYPE, VDEV_TYPE_MIRROR);
		fnvlist_add_nvlist_array(mirror, ZPOOL_CONFIG_CHILDREN,
		    (const nvlist_t **)side, 2);
		fnvlist_add_uint64(mirror, ZPOOL_CONFIG_ASHIFT, 12);
		fnvlist_add_uint64(mirror, ZPOOL_CONFIG_IS_LOG, 1);
		root = fnvlist_alloc();
		fnvlist_add_string(root, ZPOOL_CONFIG_TYPE, VDEV_TYPE_ROOT);
		fnvlist_add_nvlist_array(root, ZPOOL_CONFIG_CHILDREN,
		    (const nvlist_t **)&mirror, 1);
		err = spa_vdev_add(spa, root, B_FALSE);
		fnvlist_free(side[0]);
		fnvlist_free(side[1]);
		fnvlist_free(mirror);
		fnvlist_free(root);
		if (err != 0)
			return (failed("add-mirror", err));
		txg_wait_synced(spa_get_dsl(spa), 0);
		(void) printf("add-mirror\tok\n");
	}
	print_vdevs(spa);
	print_aux("cache", &spa->spa_l2cache);
	print_aux("spare", &spa->spa_spares);
	spa_close(spa, FTAG);
	if ((err = spa_export(name, NULL, B_FALSE, B_FALSE)) != 0)
		return (failed("export", err));
	(void) printf("export\tok\n");
	kernel_fini();
	return (0);
}

static int
write_config(const char *device, const char *out, const char *leaf_path,
    const char *extra_leaf)
{
	nvlist_t *label, *top, *config, *rootv, **child;
	uint64_t children, top_id, pool_guid;
	int fd, num, err;
	char *packed = NULL;
	size_t len = 0;

	if ((fd = open(device, O_RDONLY)) < 0)
		return (failed("label", errno));
	err = zpool_read_label(fd, &label, &num);
	(void) close(fd);
	if (err != 0 || label == NULL)
		return (failed("label", err != 0 ? errno : ENOENT));
	(void) printf("label\tok\tcopies=%d\n", num);

	top = fnvlist_dup(fnvlist_lookup_nvlist(label,
	    ZPOOL_CONFIG_VDEV_TREE));
	if (nvlist_exists(top, ZPOOL_CONFIG_CHILDREN)) {
		/* The spike handles a top-level vdev that is one leaf. */
		return (failed("label", ENOTSUP));
	}
	fnvlist_add_string(top, ZPOOL_CONFIG_PATH, leaf_path);
	(void) nvlist_remove_all(top, ZPOOL_CONFIG_PHYS_PATH);
	(void) nvlist_remove_all(top, ZPOOL_CONFIG_DEVID);
	(void) nvlist_remove_all(top, ZPOOL_CONFIG_VDEV_ENC_SYSFS_PATH);

	children = fnvlist_lookup_uint64(label, ZPOOL_CONFIG_VDEV_CHILDREN);
	top_id = fnvlist_lookup_uint64(top, ZPOOL_CONFIG_ID);
	pool_guid = fnvlist_lookup_uint64(label, ZPOOL_CONFIG_POOL_GUID);
	if (top_id >= children)
		return (failed("label", EINVAL));

	child = calloc(children, sizeof (nvlist_t *));
	if (child == NULL)
		return (failed("config", ENOMEM));
	child[top_id] = top;
	if (extra_leaf != NULL) {
		u_longlong_t id, guid;
		char type[16], path[4096];

		if (sscanf(extra_leaf, "%llu:%llu:%15[a-z]:%4095s", &id, &guid,
		    type, path) != 4 || id >= children || id == top_id ||
		    (strcmp(type, VDEV_TYPE_DISK) != 0 &&
		    strcmp(type, VDEV_TYPE_FILE) != 0))
			return (failed("config", EINVAL));
		child[id] = fnvlist_alloc();
		fnvlist_add_string(child[id], ZPOOL_CONFIG_TYPE, type);
		fnvlist_add_uint64(child[id], ZPOOL_CONFIG_ID, id);
		fnvlist_add_uint64(child[id], ZPOOL_CONFIG_GUID, guid);
		fnvlist_add_string(child[id], ZPOOL_CONFIG_PATH, path);
		fnvlist_add_uint64(child[id], ZPOOL_CONFIG_IS_LOG, 1);
	}
	for (uint64_t c = 0; c < children; c++) {
		if (child[c] != NULL)
			continue;
		child[c] = fnvlist_alloc();
		fnvlist_add_string(child[c], ZPOOL_CONFIG_TYPE,
		    VDEV_TYPE_MISSING);
		fnvlist_add_uint64(child[c], ZPOOL_CONFIG_ID, c);
		fnvlist_add_uint64(child[c], ZPOOL_CONFIG_GUID, 0);
	}
	rootv = fnvlist_alloc();
	fnvlist_add_string(rootv, ZPOOL_CONFIG_TYPE, VDEV_TYPE_ROOT);
	fnvlist_add_uint64(rootv, ZPOOL_CONFIG_ID, 0);
	fnvlist_add_uint64(rootv, ZPOOL_CONFIG_GUID, pool_guid);
	fnvlist_add_nvlist_array(rootv, ZPOOL_CONFIG_CHILDREN,
	    (const nvlist_t **)child, children);
	/* spa_import installs these: the clone's lists are written empty. */
	fnvlist_add_nvlist_array(rootv, ZPOOL_CONFIG_SPARES, NULL, 0);
	fnvlist_add_nvlist_array(rootv, ZPOOL_CONFIG_L2CACHE, NULL, 0);

	config = fnvlist_alloc();
	fnvlist_add_uint64(config, ZPOOL_CONFIG_VERSION,
	    fnvlist_lookup_uint64(label, ZPOOL_CONFIG_VERSION));
	fnvlist_add_string(config, ZPOOL_CONFIG_POOL_NAME,
	    fnvlist_lookup_string(label, ZPOOL_CONFIG_POOL_NAME));
	fnvlist_add_uint64(config, ZPOOL_CONFIG_POOL_STATE,
	    fnvlist_lookup_uint64(label, ZPOOL_CONFIG_POOL_STATE));
	fnvlist_add_uint64(config, ZPOOL_CONFIG_POOL_TXG,
	    fnvlist_lookup_uint64(label, ZPOOL_CONFIG_POOL_TXG));
	fnvlist_add_uint64(config, ZPOOL_CONFIG_POOL_GUID, pool_guid);
	fnvlist_add_uint64(config, ZPOOL_CONFIG_VDEV_CHILDREN, children);
	fnvlist_add_nvlist(config, ZPOOL_CONFIG_VDEV_TREE, rootv);

	if ((err = nvlist_pack(config, &packed, &len, NV_ENCODE_XDR, 0)) != 0)
		return (failed("config", err));
	if ((fd = open(out, O_WRONLY | O_CREAT | O_TRUNC, 0600)) < 0)
		return (failed("config", errno));
	if (write(fd, packed, len) != (ssize_t)len || fsync(fd) != 0) {
		err = errno;
		(void) close(fd);
		return (failed("config", err));
	}
	(void) close(fd);
	(void) printf("config\tok\tpool_guid=%llu\tchildren=%llu\tbytes=%zu\n",
	    (u_longlong_t)pool_guid, (u_longlong_t)children, len);
	return (0);
}

/* A list of lists DEPTH deep, its innermost {"leaf": 1}. */
static nvlist_t *
nested(int depth)
{
	nvlist_t *list = fnvlist_alloc();

	fnvlist_add_uint64(list, "leaf", 1);
	for (int i = 0; i < depth; i++) {
		nvlist_t *outer = fnvlist_alloc();
		fnvlist_add_nvlist(outer, "in", list);
		fnvlist_free(list);
		list = outer;
	}
	return (list);
}

/*
 * The list crates/skyzfs-nvlist's tests build (golden_list), packed by
 * libnvpair: every type the codec takes, each edge of the padding and of
 * the arrays.
 */
static int
write_golden(const char *out)
{
	nvlist_t *inner, *empty, *deep, *list;
	const nvlist_t *pair[2];
	uint64_t words[3] = { 1, 2, UINT64_MAX };
	char *packed = NULL;
	size_t len = 0;
	int fd, err;

	inner = fnvlist_alloc();
	fnvlist_add_uint64(inner, "x", 7);
	fnvlist_add_string(inner, "y", "why");
	empty = fnvlist_alloc();
	deep = nested(19);

	list = fnvlist_alloc();
	fnvlist_add_boolean(list, "flag");
	fnvlist_add_boolean_value(list, "true", B_TRUE);
	fnvlist_add_boolean_value(list, "false", B_FALSE);
	fnvlist_add_uint64(list, "zero", 0);
	fnvlist_add_uint64(list, "max", UINT64_MAX);
	fnvlist_add_string(list, "s0", "");
	fnvlist_add_string(list, "s1", "a");
	fnvlist_add_string(list, "s2", "ab");
	fnvlist_add_string(list, "s3", "abc");
	fnvlist_add_string(list, "s4", "abcd");
	fnvlist_add_string(list, "s5", "abcde");
	fnvlist_add_uint64(list, "a name of twenty-nine bytes..", 29);
	fnvlist_add_uint64_array(list, "words", words, 3);
	fnvlist_add_uint64_array(list, "nowords", NULL, 0);
	fnvlist_add_nvlist(list, "inner", inner);
	fnvlist_add_nvlist(list, "empty", empty);
	pair[0] = inner;
	pair[1] = empty;
	fnvlist_add_nvlist_array(list, "lists", pair, 2);
	fnvlist_add_nvlist_array(list, "nolists", NULL, 0);
	fnvlist_add_nvlist(list, "deep", deep);
	fnvlist_add_string(list, "utf8", "\xc3\xa9t\xc3\xa9");

	if ((err = nvlist_pack(list, &packed, &len, NV_ENCODE_XDR, 0)) != 0)
		return (failed("golden", err));
	if ((fd = open(out, O_WRONLY | O_CREAT | O_TRUNC, 0644)) < 0)
		return (failed("golden", errno));
	if (write(fd, packed, len) != (ssize_t)len || fsync(fd) != 0) {
		err = errno;
		(void) close(fd);
		return (failed("golden", err));
	}
	(void) close(fd);
	(void) printf("golden\tok\tbytes=%zu\n", len);
	return (0);
}

static int read_config(const char *, nvlist_t **);

/*
 * Unpack IN with libnvpair and pack it again into OUT: how the codec's
 * tests show that libnvpair reads what the codec writes, and writes it
 * back the same.
 */
static int
repack(const char *in, const char *out)
{
	nvlist_t *list;
	char *packed = NULL;
	size_t len = 0;
	int fd, err;

	if ((err = read_config(in, &list)) != 0)
		return (failed("unpack", err));
	if ((err = nvlist_pack(list, &packed, &len, NV_ENCODE_XDR, 0)) != 0)
		return (failed("pack", err));
	if ((fd = open(out, O_WRONLY | O_CREAT | O_TRUNC, 0644)) < 0)
		return (failed("pack", errno));
	if (write(fd, packed, len) != (ssize_t)len) {
		err = errno;
		(void) close(fd);
		return (failed("pack", err));
	}
	(void) close(fd);
	(void) printf("repack\tok\tbytes=%zu\n", len);
	return (0);
}
#endif /* SKYZFS_REGUID_TRIALS */

static int
read_config(const char *path, nvlist_t **config)
{
	struct stat st;
	char *buf;
	int fd, err = 0;

	if ((fd = open(path, O_RDONLY)) < 0)
		return (errno);
	if (fstat(fd, &st) != 0 || st.st_size <= 0 || st.st_size > (1 << 20)) {
		(void) close(fd);
		return (EINVAL);
	}
	if ((buf = malloc(st.st_size)) == NULL) {
		(void) close(fd);
		return (ENOMEM);
	}
	if (read(fd, buf, st.st_size) != st.st_size)
		err = EIO;
	(void) close(fd);
	if (err == 0)
		err = nvlist_unpack(buf, st.st_size, config, 0);
	free(buf);
	return (err);
}

#ifndef SKYZFS_REGUID_TRIALS
/*
 * A packed nvlist object of the MOS, as spa.c's load_nvlist reads one
 * (that function is static there).
 */
static int
mos_nvlist(spa_t *spa, uint64_t obj, nvlist_t **value)
{
	dmu_buf_t *db;
	char *packed;
	uint64_t nvsize;
	int err;

	if ((err = dmu_bonus_hold(spa_meta_objset(spa), obj, FTAG, &db)) != 0)
		return (err);
	nvsize = *(uint64_t *)db->db_data;
	dmu_buf_rele(db, FTAG);
	if (nvsize == 0 || nvsize > (1 << 24))
		return (EINVAL);
	packed = vmem_alloc(nvsize, KM_SLEEP);
	err = dmu_read(spa_meta_objset(spa), obj, 0, nvsize, packed,
	    DMU_READ_NO_PREFETCH);
	if (err == 0)
		err = nvlist_unpack(packed, nvsize, value, 0);
	vmem_free(packed, nvsize);
	return (err);
}

/*
 * The number of entries of the MOS's cache or spare list (ENTRY is
 * DMU_POOL_L2CACHE or DMU_POOL_SPARES, ARRAY the array inside), as the
 * last sync wrote it: what any later import of the clone, a kernel
 * tryimport included, would open. No list object is no entry; a list
 * object without its array (OpenZFS's loaders require it, and its sync
 * writes it, empty when there are none) is an error, never zero.
 */
static int
mos_aux_count(spa_t *spa, const char *entry, const char *array,
    uint_t *count)
{
	nvlist_t *list, **items;
	uint64_t obj;
	int err;

	err = zap_lookup(spa_meta_objset(spa), DMU_POOL_DIRECTORY_OBJECT,
	    entry, sizeof (uint64_t), 1, &obj);
	if (err == ENOENT) {
		*count = 0;
		return (0);
	}
	if (err != 0 || (err = mos_nvlist(spa, obj, &list)) != 0)
		return (err);
	err = nvlist_lookup_nvlist_array(list, array, &items, count);
	nvlist_free(list);
	return (err);
}

/*
 * The number of log devices in the vdev tree of the MOS's configuration
 * object, as the last sync wrote it (a removed log is a hole there).
 */
static int
mos_log_count(spa_t *spa, uint_t *count)
{
	nvlist_t *config, *tree, **child;
	uint64_t obj, islog;
	uint_t children;
	const char *type;
	int err;

	err = zap_lookup(spa_meta_objset(spa), DMU_POOL_DIRECTORY_OBJECT,
	    DMU_POOL_CONFIG, sizeof (uint64_t), 1, &obj);
	if (err != 0 || (err = mos_nvlist(spa, obj, &config)) != 0)
		return (err);
	*count = 0;
	if (nvlist_lookup_nvlist(config, ZPOOL_CONFIG_VDEV_TREE, &tree) != 0 ||
	    nvlist_lookup_nvlist_array(tree, ZPOOL_CONFIG_CHILDREN, &child,
	    &children) != 0) {
		nvlist_free(config);
		return (EINVAL);
	}
	for (uint_t c = 0; c < children; c++) {
		if (nvlist_lookup_string(child[c], ZPOOL_CONFIG_TYPE,
		    &type) == 0 && strcmp(type, VDEV_TYPE_HOLE) != 0 &&
		    nvlist_lookup_uint64(child[c], ZPOOL_CONFIG_IS_LOG,
		    &islog) == 0 && islog != 0)
			(*count)++;
	}
	nvlist_free(config);
	return (0);
}

static int
run(const char *config_path, const char *device, uint64_t expected,
    uint64_t newguid, char *newname)
{
	nvlist_t *config, *props, *tree;
	const char *leaf, *why;
	spa_t *spa;
	uint64_t guid;
	uint_t logs, cache, spares;
	struct stat st;
	int err;

	if (parse_dev(device, &clone_major, &clone_minor) != 0) {
		(void) fprintf(stderr, "skyzfs-reguid: MAJOR:MINOR expected, "
		    "not %s\n", device);
		return (2);
	}
	if ((err = read_config(config_path, &config)) != 0)
		return (failed("config", err));
	if (nvlist_lookup_uint64(config, ZPOOL_CONFIG_POOL_GUID, &guid) != 0)
		return (failed("config", EINVAL));
	if (guid != expected) {
		(void) printf("config\tfailed\tpool_guid=%llu, expected %llu\n",
		    (u_longlong_t)guid, (u_longlong_t)expected);
		return (1);
	}
	if (newguid == 0) {
		(void) printf("config\tfailed\tthe new pool GUID is 0\n");
		return (1);
	}
	if (newguid == guid) {
		(void) printf("config\tfailed\tthe new pool GUID is the "
		    "pool's own\n");
		return (1);
	}
	if (nvlist_lookup_nvlist(config, ZPOOL_CONFIG_VDEV_TREE, &tree) != 0)
		return (failed("config", EINVAL));
	if ((leaf = one_leaf(tree, &why)) == NULL) {
		(void) printf("config\tfailed\t%s\n", why);
		return (1);
	}
	if ((clone_path = strdup(leaf)) == NULL)
		return (failed("config", ENOMEM));
	if (!empty_array(tree, ZPOOL_CONFIG_SPARES) ||
	    !empty_array(tree, ZPOOL_CONFIG_L2CACHE)) {
		(void) printf("config\tfailed\tno empty spares and l2cache\n");
		return (1);
	}
	(void) printf("config\tok\tpool_guid=%llu\tleaf=%s\n",
	    (u_longlong_t)guid, clone_path);

	/* stat(2), not open(2): a wrong file is refused and never opened. */
	if (stat(clone_path, &st) != 0)
		return (failed("identity", errno));
	if (!is_clone(&st)) {
		(void) printf("identity\tfailed\t%s is %s %u:%u, not the "
		    "device %u:%u\n", clone_path,
		    S_ISBLK(st.st_mode) ? "the device" : "not a block device,",
		    major(st.st_rdev), minor(st.st_rdev), clone_major,
		    clone_minor);
		return (1);
	}
	(void) printf("identity\tok\tdevice=%u:%u\n", clone_major,
	    clone_minor);

	no_cache_file();
	kernel_init(SPA_MODE_READ | SPA_MODE_WRITE);
	props = fnvlist_alloc();	/* property names exist after kernel_init */
	fnvlist_add_string(props, zpool_prop_to_name(ZPOOL_PROP_ALTROOT), "/");
	fnvlist_add_string(props, zpool_prop_to_name(ZPOOL_PROP_CACHEFILE),
	    "none");
	err = spa_import(newname, config, props, ZFS_IMPORT_MISSING_LOG);
	fnvlist_free(config);
	fnvlist_free(props);
	if (err != 0)
		return (failed("import", err));
	(void) printf("import\tok\tname=%s\n", newname);
	if ((err = spa_open(newname, &spa, FTAG)) != 0)
		return (failed("open", err));

	if (spa_has_checkpoint(spa)) {
		(void) printf("checkpoint\tfailed\tthe pool has a checkpoint\n");
		spa_close(spa, FTAG);
		(void) spa_export(newname, NULL, B_FALSE, B_FALSE);
		return (1);
	}

	vdev_t *rvd = spa->spa_root_vdev;
	(void) printf("state\tok\troot=%llu\n",
	    (u_longlong_t)rvd->vdev_state);
	(void) printf("aux\tok\tcache=%d\tspare=%d\n",
	    spa->spa_l2cache.sav_count, spa->spa_spares.sav_count);
	for (uint64_t c = 0; c < rvd->vdev_children; c++) {
		vdev_t *tvd = rvd->vdev_child[c];
		if (!tvd->vdev_islog)
			continue;
		uint64_t lg = tvd->vdev_guid;
		(void) printf("log\tok\tid=%llu\tguid=%llu\tstate=%llu\n",
		    (u_longlong_t)c, (u_longlong_t)lg,
		    (u_longlong_t)tvd->vdev_state);
		if ((err = spa_vdev_remove(spa, lg, B_FALSE)) != 0)
			return (failed("remove-log", err));
		(void) printf("remove-log\tok\tguid=%llu\n", (u_longlong_t)lg);
	}

	rvd = spa->spa_root_vdev;
	if (rvd->vdev_state != VDEV_STATE_HEALTHY) {
		(void) printf("healthy\tfailed\troot=%llu\n",
		    (u_longlong_t)rvd->vdev_state);
		return (1);
	}
	(void) printf("healthy\tok\n");

	if ((err = spa_change_guid(spa, &newguid)) != 0)
		return (failed("reguid", err));
	txg_wait_synced(spa_get_dsl(spa), 0);
	(void) printf("reguid\tok\tpool_guid=%llu\n",
	    (u_longlong_t)spa_guid(spa));

	if ((err = mos_log_count(spa, &logs)) != 0 ||
	    (err = mos_aux_count(spa, DMU_POOL_L2CACHE, ZPOOL_CONFIG_L2CACHE,
	    &cache)) != 0 ||
	    (err = mos_aux_count(spa, DMU_POOL_SPARES, ZPOOL_CONFIG_SPARES,
	    &spares)) != 0)
		return (failed("lists", err));
	if (logs != 0 || cache != 0 || spares != 0) {
		(void) printf("lists\tfailed\tlog=%u\tcache=%u\tspare=%u\n",
		    logs, cache, spares);
		return (1);
	}
	(void) printf("lists\tok\tlog=0\tcache=0\tspare=0\n");
	spa_close(spa, FTAG);

	if ((err = spa_export(newname, NULL, B_FALSE, B_FALSE)) != 0)
		return (failed("export", err));
	(void) printf("export\tok\n");
	kernel_fini();
	return (0);
}
#endif /* !SKYZFS_REGUID_TRIALS */

int
main(int argc, char **argv)
{
#ifndef SKYZFS_REGUID_TRIALS
	uint64_t expected, newguid;
#endif

	if (clearenv() != 0)
		return (failed("environment", errno));
	(void) setvbuf(stdout, NULL, _IOLBF, 0);
#ifdef SKYZFS_REGUID_TRIALS
	if (argc >= 5 && argc <= 7 && strcmp(argv[1], "create") == 0)
		return (create(argv[2], argv[3], argv[4],
		    argc >= 6 ? argv[5] : NULL, argc == 7 ? argv[6] : NULL,
		    NULL, NULL));
	if (argc == 7 && strcmp(argv[1], "create-mirror") == 0)
		return (create(argv[2], argv[3], argv[4], NULL, NULL,
		    argv[5], argv[6]));
	if ((argc == 5 || argc == 6) && strcmp(argv[1], "config") == 0)
		return (write_config(argv[2], argv[3], argv[4],
		    argc == 6 ? argv[5] : NULL));
	if (argc == 4 && strcmp(argv[1], "repack") == 0)
		return (repack(argv[2], argv[3]));
	if (argc == 3 && strcmp(argv[1], "golden") == 0)
		return (write_golden(argv[2]));
#endif
#ifndef SKYZFS_REGUID_TRIALS
	if (argc == 7 && strcmp(argv[1], "run") == 0) {
		if (parse_u64(argv[4], &expected) != 0 ||
		    parse_u64(argv[5], &newguid) != 0)
			goto usage;
		return (run(argv[2], argv[3], expected, newguid, argv[6]));
	}
usage:
	(void) fputs("usage: skyzfs-reguid run CONFIG "
	    "MAJOR:MINOR EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME\n", stderr);
#else
	(void) fputs(
	    "usage: skyzfs-reguid create NAME DATA LOG [CACHE [SPARE]]\n"
	    "       skyzfs-reguid create-mirror NAME DATA OLD_LOG LOG_A "
	    "LOG_B\n"
	    "       skyzfs-reguid config DEVICE OUT LEAF_PATH "
	    "[ID:GUID:TYPE:PATH]\n"
	    "       skyzfs-reguid golden OUT\n"
	    "       skyzfs-reguid repack IN OUT\n", stderr);
#endif
	return (2);
}
