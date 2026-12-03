#!/bin/bash
# Tests of the daemon rig's forced-stop course (check e, M3.1c): the
# rig's own fs_course and check_e_forced, run against a made-up server
# that does what `serve --stop-limit-s N --hold-read-in-store S:OFFSET`
# of a test-hooks build does, and against servers wrong on purpose. No
# kernel, no ublk and no daemon are needed.
# Run: bash tests/kernel/test_daemon_forced.sh
# The rig's functions are cut from it and eval'ed: they read the
# variables set here and call the functions made up here.
# shellcheck disable=SC2034,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
RIG=$HERE/daemon-rig.sh
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
# shellcheck source=tests/kernel/looks.sh
. "$HERE/looks.sh"
if ! T=$(mktemp -d) || [ -z "$T" ] || [ ! -d "$T" ]; then echo "no temporary directory"; exit 2; fi
# The made-up server and client wait for this file: none outlives the test.
trap 'touch "$T/deleted"; sleep 0.5; rm -rf "${T:?}"' EXIT
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
has() { # name got part
    case $2 in *"$3"*) echo "ok   $1" ;; *) echo "FAIL $1: '$3' not in '$2'"; fails=$((fails + 1)) ;; esac
}

# The rig's constants and functions, as the rig has them. A one-line
# function is cut at its own line.
eval "$(sed -n '/^EXIT_FAILED=/p; /^EXIT_STOP_FORCED=/p; /^HOLD_AT=/p; /^RC_AT=/p; /^FS_AT=/p; /^FS_LIMIT_S=/p; /^FS_HOLD_S=/p' "$RIG")"
for f in rec pin ctl now_ms serve_wait job_end rc_pin rc_cleanup fs_course check_e_forced; do
    eval "$(sed -n "/^$f() .*}\$/{p;q}; /^$f() {/,/^}\$/p" "$RIG")"
    declare -F "$f" > /dev/null || { echo "FAIL the rig has no function $f"; exit 2; }
done
[ "${EXIT_STOP_FORCED:-}" = 11 ] && [ "${FS_LIMIT_S:-0}" -gt 0 ] && [ "${FS_AT:-0}" -gt 0 ] || { echo "FAIL the rig has no EXIT_STOP_FORCED, FS_LIMIT_S or FS_AT"; exit 2; }

OUT=$T/out; WORK=$T/work; mkdir -p "$OUT" "$WORK"
R=$OUT/results.tsv; : > "$R"
SKYZFSD=skyzfsd
export T

# The made-up server. SCEN says how it goes wrong; `ok` is what M3.1b
# and M3.1c say the daemon does. The device's state is $T/state; a
# request is a file $T/req.ID with its kind, answered by $T/done.ID
# (`lost`: answered and not carried out). Its status is $T/st.KEY.
FS=$T/server
cat > "$FS" <<'FSEOF'
#!/bin/bash
dir=$1; shift; where=""; limit=10
while [ $# -gt 0 ]; do
    case $1 in
        --hold-read-in-store) where=store; shift ;;
        --hold-one-request) where=queue; shift ;;
        --stop-limit-s) limit=$2; shift ;;
    esac
    shift
