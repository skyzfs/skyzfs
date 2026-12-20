#!/bin/bash
# Tests of the courses chyd, chydk and chydc (cache-hyd-record.sh): the
# kinds, the refusals at the start, what the help offers (hooks.txt and
# plant.txt), the wait for a status word and the polls to the promotion
# against a fake skyzfsd, the bound hydration needs found from the
# refusals, the rounds' steps in order against fakes (the plant on the
# hydrating serve only, the store down from round c's hydrating serve to
# after the write, the write at chunk T's block, the armed serve's hook,
# new's promotion after its restart and none after a refused one), the
# courses' rounds (two file systems, the controls on ext4 only and only
# for a plant the help offers), the rig's error judged, and the wiring
# into cut-record.sh, cache_check.py and the workflow. No kernel, no
# daemon.
# Run: bash tests/kernel/test_cache_hyd_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-hyd-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

# The script sourced as cut-record.sh would.
src() {
    RECS=""; UPLOAD=1; CHYD_NAMED="chyd chydk chydc"; S3_DOWN=d; S3_UP=u; WORK=$T/work
    # shellcheck source=tests/kernel/cache-hyd-record.sh
    . "$SCRIPT"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
    lim() { shift; "$@"; }
}
started() { # RECS UPLOAD S3_DOWN
    (RECS=$1; UPLOAD=$2; CHYD_NAMED="chyd chydk chydc"; S3_DOWN=$3; S3_UP=$3; WORK=$T/work
     # shellcheck source=tests/kernel/cache-hyd-record.sh
     . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?"
}

is "the kinds" "$( (src; for c in chyd chydk chydc cstart; do hy_kind "$c" || echo none; done | tr '\n' ' ') )" \
    "plain kill planted none "
is "a course with no uploads is refused at the start" "$(started chyd 0 d)" "rc 64"
is "... the controls too" "$(started chydc 0 d)" "rc 64"
is "... one with no store commands" "$(started chydk 1 "")" "rc 64"
is "another course is not refused" "$(started cstart 0 "")" "ran
rc 0"

# What the help offers.
help_with() { # kind help-text -> rc|hooks|plants
    rm -rf "${T:?}/hk"; mkdir -p "$T/hk"
    printf '#!/bin/sh\nprintf "%%s\\n" "usage: skyzfsd ..." %s\n' "$2" > "$T/hk/skyzfsd"; chmod +x "$T/hk/skyzfsd"
    local rc=0
    ( src; CDIR=$T/hk; SKYZFSD=$T/hk/skyzfsd; hy_hooks "$1" ) || rc=$?
    echo "$rc|$(cat "$T/hk/hooks.txt" 2>/dev/null)|$(cat "$T/hk/plant.txt" 2>/dev/null | tr '\n' ' ')"
}
H271="'  skyzfsd serve  ... [--hydrate[=MIB]] [--kernel-has-async-delete]' '  [--kill-at-promote new|rename|sync|remove] (with --hydrate)' '  [--plant hold-error|no-fallback|no-evict|no-wake|no-start-check|punch-first]...' '  [--plant promote-map-first|hydrate-evicts|hydrate-overwrites]... (with --hydrate)'"
is "the help of #271: chyd runs" "$(help_with plain "$H271")" "0|ok|"
is "... chydk runs" "$(help_with kill "$H271")" "0|ok|"
is "... chydc runs, each plant offered" "$(help_with planted "$H271")" \
    "0|ok|offered hydrate-evicts offered hydrate-overwrites offered promote-map-first "
is "a help with no --hydrate: nothing runs" "$(help_with plain "'  [--read-ahead-kib N] [--stop-limit-s N]'")" \
    "1|missing --hydrate|"
is "a help with --hydrate and no kill point: chyd runs, chydk not" \
    "$(help_with plain "'  [--hydrate[=MIB]]'") $(help_with kill "'  [--hydrate[=MIB]]'")" \
    "0|ok| 1|missing --kill-at-promote|"
is "a help with one plant of three: the control runs, the others recorded missing" \
    "$(help_with planted "'  [--hydrate[=MIB]]' '  [--kill-at-promote new|rename|sync|remove]' '  [--plant no-evict|hydrate-evicts]...'")" \
    "0|ok|offered hydrate-evicts missing hydrate-overwrites missing promote-map-first "
is "... with none: nothing runs" \
    "$(help_with planted "'  [--hydrate[=MIB]]' '  [--kill-at-promote new|rename|sync|remove]' '  [--plant no-evict]...'")" \
    "1|ok|missing hydrate-evicts missing hydrate-overwrites missing promote-map-first "
is "a name inside another is not offered" \
    "$(help_with planted "'  [--hydrate[=MIB]]' '  [--kill-at-promote new|rename|sync|remove]' '  [--plant no-hydrate-evicts-x]...'" | cut -d'|' -f3)" \
    "missing hydrate-evicts missing hydrate-overwrites missing promote-map-first "

# The wait for a status word, and the polls until the promotion, against a
# fake daemon whose status says the word from its Nth read on. The clock is
# a fake: SECONDS unset is a plain variable, set to 1000 (so that a count
# not taken from the wait's start shows), and each sleep moves it on by
# TICK s; it moves nowhere else. Bash's own SECONDS counts whole seconds of
# the wall clock, so a wait that read the word at once could still say 1 s
# where a second began between its start and its read. Past the 100th
# sleep the clock jumps on by 10^6 s, past any limit: a wait or poll that
# would never end on TICK 0 ends there, and fails, instead of hanging.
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
if [ "\$n" -ge "\$(cat "$T/w/at")" ]; then echo "cache_hydrate \$(cat "$T/w/word")"; else echo "cache_hydrate running"; fi
echo "cache_hydrated \$((n * 10))"
echo "cache_evicted 0"
echo "upload_eviction allowed"
EOF
chmod +x "$T/w/skyzfsd"
wait_with() { # at word limit
    rm -f "$T/w/n"; echo "$1" > "$T/w/at"; echo "$2" > "$T/w/word"
    ( src; CDIR=$T/w; SKYZFSD=$T/w/skyzfsd; fake_clock 1; hy_wait x cache_hydrate waiting "$3" )
    echo "$(tr '\n' ' ' < "$T/w/x-wait.tsv")|$(head -n 1 "$T/w/x-status.txt")"
}
is "the wait: the word come at the first read, the seconds it took, the status kept" "$(wait_with 1 waiting 10)" \
    "seconds	0 limit	10 |cache_hydrate waiting"
is "the wait: the word not come in its limit, none, the last status kept" "$(wait_with 100000 waiting 1)" \
    "seconds	none limit	1 |cache_hydrate running"
poll_with() { # at word limit tick
    rm -f "$T/w/n"; echo "$1" > "$T/w/at"; echo "$2" > "$T/w/word"
    ( src; CDIR=$T/w; SKYZFSD=$T/w/skyzfsd; fake_clock "$4"; hy_poll p "$3" )
    echo "$(tr '\n' ' ' < "$T/w/p-wait.tsv")|$(($(wc -l < "$T/w/p-polls.tsv") - 1))|$(head -n 1 "$T/w/p-status.txt")"
}
is "the polls: until promoted, a row each, the word and the status kept" "$(poll_with 3 promoted 10 0)" \
    "seconds	0 word	promoted limit	10 |3|cache_hydrate promoted"
is "... a stop ends them too" "$(poll_with 2 stopped 10 0 | cut -d'|' -f1,2)" "seconds	0 word	stopped limit	10 |2"
is "... none in the limit: none, the last word" "$(poll_with 100000 promoted 1 1 | cut -d'|' -f1)" \
    "seconds	none word	running limit	1 "
is "... the columns are the keys, each row its values" \
    "$(head -n 1 "$T/w/p-polls.tsv" | cut -f 1-3) $(sed -n 2p "$T/w/p-polls.tsv" | cut -f 2,3,9,11)" \
    "ms	cache_hydrate	cache_hydrated running	10	0	allowed"
is "... the check reads them" \
    "$(python3 -I - "$HERE" "$T/w" <<'EOF'
import os, sys
sys.path.insert(0, sys.argv[1])
import cache_hyd_check as hc
os.makedirs(os.path.join(sys.argv[2], 'r', 'h'), exist_ok=True)
os.replace(os.path.join(sys.argv[2], 'p-polls.tsv'), os.path.join(sys.argv[2], 'r', 'h', 'p-polls.tsv'))
rows = hc.Facts(os.path.join(sys.argv[2], 'r')).polls('p')
print(rows[0]['cache_hydrate'], rows[0]['upload_eviction'], rows[0]['cache_hydrated'])
EOF
)" "running allowed 10"

