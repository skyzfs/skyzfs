# shellcheck shell=bash
# M3.9's exit course "wonly": held writes under a writer that never
# reads. Sourced by m39-pilot.sh, which runs course_wonly as the phase
# `wonly` after the seed; judged by m39_course_wonly.py (`m39_pilot.py
# judge OUT --course wonly`).
#
# Each depth of M39_WONLY_DEPTHS in turn (256 then 64 by default) runs
# on a leg built the same way, so that no result depends on the order (the
# lead's rulings on #281): the seed's pool exported cleanly and its
# volume drained and stopped (stop_src), then for each leg a fresh cache
# volume of that exported source's head (`create --cache-of-head` at the
# least bound this node allows: the probe's words) in a new directory on
# a new file system, in a bucket of its own (M39_BUCKET-LABEL) that holds
# a copy of every object of the source's bucket as the export left it
# (`m39_course_wonly.py copy-bucket`, a server-side copy), the pool's log
# device a copy of the exported log device, the same warm steps, and the
# device deleted (`skyzfsd detach`) after it. A leg uploads into its own
# bucket only: no leg reads anything another leg wrote. The import is a
# plain one, of a pool exported cleanly. No test hook and no plant: the
# volume is as `create --cache-of-head --bound` makes it, with eviction
# allowed, and the node's zfs_dirty_data_max as it is.
#
# Why a small file system: with the store stopped nothing written is
# committed, so nothing written can be evicted. Once used passes the
# bound with the since-cut regions above the share, the writes go on
# past it (the fallback, cache_past_bound) and into the reserve, which
# the free-space hold does not hold (space.rs, point 4.2 and Q2); on the
# runner's disk they would go on for ever. The volume's directory is
# therefore on an ext4 of the bound + the reserve (the floor, 3 x
# zfs_dirty_data_max in 4 MiB regions) + M39_WONLY_MARGIN_MB, on a loop
# file under WORK: no hold before the bound, then the fallback, then the
# file system full and the ENOSPC hold (cache_hold 3), each write held
# until a release lets it go. When the store answers again the held cut
# is uploaded and committed, eviction brings used under the bound, and
# the held writes are written.
#
# Each leg (OUT/wonly-DEPTH):
# 1. the file system, the bucket and the volume made; served at DEPTH,
#    the depth in the status checked (a wrong one is ERROR); the pool
#    imported from a directory that holds the volume's device and the
#    leg's copy of the log device alone; a dataset m39/wonly (recordsize
#    128k, compression off). leg.tsv has the bucket, the source, the
#    source's and the copy's objects and bytes, and the sums of the
#    exported log device and of the leg's copy, which the judge holds
#    the same across the legs. An import that fails is FAILED, a daemon
#    finding (import_failed), not the rig's error: it keeps the import's
#    words and the volume's status (import-status.txt).
# 2. The writer (m39_course_wonly.py writer, which never reads): first a
#    file of M39_WONLY_RAND_MB written in order, `zpool sync`, drained;
#    then, beside each other, new files of 64 MiB written in order (the
#    oldest unlinked past M39_WONLY_KEEP_GB) and overwrites of 128 KiB
#    at random places of that file, until told to stop. It writes its
#    counts every second (writer.tsv).
# 3. M39_WONLY_UP_S with the store up, then the store stopped for
#    M39_WONLY_OUTAGE_S (at least 600), then started; a `zpool sync`
#    begun when it answers (back_ms) must return within
#    M39_WONLY_RESUME_S (sync_ms, sync_rc), and the writer goes on
#    M39_WONLY_BACK_S after that.
# 4. The writer stopped; `zpool sync`; a scrub (`zpool scrub -w`, up to
#    1800 s); the pool's health; the dataset destroyed (the next leg's
#    pool is this one's); the export; drained (1800 s); the serve
#    stopped, the device deleted, the file system taken down.
# A status a second in polls.jsonl, with the small file system's free
# bytes (`free`). leg.tsv holds the times and results; rig_error a
# rig's own error.
#
# M39_WONLY_WRITER=over runs the other writer, in OUT/wonly-over-DEPTH:
# the dataset has recordsize 1M and primarycache all; step 2 writes one
# file of M39_WONLY_OVER_MB in order instead, syncs and drains it, then
# warms the ARC with the file's metadata (`m39_course_wonly.py warm`: a
# stat and a walk of its block tree by SEEK_DATA and SEEK_HOLE, which
# reads no data) and waits for the pool's frees (`zpool wait -t free`),
# so that the writer, which overwrites that file in place in whole
# records, round and round, needs nothing read from the store. Either
# writer, a leg's end waits for the frees of the destroyed dataset
# before the export, and leg.tsv has the pool's `freeing` at the start
# and at the stop (freeing_start, freeing_down).
#
# The names m39-pilot.sh sets are not visible to the linter here.
# shellcheck disable=SC2153

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

