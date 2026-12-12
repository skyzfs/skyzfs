# shellcheck shell=bash
# The cache rig's courses chold and cfloor, with their controls (M3.8;
# docs/skyzfs-m3-notes.md, "M3.8: design note", item 1, points 3, 4 and
# 8, item 6, steps 4 and 4c as built in #248 and #254, and the rig plan,
# item 7). cache_hold_check.py (handed the courses by cache_check.py, the
# rig's CUT_CHECK) judges what they leave. Sourced by cut-record.sh after
# cache-full-record.sh; it uses cache-record.sh's seed and verdicts,
# cache-under-record.sh's names of the bound and the parameter, and
# bound-record.sh's zfs_tune. Called by name (rec_chold, rec_choldhe,
# rec_choldnw, rec_cfloor, rec_cfloornf).
#
# chold, the bound's hold: a write held by the bound, briefly, until a
# pass evicts, and let go at the punch (or the release) that makes room.
#   chold     no plant;
#   choldhe   `serve --plant hold-error`: a write the bound would hold
#             fails with the volume instead;
#   choldnw   `serve --plant no-wake`: a held write goes on only at the
#             free-space timer's turn, once a second, never at a punch
#             or a release.
# The bound holds a write only where used (image + copies + state) would
# pass the bound while the regions written since the last committed cut
# are within the image's share (bound less the copies' term and the
# state). The design note's premise is the uplink gone: the cuts held
# with no release, and the held cut's blocks overwritten, so that the
# copies fill the bound (the lead's ruling (b) on #256). The course makes
# it so (ch_wide): serve 1 with --hold-cuts and a lease of
# CH_LEASE_TTL_S; once the first commit has cleared the since-cut
# regions a new state names, every block of the pool is fetched (`zpool
# scrub -w`), a filler leaves the pool CH_WIDE_MB and a spare available
# and is committed (evictable, not since-cut); then, with object storage
# down, a wide range (a file of CH_WIDE_MB) is written and synced, so
# that no part of it is committed; the store comes back, and as soon as
# the uploader has taken the cut that holds it (checking or reading it:
# copies are made only for the cut being uploaded) the serve is stopped
# (SIGSTOP) until its lease has run out,
# node B takes the lease as another holder (CH_OTHER, ulost's way), and
# the serve goes on with its uploader's lease lost (upload_state
# lease_lost) for the rest of the course: no cut is committed or let go
# again, and nothing releases one (no cut_hold.py: a daemon that uploads
# refuses `release`, and the variant releases nothing). The wide file is
# removed, and the writer rewrites files in the freed range, the pool's
# only free space: each write overwrites a block of the held cut and
# makes a copy, while the since-cut regions stay about the wide range.
# Object storage is up from then on, so a read of an evicted block is
# served (with the store down it waits for it, design 5.1: run
# 48906452431).
# Run 48929132944 showed why: with the uplink gone and no wide range, the
# held cut was the few MiB written before the lease went, the copies
# stayed at 3 to 4 MiB, and nothing was held.
# The bound is the least plus the copies' term (CH_EXTRA, by default the
# term), so that the share (the bound less the term and the state) holds
# the wide range's since-cut regions: a write is held only while
# cache_since_cut is within the share, else the fallback takes it. With
# the copies of the wide range on top of an image that fills the pool,
# used passes the bound, a write is held, a pass evicts the filler's
# committed regions, and the held write goes on.
#
# cfloor, the floor: object storage down, the bound at the least.
#   cfloor    no plant, zfs_dirty_data_max kept low from the create to
#             the end, so the bound is exactly the least (not under the
#             floor);
#   cfloornf  `serve --plant no-fallback`, with zfs_dirty_data_max put
#             back to the node's value after the create, so the bound is
#             under the floor (cunder's setup; the design note's rig
#             plan: at the floor the open group fits the share and a
#             build with no fallback recovers once the store returns).
# With the store down nothing commits, so every region written stays
# since-cut and is never evicted; once those regions pass the share, a
# write over the bound goes past it by the fallback (check 4.2), and
# the status says so. cunder already pins, under the floor and with the
# store down, that the volume serves past its bound: the count (its
# overshoot is used less the bound, its most a running most) at two
# reads, and that nothing fails. cfloor adds, at the floor and at every
# poll: cache_past_bound entered, the overshoot under its most, the
# since-cut regions never falling while nothing commits, the bound's
# hold never long, and the return to the bound once the store is back;
# and the control no-fallback.
#
# Each course:
# 1. The seed (cache_seed): a pool on the complete volume cut-NAME, two
#    rounds of files, exported, uploaded, its serve stopped and its
#    device detached.
# 2. zfs_dirty_data_max lowered to CH_D_LOW, read back (as cunder and
#    cevict: the least bound is then small enough for the volume).
#    metaslab_debug_load and metaslab_debug_unload set to 1 where the
#    module has them (tune.txt), so that every metaslab is loaded at the
#    import and stays loaded: no space map is read while the store is
#    down.
# 3. A create with a bound far under any floor (the probe), whose words
#    name the least bound M; the cache volume at VOL with the bound M +
#    CH_EXTRA (chold, by default the copies' term) or M (cfloor).
#    cfloornf: zfs_dirty_data_max put back to
#    its value before the course (dirty-serve.txt). Serve 1, with the
#    plant for a control, the pool imported, a status (s0), a poller
#    every CH_POLL_S into poll.tsv (a header naming the columns, then a
#    row a read, its ms from bash's clock), and up to CH_FIRST_S for the
#    first commit to clear the since-cut regions a new state names.
#    chold: then the wide range and the uplink gone (above, ch_wide;
#    wide.tsv, uplink.tsv), serve 1 having been served with --hold-cuts
#    and --lease-ttl-s CH_LEASE_TTL_S.
# 4. chold: a writer of CH_WRITE_FACTOR x CH_WIDE_MB in 4 MiB files
#    h0.. (as many as the wide range holds less its spare) rewritten in
#    turn, a `zpool sync` after each and CH_PACE_S between them, the
#    store up.
#    cfloor: `zpool scrub -w` (every block of the pool fetched before the
#    store goes), cache_past_bound read (work.tsv's past_before), the
#    store taken down (CUT_S3_DOWN), and a writer as fast as it can, no
#    sync, until CH_MORE_S after the status first says cache_past_bound
#    above past_before, or CH_DOWN_S after the store went down; the store
#    is brought back at CH_DOWN_S if the writer is still going, else as
#    it ends. CH_DOWN_S is short (12 s, 24 s on arm64) so that the
#    uploader's backoff, which doubles from 1 s while the store is down,
#    has not grown past the recovery's limit when the store returns. Then
#    `zpool sync`, and up to CH_BACK_S from the store's return for a
#    status with no overshoot (back.tsv; the check reads the poll). In
#    both, the `zpool sync` after the writer must end 0 within CH_SYNC_S
#    (sync.tsv), else the course is lost as below.
#    In both, a writer that writes nothing for CH_STALL_S while the store
#    is up, or has not ended CH_WORK_S after it began, ends the course
#    (lost.txt): serve is killed with -9 and one with no plant takes the
#    device over to export the pool, or, where it cannot, the pool is
#    left (POOL_LOST).
# 5. The read-back: a status, `zpool sync`, `zpool status -p`, zed's
#    figures (zed.txt), the export and an import, every file the writer
#    wrote read back against its last digest and the seed's last
#    snapshot's files against the seed's, `zpool scrub -w`, `zpool
#    status -p` again; the export, the drain (end-status.txt) and a status
#    CH_REST_S later (status-rest.txt); the poller stopped.
#
# Its files are in DIR/h:
# - kind.txt (plain, hold-error, no-wake or no-fallback); family.txt
#   (hold or floor); plant.txt (none, the plant given, or `missing
#   PLANT`: the daemon's help names no such plant; then nothing else);
#   help.txt; arch.txt (uname -m);
# - size.txt; dirty-0.txt, dirty.txt and dirty-serve.txt: the parameter
#   before, once lowered, and as serve 1 found it; tune.txt;
#   probe.{out,err,rc}; least.txt; bound.txt; create.{out,err,rc};
#   uplink.tsv and other-lease.txt (chold: when the uplink was gone, the
#   uploader's state then, and node B's take of the lease); wide.tsv
#   (chold: the pool's available bytes, the filler, the wide range, the
#   uploader's state when the serve was stopped (taken: checking,
#   reading, or none), the uploaded count before the wide range and once
#   the uplink was gone,
#   cuts_held, the copies, cache_since_cut and cache_evictable then);
#   prescrub.rc;
# - status-s0.txt, status-work.txt, status-rest.txt, end-status.txt;
# - poll.tsv; files.tsv (NAME SHA-256 K, one a write); writer.err;
#   work.tsv (want, written, rc, ended yes, limit or stall, seconds,
#   first: the seconds the first commit took or none, start_ms, and for
#   cfloor past_before: cache_past_bound before the store went down, and
#   past_ms: when the writer first read it above that, or none); store.tsv (down or up, the ms); back.tsv (cfloor:
#   seconds from the store's return to no overshoot, or none, and the
#   limit);
# - pool-status.txt, zed.txt, digests.tsv, seed-want.sha256,
#   seed-read.sha256, seed-snap.txt, scrub.rc, scrub.out,
#   scrub-status.txt; prescrub.rc (cfloor);
# - sync.tsv: the sync after the writer (rc, seconds, limit);
#   rescue.tsv and rescue.log: the serve that took the device over after
#   the course was lost (ready yes or no, the export's status or none);
# - lost.txt: why the course ended early; verdicts.tsv; the seed's files.
#
# The names this file uses that cut-record.sh, cache-record.sh,
# cache-under-record.sh and bound-record.sh set are not visible to the
# linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The daemon's names (step 4c, #254). Fix them here and in
# cache_hold_check.py together. ---
CH_PLANT_OPT=--plant
# COURSE -> its kind; a control's kind is its plant's word.
ch_kind() {
    case $1 in
        chold|cfloor) echo plain ;;
        choldhe) echo hold-error ;;
        choldnw) echo no-wake ;;
        cfloornf) echo no-fallback ;;
        *) return 1 ;;
    esac
}
# COURSE -> hold or floor.
ch_family() {
    case $1 in
        chold|choldhe|choldnw) echo hold ;;
        cfloor|cfloornf) echo floor ;;
        *) return 1 ;;
    esac
}

