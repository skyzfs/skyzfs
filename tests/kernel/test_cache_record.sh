#!/bin/bash
# Tests of the cache rig's courses (cache-record.sh): the kill step
# (cache_kill) run against a fake serve, for each way serve 2 can end,
# and the order of the other steps, on which the check's premises rest,
# and the wiring into cut-record.sh. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
# shellcheck source=tests/kernel/cache-record.sh
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-record.sh
CUT=$HERE/cut-record.sh
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

# The kill step against a fake serve. The fake ends by itself with
# SIGKILL at its hook (SCEN fires), or never (SCEN never); serves without
# a hook run until stopped. status_until answers from UP1 and UP2.
run_kill() { # point scen up1 up2 -> files in $T/k
    rm -rf "${T:?}/k"; mkdir -p "$T/k/c"
    (
        set -euo pipefail
        RECS=""; CACHE_NAMED=""; UPLOAD=1
        # shellcheck source=tests/kernel/cache-record.sh
        . "$SCRIPT"
        eval "$(sed -n '/^serve_end() {$/,/^}$/p' "$CUT")"
        RDIR=$T/k; CDIR=$T/k/c; WORK=$T/k; NAME=t; CACHE_KILL_WAIT_S=2
        SCEN=$2; UP1=$3; UP2=$4
        : > "$CDIR/verdicts.tsv"
        log() { :; }
        rig_error() { echo "$*" >> "$T/k/rig-error.txt"; exit 2; }
        cache_writer() { echo writer >> "$T/k/steps"; }
        cache_writer_end() { echo writer-end >> "$T/k/steps"; }
        cache_volume() { echo "volume $1" >> "$T/k/steps"; }
        cache_log() { echo "log $1" >> "$T/k/steps"; }
        nbrow() { : > "$RDIR/$1"; echo "row $1" >> "$T/k/steps"; }
        drain() { : > "$RDIR/$1"; echo "drain $1 $2 $3" >> "$T/k/steps"; }
        status_until() {
            local up=$UP1
            [ "$1" != up-2.txt ] || up=$UP2
            echo "status $1" >> "$T/k/steps"
            [ "$up" = 1 ]
        }
        serve_start() {
            local k=$1
            printf '%s\n' "${SERVE_ARGS[*]}" > "$T/k/args.$k"
            echo "serve $k" >> "$T/k/steps"
            SERVE_LOG=$T/k/serve-$k.log; : > "$SERVE_LOG"
            if [ "$k" = 2 ] && [ "${#SERVE_ARGS[@]}" -gt 0 ] && [ "$SCEN" = fires ]; then
                bash -c 'sleep 0.5; kill -9 $$' &
            else
                command sleep 1000 &
            fi
            SERVE_PID=$!
        }
        cache_stop() {
            echo "stop $1" >> "$T/k/steps"
            kill -TERM "$SERVE_PID"; serve_end 10 || true
        }
        sleep() { command sleep "$(awk -v s="$1" 'BEGIN { print (s > 1 ? 0.05 : s) }')"; }
        SERVE_ARGS=(); serve_start 1
        cache_kill "$1"
        kill "$SERVE_PID" 2>/dev/null || true
    ) > "$T/k/out" 2>&1
    echo $? > "$T/k/rc"
}
pins() { cut -f 1 "$T/k/c/verdicts.tsv" | tr '\n' ' '; }

run_kill swap:1 fires 1 1
is "a hook that fires: the course goes on (rc 0)" "$(cat "$T/k/rc")" 0
is "a hook that fires: serve 2 has the point, serves 1 and 3 none" \
    "$(cat "$T/k/args.1")|$(cat "$T/k/args.2")|$(cat "$T/k/args.3")" "|--kill-at-upload swap:1|"
is "a hook that fires: 137 by the hook" "$(cat "$T/k/c/kill.tsv")" "swap:1	137	hook"
is "a hook that fires: no verdict" "$(pins)" ""
is "a hook that fires: serve 1 uploads, its writer ends and it drains before its stop; serve 2's base read before its writer; the row and log after the kill, before serve 3" \
    "$(tr '\n' ' ' < "$T/k/steps")" \
    "serve 1 writer status up-1.txt writer-end drain kill-pre-drain.txt idle 1 stop 1 serve 2 volume 2 writer row kill-row.txt log kill-log.txt serve 3 writer-end "

run_kill pending:1 never 1 1
is "a hook that never fires: the course goes on" "$(cat "$T/k/rc")" 0
is "a hook that never fires: a verdict killed_at_point" "$(pins)" "killed_at_point "
is "a hook that never fires: the rig ended serve 2 (137, none)" "$(cat "$T/k/c/kill.tsv")" "pending:1	137	none"

run_kill kill never 1 1
is "ckill: serve 2 has no hook" "$(cat "$T/k/args.2")" ""
is "ckill: the rig's kill -9 once serve 2 uploaded" "$(cat "$T/k/c/kill.tsv")" "kill	137	rig"
is "ckill: no verdict" "$(pins)" ""
is "ckill: serve 2's upload is waited for before the kill" \
    "$(grep -c '^status up-2.txt$' "$T/k/steps")" 1

run_kill kill never 1 0
is "ckill, serve 2 uploads nothing: verdicts uploads and killed_at_point, the rig ends it" \
    "$(pins)|$(cat "$T/k/c/kill.tsv")" "uploads killed_at_point |kill	137	none"

run_kill put:1 fires 0 1
is "serve 1 uploads nothing: a verdict, and the course goes on to its point" \
    "$(pins)|$(cat "$T/k/c/kill.tsv")" "uploads |put:1	137	hook"

