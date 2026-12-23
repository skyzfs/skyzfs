#!/bin/bash
# Tests of the course cunder (cache-under-record.sh): its runs of create
# and clone against a fake skyzfsd and a fake bucket, judged by the check
# (cache_under_check.py) as the rig would; a fake that accepts a bound
# under the floor, one that writes to the bucket as it refuses, one with
# no --bound at all, and a start that ends after the raise, each caught;
# the order of the course's steps, on which the check's premises rest;
# a run again of a clone with its own bound refused after the raise, or
# with another bound taken, each caught; and the wiring into
# cut-record.sh and cache_check.py. No kernel, no
# daemon.
# Run: bash tests/kernel/test_cache_under_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-under-record.sh
CUT=$HERE/cut-record.sh
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

SIZE=$((512 << 20))
D=$((16 << 20))
F=$((48 << 20))
C=$((256 << 20))
S=$(((3 << 20) + 12345))
M=$((F + C + S + (1 << 20)))

# A fake skyzfsd, as #241 behaves: create and clone refuse a bound under
# M with its words and exit 2, and make DIR (its file volume records the
# bound, and an entry goes in the fake bucket) at M or more, or with no
# bound. A clone into a directory that holds its volume is taken (exit 0,
# nothing changed) with the bound it records, and refused with exit 2 and
# the other bound's words with another. FAKE=accepts makes under M too;
# FAKE=spills refuses but puts an object in the bucket first;
# FAKE=nobound knows no --bound (a usage error, exit 2); FAKE=recheck
# checks a run again against the least at the value now (FAKE_M_NOW), as
# #241 did before its review; FAKE=anybound takes a run again whatever
# its bound and writes the bound given. serve says ready on a fake device
# unless FAKE_SERVE=end.
cat > "$T/skyzfsd" <<'EOF'
#!/bin/bash
cmd=$1; shift
bound=none; dir=""; vol=""
while [ $# -gt 0 ]; do
    case $1 in
    --bound) [ "$FAKE" != nobound ] || { echo "skyzfsd $cmd: unknown option --bound" >&2; exit 2; }; bound=$2; shift ;;
    --dir) dir=$2; shift ;;
    --volume) vol=$2; shift ;;
    esac
    shift
done
said() { if [ "$1" = none ]; then echo "no --bound"; else echo "--bound $1"; fi; }
under() { # BOUND LEAST
    printf '%s\n' "skyzfsd $cmd: --bound $1 is under the least this node allows, $2 bytes:" \
        "the floor $FAKE_F (3 x zfs_dirty_data_max $FAKE_D, in 4 MiB regions), the copies' bound $FAKE_C," \
        "the state $FAKE_S and the labels 1048576. Give --bound $2 or more, or lower" \
        "zfs_dirty_data_max on this node. Nothing was made." >&2
    exit 2
}
case $cmd in
create|clone)
    if [ "$cmd" = clone ] && [ -f "$dir/volume" ]; then
        recorded=$(cat "$dir/volume")
        if [ "$FAKE" = recheck ] && [ "$recorded" = "$bound" ] && [ "$bound" != none ] && [ "$bound" -lt "$FAKE_M_NOW" ]; then
            under "$bound" "$FAKE_M_NOW"
        fi
        if [ "$recorded" != "$bound" ] && [ "$FAKE" != anybound ]; then
            r=$(said "$recorded"); g=$(said "$bound")
            echo "skyzfsd: $dir holds this clone's volume, made with $r, and this command gives $g: a clone's bound" \
                "is set when its volume is made, and running the command again does not change it. Run it with $r" \
                "to take the volume as it is, or delete the clone (skyzfsd delete --clone ... --dir $dir) and" \
                "clone it again with $g. Nothing was done" >&2
            exit 2
        fi
        [ "$FAKE" != anybound ] || echo "$bound" > "$dir/volume"
        echo "cloned $vol (found as a clone left it)"; exit 0
    fi
    if [ "$bound" != none ] && [ "$bound" -lt "$FAKE_M" ] && [ "$FAKE" != accepts ]; then
        [ "$FAKE" != spills ] || echo "b/$vol/spilled-$bound/xl.meta" >> "$FAKE_BUCKET"
        under "$bound" "$FAKE_M"
    fi
    mkdir -p "$dir"; echo "$bound" > "$dir/volume"
    echo "b/$vol-$cmd-$bound/xl.meta" >> "$FAKE_BUCKET"
    echo "${cmd}d $vol" ;;
serve)
    [ "$FAKE_SERVE" != end ] || { echo "skyzfsd serve: refused" >&2; exit 4; }
    echo "serving device 7 (taken over)" >&2
    echo "ready $FAKE_DEV"
    exec sleep 1000 ;;
status) printf 'cut_state x\ncache_under_floor %s\n' "$FAKE_UNDER" ;;
esac
EOF
chmod +x "$T/skyzfsd"
export FAKE_M=$M FAKE_M_NOW=$((M * 16)) FAKE_F=$F FAKE_D=$D FAKE_C=$C FAKE_S=$S FAKE_BUCKET=$T/bucket FAKE_DEV=$T/dev FAKE_UNDER=1

# FAKE [FAKE_SERVE]: the runs of UNDER_CASES against the fake into
# $T/r/u, then the check's lines for them (KEY VERDICT, one a line, in
# $T/r/lines) and its starts (start-K.txt).
run_course() {
    rm -rf "${T:?}/r" "$T/w"; mkdir -p "$T/r/u" "$T/w"
    : > "$T/bucket"
    (
        set -euo pipefail
        RECS=""; UPLOAD=1
        # shellcheck source=tests/lib/lim.sh
        . "$HERE/../lib/lim.sh"
        # shellcheck source=tests/kernel/cache-under-record.sh
        . "$SCRIPT"
        eval "$(sed -n '/^serve_end() {$/,/^}$/p' "$CUT")"
        export FAKE=$1 FAKE_SERVE=${2:-}
        RDIR=$T/r; CDIR=$T/r/u; WORK=$T/w; VOL=$T/w/vol; RUN=$T/w/run; NAME=cunder
        SKYZFSD=$T/skyzfsd; VDEV_MB=512; CLONE_T=ct; S3_ENDPOINT=e; S3_BUCKET=b
        CACHE_CREATE=(--cache-of-head); S3_LIST="cat $T/bucket"; UNDER_READY_S=2
        log() { :; }
        rig_error() { echo "rig_error: $*" >> "$T/r/rig-error.txt"; exit 2; }
        nodeb() { printf 'pin\tnone\n'; }
        : > "$T/dev"
        echo "$SIZE" > "$CDIR/size.txt"
        echo "$D" > "$CDIR/dirty-low.txt"
        under_runs low
        under_runs raised
        # A block device is what serve's ready names; a file stands in.
        under_serve_test() {
            sed -e 's/\[ -b "\$DEV" \]/[ -e "$DEV" ]/' -e 's|\\/dev\\/ublkb\[0-9\]\*|[^ ]*|' <<< "$(declare -f under_serve)"
        }
        eval "$(under_serve_test)"
        if [ "$(cat "$CDIR/run-crat.rc" 2>/dev/null)" = 0 ]; then
            under_serve 2 || true
            [ -z "$SERVE_PID" ] || { kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null || true; }
        fi
    ) > "$T/r/out" 2>&1
    echo $? > "$T/r/rc"
    python3 -I - "$HERE" "$T/r/u" "$SIZE" "$D" > "$T/r/lines" 2>&1 <<'EOF'
import sys
sys.path.insert(0, sys.argv[1])
import cache_under_check as uc
runs = {label: uc.run_facts(sys.argv[2], label) for label in uc.CASES}
for key, verdict, _ in uc.judge_runs(runs, int(sys.argv[3]), int(sys.argv[4]), list(uc.CASES), raised=1):
    print(key, verdict)
EOF
}
verdict() { awk -v k="$1" '$1 == k { print $2 }' "$T/r/lines"; }
not_ok() { awk '$2 != "ok" { printf "%s=%s ", $1, $2 }' "$T/r/lines"; }

run_course good
is "a daemon as the note says: the course ends 0" "$(cat "$T/r/rc")" 0
is "a daemon as the note says: every line of the runs ok" "$(not_ok)" ""
is "the runs: probes at 4096, M - 1 refused, M made, none made, then M, M + 4096, none and M again" \
    "$(for c in crprobe clprobe clunder clat clfree crunder crat clagain clother clnone clextra; do sed -n 2p "$T/r/u/run-$c.args"; done | tr '\n' ' ')" \
    "4096 4096 $((M - 1)) $M none $((M - 1)) $M $M $((M + 4096)) none $M "
is "the create at the least is the volume served; the clones made stay in their directories" \
    "$(sed -n 3p "$T/r/u/run-crat.args")|$(cd "$T/w" && find . -maxdepth 1 -name 'u-*' | sort | tr '\n' ' ')" \
    "$T/w/vol|./u-clat ./u-clfree "
