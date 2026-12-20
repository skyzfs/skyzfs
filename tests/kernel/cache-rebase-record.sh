# shellcheck shell=bash
# The cache rig's course crebase and its control crebasec (M3.8 Q8, the
# operator exit of the stop; docs/skyzfs-m3-notes.md, "M3.8 Q8: the
# operator exit of the stop", "What the rigs must pin", and the review of
# #268, comment 7660552242). cache_rebase_check.py (handed the courses by
# cache_check.py, the rig's CUT_CHECK) judges what they leave. Sourced by
# cut-record.sh after cache-start-record.sh; it uses cache-record.sh's
# seed and stop (cache_seed, cache_stop, cache_verdict), cache-under-
# record.sh's store (under_store) and agent-record.sh's AGENT; called by
# name (rec_crebase, rec_crebasec).
#
# Cases A to C, then D (a kill at each step R1 to R6 and between R4's
# slot pages and its header, then a start that refuses with 13 and re-runs
# that converge), between C (e) and C (d).
#
# A cache volume C (`create --cache-of-head`, unbounded) of the seed's
# head, its directory first on an ext4 file system of the rig's own
# (CDIR/fs-*.txt say which), then, for case b on, on an XFS one, both
# on loop devices of files under WORK, each sized past the daemon's
# free-space reserve (CDIR/fs-size.tsv), so that no serve starts under a
# hold (a start under one is the rig's error). The cases, in the order run:
#
# 0. A complete volume (no `cache` policy): `skyzfsd rebase` refuses with
#    2 (b_not_cache).
# 1. Serve 1 of C: the pool imported, files written; the agent's first
#    publish in its directory AG1 (enrolled: the pool's and the leaf's
#    GUID), then, with MinIO stopped, a publish in AG2 that cannot end
#    (left under way, `--limit-s`); MinIO back, the export, the drain:
#    head is C's base. Serve 1 stopped, the device detached: `skyzfsd
#    rebase` refuses with 12 (b_nostop_base).
# A. Serve 2: the pool imported; node B commits onto head (move-head,
#    guarded by the row it read); writes and syncs until the status says
#    no_descent, with a cut held: the reason names both hashes, the text
#    names `skyzfsd rebase` (a_stop, a_why, a_text).
# B. Refusals, each with every file of the volume's directory read
#    before (twice, RB_QUIET_S apart: a directory that changed between
#    them was not at rest, and the case is not reached) and after:
#    serving, with the pool exported: `skyzfsd rebase` 5 (b_serving), the
#    agent 15 with skyzfsd's 5 printed (b_agent_held), the agent of AG2 1
#    (b_agent_under_way); with the pool imported the agent 14
#    (b_agent_imported); serve 2 stopped, its device waiting: 5
#    (b_waiting); detached, the lock taken by flock(1): 5 (b_lock); then
#    `--onto` the base: 2 (b_onto); the dry run: 2 (b_dry_run); the row
#    made unreadable by node B: 2 (b_unreadable). The device is read
#    whole before the refusals (a-stop-read.tsv): what the discard drops.
# C (a). Node B's row then names a cut of another state with commit
#    head and a token (a second instance's swap, in two transactions of
#    node B's: head before, the row now). The agent's rebase with --yes
#    --onto head discards; then the header, the image's allocated size
#    and the files; serve 3: its status at the start (nothing used), the
#    device read whole against node B's read of head, the pool imported
#    files, its first cut uploaded (the status read at once), the export, the
#    drain, node B's row and log; serve 3 stopped and the header read.
# C (b). C's directory moved onto the XFS file system. Node B rolls head
#    back to the seed's head (`rollback`, Engine::rollback, onto a
#    snapshot ref copied from rig-base): the row still names C's last
#    cut. Serve 4: the stop again, files written, the device read whole
#    (b-stop-read.tsv); stopped, detached; `skyzfsd rebase` (the
#    operator's form) discards onto the seed's head; then as (a), serve 5.
# C (c). Node B commits onto head; the rebase onto it; node B commits
#    again; serve 6 must stop again (no_descent, "no cut held"); killed
#    with -9 (the lease kept), detached, the dry run's lease line against
#    node B's; then the rebase onto the head as it is.
# C (e). Serve 7 with `--kill-at-upload swap:1`: the device read whole
#    with MinIO up (the discard emptied the map, and the import needs its
#    labels), then MinIO stopped, the pool imported, written, exported,
#    MinIO back: the first cut's swap lands
#    and the daemon kills itself before the base advances. Detached; the
#    header (the mark kept with the pending cut); `skyzfsd rebase`
#    refuses with 12 (b_nostop_pending). Serve 8: the start's check finds
#    head the pending cut's commit and advances: the mark is cleared,
#    the header version 3 again.
# C (d). Node B commits onto head; the rebase onto it, and the snapshot
#    ref crb-d of that head; serve 9 killed at swap:1 as in (e);
#    detached; node B rolls head back to crb-d (the row names serve 9's
#    cut). Serve 10: the check judges head_moved and uploads nothing,
#    and head stays.
# D. Run after C (e), on XFS, before C (d). For each kill point P of
#    RB_KILLS (`skyzfsd rebase --kill-at-rebase P`, a test-hooks build;
#    R1 record, R2 begun, R3 token, R4 slots then map, R5 punch, R6
#    removed), with serve 11 to 17: node B commits onto head, C is served
#    in the stop and its device read whole (every block present, the image
#    allocated), stopped and detached; the header with its slots, the
#    allocated size and node B's row (the one approved). Then the rebase
#    onto that head, killed at P, and what it left; before R6, a start
#    that must refuse with 13 and add no device (and at begun, a second
#    one with the record set aside, refused by the header alone, the
#    record put back), the rebase with another --onto (the base before
#    the commit: 2), the same rebase again (it converges) and what it
#    left; then the rebase run once more (12). After the re-run that ends
#    the kill at RB_START_AFTER (the gap between R4's slot pages and its
#    header), serve 20 as a discard's after-part (rb_after dk), node B's
#    commit before that kill on a block of its own (RB_START_AT) so that
#    the dropped history differs from head.
# B (end). The pool imported under another name (RB_ALT_POOL) with an
#    altroot; serve 10 stopped and its device detached (6: still held
#    open by the pool); the real `zpool list -H -o name,guid`, `zpool
#    status -P` and `zpool status -P -g`; `skyzfsd rebase` 5
#    (b_deleted) and 2 without --pool-exported (b_no_flag); the agent 14
#    under the other name, by the enrolled GUID (b_agent_guid); then a
#    write and `zpool reopen` until the pool's kstat says SUSPENDED, and
#    the agent 14 again (b_agent_suspended). The pool is left there
#    (POOL_LOST): run this course last in a job.
#
# crebasec: the controls. No skyzfsd or skyzfs-agent of this package
# offers a plant for the rebase (case D's planned ones are the defects
# the daemon's own tests plant: the start ignoring the record or the
# begun header, no new token, the header before the slots, the punch
# before the map, the record's head not compared). The course reads each binary's help for
# the planned ones (RB_PLANNED) and records what it found (plant.txt);
# it runs nothing, and the check says WAITING while none is offered.
# The check's own tests plant each fault in the course's files.
#
# Its files are in DIR/r (cache_rebase_check.py reads them; the case's
# label begins each name): kind.txt, plant.txt and the helps; fs-ext4.txt,
# fs-xfs.txt; for each refusal L: L.cmd, L.out, L.err, L.rc and
# L-pre0.sha256, L-pre.sha256, L-post.sha256; the statuses
# (status-*.txt, *-status.txt, *-wait.tsv); node B's rows, logs and acts
# (*-row.txt, *-log.txt, *-moved.txt, *.rc); the headers (header-*.tsv);
# the allocated sizes (alloc-*.tsv); the reads (*-read.tsv, *-head.tsv
# and their .rc); the agent's records (ag1-record.txt, ag2-record.txt)
# and publishes (ag1-publish.*, ag2-publish.*); the kills (e-kill.tsv,
# d-kill.tsv); the pool's reads at the end (z-*.txt); case D's, by
# point P: dk_P-moved.txt, dk_P-row.txt, dk_P-warm.tsv,
# dk_P-approved-row.txt, header-dk_P-{pre,kill,end}.tsv,
# alloc-dk_P-{pre,kill,end}.tsv, files-dk_P-end.txt, the runs as
# refusals (dk_P_kill, dk_P_start, dk_P_onto, dk_P_rerun, dk_P_again,
# dk_begun_header and its -aside.txt; a start's devices in
# LABEL-dev-pre.txt and LABEL-dev-post.txt), and serve 20's as rb_after's
# with the label dk; verdicts.tsv.
#
# The names this file uses that cut-record.sh, cache-record.sh,
# cache-under-record.sh and agent-record.sh set are not visible to the
# linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

