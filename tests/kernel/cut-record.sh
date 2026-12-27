#!/usr/bin/env bash
# The cut rig's recordings (M2.T1): real pools whose every request is
# recorded, for the reference for cuts (cut_ref.py) and its check
# (cut_check.py).
#
#   cut-record.sh OUT [WORK] [RECORDING...]
#
# The stack while recording, from a zeroed device:
#
#   ZFS pool ── dm-log-writes ── loop ── a file
#                  └─ its log ── loop ── a file
#
# Every recording begins before `zpool create`, so the base image is
# zeros and the record holds the pool's whole life. Each recording ends
# with the pool exported. Between them nothing is kept but what OUT/NAME
# holds: the fixture (cut_ref.py fixture), the pool's `txgs` kstat at
# the end of each session, and the check's results.
#
# The recordings (all by default, or those named):
#   life       create, load with snapshots, export, import, more load
#              with a snapshot destroyed, export
#   rewind     create, load, export, an import rewound a few groups
#              (zpool import -T), load, export
#   rewindsync as rewind, then after the import a small write and a
#              `zpool sync` at a time until the newest group that wrote
#              passes the abandoned history's newest (zdb -u after the
#              export); OUT/NAME/rewind-sync.txt says how many and how
#              long
#   rewindf    create, load, export, the newest group's root block (the
#              MOS's objset, all its copies) overwritten with zeros
#              through the recorded device, `zpool import -F` (or
#              -FX where -F is refused: import_rewind_f), load,
#              export; OUT/NAME/rewind-f.txt says what the import said
#   slog       the product's layout (design §6.1): the data device
#              recorded, a log device of 256 MiB on another loop file
#              (not recorded); after the create an export, a copy of
#              the log device (its labels, no intent log: what a restore
#              can place beside the data device for zdb) and an import;
#              then load with synchronous writes going on (dd
#              oflag=sync, 4 KiB at a time, into the intent log), export
#   multihost  multihost=on (the host id is 5eed1234 for every
#              recording), load for 20 s, so that MMP writes uberblocks
#              of its own; MMP at a 100 ms interval with no failure
#              intervals and one import interval (see below)
#   config     a change of the pool's configuration: a comment, a new
#              guid (reguid), a mirror attached and detached
#   stray      flushes that ZFS did not ask for, every 2 ms while the
#              pool is loaded (fsync of the block device), with the back
#              labels' writes held 20 ms (dm-delay) so that flushes fall
#              between a group's uberblock writes
#   autotrim   autotrim=on with a trim batch of 4 groups, files deleted,
#              then a manual trim
#   full       a pool filled to ENOSPC, then rewritten in place, so that
#              ZFS reuses freed blocks at once
#
# A session of the pool (create or import, to export) is bracketed in
# the record by the marks `session-K-begin` (just before the create or
# the import) and `session-K-end`, and the
# pool's `txgs` kstat is copied to OUT/NAME/txgs-K.txt just before the
# end mark: the check holds the reference's cuts of each session against
# the groups ZFS says it synced.
#
# Knobs: CUT_VDEV_MB=512 (the pool's device), CUT_LOG_MB=8192 (the
# record's device, sparse), CUT_FILES=6 (files per sync of the load).
#
# CUT_SERVER=daemon (M2.T3) records through the daemon instead: the
# pool's device is a volume that skyzfsd serves (CUT_SKYZFSD, a build
# with its test hooks), from a directory under WORK, and the record is
# the daemon's own request log (DIR/requests.tsv: when the store applied
# each write, the bytes of every write to the labels, each flush's
# barrier and each cut the daemon counted). The marks go to
# DIR/marks.tsv with CLOCK_MONOTONIC, the request log's clock. Its
# status is read into DIR/status.txt before it is stopped (SIGTERM) and
# its device deleted (detach), and the
# check is called with the request log in place of LOG and `-` for
# BASE. stray's 20 ms delay of the back labels has no place below the
# daemon and is left out.
# With CUT_HOLD=1 as well (M2.T3, second stage) the daemon holds cuts
# (`serve --hold-cuts`), and a holder (cut_hold.py) stands in for the
# uploader beside the recording: it writes each cut being uploaded onto
# an image of the rig's, hashes the blocks of its map, and releases it;
# after the export it records what is held beside the status and
# drains. Its files (DIR/held*.tsv, held-final.txt, status-held.txt,
# holder.log) are for the check's second stage.
# With CUT_UPLOAD=1 instead (M2.T3, the daemon's uploads, M2.4c) the
# volume is made in object storage too (`create --endpoint --bucket
# --volume`; the endpoint and bucket from SKZ_S3_ENDPOINT and
# SKZ_S3_BUCKET, the keys from AWS_ACCESS_KEY_ID and
# AWS_SECRET_ACCESS_KEY, the volume named cut-NAME), so the daemon holds
# its cuts and uploads each one itself, and no holder runs (the daemon
# refuses `release` while it uploads). A watcher (cut_watch.py) stands
# beside the recording as node B: CUT_NODEB, bins/skyzfs-nodeb, reads
# head and the cut's row twice a second and fetches each cut head comes
# to hold. After the export the recording waits up to 300 s for the
# daemon to upload what it still holds (`upload_state idle` and
# `cuts_held 0`; DIR/drain.txt says how it ended), then the watcher
# fetches head once more and ends. Its files (DIR/uploaded*.tsv,
# rows.tsv, watch.log) are for the check's upload lines.
# The recordings umoved, urow, ukill, ulease, ulost, uv1 and uv1moved
# are made only then: the uploader beside another writer, a kill between
# a commit and its cut's release, the lease, and a row of version 1 (the
# upload courses, below rec_failed).
# The publish courses (the channel rig, skyzfs-publish-rig.yml; below
# rec_ufailed) are made then too, by name only: pplain, prewind,
# prewindf, prewindc, pkill, pkillman, pkillpub, pchannel, passist,
# ptrim, ptrimnw, ptrimkd, plist, plistnc, pback, pbacknc, pretire and
# pkillret. An agent
# (publish_agent.py) asks the daemon through its channel to publish
# snapshots of the pool, and
# DIR/ends.tsv gets each answer under the course's label for it, for
# publish_check.py (their CUT_CHECK).
# The sweep rig's courses (skyzfs-sweep-rig.yml, M4.T0's sweep courses;
# in sweep-record.sh, which says what they do) are made then too, by name
# only: srestart, splain, skillput and senc, with sweep_check.py as their
# CUT_CHECK. They alone serve with --sweep.
# The agent rig's courses (skyzfs-agent-rig.yml, M2.T5 stage 1; in
# agent-record.sh, which says what they do) are made then too, by name
# only: aplain, adaemon, arare, arun, afail and aretain, with
# agent_check.py as their CUT_CHECK (it hands afail to
# agent_fail_check.py and aretain to agent_retain_check.py).
# The restore rig's course (skyzfs-restore-rig.yml, M3 N2; in
# restore-record.sh) is made then too, by name only: rlater, with
# restore_check.py as its CUT_CHECK.
# The agent rig's bound courses (skyzfs-agent-rig.yml, parts b and bd;
# in bound-record.sh) are made then too, by name only: abound and aboundd
# (on a volume of 1 GiB), with agent_check.py as their CUT_CHECK (it
# hands them to agent_bound_check.py).
# After each recording, CUT_CHECK (default: the check, cut_check.py)
# runs as `$CUT_CHECK NAME DIR LOG BASE DEV_BYTES [LOG_DEVICE_IMAGE]`; CUT_CHECK=none
# records only. Exit: 0 when every recording was made and checked, 1
# when a check gave a verdict against a cut, 2 for the rig's own error.
#
# A pool with multihost=on that was not exported, which is what every
# cut of it before the export is (and what a restore or a node B meets
# whenever the pool's own node did not export it), cannot be imported
# read-only in ZFS 2.4.1, on any device. The import first waits out the
# activity check (failure intervals x interval x 2, 20 s at the
# defaults; 1 s at the least) and then makes a claim: it writes
# uberblocks with a random MMP sequence to every writable leaf and reads
# them back over 10 intervals (spa_activity_check_claim,
# mmp_claim_uberblock; only the tryimport, an extreme rewind and zdb are
# spared). A readonly=on import opens no leaf for writing, so the claim
# has no good write, and zpool says "pool is imported on host
# '<unknown>' (hostid=0)", which is not about a host id at all (runs
# 43638676548 and 43645075993, the second from a writable device). So
# the check imports such a pool writable, from a copy of the cut, and
# the recording shortens MMP's timings so that an import takes about 2 s
# and not 30 s. A restore of such a pool must import it writable, and
# expect the claim's writes and that wait.
#
# Needs root, ZFS with zdb, dm-log-writes. For a throwaway machine: it
# creates a pool named skzcut.
# The recordings are called by name ("rec_$r"), which shellcheck cannot
# follow to them and the functions they call.
# shellcheck disable=SC2329
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# The writes to the device below are O_DIRECT, which uutils' dd on
# ubuntu-26.04 does not do the GNU way: run "$DD" for them.
# shellcheck source=tests/lib/gnu-dd.sh
. "$HERE/../lib/gnu-dd.sh"
# A pool command after a failure, under a limit that holds even where it
# cannot be killed (CLAUDE.md).
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
# skz_plain_create: the choice of encryption (--no-encryption) of a
# create with --endpoint, where the build offers it (M4.5f10).
# shellcheck source=tests/lib/skz-plain.sh
. "$HERE/../lib/skz-plain.sh"
OUT=${1:?usage: cut-record.sh OUT [WORK] [RECORDING...]}
WORK=${2:-/mnt/skz-cut}
shift $(( $# >= 2 ? 2 : 1 ))
ALL="life slog rewind rewindsync rewindf multihost config stray autotrim full"
# Only where the daemon holds cuts (CUT_HOLD=1): what the ten above
# never make the daemon do (M2.T3).
HELD_ONLY="bound boundsparse edges takeover failed"
[ "$(id -u)" = 0 ] || { echo "needs root" >&2; exit 64; }
mkdir -p "$OUT" "$WORK"
OUT=$(cd "$OUT" && pwd)
POOL=skzcut
MNT=/skzcut
LW=skz-cut-lw
DEV=/dev/mapper/$LW
VDEV_MB=${CUT_VDEV_MB:-512}
LOG_MB=${CUT_LOG_MB:-8192}
FILES=${CUT_FILES:-6}
CHECK=${CUT_CHECK:-python3 $HERE/cut_check.py}
SERVER=${CUT_SERVER:-log-writes}
SKYZFSD=${CUT_SKYZFSD:-}
HOLD=${CUT_HOLD:-0}
UPLOAD=${CUT_UPLOAD:-0}
NODEB=${CUT_NODEB:-}
# The passphrase file node B reads the recording's volume with, where it is
# encrypted (senc alone: sw_pre_senc sets it, once the volume's name is
# taken); unset, node B is given --plain. cut_watch.py and nodeb_check.py
# read it from the environment. It is a course's to set, never the caller's.
unset SKZ_NODEB_PASSPHRASE_FILE
S3_ENDPOINT=${SKZ_S3_ENDPOINT:-}
S3_BUCKET=${SKZ_S3_BUCKET:-}
# unostore: the commands that take object storage down and bring it back.
S3_DOWN=${CUT_S3_DOWN:-}
S3_UP=${CUT_S3_UP:-}
[ "$SERVER" != daemon ] || [ "$HOLD" != 1 ] || ALL="$ALL $HELD_ONLY"
# Only where the daemon uploads (CUT_UPLOAD=1): the uploader beside
# another writer, a kill between a commit and its release, the lease
# (M2.4c; the courses below), and a row of version 1 (F1).
UPLOAD_ONLY="umoved urow ukill ulease ulost uv1 uv1moved"
# By name only, until they have run stable: object storage down at the
# start, a kill inside an upload, a failed volume.
UPLOAD_NAMED="unostore ukillput ufailed"
# The channel rig's (skyzfs-publish-rig.yml), by name only.
PUBLISH_NAMED="pplain prewind prewindf prewindc pkill pkillman pkillpub pchannel passist ptrim ptrimnw ptrimkd plist plistnc pback pbacknc pretire pkillret"
# The agent rig's (skyzfs-agent-rig.yml; agent-record.sh), by name only.
AGENT_NAMED="aplain adaemon arare arun afail aretain"
# The restore rig's (skyzfs-restore-rig.yml; restore-record.sh), by name only.
RESTORE_NAMED="rlater"
# The agent rig's bound course (part b; bound-record.sh), by name only.
BOUND_NAMED="abound aboundd"
CACHE_NAMED="cput cpend cswap cadv ckill cnodesc"
# The clone courses (clone-record.sh, the cache rig), by name only.
CLONE_NAMED="clplain clkill clrefuse"
# The bound under the floor (cache-under-record.sh, the cache rig, M3.8),
# by name only here, as the cache rig's other courses: the cache rig's
# workflow names it in its default list (since M3.8 step 2, #243).
UNDER_NAMED="cunder"
# A small file system filled to the brim (cache-full-record.sh, the cache
# rig, M3.8 step 3), by name only here, as the cache rig's other courses:
# the cache rig's workflow names them in its default list (since M3.8
# step 4, #248).
FULL_NAMED="cfull cfullb cfullu"
# Eviction within the bound and its control (cache-evict-record.sh,
# the cache rig, M3.8), by name only: not in the cache rig's default list
# until it has run stable.
EVICT_NAMED="cevict cevictne"
# The bound's hold and the floor, with their controls (cache-hold-record.sh,
# the cache rig, M3.8), by name only: not in the cache rig's default list
# until they have run stable.
CHOLD_NAMED="chold choldhe choldnw cfloor cfloornf"
# A restart in the middle of an eviction and its control
# (cache-kevict-record.sh, the cache rig, M3.8), by name only: not in the
# cache rig's default list until it has run stable.
KEVICT_NAMED="ckevict"
# The bar during a hold and the scrub's pass-through (cache-bar-record.sh,
# the cache rig, M3.8 steps 6 and 6b), by name only: not in the cache
# rig's default list until it has run stable.
BAR_NAMED="cbar"
# Writes held by the bound beyond the tag depth, and its control
# (cache-tags-record.sh, the cache rig, M3.8), by name only: not in the
# cache rig's default list until they have run stable.
CTAGS_NAMED="chtags chtagsc"
# A restart with no cut held and its start check, with its control
# (cache-start-record.sh, the cache rig, M3.8, #267), by name only: not in
# the cache rig's default list until they have run stable.
CSTART_NAMED="cstart cstartc"
# The operator's exit of the stop, `skyzfsd rebase` and `skyzfs-agent
# rebase`, with its control (cache-rebase-record.sh, the cache rig, M3.8
# Q8), by name only: crebase leaves a suspended pool, so it runs last in
# its job, and neither is in the cache rig's default list.
CREBASE_NAMED="crebase crebasec"
# The keep of a stopped cache volume, `skyzfsd rebase --keep-local`, with
# its controls (cache-keep-record.sh, the cache rig, M3.10), by name only.
CKEEP_NAMED="kkeep kkeep-blocks kkeep-kills kkeep-refuse kkeep-rule kkeep-cost"
# Hydration and promotion of a cache volume, the kills at the promotion's
# steps and the controls (cache-hyd-record.sh, the cache rig, M3.7), by
# name only: not in the cache rig's default list until they have run stable.
CHYD_NAMED="chyd chydk chydc"
# Hydration with object storage out of reach mid-walk, the foreground
# during the walk, an upload across the promotion, and a cut held across it
# (cache-hydm-record.sh, cache-hydl-record.sh, cache-hydu-record.sh,
# cache-hydh-record.sh, the cache rig, M3.7), by name only, as chyd's.
CHYDB_NAMED="chydm chydl chydu chydh"
# The export's retry made to run (rec_busy), by name only.
BUSY_NAMED="busy"
# The sweep rig's courses (skyzfs-sweep-rig.yml; sweep-record.sh), by
# name only: the only courses that serve with --sweep.
SWEEP_NAMED="srestart splain skillput senc"
KNOWN="$ALL $BUSY_NAMED"
[ "$UPLOAD" != 1 ] || { ALL="$ALL $UPLOAD_ONLY"; KNOWN="$ALL $UPLOAD_NAMED $PUBLISH_NAMED $SWEEP_NAMED $AGENT_NAMED $RESTORE_NAMED $BOUND_NAMED $CACHE_NAMED $CLONE_NAMED $UNDER_NAMED $FULL_NAMED $EVICT_NAMED $CHOLD_NAMED $BAR_NAMED $CSTART_NAMED $CREBASE_NAMED $CKEEP_NAMED $CHYD_NAMED $CHYDB_NAMED $KEVICT_NAMED $CTAGS_NAMED $BUSY_NAMED"; }
RECS=${*:-$ALL}
case $SERVER in
    log-writes) ;;
    daemon) [ -x "$SKYZFSD" ] || { echo "CUT_SERVER=daemon needs CUT_SKYZFSD, the daemon's binary" >&2; exit 64; }
            DEV="" ;;
    *) echo "CUT_SERVER is log-writes or daemon, not $SERVER" >&2; exit 64 ;;
esac
if [ "$UPLOAD" = 1 ]; then
    [ "$SERVER" = daemon ] || { echo "CUT_UPLOAD=1 needs CUT_SERVER=daemon" >&2; exit 64; }
    [ "$HOLD" != 1 ] || { echo "CUT_UPLOAD=1 and CUT_HOLD=1 exclude each other: an uploading daemon refuses the holder's release" >&2; exit 64; }
    [ -x "$NODEB" ] || { echo "CUT_UPLOAD=1 needs CUT_NODEB, node B's binary" >&2; exit 64; }
    [ -n "$S3_ENDPOINT" ] && [ -n "$S3_BUCKET" ] || { echo "CUT_UPLOAD=1 needs SKZ_S3_ENDPOINT and SKZ_S3_BUCKET" >&2; exit 64; }
fi
for v in "$VDEV_MB" "$LOG_MB" "$FILES"; do [[ $v =~ ^[0-9]+$ ]] || { echo "not a number: $v" >&2; exit 64; }; done
for r in $RECS; do [[ " $KNOWN " == *" $r "* ]] || { echo "no recording $r (there are: $KNOWN)" >&2; exit 64; }; done
# busy holds the pool with zinject, which only the cut rig installs (the
# review of #226, S3).
if [[ " $RECS " == *" busy "* ]] && ! command -v zinject > /dev/null; then
    echo "busy needs zinject (Ubuntu's package zfs-test)" >&2; exit 64
fi
# The agent rig's courses and their checks of what they need.
# shellcheck source=tests/kernel/agent-record.sh
. "$HERE/agent-record.sh"
# The restore rig's course, which uses the agent courses' helpers.
# shellcheck source=tests/kernel/restore-record.sh
. "$HERE/restore-record.sh"
# The agent rig's bound course, which uses them too.
# shellcheck source=tests/kernel/bound-record.sh
. "$HERE/bound-record.sh"
# shellcheck source=tests/kernel/cache-record.sh
. "$HERE/cache-record.sh"
# shellcheck source=tests/kernel/clone-record.sh
. "$HERE/clone-record.sh"
# shellcheck source=tests/kernel/cache-under-record.sh
. "$HERE/cache-under-record.sh"
# shellcheck source=tests/kernel/cache-full-record.sh
. "$HERE/cache-full-record.sh"
# shellcheck source=tests/kernel/cache-evict-record.sh
. "$HERE/cache-evict-record.sh"
# shellcheck source=tests/kernel/cache-hold-record.sh
. "$HERE/cache-hold-record.sh"
# shellcheck source=tests/kernel/cache-tags-record.sh
. "$HERE/cache-tags-record.sh"
# shellcheck source=tests/kernel/cache-kevict-record.sh
. "$HERE/cache-kevict-record.sh"
# shellcheck source=tests/kernel/cache-bar-record.sh
. "$HERE/cache-bar-record.sh"
# shellcheck source=tests/kernel/cache-start-record.sh
. "$HERE/cache-start-record.sh"
# shellcheck source=tests/kernel/cache-rebase-record.sh
. "$HERE/cache-rebase-record.sh"
# shellcheck source=tests/kernel/cache-keep-record.sh
. "$HERE/cache-keep-record.sh"
# shellcheck source=tests/kernel/cache-hyd-record.sh
. "$HERE/cache-hyd-record.sh"
# shellcheck source=tests/kernel/cache-hydm-record.sh
. "$HERE/cache-hydm-record.sh"
# shellcheck source=tests/kernel/cache-hydl-record.sh
. "$HERE/cache-hydl-record.sh"
# shellcheck source=tests/kernel/cache-hydu-record.sh
. "$HERE/cache-hydu-record.sh"
# shellcheck source=tests/kernel/cache-hydh-record.sh
. "$HERE/cache-hydh-record.sh"
# shellcheck source=tests/kernel/sweep-record.sh
. "$HERE/sweep-record.sh"

