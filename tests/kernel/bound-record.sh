# shellcheck shell=bash
# The agent rig's bound course (abound, part b; M2's exit, gap (2): "an
# abandoned cut, and node B's import of the cut committed after it").
# The real agent (bins/skyzfs-agent, built with its test hooks) publishes
# pool@T of a real pool whose device the real daemon serves with its
# uploads (cut-record.sh's CUT_UPLOAD=1), on a volume made with
# `create --zero-fill`, so that its image has no holes (M2.4e) and every
# write into it while the seed is held is copied. Sourced by
# cut-record.sh, which calls the course by name (rec_abound);
# agent_bound_check.py (handed on by agent_check.py, the agent rig's
# CUT_CHECK) judges it.
#
# How the cut after the abandonment comes to publish T: the daemon takes
# its lease with nothing on the volume (no cut yet); object storage is
# then frozen (CUT_S3_DOWN), so that no cut can commit; the pool is made
# (its first cut, the seed, holds the whole volume, and the uploader
# holds it) and T's files written and synced; the agent's publish takes
# pool@T and asks the daemon, and pends (`asked:after`). Then 32 MiB
# files are written, each synced (a cut each), until the status counts a
# cut abandoned at the bound (`cuts_abandoned`): the seed, whose copies
# passed the bound (design §5.2; the bound is 1/256 of the volume, at
# least 256 MiB). Its map goes to the cut that waits, which is uploaded
# next, whole. The store thaws (CUT_S3_UP) and the rig reads the status
# every half second until it names T published: the first cut this
# volume commits is the one after the abandonment, and it publishes T,
# since its group is past T's. Node B (the check) imports snap/T from
# the bucket alone and checks T's files and every copy of every block.
#
# A publish that fails or does not end, one that leaves node B no
# snap/T, and a daemon that does not stop 0 at the end are written to
# verdicts.tsv: verdicts against the daemon or the agent, since the
# course is the uploader's path past an abandonment.
#
# Its files are in DIR/b:
# - agent/: the agent's directory of the volume; trace.tsv, the points
#   its publish reached; publish.{out,err,rc}; name.txt, T;
# - status-leased.txt: the status once the lease is held, before the
#   freeze (no cut yet); status-seed.txt: after T's files were synced;
#   status-write-K.txt: after the Kth 32 MiB file; writes.txt, how many
#   were written; status-frozen.txt: before the thaw;
# - after-thaw.tsv: from the thaw on, each status read that differs from
#   the one before: seconds since the thaw, then KEY=VALUE for each of
#   BOUND_KEYS (tab-separated); the last read is the first that names T
#   published;
# - verdicts.tsv: what the agent or the daemon did wrong (PIN, text);
# - snaprow.txt: node B's `snap-row` of T once the publish has ended.
# DIR/published.tsv and DIR/snap-T.sha256 are agent-record.sh's
# (published).
#
# Needs CUT_AGENT, CUT_S3_DOWN and CUT_S3_UP, as the agent courses do.
# The names this file uses that cut-record.sh and agent-record.sh set are
# not visible to shellcheck.
# shellcheck disable=SC2034,SC2153,SC2329
BOUND_FILES=16
BOUND_WRITES=12
BOUND_KEYS="upload_state upload_cut uploaded uploaded_whole upload_rule upload_blocks upload_zero_blocks upload_mismatches upload_abandoned_at_mismatch cuts cuts_held cuts_abandoned cut_copied_bytes publish_last publish_last_cut"
for r in $RECS; do
    [[ " $BOUND_NAMED " == *" $r "* ]] || continue
    [ -x "$AGENT" ] || { echo "$r needs CUT_AGENT, the agent's binary built with its test hooks" >&2; exit 64; }
    if [ -z "$S3_DOWN" ] || [ -z "$S3_UP" ]; then echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; fi
done