done
held_id=""
st() { echo "$2" > "$T/st.$1"; }
line() { echo "skyzfsd: the stop's limit (--stop-limit-s) passed while the store held requests: 1 request of device 9 left unanswered; serve ends without answering it, as after a kill" >&2; }
on_term() {
    # A forced stop: the store's hold, or (qforced) the queue's taken
    # for one in full.
    if [ -n "$held_id" ] && { { [ "$where" = store ] && [ "$SCEN" != orderly ]; } || [ "$SCEN" = qforced ]; }; then
        # early ends just under the limit, beyond the poll of serve_wait.
        case $SCEN in early) sleep "$((limit - 1)).55" ;; late) sleep $((limit + 6)) ;; *) sleep "$limit" ;; esac
        [ "$SCEN" != answered ] || echo done > "$T/done.$held_id"
        [ "$SCEN" = live ] || echo quiesced > "$T/state"
        [ "$SCEN" = noline ] || line
        case $SCEN in
            notforced) st stop_forced 0; st stop_left 1 ;;
            notleft) st stop_forced 1; st stop_left 0 ;;
            *) st stop_forced 1; st stop_left 1 ;;
        esac
        [ "$SCEN" != cmdfail ] || st commands_failed 1
        [ "$SCEN" != failed ] || st state failed
        [ "$SCEN" != exit3 ] || exit 3
        exit 11
    fi
    # A queue's hold taken for a forced one in part (#209's review, D1).
    if [ -n "$held_id" ] && [ "$where" = queue ]; then
        case $SCEN in
            qline0) sleep "$limit"; line ;;   # waits and says so, then stops in order
            qslow) sleep "$limit" ;;          # waits, says nothing, then stops in order
            qstatus0) sleep "$limit"; echo quiesced > "$T/state"; line; st stop_forced 0; st stop_left 0; exit 11 ;;
            qleft) st stop_left 1 ;;          # stops in order but counts one left
            qsays) line ;;                    # says it was forced, and is not
            qcmdfail) st commands_failed 1 ;; # a command fails on the way out
            qkeep) echo quiesced > "$T/state"; st stop_forced 0; st stop_left 0; exit 0 ;;   # keeps the read for the next serve
            qrc11) echo done > "$T/done.$held_id"; echo quiesced > "$T/state"; st stop_forced 0; st stop_left 0; exit 11 ;;
        esac
    fi
    # An orderly stop: what is held is answered (qlost: answered and
    # not carried out).
    if [ -n "$held_id" ]; then
        if [ "$SCEN" = qlost ]; then echo lost > "$T/done.$held_id"; else echo done > "$T/done.$held_id"; fi
    fi
    echo quiesced > "$T/state"
    # forced2: every orderly stop says stop_forced 1; qflag: the hook's
    # only; qforced2: the take-over's only.
    if [ "$SCEN" = forced2 ] || { [ "$SCEN" = qflag ] && [ -n "$where" ]; } || { [ "$SCEN" = qforced2 ] && [ -z "$where" ]; }; then
        st stop_forced 1
    else
        st stop_forced 0
    fi
    # qfailed: the queue's orderly stop leaves the volume failed.
    if [ -n "$where" ] && [ "$SCEN" = qfailed ]; then st state failed; fi
    [ "$SCEN" = qleft ] || st stop_left 0
    # cmdfail2: a command fails at the take-over's stop (a serve with no hook).
    if [ -z "$where" ] && [ "$SCEN" = cmdfail2 ]; then st commands_failed 1; fi
    # stop1: the take-over's stop (a serve with no hook) ends 1.
    if [ -z "$where" ] && [ "$SCEN" = stop1 ]; then exit 1; fi
    exit 0
}
trap on_term TERM
# Live only once the trap is set (#209's review, D2): a SIGTERM that
# comes just after the rig sees `live` is a stop, not the shell's death.
rm -f "$T/held"; st state serving; st commands_failed 0
echo live > "$T/state"
while :; do
    for f in "$T"/req.*; do
        case $f in *.tmp) continue ;; esac
        [ -e "$f" ] || continue
        id=${f#"$T"/req.}
        [ ! -e "$T/done.$id" ] && [ "$id" != "$held_id" ] || continue
        k=$(cat "$f")
        if [ -n "$where" ] && [ "$k" = read ] && [ -z "$held_id" ]; then
            held_id=$id; touch "$T/held"
            [ "$where" != store ] || [ "$SCEN" = silent ] || echo "skyzfsd: test hooks: the store holds a read of 4096 bytes at 3506438144 (--hold-read-in-store)" >&2
            continue
        fi
        if [ -z "$where" ] && [ "$SCEN/$k" = lost/read ]; then echo lost > "$T/done.$id"; else echo done > "$T/done.$id"; fi
    done
    sleep 0.05
done
FSEOF
chmod +x "$FS"
# The client's dd: a request of the device waits for its answer, then
# is carried out on $T/img; any other dd is the real one.
DD=$T/dd
cat > "$DD" <<'DDEOF'
#!/bin/bash
dev=/dev/ublkb9; args=(); kind=""
for a in "$@"; do
    case $a in
        "if=$dev") kind=read; args+=("if=$T/img") ;;
        "of=$dev") kind=write; args+=("of=$T/img") ;;
        iflag=*|oflag=*) ;;
        *) args+=("$a") ;;
    esac
