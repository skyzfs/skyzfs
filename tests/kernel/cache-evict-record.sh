# shellcheck shell=bash
# The cache rig's course cevict and its control cevictne
# (M3.8; docs/skyzfs-m3-notes.md, "M3.8: design note", item 1, points 2
# to 4, item 6, step 4 as built in #248, and the rig plan, item 7): a
# bounded `cache` volume whose bound is a little above the least the node
# allows, served with object storage up, a writer of about three times
# the bound, then every block read back. Eviction must keep the volume
# within its bound with the uploads committing: the passes run, the image
# comes down to 90 % of its share, nothing goes past the bound, and every
# file reads back as written. A write held by the bound, and the plant
# no-wake, are the later course chold's (the uplink gone): with the
# uploads committing the copies stay drained, and used cannot reach the
# bound (the lead's ruling on #250).
# cache_evict_check.py (handed the course by cache_check.py, the rig's
# CUT_CHECK) judges what it leaves. Sourced by cut-record.sh after
# cache-full-record.sh, whose helpers and cache-record.sh's,
# cache-under-record.sh's and bound-record.sh's it uses; called by name
# (rec_cevict, rec_cevictne).
#
# The control serves the volume with a fault the daemon plants with
# `serve --plant PLANT` (a test-hooks build): cevictne with no-evict (a
# pass evicts nothing). Where the daemon's help names no such plant, the
# course records that (plant.txt) and runs nothing: its control line
# waits.
#
# The course:
# 1. The seed (cache_seed): a pool on the complete volume cut-NAME, two
#    rounds of files, exported, uploaded, its serve stopped and its device
#    detached.
# 2. zfs_dirty_data_max lowered to EVICT_D_LOW (as cunder: the least bound
#    is then small enough for the volume, and the floor is the course's,
#    not the node's gigabytes), read back. It stays low to the end, so
#    that the bound stays above the floor (cache_under_floor 0).
# 3. A create with a bound far under any floor (the probe), whose words
#    name the least bound M; then the cache volume at VOL (`create ...
#    CACHE_CREATE --bound M + EVICT_EXTRA`), served (serve 1, with the
#    plant for a control) and the pool imported; a status (s0).
# 4. A poller reads the status every EVICT_POLL_S into poll.tsv (a header
#    naming the columns, then one row a read).
# 5. The work: a writer of EVICT_WRITE_FACTOR x the bound, in 4 MiB files
#    e0..e15 rewritten in turn, each one's SHA-256 kept, a `zpool sync`
#    after each (EVICT_SYNC_EVERY) and EVICT_PACE_S between files, once
#    the first commit has cleared the since-cut regions that a new state
#    names (up to EVICT_FIRST_S; a verdict where it does not). Where the bytes written do not move for EVICT_STALL_S,
#    the writer is held: serve is killed with -9 and serve 2 (no plant
#    of the store's; in cevictne the start check's, where offered, #267)
#    takes the device over, the held writes reissued to it (work.tsv
#    says when); a writer not ended EVICT_WORK_S on is a verdict, and the
#    course ends there with the pool left (POOL_LOST). In cevictne the
#    take-over comes at the bound, and serve 2 must lift the hold (M3.8
#    step 5, #257): the check's takeover_lifts reads serve 2's polls from
#    rescue_ms on (work.tsv).
# 6. The read-back: a status, `zpool sync`, `zpool status -p`, the export
#    and an import (nothing of the pool cached), every file the writer
#    wrote read back against its last digest and the seed's last
#    snapshot's files against the seed's, `zpool scrub -w` (every block of
#    the pool read and checked) and `zpool status -p` again.
# 7. The export, the drain (end-status.txt, at rest), and a status
#    EVICT_REST_S later (status-rest.txt); the poller stopped.
#
# Its files are in DIR/e:
# - kind.txt (plain or no-evict); plant.txt (none, the plant
#   given, or `missing PLANT`: the daemon's help names no such plant);
#   help.txt; start-plant.txt (no-start-check, or `not offered`) and
#   start-help.txt; rescue-args.txt (serve 2's args, where it ran);
# - size.txt; dirty-0.txt and dirty.txt: zfs_dirty_data_max before and
#   once lowered; probe.{out,err,rc}; least.txt; bound.txt;
#   create.{out,err,rc}; fs.txt: the volume's file system's free bytes at
#   the start;
# - status-s0.txt, status-work.txt, status-rest.txt, end-status.txt;
# - poll.tsv; files.tsv (NAME SHA-256 K, one a write, the last of a name
#   its content); writer.err; work.tsv (want, written, rc, ended yes or
#   limit, seconds, stall: none or the second the writer was found held,
#   rescued: no or yes, first: the seconds the first commit took or none,
#   start_ms: the writer's start, rescue_ms: when serve 2 came ready or
#   none);
# - pool-status.txt (after the work's sync), digests.tsv (NAME WANT GOT),
#   seed-read.sha256 and seed-snap.txt, scrub.rc, scrub-status.txt (after
#   the scrub);
# - lost.txt: why the course ended early; verdicts.tsv; the seed's files.
#
# The names this file uses that cut-record.sh, cache-record.sh,
# bound-record.sh and cache-under-record.sh set are not visible to the
# linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