# FILE: BOUND_KEYS of the status in FILE as KEY=VALUE, tab-separated.
bound_keys() {
    local k line=""
    for k in $BOUND_KEYS; do line+="$k=$(sed -n "s/^$k //p" "$1" | head -n 1)"$'\t'; done
    printf '%s' "${line%$'\t'}"
}
# FILE KEY WORD SECONDS: the status (DIR/FILE) read again until KEY is
# WORD (the lease is a word, `held`); 1 when it was not within SECONDS.
bound_until_word() {
    local t0=$SECONDS v=""
    while :; do
        ustatus "$1"; v=$(skey "$1" "$2")
        [ "$v" = "$3" ] && return 0
        [ $((SECONDS - t0)) -lt "$4" ] || break
        sleep 0.2
    done
    log "$NAME: the status's $2 was ${v:-nothing}, not $3, $4 s on"
    return 1
}
# NAME SECONDS: the status read every half second from the thaw on, each
# read that differs from the one before as a line of CDIR/after-thaw.tsv,
# until it names NAME published; 1 when it did not within SECONDS.
bound_after_thaw() {
    local t0=$SECONDS prev="" cur
    : > "$CDIR/after-thaw.tsv"
    while [ $((SECONDS - t0)) -lt "$2" ]; do
        timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-poll.txt" 2>&1 \
            || rig_error "skyzfsd status failed: $(tail -n 2 "$CDIR/status-poll.txt")"
        cur=$(bound_keys "$CDIR/status-poll.txt")
        [ "$cur" = "$prev" ] || printf '%s\t%s\n' "$((SECONDS - t0))" "$cur" >> "$CDIR/after-thaw.tsv"
        prev=$cur
        grep -qxF "publish_last $1" "$CDIR/status-poll.txt" && return 0
        sleep 0.5
    done
    return 1
}
rec_abound() {
    local t k v prc
    SERVE_K=1
    CDIR=$RDIR/b; ADIR=$CDIR/agent
    mkdir -p "$ADIR"
    : > "$RDIR/published.tsv"; : > "$RDIR/published-gone.tsv"
    ON_DAEMON_WRONG=agent_daemon_wrong
    # A rig error after a verdict (b/verdicts.tsv) ends the recording 1,
    # as the cache and clone courses' (#226's review, S7).
    ON_RIG_ERROR=cache_judged
    # The lease first, with nothing on the volume: the seed is then the
    # volume's first cut, and nothing commits before the thaw.
    bound_until_word b/status-leased.txt lease held 60 || rig_error "the daemon held no lease 60 s after its start (b/status-leased.txt)"
    freeze
    create_pool
    # shellcheck disable=SC2046 # the names are t1 to tN
    rfiles "$MNT" $(seq -f 't%g' 1 "$BOUND_FILES")
    z 60 zpool sync "$POOL"
    ustatus b/status-seed.txt
    abg publish publish --limit-s 900 --trace-points "$CDIR/trace.tsv"
    wait_point asked after 60 || rig_error "the agent did not reach asked:after in 60 s: $(tail -n 2 "$CDIR/publish.err")"
    t=$(case_name)
    [ -n "$t" ] || rig_error "the agent's trace names no snapshot"
    echo "$t" > "$CDIR/name.txt"
    mark "bound-t-$t"
    published "$t"
    # Copies past the bound: each file is new blocks on a volume the seed
    # holds whole. The writes stop at the first abandonment, so that the
    # cut after it is not abandoned in turn.
    for k in $(seq 1 "$BOUND_WRITES"); do
        dd if=/dev/urandom of="$MNT/b$k" bs=1M count=32 status=none
        z 60 zpool sync "$POOL"
        ustatus "b/status-write-$k.txt"
        v=$(skey "b/status-write-$k.txt" cuts_abandoned)
        [[ $v =~ ^[0-9]+$ ]] && [ "$v" -ge 1 ] && break
    done
    echo "$k" > "$CDIR/writes.txt"
    sleep 2
    ustatus b/status-frozen.txt
    mark bound-thaw
    thaw
    bound_after_thaw "$t" 900 || log "$NAME: the status did not name $t published 900 s after the thaw (b/after-thaw.tsv)"
    await_agent publish 120
    prc=$(cat "$CDIR/publish.rc")
    # A publish that did not end has its verdict from await_agent.
    case $prc in
        0|timeout) ;;
        *) verdict publish_exit "the agent's publish of $t ended $prc: $(tail -n 2 "$CDIR/publish.err")" ;;
    esac
    if ! snaprow "$t" snaprow.txt && [ "$prc" = 0 ]; then
        verdict publish_ref "the agent's publish of $t ended 0 and node B finds no snap/$t"
    fi
    export_pool
}

