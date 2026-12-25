#!/bin/bash
# Tests of the course chydu (cache-hydu-record.sh): an upload's steps in
# order against fakes (the status before, the nudge, the drain kept with
# the course's files, the device read whole and its label chunks, node B's
# row, its image of head read whole, its label chunks copied, the image
# imported read-only and removed, its read's status kept), the nudge (its
# file's digest kept), the read-only import (each nudge so far read back,
# a refused import kept for the check, one that hangs the course's verdict
# and the rig's error, an export refused as busy tried again by
# cut-record.sh's export_retry), and the round's (the walk to promoted in serve 1,
# its reads, the upload in that serve, the restart, the second upload).
# No kernel, no daemon.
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
      hu_nudge() { c "nudge $1"; }
      drain() { c "drain $*"; echo "upload_state idle" > "$RDIR/$1"; }
      hy_read() { c "read $1"; }
      hb_chunk() { c "chunk $*"; }
      nodeb() { c "nodeb $*"; [ "$1" != get ] || touch "$T/work/chydu-head.img"; }
      python3() { c "read-image ${*:3}"; return "$RC"; }
      fake_dd() { c "dd $*"; }
      hu_import() { c "import $1 $2"; }
      DD=fake_dd; VDEV_MB=8
      RC=$1
      hu_upload L-u1 )
    tr '\n' '|' < "$T/r/calls"
}
img=$T/work/chydu-head.img
is "an upload: the status, the nudge, the drain, the device and its label chunks, node B's row, image read whole, its label chunks, its import" \
    "$(upload_with 0)" \
    "status L-u1-before.txt|nudge L-u1|drain L-u1-drain.txt idle 1|read L-u1-dev|chunk L-u1-dev-chunk-0 0|chunk L-u1-dev-chunk-7 7|nodeb row|nodeb get --ref head --out $img|read-image --read $img $T/r/h/L-u1-nodeb.tsv --no-direct|dd if=$img of=$T/r/h/L-u1-nodeb-chunk-0.bin bs=1M skip=0 count=1 status=none|dd if=$img of=$T/r/h/L-u1-nodeb-chunk-7.bin bs=1M skip=7 count=1 status=none|import L-u1 $img|"
is "... the drain kept with the course's files, the image removed, the read's status kept" \
    "$(cat "$T/r/h/L-u1-drain.txt") $([ -e "$T/work/chydu-head.img" ] && echo kept || echo removed) $(cat "$T/r/h/L-u1-nodeb.rc")" \
    "upload_state idle removed 0"
is "... a read of the image that failed: its status kept for the check" \
    "$(upload_with 3 > /dev/null; cat "$T/r/h/L-u1-nodeb.rc")" 3

nudge_with() {
    rm -rf "${T:?}/r" "${T:?}/mnt"; mkdir -p "$T/r/h" "$T/work" "$T/mnt"; : > "$T/r/calls"
    ( src; RDIR=$T/r; CDIR=$T/r/h; MNT=$T/mnt; POOL=p
      c() { echo "$*" >> "$T/r/calls"; }
      import_pool() { c import; }
      export_pool() { c export; }
      z() { shift; c "$*"; }
      hu_nudge ext4-u-u1
      hu_nudge ext4-u-u2 )
    tr '\n' '|' < "$T/r/calls"
}
is "the nudge: the pool imported, the file written, synced, exported" "$(nudge_with)" \
    "import|zpool sync p|export|import|zpool sync p|export|"
is "... each file's digest kept in the round's nudges.tsv" \
    "$(cut -f 1 "$T/r/h/ext4-u-nudges.tsv" | tr '\n' ' ')$(for u in u1 u2; do [ "$(grep "^nudge-ext4-u-$u	" "$T/r/h/ext4-u-nudges.tsv" | cut -f 2)" = "$(sha256sum < "$T/mnt/nudge-ext4-u-$u" | cut -d ' ' -f 1)" ] && echo -n " $u"; done)" \
    "nudge-ext4-u-u1 nudge-ext4-u-u2  u1 u2"
is "... the bytes left behind removed" "$([ -e "$T/work/chydu-nudge" ] && echo kept || echo removed)" removed