WONLY_DEPTHS=${M39_WONLY_DEPTHS:-256 64}
WONLY_DEPTHS=${WONLY_DEPTHS//,/ }
WONLY_UP_S=${M39_WONLY_UP_S:-15}
WONLY_OUTAGE_S=${M39_WONLY_OUTAGE_S:-600}
WONLY_RESUME_S=${M39_WONLY_RESUME_S:-900}
WONLY_BACK_S=${M39_WONLY_BACK_S:-60}
WONLY_MARGIN_MB=${M39_WONLY_MARGIN_MB:-1024}
WONLY_RAND_MB=${M39_WONLY_RAND_MB:-1024}
WONLY_KEEP_GB=${M39_WONLY_KEEP_GB:-24}
WONLY_WRITER=${M39_WONLY_WRITER:-files}
WONLY_OVER_MB=${M39_WONLY_OVER_MB:-4096}
case $WONLY_WRITER in files|over) ;; *) echo "M39_WONLY_WRITER is files or over: '$WONLY_WRITER'" >&2; exit 64 ;; esac
whole WONLY_OVER_MB WONLY_UP_S WONLY_OUTAGE_S WONLY_RESUME_S WONLY_BACK_S WONLY_MARGIN_MB WONLY_RAND_MB WONLY_KEEP_GB
for v in $WONLY_DEPTHS; do [[ $v =~ ^[1-9][0-9]*$ ]] || { echo "M39_WONLY_DEPTHS: '$v'" >&2; exit 64; }; done
WONLY_PY=$HERE/m39_course_wonly.py
WONLY_IMG=$WORK/wonly-fs.img
WONLY_LOG=$WORK/wonly-log.img
WONLY_LOGBASE=$WORK/wonly-log-base.img
WONLY_MNT=$WORK/wonly-fs
WONLY_DATA=$WORK/wonly-data
WONLY_WPID=""; WONLY_STOP=""; WONLY_WRC=""

