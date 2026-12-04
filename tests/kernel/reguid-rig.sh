#!/bin/bash
# The kernel step of the reguid rig (M3.4, M3 notes N4): skyzfs-reguid
# opens a point-in-time copy of a pool's data device while the original
# pool is imported and writing to its log, and nothing of the original
# is opened or written.
#
#   reguid-rig.sh OUT BUILD [WORK]
#
# BUILD holds contrib/skyzfs-reguid/build.sh's output: skyzfs-reguid
# (`run` alone, with the resolver, the production form),
# skyzfs-reguid-unguarded (`run` without it) and skyzfs-reguid-trials
# (`config` and the trials' other commands). WORK (default /mnt/skz-reguid) receives the
# images. Needs root, the zfs module, dmsetup, strace, unshare and
# ftrace's block events. tests/kernel/reguid_check.py judges OUT; this
# script only records, and writes OUT/rig-error.txt and exits 2 when it
# could not.
#
# 1. The original: data on a dm-linear device over a loop device, log,
#    cache and spare on loop devices; sync=always and a writer that
#    fsyncs 16 KiB records, so the log takes writes throughout.
# 2. The copy: the data device suspended (dmsetup suspend), its backing
#    file copied twice (the clone, and the control's clone), resumed.
#    The clone is attached as its own loop device.
# 3. The tool: skyzfs-reguid-trials's
#    `config CLONE OUT /dev/clone LOG_ID:LOG_GUID:disk:PATH` on the
#    host, then the production build's `run` alone, as trials.sh's case R: a private
#    mount namespace, a tmpfs root mounted nodev and nosuid with the
#    tool, the configuration, the clone's node bound as /dev/clone,
#    /dev/random and /dev/urandom, chrooted into it, and neither
#    CAP_MKNOD nor CAP_SYS_ADMIN (setpriv's bounding set): a node the
#    tool made itself could not be made or opened (the review of #224,
#    D1). That is a chroot, nodev, and CAP_MKNOD and CAP_SYS_ADMIN
#    dropped, not M3 notes N4's pivot: the namespace still holds the
#    host's tree and the tool keeps CAP_SYS_CHROOT, so the judge's
#    tool_opens fails a chroot (the second look at #224, D7). The
#    lead accepted this until the agent's launcher exists (M3.5).
#    Open item: once M3.5 builds it, the rig runs the tool through
#    that launcher, not through this chroot. Both under
#    strace -f -ff -yy (each fd with its
#    path, and a device's with its number), inside one ftrace window of
#    block_bio_queue (queued from the submitting thread) and
#    block_rq_issue; the page cache is dropped first, so a read the tool
#    makes is queued from its thread.
# 4. The kernel's import as design §5.4 has it: `zpool import -d DIR -f
#    -N -R ROOT NEW_GUID NEW_NAME` with only the clone's node in DIR,
#    its status, a scrub; the original's status, events and iostat
#    after each stage.
# 5. The negative control: the writer stops and the original is
#    exported (the unguarded build would open the live pool's devices,
#    so the control is not run when the export failed, D6); `run` of
#    skyzfs-reguid-unguarded on the host, with placeholders only, on
#    the second copy, under strace and the trace; the original's
#    backing files are summed before and after.
#
# OUT: ids.env, devices.tsv (side, role, path, MAJ,MIN or -), trials
# files from the workflow, config.rc/.txt, run.rc/.txt, strace/,
# root-mount.txt (the run's root's mount options), tool-caps.txt (the
# Cap lines of the process that then becomes the run's strace),
# ftrace.txt, events-N.txt, iostat-N.txt, load-N.txt (N: 0 before the
# copy, 1 after the tool, 2 after the clone's scrub), status-*.txt,
# status-orig-N.txt.rc (lim's status of the original's: 124 is one that
# did not return, a suspended original),
# import.rc/.txt, clone-guid.txt, suspend-ms.txt, export.rc,
# neg-config.rc, neg-run.rc/.txt, neg-strace/, neg-ftrace.txt,
# neg-sums-0.txt and neg-sums-1.txt.
set -uo pipefail

