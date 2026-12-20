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
# chold, the bound's hold with eviction not allowed (design 5.1's hold
# "while eviction is disallowed, until it is allowed or an upload frees
# blocks"; the note's item 1, point 4, check 4.3; the lead's ruling on
# #256 after run 48956618239):
#   chold     no plant;
#   choldhe   `serve --plant hold-error`: a write the bound would hold
#             fails with the volume instead;
#   choldnw   `serve --plant no-wake`: the held writes go on only at the
#             free-space timer's turn, once a second, never at the
#             uploader's allow nor at a punch.
# The bound holds a write that allocates (a block the image does not
# hold) where used (image + copies + state) would pass the bound while
# the regions written since the last committed cut are within the
# image's share (the bound less the copies' term and the state). A
# rewrite of blocks already present allocates nothing and is never held,
# whatever used is: the check is "before a write that allocates" (item
# 1, point 4; N3). Run 48956618239 rewrote a held cut's blocks with the
# uplink gone: its copies took used 120 MB past the bound and nothing was
# held. Nor are new blocks held with the uplink gone and eviction
# allowed: every block written then is since-cut, the passes evict every
# chunk a committed cut holds (cache_evictable 0 within 20 s there), and
# the copies stop at their term, so used passes the bound only once the
# since-cut regions pass the share, which is the fallback (item 1, point
# 8). The bound holds new blocks while eviction is not allowed: from a
# start until the uploader's first check of a cut, with a cut held and
# that check to come. So (ch_hold): serve 1, the store up, brings the
# image to CH_COMMIT_PCT % of the share with committed blocks (under the
# 95 % at which a pass starts, so nothing is evicted); the pool is
# exported and serve 1 stopped with no cut held; serve 2 (the plant, a
# lease of CH_HOLD_LEASE_S) takes the device over with the store up, and
# its uploader takes the lease and rests idle with no cut to check
# (eviction not allowed, a check to come); object storage goes down; the
# pool is imported (its flushes make cuts that cannot be checked); a
# writer writes new files into the pool's free space, which no block of
# the image holds, more than the bound leaves over the committed image
# (CH_OVER_MB past it) while the since-cut regions stay within the share.
# Those writes allocate, used passes the bound, and the bound holds them
# until the store returns: the uploader's check allows eviction, a pass
# evicts committed chunks, and the held writes go on. The volume is
# CH_HOLD_VDEV_MB, larger than the bound (cut-record.sh's record() sets
# VDEV_MB for the three), so that the committed image and the new blocks
# fit in it. The hold lasts as long as the outage: the check's limits
# for it are the outage's, and the return within RECOVER_MS of the
# store's, as cfloor's.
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
#    CH_EXTRA (chold, by default twice the copies' term, so that the
#    share holds the committed image and the new blocks' regions) or M
#    (cfloor). cfloornf: zfs_dirty_data_max put back to its value before
#    the course (dirty-serve.txt). Serve 1 (cfloor's with the plant for a
#    control; chold's with none), the pool imported, a status (s0), a
#    poller every CH_POLL_S into poll.tsv (a header naming the columns,
#    then a row a read, its ms from bash's clock), and up to CH_FIRST_S
#    for the first commit to clear the since-cut regions a new state
#    names.
# 4. chold (ch_hold): `zpool scrub -w`, a filler that brings the image to
#    CH_COMMIT_PCT % of the share, synced and committed (ch_settled;
#    fill.tsv); the export, the drain (no cut held, the uploader idle),
#    serve 1 stopped (SIGTERM); serve 2 with the course's plant and
#    `--plant no-start-check` where the help offers it, so that a start
#    with no cut held leaves eviction not allowed (ch_s2_plant,
#    start-check.txt), and --lease-ttl-s CH_HOLD_LEASE_S takes the device
#    over, and up to 30 s for a status
#    with upload_state idle (status-s2.txt: its uploader has stepped, with
#    no cut to check); the bytes to write, WANT: the bound less the state
#    and serve 2's image, CH_OVER_MB more, in whole 4 MiB files, refused
#    as the rig's where the since-cut regions with WANT would not be
#    within the share; the store taken down; the pool imported (hold.tsv);
#    a writer of WANT bytes in new 4 MiB files n1.. (never one written
#    twice), no sync; the store brought back CH_HELD_S after the first
#    status with a write held, at once where the volume is no longer
#    serving or the writer ended, or CH_HOLD_WAIT_S after it went down
#    after the writer began (12 s, 24 s on arm64, as cfloor's CH_DOWN_S).
#    cfloor: `zpool scrub -w` (every block of the pool fetched before the
#    store goes), cache_past_bound read (work.tsv's past_before), the
#    store taken down (CUT_S3_DOWN), and a writer as fast as it can, no
#    sync, until CH_MORE_S after the status first says cache_past_bound
#    above past_before, or CH_DOWN_S after the store went down; the store
#    is brought back at CH_DOWN_S if the writer is still going, else as
#    it ends. CH_DOWN_S is short (12 s, 24 s on arm64) so that the
#    uploader's backoff, which doubles from 1 s while the store is down,
#    has not grown past the recovery's limit when the store returns.
#    In both, then `zpool sync`, and up to CH_BACK_S from the store's
#    return for a status with no overshoot (back.tsv; the check reads the
#    poll). The `zpool sync` after the writer must end 0 within CH_SYNC_S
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
#   fill.tsv (chold: the image before the filler, the share, the
#   filler, the image and cache_since_cut once committed); s1-drain.txt;
#   hold.tsv (chold: serve 2's image, since-cut regions, state, share,
#   upload_state and upload_eviction before the store went down, WANT, and
#   the import's seconds with the store down);
#   prescrub.rc; start-check.txt (planted or not offered);
# - status-s0.txt, status-work.txt, status-rest.txt, end-status.txt;
# - poll.tsv; files.tsv (NAME SHA-256 K, one a write); writer.err;
#   work.tsv (want, written, rc, ended yes, limit or stall, seconds,
#   first: the seconds the first commit took or none, start_ms, and for
#   cfloor past_before: cache_past_bound before the store went down, and
#   past_ms: when the writer first read it above that, or none; for
#   chold held_ms: when a write was first seen held, or none); store.tsv
#   (down, up_begin or up, the ms); restart.tsv (chold: stop_ms,
#   ready_ms); back.tsv (seconds from the store's return to no
#   overshoot, or none, and the limit);
# - pool-status.txt, zed.txt, digests.tsv, seed-want.sha256,
#   seed-read.sha256, seed-snap.txt, scrub.rc, scrub.out,
#   scrub-status.txt; prescrub.out;
# - sync.tsv: the sync after the writer (rc, seconds, limit);
#   rescue.tsv and rescue.log: the serve that took the device over after
#   the course was lost (ready yes or no, the export's status or none);
# - lost.txt: why the course ended early; verdicts.tsv; the seed's files.
#
# The names this file uses that cut-record.sh, cache-record.sh,
# cache-under-record.sh and bound-record.sh set are not visible to the
# linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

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
# chold's bound over the least, by default twice the copies' term (the
# share is then the floor and the labels plus the term: room for the
# committed image and the new blocks' regions; cfloor's is the least).
CH_EXTRA=${CUT_CH_EXTRA:-}
CH_FILES=16
CH_FILE_MB=4
CH_POLL_S=${CUT_CH_POLL_S:-0.1}
CH_STALL_S=${CUT_CH_STALL_S:-60}
CH_WORK_S=${CUT_CH_WORK_S:-1200}
CH_FIRST_S=${CUT_CH_FIRST_S:-300}
CH_REST_S=2
# cfloor: the store down CH_DOWN_S at most; the writer goes on CH_MORE_S
# past the fallback's entry; the return to the bound waited for
# CH_BACK_S from the store's return. The uploader's backoff doubles from
# 1 s while the store is down (1, 2, 4, 8, 16 s ...: after 180 s down
# its next try may be 128 s on), so the store is down no longer than
# keeps its wait under the recovery's limit (cache_hold_check.py's
# RECOVER_MS: 15 s, 30 s on arm64). chold's store is down at most
# CH_HOLD_WAIT_S with no write held, and CH_HELD_S after the first held.
case $(uname -m) in
    aarch64|arm64) CH_DOWN_DEFAULT=24; CH_HOLD_WAIT_DEFAULT=24 ;;
    *) CH_DOWN_DEFAULT=12; CH_HOLD_WAIT_DEFAULT=12 ;;
