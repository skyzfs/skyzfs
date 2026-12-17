#!/bin/bash
# Tests of the course cstart and its control cstartc
# (cache-start-record.sh): the kinds, the refusals at the start, the wait
# for a status word against a fake skyzfsd, the reads with the store
# down, node B's commit onto head, the course's steps in order against
# fakes (the plant on serves 2 to 4 in the control and on none in the
# course, the store down only for serve 3's start, serve 4 left serving),
# a control whose plant the daemon does not offer, and the wiring into
# cut-record.sh, cache_check.py and the workflow. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_start_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-start-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

# The script sourced as cut-record.sh would, with cache-record.sh's names.
src() {
    RECS=""; UPLOAD=1; CSTART_NAMED="cstart cstartc"; S3_DOWN=d; S3_UP=u; CACHE_NAMED=""
    # shellcheck source=tests/kernel/cache-record.sh
    . "$HERE/cache-record.sh"
    # shellcheck source=tests/kernel/cache-start-record.sh
    . "$SCRIPT"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
}

is "the kinds" "$( (src; for c in cstart cstartc chold; do cs_kind "$c" || echo none; done | tr '\n' ' ') )" \
    "plain planted none "
is "a course with no uploads is refused at the start" \
    "$( (RECS=cstart; UPLOAD=0; CSTART_NAMED="cstart cstartc"; S3_DOWN=d; S3_UP=u
         # shellcheck source=tests/kernel/cache-start-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?")" "rc 64"
is "... and one with no store commands" \
    "$( (RECS=cstartc; UPLOAD=1; CSTART_NAMED="cstart cstartc"; S3_DOWN=""; S3_UP=""
         # shellcheck source=tests/kernel/cache-start-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?")" "rc 64"
is "another course is not refused" \
    "$( (RECS=chtags; UPLOAD=0; CSTART_NAMED="cstart cstartc"; S3_DOWN=""; S3_UP=""
         # shellcheck source=tests/kernel/cache-start-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran))" "ran"

# The wait for a status word, against a fake daemon whose status says
# `upload_eviction allowed` from its Nth read on. The clock is a fake:
# SECONDS unset is a plain variable, set to 1000 (so that a count not
# taken from the wait's start shows), and each sleep moves it on by TICK
# s; it moves nowhere else. Bash's own SECONDS counts whole seconds of the
# wall clock, so a wait that read the word at once could still say 1 s
# where a second began between its start and its read (run 50002639803).
# Past the 100th sleep the clock jumps on by 10^6 s, past any limit: a
# wait that would never end ends there, and fails, instead of hanging.
fake_clock() { # TICK
    unset SECONDS; SECONDS=1000; FAKE_SLEEPS=0
    eval "sleep() {
        FAKE_SLEEPS=\$((FAKE_SLEEPS + 1))
        if [ \"\$FAKE_SLEEPS\" -gt 100 ]; then SECONDS=\$((SECONDS + 1000000)); else SECONDS=\$((SECONDS + $1)); fi
    }"
}
mkdir -p "$T/w"
cat > "$T/w/skyzfsd" <<EOF
#!/bin/bash
n=\$(cat "$T/w/n" 2>/dev/null || echo 0); n=\$((n + 1)); echo "\$n" > "$T/w/n"
if [ "\$n" -ge "\$(cat "$T/w/at")" ]; then echo "upload_eviction allowed"; else echo "upload_eviction not_told"; fi
echo "upload_state idle"
EOF
chmod +x "$T/w/skyzfsd"
wait_with() { # at limit
    rm -f "$T/w/n"; echo "$1" > "$T/w/at"
    ( src; CDIR=$T/w; SKYZFSD=$T/w/skyzfsd; fake_clock 1; cs_wait x upload_eviction allowed "$2" )
    echo "$(tr '\n' ' ' < "$T/w/x-wait.tsv")|$(head -n 1 "$T/w/x-status.txt")|reads $(cat "$T/w/n")"
}
is "the wait: the word come at the first read, the seconds it took, the status kept" "$(wait_with 1 10)" \
    "seconds	0 limit	10 |upload_eviction allowed|reads 1"