is "a run again is in its clone's directory, with its volume" \
    "$(for c in clagain clextra; do sed -n '3,4p' "$T/r/u/run-$c.args"; done | tr '\n' ' ')" \
    "$T/w/u-clat clu-clat-cunder $T/w/u-clfree clu-clfree-cunder "
is "the clones are named apart" "$(grep -o 'clu-cl[a-z]*-cunder' "$T/bucket" | sort -u | tr '\n' ' ')" \
    "clu-clat-cunder clu-clfree-cunder "
is "a run again keeps the digests of its clone's files on both sides" \
    "$(grep -c ' ./volume$' "$T/r/u/run-clother.sum.before" "$T/r/u/run-clother.sum.after" | cut -d: -f2 | tr '\n' ' ')" "1 1 "
is "serve 2 came ready and its status has the key" \
    "$(cat "$T/r/u/start-2.txt")|$(grep -c '^cache_under_floor 1$' "$T/r/u/status-2.txt")" "ready|1"

run_course accepts
is "a daemon that accepts a bound under the floor: each refusal FAILED" \
    "$(verdict refused_crprobe) $(verdict refused_clprobe)" "FAILED FAILED"
is "... and what it made is caught as left behind" \
    "$(verdict nothing_made_crprobe) $(verdict nothing_made_clprobe)" "FAILED FAILED"
is "... and with no words the runs at the least are not made" \
    "$(cat "$T/r/u/run-crunder.skipped" "$T/r/u/run-crat.skipped" | wc -l)|$(verdict made_crat)" "2|INFO"

run_course spills
is "a refusal that writes to the bucket first: nothing_made FAILED, the words ok" \
    "$(verdict nothing_made_crunder) $(verdict refused_crunder) $(verdict least_crunder)" "FAILED ok ok"

run_course nobound
is "a daemon with no --bound: its usage error, exit 2 with nothing made, is not taken for the refusal" \
    "$(verdict refused_crprobe) $(verdict refused_clprobe) $(verdict nothing_made_crprobe)" "FAILED FAILED ok"

run_course recheck
is "a run again with its own bound checked against the least now: caught" \
    "$(verdict again_clagain) $(verdict unchanged_clagain)" "FAILED ok"
is "... the others still refused for their bound" \
    "$(verdict refused_clother) $(verdict refused_clnone)" "ok ok"

run_course anybound
is "a run again that takes any bound and rewrites it: each refusal and its change caught" \
    "$(verdict refused_clother) $(verdict unchanged_clother) $(verdict refused_clnone) $(verdict refused_clextra)" \
    "FAILED FAILED FAILED FAILED"
is "... and the run again with its own bound is ok" "$(verdict again_clagain)" "ok"

run_course good end
is "a start refused after the raise: start-2 says how it ended" "$(cat "$T/r/u/start-2.txt")" "ended 4"

# The bucket with no CUT_S3_LIST: 127, which the check reads as the rig's.
(
    RECS=""; UPLOAD=1
    # shellcheck source=tests/kernel/cache-under-record.sh
    . "$SCRIPT"
    CDIR=$T; S3_LIST=""
    under_bucket nolist.txt
)
is "no CUT_S3_LIST: the listing's status 127" "$(cat "$T/nolist.txt.rc")" 127

# The files at rest: each length, absent where there is no file, and the
# status taken between the two reads.
(
    RECS=""; UPLOAD=1
    # shellcheck source=tests/kernel/cache-under-record.sh
    . "$SCRIPT"
    CDIR=$T/rest; VOL=$T/rest/vol; RUN=$T/rest/run; UNDER_REST_S=0
    mkdir -p "$VOL"
    head -c 8192 /dev/zero > "$VOL/copies.img"; head -c 4096 /dev/zero > "$VOL/present.map"
    printf '#!/bin/sh\necho "cache_used_copies $(stat -c %%s %s/copies.img)"\n' "$VOL" > "$T/rest/skyzfsd"
    chmod +x "$T/rest/skyzfsd"; SKYZFSD=$T/rest/skyzfsd
    under_at_rest
)
is "at rest: the lengths of the three files, absent where none" "$(tr '\n' ' ' < "$T/rest/sizes-a.txt")" \
    "copies.img 8192 present.map 4096 intent.map absent "
is "at rest: the second read as the first, and the status between" \
    "$(cmp -s "$T/rest/sizes-a.txt" "$T/rest/sizes-b.txt" && echo same) $(cat "$T/rest/status-sizes.txt")" \
    "same cache_used_copies 8192"