course_wonly() {
    local d=$OUT/wonly least dirty floor fs depth n=0 sha
    mkdir -p "$d"
    [ "${SRC_DRAINED[m39]:-}" = 1 ] || { phase_fail wonly "the source was not drained after its export: its head is not the exported pool"; return 1; }
    # The exported log device, which every leg's pool gets a copy of.
    rm -f -- "$WONLY_LOGBASE"
    cp --sparse=always "$WORK/m39-log.img" "$WONLY_LOGBASE" \
        || { phase_fail wonly "the copy of the exported log device"; return 1; }
    sha=$(sha256sum "$WONLY_LOGBASE" | cut -d' ' -f1)
    store_delay 0 > /dev/null 2>&1 || true
    least=$(least_bound "$d/probe.out") \
        || { phase_fail wonly "the probe named no least bound: $(tail -n 2 "$d/probe.out")"; return 1; }
    dirty=$(cat /sys/module/zfs/parameters/zfs_dirty_data_max)
    floor=$(( (3 * dirty + (4 << 20) - 1) / (4 << 20) * (4 << 20) ))
    fs=$(( (least + floor + (WONLY_MARGIN_MB << 20) + (1 << 20) - 1) >> 20 << 20 ))
    printf '%s\t%s\n' least "$least" dirty_data_max "$dirty" floor "$floor" fs_bytes "$fs" log_sha_base "$sha" \
        > "$d/bound.tsv"
    for depth in $WONLY_DEPTHS; do
        n=$((n + 1))
        wonly_leg "$depth" "$least" "$fs" "$floor" "$n" "$sha" || true
    done
}
# The small file system's teardown (and the writer's, if left).
cleanup_wonly() {
    wonly_writer_stop 60
    if mountpoint -q "$WONLY_MNT" 2> /dev/null; then
        umount "$WONLY_MNT" 2> /dev/null || umount -l "$WONLY_MNT" 2> /dev/null || true
    fi
    local l
    for l in $(losetup -n -O NAME -j "$WONLY_IMG" 2> /dev/null) $(losetup -n -O NAME -j "$WONLY_LOG" 2> /dev/null); do
        losetup -d "$l" 2> /dev/null || true
    done
    rm -f -- "$WONLY_IMG" "$WONLY_LOG"
}
# BYTES LEG: an ext4 of BYTES (no reserved blocks) at WONLY_MNT.
wonly_fs_up() {
    local loop
    cleanup_wonly
    mkdir -p "$WONLY_MNT"
    truncate -s "$1" "$WONLY_IMG" || return 1
    loop=$(losetup --find --show "$WONLY_IMG") || return 1
    mkfs.ext4 -q -F -m 0 -E lazy_itable_init=0,lazy_journal_init=0 "$loop" > /dev/null 2>&1 || return 1
    mount "$loop" "$WONLY_MNT" || return 1
    printf 'fs\t%s\n' "$(df -B1 --output=source,fstype,size,avail "$WONLY_MNT" | tail -n 1 | tr -s ' ' ' ')" >> "$2"
}
# DIR ARGS...: the writer in the background (WONLY_WPID), told to stop
# by the file DIR/writer.stop.
wonly_writer() {
    local d=$1
    shift
    WONLY_STOP=$d/writer.stop
    rm -f "$WONLY_STOP"
    python3 -I "$WONLY_PY" writer --dir "$WONLY_DATA" --out "$d/writer.tsv" --stop "$WONLY_STOP" "$@" \
        > "$d/writer.out" 2> "$d/writer.err" &
    WONLY_WPID=$!
}
# SECONDS: stop the writer, waiting up to SECONDS (a write held in the
# kernel cannot be killed); its rc in WONLY_WRC, or `stuck` (left).
wonly_writer_stop() {
    local _i
    WONLY_WRC=""
    [ -n "$WONLY_WPID" ] || return 0
    touch "$WONLY_STOP"
    for _i in $(seq 1 $(($1 * 4))); do kill -0 "$WONLY_WPID" 2> /dev/null || break; sleep 0.25; done
    if kill -0 "$WONLY_WPID" 2> /dev/null; then
        WONLY_WRC=stuck
    else
        WONLY_WRC=0
        wait "$WONLY_WPID" || WONLY_WRC=$?
    fi
    WONLY_WPID=""
}
# DEPTH LEAST FS FLOOR N LOGSHA
wonly_leg() {
    local depth=$1 least=$2 fs=$3 cvol=$WONLY_MNT/vol t0 rc xrc label=wonly-$1 props loop
    [ "$WONLY_WRITER" = files ] || label=wonly-$WONLY_WRITER-$1
    local d=$OUT/$label
    local leg=$d/leg.tsv bucket=$M39_BUCKET-$label
    mkdir -p "$d"
    printf '%s\t%s\n' kind wonly writer "$WONLY_WRITER" leg_index "$5" bucket "$bucket" source "$M39_BUCKET/m39-src" \
        log_sha_base "$6" depth "$depth" least "$least" bound "$least" fs_bytes "$fs" floor "$4" \
        outage_s "$WONLY_OUTAGE_S" resume_limit_s "$WONLY_RESUME_S" \
        dirty_data_max "$(cat /sys/module/zfs/parameters/zfs_dirty_data_max)" > "$leg"
    # The leg's own bucket: every object of the source's, as the export
    # left them (nothing has written there since).
    rc=0
    lim 1800 python3 -I "$WONLY_PY" copy-bucket --endpoint "$ENDPOINT" --from "$M39_BUCKET" --to "$bucket" \
        >> "$leg" 2> "$d/copy-bucket.err" || rc=$?
    if [ "$rc" != 0 ]; then
        printf 'rig_error\tthe copy of the source bucket: %s\n' "$(tail -n 1 "$d/copy-bucket.err")" >> "$leg"
        phase_fail "$label" "copy-bucket $M39_BUCKET to $bucket: $(tail -n 2 "$d/copy-bucket.err")"; return 1
    fi
    # The disk: the small file system's file grows to its size.
    if [ "$(free_bytes)" -lt $((fs + (GUARD_GB << 30))) ]; then
        printf 'rig_error\tthe disk: %s bytes free under WORK, the file system needs %s and the guard %s GiB\n' \
            "$(free_bytes)" "$fs" "$GUARD_GB" >> "$leg"
        phase_fail "$label" "not enough disk for a file system of $fs bytes"; return 1
    fi
    if ! wonly_fs_up "$fs" "$leg"; then
        printf 'rig_error\tthe small file system could not be made\n' >> "$leg"
        phase_fail "$label" "the small file system"; return 1
    fi
    skz_plain_create "$SKYZFSD"
    if ! lim 180 "$SKYZFSD" create --dir "$cvol" --size $((SIZE_GB << 30)) --run-dir "$RUN" \
        --endpoint "$ENDPOINT" --bucket "$bucket" --volume m39-src --cache-of-head --bound "$least" "${SKZ_PLAIN_CREATE[@]}" \
        > "$d/create.out" 2>&1; then
        printf 'rig_error\tcreate --cache-of-head: %s\n' "$(tail -n 1 "$d/create.out")" >> "$leg"
        phase_fail "$label" "create --cache-of-head --bucket $bucket --bound $least: $(tail -n 2 "$d/create.out")"
        cleanup_wonly; return 1
    fi
    if ! serve_depth "$label" "$cvol" "$depth" "$leg"; then
        printf 'rig_error\tserve --depth %s: %s\n' "$depth" "$(tail -n 1 "$OUT/serve-$label.err")" >> "$leg"
        phase_fail "$label" "serve --depth $depth: status depth '$(sed -n 's/^depth_status\t//p' "$leg")'"
        cleanup_wonly; return 1
    fi
    poll_start "$d/polls.jsonl" "$cvol" "$RUN" 1 "$cvol/home.img" "$WONLY_MNT"
    # The pool's devices: the volume's and the leg's copy of the
    # exported log device, alone in the import's directory.
    rm -rf -- "${WORK:?}/wonly-devs" "$WONLY_LOG"
    mkdir -p "$WORK/wonly-devs"
    if ! cp --sparse=always "$WONLY_LOGBASE" "$WONLY_LOG" || ! loop=$(losetup --find --show "$WONLY_LOG"); then
        printf 'rig_error\tthe copy of the log device\n' >> "$leg"
        poll_stop; serve_down; cleanup_wonly
        phase_fail "$label" "the copy of the log device"; return 1
    fi
    printf 'log_sha_leg\t%s\n' "$(sha256sum "$WONLY_LOG" | cut -d' ' -f1)" >> "$leg"
    ln -s "$DEV" "$WORK/wonly-devs/data"
    ln -s "$loop" "$WORK/wonly-devs/log"
    # Everything the rig builds was checked before this (a source
    # exported and drained, the bucket's copy, the log device's sum): a
    # plain import that fails is the daemon's (FAILED), not the rig's.
    if ! lim 600 zpool import -d "$WORK/wonly-devs" -o cachefile=none m39 > "$d/import.txt" 2>&1; then
        printf 'import_failed\t%s\n' "$(tail -n 1 "$d/import.txt" | tr '\t' ' ')" >> "$leg"
        { echo "# skyzfsd status, after the import failed"; status "$cvol" "$RUN"; } > "$d/import-status.txt" 2>&1
        log "$label: the pool did not import: $(tail -n 2 "$d/import.txt")"
        wonly_abandon "$label" "$cvol" "$leg"; return 1
    fi
    printf 'freeing_start\t%s\n' "$(lim 30 zpool get -Hp -o value freeing m39 2>&1 | head -n 1)" >> "$leg"
    lim 120 zfs destroy -r m39/wonly > /dev/null 2>&1 || true
    props=(-o recordsize=128k)
    [ "$WONLY_WRITER" = files ] || props=(-o recordsize=1M -o primarycache=all)
    if ! lim 120 zfs create -o mountpoint="$WONLY_DATA" "${props[@]}" -o compression=off m39/wonly \
        > "$d/zfs-create.txt" 2>&1; then
        printf 'rig_error\tzfs create: %s\n' "$(tail -n 1 "$d/zfs-create.txt")" >> "$leg"
        wonly_abandon "$label" "$cvol" "$leg"; phase_fail "$label" "zfs create m39/wonly"; return 1
    fi
    # The overwrites' file, written and uploaded before the leg's clock.
    t0=$(now_ms)
    rc=0
    lim 1200 python3 -I "$WONLY_PY" prep --dir "$WONLY_DATA" --mode "$WONLY_WRITER" --rand-mb "$WONLY_RAND_MB" \
        --over-mb "$WONLY_OVER_MB" > "$d/prep.txt" 2>&1 || rc=$?
    lim 300 zpool sync m39 > /dev/null 2>&1 || true
    printf 'prep_rc\t%s\nprep_ms\t%s\n' "$rc" $(($(now_ms) - t0)) >> "$leg"
    if [ "$rc" != 0 ]; then
        printf 'rig_error\tthe writer could not write its file: %s\n' "$(tail -n 1 "$d/prep.txt")" >> "$leg"
        wonly_abandon "$label" "$cvol" "$leg"; phase_fail "$label" "the writer's file"; return 1
    fi
    drain "$cvol" "$RUN" "$d/drain-prep.txt" 900 || log "$label: not drained before the writer in 900 s"
    if [ "$WONLY_WRITER" = over ]; then
        rc=0
        lim 600 python3 -I "$WONLY_PY" warm --dir "$WONLY_DATA" > "$d/warm.txt" 2>&1 || rc=$?
        printf 'warm_rc\t%s\n' "$rc" >> "$leg"
        rc=0
        lim 600 zpool wait -t free m39 > "$d/wait-free.txt" 2>&1 || rc=$?
        printf 'wait_free_rc\t%s\n' "$rc" >> "$leg"
    fi
    status "$cvol" "$RUN" > "$d/status-before.txt" 2>&1 || true
    printf 'writer_ms\t%s\n' "$(now_ms)" >> "$leg"
    wonly_writer "$d" --mode "$WONLY_WRITER" --rand-mb "$WONLY_RAND_MB" --keep-gb "$WONLY_KEEP_GB" \
        --over-mb "$WONLY_OVER_MB"
    sleep "$WONLY_UP_S"
    printf 'freeing_down\t%s\n' "$(lim 30 zpool get -Hp -o value freeing m39 2>&1 | head -n 1)" >> "$leg"
    printf 'down_ms\t%s\n' "$(now_ms)" >> "$leg"
    store_down || log "docker stop minio failed"
    sleep "$WONLY_OUTAGE_S"
    if store_back "$leg"; then
        t0=$(now_ms)
        rc=0
        lim "$WONLY_RESUME_S" zpool sync m39 > "$d/sync.txt" 2>&1 || rc=$?
        printf 'sync_rc\t%s\nsync_ms\t%s\n' "$rc" $(($(now_ms) - t0)) >> "$leg"
        sleep "$WONLY_BACK_S"
    else
        printf 'rig_error\tthe store did not answer 60 s after its start\n' >> "$leg"
    fi
    wonly_writer_stop 600
    printf 'writer_rc\t%s\nwriter_end_ms\t%s\n' "$WONLY_WRC" "$(now_ms)" >> "$leg"
    rc=0
    lim 600 zpool sync m39 > /dev/null 2>&1 || rc=$?
    printf 'final_sync_rc\t%s\n' "$rc" >> "$leg"
    t0=$(now_ms)
    rc=0
    lim 1800 zpool scrub -w m39 > "$d/scrub.txt" 2>&1 || rc=$?
    printf 'scrub_rc\t%s\nscrub_ms\t%s\n' "$rc" $(($(now_ms) - t0)) >> "$leg"
    pool_facts m39 "$leg"
    status "$cvol" "$RUN" > "$d/status-after.txt" 2>&1 || true
    lim 300 zfs destroy -r m39/wonly > "$d/destroy.txt" 2>&1 || log "$label: zfs destroy ended $?"
    # The next leg's cache volume would otherwise read the destroyed
    # dataset's blocks from the store to free them.
    rc=0
    lim 900 zpool wait -t free m39 > /dev/null 2>&1 || rc=$?
    printf 'end_wait_free_rc\t%s\n' "$rc" >> "$leg"
    xrc=$(pool_export m39)
    printf 'export_rc\t%s\n' "$xrc" >> "$leg"
    rc=0
    leg_end "$label" "$cvol" "$leg" 1800 || rc=1
    cleanup_wonly
    [ "$rc" = 0 ] || { phase_fail "$label" "skyzfsd detach: $(tail -n 2 "$d/detach.txt")"; return 1; }
    [ "$xrc" = 0 ] || { phase_fail "$label" "the export ended $xrc"; return 1; }
}
# LABEL CVOL LEG: a leg ended before its writer: the pool exported, the
# serve stopped, the device deleted, the file system taken down.
wonly_abandon() {
    pool_export m39 > /dev/null
    leg_end "$1" "$2" "$3" 120 || true
    cleanup_wonly
}
