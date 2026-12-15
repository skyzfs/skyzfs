# shellcheck shell=bash
# The cache rig's courses cfull, cfullb and cfullu (M3.8 step 3;
# docs/skyzfs-m3-notes.md, "M3.8: design note", item 1, points 4 to 7,
# item 2 and the rig plan, item 7, and N3): a volume whose image's file
# system is small and filled to the brim. The free-space hold, then
# ENOSPC from a direct write of the image, each held and retried, and
# the next sync succeeds; nothing failed, nothing answered before it was
# written. cache_full_check.py (handed the course by cache_check.py, the
# rig's CUT_CHECK) judges what it leaves. Sourced by cut-record.sh after
# cache-under-record.sh, whose helpers it uses with clone-record.sh's
# and cache-record.sh's; called by name (rec_cfull, rec_cfullb,
# rec_cfullu).
#
# The courses, one a policy:
#   cfull   a complete volume (cut-NAME, uploading as every volume of
#           the rig does), made on the small file system, a pool created
#           on it. Also the agent's refusals on this real node (item 1,
#           point 7): zfs_deadman_failmode continue, then panic, then
#           wait with kernel.hung_task_panic 1, each refused (exit 5,
#           the words), then wait and 0, which publishes.
#   cfullb  a cache volume: a clone of the seed's snapshot ct (clone-
#           record.sh's seed, on WORK as usual) made on the small file
#           system with a bound, the least the node allows plus the
#           volume's size, so that the file system fills before the
#           count reaches the bound: the holds are N3's, not the
#           fallback's (step 5).
#   cfullu  the same clone with no --bound (unbounded).
#
# Each course:
# 0. The file system: an ext4 of FULL_FS_MB on a loop file under WORK
#    (no reserved blocks), at WORK/cfull-fs; the volume's directory is
#    WORK/cfull-fs/vol. zfs_dirty_data_max is set to FULL_D before
#    anything is made, so the reserve, the floor 3 x FULL_D in 4 MiB
#    regions, fits the small file system (the node's own is gigabytes).
# 1. The volume served and the pool imported (cfull: created); a status
#    (s0) and the parameter read back.
# 2. Phase A, the free-space hold: a ballast file leaves FULL_ROOM above
#    the reserve; a writer on the pool (4 MiB files from /dev/urandom,
#    each one's SHA-256 kept, FULL_PACE_S apart: slower than the reserve
#    a second, so the timer sees the free space under the reserve before
#    the file system is full) runs until the status says writes are
#    held (a1). A `zpool sync` is begun then, FULL_HOLD_S pass (a2), the
#    ballast is removed (the release), and the sync and the lane's end
#    are waited for (a3).
# 3. Phase B, ENOSPC: with the lane empty and the writer going, the rig
#    takes every free byte of the file system at once (fallocate, then
#    direct writes until it is full): the free space the timer read last
#    is above the reserve, so a write that comes before its next read
#    passes the check and its direct write finds ENOSPC. Held (b1), a
#    sync begun, FULL_HOLD_S (b2), the fill removed, the sync and the
#    lane's end (b3). The writer runs unpaced from the fill to the
#    release, and a `zpool sync` is begun with the fill, so that writes
#    come before the timer's next read. Tried FULL_TRIES times at most, until serve's
#    standard error has the ENOSPC hold's line in the try (the timer can
#    read the file system before any write comes: that try saw the
#    free-space hold alone).
# 4. The end: the writer stopped, `zpool sync` (the next sync), `zpool
#    status -p`, the export, an import, every file's SHA-256 read back,
#    `zpool status -p` again; cfull: the agent's refusals; the export.
#
# A poller beside the course reads the status every FULL_POLL_S into
# poll.tsv: when, cache_hold, cache_writes_held, cache_fs_free, state,
# and the file system's free bytes as the rig reads them.
# A daemon that fails the volume, or ends, ends the course there: the
# pool is left (it may be suspended, with no server: POOL_LOST), a
# verdict, and the check judges what was recorded.
#
# Its files are in DIR/f:
# - dirty.txt: zfs_dirty_data_max read back; floor.txt: the floor the
#   rig worked out from it; kind.txt: complete, bounded or unbounded;
#   bound.txt: the bound given (none: no --bound); probe.{out,err,rc}:
#   the clone with a bound under any floor whose words name the least;
#   clone.{out,err,rc}; fs.txt: the file system's size, type and mount;
# - status-L.txt with L s0, a1, a2, a3, bK-1, bK-2, bK-3, end: a status
#   and, in fs-L.txt, the file system's free bytes (f_bavail x f_frsize)
#   read just after it; t-L.txt the time of the read (ms since the
#   epoch);
# - phases.tsv: NAME, time (ms), serve's standard error's length then:
#   a-begin, a-held, a-release, a-end, bK-begin, bK-fill, bK-held,
#   bK-release, bK-end;
# - sync-L.tsv (L a, bK, final): begun, returned (ms), status; and
#   sync-L-at-release.txt: pending or returned, at the release;
# - files.tsv (NAME SHA-256) and writer.tsv (rc, files, ended
#   yes|limit); digests.tsv (NAME WANT GOT); pool-status.txt (after the
#   next sync) and pool-status-read.txt (after the read-back);
# - poll.tsv; fill-K.txt (the bytes the fill took); kick-K.tsv (how
#   the kick's copy into the pool and its sync ended); tries.txt;
# - agent-L.{set,rc,out,err} (cfull): the setting, the agent's publish;
# - lost.txt: why the course ended early (the volume failed, or serve
#   ended); verdicts.tsv; the seed's files (cfullb, cfullu).
#
# The names this file uses that cut-record.sh, cache-record.sh,
# clone-record.sh, bound-record.sh and cache-under-record.sh set are not
# visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The daemon's words, as #245 (M3.8 step 3) says them: fix them here
# and in cache_full_check.py together. ---
# The ENOSPC hold's line on serve's standard error (space.rs, hold_said).
FULL_ENOSPC_WORDS='(ENOSPC; the ENOSPC hold, cache_hold enospc)'
# The parameter the reserve is 3 times, and the agent's two settings.
FULL_PARAM=zfs_dirty_data_max
FULL_FAILMODE=zfs_deadman_failmode
FULL_HUNG=/proc/sys/kernel/hung_task_panic

