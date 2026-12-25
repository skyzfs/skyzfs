#!/bin/bash
# Tests of the course chydm and the helpers chydl, chydu and chydh share with it
# (cache-hydm-record.sh): the kinds, the refusals at the start, what the
# help offers (hooks.txt and plant.txt), the wait for a count, a write's
# record, round m's steps in order against fakes (the store down after the
# walk's lead, the local read before any write, the writes at the blocks
# the waiting status names, the store back, the reads and the restart; the
# plant on the hydrating serve only), the course's rounds (the control on
# ext4 only and only where the help offers its plant), and the wiring into
# cut-record.sh, cache_check.py and the workflow. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_hydm_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-hydm-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

# The scripts sourced as cut-record.sh would: chyd's first, whose helpers
# these use, then the four.
src() {
    RECS=""; UPLOAD=1; CHYD_NAMED="chyd chydk chydc"; S3_DOWN=d; S3_UP=u; WORK=$T/work
    # shellcheck source=tests/kernel/cache-hyd-record.sh
    . "$HERE/cache-hyd-record.sh"
    # shellcheck source=tests/kernel/cache-hydm-record.sh
    . "$SCRIPT"
    # shellcheck source=tests/kernel/cache-hydl-record.sh
    . "$HERE/cache-hydl-record.sh"
    # shellcheck source=tests/kernel/cache-hydu-record.sh
    . "$HERE/cache-hydu-record.sh"
    # shellcheck source=tests/kernel/cache-hydh-record.sh
    . "$HERE/cache-hydh-record.sh"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
    lim() { shift; "$@"; }
}
started() { # RECS UPLOAD S3_DOWN
    (RECS=$1; UPLOAD=$2; CHYDB_NAMED="chydm chydl chydu chydh"; S3_DOWN=$3; S3_UP=$3; WORK=$T/work
     # shellcheck source=tests/kernel/cache-hydm-record.sh
     . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?"
}

is "the kinds" "$( (src; for c in chydm chydl chydu chydh chyd; do hb_kind "$c" || echo none; done | tr '\n' ' ') )" \
    "outage latency upload held none "
is "a course with no uploads is refused at the start" "$(started chydm 0 d)" "rc 64"
is "... chydl, chydu and chydh too" "$(started chydl 0 d) $(started chydu 0 d) $(started chydh 0 d)" "rc 64 rc 64 rc 64"
is "... one with no store commands" "$(started chydu 1 "")" "rc 64"
is "another course is not refused" "$(started cstart 0 "")" "ran
rc 0"

# What the help offers.
help_with() { # kind help-text -> rc|hooks|plants
    rm -rf "${T:?}/hk"; mkdir -p "$T/hk"
    printf '#!/bin/sh\nprintf "%%s\\n" "usage: skyzfsd ..." %s\n' "$2" > "$T/hk/skyzfsd"; chmod +x "$T/hk/skyzfsd"
    local rc=0
    ( src; CDIR=$T/hk; SKYZFSD=$T/hk/skyzfsd; hb_hooks "$1" ) || rc=$?
    echo "$rc|$(cat "$T/hk/hooks.txt" 2>/dev/null)|$(cat "$T/hk/plant.txt" 2>/dev/null)"
}
H271="'  skyzfsd serve  ... [--hydrate[=MIB]] [--kernel-has-async-delete]' '  [--plant hold-error|no-evict|punch-first]...' '  [--plant promote-map-first|hydrate-evicts|hydrate-overwrites]... (with --hydrate)'"
is "the help of #271: chydm runs, its plant offered" "$(help_with outage "$H271")" "0|ok|offered hydrate-overwrites"
is "... chydl, chydu and chydh run, no plant read" \
    "$(help_with latency "$H271") $(help_with upload "$H271") $(help_with held "$H271")" "0|ok| 0|ok| 0|ok|"
is "a help with --hydrate and no plant: chydm runs, the control recorded missing" \
    "$(help_with outage "'  [--hydrate[=MIB]]'")" "0|ok|missing hydrate-overwrites"
is "a help with no --hydrate: nothing runs" "$(help_with upload "'  [--read-ahead-kib N]'")" "1|missing --hydrate|"
is "a name inside another is not offered" \
    "$(help_with outage "'  [--hydrate[=MIB]]' '  [--plant no-hydrate-overwrites-x]...'")" "0|ok|missing hydrate-overwrites"

# The wait for a count, against a fake daemon whose count grows by 100 a read.
mkdir -p "$T/w"
cat > "$T/w/skyzfsd" <<EOF
#!/bin/bash
n=\$(cat "$T/w/n" 2>/dev/null || echo 0); n=\$((n + 1)); echo "\$n" > "$T/w/n"
echo "cache_hydrate \$(cat "$T/w/word")"
echo "cache_hydrated \$((n * 100))"
EOF
chmod +x "$T/w/skyzfsd"
# The clock is the test's: SECONDS a plain variable from 1000 that each
# sleep moves by TICK, so that a wall-clock second starting between two
# reads does not move it.
until_with() { # word min limit tick
    rm -f "$T/w/n"; echo "$1" > "$T/w/word"
    ( src; CDIR=$T/w; SKYZFSD=$T/w/skyzfsd
      unset SECONDS; SECONDS=1000; eval "sleep() { SECONDS=\$((SECONDS + $4)); }"
      hb_until x cache_hydrated "$2" "$3" )
    echo "$(tr '\n' ' ' < "$T/w/x-wait.tsv")|$(sed -n 2p "$T/w/x-status.txt")"
}
is "the wait for a count: it comes, the status kept" "$(until_with running 300 10 0)" \
    "seconds	0 limit	10 |cache_hydrated 300"
is "... a walk no longer running ends it, none" "$(until_with promoted 300 10 0)" "seconds	none limit	10 |cache_hydrated 100"
is "... not in the limit: none" "$(until_with running 100000000 1 1 | cut -d'|' -f1)" "seconds	none limit	1 "

# A write's record, against a fake dd.
write_with() { # rc
    rm -rf "${T:?}/x"; mkdir -p "$T/x"
    ( src; CDIR=$T/x; DEV=/dev/fake; DD=fakedd
      fakedd() { echo "$*" > "$T/x/dd"; return "$RC"; }; RC=$1
      hb_write L 77 asked )
    echo "$(cat "$T/x/L-writes.tsv")|$(wc -c < "$T/x/L-w77.bin")|$(cut -d' ' -f2- "$T/x/dd")"
}
is "a write: its block, kind and status, its 4 KiB, by O_DIRECT and synced" "$(write_with 0)" \
    "77	asked	0|4096|of=/dev/fake bs=4096 seek=77 count=1 oflag=direct conv=fsync,notrunc status=none"
is "... one that failed: its status" "$(write_with 124 | cut -d'|' -f1)" "77	asked	124"

# Round m against fakes: its steps in order.
round_with() { # function args...
    rm -rf "${T:?}/r"; mkdir -p "$T/r/h"; : > "$T/r/calls"
    ( src; RDIR=$T/r; CDIR=$T/r/h; VDEV_MB=8; HM_P=4; DEV=/dev/fake; : > "$CDIR/rounds.tsv"
      c() { echo "$*" >> "$T/r/calls"; }
      hy_create() { c "create $1"; }
      hy_serve() { c "serve $*"; }
      hy_stop() { c "stop $1"; }
      hy_drop() { c "drop $1"; }
      hy_volume() { c "volume $1"; }
      hy_read() { c "read $1 $(($# - 1)) ${HY_READ_S}"; }
      hy_vfile() { c "vfile $1"; }
      hy_status() { c "status $1"; }
      hy_wait() { c "wait $1 $2 $3"; printf 'cache_hydrate waiting\ncache_hydrate_fetched 192\n' > "$CDIR/$1-status.txt"; }
      hy_poll() { c "poll $1 $2"; }
      hb_until() { c "until $1 $2 $3"; }
      hb_write() { c "write $2 $3"; printf '%s\t%s\t0\n' "$2" "$3" >> "$CDIR/$1-writes.tsv"; }
      hb_chunk() { c "chunk $1 $2"; }
      hb_base_chunk() { c "base-chunk $1 $2"; }
      under_store() { c "store $1"; }
      udevadm() { :; }
      sleep() { :; }
      "$@" )
    tr '\n' '|' < "$T/r/calls"
}
is "round m: serve 1 reads the first half, serve 2 walks past it, the store down, waiting, the local read, the writes, the polls, the store back, the reads, the restart" \
    "$(round_with hm_round xfs)" \
    "create xfs-m|serve xfs-m-s1|volume xfs-m-volume|read xfs-m-part 4 900|status xfs-m-rest.txt|stop xfs-m-s1|serve xfs-m-s2 --hydrate=8|until xfs-m-lead cache_hydrated 3072|store down|wait xfs-m-waiting cache_hydrate waiting|read xfs-m-present 4 120|write 513 present|write 1281 ahead|write 1184 asked|write 1120 asked|write 1056 asked|poll xfs-m-outage 15|status xfs-m-outage-end.txt|store up|poll xfs-m 300|vfile xfs-m-vfile|read xfs-m-read 0 900|chunk xfs-m-chunk-2 2|base-chunk xfs 2|chunk xfs-m-chunk-4 4|base-chunk xfs 4|chunk xfs-m-chunk-5 5|base-chunk xfs 5|stop xfs-m-s2|serve xfs-m-s3|status xfs-m-restart.txt|vfile xfs-m-vfile-restart|read xfs-m-restart-read 0 900|chunk xfs-m-restart-chunk-2 2|chunk xfs-m-restart-chunk-4 4|chunk xfs-m-restart-chunk-5 5|stop xfs-m-s3|drop xfs-m|"
is "... under the plant: mc, on serve 2 alone, recorded with it" \
    "$(round_with hm_round ext4 hydrate-overwrites | tr '|' '\n' | grep -E '^(serve|create)' | tr '\n' '|')$(cat "$T/r/h/rounds.tsv")" \
    "create ext4-mc|serve ext4-mc-s1|serve ext4-mc-s2 --hydrate=8 --plant hydrate-overwrites|serve ext4-mc-s3|ext4-mc	hydrate-overwrites"
is "... its volume in the phase's file system, a directory of its own" "$(grep -c 'VOL=\$(hy_fsdir "\$f")/\${l#"\$f"-}' "$SCRIPT")" 1
is "the check's in-flight figures and plant are the script's" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hydm_check as c; print(c.IN_FLIGHT, c.FETCH_BLOCKS, c.PLANT)' "$HERE")" \
    "$(sed -n 's/^HM_IN_FLIGHT=//p' "$SCRIPT") $(sed -n 's/^HB_FETCH_BLOCKS=//p' "$SCRIPT") $(sed -n 's/^HM_PLANT=//p' "$SCRIPT")"

# The course against fakes: its rounds.
course_with() { # course help-file
    rm -rf "${T:?}/c"; mkdir -p "$T/c"; : > "$T/c/calls"
    printf '#!/bin/sh\ncat %s\n' "$2" > "$T/c/skyzfsd"; chmod +x "$T/c/skyzfsd"
    ( src; RDIR=$T/c; SKYZFSD=$T/c/skyzfsd; VDEV_MB=512; ZFS_PARAMS=$T/c; UNDER_PARAM=dirty; RUN=$T/c/run
      echo 1073741824 > "$T/c/dirty"
      c() { echo "$*" >> "$T/c/calls"; }
      kev_seed() { c seed; }
      zfs_tune() { c "tune $2"; echo "$2" > "$T/c/dirty"; }
      hy_fs_up() { c fs; }
      hb_head() { c "head $1"; }
      hb_head_drop() { c drop; }
      hm_round() { c "m $*"; }
      hl_course() { c latency; }
      hu_course() { c upload; }
      hh_course() { c held; }
      "rec_$1"; echo "gone ${DAEMON_GONE:-no} P ${HM_P:-}" >> "$T/c/calls" )
}
printf '%s\n' 'usage: skyzfsd serve [--hydrate[=MIB]]' '  [--plant promote-map-first|hydrate-evicts|hydrate-overwrites]...' > "$T/help-271"
printf '%s\n' 'usage: skyzfsd serve [--hydrate[=MIB]]' > "$T/help-noplant"
printf '%s\n' 'usage: skyzfsd serve [--read-ahead-kib N]' > "$T/help-old"
course_with chydm "$T/help-271"
is "chydm: the seed, D lowered, the file systems, ext4's round and its control, then xfs's" \
    "$(tr '\n' '|' < "$T/c/calls")" "seed|tune 16777216|fs|head ext4|m ext4|m ext4 hydrate-overwrites|drop|head xfs|m xfs|drop|gone 1 P 256|"
is "... kind, hooks, plant, the size" \
    "$(cat "$T/c/h/kind.txt" "$T/c/h/hooks.txt" "$T/c/h/plant.txt" "$T/c/h/size.txt" | tr '\n' ' ')" \
    "outage ok offered hydrate-overwrites 536870912 "
course_with chydm "$T/help-noplant"
is "... with no plant offered: no control round" "$(tr '\n' '|' < "$T/c/calls")" \
    "seed|tune 16777216|fs|head ext4|m ext4|drop|head xfs|m xfs|drop|gone 1 P 256|"
course_with chydl "$T/help-271"
is "chydl: its course after the seed" "$(tr '\n' '|' < "$T/c/calls" | cut -d'|' -f4-)" "latency|gone 1 P 256|"
course_with chydu "$T/help-271"
is "chydu: its course after the seed" "$(tr '\n' '|' < "$T/c/calls" | cut -d'|' -f4-)" "upload|gone 1 P 256|"
course_with chydh "$T/help-271"
is "chydh: its course after the seed" "$(tr '\n' '|' < "$T/c/calls" | cut -d'|' -f4-)" "held|gone 1 P 256|"
course_with chydm "$T/help-old"
is "a daemon with no --hydrate: recorded, nothing run, the seed's serve left for end()" \
    "$(cat "$T/c/h/hooks.txt")|$(tr '\n' '|' < "$T/c/calls")" "missing --hydrate|gone no P 256|"
is "the courses by name" \
    "$(grep -cE '^rec_chydm\(\) \{ hb_course chydm; \}$' "$SCRIPT") $(grep -cE '^rec_chydl\(\) \{ hb_course chydl; \}$' "$HERE/cache-hydl-record.sh") $(grep -cE '^rec_chydu\(\) \{ hb_course chydu; \}$' "$HERE/cache-hydu-record.sh") $(grep -cE '^rec_chydh\(\) \{ hb_course chydh; \}$' "$HERE/cache-hydh-record.sh")" \
    "1 1 1 1"

# The wiring.
is "cut-record.sh names them by name only, knows them with the uploads and sources them after chyd's, in order" \
    "$(grep -c '^CHYDB_NAMED="chydm chydl chydu chydh"$' "$CUT") $(grep -c 'KNOWN="\$ALL .* \$CHYDB_NAMED[ \"]' "$CUT") $(grep -cE '^ALL=.*chyd[mluh]' "$CUT") $(grep -E '^\. "\$HERE/cache-hyd[mluh]?-record.sh"$' "$CUT" | tr '\n' ' ')" \
    '1 1 0 . "$HERE/cache-hyd-record.sh" . "$HERE/cache-hydm-record.sh" . "$HERE/cache-hydl-record.sh" . "$HERE/cache-hydu-record.sh" . "$HERE/cache-hydh-record.sh" '
is "cache_check.py hands each to its check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c; print(c.HYDB_CHECKS)' "$HERE")" \
    "{'chydm': 'cache_hydm_check', 'chydl': 'cache_hydl_check', 'chydu': 'cache_hydu_check', 'chydh': 'cache_hydh_check'}"
is "... and the check runs" \
    "$(mkdir -p "$T/k/h"; cd "$T/k" && python3 -I "$HERE/cache_check.py" chydl "$T/k" - - 1048576 > /dev/null; cut -f 1,2 "$T/k/results.tsv" | head -n 1)" \
    "rig_error	ERROR"
is "the workflow runs the tests, says them by name only, not in its default list" \
    "$(for t in hydm hydl hydu hydh; do grep -c "run: python3 tests/kernel/test_cache_${t}_check.py -v$" "$WF"; grep -c "run: bash tests/kernel/test_cache_${t}_record.sh$" "$WF"; done | tr '\n' ' ')$(grep -c 'By name: [a-z -]*chyd chydk chydc chydm chydl chydu chydh [a-z -]*"$' "$WF") $(grep -E 'RECORDINGS:-' "$WF" | grep -c chyd)" \
    "1 1 1 1 1 1 1 1 1 0"

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