# --- The daemon's names: the plant's option (test-hooks build; #254
# built it), and each control's plant. Fix them here and in
# cache_evict_check.py together. ---
EVICT_PLANT_OPT=--plant
# COURSE -> its kind; the kind of a control is its plant's word.
evict_kind() {
    case $1 in
        cevict) echo plain ;;
        cevictne) echo no-evict ;;
        *) return 1 ;;
    esac
}

# --- The course's own figures. ---
EVICT_D_LOW=${CUT_EVICT_D_LOW:-$((16 << 20))}
# The bound over the least: four 4 MiB regions.
EVICT_EXTRA=${CUT_EVICT_EXTRA:-$((16 << 20))}
EVICT_WRITE_FACTOR=${CUT_EVICT_WRITE_FACTOR:-3}
EVICT_FILES=16
EVICT_FILE_MB=4
EVICT_POLL_S=1
EVICT_STALL_S=${CUT_EVICT_STALL_S:-60}
EVICT_WORK_S=${CUT_EVICT_WORK_S:-1200}
EVICT_REST_S=2
# The writer's pace: a `zpool sync` after every EVICT_SYNC_EVERY files and
# EVICT_PACE_S between files. Unpaced (run 48889709417, 26.04-arm: about
# 60 MB/s) the writer outran the uploads, the since-cut regions passed
# the share and the writes went past the bound by the fallback, as the
# design note's item 1, point 4.2 says they must: that is not this
# course's premise, which is eviction while the uploads commit.
EVICT_PACE_S=${CUT_EVICT_PACE_S:-0.25}
EVICT_SYNC_EVERY=${CUT_EVICT_SYNC_EVERY:-1}
# How long the course waits, before the writer, for the volume's first
# commit to clear the since-cut regions a new state names (all of them).
EVICT_FIRST_S=${CUT_EVICT_FIRST_S:-300}
# The status's keys the poller keeps, in its columns' order after ms.
EVICT_KEYS="state cache_bound cache_used_image cache_used_copies cache_used_state cache_overshoot cache_overshoot_max cache_past_bound cache_hold cache_writes_held cache_writes_held_max cache_held_oldest_ms cache_since_cut cache_evictable cache_evicted cache_passes cache_fs_free cache_reserve upload_eviction upload_state"
EVICT_POLL=""
for r in $RECS; do
    [[ " $EVICT_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
done

# The time in ms since the epoch, from bash's clock and not date(1), as
# cache-full-record.sh's full_now (#253): Ubuntu 26.04's uutils date
# prints `%3N` with the nanoseconds' leading zeros dropped (0.0691 s as
# 691 ms), so a poll before the writer could sort after start_ms.
evict_now() { local t=${EPOCHREALTIME/[^0-9]/}; echo $((10#$t / 1000)); }
# The free bytes of the file system that holds the volume's directory.
evict_fs_free() { stat -f -c '%a %S' "$(dirname "$VOL")" | awk '{ print $1 * $2 }'; }
# LABEL: a status into status-LABEL.txt.
evict_status() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-$1.txt" 2>&1 || true
}
# The status on stdin -> one row of poll.tsv's columns (EVICT_KEYS), each
# empty where the status has no such key.
evict_row() {
    awk -v keys="$EVICT_KEYS" 'BEGIN { n = split(keys, k, " ") }
        { if (!($1 in v)) { v[$1] = $0; sub(/^[^ ]* /, "", v[$1]) } }
        END { for (i = 1; i <= n; i++) printf "%s%s", (k[i] in v ? v[k[i]] : ""), (i < n ? "\t" : "\n") }'
}
evict_poll_start() {
    rm -f "$WORK/cevict.poll.stop"
    printf 'ms\t%s\n' "$(tr ' ' '\t' <<< "$EVICT_KEYS")" > "$CDIR/poll.tsv"
    (
        local st t
        while [ ! -e "$WORK/cevict.poll.stop" ]; do
            t=$(evict_now)
            st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || true
            printf '%s\t%s\n' "$t" "$(evict_row <<< "$st")"
            sleep "$EVICT_POLL_S"
        done
    ) >> "$CDIR/poll.tsv" 2>/dev/null &
    EVICT_POLL=$!
}
evict_poll_stop() {
    [ -n "$EVICT_POLL" ] || return 0
    touch "$WORK/cevict.poll.stop"
    wait "$EVICT_POLL" 2>/dev/null || true
    EVICT_POLL=""
}
# The course's own cleanup (cut-record.sh's AT_CLEANUP).
evict_cleanup() {
    [ -z "$EVICT_POLL" ] || { touch "$WORK/cevict.poll.stop"; kill "$EVICT_POLL" 2>/dev/null; }
}
# PLANT: whether this skyzfsd's help offers `--plant PLANT`; help.txt
# keeps the help. A help that ends nonzero is the rig's error.
evict_plant_known() {
    local rc=0
    timeout 30 "$SKYZFSD" help > "$CDIR/help.txt" 2>&1 || rc=$?
    if [ "$rc" != 0 ] || ! grep -q 'skyzfsd' "$CDIR/help.txt"; then
        rig_error "skyzfsd help ended $rc, or with no usage: $(tail -n 2 "$CDIR/help.txt")"
    fi
    grep -qE -- "${EVICT_PLANT_OPT}[^]]*(^|[^a-z-])${1}([^a-z-]|$)" "$CDIR/help.txt"
}
# The probe, then the volume at VOL with the bound the least plus
# EVICT_EXTRA, served with SERVE_ARGS, its pool imported.
evict_volume() {
    local rc=0 least bound
    rm -rf "${WORK:?}/cevict-probe"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$WORK/cevict-probe" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$UNDER_OPT" 4096 \
        > "$CDIR/probe.out" 2> "$CDIR/probe.err" || rc=$?
    echo "$rc" > "$CDIR/probe.rc"
    rm -rf "${WORK:?}/cevict-probe"
    least=$(cat "$CDIR/probe.out" "$CDIR/probe.err" | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1)
    [ -n "$least" ] || rig_error "the create's refusal of $UNDER_OPT 4096 named no least bound: $(tail -n 2 "$CDIR/probe.err")"
    echo "$least" > "$CDIR/least.txt"
    bound=$((least + EVICT_EXTRA))
    echo "$bound" > "$CDIR/bound.txt"
    rc=0
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$UNDER_OPT" "$bound" \
        > "$CDIR/create.out" 2> "$CDIR/create.err" || rc=$?
    echo "$rc" > "$CDIR/create.rc"
    [ "$rc" = 0 ] || rig_error "skyzfsd create $UNDER_OPT $bound ended $rc: $(tail -n 2 "$CDIR/create.err")"
    evict_fs_free > "$CDIR/fs.txt"
    serve_start 1
    import_pool
    evict_status s0
}
# The writer held: serve killed with -9 and serve 2, with no plant of the
# store's, takes the device over; the kernel reissues the held writes to
# it. In cevictne serve 2 restarts at the bound with no cut and must lift
# the hold with eviction not allowed (takeover_lifts): it serves with the
# start check's plant where the daemon offers it (START_PLANT, #267),
# since the start check would allow eviction at once with the store up.
evict_rescue() {
    log "$NAME: the writer has written nothing for $EVICT_STALL_S s: serve killed, serve 2 takes the device over"
    kill -9 "$SERVE_PID" 2>/dev/null || true
    serve_end 10 || rig_error "serve 1 did not end 10 s after SIGKILL"
    SERVE_ARGS=()
    [ "$(cat "$CDIR/kind.txt")" = plain ] || SERVE_ARGS=("${START_PLANT[@]}")
    echo "${SERVE_ARGS[*]}" > "$CDIR/rescue-args.txt"
    serve_start 2
}
# The image's share of the bound, from a status on stdin: the bound less
# the copies' bound (state::default_bound: the size / 256, 256 MiB at
# least) and cache_used_state; nothing where a field is missing.
evict_share() {
    awk -v size="$(cat "$CDIR/size.txt")" '$1 == "cache_bound" { b = $2 } $1 == "cache_used_state" { s = $2 }
        END { if (b == "" || s == "") exit; c = int(size / 256); if (c < 268435456) c = 268435456
              v = b - c - s; print (v > 0 ? v : 0) }'
}
# Up to EVICT_FIRST_S for cache_since_cut to be within the share: a new
# state names every region until its first cut is committed. The second
# it took, or none, goes to work.tsv (first). The limit is of the time
# gone, not of the reads: each status is given at most the time left
# (10 s at most), and a read that returns past the limit is not taken.
evict_first_commit() {
    local st share since t0=$SECONDS left
    while :; do
        left=$((EVICT_FIRST_S - (SECONDS - t0)))
        [ "$left" -gt 0 ] || break
        st=$(timeout "$((left < 10 ? left : 10))" "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        [ $((SECONDS - t0)) -lt "$EVICT_FIRST_S" ] || break
        share=$(evict_share <<< "$st")
        since=$(sed -n 's/^cache_since_cut //p' <<< "$st" | head -n 1)
        if [ -n "$share" ] && [ -n "$since" ] && [ "$since" -le "$share" ]; then
            echo $((SECONDS - t0)); return 0
        fi
        sleep 0.5
    done
    echo none
}
# BYTES: the writer, until it has written BYTES, once the first commit
# has cleared the since-cut regions; work.tsv says how it ended. 1 where
# it had not ended EVICT_WORK_S on (a verdict, lost.txt).
evict_work() {
    local want=$1 t0 deadline last=-1 last_t how=yes rc=0 stall=none rescued=no cur first start_ms rescue_ms=none
    rm -f "$CDIR/work-written.txt"
    : > "$CDIR/files.tsv"
    first=$(evict_first_commit)
    [ "$first" != none ] || cache_verdict first_commit "cache_since_cut was not within the share $EVICT_FIRST_S s after serve 1 came ready, MinIO up: no first commit"
    start_ms=$(evict_now)
    t0=$SECONDS; last_t=$t0; deadline=$((t0 + EVICT_WORK_S))
    ( w=0; k=0; tmp=$WORK/cevict-w.tmp
      while [ "$w" -lt "$want" ]; do
          k=$((k + 1)); n=e$((k % EVICT_FILES))
          head -c $((EVICT_FILE_MB << 20)) /dev/urandom > "$tmp" || exit 5
          s=$(sha256sum < "$tmp")
          cp "$tmp" "$MNT/$n" || { echo "writing $n failed" >&2; exit 3; }
          printf '%s\t%s\t%s\n' "$n" "${s%% *}" "$k" >> "$CDIR/files.tsv"
          w=$((w + (EVICT_FILE_MB << 20)))
          echo "$w" > "$CDIR/work-written.txt"
          [ $((k % EVICT_SYNC_EVERY)) != 0 ] || zpool sync "$POOL" || { echo "zpool sync failed" >&2; exit 4; }
          sleep "$EVICT_PACE_S"
      done
      zpool sync "$POOL" || { echo "zpool sync failed" >&2; exit 4; }
      rm -f "$tmp" ) > "$CDIR/work.log" 2> "$CDIR/writer.err" &
    WRITER=$!
    while [ "$SECONDS" -lt "$deadline" ]; do
        kill -0 "$WRITER" 2>/dev/null || break
        cur=$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)
        if [ "$cur" != "$last" ]; then
            last=$cur; last_t=$SECONDS
        elif [ "$stall" = none ] && [ $((SECONDS - last_t)) -ge "$EVICT_STALL_S" ]; then
            stall=$((SECONDS - t0))
            evict_rescue; rescue_ms=$(evict_now)
            rescued=yes; last_t=$SECONDS
        fi
        sleep 0.25
    done
    if kill -0 "$WRITER" 2>/dev/null; then how=limit; rc=none; else wait "$WRITER" || rc=$?; fi
    printf 'want\t%s\nwritten\t%s\nrc\t%s\nended\t%s\nseconds\t%s\nstall\t%s\nrescued\t%s\nfirst\t%s\nstart_ms\t%s\nrescue_ms\t%s\n' \
        "$want" "$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)" "$rc" "$how" "$((SECONDS - t0))" "$stall" \
        "$rescued" "$first" "$start_ms" "$rescue_ms" > "$CDIR/work.tsv"
    [ "$how" = limit ] || { WRITER=""; return 0; }
    echo "the writer had not ended $EVICT_WORK_S s on (held at $stall s, rescued $rescued)" > "$CDIR/lost.txt"
    cache_verdict workload "$(cat "$CDIR/lost.txt")"
    return 1
}
# The course ends where the writer did not: the pool may be held for
# good, so it is not exported (POOL_LOST), and serve is killed so that
# end() stops no daemon; the cleanup detaches the device.
evict_lost() {
    evict_poll_stop
    [ -z "$WRITER" ] || { kill -9 "$WRITER" 2>/dev/null || true; WRITER=""; }
    POOL_LOST=1
    DAEMON_GONE=1
    if [ -n "$SERVE_PID" ]; then
        kill -9 "$SERVE_PID" 2>/dev/null || true
        serve_end 10 || true
        SERVE_PID=""
    fi
}
# Every file the writer wrote (the last digest of each name) and the
# seed's last snapshot's files, read back after an import.
evict_read_back() {
    local name want got snap
    : > "$CDIR/digests.tsv"
    while IFS=$'\t' read -r name want; do
        got=$(lim 120 sha256sum < "$MNT/$name" 2>/dev/null) || got=unreadable
        printf '%s\t%s\t%s\n' "$name" "$want" "${got%% *}" >> "$CDIR/digests.tsv"
    done < <(awk -F '\t' '{ last[$1] = $2; if (!($1 in seen)) { seen[$1] = 1; order[++n] = $1 } }
                END { for (i = 1; i <= n; i++) print order[i] "\t" last[order[i]] }' "$CDIR/files.tsv")
    snap=$(tail -n 1 "$RDIR/snaps.tsv" | cut -f 1)
    [ -n "$snap" ] || rig_error "the seed took no snapshot"
    echo "$snap" > "$CDIR/seed-snap.txt"
    cp "$RDIR/snap-$snap.sha256" "$CDIR/seed-want.sha256"
    (cd "$MNT/.zfs/snapshot/$snap" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/seed-read.sha256" 2> "$CDIR/seed-read.err" || true
}
# COURSE: the course, with the plant its kind names.
evict_course() {
    local kind least
    CDIR=$RDIR/e
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    AT_CLEANUP=evict_cleanup
    kind=$(evict_kind "$1") || rig_error "no course $1"
    echo "$kind" > "$CDIR/kind.txt"
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    SERVE_ARGS=()
    if [ "$kind" = plain ]; then
        echo none > "$CDIR/plant.txt"
    elif evict_plant_known "$kind"; then
        echo "$kind" > "$CDIR/plant.txt"
        SERVE_ARGS=("$EVICT_PLANT_OPT" "$kind")
    else
        # begin() left the seed's volume served: end() stops it, and the
        # check says the control waits.
        echo "missing $kind" > "$CDIR/plant.txt"
        log "$NAME: this skyzfsd's help offers no $EVICT_PLANT_OPT $kind; the control waits for it"
        return 0
    fi
    # Whether the daemon offers the start check's plant, for serve 2's
    # take-over in cevictne (evict_rescue).
    cache_start_plant start-plant.txt
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-0.txt" || rig_error "reading $UNDER_PARAM failed"
    local plant=("${SERVE_ARGS[@]}")
    SERVE_ARGS=()
    cache_seed
    zfs_tune "$UNDER_PARAM" "$EVICT_D_LOW"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $UNDER_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$EVICT_D_LOW" ] \
        || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty.txt") after it was set to $EVICT_D_LOW"
    SERVE_ARGS=("${plant[@]}")
    evict_volume
    evict_poll_start
    if ! evict_work $(($(cat "$CDIR/bound.txt") * EVICT_WRITE_FACTOR)); then evict_lost; return 0; fi
    evict_status work
    lim 600 zpool sync "$POOL" > /dev/null 2>&1 || true
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status.txt" 2>&1 || true
    export_pool
    import_pool
    evict_read_back
    local rc=0
    lim 900 zpool scrub -w "$POOL" > "$CDIR/scrub.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/scrub.rc"
    lim 60 zpool status -p "$POOL" > "$CDIR/scrub-status.txt" 2>&1 || true
    export_pool
    drain end-drain.txt idle 1
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
    sleep "$EVICT_REST_S"
    evict_status rest
    evict_poll_stop
}
rec_cevict() { evict_course cevict; }
rec_cevictne() { evict_course cevictne; }
