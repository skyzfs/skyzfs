#!/bin/bash
# Tests of the daemon rig's g.5 (FIP-0001 stage 2, question 5): the
# rig's own gs_course and check_g_suspended, run against a made-up
# daemon, disk and /proc that do what A5 says, and against ones wrong on
# purpose. No kernel feature and no daemon are needed.
# Run: bash tests/kernel/test_daemon_suspended.sh
# The rig's functions are cut from it and eval'ed: they read the
# variables set here and call the functions made up here.
# shellcheck disable=SC2034,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
RIG=$HERE/daemon-rig.sh
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
if ! T=$(mktemp -d) || [ -z "$T" ] || [ ! -d "$T" ]; then echo "no temporary directory"; exit 2; fi
export T
# The made-up client and servers wait for this file: none outlives the test.
trap 'touch "$T/deleted"; sleep 0.5; rm -rf "${T:?}"' EXIT
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
has() { # name got part
    case $2 in *"$3"*) echo "ok   $1" ;; *) echo "FAIL $1: '$3' not in '$2'"; fails=$((fails + 1)) ;; esac
}
eval "$(sed -n '/^EXIT_FAILED=/p; /^GS_AT=/p; /^GS_TRY_S=/p; /^GS_LOCKED=/p' "$RIG")"
for f in rec pin ctl now_ms serve_wait job_end fw sw gs_watchdog gs_join gs_try gs_course check_g_suspended; do
    eval "$(sed -n "/^$f() .*}\( *#.*\)\?\$/{p;q}; /^$f() {/,/^}\$/p" "$RIG")"
    declare -F "$f" > /dev/null || { echo "FAIL the rig has no function $f"; exit 2; }
done
[ "$GS_AT" -gt 0 ] && [ -n "$GS_LOCKED" ] || { echo "FAIL the rig has no GS_AT or GS_LOCKED"; exit 2; }
GS_TRY_S=2; GS_PAUSE_S=0; GS_WATCHDOG_S=60

OUT=$T/out; WORK=$T/work; RUN_DIR=$T/run; G_MNT=$T; mkdir -p "$OUT" "$WORK"
R=$OUT/results.tsv; : > "$R"
G_DM=skzg; G_LOOP=/dev/loop9; SERVE_ARGS=()

# The state: $T/disk the byte on the disk; $T/suspended while the disk
# is; $T/inflight a write that sleeps on it; the file `lock` of the
# volume holds its holder's pid. SCEN says what is wrong.
SKYZFSD=$T/skyzfsd; FW=$T/fw.py; SW=$T/sw.py
cat > "$SKYZFSD" <<'EOS'
#!/bin/bash
[ "$1" = serve ] || { echo "usage: serve --hold-cuts"; exit 0; }
while [ $# -gt 0 ]; do [ "$1" != --dir ] || dir=$2; shift; done
echo $$ >> "$T/tries"
case $SCEN in
    exit1) echo "skyzfsd: opening the store: an error" >&2; exit 1 ;;
    exit1wrote) echo 0x22 > "$T/disk"; exit 1 ;;
    other5) echo "skyzfsd: device 9 is live" >&2; exit 5 ;;
    unlocked) : > "$dir/lock" ;;   # the lock did not outlive the kill
    second) [ "$(grep -c . "$T/tries")" = 1 ] || : > "$dir/lock" ;;   # the lock is let go between the starts
    early) mv "$T/inflight" "$T/reissue" ;;
    diskwritten) echo 0x22 > "$T/disk" ;;
    hangs) exec sleep 30 ;;
    refuseall) echo "skyzfsd: another instance or a live server holds the volume" >&2; exit 5 ;;
    nolock) exit 5 ;;
esac
if [ -s "$dir/lock" ]; then echo "skyzfsd: another instance or a live server holds the volume" >&2; exit 5; fi
echo $$ > "$dir/lock"
[ "$SCEN" != serves ] || echo "ready /dev/ublkb9"
exec sleep 30
EOS
chmod +x "$SKYZFSD"
cat > "$FW" <<'EOS'
import os, sys, time
T = os.environ['T']
cmd = sys.argv[1]
def put(name, text):
    with open(f'{T}/{name}', 'w') as f:
        f.write(text)
if cmd == 'extent':
    print('800 128')
elif cmd == 'direct':
    print('byte', open(f'{T}/disk').read().strip())
elif cmd == 'fill':
    byte = sys.argv[5]
    if os.path.exists(f'{T}/suspended'):
        put('inflight', byte)
        while not os.path.exists(f'{T}/answer'):
            if os.path.exists(f'{T}/deleted'):
                sys.exit('fill: EIO(5)')
            time.sleep(0.05)
    else:
        put('disk', byte)
    print('filled')