# The work with the store down: under_work never brings the store back.
# It stays down until the writer has ended and the course (rec_cunder)
# has read the status it judges; a read from the bytes on that says not
# past leaves it down (bringing it back there is a planted fault below).
# A writer with no status read that says past (past yes) by UNDER_DOWN_S
# is the rig's error, the writer stalled (not premise_past), with the
# store still down; a writer not ended at UNDER_WORK_S is the verdict.
# All of it runs on the test's own clock (under_now, below), so that what
# a run prints does not depend on how fast the machine is. Seconds here
# are that clock's unless they are said to be real.
# FAST: the fake dd's seconds a file (0.05 at least); UP_S: the seconds CUT_S3_UP takes
# (0 by default); PAST: the statuses that read not past the bound before
# one that reads past it (never: none does; bound: each reads
# cache_past_bound 1 and no overshoot; nocount: none has
# cache_overshoot_max; 0 by default); PAST_S: UNDER_PAST_S (WORK_S - 1
# by default). A numeric PAST counts the writer's reads only (the fake
# dd marks the writer's process); the course's reads in the background
# read not past. WSCRIPT, where set, is the course's file to source (a
# mutant); WANT, the writer's bytes (8 MiB, two files, by default);
# SLOW="N S": each file after the Nth takes S seconds; HOLD=N: the Nth
# file never ends (a writer held with the pool); LATE=N: the Nth file
# ends 2 s after the course has told the writer to stop, and writes the
# second it ended to $T/wk/late; LAG: real seconds the first file takes
# more, and LAG_READ, each status read (a slow machine); GATE="N R": the Nth
# file waits until the course has made R status reads, or has told the
# writer to stop, and each file after it until the course has polled
# twice with work-read-s.txt there (it has seen the first read not
# past); FIG=1: a numeric PAST's statuses carry the trail's figures, as
# never's; PROBE=1: the second file opens work-written.txt and
# work-files.txt and keeps them open, and the third writes to
# $T/wk/probe what those descriptors read, then what the names read;
# STOP_S: UNDER_STOP_S (60 by default); CAT_WAIT=1: the course's read of
# work-checks.txt returns only once the writer has made one more status
# read or has ended; ZSYNC_HANG: the seconds a sync after the status
# said past takes; TRAIL_S: UNDER_TRAIL_S (1000 by default: no read
# before the bytes); MARK=want-s or read-s: the writer is held inside its
# write of work-MARK.txt (the name there and empty where it writes in
# place, before the rename where it writes aside) until it is told to
# stop ($T/wk/marking says it was); BETWEEN=1: the first of the two marks
# (want-s, read-s) that the course reads returns, with what it read, once
# the writer has written both; READ_S: the seconds each of the writer's
# status reads takes (0 by default). The course's clock starts at 1000 s.
# Prints the calls of the store and the course's verdicts and rig
# errors, then work.tsv's store and ended. $T/wk/reads has the store's
# steps and each status read with the files written by then, in order.
#
# The clock is $T/wk/clock, in ms, and moves only while the course sleeps:
# when everything else waits, the course's sleep moves it to the next
# second at which somebody wakes, the writer before the course where both
# wake then. The writer and the course therefore take turns and never run
# at once, and a status read in the background ends before the clock
# moves. $T/wk/wake is when the writer wakes: at or before the clock while
# it runs. An interleaving of the two that no test here plans can so not
# show up by chance: only the cache rig has them truly at once.
clock_fns() {
    # The seam: the course's clock, defined over the course's own.
    under_now() { local c; read -r c < "$T/wk/clock"; UNDER_NOW=$((c / 1000)); }
    # S: S seconds (a decimal, three places at most) as MS.
    ms_of() { local f=0; [ "${1#*.}" = "$1" ] || f=${1#*.}; f=${f}000; MS=$((${1%%.*} * 1000 + 10#${f:0:3})); }
    # FILE MS: written aside and renamed, so a reader finds it whole.
    clock_put() { builtin printf '%s\n' "$2" > "$T/wk/$1.new"; command mv -f "$T/wk/$1.new" "$T/wk/$1"; }
    # S: the writer waits until the clock is S on. It ends with the course.
    writer_waits() {
        local c wake MS
        ms_of "$1"; read -r c < "$T/wk/clock"; wake=$((c + MS))
        clock_put wake "$wake"
        while read -r c < "$T/wk/clock" && [ "$c" -lt "$wake" ]; do
            kill -0 "$COURSE" 2>/dev/null || exit 9
            command sleep 0.01
        done
    }
    # Returns once the read in the background (under_work's tpid) has
    # ended and the writer waits, WAKE then its waking, or has ended
    # (WAKE empty). A turn that takes 300 real seconds is an error. (A
    # planted course with no read has the writer's pid in tpid.)
    others_wait() {
        local c n=0
        read -r c < "$T/wk/clock"
        while :; do
            if [ -z "${tpid:-}" ] || [ "$tpid" = "$WRITER" ] || ! kill -0 "$tpid" 2>/dev/null; then
                WAKE=""
                kill -0 "$WRITER" 2>/dev/null || return 0
                WAKE=0
                [ ! -e "$T/wk/wake" ] || read -r WAKE < "$T/wk/wake"
                [ "$WAKE" -le "$c" ] || return 0
            fi
            n=$((n + 1))
            [ "$n" -lt 30000 ] || { builtin echo "clock stuck" >> "$T/wk/calls"; kill -9 "$COURSE"; }
            command sleep 0.01
        done
    }
    # S: the course sleeps S: the clock moves S on, by way of the
    # writer's wakings.
    course_sleeps() {
        local c target MS WAKE
        ms_of "$1"; read -r c < "$T/wk/clock"; target=$((c + MS))
        others_wait
        while [ "$c" -lt "$target" ]; do
            c=$target
            [ -z "$WAKE" ] || [ "$WAKE" -ge "$target" ] || c=$WAKE
            clock_put clock "$c"
            others_wait
        done
    }
}
work_with() { # FAST DOWN_S WORK_S [UP_S [PAST [PAST_S]]]
    rm -rf "${T:?}/wk"; mkdir -p "$T/wk/u" "$T/wk/mnt"
    : > "$T/wk/n"
    printf '#!/bin/bash\n[ "$1" = status ] || exit 9\necho x >> %s/wk/n\nn=$(wc -l < %s/wk/n)\n' "$T" "$T" > "$T/wk/skz"
    [ -z "${LAG_READ:-}" ] || printf 'sleep %s\n' "$LAG_READ" >> "$T/wk/skz"
    printf 'echo "status $(cat %s/wk/u/work-files.txt 2>/dev/null || echo 0)" >> %s/wk/reads\n' "$T" "$T" >> "$T/wk/skz"
    if [ "${5:-0}" = bound ]; then
        printf 'printf "cache_bound 9\\ncache_overshoot 0\\ncache_overshoot_max 0\\ncache_past_bound 1\\n"\n' >> "$T/wk/skz"
    elif [ "${5:-0}" = nocount ]; then
        printf 'printf "cache_bound 9\\ncache_past_bound 0\\n"\n' >> "$T/wk/skz"
    elif [ "${5:-0}" = never ]; then
        printf 'printf "cache_bound 9\\ncache_overshoot 0\\ncache_overshoot_max 0\\ncache_past_bound 0\\n"\n' >> "$T/wk/skz"
        # The trail's figures: the image 10 more at each read, nothing
        # evicted, a pass a read, and no cache_used_copies (-).
        printf 'printf "cache_used_image $((n * 10))\\ncache_evicted 0\\ncache_passes $n\\n"\n' >> "$T/wk/skz"
    else
        printf 'o=0\nif [ -n "${SKZ_WRITER:-}" ]; then echo x >> %s/wk/nw; [ "$(wc -l < %s/wk/nw)" -le %s ] || o=4096; fi\n' "$T" "$T" "${5:-0}" >> "$T/wk/skz"
        printf 'printf "cache_bound 9\\ncache_overshoot $o\\ncache_overshoot_max $o\\ncache_past_bound 0\\n"\n' >> "$T/wk/skz"
        [ -z "${FIG:-}" ] || printf 'printf "cache_used_image $((n * 10))\\ncache_evicted 0\\ncache_passes $n\\n"\n' >> "$T/wk/skz"
    fi
    chmod +x "$T/wk/skz"
    (
        RECS=""; UPLOAD=1
        # shellcheck source=tests/kernel/cache-under-record.sh
        . "${WSCRIPT:-$SCRIPT}"
        # shellcheck source=tests/lib/lim.sh
        . "$HERE/../lib/lim.sh"
        CDIR=$T/wk/u; MNT=$T/wk/mnt; POOL=p; NAME=cunder; S3_IS_DOWN=""; SKYZFSD=$T/wk/skz; VOL=v; RUN=r
        S3_DOWN="echo down >> $T/wk/calls; echo down >> $T/wk/reads"
        S3_UP="sleep ${4:-0}; echo up >> $T/wk/calls; echo up >> $T/wk/reads"
        UNDER_DOWN_S=$2; UNDER_WORK_S=$3; UNDER_PAST_S=${6:-$(($3 - 1))}; UNDER_TRAIL_S=${TRAIL_S:-1000}
        log() { :; }
        rig_error() { echo "rig_error $*" >> "$T/wk/calls"; exit 2; }
        cache_verdict() { echo "verdict $1" >> "$T/wk/calls"; }
        UNDER_STOP_S=${STOP_S:-60}
        COURSE=$BASHPID
        clock_fns
        clock_put clock 1000000
        # CAT_WAIT: the course's read of the writer's count of status
        # reads returns, with what it read, once the writer has made one
        # more read or has ended. BETWEEN: so the first read of a mark.
        cat() {
            local rc=0 out
            out=$(command cat "$@") || rc=$?
            if [ -n "${CAT_WAIT:-}" ] && [ "$*" = "$CDIR/work-checks.txt" ] && [ "$rc" = 0 ]; then
                while kill -0 "$WRITER" 2>/dev/null && [ "$(grep -c '^status' "$T/wk/reads")" -le "$out" ]; do
                    course_sleeps 0.05
                done
            fi
            if [ -n "${BETWEEN:-}" ] && [ ! -e "$T/wk/between" ] && [[ "$*" == "$CDIR"/work-@(want|read)-s.txt ]]; then
                : > "$T/wk/between"
                while kill -0 "$WRITER" 2>/dev/null && [ ! -e "$CDIR/work-read-s.txt" ]; do course_sleeps 0.05; done
            fi
            [ "$rc" != 0 ] || printf '%s\n' "$out"
            return "$rc"
        }
        # READ_S: a status read of the writer's returns, with what it
        # read, so many seconds of the clock on.
        timeout() {
            local rc=0
            command timeout "$@" || rc=$?
            if [ -n "${READ_S:-}" ] && [ -n "${SKZ_WRITER:-}" ]; then writer_waits "$READ_S"; fi
            return "$rc"
        }
        # The course's polls (its sleep) with work-read-s.txt there: seen
        # at the first, polled at the second, so the course has checked
        # at least once with the first read not past written (GATE).
        sleep() {
            if [ -n "${SKZ_WRITER:-}" ]; then writer_waits "$1"; return; fi
            # Neither the writer nor the course: a read in the background.
            [ "$BASHPID" = "$COURSE" ] || { command sleep "$1"; return; }
            if [ -e "$CDIR/work-read-s.txt" ]; then
                if [ -e "$T/wk/seen" ]; then : > "$T/wk/polled"; else : > "$T/wk/seen"; fi
            fi
            course_sleeps "$1"
        }
        # MARK: the writer's steps that write a file (the writer's alone:
        # SKZ_WRITER), held where the file is the mark: echo and printf
        # once `>` has made it, mv before it.
        hold_mark() {
            : > "$T/wk/marking"
            while [ ! -e "$CDIR/work-stop" ]; do sleep 0.05; done
        }
        in_mark() { [ -n "${MARK:-}" ] && [ -n "${SKZ_WRITER:-}" ] && [ -e "$CDIR/work-$MARK.txt" ] && [ ! -s "$CDIR/work-$MARK.txt" ]; }
        echo() { if in_mark; then hold_mark; fi; builtin echo "$@"; }
        # shellcheck disable=SC2059
        printf() { if in_mark; then hold_mark; fi; builtin printf "$@"; }
        mv() {
            if [ -n "${MARK:-}" ] && [ -n "${SKZ_WRITER:-}" ] && [ "${*: -1}" = "$CDIR/work-$MARK.txt" ]; then hold_mark; fi
            command mv "$@"
        }
        fast=$1; [ "$fast" != 0 ] || fast=0.05
        read -r slow_n slow_s <<< "${SLOW:-1000000 0}"
        read -r gate_n gate_r <<< "${GATE:-1000000 0}"
        dd() {
            export SKZ_WRITER=1
            if [ -n "${LAG:-}" ] && [ "$k" = 1 ]; then command sleep "$LAG"; fi
            if [ -n "${HOLD:-}" ] && [ "$k" -ge "$HOLD" ]; then while :; do sleep 0.1; done; fi
            if [ -n "${LATE:-}" ] && [ "$k" = "$LATE" ]; then
                while [ ! -e "$CDIR/work-stop" ]; do sleep 0.05; done
                sleep 2
                under_now
                echo $((UNDER_NOW - t0)) > "$T/wk/late"
            fi
            if [ "$k" -eq "$gate_n" ]; then
                while [ "$(grep -c '^status' "$T/wk/reads")" -lt "$gate_r" ] && [ ! -e "$CDIR/work-stop" ]; do
                    sleep 0.05
                done
            elif [ "$k" -gt "$gate_n" ]; then
                while [ ! -e "$T/wk/polled" ] && [ ! -e "$CDIR/work-stop" ]; do sleep 0.05; done
            fi
            if [ -n "${PROBE:-}" ] && [ "$k" = 2 ]; then exec 7< "$CDIR/work-written.txt" 8< "$CDIR/work-files.txt"; fi
            if [ -n "${PROBE:-}" ] && [ "$k" = 3 ]; then
                printf '%s %s %s %s\n' "$(command cat <&7)" "$(command cat <&8)" "$(command cat "$CDIR/work-written.txt")" \
                    "$(command cat "$CDIR/work-files.txt")" > "$T/wk/probe"
            fi
            if [ "$k" -gt "$slow_n" ]; then sleep "$slow_s"; else sleep "$fast"; fi
        }
        zpool() {
            [ "$*" != "list -Hp -o alloc,frag p" ] || printf '1234\t7\n'
            # ZSYNC_HANG: a sync after the status said past takes so many seconds.
            if [ "$1" = sync ] && [ -e "$CDIR/work-past.txt" ]; then sleep "${ZSYNC_HANG:-0}"; fi
        }
        under_work "${WANT:-$((8 << 20))}"
        echo "down:${S3_IS_DOWN:-no}" >> "$T/wk/calls"
    ) > "$T/wk/out" 2>&1
    printf '%s|%s|%s\n' "$(tr '\n' ' ' < "$T/wk/calls")" "$(sed -n 's/^store\t//p' "$T/wk/u/work.tsv")" \
        "$(sed -n 's/^ended\t//p' "$T/wk/u/work.tsv")"
}
# KEY: its value in the last work.tsv.
work_key() { sed -n "s/^$1\t//p" "$T/wk/u/work.tsv" 2> /dev/null; }
# The store's steps and the status reads (with the files written by then)
# of the last work, in order, up to the store's coming back.
reads_to_up() { sed '/^up$/q' "$T/wk/reads" | tr '\n' ' '; }
is "a writer that ends with the store down: the store left down, work.tsv says down" \
    "$(work_with 0 30 60)" "down down:1 |down|yes"
# The writer's bytes are 18 files (72 MiB); the course reads the status
# every second until then (the 18th file waits for its first read), and
# the writer at each file from the 18th on: not past (read_s) at its
# first four reads, then past; the files after the 18th wait until the
# course has checked with the first read not past written. The store
# stays down while the latest read says not past, and until the writer
# has ended (no `up` in the work at all).
ordered() { # [WSCRIPT]
    GATE="18 1" TRAIL_S=1 WANT=$((72 << 20)) WSCRIPT=$1 work_with 0 30 60 0 4 > /dev/null
    printf '%s|%s|%s %s' "$(reads_to_up | sed -E 's/status ([0-9]|1[0-7]) /status <18 /g; s/(status <18 )+/status <18 ... /; s/(status (1[89]|[2-9][0-9]) )+/status >=18 ... /')" \
        "$(work_key store)" "$(work_key ended)" "$(work_key past)"
}
is "the store kept down while the latest read says not past, until the writer ended past the bound" \
    "$(ordered)" "down status <18 ... status >=18 ... |down|yes yes"
is "... and work.tsv says its bytes, the second it reached them and the first read that showed the count" \
    "$(work_key want) $(work_key want_s | grep -cE '^[0-9]+$') $(work_key read_s | grep -cE '^[0-9]+$')" "$((72 << 20)) 1 1"
# The writer held in its first file never reaches its bytes: at
# UNDER_DOWN_S (2) the rig's error, the writer stalled, with the store
# left down for the course's end; it is killed UNDER_STOP_S (2) after it
# was told to stop. On the old clock the store came back before the
# bytes.
stalled() { # [WSCRIPT]
    HOLD=1 STOP_S=2 WSCRIPT=$1 work_with 0 2 4
}
is "a writer that has not reached its bytes by UNDER_DOWN_S: the rig's error, the writer stalled, the store not brought back" \
    "$(stalled)" "down rig_error the writer did not reach its 8388608 bytes in 2 s with the store down, 0 bytes written by the time it stopped: the writer stalled, not premise_past |down|stalled"
is "... no status read and no store back before the stall" "$(reads_to_up)" "down "
is "... and work.tsv says its bytes, not reached" "$(work_key want) $(work_key want_s) $(work_key past)" "8388608 - -"
# The writer in its second file at the stall, which ends (and so reaches
# the bytes) only after it was told to stop: the diagnosis is the
# stall's (bytes not reached at UNDER_DOWN_S, work.tsv's seconds, want_s
# and read_s as then), the bytes, files and reads as the writer left
# them (#371's thread 5001535141: reported reached 4 s in, in 2 s).
late_stall() { # [WSCRIPT]
    LATE=2 WSCRIPT=$1 work_with 0 2 60 > /dev/null
    printf '%s|%s %s %s %s %s|%s' "$(sed 's/^rig_error //' "$T/wk/calls" | grep -v '^down')" \
        "$(work_key want_s)" "$(work_key read_s)" "$(work_key written)" "$(work_key files)" "$(work_key checks)" \
        "$(( $(work_key seconds) < $(cat "$T/wk/late") ))"
}
is "a file that ends after the stall: the stall's diagnosis, the writer's final counts" "$(late_stall)" \
    "the writer did not reach its 8388608 bytes in 2 s with the store down, 8388608 bytes written by the time it stopped: the writer stalled, not premise_past|- - 8388608 2 0|1"
# The planted fault: the stall's second and marks taken after the reap
# (as 72b67e16).
sed '0,/^        end_s=\$((UNDER_NOW - t0))$/ s/^        end_s=\$((UNDER_NOW - t0))$/        :/' "$SCRIPT" > "$T/reaptime.sh"
is "planted: the stall's diagnosis taken after the writer stopped is caught" \
    "$(grep -c '^        end_s=' "$T/reaptime.sh") $(case $(late_stall "$T/reaptime.sh") in *'|- - 8388608 2 0|1') echo missed ;; *) echo caught ;; esac)" \
    "1 caught"
# The stall falls while the writer writes a mark (MARK): the second it
# reached its bytes (want_s), or the second of its first read that
# showed the count (read_s). A mark not there yet is `-` in work.tsv and
# in the words, never an empty second (#371's thread 5002551321:
# "reached its 8388608 bytes  s after", where the check said missed).
# Prints whether the writer was held there, the words, want_s and read_s.
half_mark() { # MARK [WSCRIPT]
    MARK=$1 WSCRIPT=$2 work_with 0 2 60 0 never > /dev/null
    printf '%s|%s|%s|%s' "$([ -e "$T/wk/marking" ] && echo held)" \
        "$(sed 's/^rig_error //' "$T/wk/calls" | grep -v '^down' | sed -E 's/ [0-9]+ s after/ N s after/')" \
        "$(work_key want_s | sed -E 's/^[0-9]+$/N/')" "$(work_key read_s | sed -E 's/^[0-9]+$/N/')"
}
WANT_HALF="held|the writer did not reach its 8388608 bytes in 2 s with the store down, 8388608 bytes written by the time it stopped: the writer stalled, not premise_past|-|-"
READ_HALF="held|the writer reached its 8388608 bytes N s after the store went down, and no status read from there on showed the count in 2 s: the store not brought back, the writer stalled, not premise_past|N|-"
is "a stall while the writer writes the second it reached its bytes: not reached, no empty second" \
    "$(half_mark want-s)" "$WANT_HALF"
is "a stall while the writer writes the second of its first read: no read showed the count, no empty second" \
    "$(half_mark read-s)" "$READ_HALF"
# The planted fault: the two marks written in place with > (as c4327bf2).
sed -E 's/under_put (work-(want|read)-s\.txt) "(\$\(\(UNDER_NOW - t0\)\))"$/echo \3 > "$CDIR\/\1"/' "$SCRIPT" > "$T/tornmark.sh"
is "planted: the marks written in place with > are caught" \
    "$(grep -cE 'echo \$\(\(UNDER_NOW - t0\)\) > "\$CDIR/work-(want|read)-s\.txt"$' "$T/tornmark.sh") $([ "$(half_mark want-s "$T/tornmark.sh")" = "$WANT_HALF" ] && echo missed || echo caught) $([ "$(half_mark read-s "$T/tornmark.sh")" = "$READ_HALF" ] && echo missed || echo caught)" \
    "2 caught caught"
# Both marks land while the stall reads them (BETWEEN; the writer reaches
# its bytes and makes its first read just after UNDER_DOWN_S): the writer
# writes want_s before read_s, so the course reads read_s first, and a
# read's second is never there without its bytes' second ("reached its
# 8388608 bytes - s after", with want_s read first).
between_marks() { # [WSCRIPT]
    BETWEEN=1 WSCRIPT=$1 work_with 1.02 2 60 0 never > /dev/null
    printf '%s|%s|%s|%s' "$([ -e "$T/wk/u/work-read-s.txt" ] && echo both)" \
        "$(sed 's/^rig_error //' "$T/wk/calls" | grep -v '^down')" "$(work_key want_s)" "$(work_key read_s)"
}
WANT_BETWEEN="both|the writer reached its 8388608 bytes 2 s after the store went down, and no status read from there on showed the count in 2 s: the store not brought back, the writer stalled, not premise_past|2|-"
is "both marks written while the stall reads them: the bytes' second is there wherever the read's is" \
    "$(between_marks)" "$WANT_BETWEEN"
# The planted fault: want_s read first (as f9c8d394).
awk '/^        read_s=\$\(cat / && !done { held = $0; next } { print } held != "" { print held; held = ""; done = 1 }' "$SCRIPT" > "$T/wantfirst.sh"
is "planted: the bytes' second read before the read's is caught" \
    "$(grep -A1 '^        want_s=\$(cat ' "$T/wantfirst.sh" | grep -c '^        read_s=\$(cat ') $(between_marks "$T/wantfirst.sh" | grep -c 'bytes - s after')" \
    "1 1"
# Its bytes reached at once, its reads showing the count and never past:
# stalled at UNDER_DOWN_S with the store down all the while.
notpast() { # [WSCRIPT]
    WSCRIPT=$1 work_with 0.1 2 60 0 never
}
got=$(notpast)
is "the bytes reached, the reads never past by UNDER_DOWN_S: stalled, the store not brought back" \
    "$(cut -d'|' -f1 <<< "$got" | sed -E 's/ [0-9]+ s (after|in)/ N s \1/g')|${got#*|}" \
    "down rig_error the writer reached its 8388608 bytes N s after the store went down, and no status read said the volume past its bound in 2 s (the first that showed the count N s in): the store not brought back, the writer stalled, not premise_past |down|stalled"
is "... no store back while the reads said not past" "$(grep -c '^up$' "$T/wk/reads") $(grep -c '^status' "$T/wk/reads")" "0 $(work_key checks)"
# Files of 0.1 s from 0 s on: the bytes at the second, 0.2 s in, and a
# read at each file from there to the stall at 2 s, the last at the
# stall's own instant (the writer goes first): 19. The file it was in at
# the stall is its 21st.
is "... and exactly the reads and files of 2 s of the course's clock" \
    "$(work_key seconds) $(work_key checks) $(work_key files)" "2 19 21"
NOTPAST=$got
# The stall's work.tsv is taken once the writer has stopped: its count of
# status reads (checks), its files and its bytes are the final ones even
# where the course's read of checks returns only after the writer's next
# read (CAT_WAIT), as #371's run 50776832766 saw a read land after checks
# was taken (14 reads, checks 13).
final_counts() { # [WSCRIPT]
    CAT_WAIT=1 notpast "$1" > /dev/null
    printf '%s %s %s' "$(( $(grep -c '^status' "$T/wk/reads") == $(work_key checks) ))" \
        "$(( $(cat "$T/wk/u/work-files.txt") == $(work_key files) ))" \
        "$(( $(cat "$T/wk/u/work-written.txt") == $(work_key written) ))"
}
is "a stall's work.tsv: the reads, files and bytes as the writer left them, the writer stopped first" \
    "$(final_counts)" "1 1 1"
# The planted fault: the writer neither told to stop nor reaped before
# work.tsv is taken, but killed after it, as before.
sed -e '/^        : > "\$CDIR\/work-stop"$/d' \
    -e 's/^        under_reap "\$WRITER" "\$UNDER_STOP_S" || log .*$/        :/' \
    -e '/ > "\$CDIR\/work.tsv"$/a\    kill -9 "$WRITER" 2>/dev/null || true' "$SCRIPT" > "$T/late.sh"
is "planted: work.tsv taken with the writer still reading is caught" \
    "$(grep -c '^    kill -9 "\$WRITER"' "$T/late.sh")$(grep -c 'work-stop"$' "$T/late.sh") $([ "$(final_counts "$T/late.sh")" = "1 1 1" ] && echo missed || echo caught)" \
    "11 caught"
# The planted faults: the store brought back at the first read from the
# bytes on that is not past (the rule of 6d4a0a6b), and on the clock
# (the rule before it). STALL is the course's line that ends the work
# as stalled.
STALL='        if [ ! -e "$CDIR/work-past.txt" ] && [ $((UNDER_NOW - t0)) -ge "$UNDER_DOWN_S" ]; then'
plant() { # OUT NEW: the course with STALL's line replaced by NEW
    awk -v o="$STALL" -v n="$2" '$0 == o { print n; c++; next } { print } END { exit c != 1 }' "$SCRIPT" > "$1"
}
plant "$T/earlyup.sh" '        if [ -e "$CDIR/work-read-s.txt" ] && [ "$store" = down ]; then under_store up; store="back $((UNDER_NOW - t0))"; elif [ ! -e "$CDIR/work-past.txt" ] && [ $((UNDER_NOW - t0)) -ge "$UNDER_DOWN_S" ]; then'
is "planted: the store brought back at the first read not past is caught" \
    "$?|$([ "$(ordered "$T/earlyup.sh")" = "down status <18 ... status >=18 ... |down|yes yes" ] && echo missed || echo caught) $(case $(notpast "$T/earlyup.sh") in *'|down|stalled') echo missed ;; *) echo caught ;; esac)" \
    "0|caught caught"
plant "$T/clockup.sh" '        if [ "$store" = down ] && [ $((UNDER_NOW - t0)) -ge "$UNDER_DOWN_S" ]; then under_store up; store="back $((UNDER_NOW - t0))"; elif false; then'
is "planted: the store brought back on the clock, before the writer's bytes, is caught" \
    "$?|$(case $(stalled "$T/clockup.sh") in *'|down|stalled') echo missed ;; *) echo caught ;; esac) $([ "$(reads_to_up)" = "down " ] && echo missed || echo caught)" \
    "0|caught caught"
# A status read takes time: the second it showed the count (read_s), the
# second it said past (past_s) and the check against UNDER_PAST_S are of
# the clock after the read. Files of 0.1 s, the bytes at the second, and
# reads of 3 s: at 0.2 s to 3.2 s not past, at 3.3 s to 6.3 s past; and,
# with none past, the first read ends past an UNDER_PAST_S of 2.
after_read() { # [WSCRIPT]
    READ_S=3 WSCRIPT=$1 work_with 0.1 30 60 0 1 > /dev/null
    printf '%s %s %s %s|' "$(work_key want_s)" "$(work_key read_s)" "$(work_key past)" "$(cat "$T/wk/u/work-past-s.txt")"
    READ_S=3 WSCRIPT=$1 work_with 0.1 30 60 0 never 2 > /dev/null
    printf '%s %s' "$(work_key past)" "$(work_key checks)"
}
is "a read's second and the check against UNDER_PAST_S are the clock's after the read" "$(after_read)" "0 3 yes 6|no 1"
# The planted fault: no clock read after the status read.
awk '{ print } /^          p=0; under_past / { getline; if ($0 !~ /^          under_now$/) print }' "$SCRIPT" > "$T/before.sh"
is "planted: the clock before the read taken for the one after it is caught" \
    "$(($(grep -c '^          under_now$' "$SCRIPT") - $(grep -c '^          under_now$' "$T/before.sh"))) $([ "$(after_read "$T/before.sh")" = "0 3 yes 6|no 1" ] && echo missed || echo "caught $(after_read "$T/before.sh")")" \
    "1 caught 0 0 yes 3|no 2"
# The writer's progress files (its bytes and its files) are read while
# it writes them: by the course's loop and its reads in the background
# (#371's run 50762490457 saw a read of work-files.txt come back empty:
# `>` truncates before it writes). Written aside and renamed, a reader
# that opened them before keeps what it opened, whole, while the names
# give the new values; written in place, both give the new. The fake dd
# opens both at the second file and reads them at the third (PROBE).
# Prints the bytes and files the descriptors held, then the names'.
held_view() { # [WSCRIPT]
    PROBE=1 WANT=$((12 << 20)) WSCRIPT=$1 work_with 0 30 60 > /dev/null
    cat "$T/wk/probe"
}
is "the writer's bytes and files replaced whole, never rewritten in place" "$(held_view)" "$((4 << 20)) 1 $((8 << 20)) 2"
sed -e 's/^          under_put work-written.txt "\$w"$/          echo "$w" > "$CDIR\/work-written.txt"/' \
    -e 's/^          under_put work-files.txt "\$k"$/          echo "$k" > "$CDIR\/work-files.txt"/' "$SCRIPT" > "$T/torn.sh"
is "planted: the progress written in place with > is caught" \
    "$(grep -c '^          echo "\$[wk]" > "\$CDIR/work-' "$T/torn.sh") $([ "$(held_view "$T/torn.sh")" = "$((4 << 20)) 1 $((8 << 20)) 2" ] && echo missed || echo caught)" \
    "2 caught"
# Its bytes reached at once, and no status read shows the count (no
# cache_overshoot_max): stalled at UNDER_DOWN_S, the store not brought
# back, and the words say the bytes were reached.
got=$(work_with 0 2 60 0 nocount)
is "the bytes reached but no read showed the count: stalled, the store not brought back" \
    "$(cut -d'|' -f1 <<< "$got" | sed 's/ [0-9]* s after/ N s after/')|${got#*|}" \
    "down rig_error the writer reached its 8388608 bytes N s after the store went down, and no status read from there on showed the count in 2 s: the store not brought back, the writer stalled, not premise_past |down|stalled"
NOCOUNT=$got
# Past at the first read, then a sync of 10 s: not ended at UNDER_WORK_S
# (3 s), the verdict, with the store down and no stall.
limit_course() { # [WSCRIPT]
    ZSYNC_HANG=10 STOP_S=2 WSCRIPT=$1 work_with 0 2 3 | cut -d'|' -f1
}
LIMIT="down verdict workload rig_error the writer did not end in 3 s: writes held "
is "a writer not ended at UNDER_WORK_S: the verdict, the store still down" "$(limit_course)" "$LIMIT"
is "... and work.tsv says it was the limit, the status past" "$(work_key ended) $(work_key past)" "limit yes"

(
    RECS=""; UPLOAD=1
    # shellcheck source=tests/kernel/cache-under-record.sh
    . "$SCRIPT"
    rm -f "$T/wk/u/store.tsv"
    CDIR=$T/wk/u; S3_IS_DOWN=""; S3_DOWN=:; S3_UP=:
    under_store down; under_store up
)
is "the store's steps in store.tsv, with the course's second" \
    "$(cut -f1 "$T/wk/u/store.tsv" | tr '\n' ' ')$(awk -F'\t' '$2 !~ /^[0-9]+$/' "$T/wk/u/store.tsv" | wc -l)" "down up 0"
(
    RECS=""; UPLOAD=1
    # shellcheck source=tests/kernel/cache-under-record.sh
    . "$SCRIPT"
    CDIR=$T/wk/u; S3_IS_DOWN=""; S3_UP="echo up >> $T/wk/again"
    under_store up
)
is "the store brought back where it is not down: nothing done" "$([ -e "$T/wk/again" ] && echo called || echo nothing)" nothing
# The writer goes on past BYTES (two files here) until the status says
# the volume went past its bound: three statuses not past, the fourth
# past at the fifth, so five files, and the status's figures kept.
past_course() { # [WSCRIPT]
    WSCRIPT=$1 work_with 0 30 60 0 3 > /dev/null
    printf '%s %s %s %s %s' "$(work_key past)" "$(work_key files)" "$(work_key written)" "$(work_key ended)" \
        "$(grep -c 'verdict\|rig_error' "$T/wk/calls")"
}
is "the writer goes on past its bytes until the status says past the bound" \
    "$(past_course)" "yes 5 $((5 << 22)) yes 0"
is "... with the figures of the status it read last" "$(cat "$T/wk/u/work-status.txt")" \
    "cache_bound 9 cache_overshoot 4096 cache_overshoot_max 4096 cache_past_bound 0 "
is "... and work.tsv says the files of how many in turn" "$(work_key live_files)" 16
is "... and the status read that said past (the fourth from the bytes on), and its second" \
    "$(work_key checks) $(work_key past_s | grep -cE '^[0-9]+$')" "4 1"
# A status with cache_past_bound 1 and no overshoot is not past: the
# count's pin needs cache_overshoot_max above 0, and a writer stopped
# there leaves it an ERROR. The writer goes on to UNDER_PAST_S (2 s,
# files of 0.2 s) and says past no: it ends no sooner (work.tsv's
# seconds), however many reads that took.
bound_course() { # [WSCRIPT]
    WSCRIPT=$1 work_with 0.2 5 6 0 bound 2 > /dev/null
    printf '%s %s %s' "$(work_key past)" "$(work_key past_s)" "$(( $(work_key seconds) >= 2 ))"
}
is "a status with cache_past_bound 1 and no overshoot is not past: the writer asks on to UNDER_PAST_S" \
    "$(bound_course)" "no - 1"
# The status never past: the writer stops asking at UNDER_PAST_S (2 s,
# files of 0.2 s), ends 0 before UNDER_WORK_S (6 s), and work.tsv says
# past no: no verdict, no error of the course; the count's pin is the
# check's ERROR.
never_course() { # [WSCRIPT]
    WSCRIPT=$1 work_with 0.2 5 6 0 never 2 > /dev/null
    printf '%s %s %s' "$(work_key past)" "$(work_key ended)" "$(grep -c 'verdict\|rig_error' "$T/wk/calls")"
}
is "a status never past: the writer stops at UNDER_PAST_S, ends, and says past no" "$(never_course)" "no yes 0"
is "... before UNDER_WORK_S" "$(( $(work_key seconds) < 6 ))" 1
# work-trail.tsv of the course past at its fourth read from the bytes
# on (as past_course, with the trail's figures): its columns, then one
# line a status read (work.tsv's checks, four), each the second from the
# store's going down (not falling, and within work.tsv's seconds; the
# course's clock starts at 1000), the files written by then (from the
# second file on: BYTES is two), the status's figures in the trail's
# order (- for cache_used_copies, which it lacks) and the pool's alloc
# and frag. Prints the columns, the lines, the checks and the lines
# that are not so.
trail_of() { # [WSCRIPT]
    FIG=1 WSCRIPT=$1 work_with 0 30 60 0 3 > /dev/null
    printf '%s|%s|%s|%s' "$(head -n 1 "$T/wk/u/work-trail.tsv")" "$(($(wc -l < "$T/wk/u/work-trail.tsv") - 1))" \
        "$(work_key checks)" \
        "$(awk -F'\t' -v end="$(work_key seconds)" 'NR > 1 { i = NR - 1
            if (NF != 8 || $1 !~ /^[0-9]+$/ || $1 < last || $1 > end || $2 != i + 1 || $3 != i * 10 \
                || $4 != "-" || $5 != 0 || $6 != i || $7 != 1234 || $8 != 7) bad++; last = $1 } END { print bad + 0 }' \
            "$T/wk/u/work-trail.tsv")"
}
got=$(trail_of)
cols=$(printf 'seconds\tfiles\tused_image\tused_copies\tevicted\tpasses\talloc\tfrag')
is "work-trail.tsv: its columns, a line a status read, each as the status and the pool said" \
    "$(cut -d'|' -f1,4 <<< "$got") $(( $(cut -d'|' -f2 <<< "$got") == $(cut -d'|' -f3 <<< "$got") && $(cut -d'|' -f3 <<< "$got") == 4 ))" \
    "$cols|0 1"
# shellcheck source=tests/kernel/cache-under-record.sh
trail_cols=$( (RECS=""; UPLOAD=1; . "$SCRIPT"; echo "$UNDER_TRAIL_COLUMNS") )
is "the trail's columns are the check's" "$trail_cols" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_under_check as u; print(" ".join(u.TRAIL_COLUMNS))' "$HERE")"
# The course never past, judged: the premise is the rig's ERROR, with the
# bytes written and the trail's last line, read as the check reads it.
never_course > /dev/null
premise=$(python3 -I -c '
import sys
sys.path.insert(0, sys.argv[1])
import cache_under_check as u
work = u.read_work(open(sys.argv[2]).read())
line = u.judge_premise_past(work, {"cache_overshoot_max": "0"}, open(sys.argv[3]).read())
print(line[0], line[1], int(f"after {work["written"]} bytes written" in line[2]),
      int(f"({work["checks"]} status reads): seconds " in line[2]),
      int(f"files {int(work["checks"]) + 1}, used_image {int(work["checks"]) * 10}, used_copies -" in line[2]))
' "$HERE" "$T/wk/u/work.tsv" "$T/wk/u/work-trail.tsv")
is "the course never past: premise_past is the rig's ERROR, with the bytes and the trail's last line" \
    "$premise" "premise_past ERROR 1 1 1"
# The planted faults of the trail: no line written, the figures in
# another order, the second not from the store's going down. Each
# caught by the test of the trail above.
sed '/^under_past() {$/,/^}$/ s/^    under_trail "\$1" "\$2" "\$st"$/    :/' "$SCRIPT" > "$T/notrail.sh"
is "planted: a status read with no line in the trail is caught" \
    "$(grep -c '^    :$' "$T/notrail.sh") $([ "$(trail_of "$T/notrail.sh" | cut -d'|' -f2)" = 0 ] && echo caught || echo missed)" \
    "1 caught"
sed 's/^UNDER_TRAIL_KEYS="cache_used_image cache_used_copies cache_evicted cache_passes"$/UNDER_TRAIL_KEYS="cache_used_image cache_used_copies cache_passes cache_evicted"/' "$SCRIPT" > "$T/order.sh"
is "planted: the figures in another order are caught" \
    "$(grep -c 'cache_passes cache_evicted"$' "$T/order.sh") $([ "$(trail_of "$T/order.sh" | cut -d'|' -f4)" = 0 ] && echo missed || echo caught)" \
    "1 caught"
sed 's/under_past \$((UNDER_NOW - t0)) "\$k"/under_past "$UNDER_NOW" "$k"/' "$SCRIPT" > "$T/clock.sh"
is "planted: the trail's second not from the store's going down is caught" \
    "$(grep -c 'under_past "\$UNDER_NOW"' "$T/clock.sh") $([ "$(trail_of "$T/clock.sh" | cut -d'|' -f4)" = 0 ] && echo missed || echo caught)" \
    "1 caught"
# The trail before the bytes: the course reads the status every
# UNDER_TRAIL_S (1 s) until the writer has written its bytes (18 files),
# each a line with the files written by then; the writer's own
# reads from the bytes on follow, and work.tsv's checks count only those.
# The 18th file waits for the course's second read. Prints the lines
# before the bytes (two, files under 18 and not falling,
# seconds from UNDER_TRAIL_S to the second the writer reached its bytes,
# the pool's alloc read under lim), and the lines less the checks less
# them.
pre_trail() { # [WSCRIPT]
    GATE="18 2" TRAIL_S=1 WANT=$((72 << 20)) WSCRIPT=$1 work_with 0 5 6 0 never 4 > /dev/null
    awk -F'\t' -v checks="$(work_key checks)" -v want_s="$(work_key want_s)" 'NR > 1 { n++ } NR > 1 && $2 < 18 {
            pre++; if ($2 < last || $1 !~ /^[0-9]+$/ || $1 < 1 || $1 > want_s || $3 !~ /^[0-9]+$/ || $7 != 1234) bad++; last = $2 }
        END { printf "%d|%d|%d", pre, bad, n - checks - pre }' "$T/wk/u/work-trail.tsv"
}
is "work-trail.tsv before the bytes: a status read every UNDER_TRAIL_S, then the writer's" \
    "$(pre_trail)" "2|0|0"
# A writer held at its second file (as a pool held by a read of an
# absent block holds it): the course's reads go on, each with one file
# written, until UNDER_DOWN_S (5 s; the writer stalled, then killed):
# one at each second from 1 to 5.
held_trail() { # [WSCRIPT]
    HOLD=2 STOP_S=2 TRAIL_S=1 WSCRIPT=$1 work_with 0 5 6 0 never 2 > /dev/null
    awk -F'\t' 'NR > 1 { n++; if ($2 != 1) bad++ } END { printf "%d|%d", n, bad }' \
        "$T/wk/u/work-trail.tsv"
}
is "work-trail.tsv with the writer held before its bytes: the course's reads go on" "$(held_trail)" "5|0"
sed '/^ *under_trail_read \$((UNDER_NOW - t0)) /d' "$SCRIPT" > "$T/nopre.sh"
is "planted: no status read before the bytes is caught" \
    "$(grep -c 'under_trail_read \$((UNDER_NOW' "$T/nopre.sh") $([ "$(held_trail "$T/nopre.sh")" = "5|0" ] && echo missed || echo caught) $([ "$(pre_trail "$T/nopre.sh")" = "2|0|0" ] && echo missed || echo caught)" \
    "0 caught caught"
is "UNDER_DOWN_S under UNDER_WORK_S, or the course's own error" \
    "$(work_with 0 6 6 2> /dev/null | cut -d'|' -f1)" "rig_error UNDER_DOWN_S 6 is not under UNDER_WORK_S 6 "
defaults=$(
    RECS=""; UPLOAD=1
    # shellcheck source=tests/kernel/cache-under-record.sh
    . "$SCRIPT"
    echo "$UNDER_DOWN_S $UNDER_PAST_S $UNDER_WORK_S"
)
is "the defaults: UNDER_DOWN_S under UNDER_PAST_S under UNDER_WORK_S" "$defaults" "300 720 900"
is "UNDER_PAST_S under UNDER_WORK_S, or the course's own error" \
    "$(work_with 0 30 6 0 0 6 2> /dev/null | cut -d'|' -f1)" "rig_error UNDER_PAST_S 6 is not under UNDER_WORK_S 6 "
# The planted faults: a writer that stops at its bytes without asking
# the status, and one that asks with no end but UNDER_WORK_S. Each is
# caught by the tests above.
sed 's/^          if \[ "\$p" = 0 \]; then echo yes/          if true; then echo yes/' "$SCRIPT" > "$T/early.sh"
is "planted: a writer that stops at its bytes is caught" \
    "$(grep -c 'if true; then echo yes' "$T/early.sh") $([ "$(past_course "$T/early.sh")" = "yes 5 $((5 << 22)) yes 0" ] && echo missed || echo caught)" \
    "1 caught"
sed 's/^    \[ "\$over" -gt 0 \] || return 1$/    [ "$over" -gt 0 ] || [ "$(sed -n "s\/^cache_past_bound \/\/p" <<< "$st")" -ge 1 ] || return 1/' "$SCRIPT" > "$T/pastbound.sh"
is "planted: a writer that stops on cache_past_bound with no overshoot is caught" \
    "$(grep -c 'cache_past_bound /' "$T/pastbound.sh") $([ "$(bound_course "$T/pastbound.sh")" = "no - 1" ] && echo missed || echo caught)" \
    "1 caught"
sed '/^          if \[ "\$UNDER_NOW" -ge "\$past_until" \]/d' "$SCRIPT" > "$T/nodeadline.sh"
is "planted: a writer that asks until UNDER_WORK_S is caught" \
    "$(grep -c 'past_until" ]' "$T/nodeadline.sh") $([ "$(never_course "$T/nodeadline.sh")" = "no yes 0" ] && echo missed || echo caught)" \
    "0 caught"
