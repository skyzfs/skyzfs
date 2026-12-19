# shellcheck shell=bash
# The restore rig's course (M3 N2 and M3.5; design §5.4 and §9 (c), (d)):
# the real agent (bins/skyzfs-agent, built with its test hooks) publishes
# pool@T of a real pool whose device the real daemon serves with its
# uploads (cut-record.sh's CUT_UPLOAD=1), and the cut that publishes T is
# one taken after the pool changed past T: datasets renamed, moved
# beneath a dataset made after T, made after T, their files and their
# local properties changed, a newer snapshot taken and held with the
# agent's tag. Then, on the same machine, while node A's pool is
# imported and a writer writes to it, the agent restores snap/T and
# browses it (`skyzfs-agent restore` and `browse`: skyzfsd's clone of the
# published cut, served; the GUID tool through skyzfs-reguid-launch; an
# import under another name and an altroot), each with a clone, a work
# directory, an altroot and a pool of its own, and each cleaned up after,
# whether it ended 0 or not. restore_check.py (the course's CUT_CHECK)
# holds what each left against node A's facts at T, node A beside them
# against its state before (rec_c), and runs the restore's controls once
# node A's pool is exported.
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
# The restore is paused at every look of the agent's (restore_check.py
# points: the generic ones and every set: and inherit: point a key and a
# dataset of the course's pool can make), and at each the rig looks at
# the mount table before it lets the agent go on (restore_check.py
# drive). The restore and the browse run under strace -f -ff -yy, which
# is detached once the agent has ended. Node A is captured before the
# restore (m0), after its cleanup (m1) and after the browse's (m2), and
# rec_c's five controls each make their fault in a window of their own,
# between two captures (restore_c_controls).
#
# A publish that fails or does not end, one that leaves node B no
# snap/T, and a daemon that does not stop 0 at the end are written to
# verdicts.tsv and the course goes on to its end: the check reads each
# as the rig's error (exit 2; the input the restore's verdict needs is
# not there, and the agent rig judges the publish) and the summary has
# them. Without a row of snap/T there is nothing to restore, and the
# restore and the browse are not run.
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
# - rcv-sources.tsv: the received member's mountpoint, quota and two
#   count limits, each with its source (`zfs get -o property,source`);
# - rcv-cases.tsv: rcvx's and rcvoff's mountpoint and canmount, and
#   rcvn's snapshot_limit (`zfs get -o name,property,value,received,
#   source`); t-canmount.tsv, each filesystem's canmount at T;
#   t-received.tsv, the properties in force as received at T (`zfs get
#   -s received`, -p);
# - verdicts.tsv: what the agent or the daemon did wrong (PIN, text),
#   the check's ERROR lines;
# - snaprow.txt: node B's `snap-row` of T once the publish has ended;
# - nodea.tsv: node A's pool, its GUID, its devices (role, path,
#   MAJ,MIN); now-datasets.txt, now-local.tsv: its datasets and local
#   properties before the restore; points-restore.txt, the points the
#   restore is paused at; work.txt, the directory the runs work in;
#   writer.count, the writer's count;
# - for LABEL restore and browse: LABEL.out, .err, .rc (the agent's),
#   LABEL-looks.jsonl, LABEL-strace/, LABEL.drive (the driver's own
#   output) and .drive.rc, seen-LABEL.json and .err (what the pool held
#   before the cleanup), LABEL-manifest, LABEL-serve.out and .err (kept
#   from the run's work directory), LABEL.clean (the cleanup's output);
# - alts.txt, the private directory the runs' altroots are made in;
# - for CASE esc (restore_escape, snap/T2), dd (restore_dotdot, T3), nl
#   (restore_nologin, T4) and hd (restore_heads, T5): CASE.tsv (the
#   snapshot's name, node A's mount point, the host's directory with its
#   links followed, node A's pool), publish-CASE.{out,err,rc},
#   trace-CASE.tsv, snaprow-CASE.txt; for LABEL restore-esc, browse-esc,
#   restore-dd, browse-dd, restore-nl and head-hd the files of a
#   LABEL above, and host-LABEL.tsv (the altroot with its links
#   followed, what lies in the host's directory and what is mounted on
#   it or beneath it);
# - c-{status,mounts,iostat,writer,events}-N.txt (status and events with
#   their .rc): node A at capture N, m0, m1, m2, and CTL-b and CTL-a
#   for each of rec_c's controls CTL.
#
# Needs CUT_AGENT, CUT_S3_DOWN and CUT_S3_UP, as the agent courses do,
# and CUT_LAUNCHER (skyzfs-reguid-launch), CUT_REGUID (the GUID tool),
# CUT_CLONE_SKYZFSD (the skyzfsd the clone is made and served with),
# SKZ_S3_ENDPOINT and SKZ_S3_BUCKET, which the check needs too.
# The names this file uses that cut-record.sh and agent-record.sh set are
# not visible to shellcheck.
# shellcheck disable=SC2034,SC2153,SC2329
# skz_plain_agent (tests/lib/skz-plain.sh): the agent's choice of
# encryption. Sourced here too, so that a test that sources this file
# alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"
RESTORE_LATER=skz-later
for r in $RECS; do
    [[ " $RESTORE_NAMED " == *" $r "* ]] || continue
    [ -x "$AGENT" ] || { echo "$r needs CUT_AGENT, the agent's binary built with its test hooks" >&2; exit 64; }
    if [ -z "$S3_DOWN" ] || [ -z "$S3_UP" ]; then echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; fi
    for v in CUT_LAUNCHER CUT_REGUID CUT_CLONE_SKYZFSD; do
        [ -x "${!v:-}" ] || { echo "$r needs $v, an executable" >&2; exit 64; }
    done
    if [ -z "${SKZ_S3_ENDPOINT:-}" ] || [ -z "${SKZ_S3_BUCKET:-}" ]; then
        echo "$r needs SKZ_S3_ENDPOINT and SKZ_S3_BUCKET" >&2; exit 64
    fi
    usage=$("$AGENT" 2>&1 || true)
    [[ $usage == *$'\n  skyzfs-agent restore '* ]] \
        || { echo "$r needs an agent with restore (bins/skyzfs-agent from M3.5 on)" >&2; exit 64; }
    command -v strace > /dev/null || { echo "$r needs strace" >&2; exit 64; }
