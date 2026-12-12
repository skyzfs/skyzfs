# shellcheck shell=bash
# The cache rig's course cstart and its control cstartc (M3.8;
# docs/skyzfs-m3-notes.md, "M3.8: design note", item 9 and its entry
# "5. The start check", as built in #267). cache_start_check.py (handed
# the courses by cache_check.py, the rig's CUT_CHECK) judges what they
# leave. Sourced by cut-record.sh after cache-kevict-record.sh, whose
# seed it uses (kev_seed, kev_read), and cache-tags-record.sh's create
# (ct_create), cache-record.sh's, cache-under-record.sh's and
# bound-record.sh's helpers; called by name (rec_cstart, rec_cstartc).
#
# The question: a `cache` volume restarted with a recorded base and no
# cut held (its pool exported, or read only) never allowed eviction
# before #267, since the driver's check came only with a cut, while its
# fills, which are not checked, grew its image. Now the driver's first
# step with no cut held judges head once against the base the present
# map records: head the base allows eviction; head not from the base
# stops uploads and eviction (no_descent, the reason "no cut held: ...");
# a check that cannot reach object storage fails as a step does and is
# made again at the next step. Each case is a restart of the real
# daemon, with no plant in cstart:
#   a. the store up: eviction is allowed after the start (a_allowed), and
#      a whole read of the device, which fetches every absent chunk and
#      so takes the image far past its share, is met by passes that
#      evict (a_evicts);
#   b. the store down from the start: eviction stays not allowed while it
#      is down (b_down), and is allowed once it is back (b_after);
#   c. head moved by another writer (node B's commit onto C's base,
#      guarded by the row it read): the restart stops uploads and
#      eviction, no_descent with the reason "no cut held" (c_no_descent).
# cstartc serves every restart with `--plant no-start-check` (a
# test-hooks build): the uploader makes no start check, and a_allowed,
# a_evicts, b_after and c_no_descent must each catch it. Where the
# daemon's help offers no such plant, cstartc records it (plant.txt) and
# runs nothing: its control line waits.
#
# Not pinned: writes at the bound after such a restart. With the pool
# imported its cuts are checked, and a cut's check allows eviction as
# before #267; writes past the bound with no lease (the store down from
# the start, no check to come) are #257's rule, not the start check's:
# case w records them as INFO.
#
# Each course:
# 1. The seed (kev_seed): a pool on the complete volume cut-NAME whose
#    free blocks hold zpool initialize's pattern and whose zero chunks
#    are filled, so that every chunk of the base holds data; uploaded.
# 2. zfs_dirty_data_max lowered to CS_D_LOW, read back; the probe and the
#    cache volume at VOL with the bound the least plus CS_EXTRA
#    (ct_create).
# 3. Serve 1 (no plant): the pool imported, a file of 1 MiB written and
#    synced, the export, the drain (drain-1.txt: every cut committed and
#    let go, the base advanced), serve 1 stopped with SIGTERM.
# 4. Case a. Serve 2 with the store up (cstartc: the plant); its status
#    once ready (status-start-2.txt). Up to CS_CHECK_S for a status with
#    upload_eviction allowed (a-wait.tsv, a-status.txt), then the whole
#    device read by O_DIRECT (a-read.tsv and .rc), CS_SETTLE_S, a status
#    (status-a-after.txt). Serve 2 stopped with SIGTERM.
# 5. Case b. The store down (CUT_S3_DOWN), serve 3 (cstartc: the plant)
#    starts with no lease to take; its status once ready; the status
#    every CS_POLL_S for CS_DOWN_S (b-polls.tsv); the store back; up to
#    CS_RETRY_S for upload_eviction allowed (b-wait.tsv, b-status.txt;
#    the uploader's tries wait up to 64 s while it is down). Serve 3
#    stopped with SIGTERM.
# 6. Case c. Node B's row (c-row.txt) and its commit onto head guarded by
#    it (c-moved.txt, c-moved.rc); serve 4 (cstartc: the plant); up to
#    CS_CHECK_S for upload_state no_descent (c-wait.tsv, c-status.txt).
#    Serve 4 stopped with SIGTERM.
# 7. Case w, recorded and not judged (INFO, the lead's ruling on #269):
#    the store down, serve 5 (cstartc: the plant) starts with no lease;
#    its status (status-w-start.txt), twice the image's share written to
#    the device whole blocks at a time (cs_writes, w.tsv, w.err), its
#    status (status-w-after.txt), the store back. Serve 5 is left serving
#    for end(). With no lease there is no driver and no check to come, so
#    #257's rule (NoCheck) sends writes over the bound into the fallback
#    and the reserve by design: the check says what the daemon did (past
#    the bound, the figures of the image and the reserve, writes held) and
#    promises nothing more than the design.
#
# Its files are in DIR/s:
# - kind.txt (plain or planted); plant.txt (none, no-start-check, or
#   `missing no-start-check`); start-plant.txt and start-help.txt
#   (cache_start_plant); size.txt; dirty-0.txt, dirty.txt; the seed's
#   (seed-fill.tsv and .rc); probe.{out,err,rc}, least.txt, bound.txt,
#   create.{out,err,rc};
# - drain-1.txt; status-start-K.txt and serve-K.log for K 2, 3 and 4;
# - a-wait.tsv, a-status.txt, a-read.tsv, a-read.rc, status-a-after.txt;
# - store.log, store.tsv; b-polls.tsv (ms, upload_eviction, lease,
#   upload_state, one a read), b-wait.tsv, b-status.txt;
# - c-row.txt, c-moved.txt, c-moved.rc, c-wait.tsv, c-status.txt;
# - status-start-5.txt, serve-5.log, status-w-start.txt, w.tsv, w.err,
#   status-w-after.txt;
# - verdicts.tsv. A wait's file: `seconds N` (or none) and `limit L`.
#
# The names this file uses that cut-record.sh, cache-record.sh,
# cache-under-record.sh, bound-record.sh, cache-tags-record.sh and
# cache-kevict-record.sh set are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The course's own figures. ---
CS_D_LOW=${CUT_CS_D_LOW:-$((16 << 20))}
# The bound over the least: four 4 MiB regions.
CS_EXTRA=${CUT_CS_EXTRA:-$((16 << 20))}
# How long a restart with the store up has for its start check.
CS_CHECK_S=${CUT_CS_CHECK_S:-60}
# How long the store is down in case b, and the status read meanwhile.
CS_DOWN_S=${CUT_CS_DOWN_S:-30}
CS_POLL_S=1
# How long the uploader has, once the store is back, to check again.
CS_RETRY_S=${CUT_CS_RETRY_S:-240}
# After the whole read of case a, before its status.
CS_SETTLE_S=${CUT_CS_SETTLE_S:-5}
# Case w's writes, at most.
CS_W_S=${CUT_CS_W_S:-300}
for r in $RECS; do
    [[ " $CSTART_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || { echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; }
done

# COURSE -> its kind: plain (no plant) or planted (the control's).
cs_kind() {
    case $1 in
        cstart) echo plain ;;
        cstartc) echo planted ;;
        *) return 1 ;;
    esac
}
# The time in ms since the epoch, from bash's clock (#253).
cs_now() { local t=${EPOCHREALTIME/[^0-9]/}; echo $((10#$t / 1000)); }
# The status into DIR/status-LABEL.txt.
cs_status() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-$1.txt" 2>&1 || true
}
# LABEL KEY VALUE SECONDS: the status until its KEY is VALUE, for up to
# SECONDS; the last status read in LABEL-status.txt, and LABEL-wait.tsv
# says how long it took (seconds none where it did not come). Each read
# is given at most 10 s; one that returns past the limit is not taken.
cs_wait() {
    local label=$1 key=$2 want=$3 limit=$4 t0=$SECONDS st="" got=none
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        [ $((SECONDS - t0)) -le "$limit" ] || break
        if [ "$(sed -n "s/^$key //p" <<< "$st" | head -n 1)" = "$want" ]; then got=$((SECONDS - t0)); break; fi
        sleep 0.5
    done
    printf '%s\n' "$st" > "$CDIR/$label-status.txt"
    printf 'seconds\t%s\nlimit\t%s\n' "$got" "$limit" > "$CDIR/$label-wait.tsv"
}
# Case b's reads with the store down: the status every CS_POLL_S for
# CS_DOWN_S into b-polls.tsv.
cs_down_polls() {
    local t0=$SECONDS st
    printf 'ms\tupload_eviction\tlease\tupload_state\n' > "$CDIR/b-polls.tsv"
    while [ $((SECONDS - t0)) -lt "$CS_DOWN_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        printf '%s\t%s\t%s\t%s\n' "$(cs_now)" "$(sed -n 's/^upload_eviction //p' <<< "$st" | head -n 1)" \
            "$(sed -n 's/^lease //p' <<< "$st" | head -n 1)" "$(sed -n 's/^upload_state //p' <<< "$st" | head -n 1)" \
            >> "$CDIR/b-polls.tsv"
        sleep "$CS_POLL_S"
    done
}
# K: serve K's status once ready and its log, beside the course's files.
cs_keep() {
    cp "$RDIR/status-start-$1.txt" "$CDIR/" 2>/dev/null || true
    cp "$RDIR/serve-$1.log" "$CDIR/" 2>/dev/null || true
}
# Case c's act: node B's commit onto head, guarded by the row it read
# (cnodesc's), up to three times. A row that names no cut after serve 1's
# uploads is the daemon's to answer for (a verdict) and the rig's error.
cs_move_head() {
    local st n g _i rc=6
    for _i in 1 2 3; do
        nbrow c-row.txt
        read -r st n g <<< "$(rowcut c-row.txt)"
        if [ -z "$st" ]; then
            mv "$RDIR/c-row.txt" "$CDIR/"
            cache_verdict c_row "C's row before node B's commit names no cut: $(tr '\t\n' '  ' < "$CDIR/c-row.txt")"
            rig_error "no cut in the row before node B's commit: $(tr '\t\n' '  ' < "$CDIR/c-row.txt")"
        fi
        rc=0
        guarded c-moved.txt "$st:$n:$g" move-head --at 0 --group $((g + 1000)) || rc=$?
        [ "$rc" != 0 ] || break
    done
    echo "$rc" > "$CDIR/c-moved.rc"
    mv "$RDIR/c-row.txt" "$RDIR/c-moved.txt" "$CDIR/"
    [ "$rc" = 0 ] || rig_error "node B's commit found the row moved three times in a row"
}
# Case w's writes: twice the image's share (from status-w-start.txt, the
# share as ct_share works it out), at most the device less 8 MiB, in
# whole 1 MiB blocks by O_DIRECT from 4 MiB on (past the front labels and
# the boot region), with one flush at the end; for up to CS_W_S. A whole
# block written where it is absent fetches nothing (cache.rs: a write
# marks its absent blocks present), so the store down holds no write for
# a fetch. The pool is not imported again after case c: what it holds is
# not read. w.tsv: want_mb, rc (124: not ended in CS_W_S), seconds.
cs_writes() {
    local share mb most rc=0 t0=$SECONDS
    share=$(ct_share < "$CDIR/status-w-start.txt")
    most=$((VDEV_MB - 8))
    mb=$(( ${share:-0} * 2 >> 20 ))
    [ "$mb" -gt 0 ] || mb=$most
    [ "$mb" -le "$most" ] || mb=$most
    lim "$CS_W_S" "$DD" if=/dev/urandom of="$DEV" bs=1M seek=4 count="$mb" oflag=direct conv=fsync,notrunc \
        status=none 2> "$CDIR/w.err" || rc=$?
    printf 'want_mb\t%s\nrc\t%s\nseconds\t%s\n' "$mb" "$rc" "$((SECONDS - t0))" > "$CDIR/w.tsv"
}
# COURSE: the course, with the plant its kind names on serves 2 to 5.
cs_course() {
    local kind plant=()
    CDIR=$RDIR/s
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    kind=$(cs_kind "$1") || rig_error "no course $1"
    echo "$kind" > "$CDIR/kind.txt"
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    cache_start_plant start-plant.txt
    if [ "$kind" = plain ]; then
        echo none > "$CDIR/plant.txt"
    elif [ "${#START_PLANT[@]}" -gt 0 ]; then
        echo "$CACHE_START_PLANT" > "$CDIR/plant.txt"
        plant=("${START_PLANT[@]}")
    else
        # begin() left the seed's volume served: end() stops it, and the
        # check says the control waits.
        echo "missing $CACHE_START_PLANT" > "$CDIR/plant.txt"
        log "$NAME: this skyzfsd's help offers no --plant $CACHE_START_PLANT; the control waits for it"
        return 0
    fi
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-0.txt" || rig_error "reading $UNDER_PARAM failed"
    SERVE_ARGS=()
    kev_seed
    zfs_tune "$UNDER_PARAM" "$CS_D_LOW"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $UNDER_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$CS_D_LOW" ] \
        || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty.txt") after it was set to $CS_D_LOW"
    ct_create "$CS_EXTRA"
    # Serve 1: a cut of C's own committed, then at rest with no cut held.
    SERVE_ARGS=()
    serve_start 1
    import_pool
    head -c $((1 << 20)) /dev/urandom > "$MNT/s1" || rig_error "writing s1 failed"
    z 60 zpool sync "$POOL"
    export_pool
    drain drain-1.txt idle 1
    mv "$RDIR/drain-1.txt" "$CDIR/"
    cache_stop 1
    # Case a: the store up.
    SERVE_ARGS=("${plant[@]}")
    serve_start 2
    cs_keep 2
    cs_wait a upload_eviction allowed "$CS_CHECK_S"
    kev_read a-read
    sleep "$CS_SETTLE_S"
    cs_status a-after
    cache_stop 2
    cp "$RDIR/serve-2.log" "$CDIR/"
    # Case b: the store down from the start.
    under_store down
    serve_start 3
    cs_keep 3
    cs_down_polls
    under_store up
    cs_wait b upload_eviction allowed "$CS_RETRY_S"
    cache_stop 3
    cp "$RDIR/serve-3.log" "$CDIR/"
    # Case c: head moved by another writer.
    cs_move_head
    serve_start 4
    cs_keep 4
    cs_wait c upload_state no_descent "$CS_CHECK_S"
    cp "$RDIR/serve-4.log" "$CDIR/"
    # Writes after a restart with no lease (INFO only, the lead's ruling
    # on #269): serve 4 stopped, the store down, serve 5 (cstartc: the
    # plant) starts with no lease, so no driver and no check to come.
    cache_stop 4
    under_store down
    serve_start 5
    cs_keep 5
    cs_status w-start
    cs_writes
    cs_status w-after
    under_store up
    cp "$RDIR/serve-5.log" "$CDIR/"
}
rec_cstart() { cs_course cstart; }
rec_cstartc() { cs_course cstartc; }