# The seam. A slow machine: the writer's first file takes LAG real
# seconds more, or each status read LAG_READ, longer than the course's
# limit in that test; what the course prints is the same, since its
# clock is the test's.
# The limit's course with work.tsv's ended, past and past_s: past 0.1 s in.
limit_said() { limit_course "$1"; echo "$(work_key ended) $(work_key past) $(work_key past_s)"; }
LIMIT_SAID="$LIMIT
limit yes 0"
is "a slow machine, the reads never past: the same stall" "$(LAG=3 notpast)" "$NOTPAST"
is "... and no read showed the count: the same stall" "$(LAG=3 work_with 0 2 60 0 nocount)" "$NOCOUNT"
is "... and a writer not ended at UNDER_WORK_S: the same verdict" "$(LAG=3 limit_said)" "$LIMIT_SAID"
is "... and a status never past: past no at UNDER_PAST_S" "$(LAG=6 never_course)" "no yes 0"
is "... and the reads in the background: one a second" "$(LAG_READ=2 held_trail)" "5|0"
# The planted fault: the work read on the shell's SECONDS and not through
# the seam; each of the five is caught on the slow machine.
sed '/^under_now() {/!s/\<UNDER_NOW\>/SECONDS/g' "$SCRIPT" > "$T/offseam.sh"
caught_if() { if [ "$1" = "$2" ]; then echo missed; else echo caught; fi; }
is "planted: the work not on the seam's clock is caught on a slow machine, in each" \
    "$(caught_if "$(LAG=3 notpast "$T/offseam.sh")" "$NOTPAST") $(caught_if "$(LAG=3 WSCRIPT=$T/offseam.sh work_with 0 2 60 0 nocount)" "$NOCOUNT") $(caught_if "$(LAG=3 limit_said "$T/offseam.sh")" "$LIMIT_SAID") $(caught_if "$(LAG=6 never_course "$T/offseam.sh")" "no yes 0") $(caught_if "$(LAG_READ=2 held_trail "$T/offseam.sh")" "5|0")" \
    "caught caught caught caught caught"
