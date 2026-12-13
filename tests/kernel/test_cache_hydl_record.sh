#!/bin/bash
# Tests of the course chydl (cache-hydl-record.sh): the miss chunks, each
# round's steps in order against fakes (the serve's --hydrate by mode, the
# polls beside the load until promoted or for the load's time without
# --hydrate, the load's arguments and its status kept, the status at the
# end), and the course (head's miss blocks, then none, def and high). No
# kernel, no daemon.
# Run: bash tests/kernel/test_cache_hydl_record.sh
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-hydl-record.sh
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

src() {
    RECS=""; UPLOAD=1; S3_DOWN=d; S3_UP=u; WORK=$T/work
    # shellcheck source=tests/kernel/cache-hyd-record.sh
    . "$HERE/cache-hyd-record.sh"
    # shellcheck source=tests/kernel/cache-hydm-record.sh
    . "$HERE/cache-hydm-record.sh"
    # shellcheck source=tests/kernel/cache-hydl-record.sh
    . "$SCRIPT"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
    lim() { echo "lim $1" >> "$T/r/calls"; shift; "$@"; }
}

is "the miss chunks: from the last but one down" "$( (src; VDEV_MB=512; HL_MISSES=3; hl_misses | tr '\n' ' ') )" "510 509 508 "
is "by default as many as the load can ask at its pace, and more" \
    "$( (src; echo $((HL_MISSES * HL_MISS_MS >= HL_LOAD_S * 1000)) "$HL_RATE_HIGH" "$HL_MODES") )" "1 512 none def high"

round_with() { # mode [load-rc]
    rm -rf "${T:?}/r"; mkdir -p "$T/r/h"; : > "$T/r/calls"
    ( src; RDIR=$T/r; CDIR=$T/r/h; VDEV_MB=8; HL_MISSES=2; DEV=/dev/fake; HERE=/h; : > "$CDIR/rounds.tsv"
      c() { echo "$*" >> "$T/r/calls"; }
      hy_create() { c "create $1"; }
      hy_serve() { c "serve $*"; }
      hy_stop() { c "stop $1"; }
      hy_drop() { c "drop $1"; }
      hy_volume() { c "volume $1"; }
      hy_status() { c "status $1"; }
      hy_poll() { c "poll $1 $2"; }
      python3() { c "load ${*:3}"; return "${RC:-0}"; }
      RC=${2:-0}
      hl_round "$1" )
    tr '\n' '|' < "$T/r/calls"
}
# The polls run in the background beside the load: their line is apart.
is "none: a serve without --hydrate, the load, the status at the end once the polls are done" \
    "$(round_with none | tr '|' '\n' | grep -v '^poll' | tr '\n' '|')" \
    "create ext4-l-none|serve ext4-l-none-s|volume ext4-l-none-volume|lim 192|load --load /dev/fake $T/r/h/ext4-l-none-load.tsv 12 32 500 6 5|status ext4-l-none-end.txt|stop ext4-l-none-s|drop ext4-l-none|"
is "... the polls for the load's time, begun before the status at the end" \
    "$(tr '|' '\n' < <(tr '\n' '|' < "$T/r/calls") | grep -n -e '^poll' -e '^status' | cut -d: -f2 | tr '\n' '|')" \
    "poll ext4-l-none 22|status ext4-l-none-end.txt|"
is "... they are waited for before it" "$(grep -c '^    wait "\$pid" || true$' "$SCRIPT")" 1
is "... the load's status kept, the round recorded" "$(cat "$T/r/h/ext4-l-none-load.rc") $(cat "$T/r/h/rounds.tsv")" "0 ext4-l-none	-"
is "def: --hydrate, the polls until promoted" \
    "$(round_with def | tr '|' '\n' | grep -E '^(serve|poll)' | sort | tr '\n' '|')" \
    "poll ext4-l-def 300|serve ext4-l-def-s --hydrate|"
is "high: --hydrate at HL_RATE_HIGH; a load not done at its limit kept as 124" \
    "$(round_with high 124 | tr '|' '\n' | grep -E '^serve' | tr '\n' '|')$(cat "$T/r/h/ext4-l-high-load.rc")" \
    "serve ext4-l-high-s --hydrate=512|124"
is "each round's volume in ext4, a directory of its own" "$(grep -c '^    VOL=\$(hy_fsdir ext4)/l-\$mode$' "$SCRIPT")" 1

course_with() {
    rm -rf "${T:?}/r"; mkdir -p "$T/r/h"; : > "$T/r/calls"
    ( src; CDIR=$T/r/h; VDEV_MB=8; HL_MISSES=2; HERE=/h; HB_IMG=/img
      c() { echo "$*" >> "$T/r/calls"; }
      hb_head() { c "head $1"; }
      hb_head_drop() { c drop; }
      python3() { c "blocks ${*:3}"; }
      hl_round() { c "round $1"; }
      hl_course )
    tr '\n' '|' < "$T/r/calls"
}
is "the course: head, its miss blocks, then each mode in order" "$(course_with)" \
    "head ext4|blocks --blocks /img $T/r/h/ext4-miss-base.tsv 6 5|drop|round none|round def|round high|"
is "the check's modes are the script's" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hydl_check as c; print(" ".join(c.MODES))' "$HERE")" \
    "$(sed -n 's/^HL_MODES=\${CUT_HL_MODES:-\(.*\)}$/\1/p' "$SCRIPT")"

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
