#!/bin/bash
# A power cut inside an interval, under a daemon that uploads (M2's exit,
# gap (1)): the recording, then powercut_check.py on each prefix chosen.
#
#   pool ── /dev/ublkbN ── skyzfsd serve (uploads) ── volume dir (xfs)
#        ── dm-log-writes ── lower disk (a loop file)
#
# The recording, on the lower disk's write log:
#   1. the volume made in object storage too (create --endpoint --bucket
#      --volume), the base image copied (the lower disk, daemon stopped);
#   2. serve, the lease held, the pool made on the daemon's device;
#   3. files (f.N, PC_FILE_KB each, fsynced: mark fsync-N) and
#      `zpool sync`s (mark sync-K-C) until the uploader has committed a
#      delta cut after the seed, and has no cut under way;
#   4. the freeze: the store stopped (PC_S3_DOWN), its data directory
#      (PC_S3_DATA, the container's /data) copied, the mark pc-freeze;
#   5. the interval: PC_INTERVAL_FILES files, each fsynced, and a
#      `zpool sync` after every PC_SYNC_EVERY of them: cuts are taken and
#      held, none committed (the store is down);
#   6. the mark pc-end; the pool exported, the daemon killed and its
#      device deleted (after the end mark: no checked prefix sees them).
# Then powercut_check.py (see there) checks the prefixes of the interval.
#
# Usage: sudo -E powercut-rig.sh OUT WORK
#   PC_SKYZFSD    skyzfsd built with its test hooks (--boot-id-file)
#   PC_BUDGET     prefixes to check (8), or `full`: every flush boundary
#                 in the interval
#   PC_S3_DATA    the store's data directory on this machine
#   PC_S3_DOWN, PC_S3_UP   commands that stop and start the store
#   SKZ_NODEB, SKZ_S3_ENDPOINT, SKZ_S3_BUCKET, AWS_ACCESS_KEY_ID,
#   AWS_SECRET_ACCESS_KEY  node B's tool, the store and its keys
#   PC_VOLUME_MB (512), PC_FILE_KB (256), PC_INTERVAL_FILES (8),
#   PC_SYNC_EVERY (4), PC_BEFORE_S (240: the limit for the delta before
#   the freeze)
# Exit: 0 every line holds; 1 a verdict against the daemon; 2 the rig's
# own error; 64 a missing tool or kernel feature, or a bad input.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${1:?usage: powercut-rig.sh OUT WORK}
WORK=${2:?usage: powercut-rig.sh OUT WORK}
SKYZFSD=${PC_SKYZFSD:-}
BUDGET=${PC_BUDGET:-8}
VOLUME_MB=${PC_VOLUME_MB:-512}
FILE_KB=${PC_FILE_KB:-256}
INTERVAL_FILES=${PC_INTERVAL_FILES:-8}
SYNC_EVERY=${PC_SYNC_EVERY:-4}
BEFORE_S=${PC_BEFORE_S:-240}
S3_DATA=${PC_S3_DATA:-}
S3_DOWN=${PC_S3_DOWN:-}
S3_UP=${PC_S3_UP:-}
POOL=skzcut
VOLNAME=pc-vol
HOLDER=pc-node
LW=skz-pc-lw
LOWER_MNT=$WORK/lower-mnt
VOL=$LOWER_MNT/vol
REC_RUN=/run/skz-pc-rec
PMNT=/mnt/skz-pc-pool
mkdir -p "$OUT" "$WORK"

log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*" >&2; }
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
PHASE=setup
summary_of() { # TITLE TEXT
    { echo "## Power cut inside an interval, through skyzfsd with uploads: $1"; echo
      echo "In the $PHASE phase: $2"
      [ ! -s "$OUT/serve.log" ] || { echo; echo "The daemon's last lines:"; echo; echo '```'; tail -n 15 "$OUT/serve.log"; echo '```'; }
    } > "$OUT/summary.md"
    echo "$2" >&2
}
rig_error() { summary_of "the rig's own error, not a verdict" "$*"; exit 2; }
daemon_verdict() { summary_of "a verdict against the daemon" "$*"; exit 1; }
need() { echo "$*" >&2; exit 64; }

[ -x "$SKYZFSD" ] || need "PC_SKYZFSD=$SKYZFSD is not an executable"
[[ $BUDGET == full || $BUDGET =~ ^[1-9][0-9]*$ ]] || need "PC_BUDGET is a number of prefixes or full: $BUDGET"
for v in "$VOLUME_MB" "$FILE_KB" "$INTERVAL_FILES" "$SYNC_EVERY" "$BEFORE_S"; do
    [[ $v =~ ^[1-9][0-9]*$ ]] || need "not a positive number: $v"