# The export's retry is cut-record.sh's own, its waits too. BUSY is how
# many exports are refused as busy, NOT_BUSY what one says that fails
# otherwise.
retryfn=$(sed -n '/^EXPORT_WAITS=/p; /^export_retry() {$/,/^}$/p' "$HERE/cut-record.sh")
import_with() { # rc of the import, then names of nudge files to leave out
    local irc=$1
    shift
    rm -rf "${T:?}/r" "${T:?}/work"; mkdir -p "$T/r/h" "$T/work/chydu-alt/m"; : > "$T/r/calls"
    printf 'nudge-ext4-u-u1\t%s\nnudge-ext4-u-u2\t%s\n' "$(printf one | sha256sum | cut -d ' ' -f 1)" \
        "$(printf two | sha256sum | cut -d ' ' -f 1)" > "$T/r/h/ext4-u-nudges.tsv"
    printf one > "$T/work/chydu-alt/m/nudge-ext4-u-u1"
    printf owt > "$T/work/chydu-alt/m/nudge-ext4-u-u2"
    for n in "$@"; do rm -f "$T/work/chydu-alt/m/$n"; done
    ( exec 2> "$T/import.err"; src; RDIR=$T/r; CDIR=$T/r/h; MNT=/m; POOL=p
      c() { echo "$*" >> "$T/r/calls"; }
      losetup() { c "losetup $*"; [ "$1" = -d ] || echo /dev/loop9; }
      eval "$retryfn"
      # export_retry runs zpool through env, which cannot run a function.
      lim() { shift; [ "$1 $2" != "env LC_ALL=C" ] || shift 2; "$@"; }
      sleep() { c "sleep $1"; }
      export_held() { c "held $1 $2"; }
      zpool() {
          c "zpool $*"
          if [ "$1" != export ]; then echo "said $1"; return "$irc"; fi
          [ -z "${NOT_BUSY:-}" ] || { echo "$NOT_BUSY" >&2; return 1; }
          [ "$(grep -c '^zpool export' "$T/r/calls")" -gt "${BUSY:-0}" ] || { echo "cannot export 'p': pool is busy" >&2; return 1; }
      }
      wrong() { c "verdict $1: $2"; }
      ON_DAEMON_WRONG=wrong
      hu_import ext4-u-u1 /img )
    tr '\n' '|' < "$T/r/calls"
}
is "the import: a read-only loop device, the import read-only, each nudge so far read back, exported, let go" \
    "$(import_with 0)" \
    "losetup -r --find --show /img|zpool import -d /dev/loop9 -o readonly=on -o cachefile=none -f -R $T/work/chydu-alt p|zpool export p|losetup -d /dev/loop9|"
is "... NAME WANT GOT, the second's bytes not its own" \
    "$(cut -f 1 "$T/r/h/ext4-u-u1-digests.tsv" | tr '\n' ' ')$(awk -F '\t' '{printf "%s ", ($2 == $3) ? "same" : "differ"}' "$T/r/h/ext4-u-u1-digests.tsv")$(cat "$T/r/h/ext4-u-u1-import.rc")" \
    "nudge-ext4-u-u1 nudge-ext4-u-u2 same differ 0"
is "... a file that cannot be read: unreadable" \
    "$(import_with 0 nudge-ext4-u-u1 > /dev/null; head -n 1 "$T/r/h/ext4-u-u1-digests.tsv" | cut -f 3)" unreadable
is "an import refused: its status and words kept for the check, nothing read, the loop device let go" \
    "$(import_with 1)$(cat "$T/r/h/ext4-u-u1-import.rc") $(cat "$T/r/h/ext4-u-u1-import.out") $(wc -c < "$T/r/h/ext4-u-u1-digests.tsv")" \
    "losetup -r --find --show /img|zpool import -d /dev/loop9 -o readonly=on -o cachefile=none -f -R $T/work/chydu-alt p|losetup -d /dev/loop9|1 said import 0"
rm -f "$T/rig-error.txt"
# Run 51808650175: the export right after the nudges were read back was
# refused as busy, once, and ended the course.
is "an export refused as busy: what held the pool recorded, tried again, then the loop device let go" \
    "$(BUSY=2 import_with 0 | cut -d '|' -f 3-)$(cat "$T/rig-error.txt" 2>/dev/null)" \
    "zpool export p|held 1 1|sleep 1|zpool export p|held 2 2|sleep 2|zpool export p|losetup -d /dev/loop9|"
is "... busy at every try: the rig's error, the last refusal recorded too, zpool's words kept" \
    "$(BUSY=9 import_with 0 | tr '|' '\n' | grep -E '^(held|losetup -d)' | tr '\n' '|')$(cat "$T/rig-error.txt")|$(cat "$T/r/h/ext4-u-u1-import-export.out")" \
    "held 1 1|held 2 2|held 3 4|held 4 8|held 5 -|rig_error: exporting node B's pool (ext4-u-u1) failed (status 1, still busy after 5 refusals)|cannot export 'p': pool is busy"
rm -f "$T/rig-error.txt"
is "... another failure: the rig's error at once" \
    "$(NOT_BUSY="cannot export 'p': I/O error" import_with 0 | cut -d '|' -f 3-)$(cat "$T/rig-error.txt")" \
    "zpool export p|rig_error: exporting node B's pool (ext4-u-u1) failed (status 1)"
rm -f "$T/rig-error.txt"
is "an import that hangs: the course's verdict u1_import, then the rig's error" \
    "$(import_with 124 | cut -d '|' -f 3)|$(cat "$T/rig-error.txt")" \
    "verdict u1_import: the read-only import of node B's head (ext4-u-u1) did not end in 180 s|rig_error: the read-only import of node B's head (ext4-u-u1) did not end: the pool cannot be let go"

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
