#!/usr/bin/env bash
# Where the time of `skyzfsd clone` and of the clone's serve start goes, for
# cells of restore-scale.sh beside one another on one machine: untraced,
# and split from inside by perf and strace (restore_profile.py says how).
# A measurement: no pin on a time.
#
#   sudo env SKYZFSD=... SKYZFSD_SYM=... PERF=... AGENT=... LAUNCHER=... \
#       REGUID=... RS_BUCKET=B tests/bench/restore-profile.sh OUT WORK
#
# SKYZFSD is the release build and SKYZFSD_SYM the same release profile with
# debug information (level 1: the names of inlined functions) and frame
# pointers, which every traced run uses.
#
# Each cell of RP_CELLS (base,v4t) is made and published once with no origin
# delay, by restore-scale.sh with RS_SOURCE_ONLY=1. Then, at an origin
# RP_DELAY ms away (10), RP_ROUNDS rounds (3) of each mode of RP_MODES
# (plain,sym,events,cpu,calls), and in each the cells one after the other:
#
#   - the page cache dropped, a clone made as the agent's restore makes it
#     (its arguments), and at once a first serve of it: `clone`, `serve-warm`;
#   - the same with a new clone, and the page cache dropped again between
#     the two: `clone` (a second sample), `serve-cold`.
#
# Each clone is of the same snapshot under a name of its own; its directory
# is removed after its serve, and what it left in the bucket stays, so that
# a later clone finds more pins on the snapshot. Every order is the same for
# both cells.
#
# OUT/runs/CELL.ROUND.MODE.WHAT/ holds a run; the clone made before the cold
# serve is in the round's name with a `c`. WORK is empty or not there: what
# is under it is removed. Exit 2 where a run failed, the page cache could
# not be dropped before one (it is not made) or its trace could not be read.
set -uo pipefail

OUT=${1:?usage: restore-profile.sh OUT WORK}
WORK=${2:?usage: restore-profile.sh OUT WORK}
HERE=$(cd "$(dirname "$0")" && pwd)
PY=$HERE/restore_profile.py
# shellcheck source=/dev/null
. "$HERE/../lib/lim.sh"