OUT=$1 BUILD=$2 WORK=${3:-/mnt/skz-reguid}
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=tests/lib/lim.sh
. "$here/../lib/lim.sh"
# shellcheck source=tests/kernel/blktrace.sh
. "$here/blktrace.sh"
# block_bio_queue is traced in the context of the thread that submits
# the bio; block_rq_issue often is not (a kworker dispatches).
# shellcheck disable=SC2034  # read by blktrace.sh
BLKTRACE_EVENTS="block_bio_queue block_rq_issue"

TOOL=$BUILD/skyzfs-reguid
UNG=$BUILD/skyzfs-reguid-unguarded
TRIALS=$BUILD/skyzfs-reguid-trials
POOL=skzrgorig NEW_NAME=skzrgclone NEG_NAME=skzrgneg DM=skzrg-data
LOAD_PID=""

# shellcheck disable=SC2317,SC2329  # reached through the trap
cleanup() {
    blktrace_off
    if [ -n "$LOAD_PID" ]; then kill "$LOAD_PID" 2>/dev/null; LOAD_PID=""; fi
}
trap cleanup EXIT

rig_error() {
    echo "$*" > "$OUT/rig-error.txt"
    echo "reguid-rig: $*" >&2
    exit 2
}

# Major and minor of a device node, as ftrace prints them: "7,5".
majmin() {
    local t m
    t=$(stat -Lc %t "$1") && m=$(stat -Lc %T "$1") || return 1
    printf '%d,%d\n' "0x$t" "0x$m"
}

zev() {   # zpool events -v, bounded (a pool in trouble posts without end)
    # Its status beside it, zpool's own under pipefail: a capture that
    # failed or was cut is not evidence of no events (Codex on #224, P2).
    # The bound is reguid_check.py's EVENTS_BOUND.
    local rc=0
    lim 60 bash -c 'set -o pipefail; zpool events -v | head -n 200000' > "$1" 2>&1 || rc=$?
    echo "$rc" > "$1.rc"
}

ostatus() {  # N: the original's status, under a limit, with lim's status
    # beside it: if the tool had harmed the original, it would be
    # suspended here, and its status would not return (CLAUDE.md; the
    # review of #224, S2; the second look, N8).
    local rc=0
    lim 30 zpool status -v -P "$POOL" > "$OUT/status-orig-$1.txt" 2>&1 || rc=$?
    echo "$rc" > "$OUT/status-orig-$1.txt.rc"
}

snap() {  # N: the log's writes over 3 s, the writer's count, events
    # With an interval and -y, iostat reports the interval's rates, not
    # averages since the import.
    lim 30 zpool iostat -Hpv -P -y "$POOL" 3 1 > "$OUT/iostat-$1.txt" 2>&1 || true
    cat "$OUT/load.count" > "$OUT/load-$1.txt" 2>/dev/null || echo 0 > "$OUT/load-$1.txt"
    zev "$OUT/events-$1.txt"
}

for t in "$TOOL" "$UNG" "$TRIALS"; do
    [ -x "$t" ] || rig_error "no executable $t"
done
mkdir -p "$OUT/strace" "$OUT/neg-strace" "$WORK" || rig_error "cannot make $OUT or $WORK"
blktrace_ready > "$OUT/blktrace-ready.txt" || rig_error "ftrace: $(cat "$OUT/blktrace-ready.txt")"
modprobe zfs || rig_error "no zfs module"
zfs version > "$OUT/zfs-version.txt" 2>&1 || true
uname -r > "$OUT/uname.txt"

# 1. The original.
if ! truncate -s 1G "$WORK/data.img" "$WORK/spare.img" ||
    ! truncate -s 256M "$WORK/log.img" "$WORK/cache.img"; then
    rig_error "truncate"