# The delta case (aboundd, part b; the lead's scope for M2's exit, gap
# (2)): the cut abandoned at the bound is a delta on a committed cut, and
# the cut after it, which takes its map, commits onto the same base. The
# volume is 1 GiB (record()), made with `create --zero-fill` as abound's.
# The lease, then the pool: base files t1..tN and a filler that leaves
# room for A, the kept files and BOUNDD_SPARE_MB beside them. The rig
# waits until the uploader is idle with no cut held (the base committed,
# K0, which head's row names), reads head's row, gets head's content
# into WORK/aboundd-base.img (the check's), and reads the row again. The
# store is frozen. The kept files k1..kM and A (BOUNDD_A_MB) are written
# in one group (zfs_txg_timeout and zfs_dirty_data_sync_percent raised
# while they are written, then put back; a zpool sync of the idle pool
# right after the raise closes, empty, the group that still waits on the
# old timer): its cut, C1, is the first after K0, of the group the sync
# left open, held as the one being uploaded, and its map names A's
# blocks. A is removed and its frees made reusable (three groups with a
# small write each); T is published (asked:after), with the kept files
# and not A.
# Then 32 MiB files, each synced, take A's freed blocks (the pool has
# little room elsewhere): each such write copies a block C1 needs, until
# the copies pass the bound and C1 is abandoned; its map goes to the cut
# that waits. The store thaws; the first cut committed after it, U, is a
# delta on K0 that holds C1's blocks through the map it took, and it
# publishes T. The check (agent_bound_check.py) holds U's upload against
# the request log, node B's import of snap/T, and a control that puts
# back K0's content in the blocks only C1's map named (ctl_handover).
#
# Its files are abound's (DIR/b), and: fill.txt, the pool's available
# bytes before the filler, the filler's MiB and A's MiB; status-base.txt, the
# status once the base is committed; row-base.txt and row-base2.txt, node
# B's `row` before and after the base's get; base-image.txt, the base
# image's path; txg-turn.txt, the group open before the zpool sync that
# follows the raise of zfs_txg_timeout and the one open after it, A's;
# txgs-held.txt, the pool's txgs kstat after C1; status-held.txt, the
# status after C1; status-freed.txt, after A's frees.
BOUNDD_A_MB=416
BOUNDD_KEPT=4
BOUNDD_SPARE_MB=48
BOUNDD_WRITES=13
ZFS_PARAMS=/sys/module/zfs/parameters
DMU_TX=/proc/spl/kstat/zfs/dmu_tx

