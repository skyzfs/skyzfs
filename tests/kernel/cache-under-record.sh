# shellcheck shell=bash
# The cache rig's course cunder (M3.8; docs/skyzfs-m3-notes.md, "M3.8:
# design note", items 3 and 4, and its rig plan, item 7): a bound under
# the floor is refused at `create` and `clone`, with nothing made; a
# volume whose bound was valid at create starts all the same once
# zfs_dirty_data_max has been raised past it, says so in its status
# (cache_under_floor 1) and on standard error, and serves a workload of
# more than its bound. cache_under_check.py (handed the course by
# cache_check.py, the rig's CUT_CHECK) judges what it leaves, by its
# table CASES. Sourced by cut-record.sh after clone-record.sh, whose
# seed and helpers it uses; called by name (rec_cunder).
#
# 1. The seed (clone_seed): a pool on the complete volume cut-NAME, the
#    snapshot ct published, the pool exported, the seed's serve stopped
#    (exit 0, the lease let go) and its device detached.
# 2. zfs_dirty_data_max lowered to UNDER_D_LOW, so that the least bound
#    is small enough for the volume (the copies' bound alone is 256 MiB).
#    No pool is imported while it is low but the course's own, at serve
#    1, which imports nothing.
# 3. The runs of CASES (cache_under_check.py), in its order: create and
#    clone with a bound far under any floor (the probes: their words
#    name the least bound M of the node), with M - 1 (refused), and with
#    M (made; the create's volume at VOL is the one served). Each run
#    keeps its directory's listing before and after, the bucket's
#    listing (CUT_S3_LIST) and node B's pins of snap/ct around it.
# 4. Serve 1 of the volume at the low value: its status (cache_under_floor
#    0). Stopped with SIGTERM; the device stays.
# 5. zfs_dirty_data_max put back to the node's value (the raise: the
#    floor from it is far above M). Serve 2 takes the device over and
#    must come ready; its status (cache_under_floor 1). The pool is
#    imported and a writer writes UNDER_WRITE_FACTOR x M in 4 MiB files
#    rewritten in turn (UNDER_FILES of them, so the pool does not fill),
#    within UNDER_WORK_S; then the status, `zpool status -p`, the export
#    and the uploader's rest. end() stops serve 2.
#
# Its files are in DIR/u:
# - size.txt: the volume's size; dirty-0.txt, dirty-low.txt and
#   dirty-raised.txt: zfs_dirty_data_max as the module read it before,
#   once lowered and once put back;
# - run-LABEL.{args,out,err,rc}: each run (args: the command, the bound,
#   the directory); run-LABEL.before and run-LABEL.dir: the directory's
#   listing before and after (`absent` where there was none);
#   bucket-LABEL.{before,after} with .rc and .err: the bucket's listing;
#   pins-LABEL.{before,after}: node B's pins of snap/ct;
#   run-LABEL.skipped: why a run was not made;
# - start-K.txt (ready, `ended STATUS` or none), status-K.txt and
#   serve-K.log: serve K;
# - work.tsv (written, rc, ended yes|limit, seconds), work.log,
#   status-work.txt, pool-status.txt, end-status.txt (the drain);
# - the seed's files, as clone_seed leaves them; verdicts.tsv.
#
# The names this file uses that cut-record.sh, cache-record.sh,
# clone-record.sh and bound-record.sh set are not visible to the linter
# here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The daemon's names (M3.8 step 1, as the design note gives them;
# not in the tree when this was written). Fix them here, and the words
# in cache_under_check.py, when step 1 lands. ---
# The option of create and clone that gives the bound, in bytes.
UNDER_OPT=--bound
# The module parameter the floor is 3 times.
UNDER_PARAM=zfs_dirty_data_max
# The status's key, read until it is there (status-K.txt).
UNDER_KEY=cache_under_floor
# The refusal's last sentence but one, which names the least bound: sed
# on the words with their whitespace made single spaces.
UNDER_GIVE_SED='s/.*Give --bound \([0-9][0-9]*\) or more.*/\1/p'

# --- The course's own figures. ---
# zfs_dirty_data_max while the volume is made: a floor of 48 MiB.
UNDER_D_LOW=${CUT_UNDER_D_LOW:-$((16 << 20))}
# The probes' bound: under any floor.
UNDER_PROBE=4096
# The runs, in cache_under_check.py's CASES order: LABEL COMMAND RULE.
UNDER_CASES="crprobe:create:probe clprobe:clone:probe clunder:clone:least-1 clat:clone:least crunder:create:least-1 crat:create:least"
UNDER_WRITE_FACTOR=${CUT_UNDER_WRITE_FACTOR:-2}
UNDER_FILES=16
UNDER_WORK_S=${CUT_UNDER_WORK_S:-900}
UNDER_READY_S=120
# The command that lists the bucket, one entry a line (the workflow's:
# MinIO's data directory of the bucket, through docker cp).
S3_LIST=${CUT_S3_LIST:-}
for r in $RECS; do
    [ "$r" = cunder ] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