is "... come at the third read, two sleeps of 1 s from the wait's start" "$(wait_with 3 10)" \
    "seconds	2 limit	10 |upload_eviction allowed|reads 3"
is "... come at the limit's last read, in time" "$(wait_with 11 10)" \
    "seconds	10 limit	10 |upload_eviction allowed|reads 11"
is "the wait: the word not come in its limit, none, the last status kept" "$(wait_with 100000 1)" \
    "seconds	none limit	1 |upload_eviction not_told|reads 3"
is "... a word read past the limit is not taken" "$(wait_with 12 10)" \
    "seconds	none limit	10 |upload_eviction allowed|reads 12"

# The reads with the store down.
mkdir -p "$T/p"
printf '#!/bin/sh\nprintf "lease none\\nupload_eviction not_told\\nupload_state no_lease\\n"\n' > "$T/p/skyzfsd"
chmod +x "$T/p/skyzfsd"
( src; CDIR=$T/p; SKYZFSD=$T/p/skyzfsd; CS_DOWN_S=2; CS_POLL_S=0.2; cs_down_polls )
is "the reads with the store down: a header, then each read's ms, eviction, lease and upload state" \
    "$(head -n 1 "$T/p/b-polls.tsv" | tr '\t' ' ')|$(sed -n 2p "$T/p/b-polls.tsv" | cut -f 2- | tr '\t' ' ')|$([ "$(wc -l < "$T/p/b-polls.tsv")" -gt 4 ] && echo many)" \
    "ms upload_eviction lease upload_state|not_told none no_lease|many"
is "... the check reads them so" \
    "$(python3 -I - "$HERE" "$T/p" <<'EOF'
import os, sys
sys.path.insert(0, sys.argv[1])
import cache_start_check as sc
os.makedirs(os.path.join(sys.argv[2], 'r', 's'), exist_ok=True)
os.replace(os.path.join(sys.argv[2], 'b-polls.tsv'), os.path.join(sys.argv[2], 'r', 's', 'b-polls.tsv'))
print(sc.judge_down(sc.Facts(os.path.join(sys.argv[2], 'r')))[1])
EOF
)" ok

# Node B's commit onto head, guarded by the row: taken again where the row
# moved, the files kept; a row with no cut is a verdict and the rig's
# error.
move_with() { # moves-before-ok row-text
    rm -rf "${T:?}/m"; mkdir -p "$T/m/c"; : > "$T/rig-error.txt"
    ( src; RDIR=$T/m; CDIR=$T/m/c; : > "$CDIR/verdicts.tsv"; acts=0
      eval "$(grep '^rowcut() {' "$CUT")"
      nbrow() { printf '%s\n' "$ROW" > "$RDIR/$1"; }
      ROW=$2
      guarded() { echo "guarded $*" >> "$T/m/calls"; acts=$((acts + 1)); echo moved > "$RDIR/$1"; [ "$acts" -gt "$MOVES" ] || return 6; }
      MOVES=$1; cs_move_head )
    echo "$(cat "$T/m/c/c-moved.rc" 2>/dev/null)|$(wc -l 2>/dev/null < "$T/m/calls")|$(cut -f1 "$T/m/c/verdicts.tsv")|$(head -c 9 "$T/rig-error.txt")"
}
ROW_OK=$(printf 'head\tabc\nrow\t0a0b\t7\t42')
is "node B's commit at once: one act on the row's cut, group past the daemon's" "$(move_with 0 "$ROW_OK")" "0|1||"
is "... the act named the row and a group 1000 past it" "$(cat "$T/m/calls")" "guarded c-moved.txt 0a0b:7:42 move-head --at 0 --group 1042"
is "... the row moved twice: taken again" "$(move_with 2 "$ROW_OK")" "0|3||"
is "... three times: the rig's error" "$(move_with 3 "$ROW_OK")" "6|3||rig_error"
is "... a row with no cut: a verdict and the rig's error" "$(move_with 0 "$(printf 'head\tabc\nrow\tnone')")" "||c_row|rig_error"