done

# Sends SRC@s with its properties (zfs send -p), destroys SRC, receives
# the stream as DST with the receive options that follow, and destroys
# DST@s: each member's @T is its only snapshot (d_restore_snapshots), and
# the received properties stay on the dataset.
send_recv() {
    local src=$1 dst=$2
    shift 2
    z 60 zfs snapshot "$src@s"
    # shellcheck disable=SC2016 # the inner shell expands $1 and $2
    z 60 sh -c 'zfs send -p "$1" > "$2"' sh "$src@s" "$CDIR/rcv.stream"
    z 60 zfs destroy -r "$src"
    # shellcheck disable=SC2016 # the inner shell expands its arguments
    z 60 sh -c 'd=$1 f=$2; shift 2; zfs receive "$@" "$d" < "$f"' sh "$dst" "$CDIR/rcv.stream" "$@"
    rm -f "$CDIR/rcv.stream"
    z 60 zfs destroy "$dst@s"
}
# The datasets at T, beneath the root (mountpoint MNT, local):
# a (compression local), a/b (inherits it), m (a local absolute
# mountpoint), m/i (inherits m's), r (renamed after T), v (moved beneath
# a dataset made after T); a user property on the root; a quota on a and
# a reservation on m, which the restore's rollback step sets back once
# the pool has freed what the rollbacks released (M3.5, design §5.4).
restore_before() {
    z 60 zfs set skz:tag=root "$POOL"
    z 60 zfs create -o compression=lz4 -o quota=256M "$POOL/a"
    z 60 zfs create "$POOL/a/b"
    z 60 zfs create -o mountpoint=/skz-m "$POOL/m"
    z 60 zfs set reservation=16M "$POOL/m"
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
    # A member made by zfs receive, its mount point and quota received and
    # not local (review of #230, R1; design §5.4): the stream of a dataset
    # made for it and destroyed before the receive. Its two count limits
    # go in the stream too, and zfs send -p carries them as received (run
    # 47405615872): the course is the kernel's case of zfs inherit -S on a
    # count limit. The sources are kept in rcv-sources.tsv.
    z 60 zfs create -o mountpoint=/skz-rcv -o quota=512M -o filesystem_limit=8 -o snapshot_limit=64 "$POOL/rsrc"
    rfiles /skz-rcv s1
    send_recv "$POOL/rsrc" "$POOL/rcv"
    zfs get -H -o property,source mountpoint,quota,filesystem_limit,snapshot_limit "$POOL/rcv" \
        > "$CDIR/rcv-sources.tsv" 2>&1 || rig_error "zfs get of $POOL/rcv's sources failed"
    [ "$(cut -f2 "$CDIR/rcv-sources.tsv" | tr '\n' ' ')" = 'received received received received ' ] \
        || rig_error "$POOL/rcv's mount point, quota or a count limit is not received: not R1's case"
    # Three more received members (cases asked on #230): rcvx, received
    # with -x mountpoint, so its place is its parent's and the stream's
    # mount point is not in force; rcvoff, its canmount=off received, so
    # it is kept and not mounted, at T as after the restore; rcvn, its
    # snapshot_limit=none received (a local 7 is set after T, and the
    # restore ends with the received none in force). Their values and
    # sources are kept in rcv-cases.tsv.
    z 60 zfs create -o mountpoint=/skz-rcvx "$POOL/xsrc"
    rfiles /skz-rcvx x1
    send_recv "$POOL/xsrc" "$POOL/rcvx" -x mountpoint
    z 60 zfs create -o mountpoint=/skz-rcvoff "$POOL/osrc"
    rfiles /skz-rcvoff o1
    z 60 zfs set canmount=off "$POOL/osrc"
    send_recv "$POOL/osrc" "$POOL/rcvoff"
    z 60 zfs create -o snapshot_limit=none "$POOL/nsrc"
    send_recv "$POOL/nsrc" "$POOL/rcvn"
    zfs get -H -o name,property,value,received,source mountpoint,canmount "$POOL/rcvx" "$POOL/rcvoff" \
        > "$CDIR/rcv-cases.tsv" 2>&1 || rig_error "zfs get of $POOL/rcvx's and $POOL/rcvoff's sources failed"
    zfs get -H -o name,property,value,received,source snapshot_limit "$POOL/rcvn" \
        >> "$CDIR/rcv-cases.tsv" 2>&1 || rig_error "zfs get of $POOL/rcvn's snapshot_limit failed"
    [ "$(awk -F'\t' '$1 ~ /\/rcvx$/ && $2 == "mountpoint" {print $3 " " $5}' "$CDIR/rcv-cases.tsv")" \
        = "$MNT/rcvx inherited from $POOL" ] || rig_error "$POOL/rcvx's mount point is not its parent's: not the case of -x"
    [ "$(awk -F'\t' '$1 ~ /\/rcvoff$/ {print $2 "=" $3 ":" $5}' "$CDIR/rcv-cases.tsv" | tr '\n' ' ')" \
        = 'mountpoint=/skz-rcvoff:received canmount=off:received ' ] \
        || rig_error "$POOL/rcvoff's mount point or canmount=off is not received: not the case of a received off"
    [ "$(awk -F'\t' '$1 ~ /\/rcvn$/ {print $2 "=" $3 ":" $5}' "$CDIR/rcv-cases.tsv")" = 'snapshot_limit=none:received' ] \
        || rig_error "$POOL/rcvn's snapshot_limit=none is not received: not the case of a received none"
}
# Node A at T, read through the snapshots and before any change.
restore_facts() {
    local t=$1 ds mp cm
    zfs get -H -p -o value createtxg "$POOL@$t" > "$CDIR/t-txg.txt" || rig_error "zfs get createtxg of $t failed"
    zpool status -g "$POOL" > "$CDIR/t-status.txt" || rig_error "zpool status -g failed"
    zfs list -H -p -o name,type,guid -r "$POOL" > "$CDIR/t-datasets.tsv" || rig_error "zfs list at T failed"
    zfs get -r -H -t filesystem -o name,value,source mountpoint "$POOL" > "$CDIR/t-mountpoints.tsv" || rig_error "zfs get mountpoint at T failed"
    zfs get -r -H -p -s local -t filesystem,volume -o name,property,value all "$POOL" > "$CDIR/t-local.tsv" || rig_error "zfs get -s local at T failed"
    zfs get -r -H -t filesystem -o name,value canmount "$POOL" > "$CDIR/t-canmount.tsv" || rig_error "zfs get canmount at T failed"
    zfs get -r -H -p -s received -t filesystem,volume -o name,property,value all "$POOL" > "$CDIR/t-received.tsv" || rig_error "zfs get -s received at T failed"
    zfs list -H -p -t snapshot -o name,guid -r "$POOL" > "$CDIR/t-snapshots.tsv" || rig_error "zfs list of the snapshots at T failed"
    : > "$CDIR/t-digest.tsv"
    # A filesystem that is not mounted at T (canmount off, as rcvoff's) has
    # no place and no files read: its .zfs is not reached.
    while IFS=$'\t' read -r ds mp cm; do
        [[ $mp == /* && $cm == on ]] || continue
        python3 -I "$HERE/restore_check.py" digest "$ds" "$mp/.zfs/snapshot/$t" >> "$CDIR/t-digest.tsv" \
            || rig_error "reading the files of $ds@$t failed"
    done < <(zfs list -H -r -t filesystem -o name,mountpoint,canmount "$POOL")
}
# After T: files changed, made and deleted; a dataset made beneath a;
# a's compression changed and b's set locally; the root's user property
# changed and one added on r; m's and i's mountpoints set locally, and
# rcv's received one overridden locally, and rcvn's received
# snapshot_limit; r renamed; v moved beneath a dataset made after T; the
# newer snapshot, held with the agent's tag.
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
    # T's quota and reservation changed: the properties step sets them to
    # none and the rollback step to T's (space:K:DS, fact space_set).
    z 60 zfs set quota=384M "$POOL/a"
    z 60 zfs set reservation=8M "$POOL/m"
    z 60 zfs set skz:tag=later "$POOL"
    z 60 zfs set skz:new=1 "$POOL/r"
    z 60 zfs set mountpoint=/skz-m2 "$POOL/m"
    z 60 zfs set mountpoint=/skz-i "$POOL/m/i"
    # The received mount point overridden locally: the restore must give
    # back the received one, which a plain zfs inherit hides (R1).
    z 60 zfs set mountpoint=/skz-rcv2 "$POOL/rcv"
    # rcvn's received snapshot_limit=none overridden locally (#230): the
    # restore returns the received none (d_restore_received).
    z 60 zfs set snapshot_limit=7 "$POOL/rcvn"
    rfiles /skz-rcv2 s2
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
# PATH: its device's MAJ,MIN in decimal, as strace -yy prints them.
rmajmin() {
    local t m
    t=$(stat -Lc %t "$1") && m=$(stat -Lc %T "$1") || return 1
    printf '%d,%d\n' "0x$t" "0x$m"
}
# Node A's pool, its GUID and its devices, for rec_c.
restore_nodea() {
    local g
    g=$(zpool get -Hp -o value guid "$POOL") || rig_error "zpool get guid of $POOL failed"
    {
        printf 'pool\t%s\t-\n' "$POOL"
        printf 'guid\t%s\t-\n' "$g"
        printf 'data\t%s\t%s\n' "$DEV" "$(rmajmin "$DEV")"
        printf 'log\t%s\t%s\n' "$SLOOP" "$(rmajmin "$SLOOP")"
        printf 'logfile\t%s\t-\n' "$WORK/rlog.img"
    } > "$CDIR/nodea.tsv" || rig_error "reading node A's devices failed"
}
# The writer on node A, beside the restore and the browse: 16 KiB
# records into a dataset made after the publish, each fsynced (through
# the log device), its count every half second (the reguid rig's).
restore_writer() {
    z 60 zfs create "$POOL/w"
    # shellcheck disable=SC2016 # python's own text
    python3 -c '
import os, sys, time
path, count = sys.argv[1], sys.argv[2]
fd = os.open(path, os.O_WRONLY | os.O_CREAT, 0o644)
buf = os.urandom(16384)
n, last = 0, 0.0
while True:
    os.pwrite(fd, buf, (n % 4096) * 16384)
    os.fsync(fd)
    n += 1
    t = time.monotonic()
    if t - last >= 0.5:
        with open(count + ".t", "w") as f:
            f.write("%d\n" % n)
        os.replace(count + ".t", count)
        last = t
' "$MNT/w/load" "$CDIR/writer.count" &
    WRITER=$!
    python3 -c 'import time; time.sleep(5)'
    kill -0 "$WRITER" 2>/dev/null || rig_error "the writer on node A ended"
}
restore_writer_end() {
    kill "$WRITER" 2>/dev/null || true
    wait "$WRITER" 2>/dev/null || true
    WRITER=""
}
# N: node A for rec_c: its status, its mount table, the writer's count on
# either side of the log's writes over 3 s, its events; each pool command
# under a limit, with lim's status beside the status and the events (a
# capture that failed or was cut is not evidence of no events).
cstate() {
    local n=$1 rc=0
    lim 30 zpool status -v -P "$POOL" > "$CDIR/c-status-$n.txt" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/c-status-$n.txt.rc"
    cat /proc/self/mounts > "$CDIR/c-mounts-$n.txt"
    cat "$CDIR/writer.count" > "$CDIR/c-writer-$n.txt" 2>/dev/null || echo 0 > "$CDIR/c-writer-$n.txt"
    # With an interval and -y, iostat reports the interval's rates.
    lim 30 zpool iostat -Hpv -P -y "$POOL" 3 1 > "$CDIR/c-iostat-$n.txt" 2>&1 || true
    cat "$CDIR/writer.count" >> "$CDIR/c-writer-$n.txt" 2>/dev/null || echo 0 >> "$CDIR/c-writer-$n.txt"
    rc=0
    # The bound is reguid_check.py's EVENTS_BOUND.
    lim 60 bash -c 'set -o pipefail; zpool events -v | head -n 200000' > "$CDIR/c-events-$n.txt" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/c-events-$n.txt.rc"
}
# POOL WORK LABEL: a run's cleanup, also after a run that failed, as the
# agent's advice has it: the pool's mounts (a browse mounts by hand),
# deepest first, its export, the serve the run left (WORK/serve.pid),
# WORK. What the check reads of WORK is kept first. 1 when the pool
# stayed imported.
restore_clean() {
    local pool=$1 work=$2 label=$3 mp pid f _i rc=0
    for f in manifest serve.out serve.err; do
        [ ! -f "$work/$f" ] || cp "$work/$f" "$CDIR/$label-$f"
    done
    while read -r mp; do
        lim 60 umount "$mp" || log "$NAME: umount $mp failed"
    done < <(awk -v p="$pool" '$1 == p || index($1, p "/") == 1 || index($1, p "@") == 1 { print $2 }' /proc/self/mounts | sort -r)
    if lim 30 zpool list -H "$pool" > /dev/null 2>&1; then
        lim 120 zpool export "$pool" || lim 120 zpool export -f "$pool" || rc=1
    fi
    pid=$(cat "$work/serve.pid" 2>/dev/null) || pid=""
    if [[ $pid =~ ^[0-9]+$ ]]; then
        kill -TERM "$pid" 2>/dev/null || true
        for _i in $(seq 1 120); do
            kill -0 "$pid" 2>/dev/null || break
            sleep 0.25
        done
        ! kill -0 "$pid" 2>/dev/null || kill -9 "$pid" 2>/dev/null || true
    fi
    rm -rf -- "${work:?}"
    return "$rc"
}
# The run under way, for cut-record.sh's cleanup should the course end
# in it: its pool, work directory and label.
RESTORE_LEFT=()
restore_left() {
    [ "${#RESTORE_LEFT[@]}" = 0 ] || restore_clean "${RESTORE_LEFT[@]}" > /dev/null 2>&1 || true
}
# The case's directory on the host (restore_escape, restore_dotdot),
# looked at by each of its runs before the cleanup.
ESC_HOST=""
# The private directory every run's altroot is made in (design §5.4: the
# agent refuses with exit 5 an altroot whose parent is not its own and
# 0700, or with a directory above it that another user can write in). A
# runner's workspace is the user runner's, so the altroots are not under
# CDIR. restore_check.py's controls read it from CDIR/alts.txt.
RESTORE_ALTS=/root/skz-alts
# DIR: what the agent asks of an altroot's parent, as far as owners and
# modes show it (no ACL is read), holds for DIR, or the rig's error: DIR
# root's, 0700 and no link; every directory above it root's with no group
# or other write, or sticky.
bar_premise() {
    local d=$1 p o m
    if [ -L "$d" ] || [ "$(stat -c '%u %a' "$d")" != "0 700" ]; then
        rig_error "$d is not root's, mode 700 and no link: $(stat -c '%U %a %F' "$d")"
    fi
    p=$(dirname "$(realpath "$d")")
    while :; do
        read -r o m < <(stat -c '%u %a' "$p")
        if [ "$o" != 0 ] || { [ $((8#$m & 8#022)) != 0 ] && [ $((8#$m & 8#1000)) = 0 ]; }; then
            rig_error "$p, above $d, is not root's with no group or other write, nor sticky: $(stat -c '%U %a' "$p")"
        fi
        [ "$p" != / ] || break
        p=$(dirname "$p")
    done
}
# LABEL ALT: what lies in ESC_HOST or is mounted on it or beneath it,
# and the altroot with its links followed, into CDIR/host-LABEL.tsv
# (restore_check.py's case_lines).
esc_look() {
    local label=$1 alt=$2 host
    host=$(realpath "$ESC_HOST") || rig_error "realpath of $ESC_HOST failed"
    {
        printf 'alt\t%s\n' "$(realpath "$alt")"
        find "$host" -mindepth 1 -printf 'entry\t%P\n'
        awk -v h="$host" '$2 == h || index($2, h "/") == 1 { print "mount\t" $0 }' /proc/self/mounts
    } > "$CDIR/host-$label.tsv" || rig_error "the look at $ESC_HOST after the $label failed"
}
# LABEL CMD POOL T [OPTION...]: one run of the agent (restore or browse) on node A's
# machine, with a clone, a work directory, an altroot and a pool of its
# own; paused at each point of points-LABEL.txt and traced; what the
# pool holds once it has ended; its cleanup.
restore_run() {
    local label=$1 cmd=$2 pool=$3 t=$4 work=$WORK/ra-$1 alt=$RESTORE_ALTS/$1 rc=0
    local extra=()
    shift 4
    extra+=("$@")
    mkdir "$alt" || rig_error "mkdir of $alt failed"
    if [ "$cmd" = restore ]; then
        rm -f "$WORK/ralog-$label.img"
        fallocate -l 256M "$WORK/ralog-$label.img" || rig_error "fallocate of the $label's log failed"
        extra+=(--log "$WORK/ralog-$label.img")
    fi
    RESTORE_LEFT=("$pool" "$work" "$label")
    # Plain, unless the options after T give a choice (M4.5f10).
    skz_plain_agent "$AGENT" "${extra[@]}"
    extra+=("${SKZ_PLAIN_AGENT[@]}")
    mark "restore-$label-begin"
    lim 1500 python3 -I "$HERE/restore_check.py" drive "$CDIR" "$label" "$CDIR/points-$label.txt" trace -- \
        "$AGENT" "$cmd" --endpoint "$SKZ_S3_ENDPOINT" --bucket "$SKZ_S3_BUCKET" --source "cut-$NAME" \
        --snapshot "$t" --clone "$NAME-$label" --pool "$pool" --altroot "$alt" --work "$work" \
        --launcher "$CUT_LAUNCHER" --reguid "$CUT_REGUID" --skyzfsd "$CUT_CLONE_SKYZFSD" --run-dir "$WORK/crun" \
        "${extra[@]}" > "$CDIR/$label.drive" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/$label.drive.rc"
    mark "restore-$label-end"
    log "$NAME: the $label ended $(cat "$CDIR/$label.rc" 2>/dev/null || echo '(no status)'), its driver $rc"
    rc=0
    lim 600 python3 -I "$HERE/restore_check.py" seen "$cmd" "$pool" "$alt" "$CDIR/seen-$label.json" \
        > "$CDIR/seen-$label.err" 2>&1 || rc=$?
    [ "$rc" = 0 ] || log "$NAME: the look at the $label's pool ended $rc (seen-$label.err)"
    [ -z "$ESC_HOST" ] || esc_look "$label" "$alt"
    restore_clean "$pool" "$work" "$label" > "$CDIR/$label.clean" 2>&1 \
        || rig_error "the $label's cleanup left $pool imported ($label.clean)"
    RESTORE_LEFT=()
    rm -f "$WORK/ralog-$label.img"
    # The driver's own failure (not the agent's: that is in LABEL.rc) is
    # the rig's: 3 is a run that did not end in its limit, which the
    # check reads from LABEL.rc.
    case $(cat "$CDIR/$label.drive.rc") in
        0|3) ;;
        *) rig_error "the driver of the $label ended $(cat "$CDIR/$label.drive.rc"): $(tail -n 2 "$CDIR/$label.drive")" ;;
    esac
}
# rec_c's controls, each its fault on node A between two captures of its
# own, CTL-b and CTL-a, and undone after (restore_check.py's
# C_EXPECTED): the log device offline through the second; offline and
# online again before it; a dataset unmounted; a file system mounted
# over one of node A's mount points; the writer stopped.
restore_c_controls() {
    local target
    target=$(zfs get -H -o value mountpoint "$POOL/m") || rig_error "zfs get mountpoint of $POOL/m failed"
    cstate ctl_c_online-b
    z 60 zpool offline "$POOL" "$SLOOP"
    cstate ctl_c_online-a
    z 60 zpool online "$POOL" "$SLOOP"
    python3 -c 'import time; time.sleep(3)'
    cstate ctl_c_events-b
    z 60 zpool offline "$POOL" "$SLOOP"
    z 60 zpool online "$POOL" "$SLOOP"
    python3 -c 'import time; time.sleep(3)'
    cstate ctl_c_events-a
    cstate ctl_c_mounts-b
    z 60 zfs unmount "$POOL/a/b"
    cstate ctl_c_mounts-a
    z 60 zfs mount "$POOL/a/b"
    cstate ctl_c_target-b
    z 30 mount -t tmpfs skz-ctl "$target"
    cstate ctl_c_target-a
    z 30 umount "$target"
    cstate ctl_c_writer-b
    kill -STOP "$WRITER"
    python3 -c 'import time; time.sleep(1)'
    cstate ctl_c_writer-a
    kill -CONT "$WRITER"
}
# T: the restore and the browse of snap/T on node A's machine, node A's
# pool imported and written, and rec_c's captures and controls.
restore_main() {
    local t=$1
    restore_writer
    restore_nodea
    zfs list -H -o name -r "$POOL" > "$CDIR/now-datasets.txt" || rig_error "zfs list of $POOL failed"
    zfs get -r -H -p -s local -o name,property,value all "$POOL" > "$CDIR/now-local.tsv" \
        || rig_error "zfs get -s local of $POOL failed"
    python3 -I "$HERE/restore_check.py" points "$CDIR" skzr > "$CDIR/points-restore.txt" \
        || rig_error "restore_check.py points failed"
    # A browse has no looks.
    : > "$CDIR/points-browse.txt"
    echo "$WORK" > "$CDIR/work.txt"
    rm -rf -- "$RESTORE_ALTS"
    mkdir -m 0700 "$RESTORE_ALTS" || rig_error "mkdir of $RESTORE_ALTS failed"
    bar_premise "$RESTORE_ALTS"
    echo "$RESTORE_ALTS" > "$CDIR/alts.txt"
    mkdir -p "$WORK/crun"
    # The restore and the browse queue an event for each command they
    # run, and rec_c_events reads the window from m0 to m2 in one queue:
    # one that dropped m0's or m1's last record leaves the window not
    # known whole (an ERROR). The queue's length is said in the log.
    if [ -w /sys/module/zfs/parameters/zfs_zevent_len_max ]; then
        echo 65536 > /sys/module/zfs/parameters/zfs_zevent_len_max || true
    fi
    log "$NAME: zfs_zevent_len_max $(cat /sys/module/zfs/parameters/zfs_zevent_len_max 2>/dev/null || echo unknown)"
    AT_CLEANUP=restore_left
    cstate m0
    restore_run restore restore skzr "$t"
    cstate m1
    restore_run browse browse skzb "$t"
    cstate m2
    restore_c_controls
    restore_writer_end
    restore_escape
    restore_dotdot
    restore_nologin
    restore_heads
}
# The lead's case on #230 at 1960f5b, in a publish of its own after the
# main runs, since its restore and browse must end 1: esc, whose content
# holds b, an absolute link to a directory of the host (ESC_HOST), and
# esc/b, whose mount point lies beneath that link; beside them the
# control, ein, whose c is a relative link to its own directory real,
# and ein/c beneath it. In the agent's mount order ein/c comes before
# esc/b (the same depth, and ein before esc), so the control mounts
# before the run ends. Node A never mounts a child through its link:
# each is unmounted before its place becomes the link. What the runs
# must do is restore_check.py's case_lines.
restore_escape() {
    ESC_HOST=$WORK/esc-host
    rm -rf -- "$ESC_HOST"
    mkdir -p "$ESC_HOST"
    z 60 zfs create "$POOL/esc"
    rfiles "$MNT/esc" e1
    z 60 zfs create "$POOL/esc/b"
    rfiles "$MNT/esc/b" e2
    z 60 zfs unmount "$POOL/esc/b"
    rmdir "$MNT/esc/b" || rig_error "rmdir of $MNT/esc/b failed"
    ln -s "$ESC_HOST" "$MNT/esc/b" || rig_error "the link $MNT/esc/b failed"
    z 60 zfs create "$POOL/ein"
    mkdir "$MNT/ein/real" || rig_error "mkdir of $MNT/ein/real failed"
    z 60 zfs create "$POOL/ein/c"
    rfiles "$MNT/ein/c" c1
    z 60 zfs unmount "$POOL/ein/c"
    rmdir "$MNT/ein/c" || rig_error "rmdir of $MNT/ein/c failed"
    ln -s real "$MNT/ein/c" || rig_error "the link $MNT/ein/c failed"
    publish_case esc
    if [ -n "$CASE_T" ]; then
        : > "$CDIR/points-restore-esc.txt"
        : > "$CDIR/points-browse-esc.txt"
        restore_run restore-esc restore skze "$CASE_T"
        restore_run browse-esc browse skzf "$CASE_T"
    fi
    ESC_HOST=""
}
# #230 at efbfe31, after the escape case, in a publish of its own
# (snap/T3): esc/b's place is a directory again, so that the only place
# that leads out is dd/c's. dd holds l, an absolute link to the host's
# directory sub, and dd/c's mount point is DD/l/../m: DD/m with its dots
# taken off by text, the host's m with the link followed first, as the
# kernel and zfs mount take it. dd/c is made with -u and never mounted
# on node A. The restore and the browse must refuse the dots before any
# mount (#230 at 0ce4c60, B-2): restore_check.py's case_lines.
restore_dotdot() {
    local got
    ESC_HOST=$WORK/dd-host
    rm -rf -- "$ESC_HOST"
    mkdir -p "$ESC_HOST/sub"
    rm -- "$MNT/esc/b" || rig_error "rm of the link $MNT/esc/b failed"
    mkdir "$MNT/esc/b" || rig_error "mkdir of $MNT/esc/b failed"
    z 60 zfs create "$POOL/dd"
    ln -s "$ESC_HOST/sub" "$MNT/dd/l" || rig_error "the link $MNT/dd/l failed"
    mkdir "$MNT/dd/m" || rig_error "mkdir of $MNT/dd/m failed"
    z 60 zfs create -u -o mountpoint="$MNT/dd/l/../m" "$POOL/dd/c"
    # The case holds only if ZFS keeps the dots as written and dd/c was
    # not mounted.
    got=$(zfs get -H -o value mountpoint,mounted "$POOL/dd/c" | tr '\n' ' ') \
        || rig_error "zfs get of dd/c failed"
    [ "$got" = "$MNT/dd/l/../m no " ] || rig_error "dd/c is not as made: $got"
    publish_case dd
    if [ -n "$CASE_T" ]; then
        : > "$CDIR/points-restore-dd.txt"
        : > "$CDIR/points-browse-dd.txt"
        restore_run restore-dd restore skzg "$CASE_T"
        restore_run browse-dd browse skzj "$CASE_T"
    fi
    ESC_HOST=""
}
# The lead's case on #230 after efbfe31, in a publish of its own
# (snap/T4): dd/c's mount point is set to DD/m (it mounts there on node
# A), so that the only dotted mount point is nl/c's. nl holds l, an
# absolute link to the host's directory sub, and nl/c's mount point is
# NL/l/nologin/../../x: a missing component after the link, then two
# dots, which leads to the host's x. nl/c is made with -u and never
# mounted on node A. What the restore must do is case_lines.
restore_nologin() {
    local got
    ESC_HOST=$WORK/nl-host
    rm -rf -- "$ESC_HOST"
    mkdir -p "$ESC_HOST/sub"
    z 60 zfs set mountpoint="$MNT/dd/m" "$POOL/dd/c"
    z 60 zfs create "$POOL/nl"
    ln -s "$ESC_HOST/sub" "$MNT/nl/l" || rig_error "the link $MNT/nl/l failed"
    z 60 zfs create -u -o mountpoint="$MNT/nl/l/nologin/../../x" "$POOL/nl/c"
    got=$(zfs get -H -o value mountpoint,mounted "$POOL/nl/c" | tr '\n' ' ') \
        || rig_error "zfs get of nl/c failed"
    [ "$got" = "$MNT/nl/l/nologin/../../x no " ] || rig_error "nl/c is not as made: $got"
    publish_case nl
    if [ -n "$CASE_T" ]; then
        : > "$CDIR/points-restore-nl.txt"
        restore_run restore-nl restore skzi "$CASE_T"
    fi
    ESC_HOST=""
}
# The browse of the heads (--head), in a publish of its own (snap/T5):
# nl/c's mount point is set to NL/x (it mounts there on node A), so that
# no mount point is dotted and none leads out; hf/c's place is a file in
# hf, and hl/c's a relative dangling link in hl, both made with -u and never
# mounted on node A. The host's directory is dd-host, which nothing
# leads to any more. What the browse must do is case_lines.
restore_heads() {
    local got
    ESC_HOST=$WORK/dd-host
    z 60 zfs set mountpoint="$MNT/nl/x" "$POOL/nl/c"
    z 60 zfs create "$POOL/hf"
    z 60 zfs create -u "$POOL/hf/c"
    : > "$MNT/hf/c" || rig_error "the file $MNT/hf/c failed"
    z 60 zfs create "$POOL/hl"
    z 60 zfs create -u "$POOL/hl/c"
    # Relative, and to nowhere inside hl: dangling and not leading out
    # (#232's review), which the escape and dots cases test.
    ln -s nowhere "$MNT/hl/c" || rig_error "the link $MNT/hl/c failed"
    # zfs get lists the datasets by name, not in the order given.
    got=$(zfs get -H -o value mountpoint,mounted "$POOL/dd/c" "$POOL/hf/c" "$POOL/hl/c" "$POOL/nl/c" \
        | tr '\n' ' ') || rig_error "zfs get of the heads case's children failed"
    [ "$got" = "$MNT/dd/m yes $MNT/hf/c no $MNT/hl/c no $MNT/nl/x yes " ] \
        || rig_error "the heads case's children are not as made: $got"
    publish_case hd
    if [ -n "$CASE_T" ]; then
        : > "$CDIR/points-head-hd.txt"
        restore_run head-hd browse skzh "$CASE_T" --head
    fi
    ESC_HOST=""
}
# CASE: the agent's publish of node A as it is, for a case of the course
# (publish-CASE, trace-CASE.tsv), node B's row of it (snaprow-CASE.txt)
# and CASE.tsv (the snapshot's name, node A's mount point, the host's
# directory with its links followed, node A's pool); the snapshot's name
# in CASE_T. A publish that fails, or that node B does not find, is the
# verdict publish_CASE, and CASE_T is empty.
CASE_T=""
publish_case() {
    local c=$1 prc why
    acmd "publish-$c" publish --limit-s 600 --trace-points "$CDIR/trace-$c.tsv"
    prc=$(cat "$CDIR/publish-$c.rc")
    CASE_T=$(awk -F '\t' 'NF >= 4 && $4 != "" { t = $4 } END { print t }' "$CDIR/trace-$c.tsv" 2>/dev/null)
    if [ "$prc" != 0 ] || [ -z "$CASE_T" ]; then
        why="the agent's publish of the case $c ended $prc, its trace naming '$CASE_T'"
        verdict "publish_$c" "$why: $(tail -n 2 "$CDIR/publish-$c.err")"
        CASE_T=""
        return 0
    fi
    if ! snaprow "$CASE_T" "snaprow-$c.txt"; then
        verdict "publish_$c" "the agent's publish of $CASE_T ended 0 and node B finds no snap/$CASE_T"
        CASE_T=""
        return 0
    fi
    printf 't\t%s\nmnt\t%s\nhost\t%s\nnodea\t%s\n' "$CASE_T" "$MNT" "$(realpath "$ESC_HOST")" "$POOL" \
        > "$CDIR/$c.tsv"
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
    if snaprow "$t" snaprow.txt; then
        restore_main "$t"
    elif [ "$prc" = 0 ]; then
        verdict publish_ref "the agent's publish of $t ended 0 and node B finds no snap/$t"
    fi
    export_pool
    losetup -d "$SLOOP"; SLOOP=""
    rm -f "$WORK/rlog.img"
}