EOS
cat > "$SW" <<'EOS'
import os, sys
T, SCEN = os.environ['T'], os.environ['SCEN']
cmd = sys.argv[1]
killed = os.path.exists(f'{T}/killed')
if cmd == 'lock':
    holder = open(sys.argv[2]).read().strip()
    print(f'pid {holder}' if holder else 'none')
elif cmd == 'state':
    print('gone' if SCEN == 'gone' and killed else 'Z, 1 thread alive' if killed else 'S, 9 threads alive')
elif not os.path.exists(f'{T}/inflight') or SCEN == 'nowrite' or (SCEN == 'killable' and killed):
    print('none')
else:
    print(f'tid 43 state D: pwrite64 of 65536 bytes at {sys.argv[4]}')
EOS
dmsetup() {
    case $1 in
        suspend) [ "$SCEN" = nosuspend ] || touch "$T/suspended" ;;
        resume)
            [ "${NORESUME:-}" != "${name:-none}" ] || return 0
            [ -e "$T/suspended" ] || return 0
            unlink "$T/suspended"
            [ -e "$T/inflight" ] || return 0
            [ "$SCEN" = lost ] || cp "$T/inflight" "$T/disk"
            mv "$T/inflight" "$T/reissue"
            case $SCEN in
                stuck) ;;                                               # never leaves the kernel
                lingers|unlocked) ( sleep 1; builtin kill -9 "$OLD" ) & ;;   # a while after its write
                *) builtin kill -9 "$OLD" ;;
            esac
            [ "$SCEN" = keeps ] || : > "$DIR/lock" ;;
    esac
}
# The daemon under test does not die of a kill -9 while its write sleeps
# on the disk: it ends once the disk goes on (dmsetup resume, above).
kill() {
    if [ "$1" = -9 ] && [ "$2" = "$OLD" ] && [ ! -e "$T/killed" ]; then
        touch "$T/killed"
        [ ! -e "$T/inflight" ] || return 0
    elif [ "$1" = -9 ] && [ "$2" = "$OLD" ] && [ -e "$T/inflight" ]; then return 0; fi
    builtin kill "$@"
}
gs_dm_suspended() { if [ -e "$T/suspended" ]; then echo 1; else echo 0; fi; }
sync() { :; }
step() { :; }
g_dir() { mkdir -p "$DIR"; echo "$DIR"; }
serve_start() {
    if [ -s "$2/lock" ]; then SERVE_RC=5; SERVE_PID=""; echo "skyzfsd: $GS_LOCKED" >> "$2.serve.log"; return 1; fi
    sleep 60 & SERVE_PID=$!
    echo "$SERVE_PID" > "$2/lock"
    BDEV=/dev/ublkb9
    if [ -e "$T/reissue" ]; then
        [ "$SCEN" != otherdev ] || BDEV=/dev/ublkb8
        cp "$T/reissue" "$T/disk"
        [ "$SCEN" != dropped ] || echo 0x11 > "$T/disk"
        [ "$SCEN" = unanswered ] || touch "$T/answer"
        [ "$SCEN" != late ] || { ( sleep 2; echo 0x22 > "$T/disk" ) & }
    fi
}
vol_up() {
    [ "$SCEN" != novolume ] || return 1
    : > "$2/lock"; serve_start "$@"
    OLD=$SERVE_PID
}
# What the detach met: the daemon under test gone, or still there.
vol_detach() {
    touch "$T/deleted"
    if [ -n "$OLD" ] && builtin kill -0 "$OLD" 2>/dev/null; then DETACH="the old daemon still there"; else DETACH="the old daemon gone"; fi
}
# The limits on the client and on the dead daemon are the rig's own; the
# made-up ones answer at once or never.
eval "$(declare -f job_end | sed 's/^job_end/rig_job_end/')"
job_end() { rig_job_end "$1" 2; }
eval "$(declare -f serve_wait | sed 's/^serve_wait/rig_serve_wait/')"
serve_wait() { rig_serve_wait $(( $1 > 5 ? 5 : $1 )); }
OLD=""; DETACH=""

reset_state() {
    local f
    for f in suspended inflight reissue answer deleted tries disk killed; do [ ! -e "$T/$f" ] || unlink "$T/$f"; done
    [ -z "$OLD" ] || builtin kill -9 "$OLD" 2>/dev/null
    OLD=""; DETACH=""
    DIR=$WORK/vol-t
}
run() { # scenario [how]
    SCEN=$1; export SCEN
    reset_state
    gs_course t "${2:-kept}" > "$T/run.log" 2>&1
    [ ! -e "$T/suspended" ] || { echo "FAIL $1: the disk was left suspended"; fails=$((fails + 1)); }
}

