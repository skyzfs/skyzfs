# shellcheck shell=bash
# M3.9's exit course "stall": tpcb on a cache volume of the source's
# head (`create --cache-of-head --bound`) with the store stopped.
# Sourced by m39-pilot.sh, which runs course_stall as the phase `stall`
# after the seed; judged by m39_course_stall.py (`m39_pilot.py judge OUT
# --course stall`).
#
# The runs, each on a cache volume made just before it:
# - info (M39_HOLD_INFO=1): the least bound, depth 256, no warm-up: the
#   first pilot's stall (reads of blocks evicted before the outage wait
#   for the store). Its verdict is INFO; its pins are shown.
# - warm: the bound M39_HOLD_BOUND_GB (at least the least), one volume
#   served at each depth of M39_HOLD_DEPTHS in turn (64 then 256), the
#   daemon stopped and the device deleted (`skyzfsd detach`) between,
#   each with a warm-up: tpcb with the store up in rounds of
#   M39_WARM_ROUND_S until a round evicts nothing and fetches at most
#   M39_WARM_FETCHES, up to M39_WARM_MAX_S (warm.tsv).
# Then each run: tpcb (progress every second, with its time stamp) for
# M39_HOLD_UP_S with the store up, M39_OUTAGE_S with it stopped, and
# M39_HOLD_BACK_S after it answers again (back_ms); the pool's health
# after. A serve whose status does not say the depth asked ends its run
# (depth_ok 0 in leg.tsv, ERROR). Its files are in OUT/stall-LABEL:
# leg.tsv, polls.jsonl (a status a second), hold.pgbench, warm.tsv,
# status-before.txt, status-after.txt, zpool-status.txt, drain.txt.
#
# The names m39-pilot.sh sets are not visible to the linter here.
# shellcheck disable=SC2034,SC2153

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