done
[ -d "$S3_DATA" ] || need "PC_S3_DATA=$S3_DATA is not a directory"
if [ -z "$S3_DOWN" ] || [ -z "$S3_UP" ]; then need "PC_S3_DOWN and PC_S3_UP are needed"; fi
[ -x "${SKZ_NODEB:-}" ] || need "SKZ_NODEB is not an executable"
if [ -z "${SKZ_S3_ENDPOINT:-}" ] || [ -z "${SKZ_S3_BUCKET:-}" ]; then need "SKZ_S3_ENDPOINT and SKZ_S3_BUCKET are needed"; fi
for t in mkfs.xfs zpool zdb dmsetup losetup python3; do command -v "$t" >/dev/null || need "no $t"; done
for m in ublk_drv dm_log_writes dm_snapshot zfs; do modprobe "$m" 2>/dev/null || true; done
[ -r /proc/spl/kstat/zfs/arcstats ] || need "the zfs kernel module is not loaded"
[ -e /dev/ublk-control ] || need "no /dev/ublk-control: ublk_drv is not loaded"
dmsetup targets | grep -q '^log-writes' || need "no dm-log-writes target in this kernel"
dmsetup targets | grep -q '^snapshot ' || need "no dm-snapshot target in this kernel"

# The room for a volume's reserve (M3.8, tests/lib/skz-room.sh): the
# daemon holds a write into a hole of the image while the file system
# has less free than the floor F (3 x zfs_dirty_data_max), about 5 GB on
# a hosted runner. This rig does not test the floor, so the lower disk
# is made larger by F and a margin, and a disk still too small is the
# rig's own error before anything is served, not a pool that hangs.
# shellcheck source=tests/lib/skz-room.sh
. "$HERE/../lib/skz-room.sh"
# skz_plain_create: the choice of encryption (--no-encryption) of a
# create with --endpoint, where the build offers it (M4.5f10).
# shellcheck source=tests/lib/skz-plain.sh
. "$HERE/../lib/skz-plain.sh"
LOWER_MB=$(skz_room_mb $((VOLUME_MB * 3)))
ROOM_LINE=""

LOWER_LOOP=""; LOG_LOOP=""; LOWER_MOUNTED=""; SERVE_PID=""; LW_UP=""
# shellcheck disable=SC2317,SC2329 # the EXIT trap calls it
cleanup() {
    local rc=$?
    set +e
    # The kernel's log, whatever the end: a ZFS panic or a hung task is
    # said there and nowhere else (run 47041021840 kept none).
    lim 30 dmesg -T > "$OUT/dmesg.txt" 2>&1
    lim 120 zpool export -f "$POOL" >/dev/null 2>&1
    if [ -n "$SERVE_PID" ]; then kill -9 "$SERVE_PID" 2>/dev/null; lim 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$REC_RUN" >/dev/null 2>&1; fi
    [ -z "$LOWER_MOUNTED" ] || lim 120 umount "$LOWER_MNT" 2>/dev/null
    [ -z "$LW_UP" ] || dmsetup remove "$LW" 2>/dev/null
    for l in "$LOWER_LOOP" "$LOG_LOOP"; do [ -z "$l" ] || losetup -d "$l" 2>/dev/null; done
    if [ "$rc" -ne 0 ] && [ "$PHASE" != check ] && [ "$rc" != 1 ] && [ "$rc" != 2 ] && [ "$rc" != 64 ]; then
        summary_of "the rig's own error, not a verdict" "a command of the rig failed (status $rc); see the job's log"
        rc=2
    fi
    exit "$rc"
}
trap cleanup EXIT