run ok
is "as A5 says: the starts are refused" "$GS_V" PASS
is "  and the start after serves" "$GS_V2" PASS
has "  the premise is named" "$GS_WHY" "killed with -9: leader Z, 1 thread alive, tid 43 state D: pwrite64 of 65536 bytes at $GS_AT"
has "  two starts" "$GS_WHY" "start 2: exit 5"
has "  the disk held the old byte" "$GS_WHY" "the disk below then held byte 0x11"
has "  and the write landed after" "$GS_WHY" "with no server the image read byte 0x22"
has "  the client was answered" "$GS_WHY2" "the client's write: filled; the device then read byte 0x22, the image byte 0x22"

# Planted: what the daemon could do wrong is a FAIL.
run second;  is "the lock let go while the write is in flight, seen at the second start" "$GS_V" FAIL
has "  named" "$GS_WHY" "has the lock while the dead daemon's write is in the kernel"
is "  the start after shares the FAIL" "$GS_V2" FAIL
run exit1;   is "a start that ends with another error" "$GS_V" FAIL
run other5;  is "exit 5 for another reason" "$GS_V" FAIL
run nolock;  is "exit 5 with no word" "$GS_V" FAIL
run hangs;   is "a start that neither is refused nor ends" "$GS_V" FAIL
has "  named" "$GS_WHY" "exit none after"
run keeps;   is "still locked once the disk goes on" "$GS_V/$GS_V2" PASS/FAIL
run otherdev; is "another device" "$GS_V2" FAIL
run unanswered; is "the client's write never answered" "$GS_V2" FAIL
run dropped; is "the client's write answered and not there" "$GS_V2" FAIL
run late;    is "a late write over the new instance's" "$GS_V2" FAIL
has "  named" "$GS_WHY2" "read byte 0x22 and byte 0x22"

run stuck;   is "a dead daemon that never goes, though its lock is let go" "$GS_V/$GS_V2" PASS/FAIL
has "  named" "$GS_WHY2" "the dead daemon was NOT gone after 30 s"
has "  and the start after it still told" "$GS_WHY2" "the next start served"

# The daemon under test ends a moment after the resume: the detach waits
# for it, also where a later start took its place in SERVE_PID.
run lingers;          is "the detach after a PASS" "$DETACH" "the old daemon gone"
run lingers replaced; is "the detach after the control" "$DETACH" "the old daemon gone"
run unlocked;         is "the detach after a FAIL" "$GS_V, $DETACH" "FAIL, the old daemon gone"

# Planted: a premise that did not happen is the rig's error, never a pass.
for s in novolume nosuspend nowrite killable gone early diskwritten; do
    run "$s"; is "no premise ($s)" "$GS_V/$GS_V2" ERROR/ERROR
done
run lost;    is "the write never reached the image" "$GS_V/$GS_V2" ERROR/ERROR
GS_WATCHDOG_S=1; GS_TRY_S=4
run hangs;   is "the watchdog resumed the disk" "$GS_V" ERROR
has "  named" "$GS_WHY" "the watchdog fired"
GS_WATCHDOG_S=60; GS_TRY_S=2

# The control: the exclusion taken away.
run ok replaced;        is "control: the lock's name replaced fails the test" "$GS_V" FAIL
has "  for its own reason" "$GS_WHY" "has the lock while the dead daemon's write is in the kernel"
run serves replaced;    is "control: a start that serves" "$GS_V" FAIL
run refuseall replaced; is "control: a daemon that refuses without a lock" "$GS_V" ERROR
run exit1 replaced;     is "control: a start that fails before the lock" "$GS_V" ERROR
run nowrite replaced;   is "control: no write in flight" "$GS_V" ERROR