# The shell's clock is read in under_now and nowhere else, so nothing of
# the course runs beside the seam.
clock_reads() { grep -vE '^ *#' "$1" | grep -oE '\<SECONDS\>' | wc -l; }
is "the shell's clock is read in under_now alone" \
    "$(clock_reads "$SCRIPT") $(grep -c '^under_now() { UNDER_NOW=\$SECONDS; }$' "$SCRIPT")" "1 1"
is "planted: a read of the shell's clock beside the seam is caught" \
    "$(sed '0,/^        end_s=/ s/^        end_s=\$((UNDER_NOW/        end_s=$((SECONDS/' "$SCRIPT" > "$T/beside.sh"; clock_reads "$T/beside.sh")" 2
# No rig takes another clock by accident: an under_now or an UNDER_NOW of
# the environment is not taken, and no file of the rigs, the benchmark or
# the workflows but the course names either.
env_clock() { # SCRIPT -> the clock the course reads with another in the environment
    (
        under_now() { UNDER_NOW=5; }
        export -f under_now
        RECS="" UPLOAD=1 UNDER_NOW=6 bash -c '. "$1" 2> /dev/null; SECONDS=4000; under_now; [ "$UNDER_NOW" -ge 4000 ] && echo shell || echo "$UNDER_NOW"' _ "$1"
    )
}
is "a clock in the environment is not taken" "$(env_clock "$SCRIPT")" shell
sed 's/^under_now() {/declare -F under_now > \/dev\/null || &/' "$SCRIPT" > "$T/envclock.sh"
is "planted: a course that keeps the environment's clock is caught" \
    "$(grep -c '^declare -F under_now' "$T/envclock.sh") $(env_clock "$T/envclock.sh")" "1 5"