# The bound hydration needs: the create's refusal names the least, the
# serve's refusal at the least names what hydration needs; the larger.
bound_with() { # least needed|ready
    rm -rf "${T:?}/b"; mkdir -p "$T/b"; : > "$T/b/calls"
    ( src; CDIR=$T/b; VOL=$T/b/vol; VDEV_MB=512; RUN=$T/b/run; CACHE_CREATE=(--cache-of-head); UNDER_OPT=--bound
      UNDER_GIVE_SED='s/.*Give --bound \([0-9][0-9]*\) or more.*/\1/p'
      SKYZFSD=$T/b/skyzfsd
      printf '#!/bin/sh\n[ "$1" != help ] || { echo "[--no-encryption]"; exit 0; }\necho "$*" | sed "s/.*--bound/create --bound/" >> %s/calls\nprintf "refused. Give --bound\\n %s or more.\\n"\nexit 2\n' "$T/b" "$1" > "$SKYZFSD"
      chmod +x "$SKYZFSD"
      LEAST=$1; NEED=$2
      hy_create() { echo "made $1 $2" >> "$T/b/calls"; }
      hy_try() {
          echo "try $1 ${*:2}" >> "$T/b/calls"
          if [ "$NEED" = ready ]; then return 0; fi
          printf 'skyzfsd: --hydrate is refused: the bound %s cannot hold every block of the volume: hydrating it\n needs %s bytes (its blocks)\n' "$LEAST" "$NEED" > "$CDIR/$1.log"
          printf 'outcome\tended\nstatus\t1\n' > "$CDIR/$1.tsv"; return 1; }
      hy_stop() { echo "stop $1" >> "$T/b/calls"; }
      hy_drop() { echo "drop $1" >> "$T/b/calls"; }
      hy_bounded x )
    echo "$(tr '\n' '|' < "$T/b/calls")$(tr '\t\n' ': ' < "$T/b/x-bound.tsv")"
}
is "the bound: the least probed, a serve --hydrate there refused with what it needs, made at that" \
    "$(bound_with 300000000 700000000)" \
    "create --bound 4096|made x-least 300000000|try x-needs --hydrate|made x 700000000|least:300000000 needed:700000000 bound:700000000 "
