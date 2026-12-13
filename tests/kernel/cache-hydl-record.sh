# shellcheck shell=bash
# The cache rig's course chydl (M3.7, the foreground during hydration;
# docs/skyzfs-m3-notes.md, "M3.7: as built (PR 1 ...)", its paragraph
# "Below the foreground", and the list "What testing's rigs must build for
# M3.7": "A foreground-latency course during hydration" and "The held-max
# figure"). cache_hydl_check.py (handed the course by cache_check.py)
# judges what it leaves. Sourced by cut-record.sh after
# cache-hydm-record.sh, whose course (hb_course) and helpers it uses, and
# cache-hyd-record.sh's (hy_*); called by name (rec_chydl).
#
# chydl, in phase ext4 alone (the base as chydm's, hb_head; head's block 0
# of each miss chunk in ext4-miss-base.tsv), three rounds, one serve each
# on a new cache volume of head, unbounded, in this order: R = ext4-l-none
# (no --hydrate), ext4-l-def (--hydrate, the default rate) and ext4-l-high
# (--hydrate=HL_RATE_HIGH). In each, the load (cache_hydl_check.py
# --load) runs on the device at once: a warm read of the hot chunks 1 to
# HL_HOT_MB, then HL_LOAD_S seconds of 4 KiB requests by O_DIRECT at
# random blocks of them, seven reads to three writes of random bytes, and
# from its start every HL_MISS_MS a read of block 0 of the next miss
# chunk (from the volume's last but one down: the walk goes from block 0,
# so it reaches them last). Its output is R-load.tsv (each kind's count and latencies,
# each miss's time, latency and digest), its status R-load.rc (124: not
# done in HL_LOAD_S + HL_LOAD_SLACK_S). Beside it the status every 0.5 s
# (hy_poll, R-polls.tsv) until promoted or, without --hydrate, for the
# load's time; then the status (R-end.txt: cache_writes_held_max,
# cache_hydrate_rate), the serve stopped and the volume dropped.
#
# The tails are measurements, never a verdict: the walk's rate here is
# whatever MinIO on the runner gives, and two runners differ by more than
# most effects (CLAUDE.md, "Runner noise").
#
# The names this file uses that cut-record.sh and the files it sources set
# are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The course's own figures. ---
HL_RATE_HIGH=${CUT_HL_RATE_HIGH:-512}
HL_HOT_MB=${CUT_HL_HOT_MB:-32}
HL_LOAD_S=${CUT_HL_LOAD_S:-12}
HL_LOAD_SLACK_S=${CUT_HL_LOAD_SLACK_S:-180}
# A miss every HL_MISS_MS from the load's start: at HL_RATE_HIGH the walk
# is done in about two seconds (183 MiB/s in run 49118419300), and a miss
# counts for the pin only where a poll after it finds the walk short of it.
HL_MISS_MS=${CUT_HL_MISS_MS:-100}
HL_MISSES=${CUT_HL_MISSES:-120}
HL_MODES=${CUT_HL_MODES:-none def high}

# The miss chunks, the volume's last but one down (HL_MISSES of them).
hl_misses() { seq $((VDEV_MB - 2)) -1 $((VDEV_MB - 1 - HL_MISSES)); }
# MODE: a round.
hl_round() {
    local mode=$1 l=ext4-l-$1 args=() rc=0 limit pid
    case $mode in
        none) args=() ;;
        def) args=(--hydrate) ;;
        high) args=(--hydrate="$HL_RATE_HIGH") ;;
        *) rig_error "no mode $mode" ;;
    esac
    hy_begun "$l"
    VOL=$(hy_fsdir ext4)/l-$mode
    hy_create "$l"
    hy_serve "$l-s" "${args[@]}"
    hy_volume "$l-volume"
    if [ "$mode" = none ]; then limit=$((HL_LOAD_S + 10)); else limit=$HY_PROMOTE_S; fi
    hy_poll "$l" "$limit" &
    pid=$!
    # shellcheck disable=SC2046 # the chunks, one word each
    lim $((HL_LOAD_S + HL_LOAD_SLACK_S)) python3 -I "$HERE/cache_hydl_check.py" --load "$DEV" "$CDIR/$l-load.tsv" \
        "$HL_LOAD_S" "$HL_HOT_MB" "$HL_MISS_MS" $(hl_misses) > /dev/null 2> "$CDIR/$l-load.err" || rc=$?
    echo "$rc" > "$CDIR/$l-load.rc"
    wait "$pid" || true
    hy_status "$l-end.txt"
    hy_stop "$l-s"
    hy_drop "$l"
}
hl_course() {
    local m rc=0
    hb_head ext4
    # shellcheck disable=SC2046 # the chunks, one word each
    python3 -I "$HERE/cache_hydl_check.py" --blocks "$HB_IMG" "$CDIR/ext4-miss-base.tsv" $(hl_misses) \
        2> "$CDIR/ext4-miss-base.err" || rc=$?
    [ "$rc" = 0 ] || rig_error "reading head's miss blocks ended $rc: $(tail -n 2 "$CDIR/ext4-miss-base.err")"
    hb_head_drop
    for m in $HL_MODES; do hl_round "$m"; done
}
rec_chydl() { hb_course chydl; }
