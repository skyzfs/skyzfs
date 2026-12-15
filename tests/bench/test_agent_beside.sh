#!/bin/bash
# The node agent beside a benchmark row (topology-bench.sh, TB_SKZ_AGENT,
# M2.T4), with no kernel: the functions are taken out of the script and
# run against a stand-in for `skyzfs-agent`.
#
#     bash tests/bench/test_agent_beside.sh
#
# The checks are strings that `check` evaluates later, and the variables
# set here are read by the functions under test.
# shellcheck disable=SC2016,SC2034

set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script=$here/topology-bench.sh
fails=0
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; fails=$((fails + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

tt=$(mktemp -d)
# A stand-in left running by a failed check would keep this test's output
# open: it is ended with the test.
trap 'pkill -f "^/bin/bash $tt/agent " 2>/dev/null; rm -rf -- "$tt"' EXIT
fns="skz_agent_rate skz_agent_check skz_stamp skz_agent_start skz_agent_stop"
# The functions, each from its first line to the "}" that ends it.
for f in $fns; do
    awk -v f="$f" '$0 ~ "^" f "\\(\\) \\{" { on = 1 } on { print } on && /^}/ { exit }' "$script"
done > "$tt/funcs.sh"
for f in $fns; do
    grep -q "^$f() {" "$tt/funcs.sh" || { echo "FAIL $f not found in $script"; exit 1; }
done
# shellcheck source=tests/lib/lim.sh
. "$here/../lib/lim.sh"
log() { echo "log: $*" >> "$tt/log"; }
# shellcheck disable=SC1091
. "$tt/funcs.sh"

# The stand-in: its arguments in agent-args; `run` prints a round line
# and a line on standard error, then waits for SIGTERM and ends with
# $tt/term-rc; with $tt/die it says why on standard error and ends at
# once; `record` prints one line.
cat > "$tt/agent" <<EOF
#!/bin/bash
echo "\$*" >> "$tt/agent-args"
case \$1 in
    record) echo "record of \$3"; exit 0 ;;
    run)
        if [ -e "$tt/die" ]; then echo "the pool is refused a publish: 2 top-level vdevs" >&2; exit 1; fi
        trap 'exit \$(cat "$tt/term-rc" 2>/dev/null || echo 0)' TERM
        echo "  a report, its spaces kept" >&2
        sleep 0.5
        echo "round 1 ok took_ms=5 late_ms=0 skipped=0 begun=t1 under_way=0 synced=0 bound=0"
        while :; do sleep 0.1; done ;;
esac
EOF
chmod +x "$tt/agent"

setup() {
    WORK=$tt/work; OUT=$tt/out; rm -rf -- "$WORK" "$OUT"; mkdir -p "$WORK" "$OUT"
    SKZ_AGENT=1; SKZ_AGENT_KEEP=2; SKZ_AGENT_BIN=$tt/agent; SKZ_AGENT_PID=""; SKZ_AGENT_DIR=$WORK/skz-agent
    SKZ_UP=1; SKZ_UPLOAD=1; SNAP_MODES=none; SKZ_DIR=$WORK/vol; SKZ_RUN=$WORK/run; SKZ_DEV=/dev/ublkb3
    ZFS_POOL=tbpool; TOPO=zfs-skyzfsd; SKZ_AGENT_EVERY=60
    SKZ_AGENT_RATE_EVERY=""; SKZ_AGENT_TRACE=""; SKZ_AGENT_HOOKS_BIN=""
    TB_SKZ_AGENT_REF=abc; TB_SKYZFSD_REF=abc
    rm -f "$tt/agent-args" "$tt/die" "$tt/term-rc"; : > "$tt/log"
}

