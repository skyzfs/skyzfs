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
# 3. The runs of CASES (cache_under_check.py) made at the low value, in
#    its order: create and clone with a bound far under any floor (the
#    probes: their words name the least bound M of the node), with M - 1
#    (refused), and with M (made; the create's volume at VOL is the one
#    served); a clone with no --bound (made, unbounded). Each run keeps
#    its directory's listing and its files' digests before and after,
#    the bucket's listing (CUT_S3_LIST) and node B's pins of snap/ct
#    around it.
# 4. Serve 1 of the volume at the low value: its status (cache_under_floor
#    0). Stopped with SIGTERM; the device stays.
# 5. zfs_dirty_data_max put back to the node's value (the raise: the
#    floor from it is far above M). The runs made at the raised value:
#    the clone made at M run again with M (taken as it is, nothing
#    changed: #241's review), with M + 4096 and with no --bound, and the
#    unbounded clone with M (each refused with exit 2, naming both
#    bounds, nothing changed).
# 6. Serve 2 takes the device over and must come ready; its status
#    (cache_under_floor 1). UNDER_LOADED set to 1 (tune.txt), the pool
#    imported and hydrated with the store up (under_hydrate: a scrub,
#    then the uploader at rest), object storage is taken down
#    (CUT_S3_DOWN), and a writer writes UNDER_WRITE_FACTOR x M
#    in 4 MiB files rewritten in turn (UNDER_FILES of them, so the pool
#    does not fill), with a status read into work-trail.tsv every
#    UNDER_TRAIL_S until then, and goes on, a `zpool sync` and a status
#    after each file, until the status says the volume went past
#    its bound by the count (cache_overshoot_max above 0: what the count's
#    pin needs; a cache_past_bound with no overshoot is not that), or
#    UNDER_PAST_S after the store went down (then work.tsv says `past
#    no` and the count's pin is the rig's ERROR): ZFS uses again the
#    blocks it freed, so 2 x M written is not M of the image (run
#    48887204490: 292 MB of the image on 26.04-arm under a bound of 320
#    MB). All within UNDER_WORK_S; then the status and `zpool
#    status -p` with the store still down, the store brought back
#    (CUT_S3_UP), the export and the uploader's rest. end()
#    stops serve 2. The store is down for the work because a pass evicts what a
#    committed cut holds (M3.8 step 4, the design note's item 1, point
#    3): while the uploads commit, the passes keep the volume within its
#    bound and the course would show nothing past it. With no commit,
#    every region the writer touches is written since the last committed
#    cut, none of it may be evicted, and once those regions pass the
#    image's share the writes go past the bound by the fallback (point
#    8, check 4.2): what the count's pin needs. The store stays down
#    until the writer has ended, and so for every count the course
#    judges: the pool is hydrated first, so no read of an absent block
#    waits for it (design §5.1). A writer whose status has not said past
#    the bound UNDER_DOWN_S after the store went down is the rig's error,
#    the writer stalled (work.tsv: ended stalled), and not premise_past;
#    writes held are still the verdict at UNDER_WORK_S, a deadline in
#    seconds from the store's going down.
#
# Its files are in DIR/u:
# - size.txt: the volume's size; dirty-0.txt, dirty-low.txt and
#   dirty-raised.txt: zfs_dirty_data_max as the module read it before,
#   once lowered and once put back;
# - run-LABEL.{args,out,err,rc}: each run (args: the command, the bound
#   or none, the directory, the volume); run-LABEL.before and
#   run-LABEL.dir: the directory's listing before and after (`absent`
#   where there was none); run-LABEL.sum.{before,after}: its files'
#   SHA-256;
#   bucket-LABEL.{before,after} with .rc and .err: the bucket's listing;
#   pins-LABEL.{before,after}: node B's pins of snap/ct;
#   run-LABEL.skipped: why a run was not made;
# - start-K.txt (ready, `ended STATUS` or none), status-K.txt and
#   serve-K.log: serve K;
# - work.tsv (written, rc, ended yes|limit|stalled, seconds, and store:
#   `down`, the store down throughout the work (`back N`, brought back
#   N s in, in courses before #371's review); past: yes where the status said the
#   volume went past its bound, no where UNDER_PAST_S came first, - where
#   the writer did not get to ask; past_s: the second, from the store's
#   going down, at which the status said past, - where it did not;
#   checks: the statuses the writer read from BYTES on; files: the files
#   written, of live_files rewritten in turn; want: BYTES; want_s: the
#   second, from the store's going down, at which the writer reached
#   them, - where it did not; read_s: the second of the first read from
#   BYTES on that showed the count, not past, - where none did),
#   work-status.txt (the figures of the
#   last status the writer read), work-trail.tsv (its first line
#   UNDER_TRAIL_COLUMNS, then one line a status read: every
#   UNDER_TRAIL_S by the course until the writer has written BYTES, and
#   by the writer after each file from BYTES on: the
#   second from the store's going down, the files written by then, the
#   status's cache_used_image, cache_used_copies, cache_evicted and
#   cache_passes, and `zpool list -Hp`'s alloc and frag; - for a figure
#   not read), work.log, store.tsv (down or up and
#   the course's second, one a line) and store.log, status-work.txt,
#   pool-status.txt, end-status.txt (the drain);
# - tune.txt (UNDER_LOADED, each and its value or absent), prescrub.out
#   and prescrub.rc (the scrub), pre-down.txt (cache_rest after it:
#   the drain's seconds and status, and the pool's last group);
# - sizes-a.txt, status-sizes.txt, sizes-b.txt (under_at_rest): the
#   lengths of the volume's copies.img, present.map and intent.map, a
#   status, and the lengths again;
# - the seed's files, as clone_seed leaves them; verdicts.tsv.
#
# The names this file uses that cut-record.sh, cache-record.sh,
# clone-record.sh and bound-record.sh set are not visible to the linter
# here.
# shellcheck disable=SC2034,SC2153,SC2329

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