is "... the least holds every block: that serve stopped, made at the least" \
    "$(bound_with 900000000 ready)" \
    "create --bound 4096|made x-least 900000000|try x-needs --hydrate|stop x-needs|drop x-needs|made x 900000000|least:900000000 needed:900000000 bound:900000000 "
is "... a need under the least: the least" "$(bound_with 900000000 700000000 | cut -d'|' -f4,5)" \
    "made x 900000000|least:900000000 needed:700000000 bound:900000000 "

# The rounds against fakes: their steps in order.
round_with() { # function args...
    rm -rf "${T:?}/r"; mkdir -p "$T/r/h"; : > "$T/r/calls"
    ( src; RDIR=$T/r; CDIR=$T/r/h; VDEV_MB=8; HY_T=4; HY_ABSENT_MB=3; DEV=/dev/fake; DD=fakedd; : > "$CDIR/rounds.tsv"
      SERVE_LOG=$T/r/serve.log; : > "$SERVE_LOG"
      c() { echo "$*" >> "$T/r/calls"; }
      fakedd() { c "dd $*"; }
      hy_bounded() { c "bounded $1"; }
      hy_create() { c "create $1"; }
      hy_serve() { c "serve $*"; }
      hy_try() { c "try $*"; [ "$1" != "${TRY_FAILS:-}" ]; }
      hy_stop() { c "stop $1"; }
      hy_drop() { c "drop $1"; }
      hy_volume() { c "volume $1"; }
      hy_read() { c "read $1 $(($# - 1))"; [ "$1" != "${READ_ARGS:-}" ] || echo "${*:2}" > "$T/r/read-args"; }
      hy_chunk() { c "chunk $1"; }
      hy_vfile() { c "vfile $1"; }
      hy_status() { c "status $1"; }
      hy_wait() { c "wait $1 $2 $3"; }
      hy_poll() { c "poll $1 $2"; }
      hy_base() { c "base $1"; }
      kev_nudge() { c "nudge $1"; }
      drain() { c "drain $*"; echo "upload_state idle" > "$RDIR/$1"; }
      under_store() { c "store $1"; }
      udevadm() { :; }
      python3() { c "python3 ${*:3:1}"; }
      serve_end() { SERVE_RC=137; SERVE_PID=""; }
      sleep() { :; }
      kill() { return 1; }
      "$@" )
    tr '\n' '|' < "$T/r/calls"
}
is "round a: bounded, serve 1 commits a cut, reads every chunk but HY_ABSENT_MB and rests, head read again, serve 2 hydrates until promoted, its reads, the restart's" \
    "$(round_with hy_round_a xfs)" \
    "bounded xfs-a|serve xfs-a-s1|volume xfs-a-volume|nudge xfs-a|drain xfs-a-drain.txt idle 1|read xfs-a-part 5|status xfs-a-rest.txt|stop xfs-a-s1|base xfs-a|serve xfs-a-s2 --hydrate=1|poll xfs-a 300|vfile xfs-a-vfile|read xfs-a-read 0|status xfs-a-after.txt|stop xfs-a-s2|serve xfs-a-s3|status xfs-a-restart.txt|vfile xfs-a-vfile-restart|read xfs-a-restart-read 0|python3 --holes|stop xfs-a-s3|drop xfs-a|"