# --- skz_agent_check
agent_check() { skz_agent_check 2> "$tt/err"; echo "$?"; }
setup
check "check: all as asked" '[ "$(agent_check)" = 0 ] && [ ! -s "$tt/err" ]'
SKZ_AGENT=""; SKZ_UPLOAD=""
check "check: no agent asked, nothing else read" '[ "$(agent_check)" = 0 ]'
setup; SKZ_UPLOAD=""
check "check: refused without uploads" '[ "$(agent_check)" = 1 ] && grep -q "needs TB_SKZ_UPLOAD=1" "$tt/err"'
setup; SNAP_MODES="none zfs"
check "check: refused with another snapshot mode" '[ "$(agent_check)" = 1 ] && grep -q "TB_SNAP_MODES=none zfs" "$tt/err"'
setup; SKZ_AGENT_BIN=$tt/no-such-agent
check "check: refused with no program" '[ "$(agent_check)" = 1 ] && grep -q "is not a program" "$tt/err"'
setup; SKZ_AGENT_BIN=""
check "check: refused with no program named" '[ "$(agent_check)" = 1 ] && grep -q "is not a program" "$tt/err"'
setup; TB_SKYZFSD_REF=def
check "check: refused with a daemon of another commit" '[ "$(agent_check)" = 1 ] && grep -q "built from .abc. and the daemon from .def." "$tt/err"'
setup; TB_SKZ_AGENT_REF=""; TB_SKYZFSD_REF=""
check "check: refused when neither commit is said" '[ "$(agent_check)" = 1 ]'

# --- skz_stamp
printf 'one\n  two  with spaces\n\nthree' | skz_stamp > "$tt/stamped"
check "stamp: each line, the last without a newline dropped as read gives it" \
    '[ "$(wc -l < "$tt/stamped")" = 3 ]'
check "stamp: a time with microseconds, then the line as it came" \
    '[ "$(sed -n 2p "$tt/stamped" | cut -d" " -f2-)" = "  two  with spaces" ] && sed -n 1p "$tt/stamped" | grep -Eq "^[0-9]+\.[0-9]{6} one$"'

# --- skz_agent_start
setup
t0=$SECONDS
skz_agent_start
pid=$SKZ_AGENT_PID
check "start: the agent runs, its pid kept" '[ -n "$pid" ] && kill -0 "$pid" 2>/dev/null'
check "start: run with the volume, the run directory, the device, the pool, its own directory and the keep" \
    '[ "$(head -n 1 "$tt/agent-args")" = "run --volume $WORK/vol --run $WORK/run --device /dev/ublkb3 --pool tbpool --dir $WORK/skz-agent --keep 2 --every-s 60" ] && [ -d "$WORK/skz-agent" ]'
check "start: it waited for the first round line, and not for long" \
    'grep -Eq "^[0-9.]+ round 1 ok " "$OUT/skz-agent.out" && [ $((SECONDS - t0)) -lt 20 ]'
check "start: the log says the first round, and what it said on standard error" \
    'grep -q "skyzfs-agent run, pid $pid, keep 2: round 1 ok took_ms=5" "$tt/log" && grep -q "said on standard error:   a report, its spaces kept" "$tt/log"'
check "start: the record says the keep, the tick and the build" \
    '[ "$(cat "$OUT/zfs-skyzfsd.skzinfo")" = "agent keep 2 every_s 60 build abc" ]'
skz_agent_start
check "start: once per stack" '[ "$SKZ_AGENT_PID" = "$pid" ] && [ "$(grep -c "^run " "$tt/agent-args")" = 1 ]'

# --- skz_agent_stop
echo 0 > "$tt/term-rc"
skz_agent_stop
check "stop: SIGTERM ends it" '! kill -0 "$pid" 2>/dev/null && [ -z "$SKZ_AGENT_PID" ]'
check "stop: its exit status and its record are kept" \
    'grep -qx "agent_exit 0" "$OUT/zfs-skyzfsd.skzinfo" && [ "$(cat "$OUT/skz-agent.record")" = "record of $WORK/skz-agent" ] && ! grep -q WARNING "$tt/log"'
skz_agent_stop
check "stop: a second stop does nothing" '[ "$(grep -c "^record " "$tt/agent-args")" = 1 ]'

setup; echo 3 > "$tt/term-rc"
skz_agent_start; skz_agent_stop
check "stop: an exit other than 0 is said" \
    'grep -qx "agent_exit 3" "$OUT/zfs-skyzfsd.skzinfo" && grep -q "WARNING: skyzfs-agent run ended with 3" "$tt/log"'