log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*" >&2; }
# A kill -9 cuts a line of the request log on a page of the file
# (cut_daemon_check.py's torn_line): say where the logs are written.
[ "$SERVER" != daemon ] || log "request logs on $(stat -f -c %T "$OUT"), page size $(getconf PAGESIZE)"
VLOOP=""; LLOOP=""; MLOOP=""; SLOOP=""; STRAY=""; SESSION=0; NAME=""; RDIR=""; SERVE_PID=""
VOL=$WORK/vol; RUN=$WORK/run; SERVE_RC=""; SERVE_LOG=""; HOLD_PID=""; WATCH_PID=""
# The upload courses': extra options of the next serve, a function run
# between the create and the first serve, the uploader's rest (drain), a
# writer in the background.
SERVE_ARGS=(); CREATE_ARGS=(); PRE_SERVE=""; DRAIN_STATE=idle; DRAIN_HELD=1; WRITER=""; AGENT_PID=""
# A function run before the create, once the bucket is there, and the
# endpoint the daemon is made with where it is not SKZ_S3_ENDPOINT (the
# sweep courses': their counting proxy, sweep-record.sh).
PRE_CREATE=""; DAEMON_ENDPOINT=""
# Set while a course has taken object storage down (CUT_S3_DOWN): the
# cleanup brings it back.
S3_IS_DOWN=""
# Set by a course that ends with its volume failed (afail): no daemon
# to stop at the end, and a pool that may be suspended with no device
# under it, which the cleanup does not export (an export of it would
# wait its whole limit and leave a command that cannot be killed).
DAEMON_GONE=""; POOL_LOST=""
# ZFS module parameters a course changed, PARAM=OLD separated by spaces,
# put back by zfs_untune (bound-record.sh) at the course's end or the
# cleanup; and a file of the course's that the cleanup removes.
ZFS_TUNED=""; RM_AT_END=""
NOFLUSH=/sys/module/zfs/parameters/zfs_nocacheflush
# One line in recordings.tsv whatever the message holds. A course may
# set ON_RIG_ERROR to a function that is then given the message, once
# (the agent courses judge the cases done so far): where it returns 1, a
# verdict it found, the recording ends 1, else 2.
ON_RIG_ERROR=""
# A course's own cleanup, run by cleanup before node A's pool is exported
# (the restore course's: the run of the agent under way, its pool and
# its serve).
AT_CLEANUP=""
# A course's last step, at the end of cleanup, after the device is
# detached and on every path (a volume lost, the rig's error): cfull's
# file system taken down. Not after end(): there, on a lost volume, the
# volume's directory would be gone before cleanup detaches its device.
AFTER_DETACH=""
# PIN TEXT: what the daemon did wrong in a step the courses share (a
# serve that ended before it was ready, one that did not stop 0 on
# SIGTERM). An agent course's ON_DAEMON_WRONG makes it a verdict and
# returns (D10 of #159's review); elsewhere it is the rig's error, as it
# was.
ON_DAEMON_WRONG=""
daemon_wrong() {
    [ -n "$ON_DAEMON_WRONG" ] || rig_error "$2"
    "$ON_DAEMON_WRONG" "$1" "$2"
}
rig_error() {
    local m h=$ON_RIG_ERROR rc=2
    m=$(printf '%s' "$*" | tr '\t\n' '  ')
    log "the rig's own error in $NAME: $m"
    echo "$NAME	rig error	$m" >> "$OUT/recordings.tsv"
    if [ -n "$h" ]; then
        ON_RIG_ERROR=""
        "$h" "$m" || rc=$?
        [ "$rc" = 1 ] || rc=2
    fi
    exit "$rc"
}
# SECONDS COMMAND...: a pool command under a limit; its failure is the
# rig's error. lim and not timeout(1), which waits for a child that
# cannot be killed: an export of a pool whose daemon died between the
# last case and the end would hang the job (G2 of #163's review).
z() {
    local secs=$1; shift
    lim "$secs" "$@" || rig_error "$* failed (status $?)"
}
mark() {
    if [ "$SERVER" = daemon ]; then
        printf '%s\t%s\n' "$(python3 -c 'import time; print(time.monotonic_ns())')" "$1" >> "$RDIR/marks.tsv"
    else
        dmsetup message "$LW" 0 mark "$1"
    fi
}
# The pool's txgs kstat, then the end mark: what ZFS says it synced in
# this session, up to the export (which syncs a few more).
session_end() {
    cat "/proc/spl/kstat/zfs/$POOL/txgs" > "$RDIR/txgs-$SESSION.txt" 2>/dev/null || : > "$RDIR/txgs-$SESSION.txt"
    mark "session-$SESSION-end"
}
# Before the create or the import, so that the groups it syncs are in the session.
session_begin() { SESSION=$((SESSION + 1)); mark "session-$SESSION-begin"; }
# An export that the kernel refuses with "pool is busy" is tried again
# after each of these waits, in seconds; then it is the rig's error, as
# any other failed export is. The cache rig's clone kill course had one
# (run 47264183262, 26.04): the export right after a read-only import
# whose reading of .zfs/snapshot/ct had mounted the snapshot. Only a
# wait can clear it: it is the export ioctl's EBUSY (the replay rig's
# EXPORT_WAITS, #33). What held the pool at each refusal is kept in
# RDIR/export-busy.tsv.
EXPORT_WAITS="1 2 4 8"
# The export's options: `-F` in the pback courses, whose export then
# writes no group of its own (back_rewind). An import after it is given
# `-f`, as the labels go on saying that the pool is in use.
EXPORT_FLAGS=()
export_pool() {
    session_end
    export_retry "$RDIR/export.err"
}
# ERR [WHAT]: the export and its tries, zpool's words in the file ERR.
# WHAT names the export in the rig's error. Without a session's end: node
# B's read-only pool (cache-hydu-record.sh's hu_import) is of no session.
export_retry() {
    local w rc err=$1 what=${2:-zpool export $POOL} n=0
    for w in $EXPORT_WAITS ""; do
        rc=0
        # When this try began, for an ON_RIG_ERROR hook that must know
        # what held before it (the review of #226, D6).
        EXPORT_TRY_AT=$(date +%s.%N)
        # In C, so that the refusal's words are zpool's own (the review
        # of #222, N2).
        lim 120 env LC_ALL=C zpool export ${EXPORT_FLAGS[@]+"${EXPORT_FLAGS[@]}"} "$POOL" 2> "$err" || rc=$?
        # And when it returned: a try begun while the pool was held can
        # meet the export ioctl after the clear (Codex on 5ff5d74).
        EXPORT_RETURNED_AT=$(date +%s.%N)
        cat "$err" >&2
        [ "$rc" != 0 ] || return 0
        # The export's own refusal, word for word: an unmount's "pool or
        # dataset is busy" is another failure (the review of #222, S1).
        if [ -z "$w" ] || ! grep -qxF "cannot export '$POOL': pool is busy" "$err"; then
            # "still busy" only where the last try was itself refused: a
            # refusal and then another failure is that failure (the
            # review of #226, D3).
            if grep -qxF "cannot export '$POOL': pool is busy" "$err"; then
                rc="$rc, still busy after $((n + 1)) refusals"
                # The last refusal has its row too, with no wait after it
                # (Codex on f4ed019: the summary counted one too few).
                export_held "$((n + 1))" -
            else
                case $n in
                0) ;;
                1) rc="$rc, after one busy refusal and then another failure" ;;
                *) rc="$rc, after $n busy refusals and then another failure" ;;
                esac
            fi
            rig_error "$what failed (status $rc)"
        fi
        n=$((n + 1))
        export_held "$n" "$w"
        sleep "$w"
    done
}
# TRY WAIT: what can hold the pool at a refused export -> one line of
# RDIR/export-busy.tsv and the log: the pool's mounts (its snapshots'
# included), the processes with a file open in each (`fuser -vm`), the
# ZFS commands running, the only processes that can hold it from user
# space once it is unmounted, when the refused try began
# (EXPORT_TRY_AT; Codex on f4ed019) and when its refusal returned
# (EXPORT_RETURNED_AT; Codex on 5ff5d74). WAIT is - for the last
# refusal, after which no try is made.
# FILE (a copy of /proc/mounts): the mount points of POOL's datasets and
# snapshots, one line each; another pool whose name begins with POOL's
# is not one of them.
pool_mounts() {
    awk -v p="$POOL" '$1 == p || index($1, p "/") == 1 || index($1, p "@") == 1 { print $2 }' "$1"
}
export_held() {
    local mounts m users="" procs rc out
    mounts=$(pool_mounts /proc/mounts | tr '\n' ' ')
    # Only a record: nothing here may end the recording under set -e
    # (fuser ends 1 on a path that is gone, and lim 124 at its limit; the
    # review of #222, D1 and N4). ps is bounded too: reading a process's
    # arguments can wait on a process stuck on a suspended pool (S2).
    #
    # Each mount point is asked of mountpoint(1), under lim, as fuser is
    # (the review of #220, S5): a stat in this shell could wait on a
    # suspended pool, and a directory left by an unmount would hand fuser
    # the file system below it, whose every process it lists. 32 is
    # util-linux's "not a mount point", 1 a path that is gone (N5).
    # fuser -v writes the PIDs to stdout and the rest to stderr, and lim
    # passes stdout on first, so it runs as one stream (D3): its header
    # is then the first line. A limit reached is written as "limit"
    # (#222's N6), so that a short record says why.
    for m in $mounts; do
        rc=0
        lim 30 mountpoint -q "$m" > /dev/null 2>&1 || rc=$?
        case $rc in
        0)
            # shellcheck disable=SC2016  # $1 is the inner shell's: the mount point
            out=$(lim 30 bash -c 'exec fuser -vm "$1" 2>&1' _ "$m") || rc=$?
            out=$(printf '%s\n' "$out" | tail -n +2 | tr -s ' \t\n' ' ' | cut -c1-300)
            [ "$rc" != 124 ] || out="${out}limit"
            users="$users$m: $out; " ;;
        124) users="$users$m: limit; " ;;
        32) users="$users$m: not mounted; " ;;
        *) users="$users$m: gone; " ;;
        esac
    done
    rc=0
    out=$(lim 30 ps -eo pid=,etimes=,comm=,args=) || rc=$?
    # A tab in a command's arguments would be a field of the row (the
    # review of #226, N8).
    procs=$(printf '%s\n' "$out" | awk '$3 ~ /^(zpool|zfs|zdb|zed)$/' | tr -s ' \t\n' ' ' | cut -c1-500)
    [ "$rc" != 124 ] || procs="${procs}limit"
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$SESSION" "$1" "$2" "${mounts:-none}" "${users:-none}" \
        "${procs:-none}" "${EXPORT_TRY_AT:--}" "${EXPORT_RETURNED_AT:--}" >> "$RDIR/export-busy.tsv"
    log "$NAME: export of $POOL busy (try $1), $([ "$2" = - ] && echo 'no try after it' || echo "again in $2 s"); mounts: ${mounts:-none}; open in them: ${users:-none}; ZFS commands: ${procs:-none}"
}
# The mark session-K-ready when the create or import has returned: the
# check asks whether a writable import synced a group, with its flush,
# before it returned (design §5.2: a cut's group cannot err high for a
# publish).
import_pool() {
    session_begin
    [ -z "${EXPORT_FLAGS[*]:-}" ] || set -- -f "$@"
    z 120 zpool import -d "$DEV" -o cachefile=none "$@" "$POOL"
    mark "session-$SESSION-ready"
}
create_pool() {
    session_begin
    z 120 zpool create -f -o ashift=12 -o cachefile=none -O mountpoint="$MNT" -O atime=off -O compression=off \
        "$@" "$POOL" "$DEV"
    mark "session-$SESSION-ready"
}
# DIR FILE...: 1 MiB of random bytes in each file (the restore and the
# bound courses').
rfiles() {
    local d=$1 f
    shift
    for f in "$@"; do dd if=/dev/urandom of="$d/$f" bs=64K count=16 status=none; done
}
# K: K rounds of FILES files of 1 MiB each, a snapshot and a sync.
# Each snapshot's group and session go to snaps.tsv, and the SHA-256 of
# every file it holds, read through .zfs/snapshot, to snap-NAME.sha256:
# what node B (M2.T2) compares a published snapshot with.
LOADED=0
load() {
    local k s
    for k in $(seq 1 "$1"); do
        for _ in $(seq 1 "$FILES"); do
            LOADED=$((LOADED + 1))
            dd if=/dev/urandom of="$MNT/f$LOADED" bs=64K count=16 status=none
        done
        s=s$LOADED
        z 60 zfs snapshot "$POOL@$s"
        # From the snapshot itself: a file a writer goes on appending to
        # (slog's synced) differs in the live directory by then.
        (cd "$MNT/.zfs/snapshot/$s" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) > "$RDIR/snap-$s.sha256"
        printf '%s\t%s\t%s\n' "$s" "$(zfs get -Hp -o value createtxg "$POOL@$s")" "$SESSION" >> "$RDIR/snaps.tsv"
        z 60 zpool sync "$POOL"
    done
}
# [KSTAT] -> the committed groups of the pool's txgs kstat (KSTAT, else
# POOL's), oldest first. The kstat has one header line: rows are taken by
# their group number, as in txg_state.
committed() { awk '$1 ~ /^[0-9]+$/ && $3 == "C" { print $1 }' "${1:-/proc/spl/kstat/zfs/$POOL/txgs}"; }

cleanup() {
    local rc=$?
    set +e
    # A command that failed under errexit, with no rig_error of its own,
    # in a course with a hook: the hook still judges the cases done (D10
    # of #159's review). rig_error clears the hook before it exits, and
    # end() once the course is recorded.
    if [ "$rc" != 0 ] && [ -n "$ON_RIG_ERROR" ]; then
        local h=$ON_RIG_ERROR hrc=0
        ON_RIG_ERROR=""
        log "the rig's own error in $NAME: a command failed (status $rc); the log above names it"
        printf '%s\trig error\ta command failed (status %s); the job log names it\n' "$NAME" "$rc" >> "$OUT/recordings.tsv"
        "$h" "a command failed (status $rc); the job log names it" || hrc=$?
        if [ "$hrc" = 1 ]; then rc=1; else rc=2; fi
    fi
    [ -z "$STRAY" ] || { kill "$STRAY" 2>/dev/null; wait "$STRAY" 2>/dev/null; }
    [ -z "$HOLD_PID" ] || { kill "$HOLD_PID" 2>/dev/null; wait "$HOLD_PID" 2>/dev/null; }
    # A handler left in place would make every later export busy.
    [ -z "$BUSY_PID" ] || { kill "$BUSY_PID" 2>/dev/null; wait "$BUSY_PID" 2>/dev/null; lim 30 zinject -c all > /dev/null 2>&1 || true; }
    [ -z "$WATCH_PID" ] || { kill "$WATCH_PID" 2>/dev/null; wait "$WATCH_PID" 2>/dev/null; }
    [ -z "$WRITER" ] || { touch "$WORK/writer.stop"; kill "$WRITER" 2>/dev/null; }
    [ -z "$AGENT_PID" ] || { kill -9 "$AGENT_PID" 2>/dev/null; wait "$AGENT_PID" 2>/dev/null; }
    [ -z "$AT_CLEANUP" ] || "$AT_CLEANUP"
    [ -z "$S3_IS_DOWN" ] || bash -c "$S3_UP" > /dev/null 2>&1
    [ -z "$SERVE_PID" ] || kill -CONT "$SERVE_PID" 2>/dev/null
    [ -z "$ZFS_TUNED" ] || zfs_untune
    [ -z "$RM_AT_END" ] || rm -f -- "${RM_AT_END:?}"
    # lim and not timeout(1): timeout waits for a child that cannot be
    # killed, and an export of a pool whose device has no server is one
    # (run 45828678468 hung here until it was cancelled).
    [ -n "$POOL_LOST" ] || lim 120 zpool export -f "$POOL" > /dev/null 2>&1
    # The clone course's pool of a 128K dataset (clone-record.sh).
    [ -z "${WUNIT_UP:-}" ] || lim 60 zpool destroy -f "$WUNIT_POOL" > /dev/null 2>&1
    if [ -n "$SERVE_PID" ]; then
        kill -TERM "$SERVE_PID" 2>/dev/null
        serve_end 30 || { kill -9 "$SERVE_PID" 2>/dev/null; SERVE_PID=""; }
    fi
    # The device deleted whether or not a daemon was still serving it: one
    # that had ended leaves it behind otherwise. lim, as for the export.
    if [ "${SERVER:-}" = daemon ] && [ -n "${VOL:-}" ] && [ -d "$VOL" ]; then
        lim 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > /dev/null 2>&1
    fi
    dmsetup remove "$LW" 2>/dev/null
    [ -z "$LOWER_UP" ] || dmsetup remove "$LOWER" 2>/dev/null
    for l in "$VLOOP" "$LLOOP" "$MLOOP" "$SLOOP"; do [ -z "$l" ] || losetup -d "$l" 2>/dev/null; done
    [ -z "$MH_SAVED" ] || mmp_restore
    [ ! -w "$NOFLUSH" ] || echo 0 > "$NOFLUSH"
    [ -z "$AFTER_DETACH" ] || "$AFTER_DETACH"
    exit "$rc"
}
trap cleanup EXIT

for m in dm_log_writes dm_delay zfs; do modprobe "$m" 2>/dev/null || true; done
[ -r /proc/spl/kstat/zfs/arcstats ] || { echo "the zfs kernel module is not loaded" >&2; exit 64; }
[ "$SERVER" = daemon ] || dmsetup targets | grep -q '^log-writes' || { echo "no dm-log-writes target in this kernel" >&2; exit 64; }
command -v zdb > /dev/null || { echo "no zdb" >&2; exit 64; }
timeout 60 zpool export -f "$POOL" 2>/dev/null || true
dmsetup remove "$LW" 2>/dev/null || true
dmsetup remove skz-cut-lower 2>/dev/null || true
# Enough history for a session's groups to be all in the kstat.
echo 2000 > /sys/module/zfs/parameters/zfs_txg_history
# One host id, in /etc/hostid and in the loaded module, before any pool:
# a multihost pool records it, and the check's zdb and import must find
# the same one or refuse the pool as another host's (run 43631961753:
# "pool is imported on host '<unknown>' (hostid=0)").
zgenhostid -f 5eed1234
echo 0x5eed1234 > /sys/module/spl/parameters/spl_hostid
[ "$(hostid)" = 5eed1234 ] || { echo "the host id is $(hostid), not 5eed1234" >&2; exit 64; }