# skyzfsd status into WORK/FILE.
st() { timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$REC_RUN" > "$WORK/$1" 2>&1 || rig_error "skyzfsd status failed: $(tail -n 2 "$WORK/$1")"; }
sk() { sed -n "s/^$2 //p" "$WORK/$1" | head -n 1; }
serve_up() {
    : > "$WORK/serve.ready"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$REC_RUN" --holder "$HOLDER" > "$WORK/serve.ready" 2>> "$OUT/serve.log" &
    SERVE_PID=$!
    local st_=0
    for _ in $(seq 1 480); do
        DEVICE=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$WORK/serve.ready" | head -n 1)
        [ -n "$DEVICE" ] && [ -b "$DEVICE" ] && return 0
        if ! kill -0 "$SERVE_PID" 2>/dev/null; then
            wait "$SERVE_PID" || st_=$?
            SERVE_PID=""
            daemon_verdict "skyzfsd serve exited with status $st_ before it was ready"
        fi
        sleep 0.25
    done
    daemon_verdict "skyzfsd serve was not ready after 120 s"
}
pool_step() { # SECONDS WHAT COMMAND...
    local secs=$1 what=$2 rc=0
    shift 2
    lim "$secs" "$@" || rc=$?
    [ "$rc" = 0 ] && return 0
    if [ "$rc" = 127 ] || [ "$rc" = 125 ]; then rig_error "$what could not be started (status $rc)"; fi
    [ "$rc" != 124 ] || daemon_verdict "$what had not ended after $secs s, and the pool's device is the daemon's"
    daemon_verdict "$what failed with status $rc, and the pool's device is the daemon's"
}
NFILES=0; NSYNCS=0
: > "$WORK/manifest"
# One file f.N, fsynced, its digest in the manifest, then the mark fsync-N.
one_file() {
    local f=$PMNT/f.$NFILES
    pool_step 120 "the write and fsync of f.$NFILES" dd if=/dev/urandom of="$f" bs=1K count="$FILE_KB" conv=fsync status=none
    printf 'f.%d\t%s\n' "$NFILES" "$(sha256sum "$f" | cut -d' ' -f1)" >> "$WORK/manifest"
    dmsetup message "$LW" 0 mark "fsync-$NFILES"
    NFILES=$((NFILES + 1))
}
one_sync() {
    local c=$NFILES
    pool_step 120 "zpool sync" zpool sync "$POOL"
    NSYNCS=$((NSYNCS + 1))
    dmsetup message "$LW" 0 mark "sync-$NSYNCS-$c"
}

# ------------------------------------------------- the volume and the base
rm -rf "$REC_RUN" "$LOWER_MNT"
mkdir -p "$LOWER_MNT"
: > "$WORK/lower.img"
truncate -s "${LOWER_MB}M" "$WORK/lower.img"
LOWER_LOOP=$(losetup --find --show --direct-io=on "$WORK/lower.img" 2>/dev/null || losetup --find --show "$WORK/lower.img")
mkfs.xfs -q -f "$LOWER_LOOP"
mount "$LOWER_LOOP" "$LOWER_MNT"; LOWER_MOUNTED=1
timeout 300 "$SKZ_NODEB" bucket --plain --endpoint "$SKZ_S3_ENDPOINT" --bucket "$SKZ_S3_BUCKET" --volume "$VOLNAME" > "$WORK/bucket.log" 2>&1 \
    || rig_error "node B could not make the bucket: $(tail -n 2 "$WORK/bucket.log")"
skz_plain_create "$SKYZFSD"
timeout 90 "$SKYZFSD" create --dir "$VOL" --size $((VOLUME_MB << 20)) --run-dir "$REC_RUN" \
    --endpoint "$SKZ_S3_ENDPOINT" --bucket "$SKZ_S3_BUCKET" --volume "$VOLNAME" "${SKZ_PLAIN_CREATE[@]}" > "$WORK/create.log" 2>&1 \
    || rig_error "skyzfsd create failed: $(tail -n 2 "$WORK/create.log")"
rrc=0; skz_room_check "$LOWER_MNT" "$VOL/home.img" || rrc=$?
ROOM_LINE="Lower disk of $LOWER_MB MiB; $SKZ_ROOM_LINE"
[ "$rrc" = 0 ] || rig_error "$ROOM_LINE"
log "$ROOM_LINE"
umount "$LOWER_MNT"; LOWER_MOUNTED=""
losetup -d "$LOWER_LOOP"; LOWER_LOOP=""
cp --sparse=always "$WORK/lower.img" "$WORK/base.img"

# ------------------------------------------------------------ recording
PHASE=recording
: > "$WORK/log.img"
truncate -s "$((VOLUME_MB * 4))M" "$WORK/log.img"
LOG_LOOP=$(losetup --find --show --direct-io=on "$WORK/log.img" 2>/dev/null || losetup --find --show "$WORK/log.img")
LOWER_LOOP=$(losetup --find --show --direct-io=on "$WORK/lower.img" 2>/dev/null || losetup --find --show "$WORK/lower.img")
dmsetup create "$LW" --table "0 $(blockdev --getsz "$LOWER_LOOP") log-writes $LOWER_LOOP $LOG_LOOP"; LW_UP=1
mount "/dev/mapper/$LW" "$LOWER_MNT"; LOWER_MOUNTED=1
serve_up
log "recording below the daemon: $DEVICE, uploads to $SKZ_S3_BUCKET/$VOLNAME"
t0=$SECONDS
until st status-leased.txt; [ "$(sk status-leased.txt lease)" = held ]; do
    [ $((SECONDS - t0)) -lt 60 ] || rig_error "the daemon held no lease 60 s after its start (status-leased.txt)"
    sleep 0.5
done
pool_step 300 "zpool create" zpool create -f -o ashift=12 -o cachefile=none -O mountpoint="$PMNT" -O atime=off \
    "$POOL" "$DEVICE"
# Until a delta cut is committed after the seed, and none is under way.
t0=$SECONDS
while :; do
    one_file; one_sync
    st status-before.txt
    up=$(sk status-before.txt uploaded); rule=$(sk status-before.txt upload_rule); cut=$(sk status-before.txt upload_cut)
    [[ $up =~ ^[0-9]+$ ]] && [ "$up" -ge 2 ] && [ "$rule" = delta ] && [ "$cut" = 0 ] && break
    [ $((SECONDS - t0)) -lt "$BEFORE_S" ] || rig_error "no delta cut committed with none under way $BEFORE_S s on (uploaded ${up:-?}, rule ${rule:-?}, cut under way ${cut:-?})"
    sleep 1
done
log "before the freeze: $NFILES files, $NSYNCS syncs, uploaded $up (last $rule)"

# ------------------------------------------------------------ the freeze
bash -c "$S3_DOWN" > "$WORK/s3-down.log" 2>&1 || rig_error "PC_S3_DOWN failed: $(tail -n 2 "$WORK/s3-down.log")"
rm -rf "$WORK/s3-frozen"
cp -a "$S3_DATA" "$WORK/s3-frozen"
st status-frozen.txt
dmsetup message "$LW" 0 mark pc-freeze

# ------------------------------------------------------------ the interval
for k in $(seq 1 "$INTERVAL_FILES"); do
    one_file
    [ $((k % SYNC_EVERY)) != 0 ] || one_sync
done
sleep 2
st status-end.txt
dmsetup message "$LW" 0 mark pc-end
log "the interval: files to f.$((NFILES - 1)), $NSYNCS syncs; cuts $(sk status-frozen.txt cuts) to $(sk status-end.txt cuts), uploaded $(sk status-frozen.txt uploaded) to $(sk status-end.txt uploaded)"
cp "$WORK"/status-*.txt "$OUT/"

# After the end mark: nothing here is in a checked prefix.
pool_step 120 "the export after the interval" zpool export "$POOL"
kill -9 "$SERVE_PID" 2>/dev/null || true
wait "$SERVE_PID" 2>/dev/null || true
SERVE_PID=""
lim 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$REC_RUN" >/dev/null 2>&1 || true
umount "$LOWER_MNT"; LOWER_MOUNTED=""
dmsetup remove "$LW"; LW_UP=""
losetup -d "$LOWER_LOOP"; LOWER_LOOP=""
losetup -d "$LOG_LOOP"; LOG_LOOP=""
rm -f "$WORK/lower.img"
rm -rf "$REC_RUN"

# ------------------------------------------------------------ the check
PHASE=check
mkdir -p "$WORK/check"
cp "$WORK/manifest" "$WORK/check/manifest"
cp "$WORK"/status-frozen.txt "$WORK"/status-end.txt "$WORK/check/"
rc=0
python3 -I "$HERE/powercut_check.py" --work "$WORK/check" --out "$OUT" --log "$WORK/log.img" --base "$WORK/base.img" \
    --skyzfsd "$SKYZFSD" --volume vol --volume-name "$VOLNAME" --holder "$HOLDER" \
    --s3-data "$S3_DATA" --s3-frozen "$WORK/s3-frozen" --s3-down "$S3_DOWN" --s3-up "$S3_UP" \
    --pool-mnt "$PMNT" --budget "$BUDGET" || rc=$?
[ ! -f "$OUT/summary.md" ] || printf '\n%s\n' "$ROOM_LINE" >> "$OUT/summary.md"
exit "$rc"
