#!/bin/bash
# Tests of the course chydh (cache-hydh-record.sh): its steps in order
# against fakes (the lease taken by another holder before the first serve,
# the cuts taken by a serve with no walk and no uploader, the image's holes
# read after it, the walk by a second serve with no uploader, the device
# read before the write, the write, its state, kill -9, the lease let go,
# the serve that uploads, node B's part, the promotion, one more upload),
# what each step leaves for the check, the wait for the walk's end to be
# decided, and the commits fetched. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_hydh_record.sh
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-hydh-record.sh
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
    . "$HERE/cache-hydu-record.sh"
    # shellcheck source=tests/kernel/cache-hydh-record.sh
    . "$SCRIPT"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
    lim() { shift; "$@"; }
}

round_with() { # HOLES: the image's hole, "START END"
    rm -rf "${T:?}/r" "$T/rig-error.txt"; mkdir -p "$T/r/h" "$T/work"; : > "$T/r/calls"
    ( src; RDIR=$T/r; CDIR=$T/r/h; VDEV_MB=8; SERVE_LOG=$T/r/serve.log; echo "a line" > "$SERVE_LOG"
      : > "$CDIR/rounds.tsv"; HOLES=$1
      c() { echo "$*" >> "$T/r/calls"; }
      hb_head() { c "head $1"; }
      hb_head_drop() { c drop-head; }
      hb_base_chunk() { c "base-chunk $*"; }
      hb_write() { c "write $*"; }
      hb_chunk() { c "chunk $*"; }
      hy_create() { c "create $1"; }
      hy_serve() { c "serve $*"; }
      hy_stop() { c "stop $1"; }
      hy_drop() { c "drop $1"; }
      hy_volume() { c "volume $1"; }
      hy_status() { c "status $1"; }
      hy_wait() { c "wait $1 $2 $3"; }
      hy_poll() { c "poll $1"; }
      hy_vfile() { c "vfile $1"; }
      hy_read() { c "read $1"; }
      hu_nudge() { c "nudge $1"; }
      hu_device() { c "device $1"; }
      hu_drained() { c "drained $1"; }
      hu_nodeb() { c "nodeb $1"; }
      hu_upload() { c "upload $1"; }
      hh_decided() { c "decided $1"; }
      hh_commits() { c "commits $*"; }
      nodeb() { c "$*"; }
      kill_serve() { c kill; }
      python3() {
          case $3 in
              --holes) c holes; printf 'hole\t%s\t%s\n' "${HOLES% *}" "${HOLES#* }" > "$5" ;;
              *) command python3 "$@" ;;
          esac
      }
      sleep() { :; }
      hh_course )
    tr '\n' '|' < "$T/r/calls"
}
M=$((1 << 20))
is "the round, its steps in order" "$(round_with "$((3 * M)) $((6 * M))")" \
    "head ext4|create ext4-h|lease --holder other-node --ttl-s 3600|serve ext4-h-s1 --serve-without-upload|volume ext4-h-volume|nudge ext4-h-u1|status ext4-h-held.txt|stop ext4-h-s1|holes|base-chunk ext4 4|drop-head|serve ext4-h-s2 --hydrate=64 --serve-without-upload|wait ext4-h-hydrated cache_hydrated 2048|decided ext4-h|status ext4-h-hydrated.txt|vfile ext4-h-vfile-hydrated|device ext4-h-u1|write ext4-h 1025 filled|chunk ext4-h-written-chunk 4|status ext4-h-written.txt|kill|vfile ext4-h-vfile-killed|release --holder other-node|serve ext4-h-s3 --hydrate=64|drained ext4-h-u1|nodeb ext4-h-u1|commits ext4-h 4|poll ext4-h|vfile ext4-h-vfile|read ext4-h-read|upload ext4-h-u2|stop ext4-h-s3|drop ext4-h|"
is "... recorded, the chunk and the killed serve's log kept" \
    "$(cat "$T/r/h/rounds.tsv") $(cat "$T/r/h/ext4-h-chunk.txt") $(cat "$T/r/h/ext4-h-s2.log")" "ext4-h	- 4 a line"