names_clock() { # DIR...: the files that name the seam, but the course and this test
    grep -rlE '\<(under_now|UNDER_NOW)\>' "$@" | sed 's|.*/||' \
        | grep -vxE 'cache-under-record\.sh|test_cache_under_record\.sh' | sort | tr '\n' ' '
}
is "no other file names the seam" "$(names_clock "$HERE/.." "$HERE/../../.github")" ""
mkdir -p "$T/planted"; echo 'under_now() { UNDER_NOW=0; }' > "$T/planted/some-record.sh"
is "planted: another file that defines the clock is caught" \
    "$(names_clock "$HERE/.." "$HERE/../../.github" "$T/planted")" "some-record.sh "
# The hydration before the store goes down: UNDER_LOADED set to 1 where
# the module has them, tune.txt saying each; the scrub, then the
# uploader at rest; a scrub that fails, or an uploader not at rest, the
# rig's error. Prints the calls, the rig errors and tune.txt.
hydrate_with() { # SCRUB_RC STATE HELD [CUT_GROUP] (the pool's last group is 45)
    rm -rf "${T:?}/hy"; mkdir -p "$T/hy/r/u" "$T/hy/params"
    echo 0 > "$T/hy/params/metaslab_debug_load"
    (
        RECS=""; UPLOAD=1
        # shellcheck source=tests/kernel/cache-under-record.sh
        . "$SCRIPT"
        RDIR=$T/hy/r; CDIR=$T/hy/r/u; ZFS_PARAMS=$T/hy/params; POOL=p
        zfs_tune() { echo "tune $1 $2" >> "$T/hy/calls"; echo "$2" > "$ZFS_PARAMS/$1"; }
        lim() { echo "lim $1" >> "$T/hy/calls"; shift; "$@"; }
        eval "zpool() { echo \"zpool \$*\" >> \"$T/hy/calls\"; return $1; }"
        eval "cache_rest() { echo \"rest \$*\" >> \"$T/hy/calls\"; printf 'seconds 1\\nupload_state %s\\ncuts_held %s\\ncut_group %s\\npool_group 45\\n' $2 $3 ${4:-45} > \"\$RDIR/\$1\"; }"
        rig_error() { echo "rig_error $*" >> "$T/hy/calls"; exit 2; }
        under_tune_loaded
        under_hydrate
    ) > "$T/hy/out" 2>&1
    printf '%s|%s' "$(tr '\n' ' ' < "$T/hy/calls")" "$(tr '\t\n' ': ' < "$T/hy/r/u/tune.txt")"
}
is "hydration: the metaslab parameters set where present, the scrub, then the uploader at rest" \
    "$(hydrate_with 0 idle 0)" \
    "tune metaslab_debug_load 1 lim 900 zpool scrub -w p rest u/pre-down.txt |metaslab_debug_load:1 metaslab_debug_unload:absent "
