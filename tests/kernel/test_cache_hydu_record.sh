#!/bin/bash
# Tests of the course chydu (cache-hydu-record.sh): an upload's steps in
# order against fakes (the status before, the nudge, the drain kept with
# the course's files, the device read whole, node B's row and its image of
# head read whole and removed, its read's status kept), and the round's
# (the walk to promoted in serve 1, its reads, the upload in that serve,
# the restart, the second upload). No kernel, no daemon.
# Run: bash tests/kernel/test_cache_hydu_record.sh
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-hydu-record.sh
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
    # shellcheck source=tests/kernel/cache-hydu-record.sh
    . "$SCRIPT"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
    lim() { shift; "$@"; }
}

upload_with() { # rc of node B's read
    rm -rf "${T:?}/r"; mkdir -p "$T/r/h" "$T/work"; : > "$T/r/calls"
    ( src; RDIR=$T/r; CDIR=$T/r/h; HERE=/h
      c() { echo "$*" >> "$T/r/calls"; }
      hy_status() { c "status $1"; }
      kev_nudge() { c "nudge $1"; }
      drain() { c "drain $*"; echo "upload_state idle" > "$RDIR/$1"; }
      hy_read() { c "read $1"; }
      nodeb() { c "nodeb $*"; [ "$1" != get ] || touch "$T/work/chydu-head.img"; }
      python3() { c "read-image ${*:3}"; return "$RC"; }
      RC=$1
      hu_upload L-u1 )
    tr '\n' '|' < "$T/r/calls"
}
is "an upload: the status, the nudge, the drain, the device, node B's row and image read whole" \
    "$(upload_with 0)" \
    "status L-u1-before.txt|nudge L-u1|drain L-u1-drain.txt idle 1|read L-u1-dev|nodeb row|nodeb get --ref head --out $T/work/chydu-head.img|read-image --read $T/work/chydu-head.img $T/r/h/L-u1-nodeb.tsv --no-direct|"
is "... the drain kept with the course's files, the image removed, the read's status kept" \
    "$(cat "$T/r/h/L-u1-drain.txt") $([ -e "$T/work/chydu-head.img" ] && echo kept || echo removed) $(cat "$T/r/h/L-u1-nodeb.rc")" \
    "upload_state idle removed 0"
is "... a read of the image that failed: its status kept for the check" \
    "$(upload_with 3 > /dev/null; cat "$T/r/h/L-u1-nodeb.rc")" 3

round_with() {
    rm -rf "${T:?}/r"; mkdir -p "$T/r/h"; : > "$T/r/calls"
    ( src; RDIR=$T/r; CDIR=$T/r/h; : > "$CDIR/rounds.tsv"
      c() { echo "$*" >> "$T/r/calls"; }
      hb_head() { c "head $1"; }
      hb_head_drop() { c drop; }
      hy_create() { c "create $1"; }
      hy_serve() { c "serve $*"; }
      hy_stop() { c "stop $1"; }
      hy_drop() { c "drop $1"; }
      hy_volume() { c "volume $1"; }
      hy_status() { c "status $1"; }
      hy_poll() { c "poll $1 $2"; }
      hy_vfile() { c "vfile $1"; }
      hy_read() { c "read $1"; }
      hu_upload() { c "upload $1"; }
      sleep() { :; }
      hu_course )
    tr '\n' '|' < "$T/r/calls"
}
is "the round: head, serve 1 walks to promoted, its reads, the upload there, the restart, the second upload" \
    "$(round_with)" \
    "head ext4|drop|create ext4-u|serve ext4-u-s1 --hydrate=64|volume ext4-u-volume|poll ext4-u 300|vfile ext4-u-vfile|read ext4-u-read|upload ext4-u-u1|stop ext4-u-s1|serve ext4-u-s2|status ext4-u-restart.txt|vfile ext4-u-vfile-restart|upload ext4-u-u2|stop ext4-u-s2|drop ext4-u|"
is "... recorded" "$(cat "$T/r/h/rounds.tsv")" "ext4-u	-"
is "... its volume in ext4" "$(grep -c '^    VOL=\$(hy_fsdir ext4)/u$' "$SCRIPT")" 1
is "the check's uploads are the script's" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hydu_check as c; print(" ".join(c.UPLOADS))' "$HERE")" \
    "$(grep -oE 'hu_upload "\$l-u[0-9]"' "$SCRIPT" | sed 's/.*-\(u[0-9]\)"/\1/' | tr '\n' ' ' | sed 's/ $//')"

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
