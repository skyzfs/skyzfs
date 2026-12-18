#!/bin/bash
# Tests of looks.sh: the counting of looks at a waiting device. No kernel.
# Run: bash tests/kernel/test_looks.sh
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=tests/kernel/looks.sh
. "$HERE/looks.sh"
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
rep() { local out=""; while [ "$(wc -w <<< "$out")" -lt "$2" ]; do out+="$1 "; done; echo "$out"; }

is "a state is its own word" "$(look_word QUIESCED)" QUIESCED
is "nothing is none" "$(look_word "")" none
is "something else is none" "$(look_word "dev id 0: ...")" none

# As the wait builds its list: a look that printed nothing must still
# be an attempt.
states=""; for s in QUIESCED "" QUIESCED; do states+="$(look_word "$s") "; done
looks_judge "$states" QUIESCED 300
is "an empty look is counted as an attempt" "$LK_ALL" 3
is "and as a look without a state" "$LK_NONE" 1

looks_judge "$(rep QUIESCED 30)" QUIESCED 300
is "thirty waiting looks in 300 s pass" "$LK_VERDICT" PASS
is "the floor follows the wait" "$LK_FLOOR" 25
is "the evidence line" "$LK_SAID" "30 looks in 300 s: QUIESCED x30; 0 looks named no state"

# The finding: ten looks that said QUIESCED and twenty that said nothing.
looks_judge "$(rep QUIESCED 10)$(rep none 20)" QUIESCED 300
is "ten named and twenty not is a rig error" "$LK_VERDICT" ERROR
is "all thirty are attempts" "$LK_ALL" 30
is "twenty named no state" "$LK_NONE" 20
is "the evidence shows them" "$LK_SAID" "30 looks in 300 s: QUIESCED x10; 20 looks named no state"

looks_judge "$(rep QUIESCED 29)none " QUIESCED 300
is "one look without a state is a rig error" "$LK_VERDICT" ERROR
looks_judge "$(rep QUIESCED 10)" QUIESCED 300
is "ten looks in 300 s are too few: a rig error" "$LK_VERDICT" ERROR
looks_judge "$(rep QUIESCED 24)" QUIESCED 300
is "one under the floor is a rig error" "$LK_VERDICT" ERROR
looks_judge "$(rep QUIESCED 25)" QUIESCED 300
is "the floor itself passes" "$LK_VERDICT" PASS
looks_judge "$(rep QUIESCED 29)LIVE " QUIESCED 300
is "another state is FAIL" "$LK_VERDICT" FAIL
is "the other state is in the evidence" "$LK_SAID" "30 looks in 300 s: LIVE x1, QUIESCED x29; 0 looks named no state"
looks_judge "$(rep QUIESCED 28)LIVE none " QUIESCED 300
is "a look without a state outranks another state" "$LK_VERDICT" ERROR
looks_judge "$(rep QUIESCED 9)" QUIESCED 90
is "a wait under 100 s is a rig error" "$LK_VERDICT" ERROR
looks_judge "" QUIESCED 300
is "no look at all is a rig error" "$LK_VERDICT" ERROR
is "no look: the evidence" "$LK_SAID" "0 looks in 300 s: no state named; 0 looks named no state"

# ------------------------------------------------- looks_settle, looks_wait
# A made-up device on a made-up clock. fake_look is one look: it takes
# LOOK_MS, prints the next state of the sequence (the last one again once
# the sequence is spent) and writes "clock state" to the log.
D=$(mktemp -d); trap 'rm -rf "$D"' EXIT
LOOK_MS=6
lk_now_ms() { cat "$D/clock"; }
lk_sleep_ms() { echo $(( $(cat "$D/clock") + $1 )) > "$D/clock"; }
fake_look() {
    local n c s
    n=$(( $(cat "$D/n") + 1 )); echo "$n" > "$D/n"
    c=$(( $(cat "$D/clock") + LOOK_MS )); echo "$c" > "$D/clock"
    # No case here takes 300 looks: a poll or a wait without an end
    # fails the test instead of hanging it.
    [ "$n" -le 300 ] || { echo "FAIL look $n at $c ms on the made-up clock: a poll or a wait with no end" >&2; kill $$; }
    if [ "$n" -le "$(wc -l < "$D/seq")" ]; then s=$(sed -n "${n}p" "$D/seq"); else s=$(tail -n 1 "$D/seq"); fi
    echo "$c $s" >> "$D/log"
    printf '%s\n' "$s"
}
device() { printf '%s\n' "$@" > "$D/seq"; echo 0 > "$D/n"; echo 0 > "$D/clock"; : > "$D/log"; }
# live_then N STATE: a device that reads LIVE N times, then STATE.
live_then() { local k; device; { for ((k = 0; k < $1; k++)); do echo LIVE; done; echo "$2"; } > "$D/seq"; }
# The clock at the end of the first look that read QUIESCED.
first_quiesced() { awk '$2 == "QUIESCED" { print $1; exit }' "$D/log"; }

