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
        cache_counted() { echo counted >> "$T/k/steps"; CACHE_LAST=33; }
        cache_volume() { echo "volume $*" >> "$T/k/steps"; }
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
            elif [ "$k" = 2 ] && [ "$SCEN" = exits3 ]; then
                bash -c 'sleep 0.5; exit 3' &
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
    "serve 1 writer status up-1.txt writer-end counted drain kill-pre-drain.txt idle 1 stop 1 serve 2 volume 2 soft writer row kill-row.txt log kill-log.txt serve 3 writer-end "

run_kill advance:1 exits3 1 1
is "serve 2 that ends by itself with 3: kill.tsv has its status, not 137" "$(cat "$T/k/c/kill.tsv")" "advance:1	3	hook"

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

# Serve 1's rest and the status's lag (run 51317144922, cswap): the
# daemon writes its status every 100 ms, so a status read as the pool's
# last sync returns can be from before that sync's cut. Serve 1 was then
# stopped with the cut held, and serve 2 committed it, and died at its
# hook, before it was asked for its base. The daemon here is a fake whose
# status answers in turn from status.1, status.2, ... (the last again and
# again), and which holds a cut until it has answered with the last; a
# serve 2 given a held cut dies at its hook before anything is asked of
# it, and one with none once the writer writes. cut-record.sh's own drain
# and kstat readers, and the kstat of that run.
cat > "$T/skyzfsd-lag" <<'EOF'
#!/bin/bash
cd "$(dirname "$0")/g" || exit 9
case $1 in
status)
    n=$(($(cat asked) + 1)); echo "$n" > asked
    last=$(ls status.* | wc -l); [ "$n" -le "$last" ] || n=$last
    [ "$n" -lt "$last" ] || rm -f held
    cat "status.$n" ;;
volume)
    if kill -0 "$(cat pid)" 2>/dev/null; then echo "volume id=ab base=$(printf '2b%.0s' {1..32})"
    else echo "skyzfsd: no answer from the daemon's channel: Connection refused (os error 111)"; exit 1; fi ;;
esac
EOF
chmod +x "$T/skyzfsd-lag"
KSTAT_HEAD='txg      birth            state ndirty       nread        nwritten     reads    writes   otime        qtime        wtime        stime'
kstat_row() { printf '%s 212707478071 %s 0 8192 %s 2 34 903816 882 8622 32665424\n' "$1" "$2" "$3"; }
kstat_33() { echo "$KSTAT_HEAD"; kstat_row 31 C 757760; kstat_row 32 C 0; kstat_row 33 "${1:-C}" 1462272; [ "${1:-C}" != C ] || kstat_row 34 C 0; kstat_row 35 O 0; }
run_lag() { # LIMIT_S STATUS... (each "STATE HELD GROUP"); the kstat in $T/kstat -> files in $T/g
    local limit=$1 n=0 st
    shift
    rm -rf "${T:?}/g"; mkdir -p "$T/g/c" "$T/g/kstat/p"
    cp "$T/kstat" "$T/g/kstat/p/txgs"
    for st in "$@"; do
        n=$((n + 1))
        # shellcheck disable=SC2086
        set -- $st
        printf 'state serving\ncut_group %s\ncuts_held %s\nupload_state %s\nupload_blocks 248\n' "$3" "$2" "$1" > "$T/g/status.$n"
    done
    echo 0 > "$T/g/asked"; : > "$T/g/held"
    (
        set -euo pipefail
        RECS=""; CACHE_NAMED=""; UPLOAD=1
        # shellcheck source=tests/kernel/cache-record.sh
        . "$SCRIPT"
        eval "$(sed -n '/^serve_end() {$/,/^}$/p; /^drain() {$/,/^}$/p; /^groups_written() {/p; /^txg_state() {/p' "$CUT")"
        RDIR=$T/g; CDIR=$T/g/c; WORK=$T/g; VOL=$T/g; RUN=$T/g; NAME=t; POOL=p; CACHE_KILL_WAIT_S=5
        SKYZFSD=$T/skyzfsd-lag; CACHE_KSTAT=$T/g/kstat; CACHE_COUNTED_S=$limit
        : > "$CDIR/verdicts.tsv"
        log() { :; }
        rig_error() { echo "$*" > "$T/g/rig-error.txt"; exit 2; }
        cache_writer() { touch "$T/g/writing"; }
        cache_writer_end() { rm -f "$T/g/writing"; }
        cache_uploaded() { :; }
        cache_log() { :; }
        nbrow() { : > "$RDIR/$1"; }
        serve_start() {
            SERVE_LOG=$T/g/serve-$1.log; : > "$SERVE_LOG"
            if [ "$1" = 2 ] && [ -e "$T/g/held" ]; then
                echo "test hook --kill-at-upload: killed after the swap of commit 1 (group 33) landed" > "$SERVE_LOG"
                bash -c 'kill -9 $$' &
                SERVE_PID=$!
                while kill -0 "$SERVE_PID" 2>/dev/null; do command sleep 0.05; done
            elif [ "$1" = 2 ]; then
                bash -c 'until [ -e "$1" ]; do sleep 0.05; done; kill -9 $$' _ "$T/g/writing" &
                SERVE_PID=$!
            else
                command sleep 1000 &
                SERVE_PID=$!
            fi
            echo "$SERVE_PID" > "$T/g/pid"
        }
        cache_stop() { kill -TERM "$SERVE_PID"; serve_end 10 || true; }
        sleep() { command sleep 0.05; }
        SERVE_ARGS=(); serve_start 1
        cache_kill swap:1
        kill "$SERVE_PID" 2>/dev/null || true
    ) > "$T/g/out" 2>&1
    echo $? > "$T/g/rc"
}
lag_said() { grep -E '^(cut_group|cuts_held|upload_state|pool_group) ' "$T/g/c/kill-pre-drain.txt" 2>&1 | tr '\n' ' '; }

