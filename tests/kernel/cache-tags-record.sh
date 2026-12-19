# shellcheck shell=bash
# The cache rig's course chtags and its control chtagsc (M3.8;
# docs/skyzfs-m3-notes.md, "M3.8: design note", item 5, "Tags or depth:
# the depth", item 6, step 7 as built in #259, and the rig plan, item 7).
# cache_tags_check.py (handed the courses by cache_check.py, the rig's
# CUT_CHECK) judges what they leave. Sourced by cut-record.sh after
# cache-full-record.sh; it uses cache-record.sh's seed and verdicts,
# cache-under-record.sh's names of the bound and the parameter, and
# bound-record.sh's zfs_tune. Called by name (rec_chtags, rec_chtagsc).
#
# The question (item 5): a write the bound holds keeps its tag, so the
# held writes must not take every tag of the device, or the reads of
# present blocks wait behind them. M3.8a saw 346 writes outstanding to a
# held device (dm-delay's count). The depth was ruled from
# zfs_vdev_max_active and not from a measurement: a bounded cache volume
# serves at the next power of two at or above it, at least 64 and at most
# 256 (#259). This course holds writes by the bound on the real daemon,
# takes ZFS as far towards more writes outstanding than that depth as
# its parameters go, and measures the reads of present blocks meanwhile.
#   chtags   serve 2 at the depth the daemon sizes (256 at the module's
#            default zfs_vdev_max_active of 1000);
#   chtagsc  the control: serve 2 forced to `--depth CT_CTL_DEPTH` (1),
#            so that the held writes take every tag; the reads' stall
#            must be caught. One held write takes the only tag, so the
#            control is made whenever the bound holds a write. Deeper was
#            not filled: 16 held at most 6 (run 48954246662), 4 held 2
#            (runs 48977096125 and 48992858259), and eight O_DIRECT
#            writers in place of the four buffered ones (86bbce16, then
#            reverted) held 2 as well. While the bound holds the syncing
#            group, the writes at the device are that group's alone (5
#            in ZFS, 2 requests, at depth 4; syncq_write 0): a new write
#            needs the next group, and (a reading of ZFS, not shown
#            here) dmu_tx_assign waits for the stuck sync once the dirty
#            maximum is reached, O_DIRECT included.
#            How many of the group's writes are past the bound at once
#            grows with the depth (2, 6, 48), never to it here.
# Whether the run had more writes outstanding than 256 is said (the
# check's `reached`) and not forced: runs 48954246662 and 48969033425
# had a few tens (the lead's ruling on #260).
#
# Not here: postgres under tpcb. The design note's check names tpcb; this
# course drives four sequential writers and a reader of present blocks,
# and the tpcb leg is in G2's exit run (M3.9), which has postgres.
#
# More than 256 writes outstanding. At ZFS's own defaults the vdev queue
# keeps at most zfs_vdev_async_write_max_active (10) of a group's writes
# active, and a ublk request is up to 1 MiB, so ZFS has a few tens of
# writes at the device. M3.8a's counts were dm-delay's bios above a loop
# device, not requests: the 346 was one 24.04 machine (run 48454216958,
# fresh pool with a log device, small writes each with a flush, not seen
# again on a rerun; 11 in the other five), and with #238's later count
# 595 to 689 on a 64 GiB or aged pool. zfs_vdev_max_active (1000) is the
# premise the depth was sized from; the course takes ZFS there:
# zfs_vdev_async_write_max_active and _min_active set to CT_ACTIVE
# (1000), the allocation throttle off (CT_TUNE_OPT), zfs_dirty_data_max to CT_D
# (128 MiB, also what the floor is made of) and zfs_dirty_data_sync_percent
# to CT_SYNC_PCT (80), so that a group is about 100 MiB of 128 KiB
# writes (the non-rotating aggregation limit), all issued at once. The
# writes ZFS has active are read from `zpool iostat -q`, beside the
# device's own count (/sys/block/DEV/inflight). tune.txt records each
# parameter, before and as set.
#
# The bound's hold that lasts (item 1, check 4.3): over the bound, the
# regions written since the last committed cut within the image's share,
# eviction not allowed and a check to come. After a start eviction is not
# allowed until the uploader's first check (upload_eviction not_told),
# and the driver says a check is to come at its first step, before it
# has a cut. Since #267 a restart with no cut held makes a start check
# of the recorded base, which allows eviction with the store up: serve 2
# is served with `--plant no-start-check` (a test-hooks build;
# cache_start_plant, start-plant.txt), which keeps the state before
# that check, where the daemon offers it (a daemon from before #267
# makes no start check). So: serve 2 is started with object storage up, takes the
# lease and steps (lease held, upload_state idle, upload_eviction
# not_told: premise.tsv), then the store is taken down (CUT_S3_DOWN) and
# only then is the pool imported. The import's groups are cut and held,
# and the check of the first cannot read object storage: eviction stays
# not allowed and a check is to come for as long as the store is down.
# The image was filled in serve 1 to CT_FILL_PCT of the share with data
# that stays live (the ballast), and committed, so that the regions
# written since the last committed cut are few at serve 2's start; the
# room left to the bound (the rest of the share and the copies' term) is
# written by serve 2's writers into new blocks, and then the bound holds.
# Every block the import, the reader and the scrub-less writers read was
# written or read in serve 1 (the `zpool scrub -w` before its export):
# with the store down a read of an absent block waits for the store, and
# the check makes that the rig's error (cache_reads_waiting).
#
# Each course:
# 1. The seed (cache_seed): a pool on the complete volume cut-NAME, two
#    rounds of files, exported, uploaded, its serve stopped and its
#    device detached. The course's volume is CT_VDEV_MB (4 GiB).
# 2. The parameters (above), read back.
# 3. A create with a bound far under any floor (the probe), whose words
#    name the least bound M; the cache volume at VOL with the bound
#    M + CT_EXTRA. Serve 1 (the daemon's depth), the pool imported, a
#    status (s1), the poller every CT_POLL_S into poll.tsv (a header
#    naming the columns, then a row a read, its ms from bash's clock), up
#    to CT_FIRST_S for the first commit to clear the since-cut regions a
#    new state names (first.txt).
# 4. The ballast: the dataset POOL/cold (primarycache=metadata, so that
#    every read of it reaches the device) with cold.bin of CT_COLD_MB,
#    then files of CT_BALLAST_MB in POOL/b, a `zpool sync` after each,
#    until cache_used_image is CT_FILL_PCT of the share (ballast.tsv; not
#    reached within the pool's room is the rig's error). `zpool scrub -w`
#    (every live block present), a status (filled), the export, the
#    drain (fill-drain.txt: every cut uploaded and let go), serve 1
#    stopped with SIGTERM (exit 0) and its device detached, so that
#    serve 2 adds a device of its own depth.
# 5. Serve 2: chtags with no option, chtagsc with --depth CT_CTL_DEPTH,
#    each with the start check's plant where the daemon offers it.
#    Up to CT_PREMISE_S for the premise (above; premise.tsv, else the
#    rig's error), a status (s2), the device's nr_requests and
#    zfs_vdev_max_active (vdev.txt). The store down (store.tsv), the pool
#    imported, the reader (cache_tags_check.py reader: 128 KiB at random
#    offsets of cold.bin, one at a time, each read's begin and end in ms
#    into reads.tsv, and, where a read has not ended in 2 s, the
#    kernel's stack of the reading thread into reader-stack.txt), the
#    queue sampler every CT_POLL_S (queue.tsv: ms, the device's inflight
#    reads and writes, `zpool iostat -q -H -p`'s row; its header in
#    iostat-head.txt), and CT_WRITERS writers of CT_FILE_MB files into
#    POOL/w, new files only, up to CT_WRITE_MB in all (files.tsv). Up to
#    CT_HOLD_WAIT_S for a status with cache_hold `bound` (hold.tsv), then
#    CT_HOLD_S more with the store down; the store back.
# 6. The writers asked to stop: they must end within CT_END_S of the
#    store's return (work.tsv), else the course is lost (lost.txt: serve
#    killed with -9, one with no option takes the device over to export
#    the pool, rescue.tsv). Up to CT_RELEASE_S for a status with no
#    write held (release.tsv), CT_RELEASE_PAD_S more, then the reader
#    (its stop's ms in reader-stop.tsv) and the sampler stopped, `zpool
#    sync` within CT_SYNC_S (sync.tsv), a status (work), `zpool status
#    -p`, the export and an import, every file the writers wrote and
#    cold.bin read back against their digests (digests.tsv), `zpool scrub
#    -w`, `zpool status -p` again, the export, the drain (end-status.txt),
#    the poller stopped.
#
# Its files are in DIR/t:
# - kind.txt (sized or forced); arch.txt; size.txt; serve-args.txt;
#   start-plant.txt (no-start-check, or `not offered`), start-help.txt;
# - dirty-0.txt, dirty.txt: zfs_dirty_data_max before and as set;
#   tune.txt: PARAM BEFORE SET for each of CT_TUNE; probe.{out,err,rc},
#   least.txt, bound.txt, create.{out,err,rc}; first.txt;
# - ballast.tsv (files, image, share, want, reached); status-LABEL.txt
#   (s1, filled, s2, work), fill-drain.txt, end-status.txt;
# - premise.tsv (lease, upload_state, upload_eviction, seconds); vdev.txt
#   (nr_requests, max_active, dev); store.tsv (down or up, the ms);
# - poll.tsv; queue.tsv, iostat-head.txt; reads.tsv, reader.err,
#   reader.rc, reader-stack.txt, reader-stop.tsv; release.tsv; hold.tsv (held_ms or none, wait_s,
#   up_ms); files.tsv (NAME SHA-256), writer-K.err; work.tsv (rc of each
#   writer, ended yes or limit, seconds after the store's return,
#   written bytes);
# - sync.tsv, pool-status.txt, digests.tsv, scrub.rc, scrub.out,
#   scrub-status.txt; lost.txt, rescue.tsv and rescue.log where the
#   course was lost; verdicts.tsv; the seed's files.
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

