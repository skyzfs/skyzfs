# shellcheck shell=bash
# shellcheck disable=SC2034  # the LK_* results are read by the script that sources this
# The looks at a device over a wait, for the rigs. Sourced, not run.
#
# look_word STATE: the word to write down for one look. A look that
# named no state (the tool ran out of time, failed, or printed
# something else) is "none": it is an attempt and is counted, never
# dropped.
look_word() { if [[ ${1:-} =~ ^[A-Z_]+$ ]]; then echo "$1"; else echo none; fi; }

# looks_judge "WORDS" WANT SECONDS: judge the looks of a wait of SECONDS
# during which the device was to read WANT at every look.
#   LK_ALL    attempts        LK_NONE   looks that named no state
#   LK_OTHER  looks that named a state other than WANT
#   LK_FLOOR  the attempts a wait of that length must have: one per
#             12 s, which is a look every 10 s and 2 s for the look
#   LK_SAID   attempts, the named states by count, the looks without
#   LK_VERDICT  ERROR, with LK_WHY, when the rig did not see the device
#             the whole time: a look without a state, too few attempts,
#             or a wait under 100 s. That says nothing of the kernel or
#             the server. Else FAIL if any look named another state,
#             else PASS.
looks_judge() {
    local w want=$2 secs=$3 named
    LK_ALL=0; LK_NONE=0; LK_OTHER=0; LK_WHY=""
    for w in $1; do
        LK_ALL=$((LK_ALL + 1))
        if [ "$w" = none ]; then LK_NONE=$((LK_NONE + 1))
        elif [ "$w" != "$want" ]; then LK_OTHER=$((LK_OTHER + 1)); fi
    done
    LK_FLOOR=$((secs / 12))
    named=$(tr -s ' ' '\n' <<< "$1" | grep -vx none | grep . | sort | uniq -c | awk '{ printf "%s%s x%d", (NR > 1 ? ", " : ""), $2, $1 }')
    LK_SAID="$LK_ALL looks in $secs s: ${named:-no state named}; $LK_NONE looks named no state"
    if [ "$secs" -lt 100 ]; then
        LK_VERDICT=ERROR; LK_WHY="the wait was $secs s; at least 100 s are needed"
    elif [ "$LK_NONE" -gt 0 ]; then
        LK_VERDICT=ERROR; LK_WHY="$LK_NONE of $LK_ALL looks named no state: the rig did not see the device then"
    elif [ "$LK_ALL" -lt "$LK_FLOOR" ]; then
        LK_VERDICT=ERROR; LK_WHY="only $LK_ALL looks in $secs s; at least $LK_FLOOR are needed (one per 12 s)"
    elif [ "$LK_OTHER" -gt 0 ]; then
        LK_VERDICT=FAIL
    else
        LK_VERDICT=PASS
    fi
}

# The clock and the sleep of looks_settle and looks_wait, in ms. A test
# puts its own in their place.
lk_now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
lk_sleep_ms() { sleep "$(( $1 / 1000 )).$(printf '%03d' $(( $1 % 1000 )))"; }

# looks_settle WANT BOUND_MS STEP_MS LOOK...: wait for the device to
# read WANT before the looks of a wait begin. LOOK is one look (it
# prints a state, as ublk_state does). It runs at once and then every
# STEP_MS until a look names WANT itself: a look that names another
# state, or none, goes on. After BOUND_MS with no such look it gives up.
# Why: a device whose server was killed and reaped can still read LIVE
# for some tens of ms (run 50224597477: LIVE at 56 ms, QUIESCED at 66
# ms), and the wait's looks are about the state the device waits in,
# not the driver's way to it.
#   LS_OK     yes if a look named WANT within the bound, else no
#   LS_MS     ms from the start of the first look to the end of the last
#   LS_LOOKS  looks taken; LS_LAST the word of the last
#   LS_SAID   what the poll saw, for the summary
# Returns 0 if a look named WANT, 1 if the bound passed with none.
looks_settle() {
    local want=$1 bound=$2 step=$3 t0 w seen="" named; shift 3
    LS_OK=no; LS_LOOKS=0; LS_LAST=""; LS_MS=0
    t0=$(lk_now_ms)
    while :; do
        w=$(look_word "$("$@")")
        LS_LOOKS=$((LS_LOOKS + 1)); LS_LAST=$w; seen+="$w "
        LS_MS=$(( $(lk_now_ms) - t0 ))
        if [ "$w" = "$want" ]; then LS_OK=yes; break; fi
        [ "$LS_MS" -lt "$bound" ] || break
        lk_sleep_ms "$step"
    done
    named=$(tr -s ' ' '\n' <<< "$seen" | grep . | LC_ALL=C sort | uniq -c | awk '{ printf "%s%s x%d", (NR > 1 ? ", " : ""), $2, $1 }')
    if [ "$LS_OK" = yes ]; then
        LS_SAID="$want after $LS_MS ms, at look $LS_LOOKS ($named; a look every $step ms, for up to $bound ms)"
        return 0
    fi
    LS_SAID="not $want within $bound ms: $LS_LOOKS looks to $LS_MS ms ($named), the last $LS_LAST"
    return 1
}

# looks_wait WANT WAIT_MS EVERY_MS LOOK...: the looks of a wait.
# looks_settle first (bound LK_SETTLE_MS, 5000, a look every
# LK_SETTLE_STEP_MS, 50); the wait's clock starts when it ends: a look at
# once, then one every EVERY_MS, until WAIT_MS have passed since then.
#   LK_STATES     the words of the looks, for looks_judge
#   LK_WAITED_MS  ms from the end of looks_settle to the end of the wait
# Returns 1, with no look of the wait taken, if looks_settle gave up:
# the wait's premise did not hold, which is the rig's error and says
# nothing of the wait.
looks_wait() {
    local want=$1 wait_ms=$2 every=$3 t0; shift 3
    LK_STATES=""; LK_WAITED_MS=0
    looks_settle "$want" "${LK_SETTLE_MS:-5000}" "${LK_SETTLE_STEP_MS:-50}" "$@" || return 1
    t0=$(lk_now_ms)
    while [ $(( $(lk_now_ms) - t0 )) -lt "$wait_ms" ]; do
        # Every look is an attempt: one that names no state is written
        # down as "none", not left out.
        LK_STATES+="$(look_word "$("$@")") "
        lk_sleep_ms "$every"
    done
    LK_WAITED_MS=$(( $(lk_now_ms) - t0 ))
}