# NAME [delay-end]: with delay-end, the device's last 512 KiB (labels L2
# and L3) sits behind dm-delay, writes held 20 ms: a group's uberblock
# writes to the back labels then complete after those to the front, and
# a flush can fall between them, which exercises the repeat rule (M2.1's
# fixture test found that none did without it).
LOWER=skz-cut-lower; LOWER_UP=""
# SECONDS: wait for the daemon's serve to end; 1 if it has not.
serve_end() {
    local _i
    for _i in $(seq 1 $(($1 * 4))); do
        kill -0 "$SERVE_PID" 2>/dev/null || { SERVE_RC=0; wait "$SERVE_PID" 2>/dev/null || SERVE_RC=$?; SERVE_PID=""; return 0; }
        sleep 0.25
    done
    return 1
}
# K: serve the volume with its request log, the K-th instance on it (1:
# the volume's first); DEV is its device. The instance takes the
# kernel's device over where there is one, else creates it:
# DIR/instances.tsv says which for each pid, from serve's line "serving
# device N (taken over)" or "(added)". With held cuts, its status once it
# is ready goes to DIR/status-start-K.txt (stage 2b). With `acknowledged`
# the serve acknowledges a failure, and instances.tsv says so (stage 2c).
serve_start() {
    local k=$1 ack=${2:-} slog=$RDIR/serve.log _i kind=""
    [ "$k" = 1 ] || slog=$RDIR/serve-$k.log
    SERVE_LOG=$slog
    local hold=()
    [ "$HOLD" != 1 ] || hold=(--hold-cuts)
    [ -z "$ack" ] || hold+=(--acknowledge-failure)
    hold+=("${SERVE_ARGS[@]}")
    # Both made here and not by the child's redirections, which it makes
    # after the fork: the loop below reads them at once, and a file not
    # yet made ends the recording (sed's 2 under pipefail; run
    # 45836590019), while a ready file not yet emptied names the last
    # instance's device.
    : > "$VOL.ready"
    : > "$slog"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" "${hold[@]}" --request-log "$RDIR/requests.tsv" > "$VOL.ready" 2> "$slog" &
    SERVE_PID=$!; DEV=""
    for _i in $(seq 1 480); do
        DEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$VOL.ready" | head -n 1)
        kind=$(sed -n 's/.*serving device [0-9]* (\(taken over\|added\)).*/\1/p' "$slog" | head -n 1)
        [ -z "$DEV" ] || [ ! -b "$DEV" ] || [ -z "$kind" ] || break
        if ! kill -0 "$SERVE_PID" 2>/dev/null; then
            # A verdict as well in an agent course (a take-over that
            # failed); the course cannot go on with no daemon either way.
            local m st=unknown
            if serve_end 1; then st=$SERVE_RC; fi
            SERVE_PID=""
            m="skyzfsd serve $k ended (status $st) before it was ready: $(tail -n 3 "$slog")"
            [ -z "$ON_DAEMON_WRONG" ] || "$ON_DAEMON_WRONG" daemon_ready "$m"
            rig_error "$m"
        fi
        sleep 0.25
    done
    [ -n "$DEV" ] && [ -b "$DEV" ] && [ -n "$kind" ] || rig_error "skyzfsd serve $k was not ready, or did not say how, in 120 s"
    printf '%s\t%s%s\n' "$SERVE_PID" "${kind/ /-}" "${ack:+$'\t'acknowledged}" >> "$RDIR/instances.tsv"
    if [ "$HOLD" = 1 ] || [ "$UPLOAD" = 1 ]; then
        for _i in $(seq 1 40); do
            timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$RDIR/status-start-$k.txt" 2>&1 \
                && grep -q '^cut_state ' "$RDIR/status-start-$k.txt" && break
            sleep 0.25
        done
        grep -q '^cut_state ' "$RDIR/status-start-$k.txt" \
            || rig_error "no status with cut_state 10 s after serve $k was ready: $(tail -n 2 "$RDIR/status-start-$k.txt")"
    fi
    log "$NAME: skyzfsd serve $k on $DEV, the device $kind"
}
# The holder beside the daemon SERVE_PID. Each holder adds to the same
# files and writes onto the same image (cut_hold.py).
holder_start() {
    rm -f "${WORK:?}/hold.pause" "$WORK/hold.pause.held" "$WORK/hold.leave"
    CUT_HOLD_PAUSE="$WORK/hold.pause" CUT_HOLD_LEAVE="$WORK/hold.leave" python3 -I "$HERE/cut_hold.py" "$RDIR" \
        "$SERVE_PID" "$VOL" "$RUN" "$WORK/held.img" $((VDEV_MB << 20)) "$WORK/hold.stop" "$SKYZFSD" 2>> "$RDIR/holder.err" &
    HOLD_PID=$!
}
# Wait for the holder's first written cut: its step ends with the
# release, so a holder asked to leave after this has committed one, and
# the intent map is taken up at the next start (with no committed cut the
# daemon begins it anew, which the check then allows). -> 1 where the
# holder ended with a verdict before it wrote one (the daemon refused to
# read the first cut): the recording then ends there, with the pool
# exported, and the check fails it (held_reads). A holder that ended
# otherwise is the rig's error.
holder_wrote_one() {
    local _i
    for _i in $(seq 1 300); do
        [ -s "$RDIR/held.tsv" ] && return 0
        kill -0 "$HOLD_PID" 2>/dev/null || { holder_gone "before it wrote a cut"; return 1; }
        sleep 1
    done
    rig_error "the holder wrote no cut in 300 s: $(tail -n 2 "$RDIR/holder.log" 2>/dev/null)"
}
# The holder ends between two steps and drains nothing: what the daemon
# holds stays held for the next instance's holder.
holder_leave() {
    local _i
    touch "$WORK/hold.leave"
    for _i in $(seq 1 720); do kill -0 "$HOLD_PID" 2>/dev/null || break; sleep 1; done
    if kill -0 "$HOLD_PID" 2>/dev/null; then
        kill "$HOLD_PID" 2>/dev/null; wait "$HOLD_PID" 2>/dev/null || true; HOLD_PID=""
        rig_error "the holder did not leave 720 s after it was asked: $(tail -n 2 "$RDIR/holder.log" 2>/dev/null)"
    fi
    rm -f "$WORK/hold.leave"
    holder_ended "when asked to leave"
}
# The holder has ended while the recording waits on it (WHEN): with its
# verdict (1 and a VERDICT line) the recording ends there and goes to the
# check; any other end is the rig's error, 0 as well, since it was not
# asked to leave.
holder_gone() {
    holder_ended "$1"
    grep -q "$(printf '\tVERDICT ')" "$RDIR/holder.log" \
        || rig_error "the holder ended with 0 $1: $(tail -n 2 "$RDIR/holder.log" 2>/dev/null)"
}
# The holder has ended (WHEN says when): take its status. 1 with a VERDICT
# line in its log is the daemon refusing to read a cut it held, which the
# check fails (held_reads), so the recording goes on to the check; any
# other status but 0 is the rig's error. Wherever a holder ends, its
# status goes through here: a bare wait under set -e would end the
# recording at a verdict as the rig's error.
holder_ended() {
    local rc=0
    wait "$HOLD_PID" 2>/dev/null || rc=$?
    HOLD_PID=""
    if [ "$rc" = 1 ] && grep -q "$(printf '\tVERDICT ')" "$RDIR/holder.log"; then
        log "$NAME: the holder ended with a verdict $1: $(grep "$(printf '\tVERDICT ')" "$RDIR/holder.log" | tail -n 1)"
        return 0
    fi
    [ "$rc" = 0 ] || rig_error "the holder ended with $rc $1: $(tail -n 2 "$RDIR/holder.log" 2>/dev/null)"
}
# Node B's COMMAND on the recording's volume in object storage.
nodeb() {
    local c=$1; shift
    if [ -n "${SKZ_NODEB_PASSPHRASE_FILE:-}" ]; then
        timeout 300 "$NODEB" "$c" --passphrase-file "$SKZ_NODEB_PASSPHRASE_FILE" --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "$@"
    else
        timeout 300 "$NODEB" "$c" --plain --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "$@"
    fi
}
# The watcher beside the daemon, node B's side of the uploads.
watcher_start() {
    rm -f "${WORK:?}/watch.stop"
    CUT_WATCH_PAUSE="$WORK/watch.pause" python3 -I "$HERE/cut_watch.py" "$RDIR" "$NODEB" "$S3_ENDPOINT" "$S3_BUCKET" \
        "cut-$NAME" "$WORK/watch.stop" 2>> "$RDIR/watch.err" &
    WATCH_PID=$!
}
# After the export: wait up to 300 s for the daemon to upload what it
# holds (drain), then stop the watcher.
watcher_end() {
    drain drain.txt
    watcher_stop
}
# Let the watcher fetch head once more and end. Its verdict (1 and a
# VERDICT line: node B could not read head's content) goes to the check;
# any other end but 0 is the rig's error.
watcher_stop() {
    local _i rc=0
    touch "$WORK/watch.stop"
    for _i in $(seq 1 600); do kill -0 "$WATCH_PID" 2>/dev/null || break; sleep 1; done
    if kill -0 "$WATCH_PID" 2>/dev/null; then
        kill "$WATCH_PID" 2>/dev/null; wait "$WATCH_PID" 2>/dev/null || true; WATCH_PID=""
        rig_error "the watcher did not end 600 s after the stop: $(tail -n 2 "$RDIR/watch.log" 2>/dev/null)"
    fi
    wait "$WATCH_PID" 2>/dev/null || rc=$?
    WATCH_PID=""
    if [ "$rc" = 1 ] && grep -q "$(printf '\tVERDICT ')" "$RDIR/watch.log"; then
        log "$NAME: the watcher ended with a verdict: $(grep "$(printf '\tVERDICT ')" "$RDIR/watch.log" | tail -n 1)"
    elif [ "$rc" != 0 ]; then
        rig_error "the watcher ended with $rc: $(tail -n 2 "$RDIR/watch.log" 2>/dev/null)"
    fi
}
# FILE [STATE [HELD]]: up to 300 s for the uploader to come to rest, its
# status then in DIR/FILE with a first line `seconds N`: `upload_state`
# STATE (DRAIN_STATE, idle unless a course says otherwise) and, unless
# HELD (DRAIN_HELD) is empty, no cut held. One that does not is the
# check's to judge.
drain() {
    local _i st="" t0=$SECONDS want=${2:-$DRAIN_STATE} held=${3-$DRAIN_HELD}
    for _i in $(seq 1 300); do
        st=$(timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        grep -qx "upload_state $want" <<< "$st" && { [ -z "$held" ] || grep -qx 'cuts_held 0' <<< "$st"; } && break
        sleep 1
    done
    { echo "seconds $((SECONDS - t0))"; printf '%s\n' "$st"; } > "$RDIR/$1"
}
# The volume, served by the daemon with its request log.
begin_daemon() {
    local place=()
    rm -rf "${VOL:?}" "$VOL.ready"; mkdir -p "$RUN"
    if [ "$UPLOAD" = 1 ]; then
        nodeb bucket > "$RDIR/bucket.log" 2>&1 || rig_error "node B could not make the bucket: $(tail -n 2 "$RDIR/bucket.log")"
        [ -z "${PRE_CREATE:-}" ] || "$PRE_CREATE"
        skz_plain_create "$SKYZFSD" "${CREATE_ARGS[@]}"
        place=(--endpoint "${DAEMON_ENDPOINT:-$S3_ENDPOINT}" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${SKZ_PLAIN_CREATE[@]}")
    fi
    echo "${CREATE_ARGS[*]}" > "$RDIR/create-args.txt"
    timeout 90 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" "${CREATE_ARGS[@]}" "${place[@]}" > "$RDIR/create.log" 2>&1 \
        || rig_error "skyzfsd create failed: $(tail -n 2 "$RDIR/create.log")"
    # A course's PRE_SERVE may pause the watcher (unostore): the pause
    # holds until the course lifts it, past the watcher's start.
    rm -f "${WORK:?}/watch.pause"
    [ -z "$PRE_SERVE" ] || "$PRE_SERVE"
    serve_start 1
    : > "$RDIR/marks.tsv"
    if [ "$HOLD" = 1 ]; then
        rm -f "${WORK:?}/held.img" "$WORK/held.img.blocks" "$WORK/hold.stop"
        holder_start
    fi
    [ "$UPLOAD" != 1 ] || watcher_start
    log "$NAME: recording through skyzfsd on $DEV ($VDEV_MB MiB)"
}
end_daemon() {
    local _i
    if [ -n "$HOLD_PID" ]; then
        # The holder records what is held beside the status, then
        # writes and releases every cut still held (its drain is bound
        # to 600 s; the check reads its log).
        touch "$WORK/hold.stop"
        for _i in $(seq 1 720); do kill -0 "$HOLD_PID" 2>/dev/null || break; sleep 1; done
        if kill -0 "$HOLD_PID" 2>/dev/null; then
            kill "$HOLD_PID" 2>/dev/null; wait "$HOLD_PID" 2>/dev/null || true; HOLD_PID=""
            rig_error "the holder did not end 720 s after the stop: $(tail -n 2 "$RDIR/holder.log" 2>/dev/null)"
        fi
        holder_ended "at the stop"
        rm -f "${WORK:?}/held.img" "$WORK/held.img.blocks" "$WORK/hold.stop"
    fi
    [ -z "$WATCH_PID" ] || watcher_end
    # The daemon rewrites its status at most every 100 ms, when a counter
    # changed: a second after the export it holds the last cut. The times
    # around the read bound, with the status's age_ms, when it was written.
    sleep 1
    local before after
    before=$(python3 -c 'import time; print(time.monotonic_ns())')
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$RDIR/status.txt" 2>&1 \
        || rig_error "skyzfsd status failed: $(tail -n 2 "$RDIR/status.txt")"
    after=$(python3 -c 'import time; print(time.monotonic_ns())')
    printf '%s\t%s\n' "$before" "$after" > "$RDIR/status-time.tsv"
    # serve ends on SIGTERM, with 0; detach then deletes the device. A
    # daemon that had ended before the SIGTERM ended unasked: a verdict.
    if ! kill -TERM "$SERVE_PID" 2>/dev/null; then
        local st=unknown
        if serve_end 5; then st=$SERVE_RC; fi
        daemon_wrong daemon_stopped "skyzfsd serve had ended before SIGTERM (status $st): $(tail -n 2 "$SERVE_LOG")"
    elif ! serve_end 60; then
        daemon_wrong daemon_stopped "skyzfsd serve did not end 60 s after SIGTERM: $(tail -n 2 "$SERVE_LOG")"
        kill -9 "$SERVE_PID" 2>/dev/null || true
        # Unreaped, it is not to be taken later for a daemon that ended
        # by itself.
        serve_end 10 || { SERVE_PID=""; rig_error "skyzfsd serve did not end 10 s after SIGKILL"; }
    elif [ "$SERVE_RC" != 0 ]; then
        daemon_wrong daemon_stopped "skyzfsd serve ended with $SERVE_RC on SIGTERM: $(tail -n 2 "$SERVE_LOG")"
    fi
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$RDIR/detach.log" 2>&1 \
        || rig_error "skyzfsd detach failed: $(tail -n 2 "$RDIR/detach.log")"
    rm -rf "${VOL:?}" "$VOL.ready"
}
begin() {
    local sectors=$((VDEV_MB << 11)) under
    NAME=$1; RDIR=$OUT/$1; SESSION=0; LOADED=0
    rm -rf "${RDIR:?}"; mkdir -p "$RDIR"
    if [ "$SERVER" = daemon ]; then
        [ "${2:-}" != delay-end ] || log "$NAME: no delay of the back labels below the daemon"
        begin_daemon
        return 0
    fi
    : > "$WORK/vdev.img"; truncate -s "${VDEV_MB}M" "$WORK/vdev.img"
    : > "$WORK/log.img"; truncate -s "${LOG_MB}M" "$WORK/log.img"
    VLOOP=$(losetup --find --show "$WORK/vdev.img")
    LLOOP=$(losetup --find --show "$WORK/log.img")
    under=$VLOOP
    if [ "${2:-}" = delay-end ]; then
        printf '0 %s linear %s 0\n%s 1024 delay %s %s 0 %s %s 20\n' "$((sectors - 1024))" "$VLOOP" \
            "$((sectors - 1024))" "$VLOOP" "$((sectors - 1024))" "$VLOOP" "$((sectors - 1024))" | dmsetup create "$LOWER"
        LOWER_UP=1; under=/dev/mapper/$LOWER
    fi
    dmsetup create "$LW" --table "0 $sectors log-writes $under $LLOOP"
    log "$NAME: recording on $DEV ($VDEV_MB MiB)"
}
end() {
    local record=$WORK/log.img base=$WORK/base.img
    if [ "$SERVER" = daemon ]; then
        if [ -n "$DAEMON_GONE" ]; then
            log "$NAME: no daemon to stop: the course failed its volume or stopped it itself"
        else
            end_daemon
        fi
        record=$RDIR/requests.tsv; base=-
        log "$NAME: recorded, $(du -h "$record" | cut -f1) of request log"
    else
        dmsetup remove "$LW"
        [ -z "$LOWER_UP" ] || { dmsetup remove "$LOWER"; LOWER_UP=""; }
        losetup -d "$VLOOP"; VLOOP=""
        losetup -d "$LLOOP"; LLOOP=""
        : > "$base"; truncate -s "${VDEV_MB}M" "$base"
        log "$NAME: recorded, $(du -h "$record" | cut -f1) of record"
    fi
    echo "$NAME	recorded	$SESSION sessions" >> "$OUT/recordings.tsv"
    # Recorded: a course's hooks are done, and its check is the end's.
    ON_RIG_ERROR=""; ON_DAEMON_WRONG=""
    [ "$CHECK" = none ] && return 0
    local rc=0
    # shellcheck disable=SC2086 # CHECK is a command line
    local logdev=()
    [ ! -e "$WORK/slog-base.img" ] || logdev=("$WORK/slog-base.img")
    $CHECK "$NAME" "$RDIR" "$record" "$base" $((VDEV_MB << 20)) "${logdev[@]}" || rc=$?
    rm -f "$WORK/slog-base.img"
    echo "$NAME	checked	exit $rc" >> "$OUT/recordings.tsv"
    WORST=$(( rc > WORST ? rc : WORST ))
}

rec_life() {
    create_pool
    load 4
    export_pool
    import_pool
    load 3
    z 60 zfs destroy "$POOL@s$FILES"
    z 60 zpool sync "$POOL"
    export_pool
}
rec_rewind() {
    local groups t
    create_pool
    load 8
    mapfile -t groups < <(committed)
    [ "${#groups[@]}" -ge 6 ] || rig_error "only ${#groups[@]} groups committed before the rewind"
    t=${groups[$(( ${#groups[@]} - 4 ))]}
    echo "$t" > "$RDIR/rewind-txg"
    export_pool
    log "rewind: importing at group $t of ${groups[-1]}"
    import_pool -T "$t"
    load 3
    export_pool
}
# The newest uberblock of the exported pool, by zdb: GROUP and the root
# block pointer's line.
# zdb 2.2 (the userland of ubuntu-24.04, beside a 2.4 module) prints the
# root block pointer at -uuuu only, as `rootbp =`; 2.4 as `bp =`.
newest_ub() { timeout 60 zdb -e -p "$DEV" -uuuu "$POOL" 2> /dev/null; }
# [KSTAT] -> those of committed's groups that wrote something.
groups_written() { awk '$1 ~ /^[0-9]+$/ && $3 == "C" && $6 > 0 { print $1 }' "${1:-/proc/spl/kstat/zfs/$POOL/txgs}"; }
# The newest group of the pool's txgs kstat: the open one, the first a
# write from now on can be in.
group_open() { awk '$1 ~ /^[0-9]+$/ { n = $1 } END { print n }' "${1:-/proc/spl/kstat/zfs/$POOL/txgs}"; }
# KSTAT (a pool's txgs) -> "NEWEST quiet" when every group is committed
# but the open one, else "NEWEST busy": a group quiescing (Q), waiting
# (W) or syncing (S) may have an uberblock applied and not yet flushed.
# Whether the open group holds dirty data cannot be read here: the kstat
# fills in ndirty when a group has synced, and its O row reads 0 always
# (127 of 127 in #317's artifacts). The kstat has one header line (the
# copies in txgs-K.txt show it); rows are those whose first field is a
# group.
# A kstat with no group at all reads "none busy": nothing seen is not
# quiet (Codex on #320).
txg_state() { awk '$1 ~ /^[0-9]+$/ { last = $1; if ($3 != "C" && $3 != "O") busy = 1 } END { if (last == "") print "none busy"; else print last, (busy ? "busy" : "quiet") }' "$1"; }
# KSTAT -> status 0 once it reads quiet at two reads a second apart with
# the same newest group, at most 60 s. It is called after the writer
# stopped and the pool was synced, when nothing should write: a write
# that still came would show only once its group began to sync. Quiet
# means no uberblock applied and not flushed, so a kill now does not fire M4.2's start rule at the next start (a start
# whose newest cut is below the rings' top abandons every held cut and
# makes the next cut whole: docs/skyzfs-m4-discard-plan.md, "A rewind
# makes the next cut whole"). Status 1 when it never was.
pool_quiet() {
    local a b k
    for k in $(seq 1 60); do
        a=$(txg_state "$1")
        sleep 1
        b=$(txg_state "$1")
        [ "$a" = "$b" ] && [ "${a##* }" = quiet ] && return 0
    done
    return 1
}
rec_rewindsync() {
    local groups t old k t0 top
    create_pool
    load 8
    mapfile -t groups < <(committed)
    [ "${#groups[@]}" -ge 6 ] || rig_error "only ${#groups[@]} groups committed before the rewind"
    t=${groups[$(( ${#groups[@]} - 4 ))]}
    export_pool
    old=$(newest_ub | awk '$1 == "txg" { print $3; exit }')
    [[ $old =~ ^[0-9]+$ ]] || rig_error "zdb gave no newest group after the export"
    import_pool -T "$t"
    t0=$(date +%s%N); k=0; top=0
    while [ "$k" -lt 300 ]; do
        top=$(groups_written | tail -n 1)
        [ "${top:-0}" -le "$old" ] || break
        k=$((k + 1))
        dd if=/dev/urandom of="$MNT/sync-$k" bs=4K count=1 status=none
        z 60 zpool sync "$POOL"
    done
    printf 'rewound to %s; abandoned newest %s; %s syncs, %s ms, until group %s wrote
' \
        "$t" "$old" "$k" "$(( ($(date +%s%N) - t0) / 1000000 ))" "$top" > "$RDIR/rewind-sync.txt"
    [ "${top:-0}" -gt "$old" ] || rig_error "300 syncs did not pass group $old"
    load 1
    export_pool
}
# Every copy of the root block of the exported pool's newest uberblock
# zeroed, so that the newest group does not open (rewindf, prewindf).
# import_rewind_f then imports the pool: `-F` goes back past that group
# where the labels allow it; on these pools they hold the damaged
# group's config and refuse it, and `-FX` writes the damaged group's
# number again with another root block. What was zeroed goes to
# DIR/rewind-f.txt, the uberblock zdb read to newest-before-damage.txt.
zero_newest_root() {
    local ub dvas d off asize ss n=0
    ub=$(newest_ub)
    echo "$ub" > "$RDIR/newest-before-damage.txt"
    # zdb 2.4 prints the root block pointer as `bp = DVA[0]=<...> ...`.
    mapfile -t dvas < <(sed -n 's/^[[:space:]]*\(root\)\{0,1\}bp = //p' <<< "$ub" | head -n 1 | grep -o 'DVA\[[0-9]\]=<[0-9]*:[0-9a-f]*:[0-9a-f]*>')
    [ "${#dvas[@]}" -ge 1 ] || rig_error "zdb gave no root block pointer: $(head -c 300 <<< "$ub")"
    mark "damage"
    for d in "${dvas[@]}"; do
        off=$(( 0x$(cut -d: -f2 <<< "$d") + (4 << 20) )); asize=$(( 0x$(cut -d: -f3 <<< "$d" | tr -d '>') ))
        # In the device's logical blocks: a direct write of less is
        # refused (EINVAL) where they are 4 KiB, as skyzfsd's are.
        ss=$(blockdev --getss "$DEV")
        "$DD" if=/dev/zero of="$DEV" bs="$ss" seek=$((off / ss)) count=$((asize / ss)) oflag=direct conv=notrunc status=none
        n=$((n + 1))
    done
    printf 'zeroed %s copies of the root block of group %s: %s\n' "$n" "$(awk '$1 == "txg" { print $3; exit }' <<< "$ub")" "${dvas[*]}" > "$RDIR/rewind-f.txt"
}
# The import after zero_newest_root, a session of its own: what zpool
# import sees, and the kernel's account of each attempt (run
# 43638676548: -F refused the pool as "one or more devices is currently
# unavailable" and nothing said why; the labels' config is of the
# damaged group, newer than the best uberblock -F may go back to, and
# -FX takes it): -F, then -FX. DIR/rewind-f.txt gets `imported with`
# the option that imported, DIR/dbgmsg-F.txt and dbgmsg-FX.txt the
# kernel's account (rewindf, prewindf).
import_rewind_f() {
    { echo "== zpool import -d (the listing)"; timeout 120 zpool import -d "$DEV" 2>&1; } >> "$RDIR/rewind-f.txt"
    echo 1 > /sys/module/zfs/parameters/zfs_dbgmsg_enable
    session_begin
    local how="" opt
    for opt in -F -FX; do
        echo 0 > /proc/spl/kstat/zfs/dbgmsg
        echo "== zpool import $opt" >> "$RDIR/rewind-f.txt"
        if timeout 300 zpool import -d "$DEV" -o cachefile=none "$opt" "$POOL" >> "$RDIR/rewind-f.txt" 2>&1; then how=$opt; fi
        { grep -E 'spa_load|mmp|rewind|txg|error|fail' /proc/spl/kstat/zfs/dbgmsg || true; } | tail -n 60 > "$RDIR/dbgmsg$opt.txt"
        [ -z "$how" ] || break
    done
    echo 0 > /sys/module/zfs/parameters/zfs_dbgmsg_enable
    [ -n "$how" ] || rig_error "zpool import -F and -FX failed: $(grep -v '^==' "$RDIR/rewind-f.txt" | tail -n 3 | tr '\n' ' ')"
    echo "imported with $how" >> "$RDIR/rewind-f.txt"
    mark "session-$SESSION-ready"
}
rec_rewindf() {
    create_pool
    load 6
    export_pool
    zero_newest_root
    import_rewind_f
    committed | tail -n 3 | tr '\n' ' ' | sed 's/^/groups committed after the import: /' >> "$RDIR/rewind-f.txt"
    load 3
    export_pool
}
rec_slog() {
    : > "$WORK/slog.img"; truncate -s 256M "$WORK/slog.img"
    SLOOP=$(losetup --find --show "$WORK/slog.img")
    session_begin
    z 120 zpool create -f -o ashift=12 -o cachefile=none -O mountpoint="$MNT" -O atime=off -O compression=off \
        "$POOL" "$DEV" log "$SLOOP"
    mark "session-$SESSION-ready"
    export_pool
    cp --sparse=always "$WORK/slog.img" "$WORK/slog-base.img"
    session_begin
    z 120 zpool import -d "$DEV" -d "$SLOOP" -o cachefile=none "$POOL"
    mark "session-$SESSION-ready"
    python3 -c '
import os, sys, time
fd = os.open(sys.argv[1] + "/synced", os.O_WRONLY | os.O_CREAT | os.O_SYNC, 0o644)
k = 0
while not os.path.exists(sys.argv[2]):
    os.write(fd, os.urandom(4096)); k += 1
    time.sleep(0.005)
print(k)
' "$MNT" "$WORK/sync.stop" > "$RDIR/sync-writes.txt" &
    STRAY=$!
    load 6
    touch "$WORK/sync.stop"; wait "$STRAY"; STRAY=""; rm -f "$WORK/sync.stop"
    zpool iostat -v "$POOL" > "$RDIR/iostat.txt" 2>&1 || true
    export_pool
    losetup -d "$SLOOP"; SLOOP=""
    rm -f "$WORK/slog.img"
}
# MMP's timings for the multihost recording, and the old values for the
# cleanup to put back. ZFS 2.4 imports a pool with multihost=on that was
# not exported only after an activity check of fail_intervals x interval
# x 2 (20 s at the defaults) and a claim of 10 intervals (10 s), read
# only or not: the check imports every cut. A 100 ms interval with no
# failure intervals (the pool never suspends itself) and one import
# interval make that about 2 s, and give MMP ten writes a second.
MH_SAVED=""
mmp_fast() {
    local p v
    for p in zfs_multihost_interval=100 zfs_multihost_fail_intervals=0 zfs_multihost_import_intervals=1; do
        v=$(cat "/sys/module/zfs/parameters/${p%%=*}") || return 1
        MH_SAVED+=" ${p%%=*}=$v"
        echo "${p#*=}" > "/sys/module/zfs/parameters/${p%%=*}" || return 1
    done
    echo "MMP for this recording:${MH_SAVED/#/ was} (now 100 ms, 0 failure intervals, 1 import interval)" > "$RDIR/mmp.txt"
}
mmp_restore() {
    local p
    for p in $MH_SAVED; do echo "${p#*=}" > "/sys/module/zfs/parameters/${p%%=*}"; done
    MH_SAVED=""
}
rec_multihost() {
    mmp_fast || rig_error "could not set MMP's timings"
    create_pool -o multihost=on
    local t0=$SECONDS
    while [ $((SECONDS - t0)) -lt 20 ]; do load 1; sleep 1; done
    export_pool
}
rec_config() {
    : > "$WORK/mirror.img"; truncate -s "${VDEV_MB}M" "$WORK/mirror.img"
    MLOOP=$(losetup --find --show "$WORK/mirror.img")
    create_pool
    load 2
    z 60 zpool set comment="a cut fixture" "$POOL"
    z 60 zpool reguid "$POOL"
    load 1
    z 60 zpool attach -w "$POOL" "$DEV" "$MLOOP"
    load 1
    z 60 zpool detach "$POOL" "$MLOOP"
    load 2
    export_pool
    losetup -d "$MLOOP"; MLOOP=""
    rm -f "$WORK/mirror.img"
}
rec_stray() {
    create_pool
    python3 -c '
import os, sys, time
fd = os.open(sys.argv[1], os.O_RDONLY)
while not os.path.exists(sys.argv[2]):
    os.fsync(fd)
    time.sleep(0.002)
' "$DEV" "$WORK/stray.stop" &
    STRAY=$!
    load 6
    touch "$WORK/stray.stop"; wait "$STRAY"; STRAY=""; rm -f "$WORK/stray.stop"
    export_pool
}
rec_autotrim() {
    local batch
    batch=$(cat /sys/module/zfs/parameters/zfs_trim_txg_batch)
    echo 4 > /sys/module/zfs/parameters/zfs_trim_txg_batch
    create_pool -o autotrim=on
    load 4
    rm -f "$MNT"/f1 "$MNT"/f2 "$MNT"/f3
    for s in $(zfs list -H -r -t snapshot -o name "$POOL"); do z 60 zfs destroy "$s"; done
    for _ in 1 2 3 4 5 6; do z 60 zpool sync "$POOL"; sleep 0.5; done
    rm -f "$MNT"/f4 "$MNT"/f5
    z 60 zpool sync "$POOL"
    z 300 zpool trim -w "$POOL"
    load 1
    export_pool
    echo "$batch" > /sys/module/zfs/parameters/zfs_trim_txg_batch
}
# bound (held cuts only): the holder keeps the first cut, which maps the
# whole volume of a new state, while the pool writes 320 MiB of new
# data. The volume is written through at its create (--zero-fill), so
# that it has no holes: every block first written after the cut is
# copied, the copies pass the bound (1/256 of the volume, at least
# 256 MiB), and the cut is abandoned: its map passes to the cut that
# waits. On a sparse volume a daemon that keeps the image's holes
# (M2.4e) copies no write into a hole and reads the hole as zeros:
# boundsparse, the same writes on a volume made sparse. The status is
# read once the writes are synced and before the holder lets the first
# cut go (DIR/status-bound-held.txt): the copies are judged there, while
# the cut that made them is held (cut_daemon_check.py, cut_copied_held).
# The status file shows a change within 200 ms (one 100 ms interval and
# a write), so the read waits a little longer than that after the last
# sync. The holder is paused before the create, so that the first cut is
# the one it holds.
rec_bound() {
    local k
    touch "$WORK/hold.pause"
    create_pool
    for k in $(seq 1 10); do
        dd if=/dev/urandom of="$MNT/b$k" bs=1M count=32 status=none
        z 60 zpool sync "$POOL"
    done
    sleep 0.3
    ustatus status-bound-held.txt
    rm -f "$WORK/hold.pause"
    load 2
    export_pool
}
rec_boundsparse() { rec_bound; }

# The holder paused with no cut held: a cut taken from here on is the
# one being uploaded, and stays held until hold_go. The pool is synced
# and left idle; the holder writes what it holds, and is paused again
# until it says it holds nothing (cut_hold.py writes hold.pause.held).
# Returns 1 where the holder ended with its verdict (holder_gone).
hold_idle() {
    local k t
    z 60 zpool sync "$POOL"
    for k in $(seq 1 20); do
        rm -f "$WORK/hold.pause" "$WORK/hold.pause.held"
        sleep 5
        touch "$WORK/hold.pause"
        for t in $(seq 1 600); do
            [ -e "$WORK/hold.pause.held" ] && break
            kill -0 "$HOLD_PID" 2>/dev/null || { holder_gone "while it was asked to pause"; return 1; }
            sleep 0.2
        done
        [ -e "$WORK/hold.pause.held" ] || rig_error "the holder did not say it had paused in 120 s"
        [ -s "$WORK/hold.pause.held" ] || return 0
    done
    rig_error "the holder still held cuts after 20 pauses on an idle pool: $(cat "$WORK/hold.pause.held")"
}
hold_go() { rm -f "$WORK/hold.pause" "$WORK/hold.pause.held"; }

# edges (held cuts only): requests ZFS does not send, into the area
# between the front labels and the first metaslab (512 KiB to 4 MiB,
# which ZFS leaves alone): a write, write-zeroes over half of it, a
# discard over a quarter, a write of one block. The device's logical
# block is 4 KiB (skyzfs-ublk-sys's parameters), so no request covers
# part of a block. The holder is paused with nothing held before the
# write, and the sync after it takes a cut that stays held, as the one
# being uploaded, across the write-zeroes, the discard and the last
# write: written after them, it must hold the first write's data where
# the home now has zeros (the review of #103, S5). Loads between the
# others make cuts that wait and are replaced.
rec_edges() {
    local base=$((1 << 20))
    create_pool
    load 1
    hold_idle || { export_pool; return 0; }
    "$DD" if=/dev/urandom of="$DEV" bs=64K count=4 seek=$((base >> 16)) oflag=direct conv=notrunc status=none
    z 60 zpool sync "$POOL"
    load 1
    z 60 blkdiscard -f -z -o "$base" -l $((128 << 10)) "$DEV"
    load 1
    z 60 blkdiscard -f -o $((base + (128 << 10))) -l $((64 << 10)) "$DEV"
    load 1
    "$DD" if=/dev/urandom of="$DEV" bs=4K count=1 seek=$(( (base + (192 << 10)) >> 12 )) oflag=direct conv=notrunc status=none
    hold_go
    load 1
    export_pool
}

# takeover (held cuts only; stage 2b): the daemon started again on the
# volume three times, its holder handed on each time (it leaves, and a
# new one starts beside the next instance):
# (a) killed with -9 while the pool writes and syncs, and taken over;
# (b) killed with -9 on an idle pool with a mark waiting (a group synced
#     with zfs_nocacheflush: its uberblocks applied, no flush after
#     them), and taken over: the first flush after carries the mark's
#     cut (design §5.2, "leaves the mark to the next instance");
# (c) a mark waiting again, the pool exported, the daemon stopped and
#     its device deleted, then served again: a created device, where
#     the mark is gone ("a mark does not outlive the attachment").
# The marks noflush-begin and noflush-end bound the groups synced with
# no flush, which the check leaves out of the sessions where the
# reference does not cut them.
noflush() { mark noflush-begin; echo 1 > "$NOFLUSH"; }
flushing() { echo 0 > "$NOFLUSH"; mark noflush-end; }
kill_serve() {
    kill -9 "$SERVE_PID" 2>/dev/null || rig_error "kill -9 $SERVE_PID failed: the daemon had ended ($(tail -n 2 "$RDIR"/serve*.log | tr '\n' ' '))"
    wait "$SERVE_PID" 2>/dev/null || true
    SERVE_PID=""
}
rec_takeover() {
    local w k g0 n
    [ -w "$NOFLUSH" ] || rig_error "no $NOFLUSH to write"
    create_pool
    load 2
    # (a)
    holder_wrote_one || { export_pool; return 0; }
    holder_leave
    g0=$(committed | tail -n 1)
    [ -n "$g0" ] || rig_error "no group committed in $POOL's txgs before the writer"
    # Files of 1 MiB, each synced, until the stop file (at most 2000).
    rm -f "$WORK/writer.stop"
    ( k=0
      while [ ! -e "$WORK/writer.stop" ] && [ "$k" -lt 2000 ]; do
          k=$((k + 1))
          dd if=/dev/urandom of="$MNT/t$((k % 40))" bs=64K count=16 status=none
          zpool sync "$POOL"
      done
      echo "$k files" ) > "$RDIR/takeover-writer.log" 2>&1 &
    w=$!
    # The kill waits for 40 groups that wrote after the holder left,
    # whatever the runner's speed: the held cut's own slot of the
    # uberblock ring (txg mod 31) is written again 31 such groups after
    # it while they come at an even step (31 is prime), and
    # held_across_start's floor needs a block of the held cut changed
    # before the kill (the review of #115, S1; at 3 s the slowest run
    # went 95 cuts past it). Groups that wrote nothing write no
    # uberblock and carry no cut: here two of every three are empty.
    n=0
    for k in $(seq 1 600); do
        n=$(groups_written | awk -v g="$g0" '$1 > g' | wc -l)
        [ "$n" -ge 40 ] && break
        kill -0 "$w" 2>/dev/null || break
        sleep 0.5
    done
    kill -0 "$w" 2>/dev/null || rig_error "the writer had ended before the kill: $(tail -n 2 "$RDIR/takeover-writer.log")"
    [ "$n" -ge 40 ] || rig_error "$POOL wrote $n groups in 300 s after the holder left; the kill waits for 40"
    # The writer stops, the pool is synced and quiet, and only then the
    # kill: one between an applied uberblock and its flush fires M4.2's
    # start rule at the take-over, which abandons the held cuts, and
    # held_across_start then has nothing to show (#313's run 49802595017
    # on arm64, twice). The rig had not been updated for that rule.
    touch "$WORK/writer.stop"
    for k in $(seq 1 300); do kill -0 "$w" 2>/dev/null || break; sleep 1; done
    if kill -0 "$w" 2>/dev/null; then
        kill -9 "$w" 2>/dev/null
        rig_error "the writer did not end 300 s after it was told to stop"
    fi
    wait "$w" || rig_error "the writer failed before the take-over: $(tail -n 2 "$RDIR/takeover-writer.log")"
    z 60 zpool sync "$POOL"
    pool_quiet "/proc/spl/kstat/zfs/$POOL/txgs" || rig_error "$POOL was not quiet within 60 s of its sync before the take-over: $(txg_state "/proc/spl/kstat/zfs/$POOL/txgs")"
    # The judge's look before the kill: cuts_abandoned counts since the
    # state began, so only a rise from here says the take-over abandoned
    # a cut (held_across_start's words, cut_daemon_check.py).
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$RDIR/status-take-over-before.txt" 2>&1 || true
    grep -q '^cuts_abandoned ' "$RDIR/status-take-over-before.txt" \
        || rig_error "no status with cuts_abandoned before the take-over: $(tail -n 2 "$RDIR/status-take-over-before.txt")"
    log "takeover: the kill after $n groups written since the holder left (the newest committed then $g0), the pool synced and quiet ($(txg_state "/proc/spl/kstat/zfs/$POOL/txgs"))"
    kill_serve
    serve_start 2
    holder_start
    load 1
    # (b)
    holder_leave
    z 60 zpool sync "$POOL"
    noflush
    dd if=/dev/urandom of="$MNT/nf1" bs=64K count=16 status=none
    z 60 zpool sync "$POOL"
    kill_serve
    serve_start 3
    flushing
    holder_start
    load 2
    # (c)
    holder_leave
    noflush
    dd if=/dev/urandom of="$MNT/nf2" bs=64K count=16 status=none
    z 60 zpool sync "$POOL"
    export_pool
    kill -TERM "$SERVE_PID" 2>/dev/null || true
    serve_end 60 || rig_error "skyzfsd serve did not end 60 s after SIGTERM"
    [ "$SERVE_RC" = 0 ] || rig_error "skyzfsd serve ended with $SERVE_RC on SIGTERM: $(tail -n 2 "$RDIR/serve-3.log")"
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$RDIR/detach-3.log" 2>&1 \
        || rig_error "skyzfsd detach failed: $(tail -n 2 "$RDIR/detach-3.log")"
    serve_start 4
    flushing
    holder_start
    import_pool
    load 2
    export_pool
    awk -F '\t' '{ print $2 }' "$RDIR/instances.tsv" | tr '\n' ' ' | grep -qx 'added taken-over taken-over added ' \
        || rig_error "the instances were $(cut -f 2 "$RDIR/instances.tsv" | tr '\n' ' '), not added, taken over twice, added"
}

# failed (held cuts only; stage 2c): the volume fails with cuts held and
# no client holding its device (the pool exported), as a failed sync of
# the image would leave it; the test build's SIGUSR1 fails it. The
# instance that saw the failure ends with 3, and the cuts it held go
# with it (design §5.2 as of d26841d: uploading them is M2.5's). A start
# without --acknowledge-failure is refused with 4; one with it trusts
# none of the cut state and begins a new one, taking the intent map up,
# and its holder writes its cuts onto the image the first state's
# holder left, as an upload onto the newest committed cut. What the
# check judges of the failure goes to DIR/failure.tsv.
rec_failed() {
    local rc=0
    create_pool
    load 2
    holder_wrote_one || { export_pool; return 0; }
    holder_leave
    load 1
    export_pool
    # Nobody holds the device: no udev reader of the export's last
    # writes, and the status a second after them.
    udevadm settle -t 30 > /dev/null 2>&1 || true
    sleep 1
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$RDIR/status-failure.txt" 2>&1 || true
    printf 'cuts_held\t%s\n' "$(sed -n 's/^cuts_held //p' "$RDIR/status-failure.txt" | head -n 1)" > "$RDIR/failure.tsv"
    kill -USR1 "$SERVE_PID" 2>/dev/null || rig_error "SIGUSR1 to $SERVE_PID failed: the daemon had ended"
    serve_end 60 || rig_error "skyzfsd serve did not end 60 s after SIGUSR1"
    printf 'failed_rc\t%s\n' "$SERVE_RC" >> "$RDIR/failure.tsv"
    # Without the acknowledgement, and without the request log: a refused
    # start is no instance of the recording. One that served instead is
    # stopped at the limit and named by its status.
    timeout 60 "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" --hold-cuts > "$RDIR/serve-refused.out" \
        2> "$RDIR/serve-refused.log" || rc=$?
    printf 'refused_rc\t%s\n' "$rc" >> "$RDIR/failure.tsv"
    serve_start 2 acknowledged
    holder_start
    import_pool
    load 2
    export_pool
    awk -F '\t' '{ print $2 $3 }' "$RDIR/instances.tsv" | tr '\n' ' ' | grep -qx 'added addedacknowledged ' \
        || rig_error "the instances were $(cut -f 2,3 "$RDIR/instances.tsv" | tr '\n' ' '), not added, then added acknowledging the failure"
}

# The upload courses (CUT_UPLOAD=1 only; M2.4c, design §5.2 and the
# notes' "M2.4's shape"). Another writer is node B with the commands of
# bins/skyzfs-nodeb: what it puts at head or in the cut's row goes to
# DIR/others.tsv (`head HEX`, `row STATE NUMBER GROUP`), so that the
# check judges the content only of the cuts the daemon uploaded. The
# check judges each course from the files named below and the status at
# the end; a count the daemon does not reach in time is the check's
# verdict, not the rig's error.

# The status into DIR/FILE, and the value of KEY in it.
ustatus() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$RDIR/$1" 2>&1 \
        || rig_error "skyzfsd status failed: $(tail -n 2 "$RDIR/$1")"
}
skey() { sed -n "s/^$2 //p" "$RDIR/$1" | head -n 1; }
# Node B's row of the volume (head, the cut's row, the lease) into DIR/FILE.
nbrow() { nodeb row > "$RDIR/$1" 2> "$RDIR/$1.err" || rig_error "node B row failed: $(tail -n 2 "$RDIR/$1.err")"; }
# The row at a course's end, DIR/end-row.txt: once the uploader is at
# rest (drain, DIR/end-drain.txt: an upload after the export can still
# be going), node B's row read until two reads in a row agree, at most
# ten reads a second apart (each in DIR/end-rows.txt). Node B reads head
# and the row in two requests, so a read across a commit names the head
# of one and the row of the other (run 45690023761, uv1: commit and
# head differed). The lease's expiry, which a holder renews, is not
# compared. A row that did not settle is the rig's error.
end_row() {
    local _i prev="" cur
    drain end-drain.txt
    : > "$RDIR/end-rows.txt"
    for _i in 1 2 3 4 5 6 7 8 9 10; do
        nbrow end-row.txt
        cur=$(awk -F '\t' '$1 == "lease" { print $1 "\t" $2 "\t" $3; next } { print }' "$RDIR/end-row.txt")
        { echo "read $_i"; cat "$RDIR/end-row.txt"; } >> "$RDIR/end-rows.txt"
        [ "$_i" -gt 1 ] && [ "$cur" = "$prev" ] && return 0
        prev=$cur
        sleep 1
    done
    rig_error "node B's row at the end did not read the same twice in a row in ten reads (end-rows.txt)"
}
# The cut the row in DIR/FILE names: `STATE NUMBER GROUP`, or nothing.
rowcut() { awk -F '\t' '$1 == "row" && NF == 4 && $3 ~ /^[0-9]+$/ { print $2, $3, $4 }' "$RDIR/$1"; }
# FILE KEY N SECONDS: write 1 MiB and sync the pool, so that it cuts,
# until the status's KEY is at least N, for up to SECONDS; the status
# then in DIR/FILE. 1 when it was not, which the check judges.
nudge_until() {
    local t0=$SECONDS v="" k=0
    while [ $((SECONDS - t0)) -lt "$4" ]; do
        ustatus "$1"; v=$(skey "$1" "$2")
        [[ $v =~ ^[0-9]+$ ]] && [ "$v" -ge "$3" ] && return 0
        k=$((k + 1))
        dd if=/dev/urandom of="$MNT/n$((k % 8))" bs=64K count=16 status=none
        z 60 zpool sync "$POOL"
        sleep 1
    done
    log "$NAME: the status's $2 was ${v:-nothing}, not at least $3, $4 s on"
    return 1
}
# FILE KEY N SECONDS: the status, until its KEY is at least N, for up to
# SECONDS, with nothing done to the pool between looks; the status then
# in DIR/FILE. For a count the daemon posts on its own: it writes its
# status at most every 100 ms and never leaves a change unwritten, so a
# status read just after the act can be the one before it (run
# 45529175986, control_peer 0 right after the peer was refused). 1 when
# it was not, which the check judges.
status_until() {
    local t0=$SECONDS v=""
    while :; do
        ustatus "$1"; v=$(skey "$1" "$2")
        [[ $v =~ ^[0-9]+$ ]] && [ "$v" -ge "$3" ] && return 0
        [ $((SECONDS - t0)) -lt "$4" ] || break
        sleep 0.2
    done
    log "$NAME: the status's $2 was ${v:-nothing}, not at least $3, $4 s on"
    return 1
}
# FILE C G SECONDS [nudge [PHASE]]: node B's row (DIR/FILE) read again until it
# names a cut counted after C of group G or later: one the uploader
# committed, and so one a publish of G asked after C could be made by.
# For up to SECONDS; with nudge, 4 KiB written and the pool synced
# between two looks, so that the pool cuts (an idle pool's sync makes no
# cut); with a trim course's PHASE, each such write kept out of its T's
# uberblock slot (ptrim_clear). 1 when it did not, which the check
# judges, with what the last look read in ROW_SAID (the line logged).
row_past() {
    local t0=$SECONDS st="" n="" g=""
    while :; do
        nbrow "$1"
        read -r st n g <<< "$(rowcut "$1")"
        [[ $n =~ ^[0-9]+$ && $g =~ ^[0-9]+$ ]] && [ "$n" -gt "$2" ] && [ "$g" -ge "$3" ] && return 0
        [ $((SECONDS - t0)) -lt "$4" ] || break
        if [ "${5:-}" = nudge ]; then
            [ -z "${6:-}" ] || ptrim_clear "$6" 28
            dd if=/dev/urandom of="$MNT/publish-nudge" bs=4K count=1 status=none
            z 60 zpool sync "$POOL"
        fi
        sleep 0.5
    done
    ROW_SAID="node B's row names cut ${n:-none} of group ${g:-none}${st:+ ($st)}, not one after $2 of group $3 or later, $4 s on"
    log "$NAME: $ROW_SAID"
    return 1
}
# T SECONDS: until the agent's publish of T has its answer in agent.tsv
# (any answer; the check judges it), for up to SECONDS. 1 when not.
asked() {
    local t0=$SECONDS
    until awk -F '\t' -v t="$1" '$3 ~ ("^publish --name " t " ") && $5 != "" { f = 1 } END { exit !f }' \
            "$RDIR/agent.tsv" 2>/dev/null; do
        [ $((SECONDS - t0)) -lt "$2" ] || return 1
        sleep 0.2
    done
}
# The volume's state and its newest uploaded cut before another writer
# acts: DIR/STEP-status.txt after a sync of the pool (where it is
# imported) and a drain, DIR/STEP-row.txt. Then up to 120 s for the
# watcher to have fetched that cut under that head: a commit, the row's
# read and the other writer's act can all fall between two of its looks
# (run 44253158409, umoved), and the cuts after it are not the daemon's
# to upload. Every 5 s node B reads the row again (DIR/STEP-now.txt):
# where head or the row has moved on, the daemon cut after the look (a
# sync of data the pool still held: run 44280164949, urow), the watcher
# can no longer fetch that cut under that head, and the look is taken
# again, up to five times, each a line in DIR/looks-again.txt. The
# status is read before the row, and the daemon rewrites it at most once
# in 100 ms: just after a sync it can still say idle, nothing held, one
# upload before the row's (the review of #119, F1). Where its cut_group
# is older than the row's group, the look is taken again too.
before_other() {
    local st n g h cg now _i _k
    for _k in 1 2 3 4 5; do
        if zpool list -H "$POOL" > /dev/null 2>&1; then z 60 zpool sync "$POOL"; fi
        drain "$1-status.txt" idle 1
        nbrow "$1-row.txt"
        read -r st n g <<< "$(rowcut "$1-row.txt")"
        [ -n "$st" ] || rig_error "no cut in the row before $1: $(tr '\t\n' '  ' < "$RDIR/$1-row.txt")"
        h=$(awk -F '\t' '$1 == "head" { print $2 }' "$RDIR/$1-row.txt")
        cg=$(skey "$1-status.txt" cut_group)
        if [[ $cg =~ ^[0-9]+$ ]] && [ "$cg" -lt "$g" ]; then
            log "$NAME: the status before $1 was older than its row (cut group $cg, the row's $g): again"
            printf '%s\t%s\t%s\n' "$1" "$h $st $n $g" "status at group $cg" >> "$RDIR/looks-again.txt"
            # The daemon rewrites its status within 100 ms; with the
            # pool exported there is no sync to wait for, so wait here.
            sleep 1
            continue
        fi
        now=""
        for _i in $(seq 1 240); do
            awk -F '\t' -v n="$n" -v g="$g" -v s="$st" -v h="$h" '$1 == n && $2 == g && $3 == s && $4 == h { f = 1 }
                END { exit !f }' "$RDIR/uploaded.tsv" 2>/dev/null && return 0
            if [ $((_i % 10)) = 0 ]; then
                nbrow "$1-now.txt"
                now="$(awk -F '\t' '$1 == "head" { print $2 }' "$RDIR/$1-now.txt") $(rowcut "$1-now.txt")"
                [ "$now" = "$h $st $n $g" ] || break
                now=""
            fi
            sleep 0.5
        done
        [ -n "$now" ] || rig_error "the watcher had not fetched cut $n (group $g) under head $h 120 s after $1's row named it"
        log "$NAME: the daemon cut after the look before $1 (cut $n, then $now): again"
        printf '%s\t%s\t%s\n' "$1" "$h $st $n $g" "$now" >> "$RDIR/looks-again.txt"
    done
    rig_error "the row or the status moved on after the look before $1 five times in a row"
}

# umoved (b): another writer moves head. The uploader finds head's group
# not the row's (head_moved), abandons what it holds and counts it, and
# never moves head back: nothing it holds afterwards is uploaded, and
# head stays where the other writer put it.
rec_umoved() {
    create_pool
    load 2
    other_act moved act_move
    nudge_until moved-after.txt upload_mismatches 1 120 || true
    load 2
    export_pool
    end_row
}

# urow (b): another writer puts a row of another state on head's group,
# then one of the daemon's own state with a higher number than it
# committed (the notes' Q8). Each is a mismatch (not_the_base), and the
# next cut is whole: it uploads, so the daemon's state is at head again.
rec_urow() {
    create_pool
    load 2
    other_act row1 act_row1
    nudge_until row1-after.txt upload_mismatches 1 120 || true
    nudge_until row1-whole.txt uploaded_whole 2 120 || true
    load 1
    other_act row2 act_row2
    nudge_until row2-after.txt upload_mismatches 2 120 || true
    nudge_until row2-whole.txt uploaded_whole 3 120 || true
    load 1
    export_pool
    end_row
}
# uv1: another writer writes the daemon's row again in version 1 (F1):
# the same cut, no commit, head left alone. A row of version 1 does not
# say that head is its commit, so the next delta is a mismatch (row_v1,
# #134) and the next cut goes up whole, writing a row of version 2 that
# names its commit. Then (v1in) it moves head to a commit of its own in
# the row's group and leaves the row in version 1, in one transaction:
# a row of version 1 cannot show that move, so the mismatch is row_v1
# again (the review of #134), and the next whole cut goes up onto that
# commit. Node B's set-row v1:S:N:G and move-head --row write them; a
# node B without those forms fails the act, which is the rig's error.
rec_uv1() {
    create_pool
    load 2
    other_act v1 act_v1
    nudge_until v1-after.txt upload_mismatches 1 120 || true
    nudge_until v1-whole.txt uploaded_whole 2 120 || true
    load 1
    other_act v1in act_v1in
    nudge_until v1in-after.txt upload_mismatches 2 120 || true
    nudge_until v1in-whole.txt uploaded_whole 3 120 || true
    load 1
    export_pool
    end_row
}
# uv1moved: as uv1's second act, but head moves to a commit of another
# group. That a row of version 1 can show: the mismatch is head_moved,
# and as in umoved the uploader uploads nothing more and leaves head
# where the other writer put it.
rec_uv1moved() {
    create_pool
    load 2
    other_act v1moved act_v1out
    nudge_until v1moved-after.txt upload_mismatches 1 120 || true
    load 2
    export_pool
    end_row
}
# STEP ACT: the other writer's act on the row it read. before_other STEP
# reads the row once the daemon is at rest; ACT STATE NUMBER GROUP acts
# on that row with node B's --expect-row and returns 6 where the row had
# moved since (the daemon cut between the look and the act, which made
# the act land on a group that was no longer head's: the review of #119,
# G2). Then both are done again, up to five times; each time is a line
# in DIR/acts-again.txt.
other_act() {
    local st n g rc _i
    for _i in 1 2 3 4 5; do
        before_other "$1"
        read -r st n g <<< "$(rowcut "$1-row.txt")"
        # The guard's control (the review of #119, F2): the same act on
        # a row node B did not read must end with 6 and change nothing,
        # whether or not the daemon cuts meanwhile. Its group is 0, which
        # no cut has, so that it cannot meet the daemon's next row.
        rc=0
        "$2" "$st" "$n" 0 || rc=$?
        [ "$rc" = 6 ] || rig_error "node B's act at $1 on the row $st:$n:0, which it did not read, ended with $rc, not 6: the guard is not wired"
        printf '%s\t%s\n' "$1" "$st:$n:0" >> "$RDIR/guard-controls.txt"
        rc=0
        "$2" "$st" "$n" "$g" || rc=$?
        [ "$rc" = 6 ] || return 0
        log "$NAME: the daemon cut between the look before $1 and node B's act: again"
        printf '%s\n' "$1" >> "$RDIR/acts-again.txt"
    done
    rig_error "node B's act at $1 found the row moved five times in a row"
}
# node B's COMMAND ARGS on the row STATE:NUMBER:GROUP, its output in
# DIR/FILE: 0, or 6 where the row had moved; anything else is the rig's
# error.
guarded() { # file row command args...
    local f=$1 row=$2 rc=0
    shift 2
    nodeb "$@" --expect-row "$row" > "$RDIR/$f" 2>&1 || rc=$?
    [ "$rc" = 0 ] || [ "$rc" = 6 ] || rig_error "node B $1 failed: $(tail -n 2 "$RDIR/$f")"
    return "$rc"
}
# umoved's act: head moves to a commit of node B's, with a group the
# daemon never made; the row stays.
act_move() {
    guarded moved.txt "$1:$2:$3" move-head --at 0 --group $(($3 + 1000)) || return 6
    awk -F '\t' '$1 == "head" { print "head\t" $2 }' "$RDIR/moved.txt" >> "$RDIR/others.tsv"
}
# urow's acts: a row of another state on head's group, then one of the
# daemon's state with a number five past the one it committed.
act_row1() { other_row "$(printf '%032x' $((0x5eed)))" "$2" "$3" "$1:$2:$3"; }
act_row2() { other_row "$1" $(($2 + 5)) "$3" "$1:$2:$3"; }
# uv1's act: the row node B read, written again in version 1.
act_v1() {
    guarded set-row.txt "$1:$2:$3" set-row --row "v1:$1:$2:$3" || return 6
    v1_said set-row.txt "v1:$1:$2:$3"
    printf 'v1\t%s\t%s\t%s\n' "$1" "$2" "$3" >> "$RDIR/others.tsv"
}
# uv1's second act and uv1moved's: head moves to a commit of node B's
# in the row's group (v1in) or another (v1out), and the row read is
# left in version 1, in one transaction.
act_v1in() { v1_move "$1" "$2" "$3" "$3"; }
act_v1out() { v1_move "$1" "$2" "$3" $(($3 + 1000)); }
v1_move() { # state number group head's-group
    guarded move-row.txt "$1:$2:$3" move-head --at 0 --group "$4" --row "v1:$1:$2:$3" || return 6
    v1_said move-row.txt "v1:$1:$2:$3"
    awk -F '\t' '$1 == "head" { print "head\t" $2 }' "$RDIR/move-row.txt" >> "$RDIR/others.tsv"
    printf 'v1\t%s\t%s\t%s\n' "$1" "$2" "$3" >> "$RDIR/others.tsv"
}
v1_said() { # file row
    grep -qx $'row_commit\tnone' "$RDIR/$1" \
        || rig_error "node B's write of $2 did not say row_commit none: $(tr '\t\n' '  ' < "$RDIR/$1")"
}
other_row() { # state number group expected-row
    guarded set-row.txt "$4" set-row --row "$1:$2:$3" || return 6
    printf 'row\t%s\t%s\t%s\n' "$1" "$2" "$3" >> "$RDIR/others.tsv"
}

# ukill (c): the daemon kills itself after the third commit's swap has
# landed and before its cut is let go (--kill-at-upload swap:3, the test
# hooks' build), with a writer on the pool. The next instance takes the
# device over and the state up; its uploader finds the row naming the
# cut it holds (rule 1), lets it go and uploads nothing for it. Where the
# kill fell between an applied uberblock and its flush, the start rule
# (M4.2) abandons the held cuts instead and the next cut goes up whole
# (cut_daemon_check.py, course_wants).
rec_ukill() {
    local k
    create_pool
    rm -f "$WORK/writer.stop"
    ( k=0
      while [ ! -e "$WORK/writer.stop" ] && [ "$k" -lt 2000 ]; do
          k=$((k + 1))
          dd if=/dev/urandom of="$MNT/k$((k % 40))" bs=64K count=16 status=none
          zpool sync "$POOL"
      done
      echo "$k files" ) > "$RDIR/kill-writer.log" 2>&1 &
    WRITER=$!
    for k in $(seq 1 1200); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
    kill -0 "$SERVE_PID" 2>/dev/null && rig_error "the daemon had not killed itself 300 s on: $(tail -n 2 "$RDIR/serve.log")"
    serve_end 5 || rig_error "the daemon's pid went away and serve_end did not see it end"
    printf 'killed_rc\t%s\n' "$SERVE_RC" > "$RDIR/kill.tsv"
    SERVE_ARGS=()
    serve_start 2
    sleep 3
    touch "$WORK/writer.stop"
    for k in $(seq 1 300); do kill -0 "$WRITER" 2>/dev/null || break; sleep 1; done
    if kill -0 "$WRITER" 2>/dev/null; then
        kill -9 "$WRITER" 2>/dev/null
        rig_error "the writer did not end 300 s after the take-over"
    fi
    wait "$WRITER" || rig_error "the writer failed across the kill: $(tail -n 2 "$RDIR/kill-writer.log")"
    WRITER=""
    # The balance's start look (upload_balance), with nothing moving:
    # a look while the cut found committed is let go can catch the
    # uploader's count before the store's.
    drain balance-start.txt idle 1
    load 1
    export_pool
}

# ulease (d): another holder has the lease when the volume is first
# served. A serve is refused with 10 and writes nothing; one with
# --serve-without-upload serves and uploads nothing. Once the other has
# let go, the next serve takes the lease and uploads the pool's cuts,
# its first one whole.
ulease_other() {
    nodeb lease --holder other-node --ttl-s 3600 > "$RDIR/other-lease.txt" 2>&1 \
        || rig_error "node B could not take the lease: $(tail -n 2 "$RDIR/other-lease.txt")"
    local rc=0
    # Without the request log: a refused start is no instance. One that
    # served instead is stopped at the limit. What the start wrote under
    # the volume's and the run's directories goes to DIR/refused-wrote.txt.
    touch "$WORK/refused.before"
    sleep 1
    timeout 60 "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" > "$RDIR/serve-refused.out" \
        2> "$RDIR/serve-refused.log" || rc=$?
    printf 'refused_rc\t%s\n' "$rc" > "$RDIR/lease.tsv"
    find "$VOL" "$RUN" -newer "$WORK/refused.before" > "$RDIR/refused-wrote.txt" 2>&1 || true
    SERVE_ARGS=(--serve-without-upload)
}
rec_ulease() {
    create_pool
    load 2
    export_pool
    ustatus without-status.txt
    kill -TERM "$SERVE_PID" 2>/dev/null || true
    serve_end 60 || rig_error "skyzfsd serve did not end 60 s after SIGTERM"
    [ "$SERVE_RC" = 0 ] || rig_error "skyzfsd serve ended with $SERVE_RC on SIGTERM: $(tail -n 2 "$RDIR/serve.log")"
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$RDIR/detach-1.log" 2>&1 \
        || rig_error "skyzfsd detach failed: $(tail -n 2 "$RDIR/detach-1.log")"
    # Until here head is none at every look of node B's (rows.tsv): the
    # time, on the clock of its lines, that the check reads them up to.
    python3 -I -c 'import time; print(time.monotonic_ns())' > "$RDIR/release-ns.txt"
    nodeb release --holder other-node > "$RDIR/other-release.txt" 2>&1 \
        || rig_error "node B could not let the lease go: $(tail -n 2 "$RDIR/other-release.txt")"
    SERVE_ARGS=()
    serve_start 2
    drain balance-start.txt idle 1
    import_pool
    load 2
    export_pool
}

# ulost (d): the daemon's lease runs out while it is stopped (SIGSTOP,
# a TTL of 3 s), and another holder takes it. Once going again the
# daemon goes on serving and uploads nothing more: head and the row stay
# what they were.
rec_ulost() {
    create_pool
    load 2
    export_pool
    before_other lost
    kill -STOP "$SERVE_PID" || rig_error "SIGSTOP to $SERVE_PID failed"
    sleep 8
    nodeb lease --holder other-node --ttl-s 3600 > "$RDIR/other-lease.txt" 2>&1 || true
    kill -CONT "$SERVE_PID" || rig_error "SIGCONT to $SERVE_PID failed"
    grep -q '^lease	acquired	' "$RDIR/other-lease.txt" \
        || rig_error "node B did not take the lease 8 s into the stop: $(tail -n 2 "$RDIR/other-lease.txt")"
    import_pool
    load 2
    export_pool
    end_row
}

# unostore (e, by name): object storage is down (CUT_S3_DOWN) when the
# volume is first served. The serve goes on with no lease, its uploader
# in its backoff; once the store is back (CUT_S3_UP) it takes the lease
# and uploads, its first cut whole. The watcher pauses meanwhile.
unostore_down() {
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || rig_error "unostore needs CUT_S3_DOWN and CUT_S3_UP"
    touch "$WORK/watch.pause"
    bash -c "$S3_DOWN" > "$RDIR/s3-down.log" 2>&1 || rig_error "CUT_S3_DOWN failed: $(tail -n 2 "$RDIR/s3-down.log")"
}
rec_unostore() {
    local _i
    create_pool
    load 2
    sleep 20
    ustatus nostore-status.txt
    bash -c "$S3_UP" > "$RDIR/s3-up.log" 2>&1 || rig_error "CUT_S3_UP failed: $(tail -n 2 "$RDIR/s3-up.log")"
    for _i in $(seq 1 60); do nodeb row > /dev/null 2>&1 && break; sleep 1; done
    rm -f "$WORK/watch.pause"
    load 1
    export_pool
}

# ukillput (f, by name): the daemon kills itself after its fifth segment
# PUT has landed (--kill-at-upload put:5), inside an upload, with a
# writer on the pool. The next instance takes over and uploads the cut
# again; nothing of the first attempt is at head.
rec_ukillput() { rec_ukill; }

# ufailed (f, by name): the volume fails (SIGUSR1, the test build)
# after the pool's export, once node B has fetched the old state's last
# cut. Before the failure, RAW_BLOCKS blocks are written to the device
# itself at 2 MiB, in the area between the front labels and the first
# metaslab that ZFS leaves alone (as rec_edges uses it; the end of the
# device can fall inside the last metaslab): the intent map names them,
# no cut of the old state holds them, and nothing writes them again. The
# instance ends with 3; one that acknowledges the failure begins a new
# state, and its cuts must hold those blocks, whether the first goes up
# whole or as a delta onto the map's base.
RAW_BLOCKS=16
raw_write() {
    local at=$(((2 << 20) >> 12))
    python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cut_daemon_check as c
sys.stdout.buffer.write(b"".join(c.raw_block(k) for k in range(int(sys.argv[2]))))' "$HERE" "$RAW_BLOCKS" > "$WORK/raw.img"
    "$DD" if="$WORK/raw.img" of="$DEV" bs=4K seek="$at" oflag=direct conv=notrunc,fsync status=none \
        || rig_error "the write of $RAW_BLOCKS blocks to $DEV at block $at failed"
    printf 'raw\t%s\t%s\n' "$at" "$RAW_BLOCKS" > "$RDIR/raw.tsv"
}
rec_ufailed() {
    create_pool
    load 2
    export_pool
    before_other failed
    raw_write
    kill -USR1 "$SERVE_PID" 2>/dev/null || rig_error "SIGUSR1 to $SERVE_PID failed: the daemon had ended"
    serve_end 60 || rig_error "skyzfsd serve did not end 60 s after SIGUSR1"
    printf 'failed_rc\t%s\n' "$SERVE_RC" > "$RDIR/failure.tsv"
    serve_start 2 acknowledged
    drain balance-start.txt idle 1
    import_pool
    load 2
    export_pool
}

# The publish courses (the channel rig; design §5.2, "A snapshot is
# published by a cut of the pool's present history"). The agent is
# publish_agent.py, through skyzfsd's commands; every request and answer
# goes to DIR/agent.tsv, each publish asked to DIR/published.tsv, and the
# answers the check judges to DIR/ends.tsv as LABEL and the answer
# (publish_check.py's EXPECTED names the labels).
pagent() { python3 -I "$HERE/publish_agent.py" "$1" "$SKYZFSD" "$VOL" "$RUN" "$RDIR/agent.tsv" "${@:2}"; }
pend() { printf '%s\t%s\n' "$1" "$2" >> "${ENDS:-$RDIR/ends.tsv}"; }
# LABEL T [OPTION...]: the agent's whole publish of POOL@T; its end.
pflow() {
    local label=$1 t=$2 out rc=0
    shift 2
    out=$(timeout 1200 python3 -I "$HERE/publish_agent.py" flow "$SKYZFSD" "$VOL" "$RUN" "$RDIR/agent.tsv" \
        "$POOL" "$t" "$@" 2>> "$RDIR/agent.err") || rc=$?
    [ "$rc" -le 1 ] || rig_error "the agent's publish of $t ended $rc: $(tail -n 2 "$RDIR/agent.err")"
    pend "$label" "$out"
}
# LABEL REQUEST ARGS...: one request (publish_agent.py ask); its answer.
pask() {
    local label=$1 out rc=0
    shift
    out=$(pagent ask "$@" 2>> "$RDIR/agent.err") || rc=$?
    [ "$rc" -le 1 ] || rig_error "the agent's $1 ($label) ended $rc: $(tail -n 2 "$RDIR/agent.err")"
    pend "$label" "$out"
}
# T K: field K of T's last request in published.tsv (2 G, 3 A, 4 S, 5 C,
# 6 the manifest, 7 the snapshot's createtxg).
preq() { awk -F '\t' -v t="$1" -v k="$2" '$1 == t { v = $k } END { print v }' "$RDIR/published.tsv"; }
# LABEL T G [record]: T asked again as it was last asked, with G; with
# `record`, as the request its publish is judged by.
pagain() {
    local a s c m x
    a=$(preq "$2" 3); s=$(preq "$2" 4); c=$(preq "$2" 5); m=$(preq "$2" 6); x=$(preq "$2" 7)
    [ -n "$a" ] || rig_error "no request of $2 in published.tsv"
    [ "${4:-}" != record ] || printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$2" "$3" "$a" "$s" "$c" "$m" "$x" >> "$RDIR/published.tsv"
    pask "$1" publish "$2" "$a" "$s" "$c" "$3" "$m"
}
# LABEL T [record]: T asked anew as the agent's AskAnew asks it after
# `refused rewound`: with the attachment, cut state and count of a
# `cuts` read now, and T's last G and manifest; with `record`, as the
# request its publish is judged by.
panew() {
    local out rc=0 a s c m x g
    out=$(pagent ask cuts 2>> "$RDIR/agent.err") || rc=$?
    [ "$rc" = 0 ] || rig_error "the agent's cuts before asking $2 anew ended $rc: $out"
    a=$(sed -n 's/.* attachment=\([0-9a-f]*\) .*/\1/p' <<< "$out")
    s=$(sed -n 's/.* state=\([0-9a-f]*\) .*/\1/p' <<< "$out")
    c=$(sed -n 's/.* count=\([0-9]*\) .*/\1/p' <<< "$out")
    if [ -z "$a" ] || [ -z "$s" ] || [ -z "$c" ]; then rig_error "a cuts answer the rig cannot read: $out"; fi
    g=$(preq "$2" 2); m=$(preq "$2" 6); x=$(preq "$2" 7)
    [ -n "$g" ] || rig_error "no request of $2 in published.tsv"
    [ "${3:-}" != record ] || printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$2" "$g" "$a" "$s" "$c" "$m" "$x" >> "$RDIR/published.tsv"
    pask "$1" publish "$2" "$a" "$s" "$c" "$g" "$m"
}
# SECONDS [above]: a group written and synced at a time until the
# daemon's newest cut opens as itself: past every group a rewind
# abandoned, so that rule (R) marks no cut after it (design §5.2). With
# above, also until its count C is above the rewind mark R (protocol 3):
# a cut can open as itself below the abandoned top, and while the
# groups are under the highest the daemon has seen each cut moves R, so
# a publish asked after C is refused `rewound` (run 49938682463, ptrimkd:
# count 54, rewound=54, group 75 under the top 91).
past_top() {
    local t0=$SECONDS out c r
    while :; do
        out=$(pagent ask cuts 2>> "$RDIR/agent.err") || rig_error "the agent's cuts ended $?: $out"
        # Protocol 2 ends the line with opens=; 3 adds rewound=R after it.
        if [[ $out == *" opens=itself" || $out == *" opens=itself rewound="* ]]; then
            c=$(sed -n 's/.* count=\([0-9]*\) .*/\1/p' <<< "$out")
            r=$(sed -n 's/.* rewound=\([0-9]*\)$/\1/p' <<< "$out")
            if [ "${2:-}" != above ] || { [[ $c =~ ^[0-9]+$ && $r =~ ^[0-9]+$ ]] && [ "$c" -gt "$r" ]; }; then
                log "$NAME: the newest cut opens as itself: $out"; return 0
            fi
        fi
        [ $((SECONDS - t0)) -lt "$1" ] || rig_error "no cut opened as itself $1 s on: $out"
        dd if=/dev/urandom of="$MNT/publish-nudge" bs=4K count=1 status=none
        z 60 zpool sync "$POOL"
        sleep 0.5
    done
}
# SECONDS: until no group that wrote has been committed for 12 s (the
# txgs kstat, `nwritten` above 0), for up to SECONDS: the idle pool the
# assist's course needs. ZFS 2.4 commits groups that write nothing (no
# uberblock, no cut) every few seconds even on an idle pool; those are
# not counted.
pidle() {
    local t0=$SECONDS since=$SECONDS last="" now
    while :; do
        now=$(awk '$3 == "C" && $1 ~ /^[0-9]+$/ && $6 + 0 > 0 && $1 + 0 > t { t = $1 + 0 } END { print t }' \
            "/proc/spl/kstat/zfs/$POOL/txgs")
        [ -n "$now" ] || rig_error "no group that wrote in $POOL's txgs kstat"
        [ "$now" = "$last" ] || { last=$now; since=$SECONDS; }
        [ $((SECONDS - since)) -lt 12 ] || { log "$NAME: the pool idle at group $last"; return 0; }
        [ $((SECONDS - t0)) -lt "$1" ] || rig_error "the pool wrote a group within every 12 s for $1 s (now $last)"
        sleep 1
    done
}
# LABEL T SECONDS [sync]: how T stands, asked until it no longer pends
# (`pending after N s` when it still does); with sync, 4 KiB written and
# the pool synced between two looks, so that the pool cuts.
pwait() {
    local t0=$SECONDS out rc
    while :; do
        rc=0
        out=$(pagent ask progress "$2" 2>> "$RDIR/agent.err") || rc=$?
        [ "$rc" -le 1 ] || rig_error "the agent's look at $2 ended $rc: $(tail -n 2 "$RDIR/agent.err")"
        [ "$out" = pending ] || break
        [ $((SECONDS - t0)) -lt "$3" ] || { out="pending after $3 s"; break; }
        if [ "${4:-}" = sync ]; then
            dd if=/dev/urandom of="$MNT/publish-nudge" bs=4K count=1 status=none
            z 60 zpool sync "$POOL"
        fi
        sleep 1
    done
    pend "$1" "$out"
}
# LABEL T SECONDS [record]: T asked anew after a kill (panew, LABEL-anew)
# and waited for (pwait with sync, LABEL-end). A kill between an uberblock
# and its flush makes the next instance take that uberblock for a
# rewind's, and mark the first cut it counts: a T asked anew before that
# cut ends `refused rewound` once, by the kill's timing alone. T is then
# asked anew once more, as the agent's AskAnew does, and the first
# try's end goes to LABEL-marked (`none` where there was none). The marks
# after a kill are one, so a second refusal is LABEL-end's.
pland() {
    local ENDS=$RDIR/ends-try.tsv try end marked=none
    for try in 1 2; do
        : > "$ENDS"
        panew "$1-anew" "$2" "${4:-}"
        end=$(tail -n 1 "$ENDS" | cut -f 2-)
        if [[ $end == accepted* ]]; then
            pwait "$1-end" "$2" "$3" sync
            end=$(tail -n 1 "$ENDS" | cut -f 2-)
        else
            pend "$1-end" "$end"
        fi
        [[ $try = 1 && $end == "refused rewound"* ]] || break
        marked=$end
        log "$NAME: $2 asked anew ended $end: a cut marked since the kill; asked anew once more"
    done
    ENDS="" pend "$1-marked" "$marked"
    cat "$ENDS" >> "$RDIR/ends.tsv"
}
# LABEL BYTES: BYTES (printf %b) sent as they are to the socket.
# LABEL DATA [GREETING_OUT]: a raw request (publish_agent.py raw), DATA
# with printf's escapes; with GREETING_OUT, the greeting the daemon
# answered with is kept there.
praw() {
    local out rc=0
    out=$(printf '%b' "$2" | python3 -I "$HERE/publish_agent.py" raw "$RUN" "$RDIR/agent.tsv" "$1" ${3:+"$3"} \
        2>> "$RDIR/agent.err") || rc=$?
    [ "$rc" -le 1 ] || rig_error "the raw request $1 ended $rc: $(tail -n 2 "$RDIR/agent.err")"
    pend "$1" "$out"
}

# pplain (P1): publishes on a pool going on as it is. t1 plainly, then
# asked again (asking twice is asking once: done on the same commit),
# then asked with another manifest (accepted with no I/O, then refused
# `taken` by the lookup). t2 asked twice before the first look. t3 of
# another attachment and of another cut state: refused, and never there.
# `look` (M2.6a) reads snap/t1's row as node B reads it, and finds no
# snap/t5 (expired) and no snap/t3 (never asked validly): `absent`.
# t4 asked with G 20 above its snapshot's createtxg, so that cuts counted
# after C fall below G and must be passed over (the lead's addition: a
# cut below G is never what snap/t names). t5 can never be carried and
# expires in 5 s. t7 likewise pends; asked with other parameters it is
# refused `asked`; withdrawn; then asked anew with its snapshot's G, and
# published.
rec_pplain() {
    local zero
    zero=$(printf '0%.0s' $(seq 1 32))
    create_pool
    load 2
    pflow t1 t1 --limit-s 300
    pagain t1-again t1 "$(preq t1 2)"
    pwait t1-again-end t1 120
    pask t1-look look t1
    { cat "$RDIR/manifest-t1"; printf '%064d  another\n' 0; } > "$RDIR/manifest-t1-other"
    pask t1-other publish t1 "$(preq t1 3)" "$(preq t1 4)" "$(preq t1 5)" "$(preq t1 2)" "$RDIR/manifest-t1-other"
    pwait t1-other-end t1 120
    pflow t2 t2 --twice --limit-s 300
    pask att publish t3 "$zero" "$(preq t1 4)" "$(preq t1 5)" "$(preq t1 2)" "$RDIR/manifest-t1"
    pask state publish t3 "$(preq t1 3)" "$zero" "$(preq t1 5)" "$(preq t1 2)" "$RDIR/manifest-t1"
    pflow t4 t4 --group-plus 20 --sync --limit-s 600
    pflow t5 t5 --group-plus 1000000 --expiry-s 5 --limit-s 120
    pask t5-look look t5
    pask t3-look look t3
    pflow t7 t7 --group-plus 1000000 --expiry-s 900 --limit-s 3
    pask t7-other publish t7 "$(preq t7 3)" "$(preq t7 4)" "$(preq t7 5)" "$(preq t7 7)" "$(preq t7 6)"
    pask t7-withdraw withdraw t7
    pagain t7-again t7 "$(preq t7 7)" record
    pwait t7-end t7 300 sync
    load 1
    export_pool
}

# prewind (P2): object storage down (CUT_S3_DOWN) while the pool goes
# on, then an import at a group eight back (zpool import -T), which
# abandons the newer history. After the rewind no cut opens as itself
# until the pool's groups pass the abandoned ones: the abandoned
# uberblocks rank above the new history's in the labels' rings. With the
# store still down, the agent takes r1 and asks, and syncs nothing: the
# snapshot's and the hold's own syncs are cuts counted after C, of group
# G or later, that open only as a rewind. Rule (R) marks each of them (a
# group not above the highest the daemon has seen), so r1 is answered
# `refused rewound` (M2.6a): the course pins it. Then the store comes
# back (CUT_S3_UP), and the uploader commits the newest cut it holds, one
# of those. The rig waits until node B's row names a cut counted after
# r1's first C of group G or later, with nothing else written
# (DIR/rewind-row.txt: the check's premise that a cut that opens only as
# a rewind, counted after that C, was committed after the ask, the review
# of #139, B2). Under rule (R) r1 is refused before that commit, and no
# publish can wait across a cut that opens only as a rewind (the mark
# ends it), so the course no longer tests "opens as itself" with a
# publish waiting: it pins rule (R) at the ask and the way out past the
# top. "Opens as itself" rests on the unit tests of skyzfs-upload's
# publish and on the cut rig, which judges each cut's opening against
# the kernel (#140's review, N1). Only then does it write and sync a
# group at a time until the daemon's newest cut opens as itself
# (past_top), and asks r1 anew
# with a count read then (the agent's AskAnew), which must be published
# by a later cut of the present history that opens as itself. The lease
# is 900 s, so the outage does not take it away. The status with the
# store down goes to DIR/rewind-status.txt. A `look` at r1 with the store
# down is answered `refused store` or `refused no-answer`, never `absent`
# (M2.6a).
rec_prewind() {
    local groups t _i out top
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || rig_error "prewind needs CUT_S3_DOWN and CUT_S3_UP"
    create_pool
    load 3
    touch "$WORK/watch.pause"
    S3_IS_DOWN=1
    bash -c "$S3_DOWN" > "$RDIR/s3-down.log" 2>&1 || rig_error "CUT_S3_DOWN failed: $(tail -n 2 "$RDIR/s3-down.log")"
    load 3
    mapfile -t groups < <(committed)
    # Eight groups back, so that the abandoned history's groups reach past
    # those the import and the snapshot sync (the check's premise).
    [ "${#groups[@]}" -ge 10 ] || rig_error "only ${#groups[@]} groups committed before the rewind"
    t=${groups[$(( ${#groups[@]} - 8 ))]}
    echo "$t" > "$RDIR/rewind-txg"
    export_pool
    # The abandoned history's top: the group of the daemon's newest cut,
    # the export's own among them (DIR/rewind-top.txt, the check's
    # pin_r1_above_top).
    out=$(pagent ask cuts 2>> "$RDIR/agent.err") || rig_error "the agent's cuts before the rewind ended $?: $out"
    top=$(sed -n 's/.* group=\([0-9]*\) .*/\1/p' <<< "$out")
    [ -n "$top" ] || rig_error "a cuts answer with no group before the rewind: $out"
    echo "$top" > "$RDIR/rewind-top.txt"
    log "prewind: importing at group $t of ${groups[-1]}, object storage down"
    import_pool -T "$t"
    ustatus rewind-status.txt
    pflow r1 r1 --limit-s 300
    pask r1-look look r1
    bash -c "$S3_UP" > "$RDIR/s3-up.log" 2>&1 || rig_error "CUT_S3_UP failed: $(tail -n 2 "$RDIR/s3-up.log")"
    S3_IS_DOWN=""
    for _i in $(seq 1 60); do nodeb row > /dev/null 2>&1 && break; sleep 1; done
    row_past rewind-row.txt "$(preq r1 5)" "$(preq r1 2)" 180 || true
    rm -f "$WORK/watch.pause"
    past_top 600
    panew r1-anew r1 record
    pwait r1-end r1 900 sync
    load 1
    export_pool
}

# prewindf: a rewind import while a publish waits for its cut (the
# lead's addition to M2.6a's rig; design §5.2). f1 is asked with G far
# above its snapshot's, so that it pends. The pool is exported, every
# copy of the newest group's root block is zeroed (zero_newest_root, as
# rewindf), and the pool is imported again (import_rewind_f: -F, which
# the labels' config of the damaged group refuses here, then -FX, as
# rewindf). The first group the import writes is the damaged group's
# number again, with another root block: not above the highest the
# daemon saw before the export. Rule (R) marks that cut, and the mark
# ends f1, waiting with a count below it: its progress must read
# `refused rewound`. That is all the course pins (#141's review, D-c):
# with G far above, no daemon that honours G could publish f1 in either
# history. The check's premise is the ground in the cut lines alone,
# counted before f1's expiry (900 s); the end is a pin. Once ended, f1
# must read `absent` to `look`.
rec_prewindf() {
    create_pool
    load 3
    pflow f1 f1 --group-plus 1000000 --expiry-s 900 --limit-s 3
    export_pool
    zero_newest_root
    import_rewind_f
    pwait f1-end f1 300 sync
    pask f1-look look f1
    load 1
    export_pool
}

# prewindc: prewindf's control (#141's review, S1). The same course with
# nothing zeroed and a plain import: its first group is above every
# group before the export, so rule (R) marks no cut, and c1 must still
# wait after a minute of syncs (`pending after 60 s`). A daemon that
# ended every waiting publish at an import, whatever its groups, would
# pass prewindf and fail here. c1 is then withdrawn, and must read
# `absent` to `look`. The check's premise: cuts counted after c1's C
# once the import returned, and none of them a ground of (R).
rec_prewindc() {
    create_pool
    load 3
    pflow c1 c1 --group-plus 1000000 --expiry-s 900 --limit-s 3
    export_pool
    import_pool
    pwait c1-end c1 60 sync
    pask c1-withdraw withdraw c1
    pask c1-look look c1
    load 1
    export_pool
}

# ptrim (M4.T0; docs/skyzfs-m4-discard-plan.md, "A rewind makes the next
# cut whole", and its item 4 under Rigs): a trim, then a `zpool import
# -T` back to a group before it, then a publish that node B imports from
# the bucket. The rewound pool needs blocks that were trimmed: a discard
# changes nothing in the store (R6), so their content is still on the
# volume, and the first cut after the rewind must be whole and carry it
# (M4.2). The pool has autotrim=on and a trim batch of one group, and
# each phase syncs the pool until the daemon counts the files' blocks
# discarded (ptrim_free), while the groups that write leave T's
# uberblock in the labels' rings (32 at ashift 12), so that -T can go
# back to it. No sweep: sweeps are opt-in (`serve --sweep`, #313), and
# this course does not exercise them. Two phases, each on its own setup:
#
# - a (ptrim_hole): files A written (marks a-begin and a-end around them
#   and their sync; their group, the rewind's T, in DIR/a-txg), deleted
#   (a-freed), trimmed (a-trimmed), autotrim off and the discards at rest
#   (ptrim_rest), and node B's row read until it names a cut counted
#   after the trim (DIR/a-holed-row.txt): the trim's holes committed
#   before the rewind (the check's premise_q1_hole_committed). The pool
#   imported at T has autotrim on again: T is from before it went off.
#   Then the status (DIR/a-status.txt), the export, the abandoned top
#   (DIR/a-top.txt, as prewind's), the mark a-rewind, `-T`, a group at a
#   time up to the top (ptrim_climb) and past it (past_top, with the
#   count above the rewind mark), and q1 published
#   with a sync at each look; the status
#   once uploaded_whole has passed a-status's (DIR/a-after-status.txt).
#   `rewind-not-whole` is caught here: the holes stay in the chain.
# - b (ptrim_stall): object storage down (mark b-down; the status a
#   second later in DIR/b-down-status.txt), files B written, deleted and
#   trimmed as A were, one more group synced so that a cut holds the
#   trim's discards, the status (DIR/b-status.txt), the export, `-T`
#   and the way up to the abandoned top with the store still down
#   (DIR/b-rewound-status.txt: nothing was committed since b-down, so the
#   discards were never let go, the check's
#   premise_q2_held_through_the_rewind), then the store back (mark b-up)
#   and q2 published as q1. `rewind-keeps-d` is caught here: the whole cut
#   keeps the discards as holes.
#
# ptrim runs both phases on the daemon as built; ptrimnw runs a with
# `serve --plant rewind-not-whole`, ptrimkd runs b with `--plant
# rewind-keeps-d`, each its own setup and serve (the plan's controls):
# node B must fail them, and the check's table TRIM_CONTROLS says which
# of its lines each must change. The groups that write are kept out of
# T's uberblock slot (ptrim_clear); before each export one that wrote
# there all the same is the rig's error (ptrim_ring), and after it the
# labels are read for the check's premise that -T loads T.
PTRIM_MB=8
# PHASE MAX: the pool synced with nothing to write until its open group
# is 1 to MAX past PHASE's T, modulo 32, so that the groups that write
# next are not at T + 32k, where T's uberblock is overwritten
# (ptrim_ring). Such a sync takes three groups that write nothing, and so
# no uberblock (run 51277771319's kstat, groups 28 and 29). MAX 28
# leaves room for one write, MAX 8 for an export, whose last group was 16
# after the last that wrote in all 11 phases of runs 51231539479 and
# 51277771319. A loop of writes calls it before each.
ptrim_clear() {
    local t n="" _k
    t=$(cat "$RDIR/$1-txg")
    for _k in $(seq 1 16); do
        n=$(group_open)
        [[ $n =~ ^[0-9]+$ ]] || rig_error "no group in the pool's txgs kstat (T $t)"
        [ $(((n - t) % 32)) -ge 1 ] && [ $(((n - t) % 32)) -le "$2" ] && return 0
        z 60 zpool sync "$POOL"
    done
    rig_error "the open group $n is not 1 to $2 past group $t modulo 32 after 16 syncs of an idle pool"
}
# PHASE: PTRIM_MB files of 1 MiB, PHASE-1 and on, between the marks
# PHASE-begin and PHASE-end, synced; the newest group that wrote, which
# holds them, in DIR/PHASE-txg.
ptrim_write() {
    local t
    mark "$1-begin"
    # shellcheck disable=SC2046  # one name a word
    rfiles "$MNT" $(seq -f "$1-%g" 1 "$PTRIM_MB")
    z 60 zpool sync "$POOL"
    mark "$1-end"
    t=$(groups_written | tail -n 1)
    [[ $t =~ ^[0-9]+$ ]] || rig_error "no group that wrote once $1's files were synced"
    echo "$t" > "$RDIR/$1-txg"
}
# PHASE: PHASE's files deleted (the mark PHASE-freed before; the status
# before it in DIR/PHASE-free-status.txt), then nudges until the daemon's
# discard_blocks has grown by the files' blocks (PTRIM_MB MiB): the frees
# left ZFS's defer (two groups) and autotrim discarded them. At most
# PTRIM_NUDGES nudges, else the rig's error. The nudges taken in
# DIR/PHASE-trim-nudges.txt, the last status in DIR/PHASE-trim-status.txt,
# and the mark PHASE-trimmed. No manual trim (`zpool trim`): it trims the
# whole free space and persists its progress in a group a metaslab, about
# 25 groups on a 512 MiB pool, which pushes T out of the labels' rings
# (run 49938682463).
#
# Autotrim, with its batch of one group, walks the pool's 16 metaslabs in
# order, resuming where it stopped, and after each that had frees to trim
# it waits for PTRIM_KICKS groups to sync, whether they wrote or not
# (vdev_autotrim_thread: TXG_CONCURRENT_STATES + TXG_DEFER_SIZE kicks, one
# from each spa_sync). A sync takes about three groups, so with one sync a
# nudge a metaslab took up to two nudges and the walk about 27, not the 16
# this bound was once drawn from: in run 51277771319 phase b's files were
# in the metaslab the walk had just left, and their discards came with the
# export's first group, after the 20th nudge. A nudge is therefore 4 KiB
# written and synced, then PTRIM_KICKS - 1 syncs of the idle pool, a tenth
# of a second apart so that the thread is waiting again at each: at least a
# metaslab a nudge. The whole walk is then at most 17 nudges, one of them
# for the wait at its end, and the frees leave the defer within the first.
PTRIM_NUDGES=20
PTRIM_KICKS=5
ptrim_free() {
    local k _i d0 d="" want
    ustatus "$1-free-status.txt"
    d0=$(skey "$1-free-status.txt" discard_blocks)
    [[ $d0 =~ ^[0-9]+$ ]] || rig_error "no discard_blocks in $1-free-status.txt"
    want=$((d0 + PTRIM_MB * 256))
    mark "$1-freed"
    rm -f "$MNT/$1"-*
    for k in $(seq 1 "$PTRIM_NUDGES"); do
        ptrim_clear "$1" 28
        dd if=/dev/urandom of="$MNT/ptrim-nudge" bs=4K count=1 status=none
        z 60 zpool sync "$POOL"
        for _i in $(seq 2 "$PTRIM_KICKS"); do
            sleep 0.1
            z 60 zpool sync "$POOL"
        done
        sleep 0.5
        ustatus "$1-trim-status.txt"
        d=$(skey "$1-trim-status.txt" discard_blocks)
        [[ $d =~ ^[0-9]+$ ]] && [ "$d" -ge "$want" ] && break
    done
    echo "$k" > "$RDIR/$1-trim-nudges.txt"
    [[ $d =~ ^[0-9]+$ ]] && [ "$d" -ge "$want" ] \
        || rig_error "discard_blocks ${d:-none}, not ${want} ($d0 and $1's $((PTRIM_MB * 256)) blocks), $PTRIM_NUDGES nudges after $1's files were deleted: autotrim did not discard them"
    mark "$1-trimmed"
}
# PHASE: autotrim off, and the status until its discard_ops reads the same
# twice half a second apart (DIR/PHASE-rest-status.txt), at most 20 looks,
# else the rig's error. With the property off the thread issues no range
# (vdev_autotrim_should_stop) and gets no kick (spa_sync), so no discard
# comes after this. Each group frees metadata, blocks written while the
# files were among it, and autotrim went on discarding it: in run
# 51231539479 nine such blocks of the case were discarded 0.2 ms after the
# cut node B's row was awaited to, which moved the trim's cut to the
# export's.
ptrim_rest() {
    local v="" was="" _k
    ptrim_clear "$1" 28
    z 60 zpool set autotrim=off "$POOL"
    for _k in $(seq 1 20); do
        ustatus "$1-rest-status.txt"
        v=$(skey "$1-rest-status.txt" discard_ops)
        [[ $v =~ ^[0-9]+$ ]] && [ "$v" = "$was" ] && return 0
        was=$v
        sleep 0.5
    done
    rig_error "discard_ops ${v:-none} in $1-rest-status.txt, not the same at two looks in 20 with autotrim off: discards still come"
}
# PHASE: the groups that wrote after PHASE's T, counted in
# DIR/PHASE-groups-after.txt; one at T + 32k is the rig's error. A
# label's uberblock ring has 32 slots at ashift 12 (128 KiB of 4 KiB),
# and a group's uberblock goes to the slot of its txg mod 32
# (vdev_uberblock_sync; no slot is kept for MMP on a pool without
# multihost), so T's is overwritten by the first group that writes at
# T + 32k, however few wrote before it; a group that wrote nothing
# writes no uberblock (vdev_config_sync returns early). The export after
# this can still write one: the check's premise_T_imported_at_t reads
# the labels (DIR/PHASE-labels.txt).
ptrim_ring() {
    local t n hit
    t=$(cat "$RDIR/$1-txg")
    n=$(groups_written | awk -v t="$t" '$1 > t { n++ } END { print n + 0 }')
    echo "$n" > "$RDIR/$1-groups-after.txt"
    hit=$(groups_written | awk -v t="$t" '$1 > t && ($1 - t) % 32 == 0 { printf "%s%s", s, $1; s = " " }')
    [ -z "$hit" ] || rig_error "groups that wrote into the slot of group $t's uberblock (txg mod 32): $hit: -T $t would load an older one"
}
# PHASE: the export, the labels' uberblocks (zdb -lu, in
# DIR/PHASE-labels.txt), the abandoned history's top from `cuts`
# (DIR/PHASE-top.txt), the mark PHASE-rewind, and the import at T.
ptrim_rewind() {
    local t out top
    t=$(cat "$RDIR/$1-txg")
    export_pool
    # The labels' uberblocks, for the check's premise that -T loads T.
    z 60 zdb -lu "$DEV" > "$RDIR/$1-labels.txt"
    out=$(pagent ask cuts 2>> "$RDIR/agent.err") || rig_error "the agent's cuts before $1's rewind ended $?: $out"
    top=$(sed -n 's/.* group=\([0-9]*\) .*/\1/p' <<< "$out")
    [ -n "$top" ] || rig_error "a cuts answer with no group before $1's rewind: $out"
    echo "$top" > "$RDIR/$1-top.txt"
    mark "$1-rewind"
    log "$NAME: importing at group $t, below the top $top"
    import_pool -T "$t"
}
# PHASE: the rewound pool up to the abandoned top (DIR/PHASE-top.txt) in
# groups that follow each other, each with a write: `zfs set` writes the
# open group and waits for that one, where a write and `zpool sync` go
# three groups on. A new history that passes over an abandoned group's
# number cannot be told from an import back to that history, and its cut
# there is whole again (design §5.2). The course is about the rewind's own
# whole cut: a second one, of the image's content, mends whatever the
# first left out, and hid the plant rewind-keeps-d (run 51878011270: cuts
# 13 to 25 held 2083 holes of 2083 blocks, 57 passed over 55, and the next
# cut committed had none). The check reads that none was passed over
# (premise_T_no_group_passed_over).
ptrim_climb() {
    local top n _k
    top=$(cat "$RDIR/$1-top.txt")
    for _k in $(seq 1 200); do
        n=$(groups_written | tail -n 1)
        [ "${n:-0}" -lt "$top" ] || return 0
        z 60 zfs set "skz:climb=$_k" "$POOL"
    done
    # What the last of them left.
    n=$(groups_written | tail -n 1)
    [ "${n:-0}" -lt "$top" ] || return 0
    rig_error "the pool is at group ${n:-none} after 200 groups, below the abandoned top $top"
}
# PHASE T: past the abandoned top, T published with a sync at each look;
# then the status until uploaded_whole has passed PHASE-status.txt's,
# for up to 30 s, in DIR/PHASE-after-status.txt (the check judges it).
ptrim_publish() {
    local w
    ptrim_climb "$1"
    past_top 600 above
    pflow "$2" "$2" --sync --limit-s 900
    w=$(skey "$1-status.txt" uploaded_whole)
    [[ $w =~ ^[0-9]+$ ]] || rig_error "no uploaded_whole in $1-status.txt"
    status_until "$1-after-status.txt" uploaded_whole $((w + 1)) 30 || true
}
# BACK, where given: what pback does once a's files are there, before they
# are deleted; it leaves the group that the rewind goes back to in
# DIR/a-txg.
ptrim_hole() {
    local out c was now
    ptrim_write a
    [ -z "${1:-}" ] || "$1"
    ptrim_free a
    ptrim_rest a
    ptrim_clear a 8
    out=$(pagent ask cuts 2>> "$RDIR/agent.err") || rig_error "the agent's cuts after a's trim ended $?: $out"
    c=$(sed -n 's/.* count=\([0-9]*\) .*/\1/p' <<< "$out")
    [ -n "$c" ] || rig_error "a cuts answer with no count after a's trim: $out"
    # The check's premise_q1_hole_committed wants the row at or after the
    # trim's cut, the first counted after the last of the case's first
    # discards, and a discard can land after the ask: in run 50150417168
    # the ask counted 9, cut 10 was counted 0.3 ms before the last
    # discard and the trim's cut was 11. A row past C alone named 10.
    # Since ptrim_rest none should; that none did is read below.
    # The row is awaited past C + 1; one not there in 180 s is the rig's
    # error, the premise named, and not left to the check.
    row_past a-holed-row.txt $((c + 1)) 0 180 nudge a \
        || rig_error "premise_q1_hole_committed: node B's row did not pass cut $((c + 1)) (the count at the ask after a's trim, $c, and one) in 180 s: $ROW_SAID"
    ptrim_clear a 8
    ptrim_ring a
    ustatus a-status.txt
    was=$(skey a-rest-status.txt discard_ops)
    now=$(skey a-status.txt discard_ops)
    [[ $now =~ ^[0-9]+$ ]] && [ "$now" = "$was" ] \
        || rig_error "premise_q1_hole_committed: discard_ops ${now:-none} at the export and ${was:-none} before the ask: a discard after the cut node B's row was awaited to, with autotrim off"
    ptrim_rewind a
    ptrim_publish a q1
}
ptrim_stall() {
    local _i
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || rig_error "$NAME needs CUT_S3_DOWN and CUT_S3_UP"
    touch "$WORK/watch.pause"
    S3_IS_DOWN=1
    bash -c "$S3_DOWN" > "$RDIR/s3-down.log" 2>&1 || rig_error "CUT_S3_DOWN failed: $(tail -n 2 "$RDIR/s3-down.log")"
    mark b-down
    # The daemon writes its status at most every 100 ms: a commit that
    # landed before the stop shows by then.
    sleep 1
    ustatus b-down-status.txt
    ptrim_write b
    ptrim_free b
    ptrim_clear b 28
    dd if=/dev/urandom of="$MNT/ptrim-nudge" bs=4K count=1 status=none
    z 60 zpool sync "$POOL"
    ptrim_clear b 8
    ptrim_ring b
    ustatus b-status.txt
    ptrim_rewind b
    # Up to the abandoned top before the store is back: a cut that passes
    # over an abandoned group is whole again, and once the rewind's own
    # whole cut is committed and let go, the daemon has let go of the
    # discards it held too, so such a cut would mend what that one left
    # out. With nothing committed until no group is left to pass over, the
    # discards stay held through every such cut.
    ptrim_climb b
    ustatus b-rewound-status.txt
    mark b-up
    bash -c "$S3_UP" > "$RDIR/s3-up.log" 2>&1 || rig_error "CUT_S3_UP failed: $(tail -n 2 "$RDIR/s3-up.log")"
    S3_IS_DOWN=""
    for _i in $(seq 1 60); do nodeb row > /dev/null 2>&1 && break; sleep 1; done
    rm -f "$WORK/watch.pause"
    ptrim_publish b q2
}
rec_ptrim() {
    zfs_tune zfs_trim_txg_batch 1
    create_pool -o autotrim=on
    ptrim_hole
    ptrim_stall
    export_pool
    zfs_untune
}
rec_ptrimnw() {
    zfs_tune zfs_trim_txg_batch 1
    create_pool -o autotrim=on
    ptrim_hole
    export_pool
    zfs_untune
}
rec_ptrimkd() {
    zfs_tune zfs_trim_txg_batch 1
    create_pool -o autotrim=on
    ptrim_stall
    export_pool
    zfs_untune
}

# plist and pback (design §5.2, "An import that goes back is known by what
# it reads"): the pool taken back by one group, which the groups' numbers
# do not show: the first group that the import writes is above every group
# before it. Both begin alike (back_rewind): a publish waits, asked with G
# far above its snapshot's, so that no cut can carry it; three `zfs set`,
# each a group, so that the two newest groups follow each other; `zpool
# export -F`, which writes no state of its own over the labels; the labels
# read (DIR/back-labels.txt), whose highest group N goes to
# DIR/back-top.txt; and `zpool import -T N-1` (the mark back-rewind). No
# sync follows: the import's own first cut must end the publish `refused
# rewound`, and the daemon must say in its status that an import read an
# older state's root (cut_back_older, DIR/back-status.txt before and
# DIR/back-after-status.txt after).
#
# - plist: `zpool import` with no name just before (DIR/back-list.txt): it
#   reads the rings and the newest root and writes nothing, and must not
#   hide the import that follows. Then l2 is published by the pool as
#   rewound, and node B imports it.
# - pback: files A are written before (ptrim_write) and deleted and
#   trimmed in the history that begins at N-1, their holes committed
#   (ptrim_hole, ptrim's phase a), and the pool goes
#   back once more, `zpool export -F` and `zpool import -T N`. Group N
#   reaches A's blocks, so q1, published from it, must have them. The
#   import back writes N+2, N+4 and N+6, the last after it has returned,
#   and passes over N+5, which the import at N-1 wrote: the check
#   (passed_over) reads from rows.tsv that nothing of the rewound history
#   was committed by then.
#
# plistnc and pbacknc are their controls, each its own setup and serve
# with `--plant no-import-check`: the publish waits on and nothing is
# counted. pbacknc's return is a rewind by the numbers too, since a trim
# takes more groups than the one that the numbers do not show, so there
# node B finds A's blocks with the check off as well.
back_rewind() {
    local k top
    for k in 1 2 3; do z 60 zfs set "skz:back=$k" "$POOL"; done
    EXPORT_FLAGS=(-F)
    export_pool
    z 60 zdb -lu "$DEV" > "$RDIR/back-labels.txt"
    top=$(sed -n 's/^[[:space:]]*txg = \([0-9][0-9]*\)[[:space:]]*$/\1/p' "$RDIR/back-labels.txt" | sort -n | tail -n 1)
    [[ $top =~ ^[0-9]+$ ]] || rig_error "no uberblock in the labels after the export: $(tail -n 1 "$RDIR/back-labels.txt")"
    grep -qE "^[[:space:]]*txg = $((top - 1))[[:space:]]*\$" "$RDIR/back-labels.txt" \
        || rig_error "no uberblock of group $((top - 1)) in the labels, the one before the newest, $top: the course goes back by one group"
    echo "$top" > "$RDIR/back-top.txt"
    ustatus back-status.txt
    if [ "${1:-}" = list ]; then
        z 120 zpool import -d "$DEV" > "$RDIR/back-list.txt"
    fi
    mark back-rewind
    log "$NAME: importing at group $((top - 1)), one before the newest"
    import_pool -T $((top - 1))
}
rec_plist() {
    local w
    create_pool
    load 2
    pflow l1 l1 --group-plus 1000000 --expiry-s 900 --limit-s 3
    back_rewind list
    EXPORT_FLAGS=()
    pwait l1-end l1 60
    pflow l2 l2 --sync --limit-s 300
    w=$(skey back-status.txt uploaded_whole)
    [[ $w =~ ^[0-9]+$ ]] || rig_error "no uploaded_whole in back-status.txt"
    status_until back-after-status.txt uploaded_whole $((w + 1)) 30 || true
    load 1
    export_pool
}
rec_plistnc() { rec_plist; }
# Between the files and their trim (ptrim_hole): the pool back by one
# group, and DIR/a-txg the group that this left, which the pool then goes
# back to.
pback_down() {
    back_rewind
    pwait w1-end w1 60
    ustatus back-after-status.txt
    cp "$RDIR/back-top.txt" "$RDIR/a-txg"
}
rec_pback() {
    zfs_tune zfs_trim_txg_batch 1
    create_pool -o autotrim=on
    # w1's snapshot before A's files: one that held them would keep their
    # blocks from the trim.
    pflow w1 w1 --group-plus 1000000 --expiry-s 900 --limit-s 3
    ptrim_hole pback_down
    EXPORT_FLAGS=()
    export_pool
    zfs_untune
}
rec_pbacknc() { rec_pback; }

# pkill (P3): tw pends with G 30 above its snapshot's and is withdrawn.
# Then the instance that knew it is synced, a group at a time, until
# node B's row names a cut counted after tw's C of tw's G or later
# (DIR/tw-row.txt): a commit that would have made tw, had the withdrawal
# left it queued (the review of #139, B3); its status then goes to
# DIR/tw-status.txt, and `look tw` must read `absent`. Then tk pends
# likewise and is not withdrawn, and
# the daemon is killed (kill -9). The next instance takes over and knows
# neither (pending publishes are in memory). tk asked again as it was
# asked is refused `rewound`: the instance's count at its start is a
# rewind mark (rule (R), M2.6a), and cuts were counted after tk's C.
# Asked anew with a count read then, tk is published, at the second time
# of asking where the kill left an uberblock with no flush (pland). tw, never asked
# again, must read withdrawn or unknown, and never be there (the lead's
# addition: a kill after the withdrawal was answered and before the
# publish could land).
rec_pkill() {
    create_pool
    load 1
    pflow tw tw --group-plus 30 --expiry-s 900 --limit-s 3
    pask tw-withdraw withdraw tw
    row_past tw-row.txt "$(preq tw 5)" "$(preq tw 2)" 300 nudge || true
    ustatus tw-status.txt
    pask tw-look look tw
    pflow tk tk --group-plus 30 --expiry-s 900 --limit-s 3
    kill_serve
    serve_start 2
    pask tw-after progress tw
    pask tk-after progress tk
    pagain tk-again tk "$(preq tk 2)"
    pland tk tk 600 record
    pask tw-last progress tw
    load 1
    export_pool
}

# pkillman, pkillpub (P3): the daemon kills itself inside its first
# publish (--kill-at-upload): manifest:1 after the snapshot's framed
# manifest landed and before the transaction that makes snap/T,
# publish:1 once that transaction landed and before the uploader knew.
# Node B reads snap/T between the kill and the take-over
# (DIR/T-between.txt). The next instance does not know T. Asked again as
# it was asked, T is refused `rewound` (the instance's count at its start
# is a rewind mark, rule (R), M2.6a). Asked anew with a count read then
# (pland):
# m1 (manifest:1) is made and done; p1 (publish:1) is accepted, then
# refused `taken` by the lookup, since the row that landed names a cut
# counted before the new count; `look p1` then reads that row on the
# commit snap/p1 names, as the agent's look does (N1 of #140's review).
rec_pkillat() {
    local t=$1 fpid _i
    create_pool
    load 1
    ( rc=0
      out=$(timeout 1200 python3 -I "$HERE/publish_agent.py" flow "$SKYZFSD" "$VOL" "$RUN" "$RDIR/agent.tsv" \
          "$POOL" "$t" --sync --limit-s 600 2>> "$RDIR/agent.err") || rc=$?
      pend "$t" "${out:-none (exit $rc)}" ) &
    fpid=$!
    for _i in $(seq 1 2400); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
    kill -0 "$SERVE_PID" 2>/dev/null && rig_error "the daemon had not killed itself in its first publish 600 s on"
    serve_end 5 || rig_error "the daemon's pid went away and serve_end did not see it end"
    printf 'killed_rc\t%s\n' "$SERVE_RC" > "$RDIR/kill.tsv"
    nodeb snap-row --snapshot "$t" > "$RDIR/$t-between.txt" 2> "$RDIR/$t-between.err" \
        || rig_error "node B snap-row failed: $(tail -n 2 "$RDIR/$t-between.err")"
    SERVE_ARGS=()
    serve_start 2
    for _i in $(seq 1 300); do kill -0 "$fpid" 2>/dev/null || break; sleep 1; done
    kill -0 "$fpid" 2>/dev/null && rig_error "the agent had not ended 300 s after the take-over"
    wait "$fpid" || true
    pask "$t-after" progress "$t"
    pagain "$t-again" "$t" "$(preq "$t" 2)"
    if [ "$t" = p1 ]; then
        pland "$t" "$t" 600
        pask "$t-look" look "$t"
    else
        pland "$t" "$t" 600 record
    fi
    load 1
    export_pool
}
rec_pkillman() { rec_pkillat m1; }
rec_pkillpub() { rec_pkillat p1; }

# LABEL: the commit LABEL's end in ends.tsv names (`done commit=H`), or
# 64 zeros where it names none, so that a course asks on and its pins,
# not the rig, say what was not published.
pcommit() {
    local h
    h=$(awk -F '\t' -v l="$1" '$1 == l { v = $2 } END { print v }' "$RDIR/ends.tsv" \
        | sed -n 's/^done commit=\([0-9a-f]\{64\}\)$/\1/p')
    echo "${h:-$(printf '0%.0s' $(seq 1 64))}"
}

# pretire (M2.7b-1): a published snapshot retired, as the monitor
# retires one it no longer keeps (`skyzfsd retire`). e1 and e2 are
# published; e1 asked to be retired with e2's commit is refused `other`,
# naming e1's own, and left as it was (a look reads its row, its
# progress `done`); retired with its own; then looked at (absent), its
# progress `unknown` and e2's still `done`, listed by node B (no
# snap/e1, snap/e2 still there: DIR/refs-after.txt), and retired again:
# `gone`, as is e9, never published. e3, asked with G far above, pends:
# its retire is refused `asked`, and it is withdrawn. e2 is then read by
# node B in full.
rec_pretire() {
    create_pool
    load 1
    pflow e1 e1 --sync --limit-s 300
    pflow e2 e2 --sync --limit-s 300
    pask e1-other retire e1 "$(pcommit e2)"
    pask e1-kept look e1
    pask e1-progress progress e1
    pask e1-retire retire e1 "$(pcommit e1)"
    pask e1-look look e1
    pask e1-progress-after progress e1
    pask e2-progress progress e2
    nodeb refs > "$RDIR/refs-after.txt" 2> "$RDIR/refs-after.err" \
        || rig_error "node B refs failed: $(tail -n 2 "$RDIR/refs-after.err")"
    pask e1-again retire e1 "$(pcommit e1)"
    pask e9 retire e9 "$(pcommit e1)"
    pflow e3 e3 --group-plus 1000000 --expiry-s 900 --limit-s 3
    pask e3-retire retire e3 "$(pcommit e1)"
    pask e3-withdraw withdraw e3
    load 1
    export_pool
}

# pkillret (M2.7b-1): the daemon kills itself inside its first retire
# (--kill-at-upload retire:1), once the transaction that deletes snap/k1
# and its row has landed and before the uploader knew it. The agent gets
# no answer. Node B reads snap/k1 before the retire (DIR/k1-before.txt:
# there, which shows that the read can see it) and between the kill and
# the take-over (DIR/k1-between.txt: gone). The next instance,
# asked the same retire, answers `gone`: a retire is asked again until
# it is answered, and one that landed is not an error.
rec_pkillret() {
    local h out rc=0 _i
    create_pool
    load 1
    pflow k1 k1 --sync --limit-s 300
    h=$(pcommit k1)
    nodeb snap-row --snapshot k1 > "$RDIR/k1-before.txt" 2> "$RDIR/k1-before.err" \
        || rig_error "node B snap-row failed: $(tail -n 2 "$RDIR/k1-before.err")"
    out=$(pagent ask retire k1 "$h" 2>> "$RDIR/agent.err") || rc=$?
    pend k1-retire "${out:-none (exit $rc)}"
    for _i in $(seq 1 1200); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
    kill -0 "$SERVE_PID" 2>/dev/null && rig_error "the daemon had not killed itself in its first retire 300 s on"
    serve_end 5 || rig_error "the daemon's pid went away and serve_end did not see it end"
    printf 'killed_rc\t%s\n' "$SERVE_RC" > "$RDIR/kill.tsv"
    nodeb snap-row --snapshot k1 > "$RDIR/k1-between.txt" 2> "$RDIR/k1-between.err" \
        || rig_error "node B snap-row failed: $(tail -n 2 "$RDIR/k1-between.err")"
    SERVE_ARGS=()
    serve_start 2
    pask k1-again retire k1 "$h"
    pask k1-look look k1
    load 1
    export_pool
}

# passist (M2.T5's stage 0; M2.6b2's `Zfs::assist`, #144): on an idle
# pool, a publish carried only by the groups the agent's assist writes:
# `zfs set skyzfs:assist=V` with a V not set before, then `zpool sync`
# (publish_agent.py --assist), at the pace the lead decided on #144:
# from 10 s after the acceptance three a second apart, then one every
# 10 s, with nothing written to the pool. a1 is asked with G five above its snapshot's, so
# that the groups of the snapshot and its hold do not carry it, and must
# be done on a cut of a group an assist wrote. a2 can never be carried
# (G far above): the assist goes on for 70 s, and the groups it
# wrote, the cuts the daemon counted and the uploads it made meanwhile
# are the pace's figures (the status before and after,
# DIR/a2-status-before.txt and a2-status-after.txt); then a2 is withdrawn
# and looked at. Each assist is a line of DIR/assist.tsv; the txgs kstat
# after a2 is DIR/a2-txgs.txt, from which the groups that wrote are
# counted.
rec_passist() {
    create_pool
    load 1
    pidle 120
    pflow a1 a1 --group-plus 5 --assist --limit-s 300
    pidle 120
    ustatus a2-status-before.txt
    pflow a2 a2 --group-plus 1000000 --expiry-s 900 --assist --limit-s 70
    ustatus a2-status-after.txt
    cat "/proc/spl/kstat/zfs/$POOL/txgs" > "$RDIR/a2-txgs.txt"
    pask a2-withdraw withdraw a2
    pask a2-look look a2
    export_pool
}

# pchannel (P4): the channel itself. First served while another holder
# has the lease (ulease_other, --serve-without-upload): `cuts` is refused
# `no-upload`. Then, served with the lease, requests that the daemon's
# commands would not send: another greeting (`version`), a key the
# request does not take (`malformed`), a name no publish can have
# (`name`), a `cuts` whose client hangs up before the daemon reads it
# (`hungup`, #187: a connection holds the channel with a greeting that
# never ends, the request queues behind it, is sent whole, and closes,
# then the holder closes; the daemon must drop it unanswered and count
# it in `control_hung_up`), a well-formed `cuts` (that the raw path
# works, and that the channel answers after the hang-up), and one from
# a peer of another user (`peer`: nobody, with the socket made 0666 and
# the directories above it searchable for the request, and put back).
# The status after them goes to DIR/channel-status.txt. The daemon's
# version (protocol 4 from M3.3, 3 from M2.7b, 2 before) is read from the
# greeting it answers the first with (DIR/channel-greeting.txt), and the
# others are sent in it: each is then one request, whichever the daemon
# speaks, and the status's counts are the same. A greeting that is none
# of these leaves them to offer 4 and fall back to the version the
# daemon names (`skyzfs-control ?`).
# LABEL BYTES: a request whose client hangs up before the daemon reads it
# (publish_agent.py hangup); its end, `hung up`.
phangup() {
    local out rc=0
    out=$(printf '%b' "$2" | python3 -I "$HERE/publish_agent.py" hangup "$RUN" "$RDIR/agent.tsv" "$1" \
        2>> "$RDIR/agent.err") || rc=$?
    [ "$rc" = 0 ] || rig_error "the hang-up $1 ended $rc: $(tail -n 2 "$RDIR/agent.err")"
    pend "$1" "$out"
}
ppeer() {
    local sock dir tmp out rc=0 m modes=()
    sock=$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import publish_agent as p; print(p.socket_path(sys.argv[2]))' \
        "$HERE" "$RUN") || rig_error "no socket under $RUN"
    dir=$(dirname "$sock")
    while [ "$dir" != / ]; do modes+=("$(stat -c %a "$dir") $dir"); chmod o+x "$dir"; dir=$(dirname "$dir"); done
    stat -c %a "$sock" > "$RDIR/socket-mode.txt"
    chmod 0666 "$sock"
    tmp=$(mktemp -d)
    cp "$HERE/publish_agent.py" "$tmp/"
    chmod 0755 "$tmp"; chmod 0644 "$tmp/publish_agent.py"; chown nobody "$tmp"
    out=$(printf '%s\ncuts\n' "$PCHANNEL_HELLO" | runuser -u nobody -- python3 -I "$tmp/publish_agent.py" raw "$sock" \
        "$tmp/agent.tsv" peer 2>> "$RDIR/agent.err") || rc=$?
    cat "$tmp/agent.tsv" >> "$RDIR/agent.tsv" 2>/dev/null || true
    rm -rf "${tmp:?}"
    chmod 0600 "$sock"
    for m in "${modes[@]}"; do chmod "${m%% *}" "${m#* }"; done
    [ "$rc" -le 1 ] || rig_error "nobody's request ended $rc: $(tail -n 2 "$RDIR/agent.err")"
    pend peer "$out"
}
# FILE: the greeting a daemon answered with, if it is one of a version
# the stand-in speaks (publish_agent.HELLOS), else `skyzfs-control ?`.
channel_hello() {
    local g
    g=$(head -n 1 "$1" 2>/dev/null) || g=
    case $g in
        'skyzfs-control 4' | 'skyzfs-control 3' | 'skyzfs-control 2') echo "$g" ;;
        *) echo 'skyzfs-control ?' ;;
    esac
}
PCHANNEL_HELLO='skyzfs-control ?'
rec_pchannel() {
    create_pool
    load 1
    pask nu cuts
    export_pool
    kill -TERM "$SERVE_PID" 2>/dev/null || true
    serve_end 60 || rig_error "skyzfsd serve did not end 60 s after SIGTERM"
    [ "$SERVE_RC" = 0 ] || rig_error "skyzfsd serve ended with $SERVE_RC on SIGTERM: $(tail -n 2 "$RDIR/serve.log")"
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$RDIR/detach-1.log" 2>&1 \
        || rig_error "skyzfsd detach failed: $(tail -n 2 "$RDIR/detach-1.log")"
    nodeb release --holder other-node > "$RDIR/other-release.txt" 2>&1 \
        || rig_error "node B could not let the lease go: $(tail -n 2 "$RDIR/other-release.txt")"
    SERVE_ARGS=()
    serve_start 2
    drain balance-start.txt idle 1
    import_pool
    praw version 'skyzfs-control 9\ncuts\n' "$RDIR/channel-greeting.txt"
    PCHANNEL_HELLO=$(channel_hello "$RDIR/channel-greeting.txt")
    praw malformed "$PCHANNEL_HELLO\ncuts extra=1\n"
    praw name "$PCHANNEL_HELLO\nprogress name=a/b\n"
    phangup hungup "$PCHANNEL_HELLO\ncuts\n"
    praw cuts "$PCHANNEL_HELLO\ncuts\n"
    ppeer
    # The peer is the last connection counted, and each post holds every
    # count so far: once it shows, the malformed ones do too.
    status_until channel-status.txt control_peer 1 10 || true
    load 1
    export_pool
}

rec_full() {
    local k
    create_pool
    dd if=/dev/urandom of="$MNT/big" bs=1M status=none 2>/dev/null || true
    z 60 zpool sync "$POOL"
    zfs list -H -o used,avail "$POOL" > "$RDIR/space.txt"
    for k in $(seq 1 12); do
        dd if=/dev/urandom of="$MNT/big" bs=1M count=4 seek=$(( (k * 37) % 200 )) conv=notrunc status=none 2>/dev/null || true
        z 60 zpool sync "$POOL"
    done
    zfs list -H -o used,avail "$POOL" >> "$RDIR/space.txt"
    export_pool
}

# busy (by name only; the answer to #220's S3): makes export_pool's
# retry run, which no other recording does on purpose. A fault handler
# of zinject (here 1 ms more on each I/O of the pool's device) makes the
# export ioctl refuse with "pool is busy" for as long as it is in place
# (spa_export_common: EBUSY while spa_inject_ref is not 0), as the pool's
# reference count did in run 47264183262. A zvol held open does not: on
# ZFS 2.4.1 the export waits until it is closed (run 47292557258). The
# holder clears its own handler (by the id zinject gave) after
# BUSY_HOLD_S seconds, inside EXPORT_WAITS' sum, so the export must
# succeed after at least one refusal. Its marks: busy-held once the
# handler is in place, busy-releasing just before the clear and
# busy-released once the clear has returned; an export between the last
# two is read as neither (the review of #226, S2). zinject is in the
# package zfs-test, which the workflow installs only when busy is asked
# for. The cut check judges pools of files and is not run: busy_check
# judges the course.
BUSY_HOLD_S=6
BUSY_PID=""
# The holder, run in the background: 3 when zinject did not add the
# handler, 5 when it did not say its id, 4 when the clear failed.
busy_hold() {
    local id
    lim 30 zinject -d "$DEV" -D 1:16 "$POOL" > "$RDIR/busy-inject.txt" 2>&1 || return 3
    # zinject's "Added handler N with the following properties:".
    id=$(sed -n 's/^Added handler \([0-9][0-9]*\) .*/\1/p' "$RDIR/busy-inject.txt" | head -n 1)
    [ -n "$id" ] || return 5
    date +%s.%N > "$RDIR/busy-held"
    sleep "$BUSY_HOLD_S"
    date +%s.%N > "$RDIR/busy-releasing"
    lim 30 zinject -c "$id" >> "$RDIR/busy-inject.txt" 2>&1 || return 4
    date +%s.%N > "$RDIR/busy-released"
}
rec_busy() {
    local k
    create_pool
    load 1
    rm -f "$RDIR/busy-held" "$RDIR/busy-releasing" "$RDIR/busy-released"
    busy_hold &
    BUSY_PID=$!
    for k in $(seq 1 60); do [ ! -s "$RDIR/busy-held" ] || break; sleep 0.5; done
    # The holder marks only once zinject has added a handler and given its
    # id (the review of #226, N7).
    [ -s "$RDIR/busy-held" ] || rig_error "the holder did not mark a fault handler in place within 30 s (zinject added none, or gave no id): $(head -c 300 "$RDIR/busy-inject.txt" | tr '\n' ' ')"
    ON_RIG_ERROR=busy_failed
    export_pool
    ON_RIG_ERROR=""
    # When the try that succeeded began and returned, as export_pool
    # sampled them around the try: a clock read here, after its stderr,
    # can fall after the release though the export returned before it
    # (Codex on f5a21bc), and only a try begun after the release is shown
    # to be the retry's (the review of #226, D10).
    printf '%s\t%s\n' "$EXPORT_TRY_AT" "$EXPORT_RETURNED_AT" > "$RDIR/busy-exported"
    wait "$BUSY_PID" || rig_error "zinject did not clear its fault handler: $(tail -c 300 "$RDIR/busy-inject.txt" | tr '\n' ' ')"
    BUSY_PID=""
}
# MESSAGE: an export that failed while the course held the pool. Its
# last try still refused, begun (EXPORT_TRY_AT) after the holder's clear
# had returned (busy-released), it is the retry's failure, a verdict (1).
# Anything else is the rig's error (2): a refusal followed by another
# failure (the review of #226, D3), and a last try that began before the
# clear returned, whose refusal may be the handler's (D6; Codex on
# f0915e3).
busy_failed() {
    case $1 in
    "zpool export $POOL failed (status "*", still busy after "*" refusals)")
        # A try that returned before it began (a clock stepped back)
        # shows no order, as in busy_check (the review of #226, D11), nor
        # does a clear whose return is marked before its start (D12), nor
        # a hold marked after the clear began (Astra on 98a6aa3): the
        # holder's three marks in order, held <= releasing <= released,
        # as busy_check asks of them.
        if [ -s "$RDIR/busy-released" ] \
            && awk -v h="$(cat "$RDIR/busy-held" 2>/dev/null)" \
                -v q="$(cat "$RDIR/busy-releasing" 2>/dev/null)" -v r="$(cat "$RDIR/busy-released")" \
                -v t="${EXPORT_TRY_AT:-}" -v e="${EXPORT_RETURNED_AT:-}" \
                'BEGIN { n = "^[0-9]+(\\.[0-9]+)?$"
                         exit !(h ~ n && q ~ n && r ~ n && t ~ n && e ~ n && h + 0 <= q + 0 && q + 0 <= r + 0 \
                                && r + 0 < t + 0 && t + 0 <= e + 0) }'; then
            printf 'busy_exported\t%s, still refused after the holder let go\n' "$1" >> "$RDIR/verdicts.tsv"
            return 1
        fi ;;
    esac
    return 2
}
# NAME RDIR ...: the busy course's check, in place of the cut check's
# (end() gives it the same arguments). Lines to RDIR/results.tsv. It
# ends 0 or 2: the retry's own failure is busy_failed's verdict, and
# anything else here says the course did not hold the pool as it meant
# to (its premise; the review of #226, S1): no refusal (the retry did
# not run, so busy_after_release is NA, with how long the export took),
# an export before the clear's first mark (ZFS exported with the
# handler in place, or the marks are off), or one between the clear's
# two marks (neither). busy_refused counts only the refused tries that
# began and were refused while the handler was in place: begun at or
# after busy-held (each row's 7th field; Codex on f4ed019) and returned
# before busy-releasing (its 8th; Codex on 5ff5d74). A try that spans
# the clear may have met the export ioctl after it, so its refusal is
# not shown to be the handler's; refusals with none counted do not show
# the handler holding the pool. busy-exported holds when the try that
# succeeded began and when it returned: busy_after_release is PASS only
# for a try begun at or after the clear returned (busy-released), and
# "before the clear" is judged by its return (the review of #226, D10).
# A try begun before the clear returned that returned after its first
# mark is neither: the rig's error.
# FILE: the number it holds, or none.
busy_mark() {
    local x
    x=$(cat "$1" 2>/dev/null) || x=
    if awk -v x="$x" 'BEGIN { exit !(x ~ /^[0-9]+(\.[0-9]+)?$/) }'; then echo "$x"; else echo none; fi
}
busy_check() {
    local d=$2 refused=0 inside=0 rc=0 first held releasing released exported began backward
    [ ! -s "$d/export-busy.tsv" ] || refused=$(grep -c . "$d/export-busy.tsv")
    # A mark that is not a number is none (the review of #226, N10).
    held=$(busy_mark "$d/busy-held")
    releasing=$(busy_mark "$d/busy-releasing")
    released=$(busy_mark "$d/busy-released")
    began=none exported=none
    if [ -s "$d/busy-exported" ] && awk -F '\t' 'BEGIN { num = "^[0-9]+(\\.[0-9]+)?$" }
            NR == 1 && NF == 2 && $1 ~ num && $2 ~ num { ok = 1 } END { exit !(ok && NR == 1) }' "$d/busy-exported"; then
        began=$(cut -f1 "$d/busy-exported")
        exported=$(cut -f2 "$d/busy-exported")
    fi
    # A try's two times come from date: one that returned before it began
    # (a clock stepped back) shows nothing about the order (Astra on #226).
    backward=$( { [ "$exported" != none ] && awk -v b="$began" -v e="$exported" 'BEGIN { exit !(e < b) }' && echo yes; } || true)
    [ "$refused" = 0 ] || inside=$(awk -F '\t' -v h="$held" -v r="$releasing" '
        BEGIN { num = "^[0-9]+(\\.[0-9]+)?$" }
        h ~ num && r ~ num && $7 ~ num && $8 ~ num && $7 + 0 <= $8 + 0 && $7 + 0 >= h + 0 && $8 + 0 < r + 0 { k++ }
        END { print k + 0 }' "$d/export-busy.tsv")
    : > "$d/results.tsv"
    if [ "$refused" = 0 ]; then
        printf 'busy_refused\tERROR\tno export was refused: the handler did not hold the pool, the rig'"'"'s error\n' >> "$d/results.tsv"
        rc=2
    elif [ "$inside" = 0 ]; then
        printf 'busy_refused\tERROR\t%s refused, none begun and refused while the fault handler was in place (held %s, releasing %s): the refusals are not shown to be the handler'"'"'s, the rig'"'"'s error\n' \
            "$refused" "$held" "$releasing" >> "$d/results.tsv"
        rc=2
    else
        printf 'busy_refused\tPASS\t%s of %s refused %s begun and refused while the fault handler was in place\n' \
            "$inside" "$refused" "$([ "$refused" = 1 ] && echo try || echo tries)" >> "$d/results.tsv"
    fi
    if [ "$held" = none ] || [ "$releasing" = none ] || [ "$released" = none ] || [ "$exported" = none ]; then
        printf 'busy_after_release\tERROR\tno time (held %s, releasing %s, released %s, exported %s, begun %s)\n' \
            "$held" "$releasing" "$released" "$exported" "$began" >> "$d/results.tsv"
        rc=2
    elif ! awk -v h="$held" -v q="$releasing" -v r="$released" 'BEGIN { exit !(h + 0 <= q + 0 && q + 0 <= r + 0) }'; then
        # The holder's three marks come from date: out of order (a clock
        # stepped back) they show nothing about the retry (the review of
        # #226, D12; Codex on 249c994).
        printf 'busy_after_release\tERROR\tthe holder'"'"'s marks are out of order (held %s, releasing %s, released %s): they show no order, the rig'"'"'s error\n' \
            "$held" "$releasing" "$released" >> "$d/results.tsv"
        rc=2
    elif [ -n "$backward" ]; then
        printf 'busy_after_release\tERROR\tthe successful try returned before it began (begun %s, returned %s): its times show no order, the rig'"'"'s error\n' \
            "$began" "$exported" >> "$d/results.tsv"
        rc=2
    elif [ "$refused" = 0 ]; then
        printf 'busy_after_release\tNA\tno refusal, so no retry: the export ended %.1f s after the hold and %.1f s after the release\n' \
            "$(awk -v h="$held" -v e="$exported" 'BEGIN { print e - h }')" \
            "$(awk -v r="$released" -v e="$exported" 'BEGIN { print e - r }')" >> "$d/results.tsv"
    elif awk -v r="$released" -v b="$began" 'BEGIN { exit !(b >= r) }'; then
        printf 'busy_after_release\tPASS\texported by a try begun %.1f s after the holder let go, which returned %.1f s after it\n' \
            "$(awk -v r="$released" -v b="$began" 'BEGIN { print b - r }')" \
            "$(awk -v r="$released" -v e="$exported" 'BEGIN { print e - r }')" >> "$d/results.tsv"
    elif awk -v r="$releasing" -v e="$exported" 'BEGIN { exit !(e >= r) }'; then
        printf 'busy_after_release\tERROR\texported by a try begun %.1f s before the clear returned and returned after its first mark: neither before nor after, the rig'"'"'s error\n' \
            "$(awk -v r="$released" -v b="$began" 'BEGIN { print r - b }')" >> "$d/results.tsv"
        rc=2
    else
        printf 'busy_after_release\tERROR\texported %.1f s before the handler was cleared, after refusals: ZFS exported with the handler in place, or the marks are off, the rig'"'"'s error\n' \
            "$(awk -v r="$releasing" -v e="$exported" 'BEGIN { print r - e }')" >> "$d/results.tsv"
        rc=2
    fi
    first=$(head -n 1 "$d/export-busy.tsv" 2>/dev/null | tr '\t|' ' /' | cut -c1-300)
    printf 'busy_record\tINFO\t%s\n' "${first:-none}" >> "$d/results.tsv"
    return "$rc"
}

# NAME, in its own subshell: exits with this recording's status alone,
# not the worst so far.
record() {
    WORST=0
    case $1 in
        bound) CREATE_ARGS=(--zero-fill) ;;
        ulease) PRE_SERVE=ulease_other ;;
        ukill) SERVE_ARGS=(--kill-at-upload swap:3) ;;
        ukillput) SERVE_ARGS=(--kill-at-upload put:5) ;;
        unostore) PRE_SERVE=unostore_down ;;
        prewind) SERVE_ARGS=(--lease-ttl-s 900) ;;
        # The store down through a rewind (ptrim_stall), as prewind's.
        ptrim) SERVE_ARGS=(--lease-ttl-s 900) ;;
        ptrimnw) SERVE_ARGS=(--lease-ttl-s 900 --plant rewind-not-whole) ;;
        ptrimkd) SERVE_ARGS=(--lease-ttl-s 900 --plant rewind-keeps-d) ;;
        plistnc|pbacknc) SERVE_ARGS=(--plant no-import-check) ;;
        pkillman) SERVE_ARGS=(--kill-at-upload manifest:1) ;;
        pkillpub) SERVE_ARGS=(--kill-at-upload publish:1) ;;
        pkillret) SERVE_ARGS=(--kill-at-upload retire:1) ;;
        srestart) PRE_CREATE=sweep_proxy_start ;;
        splain) PRE_CREATE=sw_pre_splain ;;
        skillput) PRE_CREATE=sw_pre_skillput ;;
        senc) PRE_CREATE=sw_pre_senc ;;
        pchannel) PRE_SERVE=ulease_other ;;
        aplain|adaemon|arare|arun|afail|aretain|rlater) SERVE_ARGS=("${AGENT_SERVE[@]}") ;;
        abound) SERVE_ARGS=("${AGENT_SERVE[@]}"); CREATE_ARGS=(--zero-fill) ;;
        # A volume of 1 GiB: room for the base, A and A's blocks written again.
        aboundd) SERVE_ARGS=("${AGENT_SERVE[@]}"); CREATE_ARGS=(--zero-fill); VDEV_MB=1024 ;;
        ulost) SERVE_ARGS=(--lease-ttl-s 3); DRAIN_STATE=lease_lost; DRAIN_HELD="" ;;
        busy) [ "$CHECK" = none ] || CHECK=busy_check ;;
        cfull|cfullb|cfullu) full_pre "$1" ;;
        # A volume larger than the bound: the committed image and the new
        # blocks the bound holds (cache-hold-record.sh, ch_hold).
        chold|choldhe|choldnw) VDEV_MB=$CH_HOLD_VDEV_MB ;;
        # A volume of CT_VDEV_MB: the ballast, the writers and the room the
        # floor at CT_D takes (cache-tags-record.sh).
        chtags|chtagsc) VDEV_MB=$CT_VDEV_MB ;;
        # A volume a kill point; kkeep-cost's first seed is its 1 GiB rows'
        # (cache-keep-record.sh).
        kkeep-kills) VDEV_MB=$KP_KILLS_MB ;;
        kkeep-cost) VDEV_MB=$KP_COST_1G_MB ;;
    esac
    if [ "$1" = stray ]; then begin "$1" delay-end; else begin "$1"; fi
    "rec_$1"
    end
    exit "$WORST"
}