kstat_33 > "$T/kstat"
run_lag 60 "idle 0 31" "idle 0 31" "committing 1 33" "idle 0 33"
is "a status from before the last sync's cut is not taken for rest: serve 2 says its base before its hook can fire" \
    "$(cat "$T/g/rc")|$(grep -o 'base=2b2b' "$T/g/c/volume-2.txt" 2>&1)|$(cat "$T/g/c/kill.tsv" 2>&1)" "0|base=2b2b|swap:1	137	hook"
is "... and the status kept is the one that counts that cut, with the pool's group" "$(lag_said)" \
    "cut_group 33 cuts_held 0 upload_state idle pool_group 33 "
run_lag 60 "idle 0 33"
is "a status that counts the last cut at once: the course goes on" "$(cat "$T/g/rc")|$(lag_said)" \
    "0|cut_group 33 cuts_held 0 upload_state idle pool_group 33 "
run_lag 1 "idle 0 31"
is "planted: a daemon that never cuts the pool's last group: the course goes on after its limit, and the file says both groups" \
    "$(cat "$T/g/rc")|$(lag_said)" "0|cut_group 31 cuts_held 0 upload_state idle pool_group 33 "
kstat_33 S > "$T/kstat"
run_lag 1 "idle 0 31"
is "planted: a pool that is still syncing at the limit is the rig's error" \
    "$(cat "$T/g/rc")|$(grep -c 'not quiet' "$T/g/rig-error.txt" 2>&1)" "2|1"
echo "$KSTAT_HEAD" > "$T/kstat"
run_lag 1 "idle 0 31"
is "planted: a kstat with no group is the rig's error" "$(cat "$T/g/rc")|$(grep -c 'no group' "$T/g/rig-error.txt" 2>&1)" "2|1"
is "cnodesc rests the same way: after its sync, before node B's commit" \
    "$(order_of rec_cnodesc '^    (z 60 zpool sync|cache_rest|drain|for _i)')" "z cache_rest for "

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

# cache_log: node B's log exit 0 and 4 are kept with their code; any
# other is the rig's error.
for want_rc in 0 4 5; do
    (
        RECS=""; UPLOAD=1
        . "$SCRIPT"
        CDIR=$T
        nodeb() { echo "log line"; echo "err line" >&2; return "$want_rc"; }
        rig_error() { echo "rig_error: $*"; exit 2; }
        cache_log lg.txt
        echo "rc $(cat "$T/lg.txt.rc") $(cat "$T/lg.txt")"
    ) > "$T/lg.out" 2>&1
    printf '%s|' "$(tr '\n' ' ' < "$T/lg.out")"