done
[ -n "$kind" ] || exec dd "$@"
req() {
    local id=$$.$RANDOM
    echo "$1" > "$T/req.$id.tmp"; mv "$T/req.$id.tmp" "$T/req.$id"
    while [ ! -e "$T/done.$id" ]; do [ ! -e "$T/deleted" ] || exit 5; sleep 0.05; done
    cat "$T/done.$id"
}
a=$(req "$kind") || exit 5
[ "$a" = lost ] || dd "${args[@]}" || exit 1
# clientfail: the read is carried out and still fails.
if [ "$SCEN/$kind" = clientfail/read ]; then exit 1; fi
exit 0
DDEOF
chmod +x "$DD"
vol_up() { local impl=$1 dir=$2; shift 2; mkdir -p "$dir"; rm -f "$T"/req.* "$T"/done.* "$T/deleted" "$T/img" "$T/held" "$T"/st.*; serve_start "$impl" "$dir" "$@"; }
serve_start() {
    local dir=$2; shift 2
    rm -f "$T/state"
    "$FS" "$dir" "$@" 2>> "$dir.serve.log" &
    SERVE_PID=$!; BDEV=/dev/ublkb9; SERVE_RC=""
    for _ in $(seq 1 100); do [ "$(cat "$T/state" 2>/dev/null)" = live ] && return 0; sleep 0.05; done
    SERVE_RC="none"; return 2
}
ublk_state() { case $(cat "$T/state" 2>/dev/null) in live) echo LIVE ;; quiesced) echo QUIESCED ;; *) echo DEAD ;; esac; }
vol_stat() {
    case $3 in
        held) [ -e "$T/held" ] && echo 1 || echo 0 ;;
        *) cat "$T/st.$3" 2>/dev/null ;;
    esac
}
vol_detach() { touch "$T/deleted"; }
course() { :; }
step() { :; }

course_of() { # scenario name where -> FS_V, RCT_WHY
    SCEN=$1; export SCEN; shift
    rm -f "$T"/req.* "$T"/done.* "$T/deleted" "$T/img" "$T/held" "$T"/st.*
    fs_course "$@" > /dev/null 2>&1; FS_V=$?
}

course_of ok t-ok store
is "a read held in the store, a forced stop, a take-over: PASS" "$FS_V" 0
has "  serve's exit, time and line" "$RCT_WHY" "serve ended with exit 11 "
has "  its words" "$RCT_WHY" "saying: skyzfsd: the stop's limit (--stop-limit-s) passed"
has "  its status" "$RCT_WHY" "stop_forced 1, stop_left 1, state serving"
has "  the device waited" "$RCT_WHY" "the device then read QUIESCED; the client still waited 2 s after"
has "  the client ended after the take-over" "$RCT_WHY" "after the take-over the client exited 0"
has "  with the data" "$RCT_WHY" "the client read what was written"
has "  the next stop" "$RCT_WHY" "the next stop: exit 0, stop_forced 0, commands_failed 0"
has "  no command failed" "$RCT_WHY" "state serving, commands_failed 0"
is "  the queue's pin is not this run's: FAIL" "$FS_ORDER_V" 1