# The script runs these functions under set -e (review of #190, G3).
setup; echo 3 > "$tt/term-rc"
(set -e; skz_agent_start; skz_agent_stop; echo through > "$tt/through")
check "stop: under set -e, an exit other than 0 is said and the shell goes on" \
    'grep -qx "agent_exit 3" "$OUT/zfs-skyzfsd.skzinfo" && [ "$(cat "$tt/through" 2>/dev/null)" = through ]'

# --- an agent that ends at once
setup; touch "$tt/die"
t0=$SECONDS
skz_agent_start
check "start: an agent that ended is not waited for" '[ $((SECONDS - t0)) -lt 10 ]'
check "start: the log says it had no round line and has ended, and why" \
    'grep -q "NO ROUND LINE in 150 s (IT HAS ENDED)" "$tt/log" && grep -q "2 top-level vdevs" "$tt/log"'
skz_agent_stop
check "stop: its status is still read" 'grep -qx "agent_exit 1" "$OUT/zfs-skyzfsd.skzinfo"'
# The same under set -e (review of #190, N6): the kill of an agent that
# has ended fails, and the stop goes on.
setup; touch "$tt/die"
(set -e; skz_agent_start; skz_agent_stop; echo through > "$tt/through-ended")
check "stop: under set -e, an agent that has ended is still read" \
    'grep -qx "agent_exit 1" "$OUT/zfs-skyzfsd.skzinfo" && [ "$(cat "$tt/through-ended" 2>/dev/null)" = through ]'
check "the agent's tick is the criterion's minute, and the row is told it" \
    'grep -qx "SKZ_AGENT_EVERY=60" "$script" && grep -q "TB_ROW_AGENT_EVERY=\"\$SKZ_AGENT_EVERY\"" "$script"'

# --- the rate measurement (M4.T0a): another tick, and the take's trace
rate() { SKZ_AGENT_RATE_EVERY=$1; SKZ_AGENT_EVERY=60; skz_agent_rate 2> "$tt/err"; echo "$? $SKZ_AGENT_EVERY"; }
setup
check "rate: unset leaves the criterion's minute" '[ "$(rate "")" = "0 60" ]'
check "rate: a whole number of seconds from 1 is the tick" '[ "$(rate 1)" = "0 1" ] && [ "$(rate 15)" = "0 15" ]'
check "rate: 0, a fraction, a word and a leading zero are refused, the tick left" \
    '(for v in 0 1.5 x 01; do [ "$(rate "$v")" = "1 60" ] || exit 1; done) && grep -q "TB_SKZ_AGENT_RATE_EVERY_S is a whole number" "$tt/err"'
check "rate: the script sets the tick from it after the criterion's minute, and refuses a bad one" \
    '[ "$(grep -n -x "SKZ_AGENT_EVERY=60" "$script" | cut -d: -f1)" -lt "$(grep -n -x "skz_agent_rate || exit 64" "$script" | cut -d: -f1)" ]'
setup; SKZ_AGENT=""; SKZ_AGENT_RATE_EVERY=1
check "check: a rate tick without the agent refused" '[ "$(agent_check)" = 1 ] && grep -q "TB_SKZ_AGENT_TRACE need TB_SKZ_AGENT=1" "$tt/err"'
setup; SKZ_AGENT=""; SKZ_AGENT_TRACE=1
check "check: a trace without the agent refused" '[ "$(agent_check)" = 1 ] && grep -q "TB_SKZ_AGENT_TRACE need TB_SKZ_AGENT=1" "$tt/err"'
setup; SKZ_AGENT_RATE_EVERY=1; SKZ_AGENT_EVERY=1
check "check: a rate tick with the agent as asked" '[ "$(agent_check)" = 0 ] && [ ! -s "$tt/err" ]'
setup; SKZ_AGENT_TRACE=1; SKZ_AGENT_HOOKS_BIN=$tt/agent
check "check: a trace (a test-hooks build) refused at the criterion's minute" \
    '[ "$(agent_check)" = 1 ] && grep -q "TB_SKZ_AGENT_TRACE=1 is for a rate tick" "$tt/err"'
setup; SKZ_AGENT_RATE_EVERY=1; SKZ_AGENT_EVERY=1; SKZ_AGENT_TRACE=1; SKZ_AGENT_HOOKS_BIN=$tt/no-such-agent
check "check: a trace refused with no test-hooks build" \
    '[ "$(agent_check)" = 1 ] && grep -q "TB_SKZ_AGENT_HOOKS_BIN" "$tt/err"'