done

# FILE: the bucket's listing into DIR/u/FILE, sorted, with FILE.rc; with
# no CUT_S3_LIST, FILE.rc says 127 and the check reads it as the rig's
# error.
under_bucket() {
    local rc=0
    if [ -z "$S3_LIST" ]; then
        echo "no CUT_S3_LIST" > "$CDIR/$1.err"; : > "$CDIR/$1"; echo 127 > "$CDIR/$1.rc"; return 0
    fi
    lim 600 bash -c "$S3_LIST" 2> "$CDIR/$1.err" | LC_ALL=C sort > "$CDIR/$1" || rc=$?
    echo "$rc" > "$CDIR/$1.rc"
}
# DIR -> its listing, or `absent`.
under_ls() { if [ -e "$1" ]; then ls -A "$1"; else echo absent; fi; }
# FILE: node B's pins of snap/ct of cut-NAME into DIR/u/FILE.
under_pins() {
    nodeb pins --ref "snap/$CLONE_T" > "$CDIR/$1" 2>&1 || rig_error "node B's pins failed: $(tail -n 2 "$CDIR/$1")"
}
# LABEL COMMAND BOUND DIR: create (a cache volume of cut-NAME's head) or
# clone (of ct, as clu-LABEL-NAME) into DIR with the bound, and what was
# there around it.
under_run() {
    local label=$1 cmd=$2 bound=$3 dir=$4 rc=0
    printf '%s\n' "$cmd" "$bound" "$dir" > "$CDIR/run-$label.args"
    under_ls "$dir" > "$CDIR/run-$label.before"
    under_bucket "bucket-$label.before"
    under_pins "pins-$label.before"
    case $cmd in
    create)
        timeout 180 "$SKYZFSD" create --dir "$dir" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
            --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" \
            "$UNDER_OPT" "$bound" > "$CDIR/run-$label.out" 2> "$CDIR/run-$label.err" || rc=$? ;;
    clone)
        timeout 180 "$SKYZFSD" clone --dir "$dir" --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" \
            --volume "clu-$label-$NAME" --from "cut-$NAME" --snapshot "$CLONE_T" --run-dir "$RUN" \
            "$UNDER_OPT" "$bound" > "$CDIR/run-$label.out" 2> "$CDIR/run-$label.err" || rc=$? ;;
    *) rig_error "no command $cmd for $label" ;;
    esac
    echo "$rc" > "$CDIR/run-$label.rc"
    under_ls "$dir" > "$CDIR/run-$label.dir"
    under_bucket "bucket-$label.after"
    under_pins "pins-$label.after"
    log "$NAME: $cmd $UNDER_OPT $bound ($label) ended $rc: $(tail -n 1 "$CDIR/run-$label.err" "$CDIR/run-$label.out" | tr '\n' ' ')"
}
# LABEL -> the least bound its words name, or nothing.
under_give() {
    cat "$CDIR/run-$1.out" "$CDIR/run-$1.err" 2>/dev/null | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1
}
# LABEL WHY: a run not made.
under_skip() { echo "$2" > "$CDIR/run-$1.skipped"; log "$NAME: $1 not run: $2"; }
# LABEL -> COMMAND RULE of UNDER_CASES.
under_case() {
    local c
    for c in $UNDER_CASES; do
        [ "${c%%:*}" = "$1" ] || continue
        c=${c#*:}; echo "${c%%:*} ${c#*:}"; return 0
    done
    rig_error "no case $1 in UNDER_CASES"
}
# Each run of UNDER_CASES, its bound from its command's probe. The
# create at the least makes the volume at VOL; the other directories are
# WORK/u-LABEL, removed after.
under_runs() {
    local c label cmd rule least bound dir
    for c in $UNDER_CASES; do
        label=${c%%:*}
        read -r cmd rule <<< "$(under_case "$label")"
        dir=$WORK/u-$label
        [ "$label" != crat ] || dir=$VOL
        case $rule in
        probe) bound=$UNDER_PROBE ;;
        least|least-1)
            least=$(under_give "$([ "$cmd" = create ] && echo crprobe || echo clprobe)")
            if [ -z "$least" ]; then under_skip "$label" "the probe's words of $cmd named no least bound"; continue; fi
            bound=$least
            [ "$rule" = least ] || bound=$((least - 1)) ;;
        esac
        rm -rf "${dir:?}"
        under_run "$label" "$cmd" "$bound" "$dir"
        [ "$dir" = "$VOL" ] || rm -rf "${dir:?}"
    done
}
# K: serve K of VOL; start-K.txt says ready, `ended STATUS` (it ended
# before it was ready) or none (not ready in UNDER_READY_S); 1 unless
# ready. Its status once ready, read until it has UNDER_KEY (10 s at
# most), into status-K.txt.
under_serve() {
    local k=$1 _i _j kind="" st
    SERVE_LOG=$CDIR/serve-$k.log
    : > "$VOL.ready"; : > "$SERVE_LOG"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" --request-log "$RDIR/requests.tsv" > "$VOL.ready" 2> "$SERVE_LOG" &
    SERVE_PID=$!; DEV=""
    for _i in $(seq 1 $((UNDER_READY_S * 4))); do
        DEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$VOL.ready" | head -n 1)
        kind=$(sed -n 's/.*serving device [0-9]* (\(taken over\|added\)).*/\1/p' "$SERVE_LOG" | head -n 1)
        if [ -n "$DEV" ] && [ -b "$DEV" ] && [ -n "$kind" ]; then
            echo ready > "$CDIR/start-$k.txt"
            log "$NAME: serve $k on $DEV, the device $kind"
            for _j in $(seq 1 40); do
                timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-$k.txt" 2>&1 \
                    && grep -q "^$UNDER_KEY " "$CDIR/status-$k.txt" && break
                sleep 0.25
            done
            return 0
        fi
        if ! kill -0 "$SERVE_PID" 2>/dev/null; then
            st=unknown
            if serve_end 1; then st=$SERVE_RC; fi
            SERVE_PID=""
            echo "ended $st" > "$CDIR/start-$k.txt"
            log "$NAME: serve $k ended (status $st) before it was ready: $(tail -n 2 "$SERVE_LOG")"
            return 1
        fi
        sleep 0.25
    done
    echo none > "$CDIR/start-$k.txt"
    kill -TERM "$SERVE_PID" 2>/dev/null
    serve_end 30 || { kill -9 "$SERVE_PID" 2>/dev/null; serve_end 10 || true; }
    SERVE_PID=""
    return 1
}
# BYTES: a writer on the pool until it has written BYTES, in 4 MiB files
# rewritten in turn and a sync every eighth; work.tsv says how it ended.
# One that has not ended in UNDER_WORK_S is the course's verdict, and
# the course ends there (the pool cannot be exported under it).
under_work() {
    local want=$1 _i t0=$SECONDS how=yes rc=0
    rm -f "$CDIR/work-written.txt"
    ( w=0; k=0
      while [ "$w" -lt "$want" ]; do
          k=$((k + 1))
          dd if=/dev/urandom of="$MNT/u$((k % UNDER_FILES))" bs=64K count=64 status=none || exit 3
          w=$((w + (4 << 20)))
          echo "$w" > "$CDIR/work-written.txt"
          [ $((k % 8)) != 0 ] || zpool sync "$POOL" || exit 4
      done
      zpool sync "$POOL" || exit 4 ) > "$CDIR/work.log" 2>&1 &
    WRITER=$!
    for _i in $(seq 1 $((UNDER_WORK_S * 4))); do kill -0 "$WRITER" 2>/dev/null || break; sleep 0.25; done
    if kill -0 "$WRITER" 2>/dev/null; then how=limit; else wait "$WRITER" || rc=$?; fi
    printf 'written\t%s\nrc\t%s\nended\t%s\nseconds\t%s\n' "$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)" \
        "$rc" "$how" "$((SECONDS - t0))" > "$CDIR/work.tsv"
    if [ "$how" = limit ]; then
        kill -9 "$WRITER" 2>/dev/null
        cache_verdict workload "the writer had not ended $UNDER_WORK_S s on, $(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0) bytes written"
        rig_error "the writer did not end in $UNDER_WORK_S s: writes held"
    fi
    WRITER=""
}
# DIR/u/FILE: the value of the parameter now.
under_dirty() {
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/$1" 2>&1 || rig_error "reading $ZFS_PARAMS/$UNDER_PARAM failed: $(cat "$CDIR/$1")"
}
rec_cunder() {
    local least
    CDIR=$RDIR/u
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    under_dirty dirty-0.txt
    clone_seed
    rm -rf "${WORK:?}"/u-*
    zfs_tune "$UNDER_PARAM" "$UNDER_D_LOW"
    under_dirty dirty-low.txt
    [ "$(cat "$CDIR/dirty-low.txt")" = "$UNDER_D_LOW" ] \
        || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty-low.txt") after it was set to $UNDER_D_LOW"
    under_runs
    # The seed's serve was stopped: from here a serve of the course's
    # own, or none (end() then stops nothing).
    DAEMON_GONE=1
    if [ ! -s "$CDIR/run-crat.rc" ] || [ "$(cat "$CDIR/run-crat.rc")" != 0 ]; then
        zfs_untune
        return 0
    fi
    if ! under_serve 1; then zfs_untune; return 0; fi
    cache_stop 1
    # The raise: the node's own value, whose floor is far above the bound.
    zfs_untune
    under_dirty dirty-raised.txt
    under_serve 2 || return 0
    DAEMON_GONE=""
    import_pool
    least=$(sed -n 2p "$CDIR/run-crat.args")
    under_work $((least * UNDER_WRITE_FACTOR))
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-work.txt" 2>&1 || true
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status.txt" 2>&1 || true
    export_pool
    drain end-drain.txt idle 1
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
}