course_of ok t-queue queue
is "the control: a read held in the queue, let go at the stop, fails" "$FS_V" 1
is "  and its own pin: the stop is orderly" "$FS_ORDER_V" 0
has "  serve stopped in order" "$RCT_WHY" "serve ended with exit 0 "
has "  with no line of a forced stop" "$RCT_WHY" "NO LINE of a forced stop"
has "  the client was answered before the take-over" "$RCT_WHY" "the client had ended (0 "

# A queue's hold taken for a forced one, in full or in part: the
# orderly stop's pin fails each time (#209's review, D1 and S1).
course_of qforced t-qforced queue
is "a queue hold taken for a forced stop in full: the control passes" "$FS_V" 0
is "  and the orderly stop's pin fails" "$FS_ORDER_V" 1
course_of qline0 t-qline0 queue
is "a queue hold that waits the limit and says so, then 0: the orderly pin fails" "$FS_ORDER_V" 1
is "  and the control fails" "$FS_V" 1
course_of qslow t-qslow queue
is "a queue hold that waits the limit in silence, then 0: the orderly pin fails" "$FS_ORDER_V" 1
course_of qstatus0 t-qstatus0 queue
is "a queue hold that ends 11 with its line and stop_forced 0: the orderly pin fails" "$FS_ORDER_V" 1
is "  and the control fails" "$FS_V" 1
course_of qleft t-qleft queue
is "an orderly stop that counts stop_left 1: the orderly pin fails" "$FS_ORDER_V" 1
course_of qsays t-qsays queue
is "an orderly stop that says the forced stop's line: the orderly pin fails" "$FS_ORDER_V" 1
course_of qcmdfail t-qcmdfail queue
is "an orderly stop that fails a command: the orderly pin fails" "$FS_ORDER_V" 1
course_of qkeep t-qkeep queue
is "a stop that ends 0 and keeps the read for the take-over: the orderly pin fails" "$FS_ORDER_V" 1
has "  the client waited" "$RCT_WHY" "the client still waited 2 s after"
course_of qrc11 t-qrc11 queue
is "an orderly stop in all but its exit status 11: the orderly pin fails" "$FS_ORDER_V" 1
course_of qflag t-qflag queue
is "an orderly stop that says stop_forced 1: the orderly pin fails" "$FS_ORDER_V" 1
course_of qforced2 t-qforced2 queue
is "a take-over whose orderly stop says stop_forced 1: the orderly pin fails" "$FS_ORDER_V" 1
course_of qfailed t-qfailed queue
is "an orderly stop that leaves the volume failed: the orderly pin fails" "$FS_ORDER_V" 1
has "  says so" "$RCT_WHY" "state failed"
course_of qlost t-qlost queue
is "an orderly stop that answers the read and does not carry it out: the orderly pin fails" "$FS_ORDER_V" 1
has "  the client read something else" "$RCT_WHY" "the client read SOMETHING ELSE"
course_of stop1 t-qstop1 queue
is "a take-over whose stop ends 1: the orderly pin fails" "$FS_ORDER_V" 1
course_of clientfail t-qclientfail queue
is "a client whose read fails at the orderly stop: the orderly pin fails" "$FS_ORDER_V" 1
has "  the client's status" "$RCT_WHY" "the client had ended (1 "
course_of cmdfail2 t-qcmdfail2 queue
is "a command failed at the take-over's stop: the orderly pin fails" "$FS_ORDER_V" 1

