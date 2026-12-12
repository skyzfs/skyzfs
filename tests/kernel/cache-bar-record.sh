# shellcheck shell=bash
# The cache rig's course cbar (M3.8; docs/skyzfs-m3-notes.md, N3's
# "Scrub", "M3.8: design note", item 6, step 6 as built (the bar) and
# step 6b as built in #264 (the scrub's pass-through, status v26), and
# the rig plan, item 7, "Barred commands"): a person's `zpool scrub`
# through the agent (`skyzfs-agent zpool ... -- scrub POOL`) refused
# while the volume's daemon holds a write at its bound, and nothing run;
# the same command once the hold has ended, which tells the daemon
# `scrub running=yes` and runs the scrub: its misses are passed through
# (fetched, returned, not stored: cache_scrub 1, cache_passed rising,
# cache_filled still); no `yes` comes again (a person's scrub is told
# once), so the pass-through ends 90 s after it (cache_scrub_expired 1,
# serve's line); then, as the course's own control, a scrub issued
# directly (not told) whose misses are stored. cache_bar_check.py
# (handed the course by cache_check.py, the rig's CUT_CHECK) judges
# what it leaves. Sourced by cut-record.sh after cache-kevict-record.sh;
# it uses cache-evict-record.sh's helpers (the volume, the poller, the
# first commit, the plant asked of the help) and cache-record.sh's and
# cut-record.sh's; called by name (rec_cbar).
#
# The hold is made as cevictne makes it: serve 1 with `--plant
# no-evict` (a test-hooks build; no pass evicts), so the bound holds the
# writer for as long as serve 1 serves. Where the daemon's help offers
# no such plant, or the agent no `zpool`, hooks.txt says which and the
# course runs nothing (the check says WAITING).
#
# Not in this course (the rig plan's): the agent's own scrub (`run
# --scrub-every-s`), which waits during a hold; a `zpool scrub` issued
# directly during a hold (INFO only in the plan: M3.8a's read stall).
#
# The course:
# 1. The seed (cache_seed), zfs_dirty_data_max lowered to BAR_D_LOW (as
#    cevict), the volume at the least bound plus BAR_EXTRA (evict_volume)
#    served with the plant (serve 1) and the pool imported.
# 2. The poller (cevict's, with BAR_KEYS) into poll.tsv, and the first
#    commit awaited (evict_first_commit; a verdict where none comes).
# 3. The hold: a writer of 4 MiB files b0..b15 rewritten in turn, a
#    `zpool sync` after each, until the status says cache_writes_held
#    above 0 (hold.tsv; status-hold.txt), for up to BAR_HOLD_S.
# 4. The bar (only where the hold came): `zpool status -p` before
#    (pool-before.txt), the person's scrub through the agent
#    (refused.{out,err,rc,tsv}), a status (status-refused.txt), `zpool
#    status -p` after (pool-after.txt): the scan line says whether a
#    scrub began.
# 5. The writer told to stop; serve 1 killed with -9 and serve 2 (no
#    plant) takes the device over, the held writes reissued to it
#    (work.tsv: rescue_ms, serve2_pid); the writer awaited (BAR_WORK_S:
#    a verdict where it does not end, and the course ends there with the
#    pool left); `zpool sync`; the hold's end awaited (lifted.tsv).
# 6. The told scrub: a status (status-pre-told.txt), the agent's
#    `zpool ... -- scrub POOL` (scrub-told.{out,err}), `zpool wait -t
#    scrub` (scrub-told.tsv: rc, start_ms, end_ms, wait_rc, scrubbed_ms),
#    `zpool status -p` (scrub-told-status.txt).
# 7. The expiry: until BAR_EXPIRE_MS after the tell's end, then until a
#    status reads cache_scrub 0 for up to BAR_MORE_S more
#    (status-expired.txt; expire.tsv).
# 8. The seed's last snapshot's files read back (seed-read.sha256 against
#    seed-want.sha256), a status (status-read.txt).
# 9. The control: `zpool scrub` issued directly (not told), `zpool wait`
#    (scrub-untold.*), BAR_LAG_S for the status to catch up, a status
#    (status-untold-after.txt).
# 10. The export, the drain (end-status.txt), a status BAR_REST_S later
#    (status-rest.txt); the poller stopped.
#
# Its files are in DIR/s (also hooks.txt, help.txt, agent-help.txt,
# size.txt, pool.txt, dirty-0.txt, dirty.txt, cevict's probe and create
# files, least.txt, bound.txt, fs.txt, status-s0.txt, first.txt,
# files.tsv, writer.{log,err}, lost.txt, verdicts.tsv).
#
# The names this file uses that cut-record.sh, cache-record.sh,
# cache-under-record.sh and cache-evict-record.sh set are not visible to
# the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The daemon's and the agent's names. Fix them here and in
# cache_bar_check.py together. ---
BAR_PLANT=no-evict
BAR_AGENT_USAGE='skyzfs-agent zpool '