is "... the chunk is where the hole is" \
    "$(round_with "$M $((3 * M))" | tr '|' '\n' | grep -E '^(base-chunk|write|chunk|commits)' | tr '\n' '|')" \
    "base-chunk ext4 2|write ext4-h 513 filled|chunk ext4-h-written-chunk 2|commits ext4-h 2|"
is "no chunk whole in a hole: the rig's error, before any walk" \
    "$(round_with "$M $((M + 4096))" | tr '|' '\n' | grep -c hydrate)|$(cat "$T/rig-error.txt")" \
    "0|rig_error: no chunk of the image lies whole in a hole: no block is known to be absent at the cuts"
is "its volume in ext4" "$(grep -c '^    VOL=\$(hy_fsdir ext4)/h$' "$SCRIPT")" 1

# The walk's end, against a fake daemon and its log.
mkdir -p "$T/w"
printf '#!/bin/sh\necho "cache_hydrate $(cat "%s/word")"\n' "$T/w" > "$T/w/skyzfsd"; chmod +x "$T/w/skyzfsd"
decided_with() { # word log-line
    echo "$1" > "$T/w/word"; echo "$2" > "$T/w/log"
    ( src; CDIR=$T/w; SKYZFSD=$T/w/skyzfsd; SERVE_LOG=$T/w/log; VOL=v; RUN=r
      unset SECONDS; SECONDS=1000; sleep() { SECONDS=$((SECONDS + 10)); }
      hh_decided L )
    cat "$T/w/L-decided.txt"
}
is "the walk's end: promoted" "$(decided_with promoted "x")" promoted
is "... waiting for a held cut" \
    "$(decided_with running "skyzfsd: every block is local; the promotion to complete waits for held cut 1, which")" waits
is "... neither in the limit" "$(decided_with running "x")" neither

# The commits, against a fake node B.
A=$(printf 'a%.0s' $(seq 64)); B=$(printf 'b%.0s' $(seq 64)); C=$(printf 'c%.0s' $(seq 64)); D=$(printf 'd%.0s' $(seq 64))
commits_with() { # rc of a get
    rm -rf "${T:?}/r" "$T/rig-error.txt"; mkdir -p "$T/r/h" "$T/work"; : > "$T/r/calls"
    printf 'head\t%s\t3\nrow\tnone\n' "$C" > "$T/r/h/ext4-row.txt"
    ( src; RDIR=$T/r; CDIR=$T/r/h; RC=$1
      cache_log() { printf 'commit\t%s\t%s\t9\t1\ncommit\t%s\t%s\t8\t1\ncommit\t%s\t%s\t7\t1\ncommit\t%s\tnone\t6\t1\n' \
          "$A" "$B" "$B" "$C" "$C" "$D" "$D" > "$CDIR/$1"; }
      nodeb() { echo "$1 $2 ${3:0:4}" >> "$T/r/calls"; cat > /dev/null; return "$RC"; }
      fake_dd() { echo "dd ${2##*/} $4" >> "$T/r/calls"; }
      DD=fake_dd
      hh_commits L 4 )
    tr '\n' '|' < "$T/r/calls"
}
is "the commits: each after the phase's head and no other, from head down, chunk T of each" "$(commits_with 0)" \
    "get --commit aaaa|dd L-commit-1.bin skip=4|get --commit bbbb|dd L-commit-2.bin skip=4|"
is "... listed for the check" "$(cat "$T/r/h/L-commits.tsv")" "1	$A
2	$B"
is "... a get that fails is the rig's error" "$(commits_with 2)$(cut -c1-45 "$T/rig-error.txt")" \
    "get --commit aaaa|rig_error: node B's get of commit aaaaaaaaaaa"

# What the script and the check must agree on.
py() { python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hydh_check as c; print(c.WAITS_LINE)' "$HERE"; }
is "the daemon's words are the check's" "$(sed -n "s/^HH_WAITS_LINE='\(.*\)'\$/\1/p" "$SCRIPT")" "$(py)"
is "... and the daemon's" "$(tr -s ' \n\134' ' ' < "$HERE/../../crates/skyzfs-local/src/inplace/hydrate.rs" | grep -cF "$(py)")" 1

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