fi
L_DATA=$(losetup -f --show "$WORK/data.img") || rig_error "losetup data"
L_LOG=$(losetup -f --show "$WORK/log.img") || rig_error "losetup log"
L_CACHE=$(losetup -f --show "$WORK/cache.img") || rig_error "losetup cache"
L_SPARE=$(losetup -f --show "$WORK/spare.img") || rig_error "losetup spare"
sectors=$(blockdev --getsz "$L_DATA") || rig_error "blockdev"
dmsetup create "$DM" --table "0 $sectors linear $L_DATA 0" || rig_error "dmsetup create"
udevadm settle || true
DATA=/dev/mapper/$DM
[ -b "$DATA" ] || rig_error "no $DATA"
if ! zpool create -f -O mountpoint="$WORK/mnt" -O sync=always -O compression=off \
    "$POOL" "$DATA" log "$L_LOG" cache "$L_CACHE" spare "$L_SPARE" > "$OUT/create.txt" 2>&1; then
    rig_error "zpool create: $(tail -n 3 "$OUT/create.txt")"
fi
zpool status -v -P "$POOL" > "$OUT/status-orig-0.txt" 2>&1
# The by-label and by-uuid names come from the create's events.
lim 60 udevadm settle || true

{
    printf 'orig\tdata\t%s\t%s\n' "$DATA" "$(majmin "$DATA")"
    printf 'orig\tdata-alias\t%s\t-\n' "$(readlink -f "$DATA")"
    printf 'orig\tdata-loop\t%s\t%s\n' "$L_DATA" "$(majmin "$L_DATA")"
    printf 'orig\tdata-file\t%s\t-\n' "$WORK/data.img"
    for r in log cache spare; do
        case $r in log) d=$L_LOG ;; cache) d=$L_CACHE ;; spare) d=$L_SPARE ;; esac
        printf 'orig\t%s\t%s\t%s\n' "$r" "$d" "$(majmin "$d")"
        printf 'orig\t%s-file\t%s\t-\n' "$r" "$WORK/$r.img"
    done
    # Every other name udev gave the original's devices.
    for d in "$DATA" "$L_DATA" "$L_LOG" "$L_CACHE" "$L_SPARE"; do
        real=$(readlink -f "$d")
        case $d in "$DATA") r=data ;; "$L_DATA") r=data-loop ;; "$L_LOG") r=log ;;
            "$L_CACHE") r=cache ;; *) r=spare ;; esac
        find /dev/disk /dev/mapper /dev/block -type l 2>/dev/null | while read -r l; do
            [ "$(readlink -f "$l")" = "$real" ] && printf 'orig\t%s-alias\t%s\t-\n' "$r" "$l"
        done
    done
} > "$OUT/devices.tsv"

# The writer: 16 KiB records, each fsynced, its count every half second.
# shellcheck disable=SC2016 # python's own text
python3 -c '
import os, sys, time
path, count = sys.argv[1], sys.argv[2]
fd = os.open(path, os.O_WRONLY | os.O_CREAT, 0o644)
buf = os.urandom(16384)
n, last = 0, 0.0
while True:
    os.pwrite(fd, buf, (n % 4096) * 16384)
    os.fsync(fd)
    n += 1
    t = time.monotonic()
    if t - last >= 0.5:
        with open(count + ".t", "w") as f:
            f.write("%d\n" % n)
        os.replace(count + ".t", count)
        last = t
' "$WORK/mnt/load" "$OUT/load.count" &
LOAD_PID=$!
sleep 10
kill -0 "$LOAD_PID" 2>/dev/null || rig_error "the writer ended"
snap 0

