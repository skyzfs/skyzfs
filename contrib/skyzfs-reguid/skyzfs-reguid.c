// SPDX-License-Identifier: CDDL-1.0
/*
 * skyzfs-reguid: the offline session of a clone (design section 5.4,
 * the M3 notes N4), as a spike. It links libzpool from a pinned OpenZFS
 * release statically and is built against that tree (build.sh); no
 * SkyZFS code is linked with it.
 *
 *   skyzfs-reguid run CONFIG EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME
 *	Import the pool from CONFIG (a packed XDR nvlist written by its
 *	caller, never assembled here) with a missing log device allowed;
 *	remove every log, cache and spare device, and write the pool's
 *	own lists of cache and spare devices empty; refuse unless the root
 *	vdev is then healthy; change the pool's GUID to NEW_POOL_GUID;
 *	wait for the sync; export under NEW_NAME. Refuses a pool with a
 *	checkpoint. Prints one line per step.
 *
 *	libzpool opens files only through zfs_file_open, which this
 *	program wraps at link time (-Wl,--wrap=zfs_file_open): a path
 *	that is not a leaf's path in CONFIG is refused with ENOENT, before
 *	any stat or open, and printed as "resolver\trefused\t<path>".
 *	The pool's own configuration (MOS) names the original pool's
 *	devices, and libzpool opens the cache and spare devices it names
 *	during the load, before CONFIG's lists could replace them, so a
 *	configuration alone cannot keep them closed (N4, case E of
 *	trials.sh); this resolver does, inside the process, and the
 *	private mount namespace does outside it. The build named
 *	skyzfs-reguid-unguarded leaves the wrapper out; trials.sh uses it
 *	for its negative controls only.
 *
 * For the spike and its tests only, not for the agent:
 *
 *   skyzfs-reguid create NAME DATA_FILE LOG_FILE [CACHE_FILE [SPARE_FILE]]
 *	Create a pool in userland on two files, the second as its log
 *	device, optionally with a cache and a spare file, and export it.
 *	Prints the pool's and the devices' GUIDs.
 *
 *   skyzfs-reguid config DEVICE OUT LEAF_PATH [LOG_ID:LOG_GUID:TYPE:PATH]
 *	Read DEVICE's label and write OUT: the configuration an import
 *	would assemble from it, with the data leaf's path set to LEAF_PATH
 *	and its phys_path, devid and enclosure path removed. Every other
 *	top-level vdev is the "missing" placeholder an import uses, unless
 *	LOG_ID:LOG_GUID:TYPE:PATH names one leaf for it (TYPE is "disk"
 *	or "file", as the pool's own configuration names the log
 *	device). The agent writes this configuration with its own codec
 *	(N4); this subcommand is how the spike tries the forms, and what
 *	the codec's goldens of the configuration come from.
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
 * Output lines: "<step>\tok\t..." or "<step>\tfailed\t<error>". Exit 0
 * when every step was ok, 1 on a refusal or a failed step, 2 on a usage
 * error.
 */

#include <sys/zfs_context.h>
#include <sys/spa.h>
#include <sys/spa_impl.h>
#include <sys/vdev_impl.h>
#include <sys/vdev_removal.h>
#include <sys/dmu.h>
#include <sys/txg.h>
#include <sys/fs/zfs.h>
#include <sys/nvpair.h>
#include <zfeature_common.h>
#include <libzutil.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/stat.h>

static int
failed(const char *step, int err)
{
	(void) printf("%s\tfailed\t%s\n", step, strerror(err));
	(void) fflush(stdout);
	return (1);
}

static int
parse_u64(const char *s, uint64_t *out)
{
	char *end;

	errno = 0;
	*out = strtoull(s, &end, 0);
	return (errno != 0 || *s == '\0' || *end != '\0') ? EINVAL : 0;
}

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
 * The resolver: the leaf paths of the configuration the caller wrote,
 * and nothing else, may be opened.
 */
static char **allowed;
static uint_t nallowed;

static void
allow_path(const char *path)
{
	allowed = realloc(allowed, (nallowed + 1) * sizeof (char *));
	if (allowed == NULL || (allowed[nallowed] = strdup(path)) == NULL) {
		(void) fprintf(stderr, "out of memory\n");
		exit(1);
	}
	nallowed++;
}

static void
allow_leaves(nvlist_t *vdev)
{
	nvlist_t **child;
	uint_t children;
	const char *type, *path;

	if (nvlist_lookup_nvlist_array(vdev, ZPOOL_CONFIG_CHILDREN, &child,
	    &children) == 0) {
		for (uint_t c = 0; c < children; c++)
			allow_leaves(child[c]);
		return;
	}
	if (nvlist_lookup_string(vdev, ZPOOL_CONFIG_TYPE, &type) != 0 ||
	    strcmp(type, VDEV_TYPE_MISSING) == 0 ||
	    strcmp(type, VDEV_TYPE_HOLE) == 0 ||
	    nvlist_lookup_string(vdev, ZPOOL_CONFIG_PATH, &path) != 0)
		return;
	allow_path(path);
}