# --- The course's figures. ---
# How long the directory must stay the same before a refusal: past
# zfs_txg_timeout (5 s), so that a pool imported does not sync between
# the reads and the command.
RB_QUIET_S=${CUT_RB_QUIET_S:-6}
# The waits for a status word, a drain, an upload, a kill.
RB_WAIT_S=${CUT_RB_WAIT_S:-90}
RB_KILL_S=${CUT_RB_KILL_S:-300}
# Each loop file system's room past the daemon's free-space reserve
# (3 x zfs_dirty_data_max in 4 MiB regions, bound.rs's floor) and four
# times the volume: its size is worked out in rb_fs_up from the
# parameter (RB_DIRTY_PARAM), so that no serve starts under the reserve.
RB_FS_MARGIN_MB=${CUT_RB_FS_MARGIN_MB:-1024}
RB_DIRTY_PARAM=${CUT_RB_DIRTY_PARAM:-/sys/module/zfs/parameters/zfs_dirty_data_max}
# The agent's first publish, which must settle: its limit.
RB_PUBLISH_S=${CUT_RB_PUBLISH_S:-900}
# The agent's publish left under way: its limit.
RB_UNDER_WAY_S=${CUT_RB_UNDER_WAY_S:-15}
# The whole reads, each.
RB_READ_S=${CUT_RB_READ_S:-900}
# The pool's other name and its altroot at the end.
RB_ALT_POOL=skzrb
# Node B's row of a second instance's swap: a state and a token not C's.
RB_FOREIGN_TOKEN=a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5
# The controls planned, as `BINARY:PLANT` (cache_rebase_check.py's
# CONTROLS names the pins each must catch); none is offered yet.
RB_PLANNED="skyzfsd:rebase-no-punch skyzfsd:rebase-keep-mark skyzfs-agent:rebase-pass-held
 skyzfsd:rebase-open-ignores-record skyzfsd:rebase-open-ignores-begun skyzfsd:rebase-no-new-token
 skyzfsd:rebase-header-before-slots skyzfsd:rebase-punch-before-map skyzfsd:rebase-record-head-not-compared"