is "... under a plant: on serve 2 alone, the round recorded with it" \
    "$(round_with hy_round_a ext4 hydrate-evicts | tr '|' '\n' | grep '^serve' | tr '\n' '|')$(cat "$T/r/h/rounds.tsv")" \
    "serve ext4-a-s1|serve ext4-a-s2 --hydrate=1 --plant hydrate-evicts|serve ext4-a-s3|ext4-a	hydrate-evicts"
is "... by default under 5 % of the course's 512 MiB volume left absent: the walk begins near the share" \
    "$( (src; echo $((HY_ABSENT_MB * 100 < 512 * 5)) "$HY_RATE_A") )" "1 1"
is "... the drain's record kept with the round's files" "$(cat "$T/r/h/ext4-a-drain.txt" 2>&1)" "upload_state idle"
is "... serve 1 reads the first chunks and the last, not the HY_ABSENT_MB before it" \
    "$(READ_ARGS=xfs-a-part round_with hy_round_a xfs > /dev/null; cat "$T/r/read-args")" "0 1 2 3 7"
is "... its volume in the phase's file system" "$(grep -c '^    VOL=\$(hy_fsdir "\$f")/a$' "$SCRIPT")" 1
is "round c: serve 1 reads every chunk but T, the store down, serve 2 hydrates, waiting, the write, the store back, promoted" \
    "$(round_with hy_round_c ext4)" \
    "create ext4-c|serve ext4-c-s1|volume ext4-c-volume|read ext4-c-part 7|status ext4-c-rest.txt|stop ext4-c-s1|store down|serve ext4-c-s2 --hydrate|wait ext4-c-waiting cache_hydrate waiting|dd if=$T/r/h/ext4-c-written.bin of=/dev/fake bs=4096 seek=1025 count=1 oflag=direct conv=fsync,notrunc status=none|status ext4-c-after-write.txt|store up|poll ext4-c 300|chunk ext4-c-chunk|vfile ext4-c-vfile|read ext4-c-read 0|stop ext4-c-s2|serve ext4-c-s3|status ext4-c-restart.txt|chunk ext4-c-restart-chunk|read ext4-c-restart-read 0|stop ext4-c-s3|drop ext4-c|"
is "... the write's 4 KiB and its status kept" "$(wc -c < "$T/r/h/ext4-c-written.bin") $(cat "$T/r/h/ext4-c-write.rc")" "4096 0"
is "... under a plant: on serve 2 alone" \
    "$(round_with hy_round_c ext4 hydrate-overwrites | tr '|' '\n' | grep '^serve' | tr '\n' '|')" \
    "serve ext4-c-s1|serve ext4-c-s2 --hydrate --plant hydrate-overwrites|serve ext4-c-s3|"
is "... T is the middle chunk of the volume" "$(grep -c '^    HY_T=\$((VDEV_MB / 2))$' "$SCRIPT")" 1
is "the kill at sync: armed, ended by its hook, the restart's reads" \
    "$(round_with hy_round_k xfs sync)" \
    "create xfs-sync|try xfs-sync-armed --hydrate=64 --kill-at-promote sync|vfile xfs-sync-vfile-killed|try xfs-sync-restart|status xfs-sync-restart-status.txt|vfile xfs-sync-vfile-restart|read xfs-sync-read 0|stop xfs-sync-restart|drop xfs-sync|"