esac
CH_DOWN_S=${CUT_CH_DOWN_S:-$CH_DOWN_DEFAULT}
CH_MORE_S=${CUT_CH_MORE_S:-3}
CH_BACK_S=${CUT_CH_BACK_S:-600}
# chold (ch_hold): the volume, larger than the bound (record() in
# cut-record.sh serves the three with it); the committed image serve 1
# leaves, in % of the share (a pass starts at 95 %); the new blocks past
# the bound; serve 2's lease, longer than any outage here, so that it is
# never lost (a lost lease means no check to come, and the bound's
# writes would go past it, check 4.3); the store down CH_HELD_S after the
# first write seen held, CH_HOLD_WAIT_S at most; the filler committed
# once cache_since_cut is at or under CH_SETTLED with the uploader idle.
CH_HOLD_VDEV_MB=${CUT_CH_HOLD_VDEV_MB:-1536}
CH_COMMIT_PCT=${CUT_CH_COMMIT_PCT:-85}
CH_OVER_MB=${CUT_CH_OVER_MB:-64}
CH_HOLD_LEASE_S=600
CH_HELD_S=${CUT_CH_HELD_S:-2}
CH_HOLD_WAIT_S=${CUT_CH_HOLD_WAIT_S:-$CH_HOLD_WAIT_DEFAULT}
CH_SETTLED=$((64 << 20))
# The `zpool sync` after the writer (and the store's return): one that
# has not ended by then is held (a verdict, the course lost).
CH_SYNC_S=${CUT_CH_SYNC_S:-300}
# The parameters that keep every metaslab loaded from the import on.
CH_LOADED="metaslab_debug_load metaslab_debug_unload"
# The status's keys the poller keeps, in its columns' order after ms.
CH_KEYS="state age_ms cache_bound cache_floor cache_under_floor cache_used_image cache_used_copies cache_used_state cache_overshoot cache_overshoot_max cache_past_bound cache_hold cache_writes_held cache_writes_held_max cache_held_oldest_ms cache_since_cut cache_evictable cache_evicted cache_passes cache_fs_free cache_reserve cache_reads_waiting uploaded upload_state upload_wait_ms upload_errors upload_eviction cuts_held"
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
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$WORK/chold-probe" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$UNDER_OPT" 4096 \
        > "$CDIR/probe.out" 2> "$CDIR/probe.err" || rc=$?
    echo "$rc" > "$CDIR/probe.rc"
    rm -rf "${WORK:?}/chold-probe"
    least=$(cat "$CDIR/probe.out" "$CDIR/probe.err" | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1)
    [ -n "$least" ] || rig_error "the create's refusal of $UNDER_OPT 4096 named no least bound: $(tail -n 2 "$CDIR/probe.err")"
    echo "$least" > "$CDIR/least.txt"
    bound=$((least + extra))
    echo "$bound" > "$CDIR/bound.txt"
    rc=0
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$UNDER_OPT" "$bound" \
        > "$CDIR/create.out" 2> "$CDIR/create.err" || rc=$?
    echo "$rc" > "$CDIR/create.rc"
    [ "$rc" = 0 ] || rig_error "skyzfsd create $UNDER_OPT $bound ended $rc: $(tail -n 2 "$CDIR/create.err")"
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
# chold, serve 1: every block of the pool fetched (`zpool scrub -w`), a
# filler that brings the image to CH_COMMIT_PCT % of the share, synced,
# and up to CH_FIRST_S for it to be committed (ch_settled). The image is
# then committed blocks, all present and none evicted: no pass starts
# under 95 % of the share. fill.tsv: the figures.
ch_commit_fill() {
    local rc=0 st image share fill
    lim 900 zpool scrub -w "$POOL" > "$CDIR/prescrub.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/prescrub.rc"
    st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
    image=$(sed -n 's/^cache_used_image //p' <<< "$st" | head -n 1)
    share=$(ch_share <<< "$st")
    [[ $image =~ ^[0-9]+$ ]] && [[ $share =~ ^[0-9]+$ ]] || rig_error "no cache_used_image or share in a status before the filler"
    fill=$(( (share * CH_COMMIT_PCT / 100 - image) >> 20 ))
    [ "$fill" -gt 0 ] || rig_error "the image $image is at $CH_COMMIT_PCT % of the share $share already: no room for the filler"
    dd if=/dev/urandom of="$MNT/fill" bs=1M count="$fill" status=none || rig_error "writing the filler failed"
    lim 120 zpool sync "$POOL" > /dev/null 2>&1 || rig_error "zpool sync after the filler failed"
    ch_settled || rig_error "the filler was not committed $CH_FIRST_S s on: cache_since_cut over $CH_SETTLED or the uploader not idle"
    printf 'image_before\t%s\nshare\t%s\nfill\t%s\nimage\t%s\nsince_cut\t%s\npasses\t%s\n' "$image" "$share" \
        "$((fill << 20))" "$(ch_get cache_used_image)" "$(ch_get cache_since_cut)" "$(ch_get cache_passes)" > "$CDIR/fill.tsv"
    log "$NAME: the image committed at $CH_COMMIT_PCT % of the share ($fill MiB of filler)"
}
# chold: serve 1 let go with no cut held (the export, the drain, SIGTERM),
# serve 2 with PLANT... and a lease of CH_HOLD_LEASE_S taking the device
# over with the store up (restart.tsv: the ms before serve 1's stop and
# after serve 2 came ready; the polls between see no server and the check
# does not judge them), and up to 30 s for a status (status-s2.txt)
# with upload_state idle: its uploader has taken the lease and stepped,
# with no cut to check, so a check is to come and eviction is not allowed
# (it is allowed only by a check of a cut).
ch_restart() {
    local _i
    export_pool
    drain s1-drain.txt idle 1
    cp "$RDIR/s1-drain.txt" "$CDIR/s1-drain.txt"
    printf 'stop_ms\t%s\n' "$(ch_now)" > "$CDIR/restart.tsv"
    cache_stop 1
    SERVE_ARGS=("$@" --lease-ttl-s "$CH_HOLD_LEASE_S")
    serve_start 2
    printf 'ready_ms\t%s\n' "$(ch_now)" >> "$CDIR/restart.tsv"
    for _i in $(seq 1 120); do
        ch_status s2
        grep -qx 'upload_state idle' "$CDIR/status-s2.txt" && break
        sleep 0.25
    done
}
# chold: from status-s2.txt, the bytes to write (CH_WANT): the
# bound less the state and the image, CH_OVER_MB more, in whole files.
# The rig's error where the since-cut regions with WANT and CH_OVER_MB
# more would pass the share: such writes go past the bound by the
# fallback (check 4.2), and the case is not reached.
ch_want() {
    local st image since state share bound want v
    st=$(cat "$CDIR/status-s2.txt")
    image=$(sed -n 's/^cache_used_image //p' <<< "$st" | head -n 1)
    since=$(sed -n 's/^cache_since_cut //p' <<< "$st" | head -n 1)
    state=$(sed -n 's/^cache_used_state //p' <<< "$st" | head -n 1)
    share=$(ch_share <<< "$st")
    bound=$(cat "$CDIR/bound.txt")
    for v in "$image" "$since" "$state" "$share"; do
        [[ $v =~ ^[0-9]+$ ]] || rig_error "status-s2.txt lacks cache_used_image, cache_since_cut, cache_used_state or the bound"
    done
    want=$(( bound - state - image + (CH_OVER_MB << 20) ))
    want=$(( (want + (CH_FILE_MB << 20) - 1) / (CH_FILE_MB << 20) * (CH_FILE_MB << 20) ))
    [ $((since + want + (CH_OVER_MB << 20))) -le "$share" ] \
        || rig_error "serve 2's since-cut regions $since with $want bytes to write and $CH_OVER_MB MiB more pass the share $share: the bound's hold cannot be reached (image $image, state $state, bound $bound)"
    CH_WANT=$want
}
# KIND: serve 2's plant (CH_S2_PLANT) and start-check.txt. A cache
# volume restarted with no cut held allows eviction at its start where
# the daemon has the uploader's start check (#267); `--plant
# no-start-check` (test hooks) keeps it not allowed until a cut's check,
# the case this course is for. Where the help offers it, serve 2 has it:
# chold alone, choldhe and choldnw after their own plant (--plant is
# repeatable where no-start-check is offered, #267). Where it does not,
# serve 2 has the course's own plant alone (a daemon with no start check
# needs none). start-check.txt: planted or not offered.
ch_s2_plant() {
    CH_S2_PLANT=()
    [ "$1" = plain ] || CH_S2_PLANT=("$CH_PLANT_OPT" "$1")
    if ch_plant_known no-start-check; then
        CH_S2_PLANT+=("$CH_PLANT_OPT" no-start-check)
        echo planted > "$CDIR/start-check.txt"
    else
        echo "not offered" > "$CDIR/start-check.txt"
    fi
}
# PLANT...: chold, the bound's hold (the header). Serve 1's first commit,
# the committed image, serve 2 with PLANT, WANT, the store down, the
# import, the writer of new files and its watch (ch_work hold). hold.tsv:
# serve 2's figures before the store went down, WANT, the import's
# seconds. 1 where the course was lost (ch_work).
ch_hold() {
    local first want t
    first=$(ch_first_commit)
    [ "$first" != none ] || cache_verdict first_commit "cache_since_cut was not within the share $CH_FIRST_S s after serve 1 came ready, the store up: no first commit"
    ch_commit_fill
    ch_restart "$@"
    ch_want
    want=$CH_WANT
    ch_store down
    t=$SECONDS
    import_pool
    printf 'image\t%s\nsince_cut\t%s\nstate\t%s\nshare\t%s\nupload_state\t%s\nupload_eviction\t%s\nwant\t%s\nimport_s\t%s\n' \
        "$(sed -n 's/^cache_used_image //p' "$CDIR/status-s2.txt" | head -n 1)" \
        "$(sed -n 's/^cache_since_cut //p' "$CDIR/status-s2.txt" | head -n 1)" \
        "$(sed -n 's/^cache_used_state //p' "$CDIR/status-s2.txt" | head -n 1)" \
        "$(ch_share < "$CDIR/status-s2.txt")" \
        "$(sed -n 's/^upload_state //p' "$CDIR/status-s2.txt" | head -n 1)" \
        "$(sed -n 's/^upload_eviction //p' "$CDIR/status-s2.txt" | head -n 1)" \
        "$want" "$((SECONDS - t))" > "$CDIR/hold.tsv"
    log "$NAME: serve 2 with the store down, the pool imported; $want bytes of new files to write"
    ch_work hold "$want" "$first"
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
# (CUT_S3_UP; nothing where it is not down); store.tsv has the ms each
# step ended, and up_begin the ms before CUT_S3_UP ran: MinIO answers
# from some time after it, before up (CUT_S3_UP waits for its health
# check), and the check ends the outage at up_begin.
ch_store() {
    case $1 in
    down)
        S3_IS_DOWN=1
        bash -c "$S3_DOWN" >> "$CDIR/store.log" 2>&1 || rig_error "CUT_S3_DOWN failed: $(tail -n 2 "$CDIR/store.log")" ;;
    up)
        [ -n "$S3_IS_DOWN" ] || return 0
        printf 'up_begin\t%s\n' "$(ch_now)" >> "$CDIR/store.tsv"
        bash -c "$S3_UP" >> "$CDIR/store.log" 2>&1 || rig_error "CUT_S3_UP failed: $(tail -n 2 "$CDIR/store.log")"
        S3_IS_DOWN="" ;;
    *) rig_error "no store step $1" ;;
    esac
    printf '%s\t%s\n' "$1" "$(ch_now)" >> "$CDIR/store.tsv"
}
# The writer (in the background), each file's SHA-256 kept. chold: new
# 4 MiB files n1.. (none written twice: each allocates), until WANT bytes.
# cfloor: 4 MiB files h0..h15 in turn, until the status has said
# cache_past_bound above BASE (its read before the store went down)
# CH_MORE_S before, or the time is DEADLINE. Neither syncs nor waits. Its
# exit: 3 a write failed, 5 the rig's temporary file.
ch_writer() {
    local family=$1 want=$2 deadline=$3 base=${4:-0} w=0 k=0 n s tmp=$WORK/chold-w.tmp past=0 pb
    while :; do
        if [ "$family" = hold ]; then
            [ "$w" -lt "$want" ] || break
        else
            [ "$SECONDS" -lt "$deadline" ] || break
            [ "$past" = 0 ] || [ $((SECONDS - past)) -lt "$CH_MORE_S" ] || break
        fi
        k=$((k + 1))
        if [ "$family" = hold ]; then n=n$k; else n=h$((k % CH_FILES)); fi
        head -c $((CH_FILE_MB << 20)) /dev/urandom > "$tmp" || exit 5
        s=$(sha256sum < "$tmp")
        cp "$tmp" "$MNT/$n" || { echo "writing $n failed" >&2; exit 3; }
        printf '%s\t%s\t%s\n' "$n" "${s%% *}" "$k" >> "$CDIR/files.tsv"
        w=$((w + (CH_FILE_MB << 20)))
        echo "$w" > "$CDIR/work-written.txt"
        if [ "$family" = floor ] && [ "$past" = 0 ]; then
            pb=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null | sed -n 's/^cache_past_bound //p' | head -n 1) || pb=""
            if [[ $pb =~ ^[0-9]+$ ]] && [ "$pb" -gt "$base" ]; then past=$SECONDS; ch_now > "$CDIR/work-past.txt"; fi
        fi
    done
    rm -f "$tmp"
}
# FAMILY WANT [FIRST]: the writer and its watch; work.tsv says how it
# ended. cfloor: the first commit, the scrub, past_before and the store
# taken down here, the store brought back CH_DOWN_S after. chold (ch_hold
# took the store down; FIRST is its first commit's seconds): the store
# brought back CH_HELD_S after the first status with a write held (its ms
# is work.tsv's held_ms), at once where the status says the volume is not
# serving (the plant hold-error), or CH_HOLD_WAIT_S after the writer
# began with none held, whether or not the writer has ended by then (its
# writes are buffered: the hold can come after it). 1 where the writer
# was held (nothing written CH_STALL_S with the store up) or had not
# ended CH_WORK_S on: a verdict, lost.txt.
ch_work() {
    local family=$1 want=$2 t0 deadline last=-1 last_t how=yes rc=0 cur first start_ms store=up base=none
    local held_ms=none held_t=0 st n state
    rm -f "$CDIR/work-written.txt" "$CDIR/work-past.txt"
    : > "$CDIR/files.tsv"
    if [ "$family" = hold ]; then
        first=$3; store=down
    else
        first=$(ch_first_commit)
        [ "$first" != none ] || cache_verdict first_commit "cache_since_cut was not within the share $CH_FIRST_S s after serve 1 came ready, the store up: no first commit"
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
        # chold: a writer that ended (its writes buffered, not yet synced)
        # with the store down leaves the watch on: the hold, its CH_HELD_S
        # and the store's return as while it writes.
        if ! kill -0 "$WRITER" 2>/dev/null; then
            [ "$family" = hold ] && [ "$store" = down ] || break
        fi
        if [ "$store" = down ] && [ "$family" = hold ]; then
            st=$(timeout 5 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
            n=$(sed -n 's/^cache_writes_held //p' <<< "$st" | head -n 1)
            state=$(sed -n 's/^state //p' <<< "$st" | head -n 1)
            if [ "$held_ms" = none ] && [[ $n =~ ^[1-9][0-9]*$ ]]; then held_ms=$(ch_now); held_t=$SECONDS; fi
            if { [ "$held_ms" != none ] && [ $((SECONDS - held_t)) -ge "$CH_HELD_S" ]; } \
                || { [ -n "$state" ] && [ "$state" != serving ]; } || [ $((SECONDS - t0)) -ge "$CH_HOLD_WAIT_S" ]; then
                ch_store up; store=up; last_t=$SECONDS
                log "$NAME: the store brought back: a write first seen held at $held_ms, the state ${state:-unread}"
            fi
        elif [ "$store" = down ] && [ $((SECONDS - t0)) -ge "$CH_DOWN_S" ]; then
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
    printf 'want\t%s\nwritten\t%s\nrc\t%s\nended\t%s\nseconds\t%s\nfirst\t%s\nstart_ms\t%s\npast_before\t%s\npast_ms\t%s\nheld_ms\t%s\n' \
        "$want" "$(cat "$CDIR/work-written.txt" 2>/dev/null || echo 0)" "$rc" "$how" "$((SECONDS - t0))" "$first" \
        "$start_ms" "$base" "$(cat "$CDIR/work-past.txt" 2>/dev/null || echo none)" "$held_ms" > "$CDIR/work.tsv"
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
# Up to CH_BACK_S from the store's return for a status with no overshoot,
# no write held, and used (image, copies and state) at or under the
# bound; back.tsv: the ms from the store's return (up) to that read, its
# used, or none.
ch_back() {
    local up st over held used t0=$SECONDS got=none ms=none bound
    up=$(awk -F '\t' '$1 == "up" { v = $2 } END { print v }' "$CDIR/store.tsv" 2>/dev/null)
    bound=$(cat "$CDIR/bound.txt" 2>/dev/null)
    while [ $((SECONDS - t0)) -lt "$CH_BACK_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        over=$(sed -n 's/^cache_overshoot //p' <<< "$st" | head -n 1)
        held=$(sed -n 's/^cache_writes_held //p' <<< "$st" | head -n 1)
        used=$(awk '$1 ~ /^cache_used_(image|copies|state)$/ { n++; u += $2 } END { if (n == 3) print u }' <<< "$st")
        if [ "$over" = 0 ] && [ "${held:-0}" = 0 ] && [ -n "$used" ] && [[ $bound =~ ^[0-9]+$ ]] && [ "$used" -le "$bound" ]; then
            ms=$(( $(ch_now) - ${up:-0} )); got=$((ms / 1000)); break
        fi
        sleep 0.5
    done
    printf 'seconds\t%s\nms\t%s\nused\t%s\nlimit\t%s\nup_ms\t%s\n' "$got" "$ms" "${used:-none}" "$CH_BACK_S" "${up:-none}" > "$CDIR/back.tsv"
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
# it serves whoever holds the lease), the kernel hands it the held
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
    local kind family extra=0 plant=()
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
    [ "$family" = floor ] || extra=${CH_EXTRA:-$((2 * $(ch_term $((VDEV_MB << 20)))))}
    ch_create "$extra"
    if [ "$kind" = no-fallback ]; then
        # Under the floor: the node's own value again (cunder's raise).
        cat "$CDIR/dirty-0.txt" > "$ZFS_PARAMS/$UNDER_PARAM" || rig_error "putting $UNDER_PARAM back failed"
    fi
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-serve.txt" || rig_error "reading $UNDER_PARAM failed"
    # chold's plant is serve 2's (ch_hold): serve 1 only fills the image.
    SERVE_ARGS=()
    [ "$family" = hold ] || SERVE_ARGS=("${plant[@]}")
    serve_start 1
    import_pool
    ch_status s0
    ch_poll_start
    if [ "$family" = hold ]; then
        ch_s2_plant "$kind"
        if ! ch_hold "${CH_S2_PLANT[@]}"; then ch_lost; return 0; fi
    elif ! ch_work floor 0; then
        ch_lost; return 0
    fi
    ch_store up
    ch_status work
    if ! ch_sync; then ch_lost; return 0; fi
    ch_back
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
    drain end-drain.txt idle 1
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