is "... the scrub's status kept, and the drain's" "$(cat "$T/hy/r/u/prescrub.rc") $(head -n 1 "$T/hy/r/u/pre-down.txt")" "0 seconds 1"
is "hydration: a scrub that fails is the rig's error, before the drain" \
    "$(hydrate_with 1 idle 0 | cut -d'|' -f1 | sed 's/: .*//')" \
    "tune metaslab_debug_load 1 lim 900 zpool scrub -w p rig_error zpool scrub -w before the store went down ended 1"
is "hydration: an uploader not at rest is the rig's error" \
    "$(hydrate_with 0 uploading 1 | cut -d'|' -f1 | sed 's/.*rig_error/rig_error/')" \
    "rig_error the uploader was not at rest after the scrub, before the store went down (pre-down.txt) "
is "... nor with a cut held" "$(hydrate_with 0 idle 1 | cut -d'|' -f1 | grep -c 'rig_error the uploader was not at rest')" 1
is "planted: ... nor idle in a status that does not count the cut of the pool's last group" \
    "$(hydrate_with 0 idle 0 44 | cut -d'|' -f1 | grep -c 'rig_error the uploader was not at rest')" 1
live=$(
    RECS=""; UPLOAD=1
    # shellcheck source=tests/kernel/cache-under-record.sh
    . "$SCRIPT"
    echo $((UNDER_FILES * 4 <= 128))
)
is "the live data rewritten in turn stays a quarter of the pool or less: UNDER_FILES x 4 MiB <= 128 MiB" "$live" 1
# VAR: cache-under-record.sh sourced for cunder with the store's two
# commands given but VAR (none: both); its status.
sourced_without() {
    (
        RECS="cunder"; UPLOAD=1; S3_DOWN=x; S3_UP=x
        [ -z "$1" ] || eval "$1="
        # shellcheck source=tests/kernel/cache-under-record.sh
        . "$SCRIPT"
    ) > /dev/null 2>&1 || return $?
}
for v in S3_DOWN S3_UP; do
    rc=0; sourced_without "$v" || rc=$?
    is "the course needs $v" "$rc" 64