# 2. The copy.
t0=$(date +%s%N)
dmsetup suspend "$DM" || rig_error "dmsetup suspend"
cp --sparse=always "$WORK/data.img" "$WORK/clone.img"
c1=$?
cp --sparse=always "$WORK/data.img" "$WORK/clone-neg.img"
c2=$?
dmsetup resume "$DM" || rig_error "dmsetup resume"
echo $(( ($(date +%s%N) - t0) / 1000000 )) > "$OUT/suspend-ms.txt"
if [ "$c1" != 0 ] || [ "$c2" != 0 ]; then rig_error "copy of the data device"; fi
L_CLONE=$(losetup -f --show "$WORK/clone.img") || rig_error "losetup clone"
L_NEG=$(losetup -f --show "$WORK/clone-neg.img") || rig_error "losetup clone-neg"
# run identifies the clone by its device number (MAJOR:MINOR) and refuses
# a leaf whose stat(2) gives another, so each run is given its clone's.
D_CLONE=$(stat -L -c '%Hr:%Lr' "$L_CLONE") || rig_error "stat clone"
D_NEG=$(stat -L -c '%Hr:%Lr' "$L_NEG") || rig_error "stat clone-neg"
echo "clone $L_CLONE $D_CLONE neg $L_NEG $D_NEG" > "$OUT/clone-devno.txt"
# run wants MAJOR:MINOR; another form is the rig's error, not a verdict
# on the tool (the review of #224, D4).
for d in "$D_CLONE" "$D_NEG"; do
    [[ $d =~ ^[0-9]+:[0-9]+$ ]] || rig_error "a device number of the form MAJOR:MINOR, not $d"
done
printf 'clone\tclone\t%s\t%s\n' "$L_CLONE" "$(majmin "$L_CLONE")" >> "$OUT/devices.tsv"
printf 'neg\tclone-neg\t%s\t%s\n' "$L_NEG" "$(majmin "$L_NEG")" >> "$OUT/devices.tsv"
udevadm settle || true

pool_guid=$(zpool get -Hpo value guid "$POOL") || rig_error "pool guid"
zdb -C "$POOL" > "$OUT/zdb-C.txt" 2>&1 || rig_error "zdb -C $POOL"
read -r log_id log_guid < <(python3 -I "$here/reguid_check.py" logvdev "$OUT/zdb-C.txt") ||
    rig_error "no log vdev in zdb -C"
[ -n "${log_guid:-}" ] || rig_error "no log vdev in zdb -C"
new_guid=$(python3 -c 'import random; print(random.randrange(1 << 40, 1 << 63))')
neg_guid=$(python3 -c 'import random; print(random.randrange(1 << 40, 1 << 63))')
printf 'pool=%s\npool_guid=%s\nlog_id=%s\nlog_guid=%s\nnew_guid=%s\nnew_name=%s\nneg_guid=%s\n' \
    "$POOL" "$pool_guid" "$log_id" "$log_guid" "$new_guid" "$NEW_NAME" "$neg_guid" > "$OUT/ids.env"

# 3. The tool, alone.
sync
echo 3 > /proc/sys/vm/drop_caches
blktrace_on "$OUT/ftrace.txt"
blktrace_mark "reguid-rig: config"
# The clone's path is the configuration's one leaf: run refuses any other
# (trials case L), so the log is not named and run makes it a hole.
lim 120 strace -f -ff -yy -o "$OUT/strace/config" "$TRIALS" config "$L_CLONE" "$WORK/config" \
    /dev/clone > "$OUT/config.txt" 2>&1
echo $? > "$OUT/config.rc"
root=$WORK/root
mkdir -p "$root"
blktrace_mark "reguid-rig: run"
# shellcheck disable=SC2016 # the script expands its own arguments
# The bind mounts keep their source's flags, so the nodes bound in open;
# a node made on the tmpfs would not (nodev), and without CAP_MKNOD it
# cannot be made. The bounding set holds across chroot's exec and the
# tool's. One setpriv: the shell it starts writes its own sets to
# tool-caps.txt and then becomes strace, so the sets read are those of
# the tool's parent and not of a second process (the second look at
# #224, N7).
lim 600 unshare -m --propagation private sh -c '
    set -e
    root=$1 tool=$2 config=$3 clone=$4 strace=$5 out=$6
    mount -t tmpfs -o nodev,nosuid,mode=0755 none "$root"
    mkdir "$root/dev"
    cp "$tool" "$root/reguid"
    cp "$config" "$root/config"
    touch "$root/dev/clone" "$root/dev/random" "$root/dev/urandom"
    mount --bind "$clone" "$root/dev/clone"
    mount --bind /dev/random "$root/dev/random"
    mount --bind /dev/urandom "$root/dev/urandom"
    findmnt -no OPTIONS --mountpoint "$root" > "$out/root-mount.txt"
    shift 6
    exec setpriv --bounding-set -mknod,-sys_admin -- \
        sh -c "grep ^Cap /proc/\$\$/status > \"\$1\"; shift; exec \"\$@\"" sh "$out/tool-caps.txt" \
        strace -f -ff -yy -o "$strace" chroot "$root" /reguid run /config "$@"