done > "$T/lg.all"
is "cache_log: 0 and 4 kept with their code, 5 the rig's error with node B's words" \
    "$(cat "$T/lg.all")" "rc 0 log line |rc 4 log line |rig_error: node B's log failed (5): err line |"

# cnodesc against fakes: node B's commit is taken again while the row
# moves, the row is then put guarded by the row the commit read, and the
# status is read until no_descent.
run_nodesc() { # moves-failing setrow-rc status-reads-before-no_descent [ROW]
    # ROW: what node B's row says before the commit (else a row with a
    # cut, a new one each read); with it, rig_error, cache_verdict and
    # cache_judged are the scripts' own.
    rm -rf "${T:?}/n"; mkdir -p "$T/n"
    (
        set -euo pipefail
        RECS=""; CACHE_NAMED=""; UPLOAD=1
        . "$SCRIPT"
        eval "$(sed -n '/^rowcut() {/p; /^skey() {/p' "$CUT")"
        RDIR=$T/n; NAME=cnodesc; POOL=p; OUT=$T/n; ROW=${4:-}
        FAILS=$1; SETRC=$2; ND=$3; reads=0; rows=0
        log() { :; }
        step() { echo "$*" >> "$T/n/steps"; }
        if [ -n "$ROW" ]; then
            eval "$(sed -n '/^rig_error() {$/,/^}$/p' "$CUT")"
        else
            rig_error() { echo "rig_error: $*" >> "$T/n/steps"; exit 2; }
            cache_verdict() { step "verdict $1"; }
        fi
        cache_seed() { step seed; }
        cache_begin() { step begin; }
        cache_writer() { step writer; }
        cache_writer_end() { step writer-end; }
        cache_uploaded() { step "uploaded $1"; }
        cache_counted() { CACHE_LAST=33; }
        z() { step "z $2 $3"; }
        drain() { : > "$RDIR/$1"; step "drain $1"; }
        nbrow() {
            rows=$((rows + 1))
            if [ -n "$ROW" ]; then printf '%b\n' "$ROW" > "$RDIR/$1"; else printf 'row\taaaa\t%s\t7\n' "$rows" > "$RDIR/$1"; fi
            step "row $1 $rows"
        }
        guarded() {
            local f=$1 row=$2; shift 2
            step "guarded $row $*"; : > "$RDIR/$f"
            if [ "$1" = move-head ]; then
                [ "$FAILS" -gt 0 ] || return 0
                FAILS=$((FAILS - 1)); return 6
            fi
            return "$SETRC"
        }
        ustatus() {
            reads=$((reads + 1)); step "status $reads"
            if [ "$reads" -gt "$ND" ]; then echo "upload_state no_descent" > "$RDIR/$1"; else echo "upload_state uploading" > "$RDIR/$1"; fi
        }
        cache_log() { : > "$CDIR/$1"; step "log $1"; }
        export_pool() { step export; }
        sleep() { :; }
        rec_cnodesc
    ) > "$T/n/out" 2>&1
    echo $? > "$T/n/rc"
}
run_nodesc 2 0 3
is "cnodesc: node B's commit taken again while the row moves, each time on the row just read" \
    "$(grep -E '^(row nodesc|guarded)' "$T/n/steps" | grep -v set-row | tr '\n' ' ')" \
    "row nodesc-row.txt 1 guarded aaaa:1:7 move-head --at 0 --group 1007 row nodesc-row.txt 2 guarded aaaa:2:7 move-head --at 0 --group 1007 row nodesc-row.txt 3 guarded aaaa:3:7 move-head --at 0 --group 1007 "
is "cnodesc: the row put once, guarded by the row the commit read, a foreign state, the commit's group" \
    "$(grep set-row "$T/n/steps")" "guarded aaaa:3:7 set-row --row 5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a:1:1007"
is "cnodesc: the status read until no_descent (4 reads), then once more after 20 s" \
    "$(grep -c '^status' "$T/n/steps")|$(cat "$T/n/rc")" "5|0"
is "cnodesc: the commit's, the row's and the put's files kept in c/" \
    "$(for f in moved.txt nodesc-row.txt rowset.txt nodesc-status.txt row-after.txt nodesc-before.txt; do
        [ -e "$T/n/c/$f" ] && printf '%s ' "$f" || printf 'no-%s ' "$f"; done)" \
    "moved.txt nodesc-row.txt rowset.txt nodesc-status.txt row-after.txt nodesc-before.txt "