done
rc=0; sourced_without "" || rc=$?
is "... and starts with both" "$rc" 0
is "the rig's workflow gives the store's commands" \
    "$(grep -c 'CUT_S3_DOWN="docker stop minio"' "$HERE/../../.github/workflows/skyzfs-cache-rig.yml")$(grep -c "CUT_S3_UP='docker start minio" "$HERE/../../.github/workflows/skyzfs-cache-rig.yml")" 11

# The course's order.
is "the course: the seed, the value lowered and read back, the runs at it, then a serve of its own" \
    "$(order_of rec_cunder '^    (under_dirty dirty-(0|low)|clone_seed|zfs_tune|under_runs low|DAEMON_GONE=1)')" \
    "under_dirty clone_seed zfs_tune under_dirty under_runs DAEMON_GONE=1 "
is "the raise between serve 1's stop and serve 2's start, read back, then the runs again, before serve 2" \
    "$(order_of rec_cunder '^    (if .*under_serve 1|    cache_stop 1|zfs_untune|under_dirty dirty-raised|under_runs raised|under_serve 2)')" \
    "if cache_stop zfs_untune under_dirty under_runs under_serve "
is "after serve 2: the pool, the work, the status and zpool status (the store still down), the store back, export, drain, the files at rest" \
    "$(order_of rec_cunder '^    (import_pool|under_work|timeout 30|lim 60 zpool status|under_store|export_pool|drain|under_at_rest)')" \
    "import_pool under_work timeout lim under_store export_pool drain under_at_rest "
is "after serve 2: the metaslabs kept loaded before the import, the pool hydrated after it, then the work (the store down)" \
    "$(order_of rec_cunder '^    (under_serve 2|under_tune_loaded|import_pool|under_hydrate|under_work)')" \
    "under_serve under_tune_loaded import_pool under_hydrate under_work "
is "the store brought back once in the course, after the work" \
    "$(body_of rec_cunder | grep -c '^    under_store up$')" 1
is "the work takes the store down before its writer starts" \
    "$(order_of under_work '^    (under_store down|\( w=0|WRITER=\$!)')" "under_store ( WRITER=\$! "
is "at rest: the lengths, the status, the lengths again" \
    "$(order_of under_at_rest '^    (under_sizes|sleep|timeout 30)')" "under_sizes sleep timeout under_sizes "
is "the work writes UNDER_WRITE_FACTOR times the bound served" \
    "$(body_of rec_cunder | grep -c 'under_work \$((least \* UNDER_WRITE_FACTOR))')" 1
is "a writer past its limit is a verdict, and the course ends there" \
    "$(body_of under_work | grep -c 'cache_verdict workload')" 1
is "every run keeps the directory, the bucket and the pins on both sides" \
    "$(order_of under_run '^    (under_ls|under_sums|under_bucket|under_pins|case|echo)')" \
    "under_ls under_sums under_bucket under_pins case echo under_ls under_sums under_bucket under_pins "

# Wiring.
is "cut-record.sh knows cunder by name, with the uploads" \
    "$(grep -c '^UNDER_NAMED="cunder"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$UNDER_NAMED[ \"]' "$CUT")" 11
is "cut-record.sh sources the course" "$(grep -c '^\. "\$HERE/cache-under-record.sh"$' "$CUT")" 1
is "cache_check.py hands cunder to its check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c; print(c.UNDER_COURSES)' "$HERE")" \
    "('cunder',)"
# shellcheck source=tests/kernel/cache-under-record.sh
cases=$( (RECS=""; UPLOAD=1; . "$SCRIPT"; echo "$UNDER_CASES") )
is "the course's runs are the check's table, in its order" "$cases" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_under_check as u; print(" ".join(f"{k}:{c}:{r}:{w}:{o or chr(45)}" for k, (c, r, _, w, o) in u.CASES.items()))' "$HERE")"
is "the rig's workflow lists the bucket for the course" \
    "$(grep -c 'CUT_S3_LIST=' "$HERE/../../.github/workflows/skyzfs-cache-rig.yml")" 1

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