# --- The daemon's names, as M3.8 step 1 built them (#241); the status
# key is step 2's, as the design note names it. Fix them here and the
# words in cache_under_check.py together. ---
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
# The runs, in cache_under_check.py's CASES order:
# LABEL:COMMAND:RULE:WHEN:OF, OF the run whose clone it runs again (- for
# none). RULE: probe, least-1, least, least+4096 or none (no --bound).
UNDER_CASES="crprobe:create:probe:low:- clprobe:clone:probe:low:- clunder:clone:least-1:low:- clat:clone:least:low:- clfree:clone:none:low:- crunder:create:least-1:low:- crat:create:least:low:- clagain:clone:least:raised:clat clother:clone:least+4096:raised:clat clnone:clone:none:raised:clat clextra:clone:least:raised:clfree"
UNDER_WRITE_FACTOR=${CUT_UNDER_WRITE_FACTOR:-2}
UNDER_FILES=16
# work-trail.tsv's columns, its first line, and the status's keys of its
# four figures, in its order. Fix them here and TRAIL_COLUMNS in
# cache_under_check.py together.
UNDER_TRAIL_COLUMNS="seconds files used_image used_copies evicted passes alloc frag"
UNDER_TRAIL_KEYS="cache_used_image cache_used_copies cache_evicted cache_passes"
# How often the course reads the status into work-trail.tsv until the
# writer has written its bytes.
UNDER_TRAIL_S=${CUT_UNDER_TRAIL_S:-10}
UNDER_WORK_S=${CUT_UNDER_WORK_S:-900}
# The writer asks for more past UNDER_WRITE_FACTOR x M until this many
# seconds after the store went down, and no longer: under UNDER_WORK_S,
# so that a writer that only went on for the status ends before the
# limit of writes held.
UNDER_PAST_S=${CUT_UNDER_PAST_S:-720}
# How long the writer has, from the store's going down, for a status
# read that says the volume past its bound; the store stays down until
# the writer has ended, and a writer whose status has not said past by
# then is the rig's error (the writer stalled), not the trigger to bring
# the store back.
# Under UNDER_WORK_S; the value at which the store was brought back
# before. With the pool hydrated first (under_hydrate) the writer is not
# held by a read of an absent block; should it be held all the same, the
# course ends here as the rig's error, not as premise_past.
UNDER_DOWN_S=${CUT_UNDER_DOWN_S:-300}
# The module parameters that keep every metaslab loaded from the import
# on, set to 1 before serve 2's import where the module has them (as
# chold and cfloor): no space map is read while the store is down.
UNDER_LOADED="metaslab_debug_load metaslab_debug_unload"
# How long the end of the work waits for the writer to stop at its next
# step (work-stop) and for the course's read in the background to end,
# before it kills them and lets them go (a writer or a read held with the
# pool); one status read has 30 s, and the background read's zpool list
# 30 more.
UNDER_STOP_S=${CUT_UNDER_STOP_S:-70}
# The limit of the scrub that hydrates the pool before the store goes
# down.
UNDER_SCRUB_S=900
UNDER_READY_S=120
# How long under_at_rest waits between the lengths and the status: the
# status is posted as the queue turns, at least once a second.
UNDER_REST_S=2
# The command that lists the bucket, one entry a line (the workflow's:
# MinIO's data directory of the bucket, through docker cp).
S3_LIST=${CUT_S3_LIST:-}
for r in $RECS; do
    [ "$r" = cunder ] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || { echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; }