printf '#!/bin/bash\necho hooks >> "%s/which"\nexec "%s/agent" "$@"\n' "$tt" "$tt" > "$tt/agent-hooks"
chmod +x "$tt/agent-hooks"
setup; SKZ_AGENT_RATE_EVERY=1; SKZ_AGENT_EVERY=1; SKZ_AGENT_TRACE=1; SKZ_AGENT_HOOKS_BIN=$tt/agent-hooks; rm -f "$tt/which"
check "check: a trace at a rate tick with a test-hooks build" '[ "$(agent_check)" = 0 ]'
skz_agent_start
check "start: a traced agent is the test-hooks build, at the rate tick, its trace in the row's output" \
    '[ "$(head -n 1 "$tt/agent-args")" = "run --volume $WORK/vol --run $WORK/run --device /dev/ublkb3 --pool tbpool --dir $WORK/skz-agent --keep 2 --every-s 1 --trace-points $OUT/skz-agent.trace" ] && [ "$(cat "$tt/which")" = hooks ]'
check "start: the record says the tick and the trace" \
    '[ "$(cat "$OUT/zfs-skyzfsd.skzinfo")" = "agent keep 2 every_s 1 build abc trace 1" ]'
skz_agent_stop
setup; SKZ_AGENT_RATE_EVERY=1; SKZ_AGENT_EVERY=1; SKZ_AGENT_HOOKS_BIN=$tt/agent-hooks; rm -f "$tt/which"
skz_agent_start
check "start: a rate tick without the trace runs the release build, with no trace" \
    '[ "$(head -n 1 "$tt/agent-args")" = "run --volume $WORK/vol --run $WORK/run --device /dev/ublkb3 --pool tbpool --dir $WORK/skz-agent --keep 2 --every-s 1" ] && [ ! -e "$tt/which" ] && [ "$(cat "$OUT/zfs-skyzfsd.skzinfo")" = "agent keep 2 every_s 1 build abc" ]'
skz_agent_stop

# --- nothing started where not asked
setup; SKZ_AGENT=""
skz_agent_start
check "start: no agent asked, none started" '[ -z "$SKZ_AGENT_PID" ] && [ ! -e "$tt/agent-args" ]'
setup; SKZ_UP=""
skz_agent_start
check "start: no daemon up, none started" '[ -z "$SKZ_AGENT_PID" ] && [ ! -e "$tt/agent-args" ]'

# --- where the script calls them
body() { sed -n "/^$1() {/,/^}$/p" "$script"; }
first() { # text, pattern A, pattern B: is A's first line before B's?
    printf '%s\n' "$1" | grep -n -m1 -F -e "$2" | cut -d: -f1 > "$tt/a"
    printf '%s\n' "$1" | grep -n -m1 -F -e "$3" | cut -d: -f1 > "$tt/b"
    [ -s "$tt/a" ] && [ -s "$tt/b" ] && [ "$(cat "$tt/a")" -lt "$(cat "$tt/b")" ]
}
td=$(body teardown_topology); rw=$(body run_workload)
check "the teardown stops the agent before postgres and the pool" 'first "$td" "skz_agent_stop" "stop_pg"'
check "run_workload starts the agent before the first warm-up" 'first "$rw" "skz_agent_start" "warm-up \${WARMUP}s"'
check "the window's start is marked before the measured pgbench, its end after" \
    'first "$rw" "echo \"start \$EPOCHREALTIME agents" "-T \$DURATION" && first "$rw" "-T \$DURATION" "echo \"end \$EPOCHREALTIME agents"'
check "an earlier window's marks are removed first" 'first "$rw" "\"\$OUT/\$tag.window\" \\" "echo \"start \$EPOCHREALTIME"'
check "the topology checks call skz_agent_check" '[ "$(grep -c "skz_agent_check || exit 64" "$script")" = 1 ]'
check "a run's own summary leaves the judge to the job's" \
    '[ "$(grep -c "^summarize \"\$OUT\" one-run > \"\$OUT/summary.md\"$" "$script")" = 1 ] && [ "$(grep -c "^summarize \"\$OUT\"" "$script")" = 1 ]'

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