# --- The courses' own figures. ---
CH_D_LOW=${CUT_CH_D_LOW:-$((16 << 20))}
# chold's bound over the least, by default the copies' term (above;
# cfloor's is the least).
CH_EXTRA=${CUT_CH_EXTRA:-}
# chold: the lease of serve 1, and the holder node B takes it as.
CH_LEASE_TTL_S=3
CH_OTHER=other-node
CH_FILES=16
CH_FILE_MB=4
CH_POLL_S=${CUT_CH_POLL_S:-0.1}
CH_STALL_S=${CUT_CH_STALL_S:-60}
CH_WORK_S=${CUT_CH_WORK_S:-1200}
CH_FIRST_S=${CUT_CH_FIRST_S:-300}
CH_REST_S=2
# chold's writer: CH_WRITE_FACTOR x the bound, a sync after each file
# and CH_PACE_S between files (cevict's pace: unpaced, the writer outran
# the uploads on 26.04-arm and the fallback took the writes, run
# 48889709417).
CH_WRITE_FACTOR=${CUT_CH_WRITE_FACTOR:-3}
CH_PACE_S=${CUT_CH_PACE_S:-0.25}
# cfloor: the store down CH_DOWN_S at most; the writer goes on CH_MORE_S
# past the fallback's entry; the return to the bound waited for
# CH_BACK_S from the store's return. The uploader's backoff doubles from
# 1 s while the store is down (1, 2, 4, 8, 16 s ...: after 180 s down
# its next try may be 128 s on), so the store is down no longer than
# keeps its wait under the recovery's limit (cache_hold_check.py's
# RECOVER_MS: 15 s, 30 s on arm64).
case $(uname -m) in
    aarch64|arm64) CH_DOWN_DEFAULT=24 ;;
    *) CH_DOWN_DEFAULT=12 ;;