done

# The course's clock: the second now, in UNDER_NOW. Every time of the
# store's steps and of the work (under_store, under_work, its writer in
# the background) is read here and nowhere else. The clock is the
# shell's SECONDS and nothing chooses another: no variable is read, and
# this file defines the function whenever it is sourced, over one that
# came from the environment. The test of this file puts its own clock in
# place by defining the function again after sourcing it
# (test_cache_under_record.sh, which also holds that no other file
# does).
under_now() { UNDER_NOW=$SECONDS; }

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
# DIR -> the SHA-256 of each file in it, by name, or `absent`.
under_sums() {
    if [ -d "$1" ]; then (cd "$1" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum --); else echo absent; fi
}
# FILE: node B's pins of snap/ct of cut-NAME into DIR/u/FILE.
under_pins() {
    nodeb pins --ref "snap/$CLONE_T" > "$CDIR/$1" 2>&1 || rig_error "node B's pins failed: $(tail -n 2 "$CDIR/$1")"
}
# LABEL COMMAND BOUND DIR VOLUME: create (a cache volume of cut-NAME's
# head) or clone (of ct, as VOLUME) into DIR with the bound (none: no
# --bound), and what was there around it.
under_run() {
    local label=$1 cmd=$2 bound=$3 dir=$4 vol=$5 rc=0 opt=()
    [ "$bound" = none ] || opt=("$UNDER_OPT" "$bound")
    printf '%s\n' "$cmd" "$bound" "$dir" "$vol" > "$CDIR/run-$label.args"
    under_ls "$dir" > "$CDIR/run-$label.before"
    under_sums "$dir" > "$CDIR/run-$label.sum.before"
    under_bucket "bucket-$label.before"
    under_pins "pins-$label.before"
    case $cmd in
    create)
        skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}" "${opt[@]}"
        timeout 180 "$SKYZFSD" create --dir "$dir" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
            --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "$vol" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" \
            "${opt[@]}" > "$CDIR/run-$label.out" 2> "$CDIR/run-$label.err" || rc=$? ;;
    clone)
        timeout 180 "$SKYZFSD" clone --dir "$dir" --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" \
            --volume "$vol" --from "cut-$NAME" --snapshot "$CLONE_T" --run-dir "$RUN" \
            "${opt[@]}" > "$CDIR/run-$label.out" 2> "$CDIR/run-$label.err" || rc=$? ;;
    *) rig_error "no command $cmd for $label" ;;
    esac
    echo "$rc" > "$CDIR/run-$label.rc"
    under_ls "$dir" > "$CDIR/run-$label.dir"
    under_sums "$dir" > "$CDIR/run-$label.sum.after"
    under_bucket "bucket-$label.after"
    under_pins "pins-$label.after"
    log "$NAME: $cmd ${opt[*]:-(no bound)} ($label) ended $rc: $(tail -n 1 "$CDIR/run-$label.err" "$CDIR/run-$label.out" | tr '\n' ' ')"
}
# LABEL -> the least bound its words name, or nothing.
under_give() {
    cat "$CDIR/run-$1.out" "$CDIR/run-$1.err" 2>/dev/null | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1
}
# LABEL WHY: a run not made.
under_skip() { echo "$2" > "$CDIR/run-$1.skipped"; log "$NAME: $1 not run: $2"; }
# WHEN: each run of UNDER_CASES made at WHEN (low or raised), its bound
# from its command's probe. The create at the least makes the volume at
# VOL; any other run is in WORK/u-LABEL (a clone as clu-LABEL-NAME), or,
# where it runs OF's clone again, in OF's directory with OF's volume. A
# run of a clone that was not made, or with no least named, is not made.
under_runs() {
    local c label cmd rule when of least bound dir vol
    for c in $UNDER_CASES; do
        IFS=: read -r label cmd rule when of <<< "$c"
        [ "$when" = "$1" ] || continue
        if [ "$of" = - ]; then
            dir=$WORK/u-$label; vol=clu-$label-$NAME
            [ "$cmd" = clone ] || vol=cut-$NAME
            [ "$label" != crat ] || dir=$VOL
            rm -rf "${dir:?}"
        else
            dir=$WORK/u-$of; vol=clu-$of-$NAME
            if [ "$(cat "$CDIR/run-$of.rc" 2>/dev/null)" != 0 ]; then
                under_skip "$label" "$of, whose clone it runs again, was not made"; continue
            fi
        fi
        case $rule in
        probe) bound=$UNDER_PROBE ;;
        none) bound=none ;;
        least|least-1|least+4096)
            least=$(under_give "$([ "$cmd" = create ] && echo crprobe || echo clprobe)")
            if [ -z "$least" ]; then under_skip "$label" "the probe's words of $cmd named no least bound"; continue; fi
            case $rule in
            least) bound=$least ;;
            least-1) bound=$((least - 1)) ;;
            *) bound=$((least + 4096)) ;;
            esac ;;
        *) rig_error "no rule $rule for $label" ;;
        esac
        under_run "$label" "$cmd" "$bound" "$dir" "$vol"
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
# down|up: object storage taken down (CUT_S3_DOWN) or brought back
# (CUT_S3_UP; nothing where it is not down), and the course's second in
# store.tsv. The cleanup (end) brings back a store left down.
under_store() {
    case $1 in
    down)
        S3_IS_DOWN=1
        bash -c "$S3_DOWN" >> "$CDIR/store.log" 2>&1 || rig_error "CUT_S3_DOWN failed: $(tail -n 2 "$CDIR/store.log")" ;;
    up)
        [ -n "$S3_IS_DOWN" ] || return 0
        bash -c "$S3_UP" >> "$CDIR/store.log" 2>&1 || rig_error "CUT_S3_UP failed: $(tail -n 2 "$CDIR/store.log")"
        S3_IS_DOWN="" ;;
    *) rig_error "no store step $1" ;;
    esac
    under_now
    printf '%s\t%s\n' "$1" "$UNDER_NOW" >> "$CDIR/store.tsv"
}
# SECONDS FILES STATUS: a line of work-trail.tsv (UNDER_TRAIL_COLUMNS)
# from the status's text and the pool's alloc and frag; - for a figure
# not read. Why a run stays under its bound (run 50130180188: 26 GB
# written, the image at 188 MB under a bound of 320 MB) is read here:
# the pool's blocks used again, or the daemon's eviction or count.
# The writer's `zpool list` has no limit, as its `zpool sync` just before
# it has none: lim's polling would add a tenth of a second to each of
# some thousands of reads and change the work it records. LIMIT, where
# given (the course's reads in the background), is lim's on `zpool
# list`, its output in trail-zpool.txt.
under_trail() {
    local k v line=$1$'\t'$2 a="" f=""
    for k in $UNDER_TRAIL_KEYS; do
        v=$(sed -n "s/^$k //p" <<< "$3" | head -n 1)
        v=${v%% *}
        line+=$'\t'${v:--}
    done
    if [ -n "${4:-}" ]; then
        lim "$4" zpool list -Hp -o alloc,frag "$POOL" > "$CDIR/trail-zpool.txt" 2>/dev/null || true
        read -r a f < "$CDIR/trail-zpool.txt" || true
    else
        read -r a f < <(zpool list -Hp -o alloc,frag "$POOL" 2>/dev/null | head -n 1) || true
    fi
    printf '%s\t%s\t%s\n' "$line" "${a:--}" "${f:--}" >> "$CDIR/work-trail.tsv"
}
# SECONDS FILES: a status read into a line of work-trail.tsv and nothing
# else: the course's read every UNDER_TRAIL_S until the writer has
# written its bytes, so that the trail covers the time the store is down
# before the writer asks whether the volume went past its bound (run
# 50698295500: the first read from the bytes on, 319 s in, found the
# touched set drained). Not the writer's own read at its `zpool sync`:
# a pool held by a read of an absent block holds the sync (run
# 50130180188, both images: one read, received half a second into serve
# 2, waited the whole 300 s the store was down, and nothing else came to
# the daemon), and the trail would say nothing of that time.
under_trail_read() {
    local st=""
    st=$(timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
    under_trail "$1" "$2" "$st" 30
}
# SECONDS FILES: whether the status says the volume went past its bound
# by the count: cache_overshoot_max above 0, the condition of the
# count's pin (cache_under_check.py's judge_count). cache_past_bound
# alone is not: the fallback can be entered with the count back under
# the bound, and a writer stopped there leaves the count's pin an ERROR.
# The figures it read in work-status.txt, and a line of work-trail.tsv
# (under_trail, with SECONDS and FILES) for each read, read or not; 0
# past, 1 not past, 2 where the status could not be read or has no
# cache_overshoot_max: a read that does not show the count.
under_past() {
    local st="" over rc=0
    st=$(timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || rc=1
    under_trail "$1" "$2" "$st"
    [ "$rc" = 0 ] || return 2
    over=$(sed -n 's/^cache_overshoot_max //p' <<< "$st" | head -n 1)
    grep -E '^(cache_used_(image|copies|state)|cache_bound|cache_overshoot(_max)?|cache_past_bound) ' <<< "$st" \
        | tr '\n' ' ' > "$CDIR/work-status.txt"
    [[ $over =~ ^[0-9]+$ ]] || return 2
    [ "$over" -gt 0 ] || return 1
}
# PID SECS: PID, a child of this shell, waited for SECS at most, then
# killed and let go; 1 where it had to be killed.
under_reap() {
    local _i
    for _i in $(seq 1 $(($2 * 4))); do
        if ! kill -0 "$1" 2>/dev/null; then wait "$1" 2>/dev/null || true; return 0; fi
        sleep 0.25
    done
    kill -9 "$1" 2>/dev/null || true
    return 1
}
# FILE VALUE: VALUE into DIR/u/FILE whole, written aside and renamed: the
# course's loop and its reads in the background read the writer's
# progress while it writes it, and `>` truncates before it writes, so a
# read between the two found it empty (run 50762490457). The two marks a
# stall reads while the writer runs (work-want-s.txt, work-read-s.txt)
# are written so too: there with their second, or not there.
under_put() {
    printf '%s\n' "$2" > "$CDIR/$1.new" && mv -f "$CDIR/$1.new" "$CDIR/$1"
}
# BYTES: object storage taken down, then a writer on the pool that writes
# at least BYTES, in 4 MiB files rewritten in turn and a sync every
# eighth, and from BYTES on a sync and a status after each file (each a
# line of work-trail.tsv), until
# the status says the volume went past its bound or UNDER_PAST_S has
# passed since the store went down; work.tsv says how it ended. The
# store stays down throughout (the course brings it back after the
# status that follows), so the count the course judges is a count taken
# with the store down. Brought back before (on a clock, UNDER_DOWN_S, as
# it was until run 50698295500, or at the first read from BYTES on not
# past, in the first runs of #371), the store let the uploader commit
# and its passes drain the touched set, and premise_past read ERROR for
# the rig's timing. A writer whose status has not said past the bound
# UNDER_DOWN_S after the store went down is the rig's error (work.tsv
# says ended stalled), not premise_past, and the course ends there. A
# writer that has not ended UNDER_WORK_S after the store went down is
# the course's verdict, and the course ends there (the pool cannot be
# exported under it). The limits are deadlines on the clock and not
# counts of passes. Until the writer has written BYTES,
# the course reads the status every UNDER_TRAIL_S into work-trail.tsv
# (under_trail_read), in the background and one read at a time, so that
# a read held with the pool does not hold the course's clock.
under_work() {
    local want=$1 t0 deadline past_until how=yes rc=0 store=down next_read tpid="" tfiles end_s="" want_s read_s
    [ "$UNDER_PAST_S" -lt "$UNDER_WORK_S" ] || rig_error "UNDER_PAST_S $UNDER_PAST_S is not under UNDER_WORK_S $UNDER_WORK_S"
    [ "$UNDER_DOWN_S" -lt "$UNDER_WORK_S" ] || rig_error "UNDER_DOWN_S $UNDER_DOWN_S is not under UNDER_WORK_S $UNDER_WORK_S"
    rm -f "$CDIR/work-written.txt" "$CDIR/work-files.txt" "$CDIR/work-past.txt" "$CDIR/work-status.txt" \
        "$CDIR/work-past-s.txt" "$CDIR/work-checks.txt" "$CDIR/work-want-s.txt" "$CDIR/work-read-s.txt" \
        "$CDIR/work-stop"
    tr ' ' '\t' <<< "$UNDER_TRAIL_COLUMNS" > "$CDIR/work-trail.tsv"
    under_store down
    under_now
    t0=$UNDER_NOW
    deadline=$((t0 + UNDER_WORK_S))
    past_until=$((t0 + UNDER_PAST_S))
    ( w=0; k=0; checks=0
      while :; do
          # Told to stop (the stall, the limit): at a step between reads.
          [ ! -e "$CDIR/work-stop" ] || exit 0
          k=$((k + 1))
          dd if=/dev/urandom of="$MNT/u$((k % UNDER_FILES))" bs=64K count=64 status=none || exit 3
          w=$((w + (4 << 20)))
          under_put work-written.txt "$w"
          under_put work-files.txt "$k"
          if [ "$w" -lt "$want" ]; then
              [ $((k % 8)) != 0 ] || zpool sync "$POOL" || exit 4
              continue
          fi
          under_now
          [ -e "$CDIR/work-want-s.txt" ] || under_put work-want-s.txt "$((UNDER_NOW - t0))"
          zpool sync "$POOL" || exit 4
          [ ! -e "$CDIR/work-stop" ] || exit 0
          checks=$((checks + 1)); echo "$checks" > "$CDIR/work-checks.txt"
          under_now
          p=0; under_past $((UNDER_NOW - t0)) "$k" || p=$?
          under_now
          if [ "$p" = 0 ]; then echo yes > "$CDIR/work-past.txt"; echo $((UNDER_NOW - t0)) > "$CDIR/work-past-s.txt"; break; fi
          # The first read from BYTES on that showed the count, not past
          # (work.tsv's read_s).
          [ "$p" != 1 ] || [ -e "$CDIR/work-read-s.txt" ] || under_put work-read-s.txt "$((UNDER_NOW - t0))"
          if [ "$UNDER_NOW" -ge "$past_until" ]; then echo no > "$CDIR/work-past.txt"; break; fi
      done
      zpool sync "$POOL" || exit 4 ) > "$CDIR/work.log" 2>&1 &
    WRITER=$!
    next_read=$((t0 + UNDER_TRAIL_S))
    while under_now; [ "$UNDER_NOW" -lt "$deadline" ]; do
        kill -0 "$WRITER" 2>/dev/null || break
        if [ "$UNDER_NOW" -ge "$next_read" ] && { [ -z "$tpid" ] || ! kill -0 "$tpid" 2>/dev/null; }; then
            # The files read before the bytes, which the writer writes
            # after them (under_put): a read found before the bytes then
            # has files from before them too.
            tfiles=$(cat "$CDIR/work-files.txt" 2>/dev/null || echo 0)
            if [ "$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)" -lt "$want" ]; then
                under_trail_read $((UNDER_NOW - t0)) "$tfiles" &
                tpid=$!
                next_read=$((UNDER_NOW + UNDER_TRAIL_S))
            fi
        fi
        if [ ! -e "$CDIR/work-past.txt" ] && [ $((UNDER_NOW - t0)) -ge "$UNDER_DOWN_S" ]; then
            how=stalled
            break
        fi
        sleep 0.25
    done
    # Nothing is taken from what the writer and the course's read in the
    # background write (its count of reads, files, bytes, the trail) until
    # both have ended: at a stall or the limit the writer is told to stop
    # at its next step between reads and reaped, or, held with the pool,
    # killed and let go after UNDER_STOP_S (run 50776832766: work.tsv
    # taken with the writer still reading said 13 reads of 14). The
    # second, and whether the bytes and a read that showed the count had
    # come, are the stall's or the limit's, taken before the writer is
    # told to stop: it can end a file and reach its bytes while it stops
    # (#371's thread 5001535141).
    if [ "$how" = stalled ] || kill -0 "$WRITER" 2>/dev/null; then
        [ "$how" = stalled ] || how=limit
        under_now
        end_s=$((UNDER_NOW - t0))
        # The writer still runs and writes want_s before read_s: read_s is
        # read first, so that a read_s found has its want_s, also where
        # both come between the two reads.
        read_s=$(cat "$CDIR/work-read-s.txt" 2>/dev/null || echo -)
        want_s=$(cat "$CDIR/work-want-s.txt" 2>/dev/null || echo -)
        : > "$CDIR/work-stop"
        under_reap "$WRITER" "$UNDER_STOP_S" || log "$NAME: the writer had not stopped $UNDER_STOP_S s after it was told to: killed and let go"
    else
        wait "$WRITER" || rc=$?
    fi
    if [ -n "$tpid" ]; then
        under_reap "$tpid" "$UNDER_STOP_S" || log "$NAME: the course's read in the background had not ended in $UNDER_STOP_S s: killed and let go"
    fi
    if [ -z "$end_s" ]; then
        under_now
        end_s=$((UNDER_NOW - t0))
        read_s=$(cat "$CDIR/work-read-s.txt" 2>/dev/null || echo -)
        want_s=$(cat "$CDIR/work-want-s.txt" 2>/dev/null || echo -)
    fi
    printf 'written\t%s\nrc\t%s\nended\t%s\nseconds\t%s\nstore\t%s\npast\t%s\npast_s\t%s\nchecks\t%s\nfiles\t%s\nlive_files\t%s\nwant\t%s\nwant_s\t%s\nread_s\t%s\n' \
        "$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)" "$rc" "$how" "$end_s" "$store" \
        "$(cat "$CDIR/work-past.txt" 2>/dev/null || echo -)" "$(cat "$CDIR/work-past-s.txt" 2>/dev/null || echo -)" \
        "$(cat "$CDIR/work-checks.txt" 2>/dev/null || echo 0)" "$(cat "$CDIR/work-files.txt" 2>/dev/null || echo 0)" \
        "$UNDER_FILES" "$want" "$want_s" "$read_s" > "$CDIR/work.tsv"
    if [ "$how" = stalled ]; then
        if [ "$read_s" != - ]; then
            rig_error "the writer reached its $want bytes $want_s s after the store went down, and no status read said the volume past its bound in $UNDER_DOWN_S s (the first that showed the count $read_s s in): the store not brought back, the writer stalled, not premise_past"
        fi
        if [ "$want_s" != - ]; then
            rig_error "the writer reached its $want bytes $want_s s after the store went down, and no status read from there on showed the count in $UNDER_DOWN_S s: the store not brought back, the writer stalled, not premise_past"
        fi
        rig_error "the writer did not reach its $want bytes in $UNDER_DOWN_S s with the store down, $(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0) bytes written by the time it stopped: the writer stalled, not premise_past"
    fi
    if [ "$how" = limit ]; then
        cache_verdict workload "the writer had not ended $UNDER_WORK_S s on, $(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0) bytes written"
        rig_error "the writer did not end in $UNDER_WORK_S s: writes held"
    fi
    WRITER=""
}
# Each of UNDER_LOADED to 1 where the module has it (zfs_tune: put back
# at the course's end); tune.txt says each and its value, or absent.
under_tune_loaded() {
    local p
    : > "$CDIR/tune.txt"
    for p in $UNDER_LOADED; do
        if [ -e "$ZFS_PARAMS/$p" ]; then
            zfs_tune "$p" 1
            printf '%s\t%s\n' "$p" "$(cat "$ZFS_PARAMS/$p")" >> "$CDIR/tune.txt"
        else
            printf '%s\tabsent\n' "$p" >> "$CDIR/tune.txt"
        fi
    done
}
# The pool hydrated before the store goes down, with the store up: every
# block it holds read once (`zpool scrub -w`, prescrub.out and .rc), so
# that the writer's work does not wait on a read of an absent block (run
# 50130180188, both images: serve 2 held one such read from half a
# second in until the store came back, 300 s later, was handed nothing
# else, and the writer wrote nothing while the store was down); then the
# uploader at rest (pre-down.txt: idle, no cut held, the cut of the
# pool's last group counted), so that what the
# scrub and the import wrote is committed and the regions written since
# the last committed cut are, once the store is down, the writer's. The
# blocks read are the base's, present and evictable: cache_used_image
# rises by them up to the image's share (the passes evict past it), and
# neither the bound, the count, the writer's bytes nor what makes the
# volume go past its bound (the since-cut regions past the share) moves.
under_hydrate() {
    local rc=0
    lim "$UNDER_SCRUB_S" zpool scrub -w "$POOL" > "$CDIR/prescrub.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/prescrub.rc"
    [ "$rc" = 0 ] || rig_error "zpool scrub -w before the store went down ended $rc: $(tail -n 2 "$CDIR/prescrub.out")"
    # cache_rest and not the drain alone: a status read as the scrub
    # returns can be from before the pool's last cut (run 51317144922).
    cache_rest u/pre-down.txt
    if ! grep -qx 'upload_state idle' "$CDIR/pre-down.txt" || ! grep -qx 'cuts_held 0' "$CDIR/pre-down.txt" \
        || ! awk '$1 == "cut_group" { c = $2 } $1 == "pool_group" { p = $2 } END { exit !(c ~ /^[0-9]+$/ && p ~ /^[0-9]+$/ && c + 0 >= p + 0) }' "$CDIR/pre-down.txt"; then
        rig_error "the uploader was not at rest after the scrub, before the store went down (pre-down.txt)"
    fi
}
# DIR/u/FILE: the lengths of the volume's files that the count's copies
# and state are (NAME LENGTH, or NAME absent).
under_sizes() {
    local f
    for f in copies.img present.map intent.map; do
        printf '%s %s\n' "$f" "$(stat -c %s "$VOL/$f" 2>/dev/null || echo absent)"
    done > "$CDIR/$1"
}
# The count against the files at rest: their lengths, a status taken
# UNDER_REST_S later (the queue posts it as it turns), their lengths
# again. The check holds the status to them where both agree.
under_at_rest() {
    under_sizes sizes-a.txt
    sleep "$UNDER_REST_S"
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-sizes.txt" 2>&1 || true
    under_sizes sizes-b.txt
}
# DIR/u/FILE: the value of the parameter now.
under_dirty() {
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/$1" 2>&1 || rig_error "reading $ZFS_PARAMS/$UNDER_PARAM failed: $(cat "$CDIR/$1")"
}
rec_cunder() {
    local least served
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
    under_runs low
    # The seed's serve was stopped: from here a serve of the course's
    # own, or none (end() then stops nothing).
    DAEMON_GONE=1
    served=""
    if [ "$(cat "$CDIR/run-crat.rc" 2>/dev/null)" = 0 ] && under_serve 1; then
        cache_stop 1
        served=1
    fi
    # The raise: the node's own value, whose floor is far above the
    # bounds made at the least.
    zfs_untune
    under_dirty dirty-raised.txt
    under_runs raised
    [ -n "$served" ] || return 0
    under_serve 2 || return 0
    DAEMON_GONE=""
    under_tune_loaded
    import_pool
    under_hydrate
    least=$(sed -n 2p "$CDIR/run-crat.args")
    under_work $((least * UNDER_WRITE_FACTOR))
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-work.txt" 2>&1 || true
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status.txt" 2>&1 || true
    under_store up
    export_pool
    drain end-drain.txt idle 1
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
    under_at_rest
}