' sh "$root" "$TOOL" "$WORK/config" "$L_CLONE" "$OUT/strace/run" "$OUT" \
    "$D_CLONE" "$pool_guid" "$new_guid" "$NEW_NAME" > "$OUT/run.txt" 2>&1
echo $? > "$OUT/run.rc"
blktrace_mark "reguid-rig: end"
blktrace_off
sleep 5
ostatus 1
snap 1

# 4. The kernel's import beside the original.
idir=$WORK/import
mkdir -p "$idir"
mm=$(majmin "$L_CLONE")
mknod "$idir/clone" b "${mm%,*}" "${mm#*,}" || rig_error "mknod"
mkdir -p "$WORK/altroot"
lim 300 zpool import -d "$idir" -f -N -R "$WORK/altroot" "$new_guid" "$NEW_NAME" > "$OUT/import.txt" 2>&1
echo $? > "$OUT/import.rc"
lim 30 zpool get -Hpo value guid "$NEW_NAME" > "$OUT/clone-guid.txt" 2>&1 || true
lim 30 zpool status -v -P "$NEW_NAME" > "$OUT/status-clone-import.txt" 2>&1 || true
lim 600 zpool scrub -w "$NEW_NAME" > "$OUT/scrub.txt" 2>&1 || true
lim 30 zpool status -v -P "$NEW_NAME" > "$OUT/status-clone-scrub.txt" 2>&1 || true
lim 30 zfs list -r -o name,used,refer "$NEW_NAME" > "$OUT/clone-list.txt" 2>&1 || true
sleep 5
ostatus 2
snap 2
lim 120 zpool export "$NEW_NAME" >> "$OUT/import.txt" 2>&1 || true

# 5. The negative control, with the original exported.
kill "$LOAD_PID" 2>/dev/null
for _ in $(seq 30); do
    if ! kill -0 "$LOAD_PID" 2>/dev/null; then break; fi
    sleep 1
done
LOAD_PID=""
lim 120 zpool export "$POOL" > "$OUT/export.txt" 2>&1
echo $? > "$OUT/export.rc"
if [ "$(cat "$OUT/export.rc")" != 0 ]; then
    # The unguarded build would open the live pool's log, cache and
    # spare for writing (D6): the check makes both controls ERROR.
    echo "reguid-rig: the original was not exported; the control is not run" >&2
    exit 0
fi
sums() { (cd "$WORK" && sha256sum data.img log.img cache.img spare.img); }
sums > "$OUT/neg-sums-0.txt"
lim 120 "$TRIALS" config "$L_NEG" "$WORK/config-neg" "$L_NEG" > "$OUT/neg-config.txt" 2>&1
echo $? > "$OUT/neg-config.rc"
sync
echo 3 > /proc/sys/vm/drop_caches
blktrace_on "$OUT/neg-ftrace.txt"
lim 600 strace -f -ff -yy -o "$OUT/neg-strace/run" "$UNG" run "$WORK/config-neg" \
    "$D_NEG" "$pool_guid" "$neg_guid" "$NEG_NAME" > "$OUT/neg-run.txt" 2>&1
echo $? > "$OUT/neg-run.rc"
blktrace_off
sync
sums > "$OUT/neg-sums-1.txt"
exit 0