esac
CH_DOWN_S=${CUT_CH_DOWN_S:-$CH_DOWN_DEFAULT}
CH_MORE_S=${CUT_CH_MORE_S:-3}
CH_BACK_S=${CUT_CH_BACK_S:-600}
# chold's wide range (ch_wide): CH_WIDE_MB written with the store down,
# held for good once the uplink is gone, then overwritten; the pool
# filled to leave it CH_WIDE_SPARE_MB beside it; the store down at least
# CH_WIDE_DOWN_S (the uploader's backoff then at 16 s, so that it does
# not try again between the store's return and the stop that takes its
# lease away); the filler committed once cache_since_cut is at or under
# CH_SETTLED with the uploader idle.
CH_WIDE_MB=${CUT_CH_WIDE_MB:-200}
CH_WIDE_SPARE_MB=16
CH_WIDE_DOWN_S=${CUT_CH_WIDE_DOWN_S:-20}
CH_SETTLED=$((64 << 20))
# The `zpool sync` after the writer (and the store's return): one that
# has not ended by then is held (a verdict, the course lost).
CH_SYNC_S=${CUT_CH_SYNC_S:-300}
# The parameters that keep every metaslab loaded from the import on.
CH_LOADED="metaslab_debug_load metaslab_debug_unload"
# The status's keys the poller keeps, in its columns' order after ms.
CH_KEYS="state age_ms cache_bound cache_floor cache_under_floor cache_used_image cache_used_copies cache_used_state cache_overshoot cache_overshoot_max cache_past_bound cache_hold cache_writes_held cache_writes_held_max cache_held_oldest_ms cache_since_cut cache_evictable cache_evicted cache_passes cache_fs_free cache_reserve cache_reads_waiting uploaded upload_state upload_wait_ms upload_errors upload_eviction"
CH_POLL=""
for r in $RECS; do
    [[ " $CHOLD_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    if [ -z "$S3_DOWN" ] || [ -z "$S3_UP" ]; then
        echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64
    fi
done

# The time in ms since the epoch, from bash's clock and not date(1)
# (#253: Ubuntu 26.04's uutils date prints `%3N` with the nanoseconds'
# leading zeros dropped).
ch_now() { local t=${EPOCHREALTIME/[^0-9]/}; echo $((10#$t / 1000)); }
# LABEL: a status into status-LABEL.txt.
ch_status() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-$1.txt" 2>&1 || true
}
# The status on stdin -> one row of poll.tsv's columns (CH_KEYS), each
# empty where the status has no such key.
ch_row() {
    awk -v keys="$CH_KEYS" 'BEGIN { n = split(keys, k, " ") }
        { if (!($1 in v)) { v[$1] = $0; sub(/^[^ ]* /, "", v[$1]) } }
        END { for (i = 1; i <= n; i++) printf "%s%s", (k[i] in v ? v[k[i]] : ""), (i < n ? "\t" : "\n") }'
}
ch_poll_start() {
    rm -f "$WORK/chold.poll.stop"
    printf 'ms\t%s\n' "$(tr ' ' '\t' <<< "$CH_KEYS")" > "$CDIR/poll.tsv"
    (
        local st t
        while [ ! -e "$WORK/chold.poll.stop" ]; do
            t=$(ch_now)
            st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || true
            printf '%s\t%s\n' "$t" "$(ch_row <<< "$st")"
            sleep "$CH_POLL_S"
        done
    ) >> "$CDIR/poll.tsv" 2>/dev/null &
    CH_POLL=$!
}
ch_poll_stop() {
    [ -n "$CH_POLL" ] || return 0
    touch "$WORK/chold.poll.stop"
    wait "$CH_POLL" 2>/dev/null || true
    CH_POLL=""
}
# The courses' own cleanup (cut-record.sh's AT_CLEANUP).
ch_cleanup() {
    [ -z "$CH_POLL" ] || { touch "$WORK/chold.poll.stop"; kill "$CH_POLL" 2>/dev/null; }
}
# PLANT: whether this skyzfsd's help offers `--plant PLANT`; help.txt
# keeps the help. A help that ends nonzero is the rig's error.
ch_plant_known() {
    local rc=0
    timeout 30 "$SKYZFSD" help > "$CDIR/help.txt" 2>&1 || rc=$?
    if [ "$rc" != 0 ] || ! grep -q 'skyzfsd' "$CDIR/help.txt"; then
        rig_error "skyzfsd help ended $rc, or with no usage: $(tail -n 2 "$CDIR/help.txt")"
    fi
    grep -qE -- "${CH_PLANT_OPT}[^]]*(^|[^a-z-])${1}([^a-z-]|$)" "$CDIR/help.txt"
}
# What step 2 sets beside the parameter: each of CH_LOADED to 1 where the
# module has it; tune.txt says which.
ch_tune_loaded() {
    local p
    : > "$CDIR/tune.txt"
    for p in $CH_LOADED; do
        if [ -e "$ZFS_PARAMS/$p" ]; then
            zfs_tune "$p" 1
            printf '%s\t%s\n' "$p" "$(cat "$ZFS_PARAMS/$p")" >> "$CDIR/tune.txt"
        else
            printf '%s\tabsent\n' "$p" >> "$CDIR/tune.txt"
        fi
    done
}
# The copies' term of the volume's size: state::default_bound, 1/256 of
# it and 256 MiB at least.
ch_term() { local c=$(($1 / 256)); [ "$c" -ge 268435456 ] || c=268435456; echo "$c"; }
# The probe, then the volume at VOL with the bound the least plus EXTRA.
ch_create() {
    local extra=$1 rc=0 least bound
    rm -rf "${WORK:?}/chold-probe"
    timeout 180 "$SKYZFSD" create --dir "$WORK/chold-probe" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "$UNDER_OPT" 4096 \
        > "$CDIR/probe.out" 2> "$CDIR/probe.err" || rc=$?
    echo "$rc" > "$CDIR/probe.rc"
    rm -rf "${WORK:?}/chold-probe"
    least=$(cat "$CDIR/probe.out" "$CDIR/probe.err" | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1)
    [ -n "$least" ] || rig_error "the create's refusal of $UNDER_OPT 4096 named no least bound: $(tail -n 2 "$CDIR/probe.err")"
    echo "$least" > "$CDIR/least.txt"
    bound=$((least + extra))
    echo "$bound" > "$CDIR/bound.txt"
    rc=0
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "$UNDER_OPT" "$bound" \
        > "$CDIR/create.out" 2> "$CDIR/create.err" || rc=$?
    echo "$rc" > "$CDIR/create.rc"
    [ "$rc" = 0 ] || rig_error "skyzfsd create $UNDER_OPT $bound ended $rc: $(tail -n 2 "$CDIR/create.err")"
}
# chold: the uplink gone (the header): serve 1 stopped until its lease
# of CH_LEASE_TTL_S has run out, node B's take of the lease as CH_OTHER
# for an hour, serve 1 let go on, and up to 30 s for its status to say
# upload_state lease_lost. uplink.tsv: when (ms), and the state then.
ch_uplink_gone() {
    local _i st="" state cont
    kill -STOP "$SERVE_PID" || rig_error "SIGSTOP to serve 1 ($SERVE_PID) failed"
    sleep $((CH_LEASE_TTL_S + 5))
    nodeb lease --holder "$CH_OTHER" --ttl-s 3600 > "$CDIR/other-lease.txt" 2>&1 || true
    kill -CONT "$SERVE_PID" || rig_error "SIGCONT to serve 1 ($SERVE_PID) failed"
    cont=$(ch_now)
    grep -q "^lease	acquired	" "$CDIR/other-lease.txt" \
        || rig_error "node B did not take the lease $((CH_LEASE_TTL_S + 5)) s into the stop: $(tail -n 2 "$CDIR/other-lease.txt")"
    for _i in $(seq 1 120); do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        grep -qx 'upload_state lease_lost' <<< "$st" && break
        sleep 0.25
    done
    state=$(sed -n 's/^upload_state //p' <<< "$st" | head -n 1)
    printf 'gone_ms\t%s\nstate\t%s\n' "$cont" "${state:-none}" > "$CDIR/uplink.tsv"
    log "$NAME: the uplink gone: node B holds the lease, the uploader's state ${state:-none}"
}
# KEY: its value in a status, or nothing.
ch_get() {
    local st
    st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
    sed -n "s/^$1 //p" <<< "$st" | head -n 1
}
# Up to CH_FIRST_S for the writes before it to be committed: a status
# with cache_since_cut at or under CH_SETTLED and the uploader idle. 1
# where none came.
ch_settled() {
    local t0=$SECONDS st since state
    while [ $((SECONDS - t0)) -lt "$CH_FIRST_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        since=$(sed -n 's/^cache_since_cut //p' <<< "$st" | head -n 1)
        state=$(sed -n 's/^upload_state //p' <<< "$st" | head -n 1)
        if [[ $since =~ ^[0-9]+$ ]] && [ "$since" -le "$CH_SETTLED" ] && [ "$state" = idle ]; then return 0; fi
        sleep 0.5
    done
    return 1
}
# chold, the lead's ruling (b): copies over the bound with the cuts held
# and none released. The pool's blocks fetched (`zpool scrub -w`), a
# filler that leaves the pool CH_WIDE_MB + CH_WIDE_SPARE_MB available,
# committed (so that it is evictable and not since-cut); the store down;
# the wide range (a file of CH_WIDE_MB) written and synced, so that no
# part of it is committed (the uploader's check of head fails, and it
# takes no cut); the store back after CH_WIDE_DOWN_S, and up to 60 s for
# a status that says the uploader has taken the cut that holds the wide
# range and is checking or reading it (a copy is made only for the cut
# being uploaded: run 48953221575 on 26.04-arm, where the uplink went
# with no cut taken, made 3 MiB of copies); at once the uplink gone
# (ch_uplink_gone), so that its commit is refused and the cut is held
# for good; up to 30 s for a status with cuts_held above 0; the wide
# file removed and synced. The writer then rewrites files in
# the freed range, the pool's only free space, so its writes overwrite
# the held cut's blocks and each makes a copy. wide.tsv: the figures.
ch_wide() {
    local avail fill wide=$((CH_WIDE_MB << 20)) spare=$((CH_WIDE_SPARE_MB << 20)) rc=0 up0 up1 held="" t0 _i
    local st state cut taken=none
    lim 900 zpool scrub -w "$POOL" > "$CDIR/prescrub.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/prescrub.rc"
    avail=$(zfs get -Hp -o value available "$POOL" 2>/dev/null) || avail=""
    [[ $avail =~ ^[0-9]+$ ]] || rig_error "no available space read of $POOL"
    fill=$(( (avail - wide - spare) >> 20 ))
    [ "$fill" -gt 0 ] || rig_error "$POOL has $avail bytes available, under the wide range $wide and the spare $spare"
    dd if=/dev/urandom of="$MNT/fill" bs=1M count="$fill" status=none || rig_error "writing the filler failed"
    lim 120 zpool sync "$POOL" > /dev/null 2>&1 || rig_error "zpool sync after the filler failed"
    ch_settled || rig_error "the filler was not committed $CH_FIRST_S s on: cache_since_cut over $CH_SETTLED or the uploader not idle"
    up0=$(ch_get uploaded)
    ch_store down
    t0=$SECONDS
    rc=0
    { dd if=/dev/urandom of="$MNT/wide" bs=1M count="$CH_WIDE_MB" status=none && lim 120 zpool sync "$POOL"; } > /dev/null 2>&1 || rc=$?
    if [ "$rc" != 0 ]; then ch_store up; rig_error "writing and syncing the wide range with the store down ended $rc"; fi
    while [ $((SECONDS - t0)) -lt "$CH_WIDE_DOWN_S" ]; do sleep 1; done
    ch_store up
    t0=$SECONDS
    while [ $((SECONDS - t0)) -lt 60 ]; do
        st=$(timeout 5 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        state=$(sed -n 's/^upload_state //p' <<< "$st" | head -n 1)
        cut=$(sed -n 's/^upload_cut //p' <<< "$st" | head -n 1)
        if [[ $state =~ ^(checking|reading)$ ]] && [[ $cut =~ ^[1-9][0-9]*$ ]]; then taken=$state; break; fi
        sleep 0.05
    done
    ch_uplink_gone
    up1=$(ch_get uploaded)
    for _i in $(seq 1 60); do
        held=$(ch_get cuts_held)
        [[ $held =~ ^[0-9]+$ ]] && [ "$held" -gt 0 ] && break
        sleep 0.5
    done
    rm -f "$MNT/wide"
    lim 120 zpool sync "$POOL" > /dev/null 2>&1 || rig_error "zpool sync after the wide range's removal failed"
    printf 'avail\t%s\nfill\t%s\nwide\t%s\ntaken\t%s\nuploaded_before\t%s\nuploaded_gone\t%s\ncuts_held\t%s\ncopies\t%s\nsince_cut\t%s\nevictable\t%s\n' \
        "$avail" "$((fill << 20))" "$wide" "$taken" "${up0:-none}" "${up1:-none}" "${held:-none}" "$(ch_get cache_used_copies)" \
        "$(ch_get cache_since_cut)" "$(ch_get cache_evictable)" > "$CDIR/wide.tsv"
    CH_NFILES=$(( (CH_WIDE_MB - CH_WIDE_SPARE_MB) / CH_FILE_MB ))
    log "$NAME: the wide range of $CH_WIDE_MB MiB held (cuts_held ${held:-none}), the pool filled with $fill MiB"
}
# The image's share of the bound, from a status on stdin: the bound less
# the copies' term and cache_used_state; nothing where a field is missing.
ch_share() {
    awk -v size="$(cat "$CDIR/size.txt")" '$1 == "cache_bound" { b = $2 } $1 == "cache_used_state" { s = $2 }
        END { if (b == "" || s == "") exit; c = int(size / 256); if (c < 268435456) c = 268435456
              v = b - c - s; print (v > 0 ? v : 0) }'
}
# Up to CH_FIRST_S for cache_since_cut to be within the share: a new
# state names every region until its first cut is committed. The second
# it took, or none. The limit is of the time gone: each status is given
# at most the time left (10 s at most), and a read past it is not taken.
ch_first_commit() {
    local st share since t0=$SECONDS left
    while :; do
        left=$((CH_FIRST_S - (SECONDS - t0)))
        [ "$left" -gt 0 ] || break
        st=$(timeout "$((left < 10 ? left : 10))" "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        [ $((SECONDS - t0)) -lt "$CH_FIRST_S" ] || break
        share=$(ch_share <<< "$st")
        since=$(sed -n 's/^cache_since_cut //p' <<< "$st" | head -n 1)
        if [ -n "$share" ] && [ -n "$since" ] && [ "$since" -le "$share" ]; then
            echo $((SECONDS - t0)); return 0
        fi
        sleep 0.5
    done
    echo none
}
# down|up: object storage taken down (CUT_S3_DOWN) or brought back
# (CUT_S3_UP; nothing where it is not down); store.tsv has the ms.
ch_store() {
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
    printf '%s\t%s\n' "$1" "$(ch_now)" >> "$CDIR/store.tsv"
}
# The writer (in the background): 4 MiB files h0..h15 in turn, each
# one's SHA-256 kept, until WANT bytes (chold) or until the status has
# said cache_past_bound above BASE (its read before the store went down)
# CH_MORE_S before, or the time is DEADLINE (cfloor). chold syncs after each file and waits CH_PACE_S; cfloor
# neither syncs nor waits. Its exit: 3 a write failed, 4 a sync, 5 the
# rig's temporary file.
ch_writer() {
    local family=$1 want=$2 deadline=$3 base=${4:-0} w=0 k=0 n s tmp=$WORK/chold-w.tmp past=0 pb
    while :; do
        if [ "$family" = hold ]; then
            [ "$w" -lt "$want" ] || break
        else
            [ "$SECONDS" -lt "$deadline" ] || break
            [ "$past" = 0 ] || [ $((SECONDS - past)) -lt "$CH_MORE_S" ] || break
        fi
        k=$((k + 1)); n=h$((k % ${CH_NFILES:-$CH_FILES}))
        head -c $((CH_FILE_MB << 20)) /dev/urandom > "$tmp" || exit 5
        s=$(sha256sum < "$tmp")
        cp "$tmp" "$MNT/$n" || { echo "writing $n failed" >&2; exit 3; }
        printf '%s\t%s\t%s\n' "$n" "${s%% *}" "$k" >> "$CDIR/files.tsv"
        w=$((w + (CH_FILE_MB << 20)))
        echo "$w" > "$CDIR/work-written.txt"
        if [ "$family" = hold ]; then
            zpool sync "$POOL" || { echo "zpool sync failed" >&2; exit 4; }
            sleep "$CH_PACE_S"
        elif [ "$past" = 0 ]; then
            pb=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null | sed -n 's/^cache_past_bound //p' | head -n 1) || pb=""
            if [[ $pb =~ ^[0-9]+$ ]] && [ "$pb" -gt "$base" ]; then past=$SECONDS; ch_now > "$CDIR/work-past.txt"; fi
        fi
    done
    rm -f "$tmp"
}
# FAMILY WANT: the writer and its watch; work.tsv says how it ended. 1
# where it was held (nothing written CH_STALL_S with the store up) or had
# not ended CH_WORK_S on: a verdict, lost.txt.
ch_work() {
    local family=$1 want=$2 t0 deadline last=-1 last_t how=yes rc=0 cur first start_ms store=up base=none
    rm -f "$CDIR/work-written.txt" "$CDIR/work-past.txt"
    : > "$CDIR/files.tsv"
    first=$(ch_first_commit)
    [ "$first" != none ] || cache_verdict first_commit "cache_since_cut was not within the share $CH_FIRST_S s after serve 1 came ready, the store up: no first commit"
    if [ "$family" = hold ]; then
        ch_wide
    else
        rc=0; lim 900 zpool scrub -w "$POOL" > "$CDIR/prescrub.out" 2>&1 || rc=$?
        echo "$rc" > "$CDIR/prescrub.rc"
        rc=0
        base=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null | sed -n 's/^cache_past_bound //p' | head -n 1) || base=""
        [[ $base =~ ^[0-9]+$ ]] || rig_error "no cache_past_bound in a status before the store went down"
        ch_store down; store=down
    fi
    start_ms=$(ch_now)
    t0=$SECONDS; last_t=$t0; deadline=$((t0 + CH_WORK_S))
    ch_writer "$family" "$want" $((t0 + CH_DOWN_S)) "${base/none/0}" > "$CDIR/work.log" 2> "$CDIR/writer.err" &
    WRITER=$!
    while [ "$SECONDS" -lt "$deadline" ]; do
        kill -0 "$WRITER" 2>/dev/null || break
        if [ "$store" = down ] && [ $((SECONDS - t0)) -ge "$CH_DOWN_S" ]; then
            ch_store up; store=up; last_t=$SECONDS
            log "$NAME: the writer had not ended $CH_DOWN_S s after the store went down: the store brought back"
        fi
        cur=$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)
        if [ "$cur" != "$last" ]; then
            last=$cur; last_t=$SECONDS
        elif [ "$store" = up ] && [ $((SECONDS - last_t)) -ge "$CH_STALL_S" ]; then
            how=stall; break
        fi
        sleep 0.25
    done
    if [ "$how" = yes ] && kill -0 "$WRITER" 2>/dev/null; then how=limit; fi
    if [ "$how" = yes ]; then wait "$WRITER" || rc=$?; else rc=none; fi
    printf 'want\t%s\nwritten\t%s\nrc\t%s\nended\t%s\nseconds\t%s\nfirst\t%s\nstart_ms\t%s\npast_before\t%s\npast_ms\t%s\n' \
        "$want" "$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)" "$rc" "$how" "$((SECONDS - t0))" "$first" \
        "$start_ms" "$base" "$(cat "$CDIR/work-past.txt" 2>/dev/null || echo none)" > "$CDIR/work.tsv"
    [ "$how" != yes ] || { WRITER=""; return 0; }
    if [ "$how" = stall ]; then
        echo "the writer wrote nothing for $CH_STALL_S s with the store up, $(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0) bytes written: held" > "$CDIR/lost.txt"
    else
        echo "the writer had not ended $CH_WORK_S s on" > "$CDIR/lost.txt"
    fi
    cache_verdict workload "$(cat "$CDIR/lost.txt")"
    return 1
}
# The writes the writer left, synced within CH_SYNC_S (sync.tsv): 1 where
# the sync did not end 0 then (a verdict, lost.txt): not ended, a write
# held for good with the store up; ended nonzero, a pool that took an
# error (a suspended pool, say). Either way the course ends there.
ch_sync() {
    local rc=0 t0=$SECONDS
    lim "$CH_SYNC_S" zpool sync "$POOL" > /dev/null 2>&1 || rc=$?
    printf 'rc\t%s\nseconds\t%s\nlimit\t%s\n' "$rc" "$((SECONDS - t0))" "$CH_SYNC_S" > "$CDIR/sync.tsv"
    [ "$rc" != 0 ] || return 0
    if [ "$rc" = 124 ]; then
        echo "zpool sync had not ended $CH_SYNC_S s after the writer ended, the store up: writes held" > "$CDIR/lost.txt"
    else
        echo "zpool sync after the writer ended $rc" > "$CDIR/lost.txt"
    fi
    cache_verdict workload "$(cat "$CDIR/lost.txt")"
    return 1
}
# cfloor: up to CH_BACK_S from the store's return for a status with no
# overshoot and used at or under the bound; back.tsv.
ch_back() {
    local up st over t0=$SECONDS got=none
    up=$(awk -F '\t' '$1 == "up" { v = $2 } END { print v }' "$CDIR/store.tsv" 2>/dev/null)
    while [ $((SECONDS - t0)) -lt "$CH_BACK_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        over=$(sed -n 's/^cache_overshoot //p' <<< "$st" | head -n 1)
        if [ "$over" = 0 ]; then got=$(( ($(ch_now) - ${up:-0}) / 1000 )); break; fi
        sleep 0.5
    done
    printf 'seconds\t%s\nlimit\t%s\nup_ms\t%s\n' "$got" "$CH_BACK_S" "${up:-none}" > "$CDIR/back.tsv"
}
# The course ends where the writer was held or did not end: serve is
# killed with -9 and end() stops no daemon. A serve with no plant then
# takes the device over (ch_rescue), so that the pool can be synced and
# exported for the next course; where it cannot (a volume that failed
# while a client held its device is not served again before a reboot:
# choldhe), the pool is left (POOL_LOST) and the cleanup detaches the
# device: run such a course last in a list.
ch_lost() {
    ch_status work
    ch_poll_stop
    [ -z "$WRITER" ] || { kill -9 "$WRITER" 2>/dev/null || true; WRITER=""; }
    POOL_LOST=1
    DAEMON_GONE=1
    if [ -n "$SERVE_PID" ]; then
        kill -9 "$SERVE_PID" 2>/dev/null || true
        serve_end 10 || true
        SERVE_PID=""
    fi
    ch_rescue
}
# A serve with no plant takes the device over (--serve-without-upload:
# node B may hold the lease, chold), the kernel hands it the held
# writes, and the pool is synced and exported; rescue.tsv says how
# far it got. Nothing here is judged: the course was lost before it.
ch_rescue() {
    local pid _i ready=no rc=none
    : > "$VOL.ready"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" --serve-without-upload --request-log "$RDIR/requests.tsv" \
        > "$VOL.ready" 2> "$CDIR/rescue.log" &
    pid=$!
    for _i in $(seq 1 240); do
        if grep -q '^ready /dev/ublkb' "$VOL.ready"; then ready=yes; break; fi
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.25
    done
    if [ "$ready" = yes ]; then
        SERVE_PID=$pid
        lim 60 zpool clear "$POOL" > /dev/null 2>&1 || true
        lim "$CH_SYNC_S" zpool sync "$POOL" > /dev/null 2>&1 || true
        rc=0; lim 120 zpool export "$POOL" > /dev/null 2>&1 || rc=$?
        [ "$rc" != 0 ] || POOL_LOST=""
    else
        kill -9 "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    printf 'ready\t%s\nexport\t%s\n' "$ready" "$rc" > "$CDIR/rescue.tsv"
    log "$NAME: the rescue's serve ready $ready, the export $rc"
}
# zed's figures beside its events (Q7): zio_slow_io_ms, the vdev's
# slow_io_n and slow_io_t, the vdev's state, and the pool's events (cut
# at a limit: a pool may post them without end).
ch_zed() {
    {
        printf 'zio_slow_io_ms\t%s\n' "$(cat "$ZFS_PARAMS/zio_slow_io_ms" 2>/dev/null || echo absent)"
        lim 30 zpool get -H -o name,property,value slow_io_n,slow_io_t "$POOL" all-vdevs 2>&1 | tr '\t' ' ' | sed 's/^/vdev\t/'
        lim 30 zpool status -p "$POOL" 2>&1 | awk '$1 ~ /^(\/dev|ublk|skzcut)/ { print "state\t" $1 " " $2 }'
        lim 30 zpool events "$POOL" 2>&1 | head -n 200 | sed 's/^/event\t/'
    } > "$CDIR/zed.txt" 2>&1 || true
}
# Every file the writer wrote (the last digest of each name) and the
# seed's last snapshot's files, read back after an import.
ch_read_back() {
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
ch_course() {
    local kind family extra=0 plant=() want
    CH_NFILES=""
    CDIR=$RDIR/h
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    AT_CLEANUP=ch_cleanup
    kind=$(ch_kind "$1") || rig_error "no course $1"
    family=$(ch_family "$1")
    echo "$kind" > "$CDIR/kind.txt"
    echo "$family" > "$CDIR/family.txt"
    uname -m > "$CDIR/arch.txt"
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    if [ "$kind" = plain ]; then
        echo none > "$CDIR/plant.txt"
    elif ch_plant_known "$kind"; then
        echo "$kind" > "$CDIR/plant.txt"
        plant=("$CH_PLANT_OPT" "$kind")
    else
        # begin() left the seed's volume served: end() stops it, and the
        # check says the control waits.
        echo "missing $kind" > "$CDIR/plant.txt"
        log "$NAME: this skyzfsd's help offers no $CH_PLANT_OPT $kind; the control waits for it"
        return 0
    fi
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-0.txt" || rig_error "reading $UNDER_PARAM failed"
    SERVE_ARGS=()
    cache_seed
    zfs_tune "$UNDER_PARAM" "$CH_D_LOW"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $UNDER_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$CH_D_LOW" ] \
        || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty.txt") after it was set to $CH_D_LOW"
    ch_tune_loaded
    [ "$family" = floor ] || extra=${CH_EXTRA:-$(ch_term $((VDEV_MB << 20)))}
    ch_create "$extra"
    if [ "$kind" = no-fallback ]; then
        # Under the floor: the node's own value again (cunder's raise).
        cat "$CDIR/dirty-0.txt" > "$ZFS_PARAMS/$UNDER_PARAM" || rig_error "putting $UNDER_PARAM back failed"
    fi
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-serve.txt" || rig_error "reading $UNDER_PARAM failed"
    SERVE_ARGS=("${plant[@]}")
    [ "$family" = floor ] || SERVE_ARGS+=(--hold-cuts --lease-ttl-s "$CH_LEASE_TTL_S")
    serve_start 1
    import_pool
    ch_status s0
    ch_poll_start
    if [ "$family" = hold ]; then want=$(((CH_WIDE_MB << 20) * CH_WRITE_FACTOR)); else want=0; fi
    if ! ch_work "$family" "$want"; then ch_lost; return 0; fi
    ch_store up
    ch_status work
    if ! ch_sync; then ch_lost; return 0; fi
    [ "$family" = hold ] || ch_back
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status.txt" 2>&1 || true
    ch_zed
    export_pool
    import_pool
    ch_read_back
    local rc=0
    lim 900 zpool scrub -w "$POOL" > "$CDIR/scrub.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/scrub.rc"
    lim 60 zpool status -p "$POOL" > "$CDIR/scrub-status.txt" 2>&1 || true
    export_pool
    if [ "$family" = hold ]; then drain end-drain.txt lease_lost ""; else drain end-drain.txt idle 1; fi
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
    sleep "$CH_REST_S"
    ch_status rest
    ch_poll_stop
}
rec_chold() { ch_course chold; }
rec_choldhe() { ch_course choldhe; }
rec_choldnw() { ch_course choldnw; }
rec_cfloor() { ch_course cfloor; }
rec_cfloornf() { ch_course cfloornf; }