die() { echo "restore-profile.sh: $*" >&2; exit 64; }
for v in SKYZFSD SKYZFSD_SYM PERF; do [ -x "${!v:-}" ] || die "$v is not an executable"; done
[ -n "${RS_BUCKET:-}" ] || die "RS_BUCKET is not set"
[ "$(id -u)" = 0 ] || die "runs as root"
[[ $WORK == /* && $OUT == /* ]] || die "OUT and WORK are absolute paths"
CELLS=${RP_CELLS:-base,v4t}; CELLS=${CELLS//,/ }
MODES=${RP_MODES:-plain,sym,events,cpu,calls}; MODES=${MODES//,/ }
ROUNDS=${RP_ROUNDS:-3}
DELAY=${RP_DELAY:-10}
CALLS_H=${RP_CALLS_H:-/usr/include/x86_64-linux-gnu/asm/unistd_64.h}
[[ $ROUNDS =~ ^[1-9]$ ]] || die "RP_ROUNDS is 1 to 9: '$ROUNDS'"
[[ $DELAY =~ ^(0|[1-9][0-9]{0,2})$ ]] || die "RP_DELAY is 0 to 999: '$DELAY'"
for m in $MODES; do [[ $m =~ ^(plain|sym|events|cpu|calls)$ ]] || die "RP_MODES: '$m'"; done
[ -f "$CALLS_H" ] || die "no $CALLS_H (the numbers of the system calls)"
DROP_CACHES=/proc/sys/vm/drop_caches
COLD_LIMIT_S=300
[ ! -e "$OUT/runs" ] || die "$OUT holds an earlier run's results"
# Everything this script removes is under WORK and of its own making.
[ -z "$(ls -A "$WORK" 2> /dev/null)" ] || die "$WORK is not empty: what it holds is not touched"
ENDPOINT=${RS_ENDPOINT:-http://127.0.0.1:9000}
export AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID:-minioadmin}
export AWS_SECRET_ACCESS_KEY=${AWS_SECRET_ACCESS_KEY:-minioadmin}
export AWS_REGION=${AWS_REGION:-us-east-1}

mkdir -p "$OUT/runs" "$WORK"
: > "$OUT/errors.tsv"
log() { echo "profile $(date +%T) $*" | tee -a "$OUT/progress.txt" >&2; }
failed() { printf '%s\t%s\n' "$1" "$2" >> "$OUT/errors.tsv"; echo "profile: $1: $2" >&2; }
drop_caches() { echo 3 > "$DROP_CACHES"; }
# The page cache written out and dropped, for the run named $1. Where that
# failed the run is not made: it would read what the one before it left.
# A sync that waits for the disk does not die of SIGKILL and timeout(1)
# would wait with it: lim leaves it behind.
cold() {
    local rc=0
    lim "$COLD_LIMIT_S" sync || rc=$?
    [ "$rc" = 0 ] || { failed "$1" "not run, the page cache was not dropped: sync ended $rc (124: not in $COLD_LIMIT_S s)"; return 1; }
    lim "$COLD_LIMIT_S" drop_caches || rc=$?
    [ "$rc" = 0 ] || { failed "$1" "not run, the page cache was not dropped: the write to $DROP_CACHES ended $rc"; return 1; }
}
# One run, bounded: one that hangs all the same is a failure and not the end.
run_one() { timeout -k 10 1500 python3 -I "$PY" run "$@" < /dev/null; }

declare -A NAME
for c in $CELLS; do
    log "source $c"
    env RS_CELL="$c" RS_SRC="scale-$c" RS_SOURCE_ONLY=1 bash "$HERE/restore-scale.sh" "$OUT/source-$c" "$WORK/source-$c" \
        || { failed "source $c" "restore-scale.sh ended $? (source-$c/phase-errors.tsv)"; continue; }
    NAME[$c]=$(cat "$OUT/source-$c/source/name.txt")
    # Its serve has ended and its pool is exported: the bucket has it all.
    rm -rf --one-file-system -- "${WORK:?}/source-$c"
done

trap 'bash "$HERE/minio.sh" delay 0 > /dev/null 2>&1' EXIT
bash "$HERE/minio.sh" delay "$DELAY" > "$OUT/qdisc.txt" 2>&1 || failed delay "$(tail -n 1 "$OUT/qdisc.txt")"

# CELL ROUND MODE warm|cold. After MOST_BAD failed runs nothing more is run.
BAD=0; MOST_BAD=6
one() {
    [ "$BAD" -lt "$MOST_BAD" ] || return 0
    local cell=$1 round=$2 mode=$3 kind=$4 bin=$SKYZFSD_SYM w=$WORK/clone n
    [ "$mode" != plain ] || bin=$SKYZFSD
    n=$cell-$round-$mode-$kind
    local r=$round
    [ "$kind" = warm ] || r=${round}c
    rm -rf --one-file-system -- "${w:?}"
    mkdir -p "$w/run"
    log "$n"
    cold "$n clone and serve" || { BAD=$((BAD + 1)); return 0; }
    run_one --what clone --mode "$mode" --dir "$OUT/runs/$cell.$r.$mode.clone" --perf "$PERF" -- \
        "$bin" clone --dir "$w/vol" --endpoint "$ENDPOINT" --bucket "$RS_BUCKET" --volume "p-$n" --from "scale-$cell" \
        --snapshot "${NAME[$cell]}" --manifest-out "$w/manifest" --run-dir "$w/run" || { BAD=$((BAD + 1)); return 0; }
    [ -f "$OUT/files-$cell.txt" ] || stat -c '%n %s bytes %b blocks of %B' "$w"/vol/* > "$OUT/files-$cell.txt"
    [ "$kind" = warm ] || cold "$n serve" || { BAD=$((BAD + 1)); return 0; }
    run_one --what "serve-$kind" --mode "$mode" --dir "$OUT/runs/$cell.$r.$mode.serve-$kind" --perf "$PERF" -- \
        "$bin" serve --dir "$w/vol" --run-dir "$w/run" || BAD=$((BAD + 1))
    rm -rf --one-file-system -- "${w:?}"
}
for round in $(seq 1 "$ROUNDS"); do
    for mode in $MODES; do
        for kind in warm cold; do
            for c in $CELLS; do
                [ -z "${NAME[$c]:-}" ] || one "$c" "$round" "$mode" "$kind"
            done
        done
    done
done
[ "$BAD" -lt "$MOST_BAD" ] || failed runs "$BAD runs failed: nothing more was run"
bash "$HERE/minio.sh" delay 0 > /dev/null 2>&1 || true
log split
timeout -k 10 3000 python3 -I "$PY" split "$OUT" --binary "$SKYZFSD_SYM" --calls "$CALLS_H" 2> >(tee "$OUT/split.err" >&2) \
    || failed split "a trace could not be read (split.err)"
log "split done"
python3 -I "$PY" summary "$OUT" > "$OUT/summary.md"