# Case w's writes, against a fake dd: twice the share from the status at
# serve 5's start, in MiB, at most the device less 8 MiB; whole blocks by
# O_DIRECT from 4 MiB on with one flush; under its limit; w.tsv kept.
writes_with() { # image-share-status-bound vdev-mb dd-rc
    rm -rf "${T:?}/x"; mkdir -p "$T/x"
    ( src; CDIR=$T/x; VDEV_MB=$2; DEV=/dev/fake; CS_W_S=7; echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
      eval "$(sed -n '/^ct_share() {$/,/^}$/p' "$HERE/cache-tags-record.sh")"
      printf 'cache_bound %s\ncache_used_state %s\n' "$1" $((3 << 20)) > "$CDIR/status-w-start.txt"
      DD=fakedd; fakedd() { echo "$*" > "$T/x/dd"; return "$RC"; }; RC=$3
      lim() { echo "lim $1" > "$T/x/lim"; shift; "$@"; }
      cs_writes )
    echo "$(cat "$T/x/lim")|$(cat "$T/x/dd")|$(tr '\t\n' ': ' < "$T/x/w.tsv" | cut -d' ' -f1,2)"
}
B=$(( (256 << 20) + (3 << 20) + (64 << 20) ))
is "case w: twice the share of 64 MiB, whole blocks by O_DIRECT from 4 MiB, one flush, under its limit" \
    "$(writes_with "$B" 512 0)" \
    "lim 7|if=/dev/urandom of=/dev/fake bs=1M seek=4 count=128 oflag=direct conv=fsync,notrunc status=none|want_mb:128 rc:0"
is "... at most the device less 8 MiB" "$(writes_with $(( (256 << 20) + (3 << 20) + (900 << 20) )) 512 0 | cut -d'|' -f3)" \
    "want_mb:504 rc:0"
is "... no share in the status: the most" "$(writes_with 0 512 0 | cut -d'|' -f3)" "want_mb:504 rc:0"
is "... a writer past its limit is kept as it ended, not the rig's error" "$(writes_with "$B" 512 124 | cut -d'|' -f3)" \
    "want_mb:128 rc:124"
is "... through GNU dd" "$(grep -c '"\$DD" if=/dev/urandom of="\$DEV"' "$SCRIPT")" 1

# The course's steps against fakes.
course_with() { # course help-file
    rm -rf "${T:?}/c"; mkdir -p "$T/c"; : > "$T/c/calls"
    printf '#!/bin/sh\ncat %s\n' "$2" > "$T/c/skyzfsd"; chmod +x "$T/c/skyzfsd"
    ( src; RDIR=$T/c; SKYZFSD=$T/c/skyzfsd; VDEV_MB=512; POOL=skzcut; ZFS_PARAMS=$T/c; UNDER_PARAM=dirty; MNT=$T/c/mnt; mkdir -p "$MNT"
      echo 16777216 > "$T/c/dirty"
      c() { echo "$*" >> "$T/c/calls"; }
      kev_seed() { c seed; }
      zfs_tune() { c "tune $2"; }
      ct_create() { c "create $1"; }
      serve_start() { c "serve $1 ${SERVE_ARGS[*]}"; : > "$RDIR/serve-$1.log"; }
      import_pool() { c import; }
      export_pool() { c export; }
      z() { shift; c "$*"; }
      drain() { c "drain $*"; : > "$RDIR/$1"; }
      cache_stop() { c "stop $1"; }
      cs_wait() { c "wait $*"; }
      kev_read() { c "read $1"; }
      sleep() { :; }
      cs_status() { c "status $1"; }
      under_store() { c "store $1"; }
      cs_down_polls() { c polls; }
      cs_move_head() { c move; }
      cs_writes() { c writes; }
      "rec_$1" )
}
printf '%s\n' 'usage: skyzfsd serve ...' '  [--plant hold-error|no-fallback|no-evict|no-wake|no-start-check|punch-first]' > "$T/help-267"
printf '%s\n' 'usage: skyzfsd serve ...' '  [--plant hold-error|no-fallback|no-evict|no-wake|punch-first]' > "$T/help-old"
course_with cstart "$T/help-267"
is "cstart: seed, D lowered, the volume, serve 1 to rest, then a, b, c and w (the store down, writes, the store back), each restart with no plant" \
    "$(tr '\n' '|' < "$T/c/calls")" \
    "seed|tune 16777216|create 16777216|serve 1 |import|zpool sync skzcut|export|drain drain-1.txt idle 1|stop 1|serve 2 |wait a upload_eviction allowed 60|read a-read|status a-after|stop 2|store down|serve 3 |polls|store up|wait b upload_eviction allowed 240|stop 3|move|serve 4 |wait c upload_state no_descent 60|stop 4|store down|serve 5 |status w-start|writes|status w-after|store up|"
