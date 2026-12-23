# shellcheck shell=bash
# The cache rig's courses (M3.1c, design §5.1's `cache` policy): a
# volume made as a cache of a commit in object storage, served by the
# real daemon with its uploads, a pool on it, and the daemon killed at a
# point of a cut's commit. cache_check.py (the courses' CUT_CHECK) then
# reads the volume's lineage in object storage and imports head on node
# B, which has only the bucket. Sourced by cut-record.sh, which calls a
# course by name (rec_cput ...).
#
# Each course:
# 1. The seed. The volume cut-recording-record.sh's begin_daemon made
#    (complete, uploading) takes a pool and two rounds of files, is
#    exported and drained, and its serve stops with SIGTERM: exit 0,
#    which lets the lease go. Head is then H0, the seed's. Node B keeps
#    it under the ref rig-base (copy-ref), for the control.
# 2. The cache volume C, in a directory of its own: `skyzfsd create
#    ... CACHE_CREATE` (the test hooks' create of a cache volume whose
#    base is the remote volume's head), served (serve 1 of C), the pool
#    imported. Its files of the seed are read back through C, whose
#    blocks are all absent: every read goes through the fetch from H0.
# 3. A writer on the pool; once C has uploaded a cut, serve 1 stops with
#    SIGTERM (exit 0), and serve 2 takes the device over with the
#    course's kill point (--kill-at-upload POINT); the daemon kills itself
#    there. ckill has no point: the rig kills serve 2 with -9 once it has
#    uploaded a cut. Node B's row and log right after the kill.
# 4. Serve 3 takes the device over with no hook. The writer stops, a
#    round of files, the snapshot cend and its files' digests, the
#    export, the drain; serve 3's status; node B's row and log.
# 5. Serve 3 stops with SIGTERM (exit 0) and serve 4 takes the device
#    over: `skyzfsd volume` then says the base the map holds, which
#    must be head. Serve 4 follows a SIGTERM stop and the page cache is
#    kept, so this shows the advance written, not synced (#207's
#    power-cut tests show that).
#
# cnodesc: steps 1 and 2, a writer, and once C has uploaded a cut, node
# B commits onto head (move-head, guarded by the row it read): head no
# longer is C's base or its pending cut's commit. Node B then puts a row
# of a cut that is not C's naming its own commit, so that only exact
# descent stops C: the withdrawn walk from the row's commit reaches C's
# base. The rig writes and
# syncs until the status says no_descent (60 s at most), then for 20 s
# more: no commit of C's may land after node B's (log-after.txt), and
# the status must say uploads and eviction stopped.
#
# Its files are in DIR/c:
# - seed-row.txt, seed-log.txt, base-ref.txt: node B's row, log and
#   copy-ref after the seed;
# - create-cache.log, create-cache-args.txt; volume-K.txt (`skyzfsd
#   volume` of serve K);
# - seed-read.sha256: the seed's last snapshot's files read through C;
#   seed-snap.txt: its name;
# - kill.tsv: the point, serve 2's exit status and how it ended
#   (hook/rig/none); kill-row.txt, kill-log.txt; serve-2.log (the
#   hook's own line); kill-pre-drain.txt (serve 1 at rest before its
#   stop, and `pool_group N`, the pool's last group that wrote);
# - end-status.txt (serve 3 at rest), end-row.txt and end-log.txt;
#   cend.sha256;
# - moved.txt, rowset.txt (node B's row put on its own commit),
#   nodesc-status.txt, log-after.txt, row-after.txt (cnodesc);
# - verdicts.tsv: what the daemon did wrong in a step (PIN, text).
#
# The names this file uses that cut-record.sh sets are not visible to the
# linter here.
# shellcheck disable=SC2034,SC2153,SC2329
# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"
# The test hooks' create of a cache volume (N1 of the course's plan):
# its options after --endpoint, --bucket and --volume. CUT_CACHE_CREATE
# names others, separated by spaces.
read -r -a CACHE_CREATE <<< "${CUT_CACHE_CREATE:---cache-of-head}"
# How long serve 2 has to reach its point (or, in ckill, to upload a cut).
CACHE_KILL_WAIT_S=${CACHE_KILL_WAIT_S:-300}
# The state of the cut node B's row names in cnodesc: none of C's.
CACHE_FOREIGN_STATE=5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a
# Each course's kill point (--kill-at-upload) on serve 2, or `kill` for
# the rig's own kill -9, or `none` (cnodesc).
cache_point() {
    case $1 in
        cput) echo put:1 ;;
        cpend) echo pending:1 ;;
        cswap) echo swap:1 ;;
        cadv) echo advance:1 ;;
        ckill) echo kill ;;
        cnodesc) echo none ;;
        *) return 1 ;;
    esac
}
for r in $RECS; do
    [[ " $CACHE_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
done
# The start check's plant (M3.8, #267, a test-hooks build): the uploader
# makes no start check, so that a `cache` volume restarted with no cut
# held keeps eviction not allowed until a cut's check, as before #267.
# The courses that restart at the bound with no cut and count on that
# state (chtags, chtagsc, cevictne, ckevict) serve that restart with it.
# Fix it here and in cache_start_check.py together.
CACHE_START_PLANT=no-start-check

# FILE: whether this skyzfsd's help offers `--plant CACHE_START_PLANT`:
# START_PLANT the option and its word, and the word in DIR/FILE, where it
# does; else START_PLANT empty and `not offered` (a daemon from before
# #267, which makes no start check, so that the restart needs no plant).
# The help is kept in DIR/start-help.txt; one that ends nonzero is the
# rig's error.
cache_start_plant() {
    local rc=0
    timeout 30 "$SKYZFSD" help > "$CDIR/start-help.txt" 2>&1 || rc=$?
    if [ "$rc" != 0 ] || ! grep -q 'skyzfsd' "$CDIR/start-help.txt"; then
        rig_error "skyzfsd help ended $rc, or with no usage: $(tail -n 2 "$CDIR/start-help.txt")"
    fi
    if grep -qE -- "--plant[^]]*(^|[^a-z-])${CACHE_START_PLANT}([^a-z-]|\$)" "$CDIR/start-help.txt"; then
        START_PLANT=(--plant "$CACHE_START_PLANT")
        echo "$CACHE_START_PLANT" > "$CDIR/$1"
    else
        START_PLANT=()
        echo "not offered" > "$CDIR/$1"
    fi
}

# PIN TEXT: a verdict of the course, for the check.
cache_verdict() {
    printf '%s\t%s\n' "$1" "$(printf '%s' "$2" | tr '\t\n' '  ')" >> "$CDIR/verdicts.tsv"
    log "$NAME: verdict $1: $2"
}
# The rig's error after a verdict: the recording ends 1 where the course
# had found one, else 2.
cache_judged() {
    [ -s "$CDIR/verdicts.tsv" ] && return 1
    return 2
}
# FILE: node B's log of the volume into DIR/c/FILE; 4 (a commit it
# cannot read) is the check's to judge, anything else but 0 the rig's
# error.
cache_log() {
    local rc=0
    nodeb log > "$CDIR/$1" 2> "$CDIR/$1.err" || rc=$?
    [ "$rc" = 0 ] || [ "$rc" = 4 ] || rig_error "node B's log failed ($rc): $(tail -n 2 "$CDIR/$1.err")"
    printf '%s\n' "$rc" > "$CDIR/$1.rc"
}
# K: `skyzfsd volume` of the serve running, into DIR/c/volume-K.txt.
# K [soft]: serve K's `skyzfsd volume` into volume-K.txt. With soft, a
# failure is left in the file for the check (which reads no base there
# and says so) and the course goes on: serve 2 may die at its hook
# before it answers, and a course that ended there would leave the pool
# imported on a device with no server for the next course (run
# 47160429413: every course after cput failed at zpool create).
cache_volume() {
    timeout 30 "$SKYZFSD" volume --dir "$VOL" --run-dir "$RUN" > "$CDIR/volume-$1.txt" 2>&1 && return 0
    [ "${2:-}" = soft ] || rig_error "skyzfsd volume of serve $1 failed: $(tail -n 2 "$CDIR/volume-$1.txt")"
}
# K: stop the serve running with SIGTERM; exit 0 or a verdict. The
# device stays, for the next serve to take over.
cache_stop() {
    kill -TERM "$SERVE_PID" 2>/dev/null || rig_error "SIGTERM to serve $1 failed: it had ended ($(tail -n 2 "$SERVE_LOG"))"
    serve_end 60 || { kill -9 "$SERVE_PID" 2>/dev/null; serve_end 10 || true; SERVE_PID=""
        cache_verdict daemon_stopped "serve $1 did not end 60 s after SIGTERM: $(tail -n 2 "$SERVE_LOG")"; return 0; }
    [ "$SERVE_RC" = 0 ] || cache_verdict daemon_stopped "serve $1 ended with $SERVE_RC on SIGTERM: $(tail -n 2 "$SERVE_LOG")"
}
# The seed (step 1): a pool on the complete volume, uploaded, its serve
# stopped; node B's row, log and the ref rig-base.
cache_seed() {
    create_pool
    load 2
    export_pool
    end_row
    cp "$RDIR/end-row.txt" "$CDIR/seed-row.txt"
    watcher_stop
    cache_log seed-log.txt
    nodeb copy-ref --ref head --to rig-base > "$CDIR/base-ref.txt" 2>&1 \
        || rig_error "node B could not copy head to rig-base: $(tail -n 2 "$CDIR/base-ref.txt")"
    cache_stop seed
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$CDIR/detach-seed.log" 2>&1 \
        || rig_error "skyzfsd detach of the seed failed: $(tail -n 2 "$CDIR/detach-seed.log")"
    rm -rf "${VOL:?}" "$VOL.ready"
    # The seed's request log, instances and serve log stay apart from C's.
    mv "$RDIR/requests.tsv" "$CDIR/seed-requests.tsv"
    mv "$RDIR/instances.tsv" "$CDIR/seed-instances.tsv"
    mv "$RDIR/serve.log" "$CDIR/seed-serve.log"
}
# The cache volume C (step 2), at VOL again, served (serve 1) and the
# pool imported; the seed's last snapshot's files read through C.
cache_begin() {
    local snap
    mkdir -p "$RUN"
    echo "${CACHE_CREATE[*]}" > "$CDIR/create-cache-args.txt"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 90 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" \
        > "$CDIR/create-cache.log" 2>&1 \
        || rig_error "skyzfsd create of the cache volume failed: $(tail -n 2 "$CDIR/create-cache.log")"
    SERVE_ARGS=()
    serve_start 1
    cache_volume 1
    import_pool
    snap=$(tail -n 1 "$RDIR/snaps.tsv" | cut -f 1)
    [ -n "$snap" ] || rig_error "the seed took no snapshot"
    echo "$snap" > "$CDIR/seed-snap.txt"
    (cd "$MNT/.zfs/snapshot/$snap" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/seed-read.sha256" 2> "$CDIR/seed-read.err" \
        || cache_verdict reads_through_base "reading $snap's files through the cache volume failed: $(tail -n 2 "$CDIR/seed-read.err")"
}
# A writer on the pool until WORK/writer.stop (1 MiB files c0..c39 and a
# sync each), as ukill's.
cache_writer() {
    rm -f "$WORK/writer.stop"
    ( k=0
      while [ ! -e "$WORK/writer.stop" ] && [ "$k" -lt 4000 ]; do
          k=$((k + 1))
          dd if=/dev/urandom of="$MNT/c$((k % 40))" bs=64K count=16 status=none
          zpool sync "$POOL"
      done
      echo "$k files" ) > "$CDIR/writer.log" 2>&1 &
    WRITER=$!
}
cache_writer_end() {
    local _i
    touch "$WORK/writer.stop"
    for _i in $(seq 1 300); do kill -0 "$WRITER" 2>/dev/null || break; sleep 1; done
    if kill -0 "$WRITER" 2>/dev/null; then
        kill -9 "$WRITER" 2>/dev/null
        rig_error "the writer did not end 300 s after it was asked"
    fi
    wait "$WRITER" || rig_error "the writer failed: $(tail -n 2 "$CDIR/writer.log")"
    WRITER=""
}
# How long cache_counted waits, and where the pools' kstats are.
CACHE_COUNTED_S=${CACHE_COUNTED_S:-300}
CACHE_KSTAT=${CACHE_KSTAT:-/proc/spl/kstat/zfs}
# After a sync, with nothing writing: until the pool has no group under
# way and the status counts the cut of its newest group that wrote
# (cut_group), that group then in CACHE_LAST. The daemon writes its
# status every 100 ms, so a status read as the sync returns can still be
# the one from before that cut, idle with none held (run 51317144922:
# serve 1 was stopped with the cut held, and serve 2 committed it at its
# start). Every group that writes is a cut. A daemon that does not count
# it within CACHE_COUNTED_S is the check's to judge; a pool that was not
# quiet by then, or a kstat with no group, is the rig's error.
cache_counted() {
    local t0=$SECONDS k=$CACHE_KSTAT/$POOL/txgs state st cut
    while :; do
        state=$(txg_state "$k") || rig_error "reading $k failed"
        CACHE_LAST=$(groups_written "$k" | tail -n 1)
        if [ "${state##* }" = quiet ] && [ -n "$CACHE_LAST" ]; then
            st=$(timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
            cut=$(sed -n 's/^cut_group //p' <<< "$st")
            [[ $cut =~ ^[0-9]+$ ]] && [ "$cut" -ge "$CACHE_LAST" ] && return 0
        fi
        [ $((SECONDS - t0)) -lt "$CACHE_COUNTED_S" ] || break
        sleep 0.2
    done
    [ -n "$CACHE_LAST" ] || rig_error "no group that wrote in $k"
    [ "${state##* }" = quiet ] || rig_error "$POOL was not quiet $CACHE_COUNTED_S s after its sync: $state"
    log "$NAME: the status's cut_group was ${cut:-nothing}, not the pool's last group $CACHE_LAST, $CACHE_COUNTED_S s on"
}
# FILE: the daemon at rest with the pool imported and nothing writing:
# cache_counted, then the drain's status in DIR/FILE, with a last line
# `pool_group N`, the group the status must count.
cache_rest() {
    cache_counted
    drain "$1" idle 1
    echo "pool_group $CACHE_LAST" >> "$RDIR/$1"
}
# FILE K SECONDS: the status (DIR/FILE) until it says at least K
# uploaded, for up to SECONDS; 1 if not.
cache_uploaded() { status_until "$1" uploaded "$2" "$3"; }
# Step 3: serve 2 with POINT, and its end.
cache_kill() {
    local point=$1 _i how=none
    cache_writer
    cache_uploaded up-1.txt 1 300 \
        || cache_verdict uploads "serve 1 of the cache volume uploaded no cut in 300 s with a writer on the pool"
    # Serve 1 is stopped at rest, every cut uploaded and let go, so that
    # serve 2 has nothing to upload until the writer starts again: its
    # hook cannot fire before its base is read (in run 47160429413 put:1
    # fired 62 ms after serve 2 took the device over, with the writer
    # going and serve 1's last cuts still to upload).
    cache_writer_end
    cache_rest kill-pre-drain.txt
    cp "$RDIR/kill-pre-drain.txt" "$CDIR/kill-pre-drain.txt"
    cache_stop 1
    if [ "$point" = kill ]; then SERVE_ARGS=(); else SERVE_ARGS=(--kill-at-upload "$point"); fi
    serve_start 2
    cache_volume 2 soft
    cache_writer
    if [ "$point" = kill ]; then
        if cache_uploaded up-2.txt 1 "$CACHE_KILL_WAIT_S"; then
            kill -9 "$SERVE_PID" 2>/dev/null && how=rig
        else
            cache_verdict uploads "serve 2 of the cache volume uploaded no cut in $CACHE_KILL_WAIT_S s with a writer on the pool"
        fi
    else
        how=hook
    fi
    for _i in $(seq 1 $((CACHE_KILL_WAIT_S * 4))); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
    if kill -0 "$SERVE_PID" 2>/dev/null; then
        # The hook did not fire: a verdict (no cut reached the point),
        # and the rig ends serve 2 itself so that the course goes on.
        how=none
        cache_verdict killed_at_point "serve 2 had not ended at $point $CACHE_KILL_WAIT_S s on: $(tail -n 2 "$SERVE_LOG")"
        kill -9 "$SERVE_PID" 2>/dev/null || true
    fi
    serve_end 10 || rig_error "serve 2's pid went away and serve_end did not see it end"
    printf '%s\t%s\t%s\n' "$point" "$SERVE_RC" "$how" > "$CDIR/kill.tsv"
    nbrow kill-row.txt; mv "$RDIR/kill-row.txt" "$CDIR/kill-row.txt"; mv "$RDIR/kill-row.txt.err" "$CDIR/" 2>/dev/null || true
    cache_log kill-log.txt
    cp "$SERVE_LOG" "$CDIR/serve-2.log"
    SERVE_ARGS=()
    serve_start 3
    sleep 3
    cache_writer_end
}
# Steps 4 and 5.
cache_end() {
    load 1
    z 60 zfs snapshot "$POOL@cend"
    (cd "$MNT/.zfs/snapshot/cend" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/cend.sha256" || rig_error "reading cend's files failed"
    export_pool
    end_row
    cp "$RDIR/end-row.txt" "$CDIR/end-row.txt"
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
    cache_log end-log.txt
    cache_stop 3
    serve_start 4
    cache_volume 4
}
cache_course() {
    CDIR=$RDIR/c
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    cache_seed
    cache_begin
    cache_kill "$(cache_point "$NAME")"
    cache_end
}
rec_cput() { cache_course; }
rec_cpend() { cache_course; }
rec_cswap() { cache_course; }
rec_cadv() { cache_course; }
rec_ckill() { cache_course; }
rec_cnodesc() {
    local st n g _i t0
    CDIR=$RDIR/c
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    cache_seed
    cache_begin
    cache_writer
    cache_uploaded up-1.txt 1 300 \
        || cache_verdict uploads "the cache volume uploaded no cut in 300 s with a writer on the pool"
    cache_writer_end
    z 60 zpool sync "$POOL"
    cache_rest nodesc-before.txt
    mv "$RDIR/nodesc-before.txt" "$CDIR/"
    # Node B's commit onto head, guarded by the row it read: a cut of
    # C's committed between the read and the act moves the row, and the
    # act is taken again, up to five times.
    for _i in 1 2 3 4 5; do
        nbrow nodesc-row.txt
        read -r st n g <<< "$(rowcut nodesc-row.txt)"
        if [ -z "$st" ]; then
            # A row that names no cut (row none, or one node B cannot
            # read) at rest after C's upload is the daemon's to answer
            # for: kept beside the check's files and recorded as the
            # course's verdict, so that the recording ends 1 and not 2
            # (the review of #220, D2). Node B's commit cannot be guarded
            # by it, so the course ends here.
            mv "$RDIR/nodesc-row.txt" "$CDIR/"
            cache_verdict nodesc_row "C's row before node B's commit names no cut: $(tr '\t\n' '  ' < "$CDIR/nodesc-row.txt")"
            rig_error "no cut in the row before node B's commit: $(tr '\t\n' '  ' < "$CDIR/nodesc-row.txt")"
        fi
        guarded moved.txt "$st:$n:$g" move-head --at 0 --group $((g + 1000)) && break
        [ "$_i" -lt 5 ] || rig_error "node B's commit found the row moved five times in a row"
    done
    # The row then names node B's commit (set-row's STATE:NUMBER:GROUP
    # names the commit head holds), with a cut that is not C's: head is
    # the row's commit and its parents reach C's base, so the withdrawn
    # walk would descend and exact descent must not (S3 of #211's
    # review). C's writer is stopped and its uploads at rest: a row that
    # moved since node B's commit is the rig's error.
    guarded rowset.txt "$st:$n:$g" set-row --row "$CACHE_FOREIGN_STATE:1:$((g + 1000))" \
        || rig_error "the row moved between node B's commit and its row: $(tail -n 2 "$RDIR/rowset.txt")"
    mv "$RDIR/moved.txt" "$RDIR/nodesc-row.txt" "$RDIR/rowset.txt" "$CDIR/"
    cache_writer
    t0=$SECONDS
    until [ $((SECONDS - t0)) -ge 60 ]; do
        ustatus nodesc-status.txt
        [ "$(skey nodesc-status.txt upload_state)" = no_descent ] && break
        sleep 1
    done
    sleep 20
    cache_writer_end
    ustatus nodesc-status.txt
    mv "$RDIR/nodesc-status.txt" "$CDIR/"
    nbrow row-after.txt; mv "$RDIR/row-after.txt" "$CDIR/"
    cache_log log-after.txt
    export_pool
}