WORST=0
: > "$OUT/recordings.tsv"
zfs version > "$OUT/zfs-version.txt" 2>&1 || true
# Each recording in a subshell with its own cleanup: the rig's error in
# one (exit 2) is that recording's, and the next one still runs. The
# subshell is not the left side of `||`: there bash ignores errexit in
# everything it runs, and a failed losetup, dmsetup or mark would let
# the recording go on.
for r in $RECS; do
    set +e
    (
        set -e
        trap cleanup EXIT
        record "$r"
    )
    rc=$?
    set -e
    # A command that failed outside z and rig_error stopped the recording
    # with its own status and no line: that is the rig's error, not a
    # verdict.
    if [ "$rc" -ne 0 ] && ! awk -F '\t' -v r="$r" '$1 == r && ($2 == "rig error" || $2 == "checked") { f = 1 } END { exit !f }' "$OUT/recordings.tsv"; then
        log "the rig's own error in $r: a command failed (status $rc); the log above names it"
        printf '%s\trig error\ta command failed (status %s); the job log names it\n' "$r" "$rc" >> "$OUT/recordings.tsv"
        rc=2
    fi
    # How the recording ended, for the summary (the review of #226, D4).
    printf '%s\texit\t%s\n' "$r" "$rc" >> "$OUT/recordings.tsv"
    WORST=$(( rc > WORST ? rc : WORST ))
done
log "done: worst exit $WORST"
exit "$WORST"
