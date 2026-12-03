# shellcheck shell=bash
# The restore rig's course (M3 N2; design §5.4 and §9 (d)): the real
# agent (bins/skyzfs-agent, built with its test hooks) publishes pool@T
# of a real pool whose device the real daemon serves with its uploads
# (cut-record.sh's CUT_UPLOAD=1), and the cut that publishes T is one
# taken after the pool changed past T: datasets renamed, moved beneath a
# dataset made after T, made after T, their files and their local
# properties changed, a newer snapshot taken and held with the agent's
# tag. restore_check.py (the course's CUT_CHECK) then restores and
# browses snap/T on node B, which has only the bucket, with the stand-in
# restore_agent.py, and holds what it sees against node A's facts at T.
# Sourced by cut-record.sh, which calls the course by name (rec_rlater).
#
# How the cut comes to be later than T: object storage is frozen
# (CUT_S3_DOWN) and a group is synced, so that the uploader is held on a
# cut from before T; the agent's publish takes pool@T and asks the
# daemon, and pends (`asked:after`); the rig reads node A's facts at T,
# makes the changes, takes and holds the newer snapshot, syncs, waits
# for the daemon to take its cut, and thaws the store (CUT_S3_UP). The
# uploader commits the cut it held (before T: it publishes nothing) and
# then the newest, past the changes, which publishes T. The check's
# premise is that the row's group is at or past the group synced after
# the newer snapshot and its hold.
#
# The pool has the product's layout (design §6.1): the data device the
# daemon serves and a local log device, which the cut does not hold, so
# the restore's rewrite removes a log device that is missing.
#
# A publish that fails or does not end, one that leaves node B no
# snap/T, and a daemon that does not stop 0 at the end are written to
# verdicts.tsv and the course goes on to its end: the check reads each
# as the rig's error (exit 2; the input the restore's verdict needs is
# not there, and the agent rig judges the publish) and the summary has
# them.
#
# Its files are in DIR/r:
# - agent/: the agent's directory of the volume; trace.tsv, the points
#   its publish reached; publish.{out,err,rc};
# - name.txt: T; t-txg.txt: T's createtxg;
# - t-datasets.tsv, t-mountpoints.tsv, t-local.tsv, t-snapshots.tsv,
#   t-digest.tsv: node A at T (`zfs list` name, type and guid; `zfs get`
#   mountpoint with its source; the local properties, -p; every
#   snapshot's name and guid; each filesystem's files, read through
#   .zfs/snapshot/T: dataset, path, SHA-256); t-status.txt, `zpool
#   status -g` (the log device's GUID);
# - later.tsv: the newer snapshot's name, its createtxg, and the last
#   group committed after its hold and a sync; changes.txt, what was
#   changed after T;
# - verdicts.tsv: what the agent or the daemon did wrong (PIN, text),
#   the check's ERROR lines;
# - snaprow.txt: node B's `snap-row` of T once the publish has ended.
#
# Needs CUT_AGENT, CUT_S3_DOWN and CUT_S3_UP, as the agent courses do.
# The names this file uses that cut-record.sh and agent-record.sh set are
# not visible to shellcheck.
# shellcheck disable=SC2034,SC2153,SC2329
RESTORE_LATER=skz-later
for r in $RECS; do
    [[ " $RESTORE_NAMED " == *" $r "* ]] || continue
    [ -x "$AGENT" ] || { echo "$r needs CUT_AGENT, the agent's binary built with its test hooks" >&2; exit 64; }
    if [ -z "$S3_DOWN" ] || [ -z "$S3_UP" ]; then echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; fi
done

