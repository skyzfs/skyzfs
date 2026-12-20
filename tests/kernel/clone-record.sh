# shellcheck shell=bash
# The clone courses (M3.2, design §5.4; the M3 notes' N2 list for the
# node B rig): `skyzfsd clone` makes a volume in object storage a clone
# of a published snapshot and a cache volume of it on this node; the
# real daemon serves it and uploads its own cuts. clone_check.py (called
# by cache_check.py, the cache rig's CUT_CHECK) then judges the files
# each course left and imports the clone's head on node B, which has
# only the bucket. Sourced by cut-record.sh after cache-record.sh, whose
# helpers it uses; a course is called by name (rec_clplain ...).
#
# The seed (every course): the volume cut-NAME that begin_daemon made
# (complete, uploading) takes a pool and two rounds of files, and the
# snapshot ct is published through the daemon's channel
# (publish_agent.py's flow, which writes the manifest of ct's files and
# their SHA-256); one more round moves head past ct. clrefuse publishes
# ct2 too, and ct0 with an empty manifest. The pool is exported, the
# seed's serve stopped (exit 0, the lease let go) and its device
# detached.
#
# clplain:
# 1. A cache volume of cut-NAME's head (`create --cache-of-head`, the
#    control) and the clone clone-NAME of ct (`clone --manifest-out`)
#    are made; node B keeps the clone's first commit as rig-first.
# 2. Object storage is taken down (CUT_S3_DOWN). The control is served:
#    its labels are absent, so its start needs the store (it says the
#    rings could not be read, or does not come ready in CLONE_WAIT_S).
#    It is stopped and detached. The clone is served (serve 1): its
#    labels are present, so it must come ready with no such line. The
#    store comes back (CUT_S3_UP).
# 3. The pool is imported through the clone and ct's files are read
#    (every block absent but the labels: each read is a fetch). The
#    clone writes over one of ct's files, adds a round, takes the
#    snapshot clend and its files' digests, exports, drains.
# 4. Serve 1 stops (exit 0), the same clone command is run again into
#    another directory (refused: the clone has been served), serve 2
#    starts and `skyzfsd volume` says its base. end() stops serve 2.
#
# clkill: with the daemon's `clone --kill-at STEP` (CLONE_STEPS; a
# test-hooks build that has it), for each STEP a clone of its own is
# killed at STEP; node B's facts of it are taken then (STEP-kill), with
# what its directory holds and its own --manifest-out; the same command
# is run again, node B's facts taken again (STEP) and ct's files read
# through it (a read-only import); at record, the same command a third
# time (record-again), which must find its volume on this node. Without
# the hook, only the plain rerun below, and the check says FAILED for
# the kills: every build the rig makes has the test hooks.
# Always: a clone made into one directory, that directory removed (it
# was never served), and the same command run into another: the clone
# is found as it was left and made again on this node.
#
# clrefuse: what clone must refuse, each leaving nothing in its
# directory and no pin: a name that is another volume's (made by create
# with its place), the source's own name, a snapshot not published, a
# name that is a clone of another snapshot (ct2 after ct), a manifest of
# another length and one of the same length and another hash (node B
# puts the spoiled bytes in place of the published manifest); then the
# published manifest put back and a clone of it made (the control: the
# refusals were the manifest's), and ct0 (an empty manifest) refused
# without --without-manifest (as clr-e0) and made with it (as clr-e).
# Then what clone must refuse before it places anything (M3.2f), each
# leaving the directory as it was, no pin and nothing of the clone in
# object storage: a directory of another clone, one `skyzfsd create`
# made, one with a stray file, and one on a ZFS dataset with 128K
# records (a write unit is at most 64 KiB); the last command into a
# good directory then makes its clone (`made`, not found).
#
# Its files are in DIR/k:
# - clone-LABEL.{args,out,err,rc,dir}: each clone run, and what its
#   directory held after it (`absent` where there was none);
#   clone-LABEL.before: what it held before, for the refusals of what a
#   directory holds; wunit-bsize.txt: the block the ZFS dataset's
#   statfs gives; help.txt: the help, where it has no clone block;
#   remote-dremote.{before,after}: manback's file `remote` around the
#   run dremote (`absent` after where it is gone);
# - record-LABEL.txt: the file `clone` its directory held after a run;
#   record-LABEL.before: the one it held before a refusal (dother,
#   dremote, dnoplace), absent where it held none;
# - of-LABEL.txt, log-LABEL.txt(.rc), pins-LABEL.txt: node B's clone-of
#   and log of the clone, and the pins of snap/ct, after it (dremote-0:
#   before the run dremote); of-dremote-ep.txt and .rc: clone-of of
#   manback's clone through the other name of the endpoint, before it;
#   of-source.txt: clone-of of cut-NAME (its id);
# - snaprow-ct.txt, manifest-ct.bucket: node B's snap-row of ct and the
#   manifest it read; seed-row.txt; source-row-end.txt;
# - man-LABEL.out: --manifest-out of a clone run;
# - start-ctl.txt, start-1.txt: how the control's and the clone's
#   starts with the store down went (ready, rings, none, ended);
# - read-LABEL.sha256 (.err): ct's files read through a clone;
# - first-ref.txt (copy-ref of the clone's first commit), wrote.txt
#   (the file of ct the clone wrote over), clend.sha256,
#   end-status.txt, end-row.txt, volume-2.txt; the clone's log and
#   pins at the end are of-end, log-end and pins-end;
# - kill-hook.txt: yes or no (clkill); clone-cmd.txt: yes or no;
#   clone-usage.txt: the help's clone block; may-wait.txt: yes where
#   CUT_CLONE_MAY_WAIT=1 (a daemon built from daemon_ref, which may
#   be older than clone), else no;
# - verdicts.tsv: what the daemon did wrong in a step (PIN, text).
#
# The names this file uses that cut-record.sh and cache-record.sh set
# are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329
# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"
CLONE_T=ct
CLONE_T2=ct2
CLONE_T0=ct0
# The points of `clone --kill-at`, in the order clone reaches them.
CLONE_STEPS="pin superblock clone-base commit head manifest record volume"
# How long a start with the store down has to come ready.
CLONE_WAIT_S=${CLONE_WAIT_S:-60}
# The line a start says when it could not read some of the labels' rings
# (skyzfsd's rings_unread_said).
CLONE_RINGS_LINE="of the labels' 4 uberblock rings"
for r in $RECS; do
    [[ " $CLONE_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    if [ "$r" = clplain ] && { [ -z "$S3_DOWN" ] || [ -z "$S3_UP" ]; }; then
        echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64
    fi
done

# The usage of skyzfsd's clone command, or nothing where it has none:
# every clone block of the help, its usage and, in a test-hooks build,
# its line in the list of test hooks that follows (#210), each up to the
# next command or a blank line.
clone_usage() {
    timeout 30 "$SKYZFSD" help 2>&1 | clone_block
}
# The help on stdin -> its clone block alone.
clone_block() {
    awk '/^  skyzfsd / { on = /^  skyzfsd clone / } /^$/ { on = 0 } on { print }'
}
# LABEL VOLUME DIR [OPTION...]: skyzfsd clone of CLONE_SNAP (ct unless
# set) of cut-NAME as VOLUME into DIR; what it said and what DIR holds.
clone_run() {
    local label=$1 vol=$2 dir=$3 rc=0
    shift 3
    printf '%s\n' "$vol" "$dir" "${CLONE_SNAP:-$CLONE_T}" "$*" > "$CDIR/clone-$label.args"
    timeout 180 "$SKYZFSD" clone --dir "$dir" --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "$vol" \
        --from "cut-$NAME" --snapshot "${CLONE_SNAP:-$CLONE_T}" --run-dir "$RUN" "$@" \
        > "$CDIR/clone-$label.out" 2> "$CDIR/clone-$label.err" || rc=$?
    echo "$rc" > "$CDIR/clone-$label.rc"
    if [ -e "$dir" ]; then ls -A "$dir" > "$CDIR/clone-$label.dir"; else echo absent > "$CDIR/clone-$label.dir"; fi
    [ ! -f "$dir/clone" ] || cp "$dir/clone" "$CDIR/record-$label.txt"
    log "$NAME: clone $label ($vol) ended $rc: $(tail -n 1 "$CDIR/clone-$label.out" "$CDIR/clone-$label.err" | tr '\n' ' ')"
}
# LABEL VOLUME DIR: a clone that must be refused for what DIR holds or
# for DIR's file system, before anything is placed (M3.2f, the lead's
# rule): DIR's listing before it (clone-LABEL.before), the run, and
# node B's facts of VOLUME at once, before any later clone of the name.
clone_refused_here() {
    if [ -e "$3" ]; then ls -A "$3" > "$CDIR/clone-$1.before"; else echo absent > "$CDIR/clone-$1.before"; fi
    # A record the directory held must be there after, byte for byte
    # (#225's review): clone_run copies what is left to record-LABEL.txt.
    rm -f "$CDIR/record-$1.before"
    [ ! -f "$3/clone" ] || cp "$3/clone" "$CDIR/record-$1.before"
    clone_run "$1" "$2" "$3"
    clone_facts "$1" "$2"
}
# ENDPOINT: the same store under another name, for dremote (#225's
# review, S1; Astra on a2bea50): 127.0.0.1 as localhost, localhost as
# 127.0.0.1, any other host as its first IPv4 address; nothing where
# there is no other name (no scheme, or a host that is its own address).
clone_other_endpoint() {
    local e=$1 scheme rest host ip
    [[ $e == *://* ]] || return 0
    scheme=${e%%://*}; rest=${e#*://}; host=${rest%%[:/]*}; rest=${rest#"$host"}
    case $host in
    127.0.0.1) echo "$scheme://localhost$rest" ;;
    localhost) echo "$scheme://127.0.0.1$rest" ;;
    *)
        ip=$(getent ahostsv4 "$host" 2>/dev/null | awk 'NR == 1 { print $1 }') || true
        [ -z "$ip" ] || [ "$ip" = "$host" ] || echo "$scheme://$ip$rest"
        ;;
    esac
}
# VOLUME RECORD DIR: DIR made anew holding RECORD, a clone's file
# `clone`, with its volume and volume-id lines changed to VOLUME's.
clone_noplace_record() {
    local id
    # A node B that fails reaches the message below too (#225's review, S5).
    id=$(nodeb clone-of --volume "$1" 2> "$CDIR/noplace-id.err" | awk -F '\t' '$1 == "volume" { print $2 }') || true
    [[ "$id" =~ ^[0-9A-HJKMNP-TV-Z]{26}$ ]] || rig_error "node B gave no volume id of $1: $id $(tail -n 2 "$CDIR/noplace-id.err")"
    rm -rf "$3"
    mkdir -p "$3"
    sed -e "s/^volume .*/volume $1/" -e "s/^volume-id .*/volume-id $id/" "$2" > "$3/clone" \
        || rig_error "writing the record of $1 failed"
    if ! grep -qx "volume $1" "$3/clone" || ! grep -qx "volume-id $id" "$3/clone"; then
        rig_error "the record written for $1 does not name it"
    fi
}
# A pool of its own on a file, with one dataset mounted at WUNIT_MNT
# whose recordsize is 128K: ZFS gives the recordsize as the file
# system's block (statfs f_bsize), and a write unit is at most 64 KiB
# (#219's review, N9). What statfs says is kept in wunit-bsize.txt.
WUNIT_POOL=skzwu WUNIT_UP=""
clone_wunit_pool() {
    WUNIT_MNT=$WORK/k-wu-mnt
    rm -f "$WORK/k-wu.img"
    truncate -s 128M "$WORK/k-wu.img"
    z 120 zpool create -f -o cachefile=none -O mountpoint="$WUNIT_MNT" -O recordsize=128K "$WUNIT_POOL" \
        "$WORK/k-wu.img"
    WUNIT_UP=1
    stat -f -c %s "$WUNIT_MNT" > "$CDIR/wunit-bsize.txt" || rig_error "statfs of $WUNIT_MNT failed"
}
# LABEL VOLUME: node B's clone-of and log of VOLUME, and the pins of
# snap/CLONE_SNAP of cut-NAME.
clone_facts() {
    local rc=0
    nodeb clone-of --volume "$2" > "$CDIR/of-$1.txt" 2>&1 \
        || rig_error "node B's clone-of $2 failed: $(tail -n 2 "$CDIR/of-$1.txt")"
    nodeb log --volume "$2" > "$CDIR/log-$1.txt" 2> "$CDIR/log-$1.err" || rc=$?
    [ "$rc" = 0 ] || [ "$rc" = 4 ] || rig_error "node B's log of $2 failed ($rc): $(tail -n 2 "$CDIR/log-$1.err")"
    echo "$rc" > "$CDIR/log-$1.rc"
    nodeb pins --ref "snap/${CLONE_SNAP:-$CLONE_T}" > "$CDIR/pins-$1.txt" 2>&1 \
        || rig_error "node B's pins failed: $(tail -n 2 "$CDIR/pins-$1.txt")"
}
# The files of ct in the pool imported, with their SHA-256, into
# DIR/k/read-LABEL.sha256; a read that fails leaves its error beside it.
clone_read_ct() {
    (cd "$MNT/.zfs/snapshot/$CLONE_T" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/read-$1.sha256" 2> "$CDIR/read-$1.err" || true
}
# DIR LABEL [keep]: serve the clone in DIR (VOL becomes DIR), import its
# pool read-only and read ct's files; then stop the serve and detach,
# unless keep (the course's last serve, which end() stops).
clone_read() {
    VOL=$1
    SERVE_ARGS=()
    serve_start "$2"
    import_pool -o readonly=on
    clone_read_ct "$2"
    export_pool
    [ "${3:-}" = keep ] && return 0
    cache_stop "$2"
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$CDIR/detach-$2.log" 2>&1 \
        || rig_error "skyzfsd detach of $2 failed: $(tail -n 2 "$CDIR/detach-$2.log")"
}
# K: a serve of VOL started while object storage is down, for up to
# CLONE_WAIT_S: DIR/k/start-K.txt says `rings` where it said that it could
# not read the labels' rings, else `ready` where it came ready, `ended`
# where it ended first, `none` where none of these came. SERVE_PID and DEV
# are set; the serve is left running unless it ended.
clone_start_down() {
    local k=$1 _i how=none
    SERVE_LOG=$RDIR/serve-$k.log
    : > "$VOL.ready"; : > "$SERVE_LOG"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" --request-log "$RDIR/requests-$k.tsv" > "$VOL.ready" 2> "$SERVE_LOG" &
    SERVE_PID=$!; DEV=""
    for _i in $(seq 1 $((CLONE_WAIT_S * 4))); do
        DEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$VOL.ready" | head -n 1)
        if grep -qF "$CLONE_RINGS_LINE" "$SERVE_LOG"; then how=rings; break; fi
        if [ -n "$DEV" ]; then
            # The line comes before ready if at all; a second more for a
            # log written out of order.
            sleep 1
            if grep -qF "$CLONE_RINGS_LINE" "$SERVE_LOG"; then how=rings; else how=ready; fi
            break
        fi
        kill -0 "$SERVE_PID" 2>/dev/null || { how=ended; break; }
        sleep 0.25
    done
    if [ "$how" = ended ]; then serve_end 5 || true; fi
    echo "$how" > "$CDIR/start-$k.txt"
    log "$NAME: start $k with the store down: $how"
}
# K: end the serve of a start with the store down, whatever its state,
# and detach its device.
clone_stop_down() {
    if [ -n "$SERVE_PID" ]; then
        kill -TERM "$SERVE_PID" 2>/dev/null || true
        serve_end 30 || { kill -9 "$SERVE_PID" 2>/dev/null; serve_end 10 || true; }
        SERVE_PID=""
    fi
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$CDIR/detach-$1.log" 2>&1 || true
}
# A publish of T with an empty manifest, through the daemon's channel
# (as panew asks one): the cuts read now, T taken and held, its group.
clone_publish_empty() {
    local t=$1 out rc=0 a s c g
    out=$(pagent ask cuts 2>> "$RDIR/agent.err") || rc=$?
    [ "$rc" = 0 ] || rig_error "the agent's cuts before $t ended $rc: $out"
    a=$(sed -n 's/.* attachment=\([0-9a-f]*\) .*/\1/p' <<< "$out")
    s=$(sed -n 's/.* state=\([0-9a-f]*\) .*/\1/p' <<< "$out")
    c=$(sed -n 's/.* count=\([0-9]*\) .*/\1/p' <<< "$out")
    if [ -z "$a" ] || [ -z "$s" ] || [ -z "$c" ]; then rig_error "a cuts answer the rig cannot read: $out"; fi
    z 60 zfs snapshot "$POOL@$t"
    z 60 zfs hold skyzfs-publish "$POOL@$t"
    g=$(zfs get -Hp -o value createtxg "$POOL@$t")
    : > "$RDIR/manifest-$t"
    pask "$t" publish "$t" "$a" "$s" "$c" "$g" "$RDIR/manifest-$t"
    pwait "$t-end" "$t" 300 sync
}
# LABEL: the end the agent's publish LABEL had (ends.tsv), which must be
# done: the publish is the publish rig's to judge, not this course's.
clone_published() {
    local e
    e=$(awk -F '\t' -v l="$1" '$1 == l { v = $2 } END { print v }' "$RDIR/ends.tsv")
    [[ $e == done* ]] || rig_error "the publish $1 ended '$e', not done"
}
# The seed; with `refuse`, ct2 and ct0 published too.
clone_seed() {
    create_pool
    load 2
    pflow "$CLONE_T" "$CLONE_T" --sync --limit-s 300
    clone_published "$CLONE_T"
    if [ "${1:-}" = refuse ]; then
        load 1
        pflow "$CLONE_T2" "$CLONE_T2" --sync --limit-s 300
        clone_published "$CLONE_T2"
        clone_publish_empty "$CLONE_T0"
        clone_published "$CLONE_T0-end"
    fi
    load 1
    export_pool
    end_row
    cp "$RDIR/end-row.txt" "$CDIR/seed-row.txt"
    watcher_stop
    nodeb snap-row --snapshot "$CLONE_T" --out "$CDIR/manifest-ct.bucket" > "$CDIR/snaprow-ct.txt" 2>&1 \
        || rig_error "node B's snap-row of $CLONE_T failed: $(tail -n 2 "$CDIR/snaprow-ct.txt")"
    nodeb clone-of > "$CDIR/of-source.txt" 2>&1 || rig_error "node B's clone-of of the seed failed: $(tail -n 2 "$CDIR/of-source.txt")"
    cp "$RDIR/manifest-$CLONE_T" "$CDIR/manifest-ct.published"
    cache_stop seed
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$CDIR/detach-seed.log" 2>&1 \
        || rig_error "skyzfsd detach of the seed failed: $(tail -n 2 "$CDIR/detach-seed.log")"
    rm -rf "${VOL:?}" "$VOL.ready"
    mv "$RDIR/requests.tsv" "$CDIR/seed-requests.tsv"
    mv "$RDIR/instances.tsv" "$CDIR/seed-instances.tsv"
    mv "$RDIR/serve.log" "$CDIR/seed-serve.log"
}
# The start of every course: its directory, its hooks, and whether the
# daemon has the clone command; 1 where it has none (the course then
# leaves the seed's serve as begin_daemon made it, for end()).
clone_begin() {
    CDIR=$RDIR/k
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    if [ "${CUT_CLONE_MAY_WAIT:-0}" = 1 ]; then echo yes > "$CDIR/may-wait.txt"; else echo no > "$CDIR/may-wait.txt"; fi
    # The help is asked once, and its status judged before its words: a
    # help that ends nonzero is the rig's error even when it printed a
    # clone block (#225's review). No clone block waits only where the
    # help names no clone command at all; one that names a clone the rig
    # cannot read is the rig's error too (the next look at #219, S3).
    local rc=0
    timeout 30 "$SKYZFSD" help > "$CDIR/help.txt" 2>&1 || rc=$?
    if [ "$rc" != 0 ] || ! grep -q 'skyzfsd' "$CDIR/help.txt"; then
        rig_error "skyzfsd help ended $rc, or with no usage: $(tail -n 2 "$CDIR/help.txt")"
    fi
    clone_block < "$CDIR/help.txt" > "$CDIR/clone-usage.txt"
    if [ -s "$CDIR/clone-usage.txt" ]; then echo yes > "$CDIR/clone-cmd.txt"; return 0; fi
    if grep -qE 'skyzfsd[[:space:]]+clone([[:space:]]|$)' "$CDIR/help.txt"; then
        rig_error "skyzfsd's help names a clone command, but not in a block the rig can read: $(grep -m 1 -E 'skyzfsd[[:space:]]+clone' "$CDIR/help.txt")"
    fi
    echo no > "$CDIR/clone-cmd.txt"
    log "$NAME: this skyzfsd has no clone command; the course waits for one"
    return 1
}
rec_clplain() {
    local ctl=$WORK/k-ctl dir=$WORK/k-plain f
    clone_begin || return 0
    clone_seed
    rm -rf "${ctl:?}" "${dir:?}" "$WORK/k-served"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 90 "$SKYZFSD" create --dir "$ctl" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" \
        > "$CDIR/create-ctl.log" 2>&1 \
        || rig_error "skyzfsd create of the control's cache volume failed: $(tail -n 2 "$CDIR/create-ctl.log")"
    clone_run plain "clone-$NAME" "$dir" --manifest-out "$CDIR/man-plain.out"
    if [ "$(cat "$CDIR/clone-plain.rc")" != 0 ]; then
        cache_verdict clone_made "the clone ended $(cat "$CDIR/clone-plain.rc"): $(tail -n 2 "$CDIR/clone-plain.err")"
        rig_error "the clone failed, and the course needs one"
    fi
    clone_facts plain "clone-$NAME"
    nodeb copy-ref --volume "clone-$NAME" --ref head --to rig-first > "$CDIR/first-ref.txt" 2>&1 \
        || rig_error "node B could not copy the clone's head to rig-first: $(tail -n 2 "$CDIR/first-ref.txt")"
    freeze
    VOL=$ctl
    clone_start_down ctl
    clone_stop_down ctl
    rm -rf "${ctl:?}" "$ctl.ready"
    VOL=$dir
    clone_start_down 1
    thaw
    [ "$(cat "$CDIR/start-1.txt")" != ended ] || rig_error "serve 1 of the clone ended at its start: $(tail -n 2 "$SERVE_LOG")"
    if [ -z "$DEV" ]; then
        # Not ready with the store down: the store is back now.
        for _ in $(seq 1 240); do
            DEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$VOL.ready" | head -n 1)
            [ -z "$DEV" ] || break
            sleep 0.25
        done
        [ -n "$DEV" ] || rig_error "serve 1 of the clone was not ready 60 s after the store came back"
    fi
    import_pool
    clone_read_ct plain
    f=$(head -n 1 "$CDIR/manifest-ct.published" | awk '{ print $2 }')
    [ -n "$f" ] || rig_error "ct's manifest names no file"
    echo "$f" > "$CDIR/wrote.txt"
    dd if=/dev/urandom of="$MNT/$f" bs=64K count=16 status=none
    load 1
    z 60 zfs snapshot "$POOL@clend"
    (cd "$MNT/.zfs/snapshot/clend" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/clend.sha256" || rig_error "reading clend's files failed"
    export_pool
    drain end-drain.txt idle 1
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
    nodeb row --volume "clone-$NAME" > "$CDIR/end-row.txt" 2>&1 || rig_error "node B's row of the clone failed"
    clone_facts end "clone-$NAME"
    cache_stop 1
    clone_run served "clone-$NAME" "$WORK/k-served"
    rm -rf "$WORK/k-served"
    serve_start 2
    cache_volume 2
    nbrow source-row-end.txt
    mv "$RDIR/source-row-end.txt" "$CDIR/"
}
rec_clkill() {
    local s v d last=""
    clone_begin || return 0
    clone_seed
    rm -rf "$WORK/k-again-1" "$WORK/k-again-2"
    clone_run again-1 "clk-again-$NAME" "$WORK/k-again-1" --manifest-out "$CDIR/man-again-1.out"
    rm -rf "$WORK/k-again-1"
    clone_run again "clk-again-$NAME" "$WORK/k-again-2" --manifest-out "$CDIR/man-again.out"
    clone_facts again "clk-again-$NAME"
    if grep -qE -- '--kill-at( |$)' "$CDIR/clone-usage.txt"; then
        echo yes > "$CDIR/kill-hook.txt"
        [ "$(cat "$CDIR/clone-again.rc")" != 0 ] || clone_read "$WORK/k-again-2" again
        for s in $CLONE_STEPS; do
            v=clk-$s-$NAME; d=$WORK/k-$s
            rm -rf "${d:?}"
            clone_run "$s-kill" "$v" "$d" --kill-at "$s" --manifest-out "$CDIR/man-$s-kill.out"
            clone_facts "$s-kill" "$v"
            clone_run "$s" "$v" "$d" --manifest-out "$CDIR/man-$s.out"
            clone_facts "$s" "$v"
            # At record the re-run makes the volume under the record's
            # identity; a third run must find it on this node, which the
            # daemon judges from the volume file's id (#225's review, S4).
            [ "$s" != record ] || [ "$(cat "$CDIR/clone-$s.rc")" != 0 ] || clone_run "$s-again" "$v" "$d"
            if [ "$(cat "$CDIR/clone-$s.rc")" = 0 ]; then
                [ -z "$last" ] || { clone_read "$WORK/k-$last" "$last"; rm -rf "$WORK/k-$last"; }
                last=$s
            fi
        done
        # The last clone made is served to the end (end() stops it); none
        # made: the again clone.
        if [ -n "$last" ]; then clone_read "$WORK/k-$last" "$last" keep; else clone_read "$WORK/k-again-2" again2 keep; fi
    else
        echo no > "$CDIR/kill-hook.txt"
        if [ "$(cat "$CDIR/clone-again.rc")" != 0 ]; then
            cache_verdict again_found "the clone again ended $(cat "$CDIR/clone-again.rc"): $(tail -n 2 "$CDIR/clone-again.err")"
            rig_error "the clone again failed, and the course needs one"
        fi
        clone_read "$WORK/k-again-2" again keep
    fi
}
rec_clrefuse() {
    local good ep ep_rc
    clone_begin || return 0
    good=$CDIR/manifest-ct.bucket
    clone_seed refuse
    rm -rf "$WORK"/k-r-*
    skz_plain_create "$SKYZFSD"
    timeout 90 "$SKYZFSD" create --dir "$WORK/k-r-oth" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "oth-$NAME" "${SKZ_PLAIN_CREATE[@]}" > "$CDIR/create-other.log" 2>&1 \
        || rig_error "skyzfsd create of another volume failed: $(tail -n 2 "$CDIR/create-other.log")"
    rm -rf "$WORK/k-r-oth"
    clone_run other "oth-$NAME" "$WORK/k-r-other"
    clone_run self "cut-$NAME" "$WORK/k-r-self"
    CLONE_SNAP=nosuch clone_run nosnap "clr-ns-$NAME" "$WORK/k-r-ns"
    clone_run first "clr-a-$NAME" "$WORK/k-r-a"
    rm -rf "$WORK/k-r-a"
    CLONE_SNAP=$CLONE_T2 clone_run othersnap "clr-a-$NAME" "$WORK/k-r-a2"
    { cat "$good"; printf 'x'; } > "$CDIR/manifest-long"
    python3 -I -c 'import sys; b = bytearray(open(sys.argv[1], "rb").read()); b[0] ^= 1; open(sys.argv[2], "wb").write(b)' \
        "$good" "$CDIR/manifest-flip" || rig_error "spoiling ct's manifest failed"
    nodeb put-manifest --snapshot "$CLONE_T" --file "$CDIR/manifest-long" > "$CDIR/put-long.txt" 2>&1 \
        || rig_error "node B's put-manifest failed: $(tail -n 2 "$CDIR/put-long.txt")"
    clone_run manlen "clr-ml-$NAME" "$WORK/k-r-ml"
    nodeb put-manifest --snapshot "$CLONE_T" --file "$CDIR/manifest-flip" > "$CDIR/put-flip.txt" 2>&1 \
        || rig_error "node B's put-manifest failed: $(tail -n 2 "$CDIR/put-flip.txt")"
    clone_run manhash "clr-mh-$NAME" "$WORK/k-r-mh"
    nodeb put-manifest --snapshot "$CLONE_T" --file "$good" > "$CDIR/put-back.txt" 2>&1 \
        || rig_error "node B's put-manifest failed: $(tail -n 2 "$CDIR/put-back.txt")"
    clone_run manback "clr-mb-$NAME" "$WORK/k-r-mb" --manifest-out "$CDIR/man-manback.out"
    # Judged here: the refusal dother below needs manback's directory.
    if [ "$(cat "$CDIR/clone-manback.rc")" != 0 ]; then
        cache_verdict ctl_manifest_back "no clone of ct was made after its manifest was put back: $(tail -n 2 "$CDIR/clone-manback.err")"
        rig_error "the course needs the clone made after the manifest was put back"
    fi
    # Here, before dother refuses a clone into this directory, so that a
    # remote dother took away is not laid on manback (#225's review, N3).
    if [ ! -f "$WORK/k-r-mb/remote" ]; then
        cache_verdict ctl_manifest_back "the clone made after the manifest was put back left no file remote"
        rig_error "the course needs manback's file remote"
    fi
    # Refused for what the directory holds, or for its file system, before
    # anything is placed (M3.2f): a directory of another clone (manback's,
    # not yet served), one that `skyzfsd create` made, one with a stray
    # file, and one on a ZFS dataset whose blocks are larger than a write
    # unit can be. Then the last one's command into a good directory: it
    # must make the clone, since nothing of it was placed.
    clone_refused_here dother "clr-do-$NAME" "$WORK/k-r-mb"
    # The same finished clone asked of the same store under another name
    # of its endpoint, with --manifest-out: its file `remote` names the
    # course's endpoint, and the daemon compares the place as text, so it
    # is refused before the place, from what the directory holds (#221,
    # 389a975). A daemon that went on to the place would find the clone
    # in that same bucket, write --manifest-out and be refused late, in
    # the words of a kept clone (#225's review, S1). The directory, its
    # record, `remote` and what the course's bucket holds of the clone
    # must be as they were. Then the same command with the course's
    # endpoint (dremotectl), with --manifest-out of its own, must find the
    # clone and write the published manifest: the pair differs in the
    # endpoint alone (Astra on a2bea50). With no other name for the
    # course's endpoint, neither runs, dremote.skipped says why, and the
    # check reads both lines as the rig's error; the cases after them run.
    # The other name must reach the same bucket: node B's clone-of of the
    # clone through it (of-dremote-ep) must be what the course's endpoint
    # gives (dremote-0), and that must show manback's clone, or the check
    # reads an ok of here_dremote as the rig's error (#225's review, N2,
    # and third look, D1, D2; Astra on 5a8295c and 70b16e4).
    if [ ! -f "$WORK/k-r-mb/remote" ]; then
        cache_verdict here_dother "the refused clone dother took manback's file remote away"
        rig_error "the course needs manback's file remote"
    fi
    ep=$(clone_other_endpoint "$S3_ENDPOINT")
    rm -f "$CDIR/dremote.skipped"
    if [ -z "$ep" ]; then
        echo "no other name for the course's endpoint $S3_ENDPOINT" > "$CDIR/dremote.skipped"
    else
        ls -A "$WORK/k-r-mb" > "$CDIR/clone-dremote.before"
        cp "$WORK/k-r-mb/remote" "$CDIR/remote-dremote.before"
        rm -f "$CDIR/record-dremote.before" "$CDIR/man-dremote.out" "$CDIR/man-dremotectl.out" \
            "$CDIR/of-dremote-ep.txt" "$CDIR/of-dremote-ep.rc"
        [ ! -f "$WORK/k-r-mb/clone" ] || cp "$WORK/k-r-mb/clone" "$CDIR/record-dremote.before"
        clone_facts dremote-0 "clr-mb-$NAME"
        ep_rc=0
        S3_ENDPOINT=$ep nodeb clone-of --volume "clr-mb-$NAME" > "$CDIR/of-dremote-ep.txt" 2>&1 || ep_rc=$?
        echo "$ep_rc" > "$CDIR/of-dremote-ep.rc"
        S3_ENDPOINT=$ep clone_run dremote "clr-mb-$NAME" "$WORK/k-r-mb" --manifest-out "$CDIR/man-dremote.out"
        cp "$WORK/k-r-mb/remote" "$CDIR/remote-dremote.after" 2>/dev/null || echo absent > "$CDIR/remote-dremote.after"
        clone_facts dremote "clr-mb-$NAME"
        clone_run dremotectl "clr-mb-$NAME" "$WORK/k-r-mb" --manifest-out "$CDIR/man-dremotectl.out"
    fi
    # A record of this clone's name, source and snapshot, alone in its
    # directory, as a run cut off before its volume leaves it, for a clone
    # that is not in the bucket asked (removed, or placed elsewhere): the
    # place only finds (#221), so it is refused with nothing pinned or
    # made. The record is manback's with the name and its volume id
    # changed to clr-np's (node B gives the id of a name).
    clone_noplace_record "clr-np-$NAME" "$WORK/k-r-mb/clone" "$WORK/k-r-np"
    clone_refused_here dnoplace "clr-np-$NAME" "$WORK/k-r-np"
    rm -rf "$WORK/k-r-cr" "$WORK/k-r-st" "$WORK/k-r-wu"
    timeout 90 "$SKYZFSD" create --dir "$WORK/k-r-cr" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        > "$CDIR/create-here.log" 2>&1 \
        || rig_error "skyzfsd create of a volume on this node failed: $(tail -n 2 "$CDIR/create-here.log")"
    clone_refused_here dcreate "clr-dc-$NAME" "$WORK/k-r-cr"
    mkdir -p "$WORK/k-r-st"
    echo stray > "$WORK/k-r-st/stray"
    clone_refused_here dstray "clr-ds-$NAME" "$WORK/k-r-st"
    clone_wunit_pool
    clone_refused_here wunit "clr-wu-$NAME" "$WUNIT_MNT/k"
    z 120 zpool destroy "$WUNIT_POOL"
    WUNIT_UP=""
    rm -f "$WORK/k-wu.img"
    clone_run wunitok "clr-wu-$NAME" "$WORK/k-r-wu"
    rm -rf "$WORK/k-r-cr" "$WORK/k-r-st" "$WORK/k-r-wu" "$WORK/k-r-np"
    CLONE_SNAP=$CLONE_T0 clone_run empty "clr-e0-$NAME" "$WORK/k-r-e0"
    CLONE_SNAP=$CLONE_T0 clone_run emptyok "clr-e-$NAME" "$WORK/k-r-e" --without-manifest --manifest-out "$CDIR/man-emptyok.out"
    rm -rf "$WORK/k-r-e"
    clone_facts refuse "clr-mb-$NAME"
    CLONE_SNAP=$CLONE_T2 clone_facts refuse2 "clr-a-$NAME"
    CLONE_SNAP=$CLONE_T0 clone_facts refuse0 "clr-e-$NAME"
    clone_read "$WORK/k-r-mb" manback keep
}