extern int __real_zfs_file_open(const char *, int, int, zfs_file_t **);
int __wrap_zfs_file_open(const char *, int, int, zfs_file_t **);

int
__wrap_zfs_file_open(const char *path, int flags, int mode,
    zfs_file_t **fpp)
{
#ifndef SKYZFS_REGUID_UNGUARDED
	for (uint_t i = 0; i < nallowed; i++) {
		if (strcmp(path, allowed[i]) == 0)
			return (__real_zfs_file_open(path, flags, mode, fpp));
	}
	(void) printf("resolver\trefused\t%s\n", path);
	return (ENOENT);
#else
	return (__real_zfs_file_open(path, flags, mode, fpp));
#endif
}

static nvlist_t *
file_leaf(const char *path)
{
	nvlist_t *leaf = fnvlist_alloc();

	fnvlist_add_string(leaf, ZPOOL_CONFIG_TYPE, VDEV_TYPE_FILE);
	fnvlist_add_string(leaf, ZPOOL_CONFIG_PATH, path);
	return (leaf);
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
 * A pool for the userland trials: a data file and a log file as
 * top-level vdevs, and optionally a cache file and a spare file.
 */
static int
create(const char *name, const char *data, const char *log,
    const char *cache, const char *spare)
{
	nvlist_t *root, *child[2], *aux;
	spa_t *spa;
	int err;

	no_cache_file();
	kernel_init(SPA_MODE_READ | SPA_MODE_WRITE);
	for (int c = 0; c < 2; c++) {
		child[c] = fnvlist_alloc();
		fnvlist_add_string(child[c], ZPOOL_CONFIG_TYPE,
		    VDEV_TYPE_FILE);
		fnvlist_add_string(child[c], ZPOOL_CONFIG_PATH,
		    c == 0 ? data : log);
		fnvlist_add_uint64(child[c], ZPOOL_CONFIG_ASHIFT, 12);
		fnvlist_add_uint64(child[c], ZPOOL_CONFIG_IS_LOG, c == 1);
	}
	root = fnvlist_alloc();
	fnvlist_add_string(root, ZPOOL_CONFIG_TYPE, VDEV_TYPE_ROOT);
	fnvlist_add_nvlist_array(root, ZPOOL_CONFIG_CHILDREN,
	    (const nvlist_t **)child, 2);
	if (cache != NULL) {
		aux = file_leaf(cache);
		fnvlist_add_nvlist_array(root, ZPOOL_CONFIG_L2CACHE,
		    (const nvlist_t **)&aux, 1);
		fnvlist_free(aux);
	}
	if (spare != NULL) {
		aux = file_leaf(spare);
		fnvlist_add_nvlist_array(root, ZPOOL_CONFIG_SPARES,
		    (const nvlist_t **)&aux, 1);
		fnvlist_free(aux);
	}
	allow_leaves(root);
	if (cache != NULL)
		allow_path(cache);
	if (spare != NULL)
		allow_path(spare);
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
	vdev_t *rvd = spa->spa_root_vdev;
	for (uint64_t c = 0; c < rvd->vdev_children; c++) {
		vdev_t *tvd = rvd->vdev_child[c];
		(void) printf("vdev\tok\tid=%llu\tguid=%llu\tlog=%llu\t"
		    "path=%s\n", (u_longlong_t)tvd->vdev_id,
		    (u_longlong_t)tvd->vdev_guid,
		    (u_longlong_t)tvd->vdev_islog,
		    tvd->vdev_path != NULL ? tvd->vdev_path : "-");
	}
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
    const char *log_leaf)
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
	if (log_leaf != NULL) {
		u_longlong_t id, guid;
		char type[16], path[4096];

		if (sscanf(log_leaf, "%llu:%llu:%15[a-z]:%4095s", &id, &guid,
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

/* Remove every vdev of an aux list (cache or spare devices). */
static int
remove_aux(spa_t *spa, spa_aux_vdev_t *sav, const char *what)
{
	while (sav->sav_count > 0) {
		uint64_t guid = sav->sav_vdevs[0]->vdev_guid;
		int err = spa_vdev_remove(spa, guid, B_FALSE);
		if (err != 0)
			return (failed(what, err));
		(void) printf("%s\tok\tguid=%llu\n", what, (u_longlong_t)guid);
	}
	return (0);
}

/*
 * The pool's own lists of cache and spare devices (MOS objects) name
 * the original pool's devices. spa_import opens them during the load
 * and then drops them from memory, keeping only the lists CONFIG gives
 * (none), but leaves the MOS objects as they were: a later import of
 * the clone, by the kernel on the node, would open the original's
 * cache and spare devices by those paths (case E of trials.sh, and its
 * second import). Marking a list for sync with no device in memory
 * makes the next sync write it empty (spa_sync_aux_dev); this reaches
 * into spa_aux_vdev_t, which the pinned OpenZFS release fixes.
 */
static void
empty_aux_list(spa_t *spa, spa_aux_vdev_t *sav, const char *what)
{
	if (sav->sav_object == 0) {
		(void) printf("%s\tok\tnone\n", what);
		return;
	}
	spa_config_enter(spa, SCL_ALL, FTAG, RW_WRITER);
	sav->sav_sync = B_TRUE;
	spa_config_exit(spa, SCL_ALL, FTAG);
	(void) printf("%s\tok\tobject=%llu\n", what,
	    (u_longlong_t)sav->sav_object);
}

static int
run(const char *config_path, uint64_t expected, uint64_t newguid,
    char *newname)
{
	nvlist_t *config, *props, *tree;
	spa_t *spa;
	uint64_t guid;
	int err;

	if ((err = read_config(config_path, &config)) != 0)
		return (failed("config", err));
	if (nvlist_lookup_uint64(config, ZPOOL_CONFIG_POOL_GUID, &guid) != 0)
		return (failed("config", EINVAL));
	if (guid != expected) {
		(void) printf("config\tfailed\tpool_guid=%llu, expected %llu\n",
		    (u_longlong_t)guid, (u_longlong_t)expected);
		return (1);
	}
	if (newguid == 0 || newguid == guid)
		return (failed("config", EINVAL));
	(void) printf("config\tok\tpool_guid=%llu\n", (u_longlong_t)guid);
	if (nvlist_lookup_nvlist(config, ZPOOL_CONFIG_VDEV_TREE, &tree) != 0)
		return (failed("config", EINVAL));
	allow_leaves(tree);
	for (uint_t i = 0; i < nallowed; i++)
		(void) printf("resolver\tok\tallowed=%s\n", allowed[i]);

	no_cache_file();
	kernel_init(SPA_MODE_READ | SPA_MODE_WRITE);
	props = fnvlist_alloc();	/* property names exist after kernel_init */
	fnvlist_add_string(props, zpool_prop_to_name(ZPOOL_PROP_ALTROOT), "/");
	fnvlist_add_string(props, zpool_prop_to_name(ZPOOL_PROP_CACHEFILE),
	    "none");
	zfeature_checks_disable = B_TRUE;
	err = spa_import(newname, config, props, ZFS_IMPORT_MISSING_LOG);
	zfeature_checks_disable = B_FALSE;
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
	if (remove_aux(spa, &spa->spa_l2cache, "remove-cache") != 0 ||
	    remove_aux(spa, &spa->spa_spares, "remove-spare") != 0)
		return (1);
	empty_aux_list(spa, &spa->spa_l2cache, "empty-cache-list");
	empty_aux_list(spa, &spa->spa_spares, "empty-spare-list");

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
	spa_close(spa, FTAG);

	if ((err = spa_export(newname, NULL, B_FALSE, B_FALSE)) != 0)
		return (failed("export", err));
	(void) printf("export\tok\n");
	kernel_fini();
	return (0);
}

int
main(int argc, char **argv)
{
	uint64_t expected, newguid;

	(void) setvbuf(stdout, NULL, _IOLBF, 0);
	if (argc >= 5 && argc <= 7 && strcmp(argv[1], "create") == 0)
		return (create(argv[2], argv[3], argv[4],
		    argc >= 6 ? argv[5] : NULL, argc == 7 ? argv[6] : NULL));
	if ((argc == 5 || argc == 6) && strcmp(argv[1], "config") == 0)
		return (write_config(argv[2], argv[3], argv[4],
		    argc == 6 ? argv[5] : NULL));
	if (argc == 4 && strcmp(argv[1], "repack") == 0)
		return (repack(argv[2], argv[3]));
	if (argc == 3 && strcmp(argv[1], "golden") == 0)
		return (write_golden(argv[2]));
	if (argc == 6 && strcmp(argv[1], "run") == 0) {
		if (parse_u64(argv[3], &expected) != 0 ||
		    parse_u64(argv[4], &newguid) != 0)
			goto usage;
		return (run(argv[2], expected, newguid, argv[5]));
	}
usage:
	(void) fprintf(stderr, "usage: skyzfs-reguid run CONFIG "
	    "EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME\n"
	    "       skyzfs-reguid create NAME DATA_FILE LOG_FILE "
	    "[CACHE_FILE [SPARE_FILE]]\n"
	    "       skyzfs-reguid config DEVICE OUT LEAF_PATH "
	    "[LOG_ID:LOG_GUID:TYPE:PATH]\n"
	    "       skyzfs-reguid golden OUT\n"
	    "       skyzfs-reguid repack IN OUT\n");
	return (2);
}