# What the judge makes of the three lines, the rest of the run as the
# table has it: its exit status, 1 for a break of A5 and 2 for a premise
# that did not happen.
judged() { # scenario -> the judge's exit status and the three words
    SCEN=$1; export SCEN
    : > "$R"
    eval "$(declare -f gs_course | sed 's/^gs_course ()/real_gs_course ()/')"
    # CTL_SCEN: what is wrong in the control's course alone (g50).
    gs_course() { reset_state; [ "$1" != g50 ] || { SCEN=${CTL_SCEN:-$SCEN}; export SCEN; }; real_gs_course "$@"; }
    check_g_suspended > "$T/run.log" 2>&1
    eval "$(declare -f real_gs_course | sed 's/^real_gs_course ()/gs_course ()/')"
    python3 -I - "$HERE" "$R" > "$T/judge.log" 2>&1 <<'PY'
import os, sys, tempfile
sys.path.insert(0, sys.argv[1])
import daemon_check as dc
import test_daemon_check as t
r = t.as_expected('daemon')
r['impl'] = 'daemon: x'
r.update(dc.read_results(sys.argv[2])[0])
with tempfile.TemporaryDirectory() as d:
    with open(os.path.join(d, 'results.tsv'), 'w') as f:
        f.writelines(f'{k}\t{v}\n' for k, v in r.items())
    sys.exit(dc.main([d]))
PY
    echo "exit $? $(cut -f2 "$R" | cut -d: -f1 | tr '\n' ' ')"
}
is "judged: as A5 says" "$(judged ok)" "exit 0 PASS PASS FAIL "
is "judged: the lock let go beside the write is a verdict" "$(judged unlocked)" "exit 1 FAIL FAIL FAIL "
is "judged: so is a start that ends with another error" "$(judged exit1)" "exit 1 FAIL FAIL FAIL "
is "judged: and one that hangs with no lock" "$(judged hangs)" "exit 1 FAIL FAIL FAIL "
is "judged: no write in flight is the rig's error" "$(judged nowrite)" "exit 2 ERROR ERROR ERROR "
# The rule planted as it was, the second line an ERROR beside the first
# one's FAIL: the judge calls the break the rig's error, which the test
# above must see.
was=$(declare -f gs_course)
eval "$(declare -f gs_course | sed 's/^\( *\)GS_V2=FAIL;$/\1GS_V2=ERROR;/')"
is "planted: the second line an ERROR hides the break" "$(judged unlocked)" "exit 2 FAIL ERROR FAIL "
eval "$was"

# The rig's error found in the control after its start had already
# failed for another reason is still an ERROR: the control is not made a
# FAIL, as it is where nothing else is wrong.
is "judged: the control's disk lost its write" "$(CTL_SCEN=exit1wrote judged exit1)" "exit 2 FAIL FAIL ERROR "
is "judged: the control's disk does not resume" "$(NORESUME=g50 judged exit1)" "exit 2 FAIL FAIL ERROR "
[ ! -e "$T/suspended" ] || unlink "$T/suspended"
# A watchdog that fires only once it is told to stop: after the caller's
# look, and seen at the join.
was=$(declare -f gs_watchdog)
gs_watchdog() { until [ -e "$1" ]; do sleep 0.1; done; case $1 in */g50.*) echo late > "$2" ;; esac; }
is "judged: the watchdog fired late in the control" "$(judged exit1)" "exit 2 FAIL FAIL ERROR "
eval "$was"

# The lines, each once.
: > "$R"
gs_course() { case $2 in kept) GS_V=PASS; GS_WHY=a; GS_V2=PASS; GS_WHY2=b ;; *) GS_V=FAIL; GS_WHY=c ;; esac; }
check_g_suspended > /dev/null
is "the lines" "$(tr '\t\n' '=;' < "$R")" "pin_start_locked_while_dead_write_in_flight=PASS: a;pin_start_serves_once_disk_resumed=PASS: b;ctl_g_lock_name_replaced=FAIL: c;"

# The watchdog's last sleep: the caller sees no `fired` and says stop
# while the watchdog is past its last look. Its own dmsetup, its own
# files.
watched() { # a watchdog of one second, in the background: $w
    local f; for f in wstop wfired wdm; do [ ! -e "$T/$f" ] || unlink "$T/$f"; done
    ( GS_WATCHDOG_S=1; dmsetup() { echo "$*" >> "$T/wdm"; }; gs_watchdog "$T/wstop" "$T/wfired" ) & w=$!
}
there() { [ -e "$T/$1" ] && echo yes || echo no; }
watched; wait "$w"
is "never told to stop: it fires and resumes" "$(there wfired) $(cat "$T/wdm")" "yes resume $G_DM"
watched; sleep 0.3; : > "$T/wstop"; wait "$w"
is "told in its last sleep: it does not fire" "$(there wfired) $(there wdm)" "no no"
# It fired after the caller looked: the join says so.
[ ! -e "$T/wfired" ] || unlink "$T/wfired"
( sleep 0.3; echo after > "$T/wfired" ) & w=$!
GS_V=PASS; GS_WHY=w
is "no fired file at the caller's look" "$(there wfired)" no
gs_join "$w" "$T/wfired"
is "fired after the look: an ERROR, and said" "$GS_V/$GS_WHY" "ERROR/w; the watchdog fired"
unlink "$T/wfired"; true & w=$!
GS_V=FAIL; GS_WHY=w
gs_join "$w" "$T/wfired"
is "not fired: the verdict stands" "$GS_V/$GS_WHY" FAIL/w

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
