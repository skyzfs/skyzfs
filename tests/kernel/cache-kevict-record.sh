# shellcheck shell=bash
# The cache rig's course ckevict (M3.8; docs/skyzfs-m3-notes.md, "M3.8:
# design note", item 6, steps 4b and 4c as built in #251 and #254, and
# the rig plan, item 7, "Kill points"): a restart in the middle of an
# eviction. A bounded `cache` volume is killed by its own hook
# (`serve --kill-at-evict POINT:1`, a test-hooks build) at each of the
# four points of an eviction (mark, page, sync, punch), each time served
# again on the same volume, and every block of the device read back
# against a record taken before the first kill. Then the control: the
# same round with `serve --plant punch-first`, which punches a chunk
# before the map's pages are written: the restart must read zeros where
# the record has data, and the course must say so.
# cache_kevict_check.py (handed the course by cache_check.py, the rig's
# CUT_CHECK) judges what it leaves. Sourced by cut-record.sh after
# cache-full-record.sh, whose helpers and cache-record.sh's,
# cache-under-record.sh's and bound-record.sh's it uses; called by name
# (rec_ckevict).
#
# The course:
# 1. The seed (cache_seed, with zpool initialize after the create): a
#    pool on the complete volume cut-NAME whose every free block holds
#    initialize's pattern, two rounds of files, exported and uploaded.
#    The cache volume's base is then not zeros: a chunk that reads as
#    zeros where the record has data is a punch the map does not know.
# 2. zfs_dirty_data_max lowered to KEV_D_LOW (as cunder and cevict), a
#    probe for the least bound M, and the cache volume made at
#    M + KEV_EXTRA, served (serve 1), the pool imported, KEV_FILES files
#    of 1 MiB written (files.tsv, their digests), the pool exported and
#    the uploader drained.
# 3. The record: every block of the device read by O_DIRECT
#    (`cache_kevict_check.py --read`: per 1 MiB chunk its SHA-256 and
#    which of its blocks are zeros) into record.tsv. Serve 1 stops with
#    SIGTERM.
# 4. A round for each point P of KEV_POINTS: serve K with
#    `--kill-at-evict P:1` (the armed serve), a reader of the device's
#    first KEV_TRIGGER_MB MiB by O_DIRECT (the trigger: its fills take
#    the image past 95 % of its share and a pass begins; the record's
#    read left the device's last chunks present, not its first), the
#    armed serve's end waited for
#    up to KEV_KILL_S (where the hook was never reached, the rig kills
#    it: P-kill.tsv says how). Serve K+1 with no hook takes the device
#    over (the restart), and at once the chunks the hook's line names
#    (mark's batch, punch's chunk) are read (P-named.tsv), then the
#    whole device (P-read.tsv), then the status until cache_evicted is
#    above 0 (P-after.txt). The restart stops with SIGTERM before the
#    next round.
# 5. The pool imported read-only (nothing written: the record still
#    holds), every file the writer wrote and the seed's last snapshot's
#    files read back, `zpool status -p`, the export.
# 6. The control's round (ctl): as a round, with `--plant punch-first
#    --kill-at-evict punch:1`, and its restart under `--plant no-evict`
#    (its own first pass would otherwise evict the punched chunk again
#    before the named read). The restart is left serving for end().
#
# Where the daemon's help offers no `--kill-at-evict` or no
# `--plant punch-first` or `no-evict`, the course records it (hooks.txt) and runs
# nothing: its lines wait.
#
# Its files are in DIR/k:
# - hooks.txt (ok, or `missing WHAT`); help.txt; size.txt;
# - dirty-0.txt, dirty.txt; probe.{out,err,rc}; least.txt; bound.txt;
#   create.{out,err,rc}; status-s0.txt;
# - files.tsv (NAME SHA-256), drain-record.txt, record.tsv, record.rc,
#   status-record.txt;
# - rounds.tsv: LABEL POINT PLANT (- for none), one a round begun;
# - for each round L: L-kill.tsv (the armed serve's exit status, how it
#   ended: hook, early (before it was ready, by the hook) or rig, and
#   the second it ended after the trigger began), L-armed.log (the armed
#   serve's standard error), L-trigger.rc, L-start.txt (the restart's
#   status once ready), L-prenamed.txt (its status just before the
#   named read), L-named.tsv and L-named.rc, L-read.tsv and
#   L-read.rc, L-after.txt, L-restart.log;
# - pool: ro-import.rc, digests.tsv (NAME WANT GOT), seed-snap.txt,
#   seed-want.sha256, seed-read.sha256, pool-status.txt;
# - verdicts.tsv; the seed's files (cache_seed's).
#
# The names this file uses that cut-record.sh, cache-record.sh,
# bound-record.sh and cache-under-record.sh set are not visible to the
# linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The daemon's names (#251, #254). Fix them here and in
# cache_kevict_check.py together. ---
KEV_KILL_OPT=--kill-at-evict
KEV_PLANT_OPT=--plant
KEV_PLANT=punch-first
# The control's restart serves with this plant: no pass of its own may
# evict the punched chunk again before the rig reads it.
KEV_RESTART_PLANT=no-evict
# The hook's line on standard error, up to the point: then `P:N: what`.
KEV_HOOK_LINE='skyzfsd: test hook --kill-at-evict: killed '
# The points, in N1's order; the control's round is ctl, at punch.
KEV_POINTS=${CUT_KEV_POINTS:-mark page sync punch}