is "... kind and plant recorded, the start plant as the help offers it" \
    "$(cat "$T/c/s/kind.txt" "$T/c/s/plant.txt" "$T/c/s/start-plant.txt" | tr '\n' ' ')" "plain none no-start-check "
course_with cstartc "$T/help-267"
is "cstartc: serves 2 to 5 under --plant no-start-check, serve 1 with none" \
    "$(grep -E '^serve ' "$T/c/calls" | tr '\n' '|')" \
    "serve 1 |serve 2 --plant no-start-check|serve 3 --plant no-start-check|serve 4 --plant no-start-check|serve 5 --plant no-start-check|"
is "... kind and plant recorded" "$(cat "$T/c/s/kind.txt" "$T/c/s/plant.txt" | tr '\n' ' ')" "planted no-start-check "
course_with cstartc "$T/help-old"
is "cstartc on a daemon that offers no such plant: recorded, nothing run" \
    "$(cat "$T/c/s/plant.txt")|$(tr '\n' '|' < "$T/c/calls")" "missing no-start-check|"
course_with cstart "$T/help-old"
is "cstart on such a daemon runs: the start check is the daemon's to have" "$(grep -c '^serve 5 $' "$T/c/calls")" 1
is "the serves' logs and statuses kept beside the course's files" \
    "$(grep -cE '^    (cs_keep [2345]|cp "\$RDIR/serve-[2345].log" "\$CDIR/")$' "$SCRIPT")" 8
is "the seed is ckevict's (every chunk of the base holds data), the volume chtags' create" \
    "$(grep -c '^    kev_seed$' "$SCRIPT")$(grep -c '^    ct_create "\$CS_EXTRA"$' "$SCRIPT")" 11
is "the whole read is ckevict's reader, by O_DIRECT" "$(grep -c '^    kev_read a-read$' "$SCRIPT")" 1
is "the courses by name" "$(grep -cE '^rec_cstart\(\) \{ cs_course cstart; \}$|^rec_cstartc\(\) \{ cs_course cstartc; \}$' "$SCRIPT")" 2
is "the check's plant is cache-record.sh's" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_start_check as c; print(c.PLANT)' "$HERE")" \
    "$(sed -n 's/^CACHE_START_PLANT=//p' "$HERE/cache-record.sh")"

# The wiring.
is "cut-record.sh names them by name only, knows them with the uploads and sources the file after ckevict's" \
    "$(grep -c '^CSTART_NAMED="cstart cstartc"$' "$CUT") $(grep -c 'KNOWN="\$ALL .* \$CSTART_NAMED[ \"]' "$CUT") $(grep -cE '^ALL=.*cstart' "$CUT") $(grep -n -e '^\. "\$HERE/cache-kevict-record.sh"$' -e '^\. "\$HERE/cache-start-record.sh"$' "$CUT" | cut -d: -f2 | tr '\n' ' ')" \
    '1 1 0 . "$HERE/cache-kevict-record.sh" . "$HERE/cache-start-record.sh" '
is "cache_check.py hands them to their check" \
    "$(grep -c "^START_COURSES = ('cstart', 'cstartc')$" "$HERE/cache_check.py") $(grep -c '^        import cache_start_check$' "$HERE/cache_check.py")" "1 1"
is "the workflow runs the tests, says them by name only, not in its default list" \
    "$(grep -c 'run: python3 tests/kernel/test_cache_start_check.py -v$' "$WF") $(grep -c 'run: bash tests/kernel/test_cache_start_record.sh$' "$WF") $(grep -c 'By name: [a-z -]*cstart cstartc [a-z -]*"$' "$WF") $(grep -E 'RECORDINGS:-' "$WF" | grep -c cstart)" \
    "1 1 1 0"

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