course_of orderly t-orderly store
is "a stop that lets the store's read go fails" "$FS_V" 1
course_of early t-early store
is "a stop that ends just under its limit fails" "$FS_V" 1
has "  under the limit" "$RCT_WHY" "serve ended with exit 11 1"
course_of late t-late store
is "a stop that waits past the limit and 5 s fails" "$FS_V" 1
course_of noline t-noline store
is "an 11 with no line fails" "$FS_V" 1
course_of exit3 t-exit3 store
is "the line with another exit status fails" "$FS_V" 1
course_of notforced t-notforced store
is "a status that does not say stop_forced 1 fails" "$FS_V" 1
has "  says so" "$RCT_WHY" "stop_forced 0, stop_left 1,"
course_of notleft t-notleft store
is "a status that does not say stop_left 1 fails" "$FS_V" 1
has "  says so" "$RCT_WHY" "stop_forced 1, stop_left 0,"
course_of cmdfail t-cmdfail store
is "a forced stop that fails a command on its way out fails" "$FS_V" 1
has "  says so" "$RCT_WHY" "commands_failed 1"
course_of cmdfail2 t-cmdfail2 store
is "a take-over whose stop fails a command fails" "$FS_V" 1
has "  says so" "$RCT_WHY" "stop_forced 0, commands_failed 1"
course_of clientfail t-clientfail store
is "a take-over that answers the read with an error fails, though the bytes arrived" "$FS_V" 1
has "  the bytes arrived" "$RCT_WHY" "the client read what was written"
has "  the client's status" "$RCT_WHY" "after the take-over the client exited 1"
course_of failed t-failed store
is "a volume failed by the stop fails" "$FS_V" 1
has "  says so" "$RCT_WHY" "state failed"
course_of live t-live store
is "a device that does not wait fails" "$FS_V" 1
has "  says what it read" "$RCT_WHY" "the device then read LIVE"
course_of answered t-answered store
is "a read answered at the stop all the same fails" "$FS_V" 1
has "  the client did not wait" "$RCT_WHY" "the client had ended (0"
course_of lost t-lost store
is "a take-over that does not carry the read out fails" "$FS_V" 1
has "  the client read something else" "$RCT_WHY" "the client read SOMETHING ELSE"
course_of stop1 t-stop1 store
is "a next stop that does not end 0 fails" "$FS_V" 1
course_of forced2 t-forced2 store
is "a next orderly stop that still says stop_forced 1 fails" "$FS_V" 1

course_of silent t-silent store
is "a hook that never says the read is held is the rig's error" "$FS_V" 2
has "  and says so" "$RCT_WHY" "never said to be held in the store"

# A build without the hook: serve does not start. The rig's error.
vol_up() { SERVE_RC=2; echo "skyzfsd: unknown option --hold-read-in-store" >> "$2.serve.log"; return 1; }
course_of ok t-old store
is "a build without the hook is the rig's error" "$FS_V" 2
has "  and says why" "$RCT_WHY" "unknown option --hold-read-in-store"
vol_up() { local impl=$1 dir=$2; shift 2; mkdir -p "$dir"; rm -f "$T"/req.* "$T"/done.* "$T/deleted" "$T/img" "$T/held" "$T"/st.*; serve_start "$impl" "$dir" "$@"; }

# The check's wiring: the pin PASS and the control FAIL on the daemon,
# both WAITING on the stand-in.
val() { awk -F'\t' -v k="$1" '$1 == k { split($2, a, ":"); print a[1] }' "$R"; }
: > "$R"; IMPL=daemon; SCEN=ok; export SCEN
rm -f "$T"/req.* "$T"/done.* "$T/deleted" "$T/img" "$T"/st.*
check_e_forced > /dev/null 2>&1
is "the daemon: pin_forced_stop_ends_11" "$(val pin_forced_stop_ends_11)" PASS
is "the daemon: ctl_forced_stop_with_a_queue_hold" "$(val ctl_forced_stop_with_a_queue_hold)" FAIL
is "the daemon: pin_queue_hold_stops_in_order" "$(val pin_queue_hold_stops_in_order)" PASS
: > "$R"; IMPL=reference
check_e_forced > /dev/null 2>&1
is "the stand-in: pin_forced_stop_ends_11" "$(val pin_forced_stop_ends_11)" WAITING
is "the stand-in: ctl_forced_stop_with_a_queue_hold" "$(val ctl_forced_stop_with_a_queue_hold)" WAITING
is "the stand-in: pin_queue_hold_stops_in_order" "$(val pin_queue_hold_stops_in_order)" WAITING

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