# Case D: the kill points of `skyzfsd rebase --kill-at-rebase`, in the
# order the discard reaches them (R1 record, R2 begun, R3 token, R4's slot
# pages slots and its header map, R5 punch, R6 removed); the point after
# whose converged re-run C is started (serve 20), and where node B's
# commit before that point writes (a block of the label's blank first
# 8 KiB that no other commit writes, so that the dropped history and head
# differ there). A start that must refuse is killed after RB_REFUSED_S.
RB_KILLS="record begun token slots map punch removed"
RB_START_AFTER=slots
RB_START_AT=4096
RB_REFUSED_S=${CUT_RB_REFUSED_S:-60}
RB_EXT4=$WORK/crebase-ext4
RB_XFS=$WORK/crebase-xfs
RB_FS_UP=""
for r in $RECS; do
    [[ " $CREBASE_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -x "${CUT_AGENT:-}" ] || { echo "$r needs CUT_AGENT, the agent's binary" >&2; exit 64; }
    [ "$r" = crebasec ] && continue
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || { echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; }
    command -v mkfs.xfs > /dev/null || { echo "$r needs mkfs.xfs (xfsprogs)" >&2; exit 64; }
    command -v flock > /dev/null || { echo "$r needs flock(1)" >&2; exit 64; }
done

# COURSE -> its kind: plain (the cases) or planted (the controls).
rb_kind() {
    case $1 in
        crebase) echo plain ;;
        crebasec) echo planted ;;
        *) return 1 ;;
    esac
}
# LABEL: the status into DIR/r/LABEL.txt.
rb_status() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/$1.txt" 2>&1 || true
}
# KEY FILE: the status's KEY in DIR/r/FILE.
rb_key() { sed -n "s/^$1 //p" "$CDIR/$2" 2>/dev/null | head -n 1; }
# LABEL KEY VALUE SECONDS [nudge]: the status until KEY is VALUE, for up
# to SECONDS; LABEL-status.txt the last read, LABEL-wait.tsv how long it
# took (seconds none where it did not come). With nudge, 1 MiB written
# and the pool synced between two looks, so that the pool cuts.
rb_wait() {
    local label=$1 key=$2 want=$3 limit=$4 t0=$SECONDS st="" got=none k=0
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        if [ "$(sed -n "s/^$key //p" <<< "$st" | head -n 1)" = "$want" ]; then got=$((SECONDS - t0)); break; fi
        [ $((SECONDS - t0)) -lt "$limit" ] || break
        if [ "${5:-}" = nudge ]; then
            k=$((k + 1))
            dd if=/dev/urandom of="$MNT/rb-nudge$((k % 4))" bs=64K count=16 status=none
            z 60 zpool sync "$POOL"
        fi
        sleep 0.5
    done
    printf '%s\n' "$st" > "$CDIR/$label-status.txt"
    printf 'seconds\t%s\nlimit\t%s\n' "$got" "$limit" > "$CDIR/$label-wait.tsv"
}
# LABEL KEY N SECONDS: the status until its KEY is at least N; as rb_wait.
rb_wait_at_least() {
    local label=$1 key=$2 want=$3 limit=$4 t0=$SECONDS st="" got=none v
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        v=$(sed -n "s/^$key //p" <<< "$st" | head -n 1)
        if [[ $v =~ ^[0-9]+$ ]] && [ "$v" -ge "$want" ]; then got=$((SECONDS - t0)); break; fi
        [ $((SECONDS - t0)) -lt "$limit" ] || break
        sleep 0.5
    done
    printf '%s\n' "$st" > "$CDIR/$label-status.txt"
    printf 'seconds\t%s\nlimit\t%s\n' "$got" "$limit" > "$CDIR/$label-wait.tsv"
}
# LABEL: every file of the volume's directory, by name, with its SHA-256,
# into DIR/r/LABEL.sha256.
rb_hash() {
    (cd "$VOL" && find . -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) > "$CDIR/$1.sha256" 2>&1 \
        || echo "rb_hash failed" >> "$CDIR/$1.sha256"
}
# LABEL COMMAND...: a refusal. The directory read until two reads
# RB_QUIET_S apart are the same, at most ten times (the last two kept,
# LABEL-pre0 and LABEL-pre: a fetch's or a pool's last writes may still
# land just after a read or an import), the command (its line in
# LABEL.cmd, its output in LABEL.out and LABEL.err, its status in
# LABEL.rc; 124: not ended in 900 s), the directory read again
# (LABEL-post).
rb_refuse() {
    local label=$1 rc=0 _i
    shift
    rb_hash "$label-pre"
    for _i in 1 2 3 4 5 6 7 8 9 10; do
        mv "$CDIR/$label-pre.sha256" "$CDIR/$label-pre0.sha256"
        sleep "$RB_QUIET_S"
        rb_hash "$label-pre"
        cmp -s "$CDIR/$label-pre0.sha256" "$CDIR/$label-pre.sha256" && break
    done
    printf '%s\n' "$*" > "$CDIR/$label.cmd"
    lim 900 "$@" > "$CDIR/$label.out" 2> "$CDIR/$label.err" || rc=$?
    echo "$rc" > "$CDIR/$label.rc"
    rb_hash "$label-post"
    log "$NAME: $label ended $rc"
}
# skyzfsd rebase on C, with ARGS.
rb_skz() { "$SKYZFSD" rebase --dir "$VOL" --run-dir "$RUN" --discard-local "$@"; }
# The agent's rebase on C in the agent's directory AG (1 or 2), with ARGS.
rb_agent() {
    local ag=$1
    shift
    skz_plain_agent "$AGENT" "$@"
    "$AGENT" rebase --volume "$VOL" --run "$RUN" --device "$DEV" --pool "$POOL" --dir "$WORK/crebase-ag$ag" \
        --discard-local --skyzfsd "$SKYZFSD" "$@" "${SKZ_PLAIN_AGENT[@]}"
}
# LABEL COMMAND ARGS...: node B's COMMAND into DIR/r/LABEL, its status in
# LABEL.rc; any status but 0, 3, 4 and 6 is the rig's error.
rb_nb() {
    local label=$1 rc=0
    shift
    nodeb "$@" > "$CDIR/$label" 2> "$CDIR/$label.err" || rc=$?
    echo "$rc" > "$CDIR/$label.rc"
    case $rc in 0|3|4|6) ;; *) rig_error "node B $1 failed ($rc): $(tail -n 2 "$CDIR/$label.err")" ;; esac
    return "$rc"
}
# FILE -> head's commit in node B's row or act in DIR/r/FILE.
rb_head() { awk -F '\t' '$1 == "head" && $2 ~ /^[0-9a-f]{64}$/ { print $2; exit }' "$CDIR/$1"; }
# FILE -> the cut node B's row in DIR/r/FILE names, `STATE:NUMBER:GROUP`.
rb_rowcut() { awk -F '\t' '$1 == "row" && NF == 4 && $3 ~ /^[0-9]+$/ { print $2 ":" $3 ":" $4; exit }' "$CDIR/$1"; }
# LABEL [AT]: node B's commit onto head (its block at AT, 0 by default),
# guarded by the row it read (LABEL-row.txt), taken again where C cut
# between: LABEL-moved.txt and LABEL-moved.rc; a row with no cut, or one
# that moved five times, is the rig's error.
rb_move() {
    local label=$1 at=${2:-0} cut g _i rc=6
    for _i in 1 2 3 4 5; do
        rb_nb "$label-row.txt" row
        cut=$(rb_rowcut "$label-row.txt")
        [ -n "$cut" ] || rig_error "node B's row before $label names no cut: $(tr '\t\n' '  ' < "$CDIR/$label-row.txt")"
        g=${cut##*:}
        rc=0
        rb_nb "$label-moved.txt" move-head --at "$at" --group $((g + 1000)) --expect-row "$cut" || rc=$?
        [ "$rc" = 6 ] || break
    done
    echo "$rc" > "$CDIR/$label-moved.rc"
    [ "$rc" = 0 ] || rig_error "node B's commit before $label found the row moved five times"
}
# LABEL: the present map's header (cache_rebase_check.py --header) into
# DIR/r/header-LABEL.tsv.
rb_header() {
    python3 -I "$HERE/cache_rebase_check.py" --header "$VOL/present.map" "$CDIR/header-$1.tsv" \
        2> "$CDIR/header-$1.err" || true
}
# LABEL: the home image's allocated bytes, its length and the file
# system's type, into DIR/r/alloc-LABEL.tsv.
rb_alloc() {
    local f=$VOL/home.img
    printf 'fstype\t%s\nallocated\t%s\nlength\t%s\n' "$(findmnt -n -o FSTYPE --target "$VOL" 2>/dev/null)" \
        "$(stat -c '%b %B' "$f" 2>/dev/null | awk '{ print $1 * $2 }')" "$(stat -c %s "$f" 2>/dev/null)" \
        > "$CDIR/alloc-$1.tsv"
}
# The volume's files, by name, into DIR/r/files-LABEL.txt.
rb_files() { (cd "$VOL" && find . -maxdepth 1 -printf '%P\n' | LC_ALL=C sort) > "$CDIR/files-$1.txt"; }
# LABEL: the device read whole by O_DIRECT into DIR/r/LABEL.tsv
# (cache_kevict_check.py's reader), its status in LABEL.rc.
rb_read() {
    local rc=0
    lim "$RB_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$DEV" "$CDIR/$1.tsv" > /dev/null \
        2> "$CDIR/$1.err" || rc=$?
    echo "$rc" > "$CDIR/$1.rc"
}
# LABEL: node B's read of head (get) into a file of WORK, read whole by
# the same reader into DIR/r/LABEL.tsv, the file then removed.
rb_read_head() {
    local f=$WORK/crebase-head.img rc=0
    rm -f "$f"
    rb_nb "$1.get" get --ref head --out "$f" || rc=$?
    if [ "$rc" = 0 ]; then
        lim "$RB_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$f" "$CDIR/$1.tsv" --no-direct > /dev/null \
            2> "$CDIR/$1.err" || rc=$?
    fi
    echo "$rc" > "$CDIR/$1.rc"
    rm -f "$f"
}
# FILE MB: MB of random bytes written into MNT/FILE.
rb_write() { dd if=/dev/urandom of="$MNT/$1" bs=1M count="$2" status=none || rig_error "writing $1 failed"; }
# The detach of C's device, with the pool exported; its status in
# DIR/r/detach-LABEL.rc.
rb_detach() {
    local rc=0
    lim 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$CDIR/detach-$1.log" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/detach-$1.rc"
    [ "$rc" = 0 ] || [ "${2:-}" = held ] || rig_error "skyzfsd detach ($1) ended $rc: $(tail -n 2 "$CDIR/detach-$1.log")"
}
# K: the serve K, killed with -9 by the rig, its device left.
rb_kill9() {
    kill -9 "$SERVE_PID" 2>/dev/null || true
    serve_end 30 || rig_error "serve $1 did not end 30 s after SIGKILL"
}
# LABEL K: serve K is armed (--kill-at-upload swap:1) and the pool on
# it. Serve K follows a discard, so its present map is empty: the device
# is read whole first with MinIO up (LABEL-warm.tsv; the cache volume is
# unbounded, so every block stays present), then MinIO stopped, the pool
# imported, written and exported (its cuts held, so no write before the
# export reaches the hook), MinIO back; up to RB_KILL_S for serve K to
# end by its hook. LABEL-kill.tsv: its status and whether its log has the
# hook's line.
rb_swap_kill() {
    local label=$1 k=$2 _i how=hook
    rb_read "$label-warm"
    [ "$(cat "$CDIR/$label-warm.rc")" = 0 ] || rig_error "serve $k's whole read before the store went down ended $(cat "$CDIR/$label-warm.rc")"
    under_store down
    import_pool
    rb_write "$label-1" 4
    z 60 zpool sync "$POOL"
    export_pool
    under_store up
    for _i in $(seq 1 $((RB_KILL_S * 4))); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
    if kill -0 "$SERVE_PID" 2>/dev/null; then
        how=rig
        cache_verdict "${label}_killed" "serve $k had not ended at swap:1 $RB_KILL_S s on: $(tail -n 2 "$SERVE_LOG")"
        kill -9 "$SERVE_PID" 2>/dev/null || true
    fi
    serve_end 10 || rig_error "serve $k's pid went away and serve_end did not see it end"
    printf 'status\t%s\nhow\t%s\n' "$SERVE_RC" "$how" > "$CDIR/$label-kill.tsv"
    cp "$SERVE_LOG" "$CDIR/serve-$k.log"
}
# K: serve K started (cut-record.sh's serve_start), its first status kept
# as DIR/r/status-start-K.txt; a start under a hold (cache_hold not none:
# the file system under the reserve, most likely) is the rig's error, as
# the course is sized to stay clear of every hold.
rb_serve() {
    local hold
    serve_start "$1"
    cp "$RDIR/status-start-$1.txt" "$CDIR/status-start-$1.txt" 2>/dev/null || true
    hold=$(sed -n 's/^cache_hold //p' "$CDIR/status-start-$1.txt" 2>/dev/null | head -n 1)
    [ "$hold" = none ] || rig_error "serve $1 started with cache_hold ${hold:-missing}: $(grep -m 1 'reserve' "$SERVE_LOG" || tail -n 1 "$SERVE_LOG")"
}
# The two file systems, on loop devices of files under WORK, and
# anything left of an earlier run taken down first.
rb_fs_down() {
    local d l _i
    for d in "$RB_EXT4" "$RB_XFS"; do
        for _i in 1 2 3 4 5; do
            mountpoint -q "$d" 2>/dev/null || break
            umount "$d" 2>/dev/null || umount -l "$d" 2>/dev/null || true
        done
        for l in $(losetup -n -O NAME -j "$d.img" 2>/dev/null); do losetup -d "$l" 2>/dev/null || true; done
        rm -f "$d.img"
    done
}
# Each loop file system's size in MiB: the daemon's reserve (3 x
# zfs_dirty_data_max in whole 4 MiB regions, rounded up), four times the
# volume and RB_FS_MARGIN_MB; the figures in DIR/r/fs-size.tsv.
rb_fs_size() {
    local dirty reserve_mb fs_mb
    dirty=$(cat "$RB_DIRTY_PARAM" 2>/dev/null) || dirty=""
    [[ $dirty =~ ^[0-9]+$ ]] || rig_error "zfs_dirty_data_max cannot be read at $RB_DIRTY_PARAM: the loop file systems cannot be sized past the reserve"
    reserve_mb=$(( (3 * dirty + (4 << 20) - 1) / (4 << 20) ))
    reserve_mb=$((reserve_mb * 4))
    fs_mb=$((reserve_mb + 4 * VDEV_MB + RB_FS_MARGIN_MB))
    printf 'dirty_data_max\t%s\nreserve_mb\t%s\nfs_mb\t%s\n' "$dirty" "$reserve_mb" "$fs_mb" > "$CDIR/fs-size.tsv"
}
rb_fs_up() {
    local d mkfs loop fs_mb
    rb_fs_size
    fs_mb=$(sed -n 's/^fs_mb\t//p' "$CDIR/fs-size.tsv")
    rb_fs_down
    AFTER_DETACH=rb_fs_down
    for d in "$RB_EXT4" "$RB_XFS"; do
        if [ "$d" = "$RB_EXT4" ]; then mkfs=(mkfs.ext4 -q -F); else mkfs=(mkfs.xfs -q -f); fi
        truncate -s "${fs_mb}M" "$d.img"
        loop=$(losetup --find --show "$d.img") || rig_error "no loop device for $d.img"
        "${mkfs[@]}" "$loop" > /dev/null 2>&1 || rig_error "${mkfs[0]} of $loop failed"
        mkdir -p "$d"
        mount "$loop" "$d" || rig_error "mounting $loop at $d failed"
        findmnt -n -o FSTYPE,SOURCE,OPTIONS --target "$d" > "$CDIR/fs-$(basename "$d" | sed 's/^crebase-//').txt"
    done
    RB_FS_UP=1
}
# The controls' plants: for each of RB_PLANNED, `offered NAME` or
# `missing NAME` in plant.txt, from each binary's help (kept in
# help-skyzfsd.txt and help-skyzfs-agent.txt); a help that ends nonzero or
# with no usage is the rig's error, not a plant missing.
rb_plants() {
    local p bin name help rc
    for bin in skyzfsd skyzfs-agent; do
        rc=0
        if [ "$bin" = skyzfsd ]; then timeout 30 "$SKYZFSD" help > "$CDIR/help-$bin.txt" 2>&1 || rc=$?
        else timeout 30 "$CUT_AGENT" help > "$CDIR/help-$bin.txt" 2>&1 || rc=$?; fi
        if [ "$rc" != 0 ] || ! grep -q "$bin" "$CDIR/help-$bin.txt"; then
            rig_error "$bin help ended $rc, or with no usage: $(tail -n 2 "$CDIR/help-$bin.txt")"
        fi
    done
    : > "$CDIR/plant.txt"
    for p in $RB_PLANNED; do
        bin=${p%%:*}; name=${p#*:}; help=$CDIR/help-$bin.txt
        if grep -qE -- "--plant[^]]*(^|[^a-z-])${name}([^a-z-]|\$)" "$help"; then
            echo "offered $name" >> "$CDIR/plant.txt"
        else
            echo "missing $name" >> "$CDIR/plant.txt"
        fi
    done
}

# --- The cases. ---

# 0: a complete volume is refused with 2.
rb_not_cache() {
    local d=$WORK/crebase-complete v=$VOL
    rm -rf "${d:?}"
    timeout 90 "$SKYZFSD" create --dir "$d" --size $((64 << 20)) --run-dir "$RUN" > "$CDIR/complete-create.log" 2>&1 \
        || rig_error "skyzfsd create of a complete volume failed: $(tail -n 2 "$CDIR/complete-create.log")"
    VOL=$d
    rb_refuse b_not_cache rb_skz --pool-exported
    VOL=$v
    rm -rf "${d:?}"
}
# 1: C, served, its pool, the agent's two publishes, head its base; 12.
rb_begin() {
    mkdir -p "$RUN"
    VOL=$RB_EXT4/vol
    rm -rf "${VOL:?}" "$VOL.ready" "${WORK:?}/crebase-ag1" "$WORK/crebase-ag2"
    mkdir -p "$WORK/crebase-ag1" "$WORK/crebase-ag2"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 90 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" \
        > "$CDIR/create-cache.log" 2>&1 \
        || rig_error "skyzfsd create of the cache volume failed: $(tail -n 2 "$CDIR/create-cache.log")"
    # A lease long enough for MinIO's stops.
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve 1
    import_pool
    rb_write c1 16
    z 60 zpool sync "$POOL"
    # The first publish waits for its cut's commit, behind the first
    # upload after a start, which is whole: about 4 min on arm64 in run
    # 49071575213, and past 300 s on amd64.
    rb_publish 1 "$RB_PUBLISH_S"
    under_store down
    rb_publish 2 "$RB_UNDER_WAY_S"
    under_store up
    export_pool
    drain rest-1.txt idle 1
    mv "$RDIR/rest-1.txt" "$CDIR/"
    rb_nb rest-1-row.txt row
    cache_stop 1
    cp "$RDIR/serve.log" "$CDIR/serve-1.log" 2>/dev/null || true
    rb_detach 1
    rb_header rest-1
    rb_refuse b_nostop_base rb_skz --pool-exported
}
# AG LIMIT: the agent's publish in its directory AG within LIMIT s, and
# its record after.
rb_publish() {
    local rc=0
    timeout $(($2 + 300)) "$AGENT" publish --volume "$VOL" --run "$RUN" --device "$DEV" --pool "$POOL" --dir "$WORK/crebase-ag$1" \
        --limit-s "$2" > "$CDIR/ag$1-publish.out" 2> "$CDIR/ag$1-publish.err" || rc=$?
    echo "$rc" > "$CDIR/ag$1-publish.rc"
    timeout 60 "$AGENT" record --dir "$WORK/crebase-ag$1" > "$CDIR/ag$1-record.txt" 2>&1 || true
}
# A: the stop.
rb_stop() {
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve 2
    import_pool
    rb_move a
    rb_write a1 16
    z 60 zpool sync "$POOL"
    rb_wait a upload_state no_descent "$RB_WAIT_S" nudge
}
# B: the refusals, from serve 2 in the stop to its device detached.
rb_refusals() {
    local h base fd
    export_pool
    rb_read a-stop-read
    rb_status status-a-stop
    rb_refuse b_serving rb_skz --pool-exported
    rb_refuse b_agent_held rb_agent 1
    rb_refuse b_agent_under_way rb_agent 2
    import_pool
    rb_refuse b_agent_imported rb_agent 1
    export_pool
    cache_stop 2
    cp "$RDIR/serve-2.log" "$CDIR/" 2>/dev/null || true
    rb_refuse b_waiting rb_skz --pool-exported
    rb_detach 2
    # The volume's lock taken as a daemon takes it (flock on the file
    # lock), on a descriptor of this shell's opened for reading: nothing
    # of the file changes. Whether it was taken: b-lock-held.txt.
    exec {fd}< "$VOL/lock"
    if flock -x -n "$fd"; then echo held > "$CDIR/b-lock-held.txt"; else echo "not taken" > "$CDIR/b-lock-held.txt"; fi
    rb_refuse b_lock rb_skz --pool-exported
    exec {fd}<&-
    h=$(rb_head a-moved.txt)
    base=$(rb_head rest-1-row.txt)
    rb_refuse b_onto rb_skz --pool-exported --onto "$base" --yes
    rb_refuse b_dry_run rb_skz --pool-exported
    rb_nb b-dry-row.txt row
    # The row made unreadable, guarded by the row node B read.
    rb_nb b-unreadable-set.txt set-row --row hex:00ff00ff --expect-row "$(rb_rowcut b-dry-row.txt)" \
        || rig_error "node B could not make the row unreadable: $(tr '\t\n' '  ' < "$CDIR/b-unreadable-set.txt")"
    rb_refuse b_unreadable rb_skz --pool-exported --onto "$h" --yes
}
# A discard's after-part (LABEL a or b) onto H: the header, the image,
# the files; then serve K: nothing used, the device read whole against
# head, the first cut, files, the export, the drain, node B's row and
# log; serve K stopped and the header read.
rb_after() {
    local label=$1 k=$2
    rb_header "$label-after"
    rb_alloc "$label-after"
    rb_files "$label-after"
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "$k"
    cp "$CDIR/status-start-$k.txt" "$CDIR/$label-start.txt" 2>/dev/null || true
    rb_read "$label-read"
    rb_read_head "$label-head"
    import_pool
    rb_write "$label-1" 8
    z 60 zpool sync "$POOL"
    rb_wait_at_least "$label-first" uploaded 1 "$RB_WAIT_S"
    export_pool
    drain "$label-end.txt" idle 1
    mv "$RDIR/$label-end.txt" "$CDIR/"
    rb_nb "$label-end-row.txt" row
    rb_nb "$label-log.txt" log || true
    cache_stop "$k"
    cp "$SERVE_LOG" "$CDIR/serve-$k.log" 2>/dev/null || true
    rb_header "$label-end"
    rb_detach "$k"
}
# C (a): a second instance's swap, the agent's discard, serve 3.
rb_case_a() {
    local h
    h=$(rb_head a-moved.txt)
    rb_nb a-row-set.txt set-row --row "$CACHE_FOREIGN_STATE:1:$(( $(rb_rowcut a-row.txt | cut -d: -f3) + 1000 )):$h:$RB_FOREIGN_TOKEN" \
        --expect-row hex:00ff00ff \
        || rig_error "node B could not put the second instance's row: $(tr '\t\n' '  ' < "$CDIR/a-row-set.txt")"
    rb_alloc a-before
    rb_header a-before
    rb_nb a-approved-row.txt row
    rb_refuse a_rebase rb_agent 1 --onto "$h" --yes
    rb_after a 3
}
# C (b): onto XFS, head rolled back to the seed's, serve 4 stopped,
# the operator's discard, serve 5.
rb_case_b() {
    local h
    mv "$VOL" "$RB_XFS/vol" || rig_error "moving the volume onto XFS failed"
    rm -f "$VOL.ready"
    VOL=$RB_XFS/vol
    rb_nb b-snap.txt copy-ref --ref rig-base --to snap/crb-seed || rig_error "node B could not copy rig-base"
    rb_nb b-rolled.txt rollback --snapshot crb-seed || rig_error "node B's rollback to crb-seed ended $(cat "$CDIR/b-rolled.txt.rc")"
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve 4
    import_pool
    rb_write b1 16
    z 60 zpool sync "$POOL"
    export_pool
    rb_wait b-stop upload_state no_descent "$RB_WAIT_S"
    rb_read b-stop-read
    cache_stop 4
    rb_detach 4
    h=$(rb_head b-rolled.txt)
    rb_alloc b-before
    rb_header b-before
    rb_nb b-approved-row.txt row
    rb_refuse b_rebase rb_skz --pool-exported --onto "$h" --yes
    rb_after b 5
}
# C (c): approved, then head moved again: the stop at the start; the
# lease line; the discard onto head as it is.
rb_case_c() {
    rb_move c1
    rb_refuse c_rebase rb_skz --pool-exported --onto "$(rb_head c1-moved.txt)" --yes
    rb_move c2
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve 6
    rb_wait c upload_state no_descent "$RB_WAIT_S"
    rb_kill9 6
    cp "$RDIR/serve-6.log" "$CDIR/" 2>/dev/null || true
    rb_detach 6
    rb_refuse c_dry rb_skz --pool-exported
    rb_nb c-lease-row.txt row
    rb_refuse c_rebase2 rb_skz --pool-exported --onto "$(rb_head c2-moved.txt)" --yes
}
# C (e): the first commit's swap lands, its advance is lost; 12; the
# start's advance.
rb_case_e() {
    SERVE_ARGS=(--lease-ttl-s 300 --kill-at-upload swap:1)
    rb_serve 7
    rb_swap_kill e 7
    rb_detach 7
    rb_nb e-row.txt row
    rb_nb e-log.txt log || true
    rb_header e-before
    rb_refuse b_nostop_pending rb_skz --pool-exported
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve 8
    rb_wait_at_least e upload_bases_advanced 1 "$RB_WAIT_S"
    cache_stop 8
    # Serve 8 may commit cuts of its own after the advance: the base at
    # its end is node B's head then.
    rb_nb e-end-row.txt row
    cp "$RDIR/serve-8.log" "$CDIR/" 2>/dev/null || true
    rb_header e-end
    rb_detach 8
}
# C (d): as (e), then head rolled back to the approved head: head_moved.
rb_case_d() {
    rb_move d1
    rb_refuse d_rebase rb_skz --pool-exported --onto "$(rb_head d1-moved.txt)" --yes
    rb_nb d-snap.txt copy-ref --ref head --to snap/crb-d || rig_error "node B could not copy head to snap/crb-d"
    SERVE_ARGS=(--lease-ttl-s 300 --kill-at-upload swap:1)
    rb_serve 9
    rb_swap_kill d 9
    rb_detach 9
    rb_nb d-killed-row.txt row
    rb_nb d-rolled.txt rollback --snapshot crb-d || rig_error "node B's rollback to crb-d ended $(cat "$CDIR/d-rolled.txt.rc")"
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve 10
    rb_wait d-first upload_checked head_moved 20
    if [ "$(sed -n 's/^seconds\t//p' "$CDIR/d-first-wait.tsv")" = none ]; then
        # No cut held at the start: one is made.
        import_pool
        rb_write d1 4
        z 60 zpool sync "$POOL"
        export_pool
    fi
    rb_wait d upload_checked head_moved "$RB_WAIT_S"
    sleep 20
    rb_status d-end-status
    rb_nb d-row-after.txt row
}
# B (end): the pool under another name over a deleted device.
rb_end() {
    local st _i
    mkdir -p "$WORK/crebase-alt"
    z 120 zpool import -d "$DEV" -o cachefile=none -R "$WORK/crebase-alt" "$POOL" "$RB_ALT_POOL"
    # From here the pool may not be exported: the cleanup leaves it.
    POOL_LOST=1
    cache_stop 10
    cp "$RDIR/serve-10.log" "$CDIR/" 2>/dev/null || true
    rb_detach 10 held
    DAEMON_GONE=1
    lim 30 zpool list -H -o name,guid > "$CDIR/z-list.txt" 2>&1 || echo "rc $?" >> "$CDIR/z-list.txt"
    lim 30 zpool status -P "$RB_ALT_POOL" > "$CDIR/z-status-P.txt" 2>&1 || echo "rc $?" >> "$CDIR/z-status-P.txt"
    lim 30 zpool status -P -g "$RB_ALT_POOL" > "$CDIR/z-status-Pg.txt" 2>&1 || echo "rc $?" >> "$CDIR/z-status-Pg.txt"
    rb_refuse b_deleted rb_skz --pool-exported
    rb_refuse b_no_flag "$SKYZFSD" rebase --dir "$VOL" --run-dir "$RUN" --discard-local
    rb_refuse b_agent_guid rb_agent 1
    # Writes and a reopen until the pool is suspended: the kstat, read
    # with no pool command.
    lim 30 dd if=/dev/urandom of="$WORK/crebase-alt$MNT/rb-suspend" bs=1M count=8 conv=fsync > "$CDIR/z-write.txt" 2>&1 \
        || echo "rc $?" >> "$CDIR/z-write.txt"
    lim 30 zpool reopen "$RB_ALT_POOL" > "$CDIR/z-reopen.txt" 2>&1 || echo "rc $?" >> "$CDIR/z-reopen.txt"
    st=""
    for _i in $(seq 1 60); do
        st=$(lim 5 cat "/proc/spl/kstat/zfs/$RB_ALT_POOL/state" 2>/dev/null) || st=""
        [ "$st" = SUSPENDED ] && break
        sleep 0.5
    done
    printf '%s\n' "${st:-none}" > "$CDIR/z-state.txt"
    rb_refuse b_agent_suspended rb_agent 1
}
# D: a kill at each step of the discard.

# LABEL: the ublk devices, by name, into DIR/r/LABEL.txt.
rb_devices() { (find /dev -maxdepth 1 -name 'ublk[bc]*' -printf '%f\n' 2>/dev/null | LC_ALL=C sort) > "$CDIR/$1.txt"; }
# LABEL: a start of C as serve_start makes one (its request log in
# DIR/r/LABEL-requests.tsv), in the foreground, which must refuse with 13
# before it writes anything; the devices before and after it
# (LABEL-dev-pre.txt, LABEL-dev-post.txt). A start that serves instead is
# killed with -9 after RB_REFUSED_S.
rb_start_refused() {
    local label=$1 rc=0 hold=()
    [ "$HOLD" != 1 ] || hold=(--hold-cuts)
    rb_devices "$label-dev-pre"
    timeout -s KILL "$RB_REFUSED_S" "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" "${hold[@]}" "${SERVE_ARGS[@]}" \
        --request-log "$CDIR/$label-requests.tsv" || rc=$?
    rb_devices "$label-dev-post"
    return "$rc"
}
# LABEL: the start LABEL, a refusal (rb_refuse); one that did not refuse
# with 13 has its device, if it left one, detached, so that the course
# goes on (the check fails the start).
rb_start_13() {
    rb_refuse "$1" rb_start_refused "$1"
    [ "$(cat "$CDIR/$1.rc")" = 13 ] || rb_detach "$1" held
}
# P K: C in the stop for the kill at P: node B's commit onto head
# (dk_P-moved.txt), serve K, the device read whole (dk_P-warm.tsv: every
# block present, the image allocated; for RB_START_AFTER, the device as
# the stop serves it), serve K stopped, its device detached; the header
# with its slots, the image's allocated size and node B's row, the one
# the rebase approves (dk_P-approved-row.txt), before the kill.
rb_kill_ready() {
    local l=dk_$1 at=0
    [ "$1" != "$RB_START_AFTER" ] || at=$RB_START_AT
    rb_move "$l" "$at"
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "$2"
    rb_read "$l-warm"
    [ "$(cat "$CDIR/$l-warm.rc")" = 0 ] || rig_error "serve $2's whole read before the kill at $1 ended $(cat "$CDIR/$l-warm.rc")"
    cache_stop "$2"
    cp "$SERVE_LOG" "$CDIR/serve-$2.log" 2>/dev/null || true
    rb_detach "$2"
    rb_header "$l-pre"
    rb_alloc "$l-pre"
    rb_nb "$l-approved-row.txt" row
}
# P: the kill at P (dk_P_kill), then what it left (header-dk_P-kill.tsv,
# alloc-dk_P-kill.tsv); before R6, a start (dk_P_start, 13), at begun a
# start with the record set aside (dk_begun_header, 13 by the header
# alone; dk_begun_header-aside.txt), another --onto (dk_P_onto, 2: the
# base before node B's commit), the re-run (dk_P_rerun) and what it left
# (header-dk_P-end.tsv, alloc-dk_P-end.tsv, files-dk_P-end.txt); then the
# rebase run again after the complete one (dk_P_again, 12).
rb_kill_at() {
    local p=$1 l=dk_$1 h base aside=$WORK/crebase-record.aside
    h=$(rb_head "$l-moved.txt")
    base=$(rb_head "$l-row.txt")
    rb_refuse "${l}_kill" rb_skz --pool-exported --onto "$h" --yes --kill-at-rebase "$p"
    rb_header "$l-kill"
    rb_alloc "$l-kill"
    if [ "$p" != removed ]; then
        rb_start_13 "${l}_start"
        if [ "$p" = begun ]; then
            rm -f "$aside"
            if mv "$VOL/rebase.record" "$aside" 2>/dev/null; then
                echo moved > "$CDIR/dk_begun_header-aside.txt"
                rb_start_13 dk_begun_header
                mv "$aside" "$VOL/rebase.record" || rig_error "the record set aside could not be put back"
            else
                echo "no record" > "$CDIR/dk_begun_header-aside.txt"
            fi
        fi
        rb_refuse "${l}_onto" rb_skz --pool-exported --onto "$base" --yes
        rb_refuse "${l}_rerun" rb_skz --pool-exported --onto "$h" --yes
        rb_header "$l-end"
        rb_alloc "$l-end"
        rb_files "$l-end"
    fi
    rb_refuse "${l}_again" rb_skz --pool-exported --onto "$h" --yes
}
# D: each point in turn, each on C in the stop again (serves 11 to 17);
# after RB_START_AFTER's re-run, serve 20 as a discard's after-part
# (rb_after dk), where that re-run ended 0.
rb_case_kills() {
    local p k=10
    for p in $RB_KILLS; do
        k=$((k + 1))
        rb_kill_ready "$p" "$k"
        rb_kill_at "$p"
        if [ "$p" = "$RB_START_AFTER" ] && [ "$(cat "$CDIR/dk_${p}_rerun.rc")" = 0 ]; then
            rb_after dk 20
        fi
    done
}
# MESSAGE: the rig failed in a case (cut-record.sh's ON_RIG_ERROR): the
# message in DIR/r/rig-error.txt, and the check judges what was done, so
# that each case not reached reads ERROR and each verdict found so far is
# kept; the recording ends 1 where the check found one, else 2.
rb_judged() {
    local rc=0
    printf '%s\n' "$1" > "$CDIR/rig-error.txt"
    [ "$CHECK" != none ] || return 2
    # shellcheck disable=SC2086 # CHECK is a command line
    $CHECK "$NAME" "$RDIR" - - $((VDEV_MB << 20)) || rc=$?
    printf '%s\tchecked\texit %s\n' "$NAME" "$rc" >> "$OUT/recordings.tsv"
    [ "$rc" = 1 ] && return 1
    return 2
}
rb_course() {
    local kind
    CDIR=$RDIR/r
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=rb_judged
    kind=$(rb_kind "$1") || rig_error "no course $1"
    echo "$kind" > "$CDIR/kind.txt"
    rb_plants
    if [ "$kind" = planted ]; then
        # begin() left the seed's volume served: end() stops it, and the
        # check says what plant.txt holds.
        log "$NAME: the controls run nothing here: $(tr '\n' ' ' < "$CDIR/plant.txt")"
        return 0
    fi
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    rb_fs_up
    rb_not_cache
    cache_seed
    rb_begin
    rb_stop
    rb_refusals
    rb_case_a
    rb_case_b
    rb_case_c
    rb_case_e
    rb_case_kills
    rb_case_d
    rb_end
}
rec_crebase() { rb_course crebase; }
rec_crebasec() { rb_course crebasec; }