# --- The daemon's names. Fix them here and in cache_tags_check.py
# together. ---
CT_DEPTH_OPT=--depth
CT_CTL_DEPTH=1
# COURSE -> its kind: sized (the depth the daemon sizes) or forced (the
# control's).
ct_kind() {
    case $1 in
        chtags) echo sized ;;
        chtagsc) echo forced ;;
        *) return 1 ;;
    esac
}

# --- The course's own figures. ---
CT_VDEV_MB=${CUT_CT_VDEV_MB:-4096}
CT_D=${CUT_CT_D:-$((128 << 20))}
CT_SYNC_PCT=${CUT_CT_SYNC_PCT:-80}
CT_ACTIVE=${CUT_CT_ACTIVE:-1000}
# PARAM:VALUE, set in this order (the max before the min).
CT_TUNE="zfs_dirty_data_sync_percent:$CT_SYNC_PCT zfs_vdev_async_write_max_active:$CT_ACTIVE zfs_vdev_async_write_min_active:$CT_ACTIVE"
# The allocation throttle off (the lead's ruling, after run 48954246662
# kept ZFS to 53 to 60 writes active with the class at 1000): set where
# the module has the parameter, `absent` in tune.txt where it has not
# (their names moved between OpenZFS releases).
CT_TUNE_OPT=${CUT_CT_TUNE_OPT-zio_dva_throttle_enabled:0 zfs_vdev_queue_depth_pct:100000 zfs_vdev_def_queue_depth:1000}
# The bound over the least: the share is then the least's share plus it.
# Wide, because the hold needs the regions written since the last
# committed cut within the share when the bound is reached, and ZFS's
# metadata touches 4 MiB regions all over the device.
CT_EXTRA=${CUT_CT_EXTRA:-$((1024 << 20))}
CT_FILL_PCT=${CUT_CT_FILL_PCT:-80}
CT_COLD_MB=64
CT_BALLAST_MB=16
CT_POLL_S=${CUT_CT_POLL_S:-0.2}
CT_FIRST_S=${CUT_CT_FIRST_S:-300}
CT_PREMISE_S=60
CT_WRITERS=4
CT_FILE_MB=8
CT_WRITE_MB=${CUT_CT_WRITE_MB:-1280}
CT_HOLD_WAIT_S=${CUT_CT_HOLD_WAIT_S:-300}
CT_HOLD_S=${CUT_CT_HOLD_S:-60}
CT_END_S=${CUT_CT_END_S:-600}
# After the writers end, up to CT_RELEASE_S for a status with
# cache_writes_held 0 (the hold's end as the check reads it), then
# CT_RELEASE_PAD_S more, before the reader is stopped: the reads must
# cover the hold to its end (review of #260, B2).
CT_RELEASE_S=${CUT_CT_RELEASE_S:-300}
CT_RELEASE_PAD_S=${CUT_CT_RELEASE_PAD_S:-3}
CT_SYNC_S=${CUT_CT_SYNC_S:-300}
# The status's keys the poller keeps, in its columns' order after ms.
CT_KEYS="state age_ms depth cache_bound cache_used_image cache_used_copies cache_used_state cache_hold cache_writes_held cache_writes_held_max cache_held_oldest_ms cache_since_cut cache_past_bound cache_overshoot cache_fetches cache_reads_waiting upload_state upload_eviction lease uploaded"
CT_POLL=""; CT_QUEUE=""; CT_READER=""; CT_WRITERS_PIDS=""
for r in $RECS; do
    [[ " $CTAGS_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || { echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; }
done

# The time in ms since the epoch, from bash's clock (#253).
ct_now() { local t=${EPOCHREALTIME/[^0-9]/}; echo $((10#$t / 1000)); }
ct_status() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-$1.txt" 2>&1 || true
}
# The status on stdin -> one row of CT_KEYS, each empty where absent.
ct_row() {
    awk -v keys="$CT_KEYS" 'BEGIN { n = split(keys, k, " ") }
        { if (!($1 in v)) { v[$1] = $0; sub(/^[^ ]* /, "", v[$1]) } }
        END { for (i = 1; i <= n; i++) printf "%s%s", (k[i] in v ? v[k[i]] : ""), (i < n ? "\t" : "\n") }'
}
ct_poll_start() {
    rm -f "$WORK/ct.poll.stop"
    printf 'ms\t%s\n' "$(tr ' ' '\t' <<< "$CT_KEYS")" > "$CDIR/poll.tsv"
    (
        local st t
        while [ ! -e "$WORK/ct.poll.stop" ]; do
            t=$(ct_now)
            st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || true
            printf '%s\t%s\n' "$t" "$(ct_row <<< "$st")"
            sleep "$CT_POLL_S"
        done
    ) >> "$CDIR/poll.tsv" 2>/dev/null &
    CT_POLL=$!
}
ct_poll_stop() {
    [ -n "$CT_POLL" ] || return 0
    touch "$WORK/ct.poll.stop"
    wait "$CT_POLL" 2>/dev/null || true
    CT_POLL=""
}
# The queue sampler: the device's inflight reads and writes and the
# pool's queues (`zpool iostat -q`), each under lim (a pool command may
# not return while writes are held: it is left behind, and that sample
# has no row).
ct_queue_start() {
    local dev=${DEV##*/}
    rm -f "$WORK/ct.queue.stop"
    lim 10 zpool iostat -q -p "$POOL" > "$CDIR/iostat-head.txt" 2>&1 || true
    printf 'ms\tinflight\tiostat\n' > "$CDIR/queue.tsv"
    (
        local t i q
        while [ ! -e "$WORK/ct.queue.stop" ]; do
            t=$(ct_now)
            i=$(tr -s ' \t' ' ' < "/sys/block/$dev/inflight" 2>/dev/null | sed 's/^ //; s/ $//') || i=""
            q=""
            if lim 5 zpool iostat -q -H -p "$POOL" > "$WORK/ct.iostat" 2>/dev/null; then
                q=$(head -n 1 "$WORK/ct.iostat" | tr '\t' ' ')
            fi
            printf '%s\t%s\t%s\n' "$t" "$i" "$q"
            sleep "$CT_POLL_S"
        done
    ) >> "$CDIR/queue.tsv" 2>/dev/null &
    CT_QUEUE=$!
}
ct_queue_stop() {
    [ -n "$CT_QUEUE" ] || return 0
    touch "$WORK/ct.queue.stop"
    wait "$CT_QUEUE" 2>/dev/null || true
    CT_QUEUE=""
}
ct_reader_start() {
    rm -f "$WORK/ct.reader.stop"
    : > "$CDIR/reads.tsv"
    ( rc=0; python3 -I "$HERE/cache_tags_check.py" reader "$MNT/cold/cold.bin" "$CDIR/reads.tsv" \
          "$WORK/ct.reader.stop" "$CDIR/reader-stack.txt" 2> "$CDIR/reader.err" || rc=$?
      echo "$rc" > "$CDIR/reader.rc" ) &
    CT_READER=$!
}
# Up to 60 s for the reader to end once asked; one still in a read then
# is left (its reads.tsv says how far it got) and reader.rc says `limit`.
ct_reader_stop() {
    local _i
    [ -n "$CT_READER" ] || return 0
    printf 'stop_ms\t%s\n' "$(ct_now)" > "$CDIR/reader-stop.tsv"
    touch "$WORK/ct.reader.stop"
    for _i in $(seq 1 240); do kill -0 "$CT_READER" 2>/dev/null || break; sleep 0.25; done
    if kill -0 "$CT_READER" 2>/dev/null; then
        echo limit > "$CDIR/reader.rc"
    else
        wait "$CT_READER" 2>/dev/null || true
    fi
    CT_READER=""
}
# The courses' own cleanup (cut-record.sh's AT_CLEANUP).
ct_cleanup() {
    local p
    touch "$WORK/ct.poll.stop" "$WORK/ct.queue.stop" "$WORK/ct.reader.stop" "$WORK/ct.writer.stop"
    for p in $CT_POLL $CT_QUEUE $CT_READER $CT_WRITERS_PIDS; do kill "$p" 2>/dev/null; done
}
# The parameters (step 2): each of CT_TUNE set with zfs_tune, read back,
# then each of CT_TUNE_OPT where the module has it (else `absent`);
# tune.txt keeps PARAM BEFORE SET. A parameter the module does not have,
# or that does not read back as set, is the rig's error.
ct_tune() {
    local pv p v before
    : > "$CDIR/tune.txt"
    for pv in $CT_TUNE; do
        p=${pv%%:*}; v=${pv#*:}
        before=$(cat "$ZFS_PARAMS/$p" 2>/dev/null) || rig_error "no ZFS module parameter $p"
        zfs_tune "$p" "$v"
        [ "$(cat "$ZFS_PARAMS/$p")" = "$v" ] || rig_error "$p reads $(cat "$ZFS_PARAMS/$p") after it was set to $v"
        printf '%s\t%s\t%s\n' "$p" "$before" "$v" >> "$CDIR/tune.txt"
    done
    for pv in $CT_TUNE_OPT; do
        p=${pv%%:*}; v=${pv#*:}
        if ! before=$(cat "$ZFS_PARAMS/$p" 2>/dev/null); then
            printf '%s\tabsent\t-\n' "$p" >> "$CDIR/tune.txt"
            continue
        fi
        zfs_tune "$p" "$v"
        [ "$(cat "$ZFS_PARAMS/$p")" = "$v" ] || rig_error "$p reads $(cat "$ZFS_PARAMS/$p") after it was set to $v"
        printf '%s\t%s\t%s\n' "$p" "$before" "$v" >> "$CDIR/tune.txt"
    done
}
# The copies' term of the volume's size: state::default_bound, 1/256 of
# it and 256 MiB at least.
ct_term() { local c=$(($1 / 256)); [ "$c" -ge 268435456 ] || c=268435456; echo "$c"; }
# The probe, then the volume at VOL with the bound the least plus EXTRA.
ct_create() {
    local extra=$1 rc=0 least bound
    rm -rf "${WORK:?}/ct-probe"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$WORK/ct-probe" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$UNDER_OPT" 4096 \
        > "$CDIR/probe.out" 2> "$CDIR/probe.err" || rc=$?
    echo "$rc" > "$CDIR/probe.rc"
    rm -rf "${WORK:?}/ct-probe"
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
# The image's share of the bound from a status on stdin: the bound less
# the copies' term and cache_used_state; nothing where a field is missing.
ct_share() {
    awk -v size="$(cat "$CDIR/size.txt")" '$1 == "cache_bound" { b = $2 } $1 == "cache_used_state" { s = $2 }
        END { if (b == "" || s == "") exit; c = int(size / 256); if (c < 268435456) c = 268435456
              v = b - c - s; print (v > 0 ? v : 0) }'
}
# KEY from a status on stdin.
ct_key() { sed -n "s/^$1 //p" | head -n 1; }
# Up to CT_FIRST_S for cache_since_cut to be within the share: the second
# it took, or none.
ct_first_commit() {
    local st share since t0=$SECONDS
    while [ $((SECONDS - t0)) -lt "$CT_FIRST_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        share=$(ct_share <<< "$st")
        since=$(ct_key cache_since_cut <<< "$st")
        if [ -n "$share" ] && [ -n "$since" ] && [ "$since" -le "$share" ]; then
            echo $((SECONDS - t0)); return 0
        fi
        sleep 0.5
    done
    echo none
}
# FILE MB: MB of random bytes into FILE, its digest kept in files.tsv
# under its name relative to MNT. 1 where the copy failed.
ct_file() {
    local f=$1 mb=$2 tmp=$3 s
    head -c $((mb << 20)) /dev/urandom > "$tmp" || return 2
    s=$(sha256sum < "$tmp")
    cp "$tmp" "$f" || return 1
    printf '%s\t%s\n' "${f#"$MNT"/}" "${s%% *}" >> "${4:-$CDIR/files.tsv}"
}
# Step 4: cold.bin, then the ballast until cache_used_image reaches
# CT_FILL_PCT of the share; ballast.tsv.
ct_ballast() {
    local k=0 st image share want=none most reached=no tmp=$WORK/ct-b.tmp
    z 60 zfs create -o primarycache=metadata "$POOL/cold"
    z 60 zfs create "$POOL/b"
    ct_file "$MNT/cold/cold.bin" "$CT_COLD_MB" "$tmp" || rig_error "writing cold.bin failed"
    z 60 zpool sync "$POOL"
    # No more than 60 % of the pool in ballast: the writers need room.
    most=$(( (VDEV_MB * 60 / 100) / CT_BALLAST_MB ))
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        image=$(ct_key cache_used_image <<< "$st")
        share=$(ct_share <<< "$st")
        if [[ $image =~ ^[0-9]+$ ]] && [[ $share =~ ^[0-9]+$ ]]; then
            want=$((share * CT_FILL_PCT / 100))
            if [ "$image" -ge "$want" ]; then reached=yes; break; fi
        fi
        [ "$k" -lt "$most" ] || break
        k=$((k + 1))
        ct_file "$MNT/b/b$k" "$CT_BALLAST_MB" "$tmp" "$CDIR/ballast-files.tsv" || rig_error "writing the ballast's b$k failed"
        z 60 zpool sync "$POOL"
    done
    rm -f "$tmp"
    printf 'files\t%s\nimage\t%s\nshare\t%s\nwant\t%s\nreached\t%s\n' "$k" "${image:-none}" "${share:-none}" \
        "$want" "$reached" > "$CDIR/ballast.tsv"
    [ "$reached" = yes ] || rig_error "the ballast did not bring cache_used_image ${image:-none} to $CT_FILL_PCT % of the share ${share:-none} in $k files"
}
# down|up: object storage taken down (CUT_S3_DOWN) or brought back.
ct_store() {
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
    printf '%s\t%s\n' "$1" "$(ct_now)" >> "$CDIR/store.tsv"
}
# Serve 2's premise: up to CT_PREMISE_S for its status to say the lease
# held, upload_state idle and upload_eviction not_told; premise.tsv. Not
# so is the rig's error: the hold would not last.
ct_premise() {
    local st="" t0=$SECONDS
    while [ $((SECONDS - t0)) -lt "$CT_PREMISE_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        [ "$(ct_key lease <<< "$st")" = held ] && [ "$(ct_key upload_state <<< "$st")" = idle ] \
            && [ "$(ct_key upload_eviction <<< "$st")" = not_told ] && break
        sleep 0.25
    done
    printf 'lease\t%s\nupload_state\t%s\nupload_eviction\t%s\nseconds\t%s\n' "$(ct_key lease <<< "$st")" \
        "$(ct_key upload_state <<< "$st")" "$(ct_key upload_eviction <<< "$st")" "$((SECONDS - t0))" > "$CDIR/premise.tsv"
    [ "$(ct_key lease <<< "$st")" = held ] && [ "$(ct_key upload_state <<< "$st")" = idle ] \
        && [ "$(ct_key upload_eviction <<< "$st")" = not_told ] \
        || rig_error "serve 2 did not come to the premise (lease held, upload_state idle, upload_eviction not_told) in $CT_PREMISE_S s: $(tr '\t\n' '  ' < "$CDIR/premise.tsv")"
}
# Writer K (in the background): new files of CT_FILE_MB in POOL/w until
# WORK/ct.writer.stop or its share of CT_WRITE_MB; its digests in
# files-K.tsv. Exit 3: a write failed; 5: the rig's temporary file.
ct_writer() {
    local k=$1 n=0 w=0 rc tmp=$WORK/ct-w$1.tmp
    while [ ! -e "$WORK/ct.writer.stop" ] && [ "$w" -lt $(( (CT_WRITE_MB << 20) / CT_WRITERS )) ]; do
        n=$((n + 1))
        rc=0; ct_file "$MNT/w/w$k-$n" "$CT_FILE_MB" "$tmp" "$CDIR/files-$k.tsv" || rc=$?
        [ "$rc" = 0 ] || { rm -f "$tmp"; [ "$rc" = 1 ] && { echo "writing w$k-$n failed" >&2; exit 3; }; exit 5; }
        w=$((w + (CT_FILE_MB << 20)))
        echo "$w" > "$CDIR/written-$k.txt"
    done
    rm -f "$tmp"
}
ct_writers_start() {
    local k
    rm -f "$WORK/ct.writer.stop"
    z 60 zfs create "$POOL/w"
    CT_WRITERS_PIDS=""
    for k in $(seq 1 "$CT_WRITERS"); do
        : > "$CDIR/files-$k.tsv"; echo 0 > "$CDIR/written-$k.txt"
        ct_writer "$k" 2> "$CDIR/writer-$k.err" &
        CT_WRITERS_PIDS="$CT_WRITERS_PIDS $!"
    done
}
# Up to CT_HOLD_WAIT_S for a status with cache_hold `bound`; hold.tsv's
# held_ms (bash's clock when it was read) or none, and the wait.
ct_wait_hold() {
    local st t0=$SECONDS held=none
    while [ $((SECONDS - t0)) -lt "$CT_HOLD_WAIT_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        if [ "$(ct_key cache_hold <<< "$st")" = bound ]; then held=$(ct_now); break; fi
        sleep 0.2
    done
    printf 'held_ms\t%s\nwait_s\t%s\n' "$held" "$((SECONDS - t0))" > "$CDIR/hold.tsv"
    [ "$held" != none ]
}
# Up to CT_RELEASE_S for a status with cache_writes_held 0, then
# CT_RELEASE_PAD_S: release.tsv (released_ms or none, wait_s). The reader
# runs on meanwhile; a release never seen is the check's ERROR.
ct_wait_release() {
    local st t0=$SECONDS rel=none
    while [ $((SECONDS - t0)) -lt "$CT_RELEASE_S" ]; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null) || st=""
        if [ "$(ct_key cache_writes_held <<< "$st")" = 0 ]; then rel=$(ct_now); break; fi
        sleep 0.2
    done
    printf 'released_ms\t%s\nwait_s\t%s\n' "$rel" "$((SECONDS - t0))" > "$CDIR/release.tsv"
    sleep "$CT_RELEASE_PAD_S"
}
# The writers asked to stop: up to CT_END_S for them all to end; work.tsv.
# 1 where one had not (a verdict, lost.txt): writes held with the store
# back.
ct_writers_end() {
    local t0=$SECONDS p rcs="" how=yes rc w=0 k
    touch "$WORK/ct.writer.stop"
    while [ $((SECONDS - t0)) -lt "$CT_END_S" ]; do
        how=yes
        for p in $CT_WRITERS_PIDS; do kill -0 "$p" 2>/dev/null && how=limit; done
        [ "$how" = limit ] || break
        sleep 0.25
    done
    if [ "$how" = yes ]; then
        for p in $CT_WRITERS_PIDS; do rc=0; wait "$p" || rc=$?; rcs="$rcs $rc"; done
        CT_WRITERS_PIDS=""
    fi
    for k in $(seq 1 "$CT_WRITERS"); do w=$((w + $(cat "$CDIR/written-$k.txt" 2>/dev/null || echo 0))); done
    cat "$CDIR"/files-*.tsv > "$CDIR/writers-files.tsv" 2>/dev/null || true
    printf 'rc\t%s\nended\t%s\nseconds\t%s\nwritten\t%s\n' "${rcs# }" "$how" "$((SECONDS - t0))" "$w" > "$CDIR/work.tsv"
    [ "$how" = yes ] && return 0
    echo "the writers had not ended $CT_END_S s after the store came back: writes held" > "$CDIR/lost.txt"
    cache_verdict workload "$(cat "$CDIR/lost.txt")"
    return 1
}
# `zpool sync` within CT_SYNC_S (sync.tsv): 1 where it did not end 0.
ct_sync() {
    local rc=0 t0=$SECONDS
    lim "$CT_SYNC_S" zpool sync "$POOL" > /dev/null 2>&1 || rc=$?
    printf 'rc\t%s\nseconds\t%s\nlimit\t%s\n' "$rc" "$((SECONDS - t0))" "$CT_SYNC_S" > "$CDIR/sync.tsv"
    [ "$rc" != 0 ] || return 0
    echo "zpool sync after the writers ended $rc (124: not ended in $CT_SYNC_S s)" > "$CDIR/lost.txt"
    cache_verdict workload "$(cat "$CDIR/lost.txt")"
    return 1
}
# The course lost: serve killed with -9, a serve with no option takes the
# device over (the kernel hands it what was held) and the pool is synced
# and exported; rescue.tsv. Nothing here is judged.
ct_lost() {
    local pid _i ready=no rc=none p
    ct_status work
    ct_reader_stop
    ct_queue_stop
    ct_poll_stop
    for p in $CT_WRITERS_PIDS; do kill -9 "$p" 2>/dev/null; done
    CT_WRITERS_PIDS=""
    ct_store up
    POOL_LOST=1
    DAEMON_GONE=1
    if [ -n "$SERVE_PID" ]; then
        kill -9 "$SERVE_PID" 2>/dev/null || true
        serve_end 10 || true
        SERVE_PID=""
    fi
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
        lim "$CT_SYNC_S" zpool sync "$POOL" > /dev/null 2>&1 || true
        rc=0; lim 120 zpool export "$POOL" > /dev/null 2>&1 || rc=$?
        [ "$rc" != 0 ] || POOL_LOST=""
    else
        kill -9 "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    printf 'ready\t%s\nexport\t%s\n' "$ready" "$rc" > "$CDIR/rescue.tsv"
    log "$NAME: the course lost; the rescue's serve ready $ready, the export $rc"
}
# Every file of writers-files.tsv and cold.bin read back after an import.
ct_read_back() {
    local name want got
    : > "$CDIR/digests.tsv"
    while IFS=$'\t' read -r name want; do
        got=$(lim 120 sha256sum < "$MNT/$name" 2>/dev/null) || got=unreadable
        printf '%s\t%s\t%s\n' "$name" "$want" "${got%% *}" >> "$CDIR/digests.tsv"
    done < <(cat "$CDIR/files.tsv" "$CDIR/writers-files.tsv")
}
# COURSE: the course, at its kind's depth.
ct_course() {
    local kind rc=0 dev
    CDIR=$RDIR/t
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    : > "$CDIR/files.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=cache_judged
    AT_CLEANUP=ct_cleanup
    kind=$(ct_kind "$1") || rig_error "no course $1"
    echo "$kind" > "$CDIR/kind.txt"
    uname -m > "$CDIR/arch.txt"
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-0.txt" || rig_error "reading $UNDER_PARAM failed"
    SERVE_ARGS=()
    cache_seed
    zfs_tune "$UNDER_PARAM" "$CT_D"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $UNDER_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$CT_D" ] || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty.txt") after it was set to $CT_D"
    ct_tune
    ct_create "$CT_EXTRA"
    # Serve 1: the ballast, at the depth the daemon sizes.
    serve_start 1
    import_pool
    ct_status s1
    ct_poll_start
    ct_first_commit > "$CDIR/first.txt"
    [ "$(cat "$CDIR/first.txt")" != none ] \
        || rig_error "cache_since_cut was not within the share $CT_FIRST_S s after serve 1 came ready, the store up"
    ct_ballast
    z 900 zpool scrub -w "$POOL"
    ct_status filled
    export_pool
    drain fill-drain.txt idle 1
    cp "$RDIR/fill-drain.txt" "$CDIR/fill-drain.txt"
    cache_stop 1
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$CDIR/detach-1.log" 2>&1 \
        || rig_error "skyzfsd detach after serve 1 failed: $(tail -n 2 "$CDIR/detach-1.log")"
    # Serve 2: a device of its own depth, the premise, the store down,
    # then the import.
    # Serve 2 restarts at the bound with no cut and counts on the state
    # before the start check (#267): where the daemon offers its plant, it
    # serves with it (start-plant.txt says which).
    cache_start_plant start-plant.txt
    if [ "$kind" = forced ]; then SERVE_ARGS=("$CT_DEPTH_OPT" "$CT_CTL_DEPTH"); else SERVE_ARGS=(); fi
    SERVE_ARGS+=("${START_PLANT[@]}")
    echo "${SERVE_ARGS[*]}" > "$CDIR/serve-args.txt"
    serve_start 2
    ct_premise
    ct_status s2
    dev=${DEV##*/}
    printf 'dev\t%s\nnr_requests\t%s\nmax_active\t%s\n' "$dev" \
        "$(cat "/sys/block/$dev/queue/nr_requests" 2>/dev/null || echo none)" \
        "$(cat "$ZFS_PARAMS/zfs_vdev_max_active" 2>/dev/null || echo none)" > "$CDIR/vdev.txt"
    ct_store down
    import_pool
    ct_reader_start
    ct_queue_start
    ct_writers_start
    if ct_wait_hold; then
        sleep "$CT_HOLD_S"
    else
        log "$NAME: no status said cache_hold bound $CT_HOLD_WAIT_S s into the writers"
    fi
    ct_store up
    if ! ct_writers_end; then ct_lost; return 0; fi
    ct_wait_release
    ct_reader_stop
    ct_queue_stop
    if ! ct_sync; then ct_lost; return 0; fi
    ct_status work
    lim 60 zpool status -p "$POOL" > "$CDIR/pool-status.txt" 2>&1 || true
    export_pool
    import_pool
    ct_read_back
    lim 900 zpool scrub -w "$POOL" > "$CDIR/scrub.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/scrub.rc"
    lim 60 zpool status -p "$POOL" > "$CDIR/scrub-status.txt" 2>&1 || true
    export_pool
    drain end-drain.txt idle 1
    cp "$RDIR/end-drain.txt" "$CDIR/end-status.txt"
    ct_poll_stop
}
rec_chtags() { ct_course chtags; }
rec_chtagsc() { ct_course chtagsc; }