is "... how it ended" "$(tr '\t\n' ': ' < "$T/r/h/xfs-sync-kill.tsv")" "status:137 how:hook "
is "the kill at new: then serve --hydrate until promoted" \
    "$(round_with hy_round_k ext4 new | tr '|' '\n' | sed -n '/^stop ext4-new-restart/,$p' | tr '\n' '|')" \
    "stop ext4-new-restart|serve ext4-new-promote-s --hydrate|poll ext4-new-promote 120|vfile ext4-new-vfile-promote|stop ext4-new-promote-s|drop ext4-new|"
is "... under promote-map-first, the restart refused: nothing more but the drop" \
    "$(TRY_FAILS=ext4-new-restart round_with hy_round_k ext4 new promote-map-first)" \
    "create ext4-new|try ext4-new-armed --hydrate=64 --kill-at-promote new --plant promote-map-first|vfile ext4-new-vfile-killed|try ext4-new-restart|drop ext4-new|"
is "an armed serve that ended before it was ready: early" \
    "$(TRY_FAILS=ext4-remove-armed round_with hy_round_k ext4 remove >/dev/null; sed -n 's/^how\t//p' "$T/r/h/ext4-remove-kill.tsv")" early

# The courses against fakes: their rounds.
course_with() { # course help-file
    rm -rf "${T:?}/c"; mkdir -p "$T/c"; : > "$T/c/calls"
    printf '#!/bin/sh\ncat %s\n' "$2" > "$T/c/skyzfsd"; chmod +x "$T/c/skyzfsd"
    ( src; RDIR=$T/c; SKYZFSD=$T/c/skyzfsd; VDEV_MB=512; ZFS_PARAMS=$T/c; UNDER_PARAM=dirty; RUN=$T/c/run
      echo 1073741824 > "$T/c/dirty"
      c() { echo "$*" >> "$T/c/calls"; }
      kev_seed() { c seed; }
      zfs_tune() { c "tune $2"; echo "$2" > "$T/c/dirty"; }
      hy_fs_up() { c fs; }
      hy_base() { c "base $1"; }
      hy_round_a() { c "a $*"; }
      hy_round_c() { c "c $*"; }
      hy_round_k() { c "k $*"; }
      "rec_$1"; echo "gone ${DAEMON_GONE:-no}" >> "$T/c/calls" )
}
printf '%s\n' 'usage: skyzfsd serve [--hydrate[=MIB]]' '  [--kill-at-promote new|rename|sync|remove]' \
    '  [--plant promote-map-first|hydrate-evicts|hydrate-overwrites]...' > "$T/help-271"
printf '%s\n' 'usage: skyzfsd serve [--hydrate[=MIB]]' '  [--kill-at-promote new|rename|sync|remove]' \
    '  [--plant hydrate-overwrites]...' > "$T/help-one"
printf '%s\n' 'usage: skyzfsd serve [--read-ahead-kib N]' > "$T/help-old"
course_with chyd "$T/help-271"
is "chyd: the seed, D lowered, the file systems, then rounds c and a (whose cut moves head: last) on ext4 and on xfs" \
    "$(tr '\n' '|' < "$T/c/calls")" "seed|tune 16777216|fs|base ext4|c ext4|a ext4|base xfs|c xfs|a xfs|gone 1|"
is "... kind, hooks, the size and D before and after" \
    "$(cat "$T/c/h/kind.txt" "$T/c/h/hooks.txt" "$T/c/h/size.txt" "$T/c/h/dirty-0.txt" "$T/c/h/dirty.txt" | tr '\n' ' ')" \
    "plain ok 536870912 1073741824 16777216 "
course_with chydk "$T/help-271"
is "chydk: each point on ext4 and on xfs" "$(tr '\n' '|' < "$T/c/calls")" \
    "seed|tune 16777216|fs|base ext4|k ext4 new|k ext4 rename|k ext4 sync|k ext4 remove|base xfs|k xfs new|k xfs rename|k xfs sync|k xfs remove|gone 1|"
course_with chydc "$T/help-271"
is "chydc: on ext4, c under hydrate-overwrites, the kill at new under promote-map-first, a (last) under hydrate-evicts" \
    "$(tr '\n' '|' < "$T/c/calls")" \
    "seed|tune 16777216|fs|base ext4|c ext4 hydrate-overwrites|k ext4 new promote-map-first|a ext4 hydrate-evicts|gone 1|"