# serve 2's base: a failed read is left for the check, not the rig's
# error (a hook may kill serve 2 before it answers); serve 1's is not.
(
    RECS=""; UPLOAD=1
    . "$SCRIPT"
    CDIR=$T; VOL=$T/none; RUN=$T/none; SKYZFSD=false
    rig_error() { echo "rig_error"; exit 2; }
    cache_volume 2 soft && echo "soft goes on"
    cache_volume 1
    echo "not reached"
) > "$T/vol.out" 2>&1
is "cache_volume: soft goes on after a failed read, plain is the rig's error" "$(tr '\n' ' ' < "$T/vol.out")" "soft goes on rig_error "

# The points.
(
    RECS=""; CACHE_NAMED=""; UPLOAD=1
    . "$SCRIPT"
    printf '%s ' "$(cache_point cput)" "$(cache_point cpend)" "$(cache_point cswap)" "$(cache_point cadv)" \
        "$(cache_point ckill)" "$(cache_point cnodesc)"
    cache_point other || printf 'refused'
) > "$T/points"
is "each course's point" "$(cat "$T/points")" "put:1 pending:1 swap:1 advance:1 kill none refused"
is "the create's options, by default and from CUT_CACHE_CREATE" \
    "$( (RECS=""; UPLOAD=1; . "$SCRIPT"; echo "${CACHE_CREATE[*]}") )|$( (RECS=""; UPLOAD=1; CUT_CACHE_CREATE="--cache --of head"; . "$SCRIPT"; echo "${CACHE_CREATE[*]}") )" \
    "--cache-of-head|--cache --of head"
is "a cache course without the uploads is refused (64)" \
    "$( (RECS="cput"; CACHE_NAMED="cput"; UPLOAD=0; . "$SCRIPT") > /dev/null 2>&1; echo $?)" 64

# The order of the steps.
is "the seed: pool, files, export, drain and row, watcher stopped, log, rig-base, serve stopped, detach" \
    "$(order_of cache_seed '^    (create_pool|load|export_pool|end_row|watcher_stop|cache_log|nodeb copy-ref|cache_stop|timeout 60)')" \
    "create_pool load export_pool end_row watcher_stop cache_log nodeb cache_stop timeout "
is "the seed's request log, instances and serve log moved apart before C's first serve" \
    "$(body_of cache_seed | grep -cE '^    mv "\$RDIR/(requests.tsv|instances.tsv|serve.log)" ')" 3
is "C: created with the cache option and the volume's place, served, its base read, imported, the seed read through it" \
    "$(order_of cache_begin '^    (timeout 90|serve_start|cache_volume|import_pool|\(cd)')" \
    "timeout serve_start cache_volume import_pool (cd "
is "C's create names the seed's volume in object storage" \
    "$(body_of cache_begin | grep -c -- '--volume "cut-\$NAME" "\${CACHE_CREATE\[@\]}"')" 1
is "the end: files, cend and its digests, export, drain and row, log, stop 3, serve 4, its volume" \
    "$(order_of cache_end '^    (load|z 60 zfs snapshot|\(cd|export_pool|end_row|cache_log|cache_stop|serve_start|cache_volume)')" \
    "load z (cd export_pool end_row cache_log cache_stop serve_start cache_volume "
is "the end keeps serve 3's status at rest (the drain's) as end-status.txt" \
    "$(body_of cache_end | grep -c 'cp "\$RDIR/end-drain.txt" "\$CDIR/end-status.txt"')" 1
is "a course: verdicts emptied, the daemon's wrongs and the rig's errors judged, then seed, begin, kill, end" \
    "$(order_of cache_course '^    (: >|ON_DAEMON_WRONG|ON_RIG_ERROR|cache_seed|cache_begin|cache_kill|cache_end)')" \
    ": ON_DAEMON_WRONG=cache_verdict ON_RIG_ERROR=cache_judged cache_seed cache_begin cache_kill cache_end "
is "cnodesc: node B's commit is guarded by the row it read, and waits for C at rest first" \
    "$(order_of rec_cnodesc '^    (drain|for _i)|^        (nbrow|guarded)')" \
    "drain for nbrow guarded "
is "cnodesc: the status until no_descent, then 20 s more, then the row and log after" \
    "$(order_of rec_cnodesc '^    (until|sleep 20|ustatus|nbrow row-after|cache_log log-after|export_pool)')" \
    "until sleep ustatus nbrow cache_log export_pool "
is "cache_stop: a serve that does not stop 0 on SIGTERM is a verdict daemon_stopped, not the rig's error" \
    "$(body_of cache_stop | grep -c 'cache_verdict daemon_stopped')" 2
is "cache_judged: 1 with a verdict, else 2" \
    "$( (CDIR=$T; printf 'x\ty\n' > "$T/verdicts.tsv"; RECS=""; UPLOAD=1; . "$SCRIPT"; cache_judged; echo $?) )|$( (CDIR=$T; : > "$T/verdicts.tsv"; RECS=""; UPLOAD=1; . "$SCRIPT"; cache_judged; echo $?) )" "1|2"

# Wiring.
is "cut-record.sh knows the courses by name, with the uploads" \
    "$(grep -c '^CACHE_NAMED="cput cpend cswap cadv ckill cnodesc"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$CACHE_NAMED[ \"]' "$CUT")" 11
is "cut-record.sh sources the courses" "$(grep -c '^\. "\$HERE/cache-record.sh"$' "$CUT")" 1
is "the check knows the same courses and points" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c; print(" ".join(f"{k}={v}" for k, v in c.COURSES.items()))' "$HERE")" \
    "cput=put:1 cpend=pending:1 cswap=swap:1 cadv=advance:1 ckill=kill cnodesc=none"

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