# --- The course's own figures. ---
KEV_D_LOW=${CUT_KEV_D_LOW:-$((16 << 20))}
# The bound over the least: four 4 MiB regions.
KEV_EXTRA=${CUT_KEV_EXTRA:-$((16 << 20))}
KEV_FILES=${CUT_KEV_FILES:-24}
# How long the armed serve has to reach its point once the trigger reads.
KEV_KILL_S=${CUT_KEV_KILL_S:-180}
# A whole read of the device, at most.
KEV_READ_S=${CUT_KEV_READ_S:-900}
# How long the restart has, after its read, to evict.
KEV_EVICT_S=${CUT_KEV_EVICT_S:-120}
# The trigger's read, and how long it has to end once the restart serves.
KEV_TRIGGER_MB=${CUT_KEV_TRIGGER_MB:-160}
KEV_TRIGGER_S=${CUT_KEV_TRIGGER_S:-300}
KEV_TRIGGER=""; KEV_READY=""; KEV_ROUND=""; KEV_K=0
for r in $RECS; do
    [[ " $KEVICT_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
done

# The time in ms since the epoch, from bash's clock and not date(1)
# (#253: uutils' date misprints `%3N`).
kev_now() { local t=${EPOCHREALTIME/[^0-9]/}; echo $((10#$t / 1000)); }
# PIN TEXT: what the daemon did wrong in a step the courses share
# (ON_DAEMON_WRONG), as a verdict of the round under way.
kev_wrong() { cache_verdict "${KEV_ROUND:-course}_$1" "$2"; }
# LABEL: a status into status-LABEL.txt.
kev_status() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-$1.txt" 2>&1 || true
}
# The course's own cleanup (cut-record.sh's AT_CLEANUP).
kev_cleanup() {
    [ -z "$KEV_TRIGGER" ] || kill -9 "$KEV_TRIGGER" 2>/dev/null || true
}
# Whether this skyzfsd's help offers both hooks; hooks.txt says which is
# missing. A help that ends nonzero is the rig's error.
kev_hooks_known() {
    local rc=0
    timeout 30 "$SKYZFSD" help > "$CDIR/help.txt" 2>&1 || rc=$?
    if [ "$rc" != 0 ] || ! grep -q 'skyzfsd' "$CDIR/help.txt"; then
        rig_error "skyzfsd help ended $rc, or with no usage: $(tail -n 2 "$CDIR/help.txt")"
    fi
    if ! grep -qE -- "${KEV_KILL_OPT} mark:N\|page:N\|sync:N\|punch:N" "$CDIR/help.txt"; then
        echo "missing $KEV_KILL_OPT" > "$CDIR/hooks.txt"; return 1
    fi
    local p
    for p in "$KEV_PLANT" "$KEV_RESTART_PLANT"; do
        if ! grep -qE -- "${KEV_PLANT_OPT}[^]]*(^|[^a-z-])${p}([^a-z-]|$)" "$CDIR/help.txt"; then
            echo "missing $KEV_PLANT_OPT $p" > "$CDIR/hooks.txt"; return 1
        fi
    done
    echo ok > "$CDIR/hooks.txt"
}
# Every free block of the seed's pool written with initialize's pattern.
kev_initialize() {
    z 900 zpool initialize -w "$POOL"
}
# The seed: cache_seed, with the pool's free blocks initialized after its
# create. The recording runs in a subshell of its own, so create_pool is
# changed for this recording only.
kev_seed() {
    eval "kev_create_pool() $(declare -f create_pool | sed 1d)"
    create_pool() { kev_create_pool "$@"; kev_initialize; }
    cache_seed
}
# The probe, then the volume at VOL with the bound the least plus
# KEV_EXTRA, served (serve 1), its pool imported.
kev_volume() {
    local rc=0 least bound
    rm -rf "${WORK:?}/ckevict-probe"
    timeout 180 "$SKYZFSD" create --dir "$WORK/ckevict-probe" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "$UNDER_OPT" 4096 \
        > "$CDIR/probe.out" 2> "$CDIR/probe.err" || rc=$?
    echo "$rc" > "$CDIR/probe.rc"
    rm -rf "${WORK:?}/ckevict-probe"
    least=$(cat "$CDIR/probe.out" "$CDIR/probe.err" | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1)
    [ -n "$least" ] || rig_error "the create's refusal of $UNDER_OPT 4096 named no least bound: $(tail -n 2 "$CDIR/probe.err")"
    echo "$least" > "$CDIR/least.txt"
    bound=$((least + KEV_EXTRA))
    echo "$bound" > "$CDIR/bound.txt"
    rc=0
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "$UNDER_OPT" "$bound" \
        > "$CDIR/create.out" 2> "$CDIR/create.err" || rc=$?
    echo "$rc" > "$CDIR/create.rc"
    [ "$rc" = 0 ] || rig_error "skyzfsd create $UNDER_OPT $bound ended $rc: $(tail -n 2 "$CDIR/create.err")"
    SERVE_ARGS=()
    serve_start 1
    import_pool
    kev_status s0
}
# KEV_FILES files of 1 MiB on the pool, their digests in files.tsv; the
# pool exported and the uploader drained, so that every cut is committed
# and let go before the record.
kev_write() {
    local k s tmp=$WORK/ckevict-w.tmp
    : > "$CDIR/files.tsv"
    for k in $(seq 1 "$KEV_FILES"); do
        head -c $((1 << 20)) /dev/urandom > "$tmp" || rig_error "reading /dev/urandom failed"
        s=$(sha256sum < "$tmp")
        cp "$tmp" "$MNT/k$k" || rig_error "writing k$k failed"
        printf 'k%s\t%s\n' "$k" "${s%% *}" >> "$CDIR/files.tsv"
    done
    rm -f "$tmp"
    z 120 zpool sync "$POOL"
    export_pool
    drain drain-record.txt idle 1
    mv "$RDIR/drain-record.txt" "$CDIR/"
}
# LABEL [CHUNK...]: the device read by O_DIRECT into LABEL.tsv (every
# chunk, or those named), its status in LABEL.rc (124: not done in
# KEV_READ_S).
kev_read() {
    local label=$1 rc=0
    shift
    lim "$KEV_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$DEV" "$CDIR/$label.tsv" "$@" \
        > /dev/null 2> "$CDIR/$label.err" || rc=$?
    echo "$rc" > "$CDIR/$label.rc"
}
# The chunks the hook's line names in FILE (mark's batch, punch's
# chunk), separated by spaces; nothing for page and sync.
kev_named() {
    local line
    line=$(grep -F -- "$KEV_HOOK_LINE" "$1" | head -n 1) || true
    [ -n "$line" ] || return 0
    if [[ $line =~ chunks\ \[([0-9,\ ]*)\] ]]; then
        tr -d ',' <<< "${BASH_REMATCH[1]}"
    elif [[ $line =~ punched\ chunk\ ([0-9]+) ]]; then
        echo "${BASH_REMATCH[1]}"
    fi
}
# K ARGS...: serve K with ARGS (the armed serve), as serve_start but an
# end before it is ready is not the rig's error where the hook's line
# says why: the eviction can begin before serve says ready. KEV_READY:
# `yes` (ready; DEV its device) or `early` (ended by the hook before it
# was ready).
kev_serve_armed() {
    local k=$1 slog _i d kind
    shift
    slog=$RDIR/serve-$k.log
    SERVE_LOG=$slog
    KEV_READY=""
    : > "$VOL.ready"
    : > "$slog"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" "$@" --request-log "$RDIR/requests.tsv" > "$VOL.ready" 2> "$slog" &
    SERVE_PID=$!
    for _i in $(seq 1 480); do
        d=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$VOL.ready" | head -n 1)
        kind=$(sed -n 's/.*serving device [0-9]* (\(taken over\|added\)).*/\1/p' "$slog" | head -n 1)
        if [ -n "$d" ] && [ -b "$d" ] && [ -n "$kind" ]; then
            DEV=$d
            KEV_READY=yes
            printf '%s\t%s\n' "$SERVE_PID" "${kind/ /-}" >> "$RDIR/instances.tsv"
            log "$NAME: skyzfsd serve $k on $DEV, the device $kind, armed: $*"
            return 0
        fi
        if ! kill -0 "$SERVE_PID" 2>/dev/null; then
            if grep -qF -- "$KEV_HOOK_LINE" "$slog"; then
                KEV_READY=early
                log "$NAME: skyzfsd serve $k ($*) was killed by its hook before it was ready"
                return 0
            fi
            local st=unknown m
            if serve_end 1; then st=$SERVE_RC; fi
            SERVE_PID=""
            m="skyzfsd serve $k ($*) ended (status $st) before it was ready, with no line of its hook: $(tail -n 3 "$slog")"
            kev_wrong daemon_ready "$m"
            rig_error "$m"
        fi
        sleep 0.25
    done
    rig_error "skyzfsd serve $k ($*) was not ready, or did not say how, in 120 s"
}
# The trigger: the first KEV_TRIGGER_MB MiB of the device read by
# O_DIRECT in the background. Their fills take the image past 95 % of
# its share, and a pass begins once eviction is allowed.
kev_trigger() {
    "$DD" if="$DEV" of=/dev/null iflag=direct bs=1M count="$KEV_TRIGGER_MB" status=none 2> "$CDIR/$1-trigger.err" &
    KEV_TRIGGER=$!
}
# LABEL: the trigger's end, after the restart, into LABEL-trigger.rc:
# its status, `limit` where it had not ended KEV_TRIGGER_S on (killed
# then), `none` where there was none.
kev_trigger_end() {
    local rc=0 _i
    if [ -z "$KEV_TRIGGER" ]; then
        echo none > "$CDIR/$1-trigger.rc"
        return 0
    fi
    for _i in $(seq 1 $((KEV_TRIGGER_S * 4))); do kill -0 "$KEV_TRIGGER" 2>/dev/null || break; sleep 0.25; done
    if kill -0 "$KEV_TRIGGER" 2>/dev/null; then
        rc=limit
        kill -9 "$KEV_TRIGGER" 2>/dev/null || true
    else
        wait "$KEV_TRIGGER" || rc=$?
    fi
    echo "$rc" > "$CDIR/$1-trigger.rc"
    KEV_TRIGGER=""
}
# LABEL POINT [PLANT]: a round (step 4): the armed serve, its kill, the
# restart, the reads. KEV_K is the last serve's number.
kev_round() {
    local label=$1 point=$2 plant=${3:-} args how=hook t0 _i named
    KEV_ROUND=$label
    printf '%s\t%s\t%s\n' "$label" "$point" "${plant:--}" >> "$CDIR/rounds.tsv"
    args=("$KEV_KILL_OPT" "$point:1")
    [ -z "$plant" ] || args=("$KEV_PLANT_OPT" "$plant" "${args[@]}")
    KEV_K=$((KEV_K + 1))
    kev_serve_armed "$KEV_K" "${args[@]}"
    t0=$(kev_now)
    if [ "$KEV_READY" = yes ]; then
        kev_trigger "$label"
        for _i in $(seq 1 $((KEV_KILL_S * 4))); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
        if kill -0 "$SERVE_PID" 2>/dev/null; then
            how=rig
            log "$NAME: serve $KEV_K had not reached $point:1 $KEV_KILL_S s into the trigger: the rig kills it"
            kill -9 "$SERVE_PID" 2>/dev/null || true
        fi
    else
        how=early
    fi
    serve_end 10 || rig_error "serve $KEV_K did not end 10 s after its kill"
    printf '%s\t%s\t%s\n' "$SERVE_RC" "$how" "$(($(kev_now) - t0))" > "$CDIR/$label-kill.tsv"
    cp "$SERVE_LOG" "$CDIR/$label-armed.log"
    # The restart takes the device over; the trigger's requests in flight
    # are the kernel's to hand it.
    KEV_K=$((KEV_K + 1))
    SERVE_ARGS=()
    # The control's restart under no-evict: its first pass (the bits
    # clear, the hand at slot 0, the image still past 95 % since the
    # batch's clear never reached the disk) would evict the punched chunk
    # again and fetch it whole before the named read (#255's review, B2).
    [ -z "$plant" ] || SERVE_ARGS=("$KEV_PLANT_OPT" "$KEV_RESTART_PLANT")
    serve_start "$KEV_K"
    cp "$RDIR/status-start-$KEV_K.txt" "$CDIR/$label-start.txt"
    # cache_evicted just before the named read: the control counts only
    # where it is 0.
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/$label-prenamed.txt" 2>&1 || true
    # The chunks the hook named first, before the restart's own passes
    # can come to them.
    read -r -a named <<< "$(kev_named "$CDIR/$label-armed.log")"
    if [ "${#named[@]}" -gt 0 ]; then
        kev_read "$label-named" "${named[@]}"
    else
        printf 'end\t0\tnone named\n' > "$CDIR/$label-named.tsv"
        echo 0 > "$CDIR/$label-named.rc"
    fi
    kev_trigger_end "$label"
    kev_read "$label-read"
    status_until "$label-after.txt" cache_evicted 1 "$KEV_EVICT_S" || true
    mv "$RDIR/$label-after.txt" "$CDIR/"
    cp "$SERVE_LOG" "$CDIR/$label-restart.log"
    KEV_ROUND=""
}
# Step 5: the pool imported read-only, its files read back.
kev_pool() {
    local rc=0 name want got snap
    KEV_ROUND=pool
    session_begin
    lim 120 zpool import -d "$DEV" -o cachefile=none -o readonly=on "$POOL" > "$CDIR/ro-import.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/ro-import.rc"
    # A refused import is the check's to judge (pool_import).
    if [ "$rc" != 0 ]; then
        KEV_ROUND=""
        return 0
    fi
    mark "session-$SESSION-ready"
    : > "$CDIR/digests.tsv"
    while IFS=$'\t' read -r name want; do
        got=$(lim 120 sha256sum < "$MNT/$name" 2>/dev/null) || got=unreadable
        printf '%s\t%s\t%s\n' "$name" "$want" "${got%% *}" >> "$CDIR/digests.tsv"
    done < "$CDIR/files.tsv"
    snap=$(tail -n 1 "$RDIR/snaps.tsv" | cut -f 1)
    [ -n "$snap" ] || rig_error "the seed took no snapshot"
    echo "$snap" > "$CDIR/seed-snap.txt"
    cp "$RDIR/snap-$snap.sha256" "$CDIR/seed-want.sha256"
    (cd "$MNT/.zfs/snapshot/$snap" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/seed-read.sha256" 2> "$CDIR/seed-read.err" || true
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status.txt" 2>&1 || true
    export_pool
    KEV_ROUND=""
}
kev_course() {
    local p
    CDIR=$RDIR/k
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    : > "$CDIR/rounds.tsv"
    ON_DAEMON_WRONG=kev_wrong
    ON_RIG_ERROR=cache_judged
    AT_CLEANUP=kev_cleanup
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    if ! kev_hooks_known; then
        # begin() left the seed's volume served: end() stops it, and the
        # check says the course waits.
        log "$NAME: this skyzfsd's help offers no $(cut -d' ' -f2- "$CDIR/hooks.txt"); the course waits for it"
        return 0
    fi
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-0.txt" || rig_error "reading $UNDER_PARAM failed"
    SERVE_ARGS=()
    kev_seed
    zfs_tune "$UNDER_PARAM" "$KEV_D_LOW"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $UNDER_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$KEV_D_LOW" ] \
        || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty.txt") after it was set to $KEV_D_LOW"
    kev_volume
    kev_write
    kev_read record
    kev_status record
    KEV_K=1
    for p in $KEV_POINTS; do
        cache_stop "$KEV_K"
        kev_round "$p" "$p"
    done
    kev_pool
    cache_stop "$KEV_K"
    kev_round ctl punch "$KEV_PLANT"
}
rec_ckevict() { kev_course; }