course_with chydc "$T/help-one"
is "... with one plant offered: its round alone" "$(tr '\n' '|' < "$T/c/calls")" \
    "seed|tune 16777216|fs|base ext4|c ext4 hydrate-overwrites|gone 1|"
course_with chyd "$T/help-old"
is "a daemon with no --hydrate: recorded, nothing run, the seed's serve left for end()" \
    "$(cat "$T/c/h/hooks.txt")|$(tr '\n' '|' < "$T/c/calls")" "missing --hydrate|gone no|"
is "the courses by name" \
    "$(grep -cE '^rec_chyd\(\) \{ hy_course chyd; \}$|^rec_chydk\(\) \{ hy_course chydk; \}$|^rec_chydc\(\) \{ hy_course chydc; \}$' "$SCRIPT")" 3
is "the seed is ckevict's (every chunk of the base but the labels' holds data)" "$(grep -c '^    kev_seed$' "$SCRIPT")" 1
is "the reads are ckevict's reader, by O_DIRECT, and node B's image read whole" \
    "$(grep -c 'cache_kevict_check.py" --read "\$DEV"' "$SCRIPT") $(grep -c 'cache_kevict_check.py" --read "\$img" .* --no-direct' "$SCRIPT")" "1 1"
is "the check's plants and kill points are the script's" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hyd_check as c; print(" ".join(c.CONTROLS), " ".join(c.POINTS))' "$HERE")" \
    "$(sed -n 's/^HY_PLANTS="\(.*\)"$/\1/p' "$SCRIPT") $(sed -n 's/^HY_POINTS=\${CUT_HY_POINTS:-\(.*\)}$/\1/p' "$SCRIPT")"
is "the check's block of chunk T is the script's" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hyd_check as c; print(c.T_BLOCK)' "$HERE")" \
    "$(sed -n 's/^HY_T_BLOCK=//p' "$SCRIPT")"

# The rig's error: the message kept, the check run on what was done.
judged_with() { # check-rc
    rm -rf "${T:?}/j"; mkdir -p "$T/j/h"; : > "$T/j/recordings.tsv"
    ( src; RDIR=$T/j; CDIR=$T/j/h; OUT=$T/j; NAME=chyd; VDEV_MB=512
      CHECK="fakecheck"; fakecheck() { echo "check $*" > "$T/j/check"; return "$RC"; }; RC=$1
      hy_judged "node B's get failed" ) && echo "rc 0" || echo "rc $?"
}
is "the rig's error: the check judges what was done, its verdict kept" "$(judged_with 1)" "rc 1"
is "... none: the rig's" "$(judged_with 0) $(cat "$T/j/h/rig-error.txt")|$(cat "$T/j/check")" \
    "rc 2 node B's get failed|check chyd $T/j - - 536870912"

# The wiring.
is "cut-record.sh names them by name only, knows them with the uploads and sources the file after crebase's" \
    "$(grep -c '^CHYD_NAMED="chyd chydk chydc"$' "$CUT") $(grep -c 'KNOWN="\$ALL .* \$CHYD_NAMED[ \"]' "$CUT") $(grep -cE '^ALL=.*chyd' "$CUT") $(grep -n -e '^\. "\$HERE/cache-rebase-record.sh"$' -e '^\. "\$HERE/cache-hyd-record.sh"$' "$CUT" | cut -d: -f2 | tr '\n' ' ')" \
    '1 1 0 . "$HERE/cache-rebase-record.sh" . "$HERE/cache-hyd-record.sh" '
is "cache_check.py hands them to their check" \
    "$(grep -c "^HYD_COURSES = ('chyd', 'chydk', 'chydc')$" "$HERE/cache_check.py") $(grep -c '^        import cache_hyd_check$' "$HERE/cache_check.py")" "1 1"
is "the workflow runs the tests, says them by name only, not in its default list" \
    "$(grep -c 'run: python3 tests/kernel/test_cache_hyd_check.py -v$' "$WF") $(grep -c 'run: bash tests/kernel/test_cache_hyd_record.sh$' "$WF") $(grep -c 'By name: [a-z -]*chyd chydk chydc [a-z -]*"$' "$WF") $(grep -E 'RECORDINGS:-' "$WF" | grep -c chyd)" \
    "1 1 1 0"
is "the workflow installs xfsprogs (mkfs.xfs)" "$(grep -c 'apt-get install .*xfsprogs' "$WF")" 1

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