# --- The courses' own figures. ---
FULL_D=${CUT_FULL_D:-$((16 << 20))}
FULL_FS_MB=${CUT_FULL_FS_MB:-512}
FULL_ROOM=$((32 << 20))
FULL_FILE_MB=4
FULL_KICK_MB=8
FULL_PACE_S=0.5
FULL_FILES_MAX=80
FULL_HOLD_S=10
FULL_SEE_S=60
FULL_WAKE_S=60
FULL_TRIES=5
FULL_POLL_S=0.1
FULL_IMG=$WORK/cfull-fs.img
FULL_MNT=$WORK/cfull-fs
# The agent's runs (cfull): LABEL:FAILMODE:HUNG_TASK_PANIC, in order; the
# last is the node as the agent wants it.
FULL_AGENT_CASES="continue:continue:0 panic:panic:0 hung:wait:1 accepted:wait:0"
AGENT=${CUT_AGENT:-}
FULL_POLL=""; FULL_SYNC=""; FULL_KICKS=""; FULL_SAVED_FAILMODE=""; FULL_SAVED_HUNG=""
for r in $RECS; do
    [[ " $FULL_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    if [ "$r" = cfull ] && [ ! -x "$AGENT" ]; then
        echo "$r needs CUT_AGENT, the agent's binary (bins/skyzfs-agent)" >&2; exit 64
    fi
done

# The time in ms since the epoch, from bash's own clock and not date(1):
# Ubuntu 26.04's date is uutils', whose `%3N` drops the zeros that lead
# the nanoseconds (0.0691 s printed as 691 ms; uu_date 0.9.0 to 0.12.0),
# so a time in the first 100 ms of a second read up to 900 ms late (run
# 48887222597: the release mark 214069 written 214691, and a sync that
# returned 566 ms after it judged 56 ms before it). EPOCHREALTIME has
# six digits after its separator, which the locale names.
full_now() { local t=${EPOCHREALTIME/[^0-9]/}; echo $((10#$t / 1000)); }
# KEY: its value in the status on stdin.
full_key() { sed -n "s/^$1 //p" | head -n 1; }
# The file system's free bytes as an unprivileged writer has them.
full_fs_free() { stat -f -c '%a %S' "$FULL_MNT" | awk '{ print $1 * $2 }'; }
# 3 x BYTES rounded up to whole 4 MiB regions.
full_floor() { echo $(( (3 * $1 + (4 << 20) - 1) / (4 << 20) * (4 << 20) )); }
# NAME: a mark in phases.tsv: the time and serve's standard error's length.
full_mark() {
    printf '%s\t%s\t%s\n' "$1" "$(full_now)" "$(stat -c %s "$SERVE_LOG" 2>/dev/null || echo 0)" >> "$CDIR/phases.tsv"
}
# LABEL: a status, then the free bytes, with the time of the read.
full_status() {
    full_now > "$CDIR/t-$1.txt"
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-$1.txt" 2>&1 || true
    full_fs_free > "$CDIR/fs-$1.txt" 2>&1 || true
}
# The small file system, mounted at FULL_MNT, and anything left of an
# earlier course taken down first.
full_fs_down() {
    local l _i
    for _i in 1 2 3 4 5; do
        mountpoint -q "$FULL_MNT" 2>/dev/null || break
        umount "$FULL_MNT" 2>/dev/null || umount -l "$FULL_MNT" 2>/dev/null || true
    done
    for l in $(losetup -n -O NAME -j "$FULL_IMG" 2>/dev/null); do losetup -d "$l" 2>/dev/null || true; done
    rm -f "$FULL_IMG"
}
full_fs_up() {
    local loop
    full_fs_down
    truncate -s "${FULL_FS_MB}M" "$FULL_IMG"
    loop=$(losetup --find --show "$FULL_IMG") || rig_error "no loop device for $FULL_IMG"
    mkfs.ext4 -q -F -m 0 -E lazy_itable_init=0,lazy_journal_init=0 "$loop" > /dev/null 2>&1 \
        || rig_error "mkfs.ext4 of $loop failed"
    mkdir -p "$FULL_MNT"
    mount "$loop" "$FULL_MNT" || rig_error "mounting $loop at $FULL_MNT failed"
}
# Before begin (record): the file system, the parameter, and for cfull
# the volume's place on it (begin_daemon makes the volume at VOL).
full_pre() {
    # The hooks first: a mkfs, mount or tuning that fails still has the
    # loop device and its file taken down by the cleanup.
    AT_CLEANUP=full_cleanup
    AFTER_DETACH=full_fs_down
    full_fs_up
    zfs_tune "$FULL_PARAM" "$FULL_D"
    [ "$1" != cfull ] || VOL=$FULL_MNT/vol
}
# The course's own cleanup (cut-record.sh's AT_CLEANUP): the poller, a
# sync left, and the agent's two settings put back.
full_cleanup() {
    [ -z "$FULL_POLL" ] || { touch "$WORK/cfull.poll.stop"; kill "$FULL_POLL" 2>/dev/null; }
    [ -z "$FULL_SYNC" ] || kill "$FULL_SYNC" 2>/dev/null
    full_kicks_kill
    full_agent_restore
}
full_agent_restore() {
    [ -z "$FULL_SAVED_FAILMODE" ] || echo "$FULL_SAVED_FAILMODE" > "$ZFS_PARAMS/$FULL_FAILMODE" 2>/dev/null || true
    [ -z "$FULL_SAVED_HUNG" ] || echo "$FULL_SAVED_HUNG" > "$FULL_HUNG" 2>/dev/null || true
}
full_poll_start() {
    rm -f "$WORK/cfull.poll.stop"
    (
        local st
        while [ ! -e "$WORK/cfull.poll.stop" ]; do
            st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || true
            printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$(full_now)" "$(full_key cache_hold <<< "$st")" \
                "$(full_key cache_writes_held <<< "$st")" "$(full_key cache_fs_free <<< "$st")" \
                "$(full_key state <<< "$st")" "$(full_fs_free 2>/dev/null)"
            sleep "$FULL_POLL_S"
        done
    ) >> "$CDIR/poll.tsv" 2>/dev/null &
    FULL_POLL=$!
}
full_poll_stop() {
    [ -n "$FULL_POLL" ] || return 0
    touch "$WORK/cfull.poll.stop"
    wait "$FULL_POLL" 2>/dev/null || true
    FULL_POLL=""
}
# The writer on the pool, until WORK/writer.stop or FULL_FILES_MAX files.
full_writer_start() {
    rm -f "$WORK/writer.stop"
    touch "$WORK/cfull.pace"
    : > "$CDIR/files.tsv"
    (
        local k=0 s tmp=$WORK/cfull-w.tmp
        while [ ! -e "$WORK/writer.stop" ] && [ "$k" -lt "$FULL_FILES_MAX" ]; do
            k=$((k + 1))
            head -c $((FULL_FILE_MB << 20)) /dev/urandom > "$tmp" || exit 5
            s=$(sha256sum < "$tmp")
            cp "$tmp" "$MNT/w$k" || { echo "writing w$k failed" >&2; exit 3; }
            printf 'w%s\t%s\n' "$k" "${s%% *}" >> "$CDIR/files.tsv"
            [ ! -e "$WORK/cfull.pace" ] || sleep "$FULL_PACE_S"
        done
    ) 2> "$CDIR/writer.err" &
    WRITER=$!
}
# The writer asked to end; writer.tsv says how. One that does not end in
# 120 s is left (it may be in the kernel on a pool that does not answer).
full_writer_end() {
    local _i rc=0 how=yes
    touch "$WORK/writer.stop"
    for _i in $(seq 1 480); do kill -0 "$WRITER" 2>/dev/null || break; sleep 0.25; done
    if kill -0 "$WRITER" 2>/dev/null; then how=limit; rc=none; else wait "$WRITER" || rc=$?; fi
    printf 'rc\t%s\nfiles\t%s\nended\t%s\n' "$rc" "$(grep -c "^w" "$CDIR/files.tsv")" "$how" > "$CDIR/writer.tsv"
    WRITER=""
}
# LABEL: `zpool sync` in the background; sync-LABEL.tsv when it returns.
full_sync_bg() {
    rm -f "$CDIR/sync-$1.tsv"
    (
        local t0 rc=0
        t0=$(full_now)
        lim 600 zpool sync "$POOL" > /dev/null 2>&1 || rc=$?
        printf '%s\t%s\t%s\n' "$t0" "$(full_now)" "$rc" > "$CDIR/sync-$1.tsv"
    ) &
    FULL_SYNC=$!
}
# LABEL: sync-LABEL-at-release.txt says whether it has returned.
full_sync_at_release() {
    if [ -s "$CDIR/sync-$1.tsv" ]; then echo returned; else echo pending; fi > "$CDIR/sync-$1-at-release.txt"
}
# LABEL: up to FULL_WAKE_S for the sync to return.
full_sync_wait() {
    local _i
    for _i in $(seq 1 $((FULL_WAKE_S * 4))); do [ ! -s "$CDIR/sync-$1.tsv" ] || break; sleep 0.25; done
    [ -s "$CDIR/sync-$1.tsv" ] || kill "$FULL_SYNC" 2>/dev/null || true
    FULL_SYNC=""
}
# Whether the volume still serves: 1, with lost.txt and a verdict, where
# serve has ended or the status says the volume failed. The course then
# ends: the pool is left as it is.
full_alive() {
    local st why=""
    if ! kill -0 "$SERVE_PID" 2>/dev/null; then
        why="skyzfsd serve ended: $(tail -n 3 "$SERVE_LOG" | tr '\n' ' ')"
    else
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null | full_key state) || st=""
        [[ $st != failed* ]] || why="the volume failed (state $st): $(tail -n 3 "$SERVE_LOG" | tr '\n' ' ')"
    fi
    [ -n "$why" ] || return 0
    echo "$why" > "$CDIR/lost.txt"
    cache_verdict not_failed "$why"
    return 1
}
# The course ends where the volume was lost: the pool, which may be
# suspended with no server, is not exported (POOL_LOST), and a serve
# still running with its volume failed is killed, so that end() stops
# no daemon (a stop and a detach under a suspended pool would be the
# rig's error before the check); the cleanup detaches the device, and
# only then takes the file system down (AFTER_DETACH).
full_lost() {
    full_poll_stop
    [ -z "$WRITER" ] || { touch "$WORK/writer.stop"; kill -9 "$WRITER" 2>/dev/null || true; WRITER=""; }
    [ -z "$FULL_SYNC" ] || { kill "$FULL_SYNC" 2>/dev/null || true; FULL_SYNC=""; }
    full_kicks_kill
    POOL_LOST=1
    DAEMON_GONE=1
    if [ -n "$SERVE_PID" ]; then
        kill -0 "$SERVE_PID" 2>/dev/null && kill -9 "$SERVE_PID" 2>/dev/null
        serve_end 10 || true
        echo "${SERVE_RC:-unknown}" > "$CDIR/serve-end.txt"
        SERVE_PID=""
    fi
    if [ -n "$WATCH_PID" ]; then kill "$WATCH_PID" 2>/dev/null; wait "$WATCH_PID" 2>/dev/null || true; WATCH_PID=""; fi
}
# Up to FULL_SEE_S for the status to say writes are held; 1 if it did
# not, or the volume was lost (lost.txt says which).
full_until_held() {
    local _i n
    for _i in $(seq 1 $((FULL_SEE_S * 4))); do
        n=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null | full_key cache_writes_held) || n=""
        [[ $n =~ ^[1-9][0-9]*$ ]] && return 0
        full_alive || return 1
        sleep 0.25
    done
    return 1
}
# Up to 30 s for the lane to be empty and the hold none.
full_until_free() {
    local _i st
    for _i in $(seq 1 120); do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        [ "$(full_key cache_writes_held <<< "$st")" = 0 ] && [ "$(full_key cache_hold <<< "$st")" = none ] && return 0
        sleep 0.25
    done
    return 1
}
# K: every free byte of the file system taken at once, into fill-K and
# fill-K.d; fill-K.txt says how many bytes. As soon as the fallocate
# returns, before the last bytes are taken by direct writes, a file kK of
# FULL_KICK_MB (its SHA-256 in files.tsv with the writer's) is written to
# the pool and a `zpool sync` begun, in the background: allocating
# writes come to the device at once, before the timer's next read. On
# arm64 (run 48757436246) cfullb's five tries with a sync begun only after
# the direct writes all saw the free-space hold alone, and on ubuntu-24.04
# (run 48761383970) a sync with no file of its own took up to four tries.
full_fill() {
    local free s src=$WORK/cfull-kick-$1.tmp
    head -c $((FULL_KICK_MB << 20)) /dev/urandom > "$src"
    s=$(sha256sum < "$src")
    printf 'k%s\t%s\n' "$1" "${s%% *}" >> "$CDIR/files.tsv"
    free=$(full_fs_free)
    [ "$free" -le $((256 << 10)) ] || fallocate -l $((free - (256 << 10))) "$FULL_MNT/fill-$1" 2>/dev/null || true
    full_kick "$1" "$src" &
    FULL_KICKS="$FULL_KICKS $!"
    "$DD" if=/dev/zero of="$FULL_MNT/fill-$1.d" bs=4096 oflag=direct status=none 2>/dev/null || true
    echo "$free" > "$CDIR/fill-$1.txt"
}

# The kick of try K, in the background: its own source copied into the
# pool and a sync, each under lim; kick-K.tsv says how each ended. The
# source is the try's own, so a copy that is slow does not read the next
# try's.
full_kick() {
    local crc=0 src=0
    lim 600 cp "$2" "$MNT/k$1" > /dev/null 2>&1 || crc=$?
    lim 600 zpool sync "$POOL" > /dev/null 2>&1 || src=$?
    rm -f "$2"
    printf 'cp\t%s\nsync\t%s\n' "$crc" "$src" > "$CDIR/kick-$1.tsv"
}

# Every kick ended before the final sync and the read-back: each is given
# FULL_WAKE_S, then it and what it runs are killed (its kick-K.tsv then
# missing, and its file's digest says what the pool kept).
full_kicks_wait() {
    local p _i
    for p in $FULL_KICKS; do
        for _i in $(seq 1 $((FULL_WAKE_S * 4))); do kill -0 "$p" 2>/dev/null || break; sleep 0.25; done
    done
    full_kicks_kill
}
full_kicks_kill() {
    local p
    for p in $FULL_KICKS; do
        pkill -9 -P "$p" 2>/dev/null || true
        kill -9 "$p" 2>/dev/null || true
        wait "$p" 2>/dev/null || true
    done
    FULL_KICKS=""
}
# Phase A, the free-space hold. 1 where the volume was lost.
full_phase_a() {
    local reserve free ballast
    reserve=$(full_key cache_reserve < "$CDIR/status-s0.txt")
    [[ $reserve =~ ^[1-9][0-9]*$ ]] || reserve=$(cat "$CDIR/floor.txt")
    free=$(full_fs_free)
    ballast=$((free - reserve - FULL_ROOM))
    full_mark a-begin
    [ "$ballast" -le 0 ] || fallocate -l "$ballast" "$FULL_MNT/ballast" || rig_error "the ballast of $ballast bytes failed"
    full_writer_start
    if ! full_until_held; then
        [ ! -s "$CDIR/lost.txt" ] || return 1
        full_status a1
        log "$NAME: no write held $FULL_SEE_S s after the ballast"
        full_mark a-none
        rm -f "$FULL_MNT/ballast"
        return 0
    fi
    full_mark a-held
    full_status a1
    full_sync_bg a
    sleep "$FULL_HOLD_S"
    full_status a2
    full_alive || return 1
    full_sync_at_release a
    full_mark a-release
    rm -f "$FULL_MNT/ballast"
    full_sync_wait a
    full_until_free || true
    full_status a3
    full_mark a-end
    full_alive
}
# Phase B, ENOSPC, try K. 1 where the volume was lost.
full_phase_b() {
    local k=$1 off
    full_mark "b$k-begin"
    full_until_free || true
    sleep 2
    # The writer at full speed and a sync at once: writes come to the
    # device before the timer's next read (run 48755121339: cfullu's three
    # tries at the pace saw the free-space hold alone).
    # The mark before the fill: a write can find ENOSPC, and serve say so,
    # before the fill has returned (run 48757436246: cfull's ENOSPC line
    # fell before a mark taken after it).
    full_mark "b$k-fill"
    # The offset the check reads the try from: the mark's own.
    off=$(tail -n 1 "$CDIR/phases.tsv" | cut -f3)
    rm -f "$WORK/cfull.pace"
    full_fill "$k"
    if ! full_until_held; then
        [ ! -s "$CDIR/lost.txt" ] || return 1
        full_status "b$k-1"
        full_mark "b$k-none"
        touch "$WORK/cfull.pace"
        rm -f "$FULL_MNT/fill-$k" "$FULL_MNT/fill-$k.d"
        return 0
    fi
    full_mark "b$k-held"
    full_status "b$k-1"
    full_sync_bg "b$k"
    sleep "$FULL_HOLD_S"
    full_status "b$k-2"
    full_alive || return 1
    full_sync_at_release "b$k"
    full_mark "b$k-release"
    touch "$WORK/cfull.pace"
    rm -f "$FULL_MNT/fill-$k" "$FULL_MNT/fill-$k.d"
    full_sync_wait "b$k"
    full_until_free || true
    full_status "b$k-3"
    full_mark "b$k-end"
    full_alive || return 1
    # Not a pipe: under pipefail, grep -q ending early fails tail.
    if grep -qF "$FULL_ENOSPC_WORDS" < <(tail -c +$((off + 1)) "$SERVE_LOG"); then echo "$k" > "$CDIR/tries.txt"; fi
    return 0
}
# The agent's publish with zfs_deadman_failmode FAILMODE and
# kernel.hung_task_panic HUNG (LABEL:FAILMODE:HUNG), each put back after.
full_agent() {
    local label=$1 mode=$2 hung=$3 rc=0 adir=$WORK/cfull-agent-$1
    rm -rf "$adir"; mkdir -p "$adir"
    echo "$mode" > "$ZFS_PARAMS/$FULL_FAILMODE" || rig_error "setting $FULL_FAILMODE to $mode failed"
    echo "$hung" > "$FULL_HUNG" || rig_error "setting $FULL_HUNG to $hung failed"
    printf '%s %s\n' "$(cat "$ZFS_PARAMS/$FULL_FAILMODE")" "$(cat "$FULL_HUNG")" > "$CDIR/agent-$label.set"
    timeout 300 "$AGENT" publish --volume "$VOL" --run "$RUN" --device "$DEV" --pool "$POOL" --dir "$adir" \
        > "$CDIR/agent-$label.out" 2> "$CDIR/agent-$label.err" || rc=$?
    full_agent_restore
    echo "$rc" > "$CDIR/agent-$label.rc"
    log "$NAME: the agent with $mode and hung_task_panic $hung ended $rc"
}
full_agents() {
    local c label mode hung
    FULL_SAVED_FAILMODE=$(cat "$ZFS_PARAMS/$FULL_FAILMODE") || rig_error "no $FULL_FAILMODE"
    FULL_SAVED_HUNG=$(cat "$FULL_HUNG" 2>/dev/null || echo 0)
    for c in $FULL_AGENT_CASES; do
        IFS=: read -r label mode hung <<< "$c"
        full_agent "$label" "$mode" "$hung"
    done
}
# The clone (cfullb, cfullu) on the small file system, served, its pool
# imported. With `bounded`, its bound is the least the node allows (from
# a clone's refusal of a bound under any floor) plus the volume's size.
full_clone() {
    local opt=() rc=0 least
    clone_seed
    if [ "$1" = bounded ]; then
        timeout 180 "$SKYZFSD" clone --dir "$WORK/cfull-probe" --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" \
            --volume "clfp-$NAME" --from "cut-$NAME" --snapshot "$CLONE_T" --run-dir "$RUN" --bound 4096 \
            > "$CDIR/probe.out" 2> "$CDIR/probe.err" || rc=$?
        echo "$rc" > "$CDIR/probe.rc"
        least=$(cat "$CDIR/probe.out" "$CDIR/probe.err" | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1)
        [ -n "$least" ] || rig_error "the clone's refusal of --bound 4096 named no least bound: $(tail -n 2 "$CDIR/probe.err")"
        opt=(--bound $((least + (VDEV_MB << 20))))
        echo $((least + (VDEV_MB << 20))) > "$CDIR/bound.txt"
    else
        echo none > "$CDIR/bound.txt"
    fi
    VOL=$FULL_MNT/vol
    rc=0
    timeout 180 "$SKYZFSD" clone --dir "$VOL" --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" \
        --volume "clf-$NAME" --from "cut-$NAME" --snapshot "$CLONE_T" --run-dir "$RUN" "${opt[@]}" \
        > "$CDIR/clone.out" 2> "$CDIR/clone.err" || rc=$?
    echo "$rc" > "$CDIR/clone.rc"
    [ "$rc" = 0 ] || rig_error "skyzfsd clone ${opt[*]:-(no bound)} ended $rc: $(tail -n 2 "$CDIR/clone.err")"
    SERVE_ARGS=()
    serve_start 1
    import_pool
}
# The course: KIND complete, bounded or unbounded.
full_course() {
    local k
    CDIR=$RDIR/f
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"; : > "$CDIR/phases.tsv"; : > "$CDIR/poll.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    echo "$1" > "$CDIR/kind.txt"
    cat "$ZFS_PARAMS/$FULL_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $FULL_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$FULL_D" ] || rig_error "$FULL_PARAM reads $(cat "$CDIR/dirty.txt"), not $FULL_D"
    full_floor "$FULL_D" > "$CDIR/floor.txt"
    printf '%s %s %s\n' "$((FULL_FS_MB << 20))" "$(stat -f -c %T "$FULL_MNT")" "$FULL_MNT" > "$CDIR/fs.txt"
    if [ "$1" = complete ]; then
        echo none > "$CDIR/bound.txt"
        create_pool
    else
        full_clone "$1"
    fi
    full_status s0
    full_poll_start
    if ! full_phase_a; then full_lost; return 0; fi
    for k in $(seq 1 "$FULL_TRIES"); do
        if ! full_phase_b "$k"; then full_lost; return 0; fi
        [ ! -s "$CDIR/tries.txt" ] || break
    done
    full_writer_end
    full_kicks_wait
    rm -f "$CDIR/sync-final.tsv"
    full_sync_bg final
    full_sync_wait final
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status.txt" 2>&1 || true
    full_alive || { full_lost; return 0; }
    export_pool
    import_pool
    full_digests
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status-read.txt" 2>&1 || true
    [ "$1" != complete ] || full_agents
    full_poll_stop
    full_status end
    export_pool
}
# Every file the writer wrote, read back after the import: NAME WANT GOT.
full_digests() {
    local name want got
    : > "$CDIR/digests.tsv"
    while IFS=$'\t' read -r name want; do
        got=$(lim 120 sha256sum < "$MNT/$name" 2>/dev/null) || got="unreadable"
        printf '%s\t%s\t%s\n' "$name" "$want" "${got%% *}" >> "$CDIR/digests.tsv"
    done < "$CDIR/files.tsv"
}
rec_cfull() { full_course complete; }
rec_cfullb() { full_course bounded; }
rec_cfullu() { full_course unbounded; }