HOLD_DEPTHS=${M39_HOLD_DEPTHS:-64 256}
HOLD_DEPTHS=${HOLD_DEPTHS//,/ }
HOLD_UP_S=${M39_HOLD_UP_S:-120}
OUTAGE_S=${M39_OUTAGE_S:-600}
HOLD_BACK_S=${M39_HOLD_BACK_S:-120}
HOLD_BOUND_GB=${M39_HOLD_BOUND_GB:-8}
HOLD_INFO=${M39_HOLD_INFO:-1}
WARM_ROUND_S=${M39_WARM_ROUND_S:-60}
WARM_MAX_S=${M39_WARM_MAX_S:-1200}
WARM_FETCHES=${M39_WARM_FETCHES:-10}
whole HOLD_UP_S OUTAGE_S HOLD_BACK_S HOLD_BOUND_GB HOLD_INFO WARM_ROUND_S WARM_MAX_S WARM_FETCHES
for v in $HOLD_DEPTHS; do [[ $v =~ ^[1-9][0-9]*$ ]] || { echo "M39_HOLD_DEPTHS: '$v'" >&2; exit 64; }; done

course_stall() {
    local d=$OUT/stall least bound depth
    mkdir -p "$d"
    # Its legs write the source's head and its log device: the exported
    # source is no longer what stop_src left (m39-course-wonly.sh).
    SRC_DRAINED['m39']=0
    store_delay 0 > /dev/null 2>&1 || true
    least=$(least_bound "$d/probe.out") \
        || { phase_fail stall "the probe named no least bound: $(tail -n 2 "$d/probe.out")"; return 1; }
    bound=$((HOLD_BOUND_GB << 30))
    [ "$bound" -ge "$least" ] || bound=$least
    printf '%s\t%s\n' least "$least" warm_bound "$bound" dirty_data_max "$(cat /sys/module/zfs/parameters/zfs_dirty_data_max)" \
        > "$d/bound.tsv"
    if [ "$HOLD_INFO" = 1 ]; then
        stall_volume info "$least" && stall_leg info 256 "$WORK/m39-cv-info" "$least" "$least" 0 || true
    fi
    stall_volume warm "$bound" || return 1
    for depth in $HOLD_DEPTHS; do
        stall_leg "warm-$depth" "$depth" "$WORK/m39-cv-warm" "$least" "$bound" 1 || true
    done
}
# KIND BOUND: the cache volume WORK/m39-cv-KIND of the source's head now.
stall_volume() {
    rm -rf -- "${WORK:?}/m39-cv-$1"
    skz_plain_create "$SKYZFSD"
    lim 180 "$SKYZFSD" create --dir "$WORK/m39-cv-$1" --size $((SIZE_GB << 30)) --run-dir "$RUN" \
        --endpoint "$ENDPOINT" --bucket "$M39_BUCKET" --volume m39-src --cache-of-head --bound "$2" "${SKZ_PLAIN_CREATE[@]}" \
        > "$OUT/stall/create-$1.out" 2>&1 \
        || { phase_fail "stall-$1" "create --cache-of-head --bound $2: $(tail -n 2 "$OUT/stall/create-$1.out")"; return 1; }
}
# LABEL VOL DIR: tpcb with the store up in rounds until a round evicts
# nothing and fetches at most WARM_FETCHES (warm.tsv); `settled` or
# `not-settled` in DIR/leg.tsv.
stall_warm_up() {
    local vol=$2 d=$3 n=0 t0=$SECONDS e0 f0 e1 f1 res=not-settled
    printf 'round\tseconds\tevicted\tfetches\tpresent_blocks\tused_image\ttps\n' > "$d/warm.tsv"
    e0=$(skey "$vol" cache_evicted); f0=$(skey "$vol" cache_fetches)
    while [ $((SECONDS - t0)) -lt "$WARM_MAX_S" ]; do
        n=$((n + 1))
        pgb "$d/warm-$n" "$WARM_ROUND_S" 10 || log "$1: the warm-up's round $n ended $?"
        e1=$(skey "$vol" cache_evicted); f1=$(skey "$vol" cache_fetches)
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$n" $((SECONDS - t0)) "$e1" "$f1" "$(skey "$vol" cache_present_blocks)" \
            "$(skey "$vol" cache_used_image)" "$(sed -n 's/^tps = \([0-9.]*\) (without.*/\1/p' "$d/warm-$n.pgbench")" \
            >> "$d/warm.tsv"
        if [[ $e0$e1$f0$f1 =~ ^[0-9]+$ ]] && [ "$e1" = "$e0" ] && [ $((f1 - f0)) -le "$WARM_FETCHES" ]; then
            res=settled; break
        fi
        e0=$e1; f0=$f1
    done
    printf 'warm\t%s\nwarm_s\t%s\nwarm_rounds\t%s\n' "$res" $((SECONDS - t0)) "$n" >> "$d/leg.tsv"
}
# LABEL DEPTH CVOL LEAST BOUND WARM
stall_leg() {
    local label=$1 depth=$2 cvol=$3 d=$OUT/stall-$1 pgpid rc=0 _i t0 xrc
    local leg=$d/leg.tsv
    mkdir -p "$d"
    printf '%s\t%s\n' kind "${label%%-*}" depth "$depth" least "$4" bound "$5" clients "$CLIENTS" \
        outage_s "$OUTAGE_S" dirty_data_max "$(cat /sys/module/zfs/parameters/zfs_dirty_data_max)" > "$leg"
    if ! serve_depth "stall-$label" "$cvol" "$depth" "$leg"; then
        printf 'rig_error\tserve --depth %s: %s\n' "$depth" "$(tail -n 1 "$OUT/serve-stall-$label.err")" >> "$leg"
        phase_fail "stall-$label" "serve --depth $depth: status depth '$(sed -n 's/^depth_status\t//p' "$leg")'"
        return 1
    fi
    poll_start "$d/polls.jsonl" "$cvol" "$RUN" 1 "$cvol/home.img"
    devlinks m39
    if ! lim 600 zpool import -d "$WORK/m39-devs" -o cachefile=none m39 > "$d/import.txt" 2>&1; then
        printf 'rig_error\tthe import: %s\n' "$(tail -n 1 "$d/import.txt")" >> "$leg"
        poll_stop; serve_down
        phase_fail "stall-$label" "import: $(tail -n 2 "$d/import.txt")"; return 1
    fi
    t0=$(now_ms)
    lim 1800 zpool scrub -w m39 > "$d/scrub.txt" 2>&1 || log "stall $label: the scrub ended $? or passed 1800 s"
    printf 'scrub_ms\t%s\n' $(($(now_ms) - t0)) >> "$leg"
    PGDATA=$WORK/m39-pg/data
    if ! pg_start; then
        printf 'rig_error\tpostgres did not start\n' >> "$leg"
        poll_stop; phase_fail "stall-$label" "postgres did not start"; return 1
    fi
    if [ "$6" = 1 ]; then stall_warm_up "$label" "$cvol" "$d"; else printf 'warm\tnone\n' >> "$leg"; fi
    status "$cvol" "$RUN" > "$d/status-before.txt" 2>&1 || true
    printf 'pg_start_ms\t%s\n' "$(now_ms)" >> "$leg"
    pgb "$d/hold" $((HOLD_UP_S + OUTAGE_S + HOLD_BACK_S)) 1 --progress-timestamp &
    pgpid=$!
    sleep "$HOLD_UP_S"
    printf 'down_ms\t%s\n' "$(now_ms)" >> "$leg"
    store_down || log "docker stop minio failed"
    sleep "$OUTAGE_S"
    store_back "$leg" || printf 'rig_error\tthe store did not answer 60 s after its start\n' >> "$leg"
    for _i in $(seq 1 $(((HOLD_BACK_S + 600) * 4))); do kill -0 "$pgpid" 2> /dev/null || break; sleep 0.25; done
    if kill -0 "$pgpid" 2> /dev/null; then
        log "stall $label: pgbench had not ended ${HOLD_BACK_S} + 600 s after the store came back"
        printf 'pgbench_overran\t1\n' >> "$leg"
        pkill -9 -f "$PGBENCH" || true
    fi
    wait "$pgpid"; rc=$?
    printf 'pgbench_rc\t%s\n' "$rc" >> "$leg"
    pg_stop
    pool_facts m39 "$leg"
    status "$cvol" "$RUN" > "$d/status-after.txt" 2>&1 || true
    xrc=$(pool_export m39)
    printf 'export_rc\t%s\n' "$xrc" >> "$leg"
    leg_end "stall-$label" "$cvol" "$leg" || { phase_fail "stall-$label" "skyzfsd detach: $(tail -n 2 "$d/detach.txt")"; return 1; }
    [ "$xrc" = 0 ] || { phase_fail "stall-$label" "the export ended $xrc"; return 1; }
}