# PARAM VALUE: a ZFS module parameter set for the course; zfs_untune, or
# the cleanup, puts back what it was. A parameter is set once a course.
zfs_tune() {
    local old
    old=$(cat "$ZFS_PARAMS/$1") || rig_error "no ZFS module parameter $1"
    ZFS_TUNED+="$1=$old "
    echo "$2" > "$ZFS_PARAMS/$1" || rig_error "setting the ZFS module parameter $1 to $2 failed"
}
zfs_untune() {
    local kv
    for kv in $ZFS_TUNED; do
        echo "${kv#*=}" > "$ZFS_PARAMS/${kv%%=*}" || log "$NAME: putting ${kv%%=*} back to ${kv#*=} failed"
    done
    ZFS_TUNED=""
}
# KSTAT: the pool's open group (KSTAT, its txgs kstat: the line in state
# O); 1 when there is none or the kstat cannot be read. Its rows are
# taken by group number: the kstat has one header line.
open_txg() {
    local g
    g=$(awk '$1 ~ /^[0-9]+$/ && $3 == "O" { print $1 }' "$1" | tail -n 1)
    [[ $g =~ ^[0-9]+$ ]] || return 1
    echo "$g"
}
# FILE SECONDS: the status (DIR/FILE) read again until the uploader is
# idle with no cut held and one cut uploaded at least; 1 when it was not
# within SECONDS.
bound_until_base() {
    local t0=$SECONDS
    while :; do
        ustatus "$1"
        [ "$(skey "$1" upload_state)" = idle ] && [ "$(skey "$1" cuts_held)" = 0 ] \
            && [[ $(skey "$1" uploaded) =~ ^[1-9][0-9]*$ ]] && return 0
        [ $((SECONDS - t0)) -lt "$2" ] || break
        sleep 1
    done
    log "$NAME: the uploader was $(skey "$1" upload_state) with $(skey "$1" cuts_held) cuts held and $(skey "$1" uploaded) uploaded, $2 s on"
    return 1
}
rec_aboundd() {
    local t k v prc avail fill dirty a0 g0 g1
    SERVE_K=1
    CDIR=$RDIR/b; ADIR=$CDIR/agent
    mkdir -p "$ADIR"
    : > "$RDIR/published.tsv"; : > "$RDIR/published-gone.tsv"
    ON_DAEMON_WRONG=agent_daemon_wrong
    # A rig error after a verdict (b/verdicts.tsv) ends the recording 1,
    # as the cache and clone courses' (#226's review, S7).
    ON_RIG_ERROR=cache_judged
    bound_until_word b/status-leased.txt lease held 60 || rig_error "the daemon held no lease 60 s after its start (b/status-leased.txt)"
    create_pool
    # shellcheck disable=SC2046 # the names are t1 to tN
    rfiles "$MNT" $(seq -f 't%g' 1 "$BOUND_FILES")
    z 60 zpool sync "$POOL"
    avail=$(zfs get -Hp -o value available "$POOL")
    [[ $avail =~ ^[0-9]+$ ]] || rig_error "zfs get available of $POOL gave ${avail:-nothing}"
    fill=$((avail / 1048576 - BOUNDD_A_MB - BOUNDD_KEPT - BOUNDD_SPARE_MB))
    echo "$avail $fill $BOUNDD_A_MB" > "$CDIR/fill.txt"
    [ "$fill" -ge 64 ] || rig_error "the pool has $avail bytes available: no room for a filler of 64 MiB beside A"
    dd if=/dev/urandom of="$MNT/fill" bs=1M count="$fill" status=none
    z 120 zpool sync "$POOL"
    # The base committed: a whole cut once the filler's copies are past
    # (the seed may be abandoned under them, and the next whole cut waits
    # a minute).
    bound_until_base b/status-base.txt 900 || rig_error "the base was not committed 900 s after the filler (b/status-base.txt)"
    nodeb row > "$CDIR/row-base.txt" 2>&1 || rig_error "node B row failed: $(tail -n 2 "$CDIR/row-base.txt")"
    RM_AT_END=$WORK/aboundd-base.img
    nodeb get --ref head --out "$RM_AT_END" > "$CDIR/get-base.txt" 2>&1 \
        || rig_error "node B get head failed: $(tail -n 2 "$CDIR/get-base.txt")"
    echo "$RM_AT_END" > "$CDIR/base-image.txt"
    nodeb row > "$CDIR/row-base2.txt" 2>&1 || rig_error "node B row failed: $(tail -n 2 "$CDIR/row-base2.txt")"
    a0=$(skey b/status-base.txt cuts_abandoned)
    mark boundd-base
    freeze
    # C1: the kept files and A in one group.
    dirty=$(cat "$ZFS_PARAMS/zfs_dirty_data_max")
    [ "$dirty" -ge $(((BOUNDD_A_MB + BOUNDD_KEPT) * 2 << 20)) ] \
        || rig_error "zfs_dirty_data_max is $dirty: A and the kept files would not fit in one group"
    zfs_tune zfs_txg_timeout 600
    zfs_tune zfs_dirty_data_sync_percent 100
    # A group's space reservation is held to the free space over
    # spa_asize_inflation (24 by default: about 20 MiB here), and a
    # write past it waits for the next group (dmu_tx_assign's ERESTART,
    # dmu_tx_quota in the kstat). 1 lets A's 416 MiB reserve within the
    # A + 52 MiB left (second look at #201, B7).
    zfs_tune spa_asize_inflation 1
    # The group open now still waits on the old timer: in run 47184130842
    # (groups 39 and 40) and 47184577357 it closed in the middle of A, 2
    # runs in 12. The sync thread reads zfs_txg_timeout when it begins to
    # wait on a group, and zpool sync (without -f) syncs the open group
    # and the two after it, each begun after the raise: the group open
    # after it, A's, waits on the new timer (review of #215, S1). The pool
    # is idle here (the store frozen, nothing written since the base), so
    # the groups it syncs write nothing and make no cut.
    g0=$(open_txg "/proc/spl/kstat/zfs/$POOL/txgs") || rig_error "no open group in the txgs kstat of $POOL after zfs_txg_timeout was raised"
    z 60 zpool sync "$POOL"
    g1=$(open_txg "/proc/spl/kstat/zfs/$POOL/txgs") || rig_error "no open group in the txgs kstat of $POOL after zpool sync"
    [ "$g1" -gt "$g0" ] || rig_error "zpool sync of $POOL left group $g0 open ($g1 after it)"
    echo "$g0 $g1" > "$CDIR/txg-turn.txt"
    cat "$DMU_TX" > "$CDIR/dmu_tx-before.txt" 2>&1 || true
    # shellcheck disable=SC2046 # the names are k1 to kM
    rfiles "$MNT" $(seq -f 'k%g' 1 "$BOUNDD_KEPT")
    dd if=/dev/urandom of="$MNT/A" bs=1M count="$BOUNDD_A_MB" status=none
    z 120 zpool sync "$POOL"
    cat "$DMU_TX" > "$CDIR/dmu_tx-after.txt" 2>&1 || true
    zfs_untune
    cat "/proc/spl/kstat/zfs/$POOL/txgs" > "$CDIR/txgs-held.txt" 2>&1 || true
    ustatus b/status-held.txt
    mark boundd-held
    # A's frees made reusable: a freed block is allocated again two
    # groups after the one that freed it.
    rm "$MNT/A"
    for k in 1 2 3; do
        dd if=/dev/urandom of="$MNT/s$k" bs=4K count=1 status=none
        z 60 zpool sync "$POOL"
    done
    ustatus b/status-freed.txt
    abg publish publish --limit-s 900 --trace-points "$CDIR/trace.tsv"
    wait_point asked after 60 || rig_error "the agent did not reach asked:after in 60 s: $(tail -n 2 "$CDIR/publish.err")"
    t=$(case_name)
    [ -n "$t" ] || rig_error "the agent's trace names no snapshot"
    echo "$t" > "$CDIR/name.txt"
    mark "bound-t-$t"
    published "$t"
    # A's blocks written again: copies C1 needs, until it is abandoned.
    for k in $(seq 1 "$BOUNDD_WRITES"); do
        dd if=/dev/urandom of="$MNT/b$k" bs=1M count=32 status=none
        z 60 zpool sync "$POOL"
        ustatus "b/status-write-$k.txt"
        v=$(skey "b/status-write-$k.txt" cuts_abandoned)
        [[ $v =~ ^[0-9]+$ ]] && [ "$v" -gt "$a0" ] && break
    done
    echo "$k" > "$CDIR/writes.txt"
    sleep 2
    ustatus b/status-frozen.txt
    mark bound-thaw
    thaw
    bound_after_thaw "$t" 900 || log "$NAME: the status did not name $t published 900 s after the thaw (b/after-thaw.tsv)"
    await_agent publish 120
    prc=$(cat "$CDIR/publish.rc")
    case $prc in
        0|timeout) ;;
        *) verdict publish_exit "the agent's publish of $t ended $prc: $(tail -n 2 "$CDIR/publish.err")" ;;
    esac
    if ! snaprow "$t" snaprow.txt && [ "$prc" = 0 ]; then
        verdict publish_ref "the agent's publish of $t ended 0 and node B finds no snap/$t"
    fi
    export_pool
}