# DIR NAME FILE...: 1 MiB of random bytes in each file.
rfiles() {
    local d=$1 f
    shift
    for f in "$@"; do dd if=/dev/urandom of="$d/$f" bs=64K count=16 status=none; done
}
# The datasets at T, beneath the root (mountpoint MNT, local):
# a (compression local), a/b (inherits it), m (a local absolute
# mountpoint), m/i (inherits m's), r (renamed after T), v (moved beneath
# a dataset made after T); a user property on the root.
restore_before() {
    z 60 zfs set skz:tag=root "$POOL"
    z 60 zfs create -o compression=lz4 "$POOL/a"
    z 60 zfs create "$POOL/a/b"
    z 60 zfs create -o mountpoint=/skz-m "$POOL/m"
    z 60 zfs create "$POOL/m/i"
    z 60 zfs create "$POOL/r"
    z 60 zfs create "$POOL/v"
    rfiles "$MNT" r1 r2
    rfiles "$MNT/a" a1
    rfiles "$MNT/a/b" b1 b2
    rfiles /skz-m m1 m2
    rfiles /skz-m/i i1
    rfiles "$MNT/r" q1
    rfiles "$MNT/v" v1
}
# Node A at T, read through the snapshots and before any change.
restore_facts() {
    local t=$1 ds mp
    zfs get -H -p -o value createtxg "$POOL@$t" > "$CDIR/t-txg.txt" || rig_error "zfs get createtxg of $t failed"
    zpool status -g "$POOL" > "$CDIR/t-status.txt" || rig_error "zpool status -g failed"
    zfs list -H -p -o name,type,guid -r "$POOL" > "$CDIR/t-datasets.tsv" || rig_error "zfs list at T failed"
    zfs get -r -H -t filesystem -o name,value,source mountpoint "$POOL" > "$CDIR/t-mountpoints.tsv" || rig_error "zfs get mountpoint at T failed"
    zfs get -r -H -p -s local -t filesystem,volume -o name,property,value all "$POOL" > "$CDIR/t-local.tsv" || rig_error "zfs get -s local at T failed"
    zfs list -H -p -t snapshot -o name,guid -r "$POOL" > "$CDIR/t-snapshots.tsv" || rig_error "zfs list of the snapshots at T failed"
    : > "$CDIR/t-digest.tsv"
    while IFS=$'\t' read -r ds mp; do
        [[ $mp == /* ]] || continue
        python3 -I "$HERE/restore_check.py" digest "$ds" "$mp/.zfs/snapshot/$t" >> "$CDIR/t-digest.tsv" \
            || rig_error "reading the files of $ds@$t failed"
    done < <(zfs get -r -H -t filesystem -o name,value mountpoint "$POOL")
}
# After T: files changed, made and deleted; a dataset made beneath a;
# a's compression changed and b's set locally; the root's user property
# changed and one added on r; m's and i's mountpoints set locally; r
# renamed; v moved beneath a dataset made after T; the newer snapshot,
# held with the agent's tag.
restore_after() {
    rfiles "$MNT" r1 r3
    rfiles "$MNT/a/b" b1
    rm -f /skz-m/m1
    z 60 zfs create "$POOL/a/c"
    rfiles "$MNT/a/c" c1
    z 60 zfs set compression=off "$POOL/a"
    z 60 zfs set compression=gzip "$POOL/a/b"
    # A quota cannot be inherited: the restore sets it to none.
    z 60 zfs set quota=1G "$POOL/a/b"
    z 60 zfs set skz:tag=later "$POOL"
    z 60 zfs set skz:new=1 "$POOL/r"
    z 60 zfs set mountpoint=/skz-m2 "$POOL/m"
    z 60 zfs set mountpoint=/skz-i "$POOL/m/i"
    z 60 zfs rename "$POOL/r" "$POOL/rr"
    z 60 zfs create "$POOL/new"
    z 60 zfs rename "$POOL/v" "$POOL/new/v"
    rfiles "$MNT/new/v" v2
    z 60 zfs snapshot -r "$POOL@$RESTORE_LATER"
    z 60 zfs hold -r "$HOLD_TAG" "$POOL@$RESTORE_LATER"
    z 60 zpool sync "$POOL"
    # The hold is in a group after the snapshot's: the last committed
    # once the sync has returned holds both.
    printf '%s\t%s\t%s\n' "$RESTORE_LATER" "$(zfs get -Hp -o value createtxg "$POOL@$RESTORE_LATER")" \
        "$(committed | tail -n 1)" > "$CDIR/later.tsv"
    zfs list -H -o name,mountpoint,compression -r "$POOL" > "$CDIR/changes.txt" 2>&1 || true
}
rec_rlater() {
    local t
    SERVE_K=1
    CDIR=$RDIR/r; ADIR=$CDIR/agent
    mkdir -p "$ADIR"
    ON_DAEMON_WRONG=agent_daemon_wrong
    : > "$WORK/rlog.img"; truncate -s 256M "$WORK/rlog.img"
    SLOOP=$(losetup --find --show "$WORK/rlog.img")
    # create_pool's arguments go before the pool's name: the log device
    # after its device, as rec_slog makes it.
    session_begin
    z 120 zpool create -f -o ashift=12 -o cachefile=none -O mountpoint="$MNT" -O atime=off -O compression=off \
        "$POOL" "$DEV" log "$SLOOP"
    mark "session-$SESSION-ready"
    restore_before
    z 60 zpool sync "$POOL"
    freeze
    # A group synced with the store frozen: the uploader holds its cut,
    # from before T, and the cut that publishes T is a later one.
    rfiles "$MNT" r0
    z 60 zpool sync "$POOL"
    sleep 2
    abg publish publish --limit-s 600 --trace-points "$CDIR/trace.tsv"
    wait_point asked after 60 || rig_error "the agent did not reach asked:after in 60 s: $(tail -n 2 "$CDIR/publish.err")"
    t=$(case_name)
    [ -n "$t" ] || rig_error "the agent's trace names no snapshot"
    echo "$t" > "$CDIR/name.txt"
    mark "restore-t-$t"
    restore_facts "$t"
    restore_after
    # The cut that publishes T must hold the hold's group. The daemon
    # cuts at a flush boundary, and an idle pool's sync makes no cut (run
    # 47019183735: a cut at group 44 for a hold synced by 46), so the
    # pool is written and synced until the status's newest cut is at or
    # past that group.
    local synced
    synced=$(cut -f 3 "$CDIR/later.tsv")
    nudge_until restore-cut.txt cut_group "$synced" 60 \
        || rig_error "no cut at or past group $synced, the hold's, 60 s on (restore-cut.txt)"
    mark restore-thaw
    thaw
    await_agent publish 600
    local prc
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
    losetup -d "$SLOOP"; SLOOP=""
    rm -f "$WORK/rlog.img"
}