# The finding (run 50224597477): the reaped server's device still read
# LIVE at the first look and QUIESCED at every look after.
device LIVE QUIESCED
looks_wait QUIESCED 300000 10000 fake_look; rc=$?
is "a device that reads LIVE a moment: the poll ends" "$rc/$LS_OK" 0/yes
is "at its second look" "$LS_LOOKS" 2
is "the poll's line gives the time it took" "$LS_SAID" "QUIESCED after 62 ms, at look 2 (LIVE x1, QUIESCED x1; a look every 50 ms, for up to 5000 ms)"
looks_judge "$LK_STATES" QUIESCED 300
is "and the wait's looks are all QUIESCED: PASS" "$LK_VERDICT" PASS
is "thirty of them" "$LK_SAID" "30 looks in 300 s: QUIESCED x30; 0 looks named no state"
is "the poll looks every 50 ms" "$(awk 'NR <= 2 { printf "%s ", $1 }' "$D/log")" "6 62 "

# A look that names no state, or a state but not QUIESCED, does not end
# the poll: only QUIESCED does.
device LIVE "" FAIL_IO LIVE QUIESCED
looks_wait QUIESCED 300000 10000 fake_look; rc=$?
is "no state and another state go on: the poll ends at QUIESCED" "$rc/$LS_LOOKS/$LS_LAST" 0/5/QUIESCED
is "and the poll's line counts what it saw" "$LS_SAID" "QUIESCED after 230 ms, at look 5 (FAIL_IO x1, LIVE x2, QUIESCED x1, none x1; a look every 50 ms, for up to 5000 ms)"
looks_judge "$LK_STATES" QUIESCED 300
is "none of those is among the wait's looks" "$LK_VERDICT/$LK_SAID" "PASS/30 looks in 300 s: QUIESCED x30; 0 looks named no state"

# The bound: a device that never reads QUIESCED is the premise failing.
device LIVE
looks_wait QUIESCED 300000 10000 fake_look; rc=$?
is "never QUIESCED in 5 s: looks_wait fails" "$rc/$LS_OK" 1/no
is "and takes no look of the wait" "$LK_STATES" ""
is "the poll ended at the bound and not long after it" "$([ "$LS_MS" -ge 5000 ] && [ "$(lk_now_ms)" -lt $((5000 + 50 + LOOK_MS)) ] && echo yes)" yes
is "the poll's line says so" "${LS_SAID%%:*}" "not QUIESCED within 5000 ms"
is "and names what it saw" "${LS_SAID#*: }" "$LS_LOOKS looks to $LS_MS ms (LIVE x$LS_LOOKS), the last LIVE"
device LIVE "" ""
looks_wait QUIESCED 300000 10000 fake_look; rc=$?
is "a device that names no state again and again fails too" "$rc/$LS_LAST/$LK_STATES" 1/none/
# A device that reads QUIESCED at the last look before the bound passes.
live_then 89 QUIESCED
looks_wait QUIESCED 300000 10000 fake_look; rc=$?
is "QUIESCED at the last look within the bound passes" "$rc/$LS_LOOKS" 0/90
device LIVE
LK_SETTLE_MS=200 LK_SETTLE_STEP_MS=20 looks_wait QUIESCED 300000 10000 fake_look; rc=$?
is "the bound and the step can be set" "$rc/$LS_MS" 1/214

# The wait's clock starts when the poll ends: a look at once, then 300 s
# from there, whatever the poll took.
live_then 80 QUIESCED
looks_wait QUIESCED 300000 10000 fake_look
q=$(first_quiesced)
is "the poll took 4.4 s" "$q" 4486
is "the wait's first look follows the poll at once" "$(awk -v q="$q" '$1 > q { print $1; exit }' "$D/log")" $((q + LOOK_MS))
is "the wait lasts 300 s after the poll" "$([ $(( $(lk_now_ms) - q )) -ge 300000 ] && echo yes)" yes
is "and says how long" "$([ "$LK_WAITED_MS" -ge 300000 ] && [ "$LK_WAITED_MS" = $(( $(lk_now_ms) - q )) ] && echo yes)" yes
looks_judge "$LK_STATES" QUIESCED 300
is "thirty looks, all QUIESCED" "$LK_VERDICT/$LK_ALL" PASS/30
# A wait short beside the poll shows it in the count: ten looks a second
# apart after a poll of 4.4 s, not six.
live_then 80 QUIESCED
looks_wait QUIESCED 10000 1000 fake_look
is "a wait of 10 s after a poll of 4.4 s has ten looks" "$(wc -w <<< "$LK_STATES")" 10