# --- The course's own figures. ---
BAR_D_LOW=${CUT_BAR_D_LOW:-$((16 << 20))}
BAR_EXTRA=${CUT_BAR_EXTRA:-$((16 << 20))}
BAR_FILES=16
BAR_FILE_MB=4
# The writer's most files: far past any bound the course makes, so that
# a writer that is never held still ends (hold.tsv then says none).
BAR_FILES_MAX=${CUT_BAR_FILES_MAX:-400}
BAR_PACE_S=${CUT_BAR_PACE_S:-0.25}
BAR_HOLD_S=${CUT_BAR_HOLD_S:-900}
BAR_WORK_S=${CUT_BAR_WORK_S:-600}
BAR_LIFT_S=${CUT_BAR_LIFT_S:-300}
BAR_AGENT_S=120
BAR_SCRUB_S=${CUT_BAR_SCRUB_S:-900}
# The pass-through ends 90 s after the last `yes` (the daemon's
# SCRUB_EXPIRES); the status may say so up to BAR_LAG_S late on an idle
# device; the course waits that, and BAR_SLACK_MS for the poller, after
# the tell's end before it looks for the end.
BAR_EXPIRES_MS=90000
BAR_LAG_S=${CUT_BAR_LAG_S:-20}
BAR_SLACK_MS=5000
BAR_MORE_S=${CUT_BAR_MORE_S:-60}
BAR_REST_S=2
# The status's keys the poller keeps, in its columns' order after ms.
BAR_KEYS="state pid status_version cache_bound cache_used_image cache_hold cache_writes_held cache_held_oldest_ms cache_past_bound cache_present_blocks cache_slots_used cache_fetches cache_filled cache_reads_waiting cache_evicted cache_passes cache_scrub cache_passed cache_scrub_expired upload_eviction upload_state"
for r in $RECS; do
    [[ " $BAR_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -x "$AGENT" ] || { echo "$r needs CUT_AGENT, the agent's binary (bins/skyzfs-agent)" >&2; exit 64; }
done

# KEY: the value of KEY in the status on stdin (its first), or nothing.
bar_key() { sed -n "s/^$1 //p" | head -n 1; }
# Whether the agent offers `zpool`: its help (agent-help.txt) names it.
# A help that names no skyzfs-agent at all is the rig's error.
bar_agent_known() {
    timeout 30 "$AGENT" help > "$CDIR/agent-help.txt" 2>&1 || true
    grep -q 'skyzfs-agent' "$CDIR/agent-help.txt" \
        || rig_error "skyzfs-agent help gave no usage: $(tail -n 2 "$CDIR/agent-help.txt")"
    grep -qF -- "$BAR_AGENT_USAGE" "$CDIR/agent-help.txt"
}
# LABEL: the person's `zpool scrub POOL` through the agent, into
# LABEL.{out,err,rc,tsv}; the times around it on the poller's clock.
bar_agent_scrub() {
    local rc=0 a b
    a=$(evict_now)
    timeout "$BAR_AGENT_S" "$AGENT" zpool --volume "$VOL" --run "$RUN" --pool "$POOL" -- scrub "$POOL" \
        > "$CDIR/$1.out" 2> "$CDIR/$1.err" || rc=$?
    b=$(evict_now)
    echo "$rc" > "$CDIR/$1.rc"
    printf 'rc\t%s\nstart_ms\t%s\nend_ms\t%s\n' "$rc" "$a" "$b" > "$CDIR/$1.tsv"
}
# LABEL: `zpool status -p` under a limit into LABEL.txt, its status into
# LABEL.rc.
bar_pool_status() {
    local rc=0
    lim 60 zpool status -p "$POOL" > "$CDIR/$1.txt" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/$1.rc"
}
# The writer, until the status says a write is held (hold.tsv: when, and
# how many) or BAR_HOLD_S passed or the writer ended (hold.tsv: none).
bar_hold() {
    local t0=$SECONDS st held
    rm -f "$WORK/writer.stop"
    : > "$CDIR/files.tsv"
    ( k=0; tmp=$WORK/cbar-w.tmp
      while [ ! -e "$WORK/writer.stop" ] && [ "$k" -lt "$BAR_FILES_MAX" ]; do
          k=$((k + 1)); n=b$((k % BAR_FILES))
          head -c $((BAR_FILE_MB << 20)) /dev/urandom > "$tmp" || exit 5
          s=$(sha256sum < "$tmp")
          cp "$tmp" "$MNT/$n" || { echo "writing $n failed" >&2; exit 3; }
          printf '%s\t%s\t%s\n' "$n" "${s%% *}" "$k" >> "$CDIR/files.tsv"
          zpool sync "$POOL" || { echo "zpool sync failed" >&2; exit 4; }
          sleep "$BAR_PACE_S"
      done
      rm -f "$tmp"
      echo "$k files" ) > "$CDIR/writer.log" 2> "$CDIR/writer.err" &
    WRITER=$!
    while [ $((SECONDS - t0)) -lt "$BAR_HOLD_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        held=$(bar_key cache_writes_held <<< "$st")
        if [[ $held =~ ^[0-9]+$ ]] && [ "$held" -gt 0 ]; then
            printf '%s\n' "$st" > "$CDIR/status-hold.txt"
            printf 'ms\t%s\nheld\t%s\nseconds\t%s\n' "$(evict_now)" "$held" "$((SECONDS - t0))" > "$CDIR/hold.tsv"
            return 0
        fi
        kill -0 "$WRITER" 2>/dev/null || break
        sleep 1
    done
    printf 'ms\tnone\nheld\t0\nseconds\t%s\n' "$((SECONDS - t0))" > "$CDIR/hold.tsv"
    return 1
}
# The bar: the person's scrub through the agent while the write is held,
# with the pool's scan line before and after.
bar_refuse() {
    bar_pool_status pool-before
    bar_agent_scrub refused
    evict_status refused
    bar_pool_status pool-after
}
# The writer told to stop, serve 1 killed with -9 and serve 2, with no
# plant, takes the device over; work.tsv says when serve 2 came ready and
# its pid.
bar_rescue() {
    touch "$WORK/writer.stop"
    log "$NAME: serve 1 killed, serve 2 (no plant) takes the device over"
    kill -9 "$SERVE_PID" 2>/dev/null || true
    serve_end 10 || rig_error "serve 1 did not end 10 s after SIGKILL"
    SERVE_ARGS=()
    serve_start 2
    printf 'rescue_ms\t%s\nserve2_pid\t%s\n' "$(evict_now)" "$SERVE_PID" > "$CDIR/work.tsv"
}
# The writer awaited for BAR_WORK_S; 1 where it had not ended (a
# verdict, lost.txt). Its status in work.tsv.
bar_writer_end() {
    local t0=$SECONDS rc=0
    while [ $((SECONDS - t0)) -lt "$BAR_WORK_S" ]; do
        kill -0 "$WRITER" 2>/dev/null || break
        sleep 0.5
    done
    if kill -0 "$WRITER" 2>/dev/null; then
        printf 'writer_rc\tnone\nwriter_s\t%s\n' "$((SECONDS - t0))" >> "$CDIR/work.tsv"
        echo "the writer had not ended $BAR_WORK_S s after serve 2 took the device over" > "$CDIR/lost.txt"
        cache_verdict workload "$(cat "$CDIR/lost.txt")"
        return 1
    fi
    wait "$WRITER" || rc=$?
    WRITER=""
    printf 'writer_rc\t%s\nwriter_s\t%s\n' "$rc" "$((SECONDS - t0))" >> "$CDIR/work.tsv"
    [ "$rc" = 0 ] || cache_verdict writer "the writer ended $rc: $(tail -n 2 "$CDIR/writer.err")"
    return 0
}
# The course ends where the writer did not: the pool may be held for
# good (cevict's evict_lost).
bar_lost() { evict_lost; }
# Up to BAR_LIFT_S for the status to say no write is held (lifted.tsv:
# when, or none). With none, lifted.tsv keeps how many reads answered
# and the last answer's pid and cache_writes_held, so that the check
# tells serve 2 answering and still holding (a verdict) from serve 2 not
# answering (the rig's).
bar_lifted() {
    local t0=$SECONDS st held pid="" last="" answered=0
    while [ $((SECONDS - t0)) -lt "$BAR_LIFT_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        held=$(bar_key cache_writes_held <<< "$st")
        if [ -n "$held" ]; then
            answered=$((answered + 1)); last=$held; pid=$(bar_key pid <<< "$st")
        fi
        # The end only in an answer of serve 2's own (its pid), not in a
        # status serve 1 left (#265's review).
        if [ "$held" = 0 ] && [ "$pid" = "$SERVE_PID" ]; then
            printf 'ms\t%s\nseconds\t%s\nanswered\t%s\npid\t%s\nheld\t0\n' "$(evict_now)" "$((SECONDS - t0))" \
                "$answered" "$pid" > "$CDIR/lifted.tsv"
            return 0
        fi
        sleep 1
    done
    printf 'ms\tnone\nseconds\t%s\nanswered\t%s\npid\t%s\nheld\t%s\n' "$((SECONDS - t0))" "$answered" "$pid" "$last" \
        > "$CDIR/lifted.tsv"
}
# KIND (told or untold): a scrub, through the agent (told) or issued
# directly (untold), and its end awaited; scrub-KIND.tsv says when.
bar_scrub() {
    local kind=$1 rc=0 a b w=0
    evict_status "pre-$kind"
    if [ "$kind" = told ]; then
        bar_agent_scrub "scrub-$kind"
        a=$(sed -n 's/^start_ms\t//p' "$CDIR/scrub-$kind.tsv"); b=$(sed -n 's/^end_ms\t//p' "$CDIR/scrub-$kind.tsv")
        rc=$(cat "$CDIR/scrub-$kind.rc")
    else
        a=$(evict_now)
        lim "$BAR_AGENT_S" zpool scrub "$POOL" > "$CDIR/scrub-$kind.out" 2> "$CDIR/scrub-$kind.err" || rc=$?
        b=$(evict_now)
        echo "$rc" > "$CDIR/scrub-$kind.rc"
    fi
    lim "$BAR_SCRUB_S" zpool wait -t scrub "$POOL" > "$CDIR/scrub-$kind-wait.out" 2>&1 || w=$?
    printf 'rc\t%s\nstart_ms\t%s\nend_ms\t%s\nwait_rc\t%s\nscrubbed_ms\t%s\n' "$rc" "$a" "$b" "$w" "$(evict_now)" \
        > "$CDIR/scrub-$kind.tsv"
    bar_pool_status "scrub-$kind-status"
}
# The pass-through's end: until BAR_EXPIRES_MS + BAR_LAG_S +
# BAR_SLACK_MS after the tell's end, then until a status reads
# cache_scrub 0 (or has no such key) for up to BAR_MORE_S more.
bar_expire() {
    local end want t0 st v=""
    end=$(sed -n 's/^end_ms\t//p' "$CDIR/scrub-told.tsv")
    [[ $end =~ ^[0-9]+$ ]] || rig_error "scrub-told.tsv has no end_ms"
    want=$((end + BAR_EXPIRES_MS + BAR_LAG_S * 1000 + BAR_SLACK_MS))
    while [ "$(evict_now)" -lt "$want" ]; do sleep 1; done
    t0=$SECONDS
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        v=$(bar_key cache_scrub <<< "$st")
        { [ -n "$st" ] && [ "$v" != 1 ]; } && break
        [ $((SECONDS - t0)) -lt "$BAR_MORE_S" ] || break
        sleep 1
    done
    printf 'ms\t%s\ncache_scrub\t%s\nmore_s\t%s\n' "$(evict_now)" "${v:-none}" "$((SECONDS - t0))" > "$CDIR/expire.tsv"
    evict_status expired
}
# The seed's last snapshot's files read through the volume.
bar_read_back() {
    local snap
    snap=$(tail -n 1 "$RDIR/snaps.tsv" | cut -f 1)
    [ -n "$snap" ] || rig_error "the seed took no snapshot"
    echo "$snap" > "$CDIR/seed-snap.txt"
    cp "$RDIR/snap-$snap.sha256" "$CDIR/seed-want.sha256"
    (cd "$MNT/.zfs/snapshot/$snap" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/seed-read.sha256" 2> "$CDIR/seed-read.err" || true
    evict_status read
}
bar_course() {
    CDIR=$RDIR/s
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    AT_CLEANUP=evict_cleanup
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    echo "$POOL" > "$CDIR/pool.txt"
    SERVE_ARGS=()
    if ! evict_plant_known "$BAR_PLANT"; then
        # begin() left the seed's volume served: end() stops it.
        echo "missing $EVICT_PLANT_OPT $BAR_PLANT" > "$CDIR/hooks.txt"
        log "$NAME: this skyzfsd's help offers no $EVICT_PLANT_OPT $BAR_PLANT; the course waits for it"
        return 0
    fi
    if ! bar_agent_known; then
        echo "missing ${BAR_AGENT_USAGE% }" > "$CDIR/hooks.txt"
        log "$NAME: this skyzfs-agent offers no zpool; the course waits for it"
        return 0
    fi
    echo ok > "$CDIR/hooks.txt"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-0.txt" || rig_error "reading $UNDER_PARAM failed"
    cache_seed
    zfs_tune "$UNDER_PARAM" "$BAR_D_LOW"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $UNDER_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$BAR_D_LOW" ] \
        || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty.txt") after it was set to $BAR_D_LOW"
    EVICT_EXTRA=$BAR_EXTRA
    SERVE_ARGS=("$EVICT_PLANT_OPT" "$BAR_PLANT")
    evict_volume
    EVICT_KEYS=$BAR_KEYS
    evict_poll_start
    evict_first_commit > "$CDIR/first.txt"
    [ "$(cat "$CDIR/first.txt")" != none ] \
        || cache_verdict first_commit "cache_since_cut was not within the share $EVICT_FIRST_S s after serve 1 came ready, MinIO up: no first commit"
    if bar_hold; then bar_refuse; fi
    bar_rescue
    if ! bar_writer_end; then bar_lost; return 0; fi
    lim 600 zpool sync "$POOL" > /dev/null 2>&1 || true
    bar_lifted
    bar_scrub told
    bar_expire
    bar_read_back
    bar_scrub untold
    sleep "$BAR_LAG_S"
    evict_status untold-after
    export_pool
    drain end-drain.txt idle 1
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
    sleep "$BAR_REST_S"
    evict_status rest
    evict_poll_stop
}
rec_cbar() { bar_course; }