run_nodesc 0 6 0
is "cnodesc: a row that moved before its put is the rig's error, and nothing after it runs" \
    "$(cat "$T/n/rc")|$(grep -c '^rig_error: the row moved between' "$T/n/steps")|$(grep -c '^status' "$T/n/steps")" "2|1|0"
run_nodesc 5 0 0
is "cnodesc: five moves in a row is the rig's error" \
    "$(cat "$T/n/rc")|$(grep -c '^rig_error: node B.s commit found the row moved five times' "$T/n/steps")" "2|1"

# A row that names no cut before node B's commit (the review of #220,
# D2): kept in c/, the course's verdict, and the recording ends 1, not
# 2, with nothing of node B's commit tried.
for row in 'row\tnone' "row\tunreadable\t$(printf 'ab%.0s' {1..32})"; do
    run_nodesc 0 0 0 "$row"
    is "cnodesc: $(printf '%b' "$row" | cut -f2) before node B's commit is the course's verdict, and ends 1" \
        "$(cat "$T/n/rc")|$(cut -f1 "$T/n/c/verdicts.tsv" 2>&1)|$(cat "$T/n/c/nodesc-row.txt" 2>&1)|$(grep -c '^guarded' "$T/n/steps")|$(cut -f2 "$T/n/recordings.tsv")" \
        "1|nodesc_row|$(printf '%b' "$row")|0|rig error"
done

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
    "$(order_of rec_cnodesc '^    (cache_rest|for _i)|^        (nbrow|guarded)')" \
    "cache_rest for nbrow guarded "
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

# The start check's plant (#267): offered where the daemon's help names it
# among --plant's words, its option and word then in START_PLANT and the
# file; not offered by a daemon from before #267; a help that fails is the
# rig's error. The usages are the daemon's before and at #267's head.
mkdir -p "$T/sp"
printf '%s\n' 'usage: skyzfsd serve ...' '                 [--plant hold-error|no-fallback|no-evict|no-wake|no-start-check|punch-first]' > "$T/sp/help-267"
printf '%s\n' 'usage: skyzfsd serve ...' '                 [--plant hold-error|no-fallback|no-evict|no-wake|punch-first]' > "$T/sp/help-old"
printf '%s\n' 'usage: skyzfsd serve ...' '                 [--plant hold-error|no-no-start-check|no-start-checks]' > "$T/sp/help-elsewhere"
for v in 267 old elsewhere fails; do
    if [ "$v" = fails ]; then printf '#!/bin/sh\necho broken >&2; exit 3\n' > "$T/sp/skyzfsd-$v"
    else printf '#!/bin/sh\ncat %s\n' "$T/sp/help-$v" > "$T/sp/skyzfsd-$v"; fi
    chmod +x "$T/sp/skyzfsd-$v"
    ( RECS=""; CACHE_NAMED=""; UPLOAD=1
      # shellcheck source=tests/kernel/cache-record.sh
      . "$SCRIPT"
      rig_error() { echo "rig_error $*"; exit 2; }
      CDIR=$T/sp; SKYZFSD=$T/sp/skyzfsd-$v; START_PLANT=(stale)
      cache_start_plant "plant-$v.txt"
      echo "${#START_PLANT[@]} ${START_PLANT[*]}|$(cat "$CDIR/plant-$v.txt")" ) > "$T/sp/got-$v" 2>&1
done
is "the start check's plant offered (#267): its option and word, and the file says it" "$(cat "$T/sp/got-267")" "2 --plant no-start-check|no-start-check"
is "... not offered by a daemon from before #267: none, and the file says so" "$(cat "$T/sp/got-old")" "0 |not offered"
is "... not taken from a longer word that holds it" "$(cat "$T/sp/got-elsewhere")" "0 |not offered"
is "... a help that fails is the rig's error" "$(head -c 22 "$T/sp/got-fails")" "rig_error skyzfsd help"
is "the plant's word is the check's" "$(sed -n 's/^CACHE_START_PLANT=//p' "$SCRIPT")" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_start_check as c; print(c.PLANT)' "$HERE")"

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