# ------------------------------------------------------- the rig's wiring
# The rig's own lines, run on the made-up device: the wait in kill_test,
# and check b's pin.
RIG=$HERE/daemon-rig.sh
block() { awk -v a="$2" -v b="$3" 'index($0, a) == 1 { on = 1 } on && index($0, b) == 1 { exit } on { print }' "$1"; }
# shellcheck disable=SC2016  # the rig's lines, as written
WAIT_BLOCK=$(block "$RIG" '        # KT_WAIT_S: after the first kill' '        st=$(ublk_state "$BDEV")')
# shellcheck disable=SC2016  # the rig's lines, as written
PIN_BLOCK=$(block "$RIG" '    if [ "${RIG_WAIT_S:-300}" -lt 100 ]; then' '    kill_cleanup bw')
is "the rig's wait is found" "$(grep -c 'looks_wait QUIESCED' <<< "$WAIT_BLOCK")" 1
is "the rig's pin is found" "$(grep -c 'pin device_waits_for_a_server' <<< "$PIN_BLOCK")" 7
# shellcheck disable=SC2034  # the variables of the rig's lines, which eval runs
rig_wait() { # the rig's wait on the made-up device -> KT_*, LK_*, LS_*, $D/rec
    local n=1 name=bw pool=p mark i states hw klog
    KT_WAIT_S=300; KT_PREMISE=""; KT_WAITED=""; LK_VERDICT=""; LS_SAID=""
    WORK=$D OUT=$D BDEV=/dev/ublkb9
    : > "$D/bw.record"; : > "$D/rec"
    ublk_state() { fake_look; }
    now_ms() { lk_now_ms; }
    klog_mark() { echo m; }
    klog_bad_since() { : > "$2"; echo 0; }
    klog_hung() { echo 0; }
    pool_state() { echo ONLINE; }
    rec() { printf '%s\t%s\n' "$1" "$2" >> "$D/rec"; }
    sleep() { lk_sleep_ms $(( ${1%%.*} * 1000 )); }   # a rig from before looks_wait slept itself
    eval "$WAIT_BLOCK"
}
device LIVE QUIESCED
rig_wait
is "the rig: LIVE a moment after the reaping, then QUIESCED: PASS" "$LK_VERDICT/$KT_PREMISE" PASS/
is "the rig records the poll's time" "$(cat "$D/rec")" "bw_quiesced_before_looks	QUIESCED after 62 ms, at look 2 (LIVE x1, QUIESCED x1; a look every 50 ms, for up to 5000 ms)"
is "and the observation gives it" "${KT_WAITED%%; the writer*}" "after the first kill, the poll before the looks: QUIESCED after 62 ms, at look 2 (LIVE x1, QUIESCED x1; a look every 50 ms, for up to 5000 ms); no server for 300 s more; the device's state every 10 s: 30 looks in 300 s: QUIESCED x30; 0 looks named no state"
device LIVE QUIESCED LIVE QUIESCED
rig_wait
is "the rig: LIVE again after QUIESCED is still FAIL" "$LK_VERDICT/$LK_OTHER" FAIL/1
device LIVE
rig_wait
is "the rig: never QUIESCED is the premise" "${KT_PREMISE%%:*}/$LK_VERDICT" premise_quiesced_before_looks/
is "the rig records the poll then too" "$(cut -f 1 "$D/rec")/$(cut -f 2 "$D/rec" | cut -d: -f 1)" "bw_quiesced_before_looks/not QUIESCED within 5000 ms"

# shellcheck disable=SC2034,SC2329  # the variables and functions of the rig's lines, which eval runs
rig_pin() { # check b's pin, from KT_*, LK_* as the kill test left them
    local v
    RIG_WAIT_S=300
    pin() { echo "$1 $2: $3"; }
    obs() { :; }
    eval "$PIN_BLOCK"
}
# shellcheck disable=SC2034  # read by the rig's lines in rig_pin
KT_WAITED=x KT_VERDICT=PASS KT_WAIT_BAD=0 LK_VERDICT=PASS LK_SAID=s LK_OTHER=0 LK_FLOOR=25
KT_PREMISE="premise_quiesced_before_looks: the device did not read QUIESCED"
out=$(rig_pin)
is "the premise failing is the rig's error, whatever else was left" "${out%%:*}" "device_waits_for_a_server ERROR"
is "and names the premise" "$(grep -c 'ERROR: premise_quiesced_before_looks: ' <<< "$out")" 1
KT_PREMISE=""
out=$(rig_pin)
is "with the premise held the looks are judged" "${out%%:*}" "device_waits_for_a_server PASS"
LK_VERDICT=FAIL
out=$(rig_pin)
is "and a look of another state is FAIL" "${out%%:*}" "device_waits_for_a_server FAIL"

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
