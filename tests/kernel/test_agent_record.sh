#!/bin/bash
# Tests of the agent rig's courses (agent-record.sh, sourced by
# cut-record.sh) with no kernel, ZFS, daemon or agent: the validation of
# its inputs, the shards of aplain's points, and the trace helpers.
# Run: bash tests/kernel/test_agent_record.sh
# The stand-ins' bodies are single-quoted: they expand in their own shell.
# The script's functions, eval'd here, call the stand-ins defined beside
# them and read the variables set for them, which shellcheck cannot see.
# A test that sets the script's variables does so in a subshell, so that
# the next test starts from the file's own.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/agent-record.sh
if ! T=$(mktemp -d) || [ -z "$T" ] || [ ! -d "$T" ]; then echo "no temporary directory"; exit 2; fi
# Only this shell removes T: a background child that gets a signal
# before its exec runs the EXIT trap too, and would delete T under the
# tests after it.
trap '[ "$BASHPID" != '"$$"' ] || rm -rf "$T"' EXIT
fails=0
is() { # name got want
    if [ "$2" = "skipped: not root and no sudo" ]; then echo "skip $1: $2"; return; fi
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
# A function as the script has it: from `NAME() {` to the `}` that ends
# it, or the one line where it ends on that line.
fn() {
    awk -v h="$1() {" '!on && index($0, h) == 1 { on = 1; print; if ($0 ~ /}$/) exit; next }
        on { print; if ($0 == "}") exit }' "$SCRIPT"
}
for f in rec_aplain point_reached wait_point case_name published; do
    is "$f is in the script" "$([ -n "$(fn "$f")" ] && echo yes)" yes
done

# The inputs: each refused before anything runs, with 64 and its reason.
# cut-record.sh refuses first to run without root: on a runner the tests
# are not root, and its sudo asks for no password.
# Where neither holds, these six are skipped and say so.
as_root=()
[ "$(id -u)" = 0 ] || as_root=(sudo -n)
refused() { # ENV... -> the status and the last line
    if [ ${#as_root[@]} -gt 0 ] && ! sudo -n true 2>/dev/null; then echo "skipped: not root and no sudo"; return; fi
    "${as_root[@]}" env "$@" CUT_SERVER=daemon CUT_UPLOAD=1 CUT_SKYZFSD=/bin/true CUT_NODEB=/bin/true SKZ_S3_ENDPOINT=x \
        SKZ_S3_BUCKET=b bash "$HERE/cut-record.sh" "$T/out" "$T/none" aplain > "$T/o" 2>&1
    echo "$? $(tail -n 1 "$T/o")"
}
is "an agent course with no agent" "$(refused CUT_AGENT=)" \
    "64 aplain needs CUT_AGENT, the agent's binary built with its test hooks"
is "an agent course with no way to freeze the store" "$(refused CUT_AGENT=/bin/true)" \
    "64 aplain needs CUT_S3_DOWN and CUT_S3_UP"
is "a shard past its count" "$(refused CUT_AGENT=/bin/true CUT_S3_DOWN=x CUT_S3_UP=y CUT_AGENT_SHARD=3/2)" \
    "64 CUT_AGENT_SHARD is K/N with 1 <= K <= N, not 3/2"
is "a shard of none" "$(refused CUT_AGENT=/bin/true CUT_S3_DOWN=x CUT_S3_UP=y CUT_AGENT_SHARD=0/2)" \
    "64 CUT_AGENT_SHARD is K/N with 1 <= K <= N, not 0/2"
is "a point that is not one" "$(refused CUT_AGENT=/bin/true CUT_S3_DOWN=x CUT_S3_UP=y CUT_AGENT_POINTS=ask:during:1)" \
    "64 CUT_AGENT_POINTS: not EFFECT:SIDE:N: ask:during:1"
is "a point's reach of 0" "$(refused CUT_AGENT=/bin/true CUT_S3_DOWN=x CUT_S3_UP=y CUT_AGENT_POINTS=ask:after:0)" \
    "64 CUT_AGENT_POINTS: not EFFECT:SIDE:N: ask:after:0"

# aplain's cases for a shard: the traced publish first, then every Nth
# point from the Kth, in the trace's order.
cases() { # SHARD [POINTS]
    # shellcheck disable=SC2034,SC2329
    (
        RDIR=$T/r; mkdir -p "$RDIR/cases/trace"
        AGENT_SHARD=$1 AGENT_POINTS=${2:-}
        agent_begin() { :; }; agent_end() { :; }
        rig_error() { echo "rig error: $*"; exit 2; }
        acheck() { printf 'ask:before:1\nask:after:1\nasked:after:1\ndone:before:1\ndone:before:2\n'; }
        acase() { printf '%s ' "$1${3:+@$3}"; }
        eval "$(fn rec_aplain)"
        rec_aplain
    )
}
is "shard 1/1: every point" "$(cases 1/1)" \
    "trace A-ask-before-1@ask:before:1 A-ask-after-1@ask:after:1 A-asked-after-1@asked:after:1 A-done-before-1@done:before:1 A-done-before-2@done:before:2 "
is "shard 1/2" "$(cases 1/2)" "trace A-ask-before-1@ask:before:1 A-asked-after-1@asked:after:1 A-done-before-2@done:before:2 "
is "shard 2/2" "$(cases 2/2)" "trace A-ask-after-1@ask:after:1 A-done-before-1@done:before:1 "
is "the points named in place of the trace's" "$(cases 1/1 'hold:after:1 look:before:2')" \
    "trace A-hold-after-1@hold:after:1 A-look-before-2@look:before:2 "
nopoints() {
    # shellcheck disable=SC2034,SC2329
    (
        RDIR=$T/n; rm -rf "$RDIR"; mkdir -p "$RDIR/cases/trace"
        AGENT_SHARD=1/1 AGENT_POINTS=""
        agent_begin() { :; }; agent_end() { :; }
        acheck() { echo "the trace reached no point" >&2; return 2; }
        acase() { printf '%s ' "$1${3:+@$3}"; }
        eval "$(fn rec_aplain)"
        rec_aplain
        cat "$RDIR/points-error.tsv"
    )
}
is "aplain: a trace that gives no points is points-error.tsv, not the course's end" "$(nopoints)" \
    "trace $(printf 'trace\tthe trace reached no point ')"
nopoints_empty() {
    # shellcheck disable=SC2034,SC2329
    (
        RDIR=$T/n; rm -rf "$RDIR"; mkdir -p "$RDIR/cases/trace"
        AGENT_SHARD=1/1 AGENT_POINTS=""
        agent_begin() { :; }; agent_end() { :; }
        acheck() { :; }
        acase() { printf '%s ' "$1${3:+@$3}"; }
        eval "$(fn rec_aplain)"
        rec_aplain
        cat "$RDIR/points-error.tsv"
    )
}
is "aplain: a trace that gives no kill point is said" "$(nopoints_empty)" \
    "trace $(printf 'trace\tthe trace gives no kill point: no A case ran')"

# The trace helpers, on a stand-in agent.
CDIR=$T/c; mkdir -p "$CDIR"
eval "$(fn point_reached)"; eval "$(fn wait_point)"; eval "$(fn case_name)"
printf '1\tenrol\tbefore\t\n2\tintent\tafter\tt1\n3\tsweep\tbefore\tstray\n' > "$CDIR/trace.tsv"
is "case_name: the last publish named, not a sweep's snapshot" "$(case_name)" t1
printf '4\tintent\tafter\tt2\n' >> "$CDIR/trace.tsv"
is "case_name: the publish's next name" "$(case_name)" t2
: > "$CDIR/trace.tsv"
is "case_name: no name" "$(case_name)" ""
sleep 30 & AGENT_PID=$!
(sleep 0.3; printf '5\tasked\tafter\tt\n' >> "$CDIR/trace.tsv") &
is "wait_point: the point reached while the agent runs" "$(wait_point asked after 20 && echo reached)" reached
kill "$AGENT_PID"; wait "$AGENT_PID" 2>/dev/null
t0=$SECONDS
is "wait_point: the agent ended before the point" "$(wait_point "done" before 20 || echo not)" not
is "wait_point: an agent that ended is not waited for to the limit" "$((SECONDS - t0 < 5))" 1
sleep 30 & AGENT_PID=$!
is "wait_point: the limit" "$(wait_point "done" before 1 || echo "not, $?")" "not, 1"
kill "$AGENT_PID"; wait "$AGENT_PID" 2>/dev/null

# published: a name whose snapshot node A does not have is a line of
# published-gone.tsv, not the rig's error (D1 of #158's review); a list
# that fails is the rig's error.
eval "$(fn published)"
gone() { # [ZFS_FAILS]: published g1 twice, then the gone list; or g2 with a list that fails
    # shellcheck disable=SC2329
    (
        RDIR=$T/p; CDIR=$RDIR/cases/gone; POOL=skzcut; rm -rf "$RDIR"; mkdir -p "$CDIR"; : > "$RDIR/published-gone.tsv"
        zfs() { [ -n "${1+x}" ] && [ -n "${ZFS_FAILS:-}" ] && { echo "no pool" >&2; return 1; }; printf '%s\n' "$POOL@other"; }
        rig_error() { echo "rig error: $*"; exit 2; }
        if [ -n "${1:-}" ]; then ZFS_FAILS=1 published g2; else published g1; published g1; cat "$RDIR/published-gone.tsv"; fi
    )
}
is "published: a name node A has no snapshot of" "$(gone)" "$(printf 'gone\tg1')"
is "published: a list that fails" "$(gone fails)" "rig error: zfs list of skzcut's snapshots failed: no pool"

# What the recorder saw the agent or the daemon do wrong is a verdict for
# the check, and the next case still runs (D5 and G6 of #158's review).
eval "$(fn verdict)"; eval "$(fn case_error)"; eval "$(fn await_agent)"; eval "$(fn recover)"
eval "$(fn reserve)"; eval "$(fn serve_log)"; eval "$(fn frozen_until_withdrawn)"; eval "$(fn scen_gone)"
log() { :; }
NAME=aplain; RDIR=$T/v; CDIR=$RDIR/cases/k1; mkdir -p "$CDIR"
verdict landed "$(printf 'snap/t\thad\nnot landed')"
is "verdict: one line, its tabs and newlines made spaces" "$(cat "$CDIR/verdicts.tsv")" "$(printf 'landed\tsnap/t had not landed')"
case_error "$(printf 'no\nname')"; case_error "again"
is "case_error: a line each" "$(cat "$CDIR/rig-error.txt")" "$(printf 'no name\nagain')"
rm -f "$CDIR"/*; echo "still going" > "$CDIR/publish.err"
sleep 30 & AGENT_PID=$!
await_agent publish 1 2>/dev/null
is "await_agent: an agent that does not end is a verdict" "$(cut -f1 "$CDIR/verdicts.tsv") $(cat "$CDIR/publish.rc") ${AGENT_PID:-none}" \
    "publish_ended timeout none"
rm -f "$CDIR"/*
(exit 3) & AGENT_PID=$!
await_agent publish 5
is "await_agent: an agent that ends, its status" "$(cat "$CDIR/publish.rc") $([ -e "$CDIR/verdicts.tsv" ] && echo verdict)" "3 "

# recover, on stand-ins of the store and the daemon.
thaw() { S3_IS_DOWN=""; echo thaw >> "$T/calls"; }
serve_again() { echo serve_again >> "$T/calls"; sleep 30 & SERVE_PID=$!; }
eval "$(awk '/^serve_end\(\) \{$/ { on = 1 } on { print } on && $0 == "}" { exit }' "$HERE/cut-record.sh")"
SERVE_K=2; echo "serve died" > "$RDIR/serve-2.log"
rm -f "$CDIR"/* "$T/calls"
sleep 30 & SERVE_PID=$!; AGENT_PID=""; S3_IS_DOWN=""
recover
is "recover: nothing left over, nothing done" "$(cat "$CDIR/recovered.txt" "$CDIR/verdicts.tsv" "$T/calls" 2>/dev/null)" ""
kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null
sleep 30 & AGENT_PID=$!; kill -STOP "$AGENT_PID"; S3_IS_DOWN=1
(exit 5) & SERVE_PID=$!; sleep 0.2
recover
is "recover: the agent killed, the store thawed, the daemon served again" \
    "$(tr '\n' ';' < "$CDIR/recovered.txt") $(tr '\n' ';' < "$T/calls") ${AGENT_PID:-none}" \
    "the agent killed;the store thawed;the daemon served again; thaw;serve_again; none"
is "recover: a daemon that had ended is a verdict, with its status" "$(cut -f1 "$CDIR/verdicts.tsv"): $(cut -f2 "$CDIR/verdicts.tsv")" \
    "daemon_serving: skyzfsd serve 2 had ended (status 5) with no kill of the rig's: serve died"
kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null
rm -f "$CDIR"/* "$T/calls"; echo "busy" > "$CDIR/rig-error.txt"
(exit 5) & SERVE_PID=$!; sleep 0.2
SCEN=dhook recover
is "recover: in dhook, a daemon ended after the rig's own error in the case is no verdict" \
    "$([ -e "$CDIR/verdicts.tsv" ] && echo verdict) $(tr '\n' ';' < "$CDIR/recovered.txt")" \
    " skyzfsd serve 2 had ended (status 5), after the rig's own error in the case;the daemon served again;"
kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null
# With no error of the rig's in the dhook case, a daemon that ended is a
# verdict: the exemption must not hide it (X06b in G1 of #163's review).
for err in none empty; do
    rm -f "$CDIR"/* "$T/calls"; [ "$err" = none ] || : > "$CDIR/rig-error.txt"
    (exit 5) & SERVE_PID=$!; sleep 0.2
    SCEN=dhook recover
    is "recover: in dhook with no error of the rig's ($err), a daemon that ended is a verdict" "$(cut -f1 "$CDIR/verdicts.tsv" 2>/dev/null)" daemon_serving
    kill "$SERVE_PID" 2>/dev/null; wait "$SERVE_PID" 2>/dev/null
done
# Once the hook's end is recorded (kill.tsv), the instance served after
# it has no hook: one that ended is a verdict, whatever error the case
# had (G-a of #164's review).
rm -f "$CDIR"/* "$T/calls"; echo "busy" > "$CDIR/rig-error.txt"; printf 'killed_rc\t3\nserve\t1\n' > "$CDIR/kill.tsv"
(exit 5) & SERVE_PID=$!; sleep 0.2
SCEN=dhook recover
is "recover: in dhook after the hook's end, a daemon that ended is a verdict" "$(cut -f1 "$CDIR/verdicts.tsv" 2>/dev/null)" daemon_serving
kill "$SERVE_PID" 2>/dev/null; wait "$SERVE_PID" 2>/dev/null
# D9 of #159's review: where the rig never stops the daemon, one that
# ended is a verdict, whatever error the case had.
for sc in destroy gone plain; do
    rm -f "$CDIR"/* "$T/calls"; echo "busy" > "$CDIR/rig-error.txt"
    (exit 5) & SERVE_PID=$!; sleep 0.2
    SCEN=$sc recover
    is "recover: in $sc, a daemon ended after the case's error is a verdict" "$(cut -f1 "$CDIR/verdicts.tsv")" daemon_serving
    kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null
done

# reserve: a daemon that does not end 0 on SIGTERM is a verdict.
rm -f "$CDIR"/* "$T/calls"
bash -c 'trap "exit 1" TERM; sleep 30 & wait' & SERVE_PID=$!; sleep 0.2
reserve
is "reserve: a stop that ends 1 is a verdict, then served again" "$(cut -f1 "$CDIR/verdicts.tsv") $(cat "$T/calls")" \
    "daemon_stopped serve_again"
kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null
rm -f "$CDIR"/* "$T/calls"
bash -c 'trap "exit 0" TERM; sleep 30 & wait' & SERVE_PID=$!; sleep 0.2
reserve
is "reserve: a stop that ends 0" "$([ -e "$CDIR/verdicts.tsv" ] && echo verdict) $(cat "$T/calls")" " serve_again"
kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null
# A daemon that had ended before the SIGTERM, even with 0, ended unasked:
# a verdict, then served again (G-b of #164's review).
for st in 0 5; do
    rm -f "$CDIR"/* "$T/calls"
    (exit "$st") & SERVE_PID=$!
    while kill -0 "$SERVE_PID" 2>/dev/null; do sleep 0.05; done
    reserve
    is "reserve: a daemon that had ended ($st) before the stop is a verdict, then served again" \
        "$(cut -f1 "$CDIR/verdicts.tsv" 2>/dev/null) $(cut -f2 "$CDIR/verdicts.tsv" 2>/dev/null | cut -d: -f1) $(cat "$T/calls")" \
        "daemon_stopped skyzfsd serve 2 had ended before SIGTERM (status $st) serve_again"
done

# A daemon that SIGKILL did not end in time is the rig's error, and its
# pid is let go, so that no later check takes it for one that ended by
# itself (Q3 of #169's review).
rm -f "$CDIR"/* "$T/calls"
set -m
bash -c 'trap "" TERM; sleep 30 & wait' & upid=$!; sleep 0.2
set +m
is "reserve: unreaped after SIGKILL, its pid let go" \
    "$(SERVE_PID=$upid; serve_end() { return 1; }; rig_error() { echo "rig_error [$SERVE_PID] $*" >> "$T/calls"; }; reserve; echo "$(cut -f1 "$CDIR/verdicts.tsv") $(tr '\n' ';' < "$T/calls")")" \
    "daemon_stopped rig_error [] skyzfsd serve 2 did not end 10 s after SIGKILL;serve_again;"
# The stand-in and its sleep, a process group of their own (set -m):
# a sleep left behind holds the suite's stdout (the review's nit on
# #169).
kill -9 -- "-$upid" 2>/dev/null
wait "$upid" 2>/dev/null

# frozen_until_withdrawn and gone, on a stand-in agent.
acmd() { echo "acmd $*" >> "$T/calls"; }
wait_point() { return 1; }
rm -f "$CDIR"/* "$T/calls"; CASE_AGE=()
sleep 30 & AGENT_PID=$!
frozen_until_withdrawn
is "frozen_until_withdrawn: an agent still running that has not withdrawn" "$(cut -f1 "$CDIR/verdicts.tsv") $(cat "$T/calls" 2>/dev/null)" "withdrew "
kill "$AGENT_PID"; wait "$AGENT_PID" 2>/dev/null
rm -f "$CDIR"/*
frozen_until_withdrawn
is "frozen_until_withdrawn: an agent killed before, a settle withdraws" "$(cat "$T/calls") $([ -e "$CDIR/verdicts.tsv" ] && echo verdict)" \
    "acmd settle-frozen settle --limit-s 30 "
rm -f "$CDIR"/* "$T/calls"
case_name() { :; }
scen_gone x --kill-at holding:before:1
is "gone: no name before the kill is the case's error, not the course's" "$(cat "$CDIR/rig-error.txt")" "no name in the trace before the kill"

# rig_error with a course's hook: given the message once; its 1 (a
# verdict) is the recording's status, anything else 2.
rig() { # HOOK_STATUS: rig_error's exit status and the hook's calls
    rm -f "$T/calls"
    (
        OUT=$T/rig; mkdir -p "$OUT"; : > "$OUT/recordings.tsv"; NAME=adaemon
        eval "$(sed -n '/^rig_error() {$/,/^}$/p' "$HERE/cut-record.sh")"
        hook() { echo "hook: $1" >> "$T/calls"; [ "$1" != again ] || rig_error nested; return "$HOOK_RC"; }
        [ "$1" = none ] || ON_RIG_ERROR=hook
        HOOK_RC=$1 rig_error "$(printf 'zfs\tfailed')"
    )
    echo "$? $(tr '\n' ';' 2>/dev/null < "$T/calls") $(cut -f2 "$T/rig/recordings.tsv" | tr '\n' ';')"
    rm -f "$T/calls"
}
is "rig_error: no hook" "$(rig none)" "2  rig error;"
is "rig_error: a hook that found a verdict" "$(rig 1)" "1 hook: zfs failed; rig error;"
is "rig_error: a hook that found none" "$(rig 0)" "2 hook: zfs failed; rig error;"
is "rig_error: a hook of the rig's own error" "$(rig 2)" "2 hook: zfs failed; rig error;"

# agent_judged: the check on the cases done so far.
eval "$(fn agent_judged)"
judged() { # CHECK -> the hook's status, rig-error.tsv, recordings.tsv
    (
        OUT=$T/j; RDIR=$T/j; CDIR=$RDIR/cases/K-x; NAME=arare; VDEV_MB=1; CHECK=$1
        agent_quiet() { :; }
        rm -rf "$OUT"; mkdir -p "$OUT"
        agent_judged "zfs holds failed"
        echo "$? $(cat "$RDIR/rig-error.tsv") $(cat "$OUT/recordings.tsv" 2>/dev/null)"
    )
}
echo 'exit 1' > "$T/check1.sh"
is "agent_judged: the check's verdict" "$(judged "bash $T/check1.sh")" "$(printf '1 K-x\tzfs holds failed arare\tchecked\texit 1')"
is "agent_judged: no check" "$(judged none)" "$(printf '2 K-x\tzfs holds failed ')"

# arare: every point the check gives is a case (the check keeps the first
# three reaches and the last, G1); a trace that gives none is
# points-error.tsv, and the course goes on.
rare() { # ACHECK_FAILS_FOR
    # shellcheck disable=SC2034,SC2329
    (
        RDIR=$T/a; rm -rf "$RDIR"; mkdir -p "$RDIR"; AGENT_RARE="destroy sweep"
        agent_begin() { :; }; agent_end() { :; }
        acheck() { case $2 in *"/$FAILS/"*) echo "the trace reached no point" >&2; return 2 ;; *"/$EMPTY/"*) ;; *destroy*) printf 'withdraw:before:1\nlook:before:7\n' ;; *) printf 'sweep:before:1\n' ;; esac; }
        acase() { printf '%s ' "$1${3:+@$3}"; }
        FAILS=$1 EMPTY=${2:-none}
        eval "$(fn rec_arare)"
        rec_arare
        cat "$RDIR/points-error.tsv" 2>/dev/null
    )
}
is "arare: each point the check gives" "$(rare none)" \
    "trace destroy K-destroy-withdraw-before-1@withdraw:before:1 K-destroy-look-before-7@look:before:7 sweep K-sweep-sweep-before-1@sweep:before:1 gone@holding:before:1 unmarked notsent "
is "arare: a trace that gives no points" "$(rare destroy)" \
    "trace destroy sweep K-sweep-sweep-before-1@sweep:before:1 gone@holding:before:1 unmarked notsent $(printf 'destroy\tthe trace reached no point ')"
is "arare: a scenario that adds no point is said" "$(rare none destroy)" \
    "trace destroy sweep K-sweep-sweep-before-1@sweep:before:1 gone@holding:before:1 unmarked notsent $(printf 'destroy\tits trace adds no kill point to the plain trace'"'"'s: no K-destroy case ran')"

# notsent (#189): acmd runs the agent under ACMD_ENV; scen_notsent
# builds hold_write.so once, preloads it to stand at `ask before`, and
# leaves ACMD_ENV empty after; a build that fails is the case's rig
# error and runs no agent.
printf '#!/bin/bash\necho "preload=${LD_PRELOAD:-} match=${SKZ_HOLD_MATCH:-} s=${SKZ_HOLD_S:-} log=${SKZ_HOLD_LOG:-} args=$*"\n' > "$T/agent-env"
chmod +x "$T/agent-env"
acmd_env() { # ENV...
    # shellcheck disable=SC2034,SC2329
    (
        AGENT=$T/agent-env VOL=v RUN=r DEV=d POOL=p ADIR=a CDIR=$T/ae; rm -rf "$CDIR"; mkdir -p "$CDIR"
        ACMD_ENV=("$@")
        eval "$(fn acmd)"
        acmd publish publish --limit-s 1
        echo "$(cat "$CDIR/publish.out") rc=$(cat "$CDIR/publish.rc")"
    )
}
is "acmd: no environment of its own" "$(acmd_env)" \
    "preload= match= s= log= args=publish --volume v --run r --device d --pool p --dir a --limit-s 1 rc=0"
is "acmd: ACMD_ENV reaches the agent" "$(acmd_env LD_PRELOAD=/x.so SKZ_HOLD_S=3)" \
    "preload=/x.so match= s=3 log= args=publish --volume v --run r --device d --pool p --dir a --limit-s 1 rc=0"
notsent() { # CC_FAILS
    # shellcheck disable=SC2034,SC2329
    (
        WORK=$T/nw CDIR=$T/nc; rm -rf "$WORK" "$CDIR"; mkdir -p "$WORK" "$CDIR"
        [ "$1" = yes ] && cc() { echo "cc: no compiler" >&2; return 1; }
        case_error() { echo "error $*"; }
        acmd() { printf 'acmd %s | %s\n' "$*" "$(printf '%q ' "${ACMD_ENV[@]}")"; }
        eval "$(fn scen_notsent)"; eval "$(grep '^NOTSENT_HOLD_S=' "$SCRIPT")"
        scen_notsent "" --trace-points "$CDIR/trace.tsv"
        echo "after: ${#ACMD_ENV[@]} built: $([ -e "$WORK/hold_write.so" ] && echo yes || echo no)"
    ) | sed "s|$T|T|g"
}
if command -v cc > /dev/null; then
    is "scen_notsent: the shim built and preloaded, at ask before, then cleared" "$(notsent no)" \
        "acmd publish publish --limit-s 600 --trace-points T/nc/trace.tsv | LD_PRELOAD=T/nw/hold_write.so \$'SKZ_HOLD_MATCH=\\task\\tbefore\\t' SKZ_HOLD_S=12 SKZ_HOLD_LOG=T/nc/hold.tsv 
after: 0 built: yes"
    # The shim itself: the first write that carries the line stands
    # SKZ_HOLD_S, once; every write goes through, in order.
    cc -shared -fPIC -O2 -o "$T/hw.so" "$HERE/hold_write.c" -ldl
    hw_py='import os, sys, time
fd = os.open(sys.argv[1], os.O_WRONLY | os.O_CREAT | os.O_APPEND)
for ln in ("1\tasking\tafter\tt\n", "2\task\tbefore\tt\n", "3\task\tbefore\tt\n"):
    t0 = time.monotonic(); os.write(fd, ln.encode()); print(round(time.monotonic() - t0))'
    is "hold_write: one stand, at the first matching write" \
        "$(LD_PRELOAD=$T/hw.so SKZ_HOLD_MATCH=$'\task\tbefore\t' SKZ_HOLD_S=1 SKZ_HOLD_LOG=$T/hw.log python3 -I -c "$hw_py" "$T/hw.trace" | tr '\n' ' ')" \
        "0 1 0 "
    is "hold_write: every line written" "$(cut -f 1-2 "$T/hw.trace" | tr '\t\n' ': ')" "1:asking 2:ask 3:ask "
    is "hold_write: the stand logged" "$(awk -F '\t' '{ print $1, $4, ($3 - $2 >= 1e9) }' "$T/hw.log")" "held 1 1"
    is "hold_write: no match set, no stand" \
        "$(LD_PRELOAD=$T/hw.so SKZ_HOLD_S=1 python3 -I -c "$hw_py" "$T/hw2.trace" | tr '\n' ' ')" "0 0 0 "
else
    echo "skip scen_notsent and hold_write: no cc"
fi
is "scen_notsent: a build that fails is the case's rig error, and no agent runs" "$(notsent yes)" \
    "error building hold_write.so failed: cc: no compiler
after: 0 built: no"

# G9 of #158's review: the shell plants that no test killed.
# published: a snapshot of another name that holds T's, or T's name on a
# descendant, is not T's (T02, T06).
near() {
    # shellcheck disable=SC2329
    (
        RDIR=$T/q; CDIR=$RDIR/cases/near; POOL=skzcut; rm -rf "$RDIR"; mkdir -p "$CDIR"; : > "$RDIR/published-gone.tsv"
        zfs() { printf '%s\n' "$POOL@g10" "$POOL/fs@g1"; }
        rig_error() { echo "rig error: $*"; exit 2; }
        published g1; cat "$RDIR/published-gone.tsv"
    )
}
is "published: g10, and g1 of a descendant, are not g1" "$(near)" "$(printf 'near\tg1')"

# agent_begin: each course starts with empty lists (T07).
begin() {
    # shellcheck disable=SC2329
    (
        RDIR=$T/b; rm -rf "$RDIR"; mkdir -p "$RDIR/run"; RUN=$RDIR/run
        python3 -c 'import socket, sys; socket.socket(socket.AF_UNIX).bind(sys.argv[1])' "$RDIR/run/control"
        create_pool() { :; }; load() { :; }; writer_on() { :; }; vrun() { printf '%s' "$RUN"; }
        rig_error() { echo "rig error: $*"; exit 2; }
        for f in cases.tsv published.tsv published-gone.tsv points-error.tsv rig-error.tsv; do echo old > "$RDIR/$f"; done
        eval "$(fn agent_begin)"
        agent_begin
        for f in cases.tsv published.tsv published-gone.tsv points-error.tsv rig-error.tsv; do
            printf '%s:%s ' "$f" "$(cat "$RDIR/$f" 2>/dev/null || echo none)"
        done
        echo "$ON_RIG_ERROR $ON_DAEMON_WRONG"
    )
}
is "agent_begin: the lists of the course before are gone; the course's hooks set" "$(begin)" \
    "cases.tsv: published.tsv: published-gone.tsv: points-error.tsv:none rig-error.tsv:none agent_judged agent_daemon_wrong"

# adump: the record's dump, its errors and its status kept apart (T10,
# T11).
eval "$(fn adump)"
printf '#!/bin/bash\necho "volume aaaa"\necho "skyzfs-agent: d: the record is corrupt" >&2\nexit 6\n' > "$T/agent6"
chmod +x "$T/agent6"
rm -f "$CDIR"/*
AGENT=$T/agent6 ADIR=x adump record-after
is "adump: a record that does not read" \
    "$(cat "$CDIR/record-after.txt") | $(cat "$CDIR/record-after.err") | $(cat "$CDIR/record-after.rc")" \
    "volume aaaa | skyzfs-agent: d: the record is corrupt | 6"

# asettle: the record dumped before the settle and after the case (T12).
settle() { # [two|fail]: what zfs list of the snapshots after gives
    # shellcheck disable=SC2329
    (
        local list=${1:-}
        RDIR=$T/s; CDIR=$RDIR/cases/k1; rm -rf "$RDIR"; mkdir -p "$CDIR"; : > "$RDIR/cases.tsv"
        ADIR=$RDIR/agent; HOLD_TAG=skyzfs-publish; SCEN=plain; KILL=""; CASE_AGE=(); POOL=skzcut
        echo 0 > "$CDIR/publish.rc"; echo 0 > "$CDIR/settle.rc"
        adump() { echo "adump $1" >> "$T/calls"; }
        acmd() { echo "acmd $1" >> "$T/calls"; }
        case_name() { echo t1; }; snaprow() { return 0; }; published() { echo "published $1" >> "$T/calls"; }
        zfs() {
            [ "$*" = "list -H -o name -t snapshot -r skzcut" ] || return 0
            case $list in
                two) printf 'skzcut@a\nskzcut@b\n' ;;
                fail) echo "pool busy" >&2; return 1 ;;
            esac
        }
        log() { :; }
        rig_error() { echo "rig error: $*"; exit 2; }
        eval "$(fn asettle)"
        asettle
        tr '\n' ';' < "$T/calls"; cat "$RDIR/cases.tsv"
        [ -z "$list" ] || echo " after: $(tr '\n' ';' < "$CDIR/snapshots-after.txt")"
    )
    rm -f "$T/calls"
}
is "asettle: dumps, settle, T published, the case's line" "$(settle)" \
    "adump record-before;acmd settle;published t1;adump record-after;$(printf 'k1\tplain\t-\t0\tt1')"
# The snapshots after the case are listed for the judge, and a list that
# fails is the rig's error (X12 in G1 of #163's review).
is "asettle: the snapshots after the case" "$(settle two)" \
    "adump record-before;acmd settle;published t1;adump record-after;$(printf 'k1\tplain\t-\t0\tt1')
 after: skzcut@a;skzcut@b;"
is "asettle: a list of the snapshots that fails" "$(settle fail)" \
    "rig error: zfs list of skzcut's snapshots after the case failed: pool busy"

# sweep: the publish that marks the directory, then the scenario's (T20).
sweep() {
    # shellcheck disable=SC2329
    (
        CDIR=$T/w; rm -rf "$CDIR"; mkdir -p "$CDIR"; POOL=skzcut; HOLD_TAG=skyzfs-publish
        acmd() { echo "acmd $*" >> "$T/calls"; }
        z() { shift; echo "$*" >> "$T/calls"; }
        zfs() { :; }
        eval "$(fn scen_sweep)"
        scen_sweep sweep --kill-at sweep:before:1
        tr '\n' ';' < "$T/calls"
    )
    rm -f "$T/calls"
}
is "sweep: the first publish, the stray hold, the scenario's publish" "$(sweep)" \
    "acmd first publish --limit-s 600;zfs snapshot skzcut@skz-sweep-w;zfs hold skyzfs-publish skzcut@skz-sweep-w;acmd publish publish --limit-s 600 --kill-at sweep:before:1;"

# both: the daemon's status as the rig's SIGKILL left it (T30, T31).
eval "$(fn scen_both)"
abg() { :; }; await_agent() { :; }; serve_again() { :; }
rm -f "$CDIR"/*
sleep 30 & SERVE_PID=$!; scen_both x
is "both: the daemon serving, killed by the rig" "$(cat "$CDIR/both-kill.tsv")" "$(printf 'killed_rc\t137')"
(exit 0) & SERVE_PID=$!; sleep 0.3; scen_both x
is "both: the daemon had ended 0" "$(cat "$CDIR/both-kill.tsv")" "$(printf 'killed_rc\t0')"
(exit 7) & SERVE_PID=$!; sleep 0.3; scen_both x
is "both: the daemon had ended 7" "$(cat "$CDIR/both-kill.tsv")" "$(printf 'killed_rc\t7')"

# #159's review: D7, D9, D10 and the shell plants that no test killed.
# Functions of cut-record.sh as it has them.
fnc() {
    awk -v h="$1() {" '!on && index($0, h) == 1 { on = 1; print; if ($0 ~ /}$/) exit; next }
        on { print; if ($0 == "}") exit }' "$HERE/cut-record.sh"
}
# z, the pool commands' limit, under lim and not timeout(1), which waits
# for a child that cannot be killed (G2 of #163's review).
is "z: under lim" "$(fnc z | grep -c '^ *lim "\$secs" "\$@" || rig_error')/$(fnc z | grep -c '^ *timeout ')" 1/0
for f in daemon_wrong cleanup serve_start end_daemon end; do
    is "$f is in cut-record.sh" "$([ -n "$(fnc "$f")" ] && echo yes)" yes
done
for f in akill_serve agent_daemon_wrong agent_quiet acase scen_restart scen_destroy scen_dhook scen_late vrun; do
    is "$f is in the script" "$([ -n "$(fn "$f")" ] && echo yes)" yes
done

# akill_serve: a daemon that had ended by itself before the rig's kill is
# a verdict with its status; one the kill ended is not (D10).
eval "$(fn akill_serve)"
akill() { # STATUS|serving
    rm -f "${CDIR:?}"/*
    if [ "$1" = serving ]; then sleep 30 & SERVE_PID=$!; else (exit "$1") & SERVE_PID=$!; sleep 0.3; fi
    akill_serve
    echo "${SERVE_PID:-none} $(cut -f1 "$CDIR/verdicts.tsv" 2>/dev/null): $(cut -f2 "$CDIR/verdicts.tsv" 2>/dev/null)"
}
SERVE_K=2
is "akill_serve: a serving daemon, killed" "$(akill serving)" "none : "
is "akill_serve: a daemon that had ended 0" "$(akill 0)" \
    "none daemon_serving: skyzfsd serve 2 had ended (status 0) before the rig's kill: serve died"
is "akill_serve: a daemon that had ended 9" "$(akill 9)" \
    "none daemon_serving: skyzfsd serve 2 had ended (status 9) before the rig's kill: serve died"

# serve_log: the first instance's log and the Kth's (U30).
is "serve_log: the first instance" "$(RDIR=/r serve_log 1)" /r/serve.log
is "serve_log: the third" "$(RDIR=/r serve_log 3)" /r/serve-3.log

# vrun: the volume's socket directory as the daemon names it (S21a).
touch "$T/vol"
is "vrun: RUN/v-<dev>-<ino> in hex" "$(eval "$(fn vrun)"; RUN=/run/x VOL=$T/vol vrun)" \
    "$(printf '/run/x/v-%x-%x' "$(stat -c %d "$T/vol")" "$(stat -c %i "$T/vol")")"

# case_name and point_reached: a line with no name after a named one,
# and a point of another side (S03, S05).
eval "$(fn case_name)"
printf '1\tintent\tafter\tt1\n2\tdone\tbefore\t\n' > "$CDIR/trace.tsv"
is "case_name: a line with an empty name does not clear T" "$(case_name)" t1
printf '1\tasked\tbefore\tt1\n' > "$CDIR/trace.tsv"
is "point_reached: the effect on the other side is not the point" "$(point_reached asked after && echo reached || echo not)" not
is "point_reached: the point" "$(point_reached asked before && echo reached)" reached

# published: a second name gone is a second line (T09).
gone2() {
    # shellcheck disable=SC2329
    (
        RDIR=$T/p2; CDIR=$RDIR/cases/gone; POOL=skzcut; rm -rf "${RDIR:?}"; mkdir -p "$CDIR"; : > "$RDIR/published-gone.tsv"
        zfs() { printf '%s\n' "$POOL@other"; }
        rig_error() { echo "rig error: $*"; exit 2; }
        published g1; published g2; tr '\n' ';' < "$RDIR/published-gone.tsv"
    )
}
is "published: two names gone, two lines" "$(gone2)" "$(printf 'gone\tg1;gone\tg2;')"

# asettle: snap/T absent at node B is a retry; the settle has the case's
# bound; the case's kill is in cases.tsv; the holds are read before they
# are let go (S15, S17, S22, S23).
settle2() { # SNAPROW_RC KILL
    # shellcheck disable=SC2329
    (
        RDIR=$T/s2; CDIR=$RDIR/cases/k2; rm -rf "${RDIR:?}"; mkdir -p "$CDIR"; : > "$RDIR/cases.tsv"
        ADIR=$RDIR/agent; HOLD_TAG=skyzfs-publish; SCEN=tooold; KILL=$2; CASE_AGE=(--age-max-s 8); POOL=skzcut
        echo 3 > "$CDIR/publish.rc"; echo 0 > "$CDIR/settle.rc"
        adump() { :; }
        acmd() { echo "acmd $*" >> "$T/calls"; [ "$1" != retry ] || echo "snap/n1 abc" > "$CDIR/retry.out"; }
        case_name() { echo t1; }; snaprow() { return "$SNAPROW_RC"; }; published() { echo "published $1" >> "$T/calls"; }
        # zfs as a command too: xargs runs it.
        mkdir -p "$T/bin"
        printf '#!/bin/bash\ncase "$1 ${2:-}" in\n"list -H") echo skzcut@t1 ;;\n"holds -H") printf "%%s\\t%%s\\t%%s\\n" "$3" skyzfs-publish Thu ;;\n"release skyzfs-publish") echo "release $3" >> "%s/calls" ;;\nesac\n' "$T" > "$T/bin/zfs"
        chmod +x "$T/bin/zfs"; PATH=$T/bin:$PATH
        unset -f zfs
        log() { :; }
        rig_error() { echo "rig error: $*"; exit 2; }
        eval "$(fn asettle)"
        SNAPROW_RC=$1 asettle
        tr '\n' ';' < "$T/calls"; echo; cut -f1 "$CDIR/holds.txt"; cat "$CDIR/holds-released.txt"; cat "$RDIR/cases.tsv"
    )
    rm -f "${T:?}/calls"
}
is "asettle: snap/T absent, a retry; its name published; the hold read, then let go; the kill in the line" "$(settle2 1 look:before:2)" \
    "acmd settle settle --limit-s 600 --age-max-s 8;acmd retry publish --limit-s 600;published n1;published n1;release skzcut@t1;
skzcut@t1
skzcut@t1
$(printf 'k2\ttooold\tlook:before:2\t3\tt1')"

# acase: recover after every scenario, then the settle, and no case under
# way after it (U13; the nit on agent_judged's case).
acase_t() {
    # shellcheck disable=SC2329
    (
        RDIR=$T/ac; rm -rf "${RDIR:?}"
        scen_x() { echo "scen_x $*" >> "$T/calls"; }
        recover() { echo recover >> "$T/calls"; }
        asettle() { echo "asettle $(basename "$CDIR")" >> "$T/calls"; }
        eval "$(fn acase)"
        acase c1 x kp:before:1 arg
        tr '\n' ';' < "$T/calls"; echo "CDIR=${CDIR:-none}"
    )
    rm -f "${T:?}/calls"
}
is "acase: the scenario, recover, the settle; then no case" "$(acase_t)" \
    "scen_x arg --trace-points $T/ac/cases/c1/trace.tsv --kill-at kp:before:1;recover;asettle c1;CDIR=none"

# destroy and gone: the release and the destroy bounded (lim), the
# release before the destroy; a failure is the case's error, with its log
# kept apart, and the case goes no further (D9, S18, U14, U15, U16); no
# asked:after with no kill is a verdict, with a kill none (the nit).
destroy_t() { # FAIL_AT KILL REACHED
    # shellcheck disable=SC2329
    (
        CDIR=$T/d; rm -rf "${CDIR:?}"; mkdir -p "$CDIR"; POOL=skzcut; HOLD_TAG=skyzfs-publish; KILL=$2
        freeze() { echo freeze >> "$T/calls"; }; thaw() { echo thaw >> "$T/calls"; }
        abg() { echo abg >> "$T/calls"; }; await_agent() { echo "await $*" >> "$T/calls"; }
        wait_point() { [ "$REACHED" = 1 ]; }; case_name() { echo t1; }
        mark() { echo "mark $1" >> "$T/calls"; }; frozen_until_withdrawn() { echo frozen >> "$T/calls"; }
        lim() { echo "lim $1 $2 $3" >> "$T/calls"; shift; [ "$2" != "$FAIL_AT" ] || { echo "busy" >&2; return 1; }; }
        log() { :; }
        eval "$(fn scen_destroy)"
        FAIL_AT=$1 REACHED=$3 scen_destroy x
        tr '\n' ';' < "$T/calls"; echo; cat "$CDIR/rig-error.txt" "$CDIR/verdicts.tsv" 2>/dev/null; find "$CDIR" -mindepth 1 -printf '%P\n' | sort | tr '\n' ' '
    )
    rm -f "${T:?}/calls"
}
is "destroy: release, destroy, both bounded" "$(destroy_t none '' 1)" \
    "freeze;abg;lim 60 zfs release;lim 60 zfs destroy;mark destroyed-d;frozen;thaw;await publish 700;
destroy.log "
is "destroy: a release that fails" "$(destroy_t release '' 1)" \
    "freeze;abg;lim 60 zfs release;
releasing and destroying skzcut@t1 failed: busy
destroy-failed.log rig-error.txt "
is "destroy: no asked with no kill is a verdict" "$(destroy_t none '' 0 | sed -n 2p | cut -f1)" asked
is "destroy: no asked with a kill is none" "$(destroy_t none withdraw:before:1 0)" "freeze;abg;thaw;await publish 700;"
gone_t() {
    # shellcheck disable=SC2329
    (
        CDIR=$T/g; rm -rf "${CDIR:?}"; mkdir -p "$CDIR"; POOL=skzcut
        acmd() { :; }; case_name() { echo t1; }; log() { :; }
        lim() { echo "lim $*" >> "$T/calls"; echo "dataset is busy" >&2; return 1; }
        eval "$(fn scen_gone)"
        scen_gone x
        tr '\n' ';' < "$T/calls"; cat "$CDIR/rig-error.txt"; find "$CDIR" -mindepth 1 -printf '%P\n' | sort | tr '\n' ' '
    )
    rm -f "${T:?}/calls"
}
is "gone: the destroy bounded; its failure the case's error, its log kept apart" "$(gone_t)" \
    "lim 60 zfs destroy skzcut@t1;destroying skzcut@t1 failed: dataset is busy
destroy-failed.log rig-error.txt "

# restart: the daemon killed with its status judged (akill_serve); no
# asked with no kill a verdict.
restart_t() { # REACHED KILL
    # shellcheck disable=SC2329
    (
        CDIR=$T/rs; rm -rf "${CDIR:?}"; mkdir -p "$CDIR"; KILL=$2
        freeze() { echo freeze >> "$T/calls"; }; thaw() { echo thaw >> "$T/calls"; }
        abg() { echo abg >> "$T/calls"; }; await_agent() { echo "await $*" >> "$T/calls"; }
        wait_point() { [ "$REACHED" = 1 ]; }; case_name() { echo t1; }; snaprow() { echo "snaprow $*" >> "$T/calls"; }
        akill_serve() { echo akill >> "$T/calls"; }; serve_again() { echo serve_again >> "$T/calls"; }; log() { :; }
        eval "$(fn scen_restart)"
        REACHED=$1 scen_restart x
        tr '\n' ';' < "$T/calls"; cut -f1 "$CDIR/verdicts.tsv" 2>/dev/null
    )
    rm -f "${T:?}/calls"
}
is "restart: killed at asked, the store thawed, served again" "$(restart_t 1 '')" \
    "freeze;abg;akill;thaw;snaprow t1 between.txt;serve_again;await publish 700;"
is "restart: no asked with no kill" "$(restart_t 0 '')" "freeze;abg;thaw;await publish 700;asked"
is "restart: no asked with a kill" "$(restart_t 0 count:before:1)" "freeze;abg;thaw;await publish 700;"

# dhook: a carry hook freezes the store before the agent starts; no asked
# is a verdict; a daemon whose end serve_end does not see is the case's
# error (S16, U18, U21).
dhook_t() { # HOOK SERVE_END_RC
    # shellcheck disable=SC2329
    (
        CDIR=$T/dh; RDIR=$T/dhr; rm -rf "${CDIR:?}" "${RDIR:?}"; mkdir -p "$CDIR" "$RDIR"; SERVE_K=3
        # The stand-in's daemon ends at once where the hook is armed.
        # shellcheck disable=SC2120
        reserve() { SERVE_K=4; echo "reserve $*" >> "$T/calls"; /bin/sleep 30 & SERVE_PID=$!; [ -n "${1:-}" ] || return 0; kill "$SERVE_PID"; /bin/sleep 0.2; }
        freeze() { echo freeze >> "$T/calls"; }; thaw() { echo thaw >> "$T/calls"; }
        sleep() { :; }
        abg() { echo abg >> "$T/calls"; /bin/sleep 30 & AGENT_PID=$!; }; await_agent() { echo "await $*" >> "$T/calls"; }
        wait_point() { return 1; }; serve_again() { echo serve_again >> "$T/calls"; }
        serve_end() { return "$SERVE_END_RC"; }
        log() { :; }
        echo "killed" > "$RDIR/serve-4.log"
        eval "$(fn scen_dhook)"
        SERVE_END_RC=$2 scen_dhook "$1"
        tr '\n' ';' < "$T/calls"; cut -f1 "$CDIR/verdicts.tsv" 2>/dev/null; cat "$CDIR/rig-error.txt" 2>/dev/null
        kill "$AGENT_PID" 2>/dev/null
    )
    rm -f "${T:?}/calls"
}
is "dhook: carry, the store frozen first; no asked a verdict" "$(dhook_t carry-put:1 0)" \
    "reserve --kill-at-upload carry-put:1;freeze;abg;thaw;serve_again;await publish 700;asked"
is "dhook: a daemon whose end is not seen is the case's error" "$(dhook_t put:1 1)" \
    "reserve --kill-at-upload put:1;abg;the daemon's pid went away and serve_end did not see it end"

# late: no asked is a verdict and the case goes no further; a row that
# does not land is one too (U19, U20).
late_t() { # REACHED [LANDED]
    # shellcheck disable=SC2329
    (
        CDIR=$T/lt; rm -rf "${CDIR:?}"; mkdir -p "$CDIR"
        freeze() { echo freeze >> "$T/calls"; }; thaw() { echo thaw >> "$T/calls"; }
        sleep() { :; }; kill() { echo "kill $1" >> "$T/calls"; }
        abg() { echo abg >> "$T/calls"; AGENT_PID=99999; }; await_agent() { echo "await $*" >> "$T/calls"; }
        wait_point() { [ "$REACHED" = 1 ]; }; case_name() { echo t1; }; snaprow() { [ "$LANDED" = 1 ]; }
        mark() { :; }; adump() { echo "adump $1" >> "$T/calls"; }; akill_serve() { echo akill >> "$T/calls"; }
        kill_serve() { echo kill_serve >> "$T/calls"; }; serve_again() { echo serve_again >> "$T/calls"; }
        log() { :; }
        eval "$(fn scen_late)"
        REACHED=$1 LANDED=${2:-0} scen_late x
        tr '\n' ';' < "$T/calls"; cut -f1 "$CDIR/verdicts.tsv" 2>/dev/null
    )
    rm -f "${T:?}/calls"
}
is "late: no asked, a verdict, nothing more" "$(late_t 0)" "freeze;abg;asked"
is "late: a row that does not land, a verdict, nothing more" "$(late_t 1)" "freeze;abg;kill -STOP;adump record-stopped;thaw;landed"
# Landed: the daemon is killed with its status judged, served again, and
# the agent let go (X04, X04b in G1 of #163's review).
is "late: landed, akill_serve, served again, the agent continued" "$(late_t 1 1)" \
    "freeze;abg;kill -STOP;adump record-stopped;thaw;akill;serve_again;kill -CONT;await publish 700;"

# reserve: a stop that hangs is a verdict, then killed (U11, U12), on a
# serve_end with its bound cut to a second.
eval "$(fnc serve_end | sed 's/^serve_end()/serve_end_real()/')"
hung() {
    # shellcheck disable=SC2329
    (
        serve_end() { serve_end_real 1; }
        serve_again() { echo serve_again >> "$T/calls"; }
        rig_error() { echo "rig error: $*" >> "$T/calls"; exit 2; }
        rm -f "${CDIR:?}"/* "${T:?}/calls"
        bash -c 'trap "" TERM; sleep 30' & SERVE_PID=$!; sleep 0.2
        reserve
        tr '\n' ';' < "$T/calls"; cut -f1 "$CDIR/verdicts.tsv"
        [ -z "$SERVE_PID" ] || kill "$SERVE_PID" 2>/dev/null
    )
    rm -f "${T:?}/calls"
}
is "reserve: a stop that hangs, a verdict, killed, served again" "$(hung)" "serve_again;daemon_stopped"

# rig_error: a hook's status other than 1 is 2; a hook's own rig_error
# does not call it again (V01, V02, V05).
is "rig_error: a hook that ends 3" "$(rig 3)" "2 hook: zfs failed; rig error;"
rig_again() {
    rm -f "${T:?}/calls"
    (
        OUT=$T/rig; mkdir -p "$OUT"; : > "$OUT/recordings.tsv"; NAME=adaemon
        eval "$(fnc rig_error)"
        hook() { echo "hook: $1" >> "$T/calls"; rig_error again; }
        ON_RIG_ERROR=hook
        rig_error first
    )
    echo "$? $(tr '\n' ';' < "$T/calls")"
    rm -f "${T:?}/calls"
}
is "rig_error: the hook's own rig_error ends it, once" "$(rig_again)" "2 hook: first;"

# daemon_wrong: the rig's error with no hook; with the agent's, a
# verdict in the case under way or the course's (D10).
eval "$(fn agent_daemon_wrong)"
dw() { # CASE|none [HOOK|-]
    (
        RDIR=$T/dw; rm -rf "${RDIR:?}"; mkdir -p "$RDIR"; CDIR=""; OUT=$RDIR; NAME=adaemon
        [ "$1" = none ] || { CDIR=$RDIR/cases/$1; mkdir -p "$CDIR"; }
        rig_error() { echo "rig error: $*"; exit 2; }
        eval "$(fnc daemon_wrong)"
        ON_DAEMON_WRONG=${2:-agent_daemon_wrong}
        [ "$ON_DAEMON_WRONG" != - ] || ON_DAEMON_WRONG=""
        daemon_wrong daemon_stopped "ended with 1"
        echo "went on ${CDIR:-none}"
        find "$RDIR/cases" -name verdicts.tsv -printf '%P ' 2>/dev/null; cat "$RDIR"/cases/*/verdicts.tsv 2>/dev/null
    )
}
is "daemon_wrong: no hook, the rig's error" "$(dw none -)" "rig error: ended with 1"
is "daemon_wrong: in a case, its verdict" "$(dw d1)" "went on $T/dw/cases/d1
d1/verdicts.tsv $(printf 'daemon_stopped\tended with 1')"
is "daemon_wrong: after the cases, the course's" "$(dw none)" "went on none
course/verdicts.tsv $(printf 'daemon_stopped\tended with 1')"

# serve_start: an instance that ends before it is ready, with its status:
# the hook's verdict, then the rig's error (D10).
printf '#!/bin/bash\necho "no lease" >&2\nexit 10\n' > "$T/skyzfsd-ends"; chmod +x "$T/skyzfsd-ends"
ss() { # HOOK
    (
        RDIR=$T/ss; rm -rf "${RDIR:?}"; mkdir -p "$RDIR"; VOL=$RDIR/vol; RUN=$RDIR/run; SKYZFSD=$T/skyzfsd-ends
        HOLD=0; UPLOAD=0; SERVE_ARGS=(); SERVE_PID=""
        log() { :; }
        rig_error() { echo "rig error: $*"; exit 2; }
        hook() { echo "verdict $1: $2"; }
        ON_DAEMON_WRONG=$1
        eval "$(fnc serve_end)"; eval "$(fnc serve_start)"
        serve_start 2
    )
}
is "serve_start: ended before ready, with no hook" "$(ss '')" "rig error: skyzfsd serve 2 ended (status 10) before it was ready: no lease"
is "serve_start: ended before ready, the hook's verdict first" "$(ss hook)" \
    "verdict daemon_ready: skyzfsd serve 2 ended (status 10) before it was ready: no lease
rig error: skyzfsd serve 2 ended (status 10) before it was ready: no lease"

# serve_start makes the ready file and the instance's log before the
# fork: the child's redirections come after it, and the loop reads both
# at once (run 45836590019: sed found no serve-7.log, and pipefail with
# errexit ended the course).
before_fork() { # FILE-WORD
    awk -v w="$1" '/^serve_start\(\) \{/ { on = 1 } on && $0 == "    : > " w { made = NR }
        on && /"\$SKYZFSD" serve --dir/ { print (made && made < NR) ? "made" : "not made"; exit }' "$HERE/cut-record.sh"
}
# shellcheck disable=SC2016 # the words as written in the script
is "serve_start: the ready file before the fork" "$(before_fork '"$VOL.ready"')" made
# shellcheck disable=SC2016
is "serve_start: the log before the fork" "$(before_fork '"$slog"')" made
# And with them made, a stale ready file is not read.
is "serve_start: a stale ready file emptied" "$(
    RDIR=$T/ss; rm -rf "${RDIR:?}"; mkdir -p "$RDIR"; VOL=$RDIR/vol; RUN=$RDIR/run; SKYZFSD=$T/skyzfsd-ends
    echo 'ready /dev/stale' > "$VOL.ready"
    HOLD=0; UPLOAD=0; SERVE_ARGS=(); SERVE_PID=""; ON_DAEMON_WRONG=""
    log() { :; }; rig_error() { exit 2; }
    eval "$(fnc serve_end)"; eval "$(fnc serve_start)"
    (serve_start 2) > /dev/null; grep -c stale "$VOL.ready")" 0

# end_daemon: a daemon that does not end 0 on SIGTERM; its log is the
# current instance's (D10).
printf '#!/bin/bash\n[ "$1" != status ] || echo "cut_state idle"\n' > "$T/skyzfsd-ok"; chmod +x "$T/skyzfsd-ok"
ed_t() { # HOOK [hang|gone|unreaped]
    (
        RDIR=$T/ed; rm -rf "${RDIR:?}"; mkdir -p "$RDIR"; VOL=$RDIR/vol; RUN=$RDIR/run; SKYZFSD=$T/skyzfsd-ok
        HOLD_PID=""; WATCH_PID=""; SERVE_LOG=$RDIR/serve-3.log; echo "lease kept" > "$SERVE_LOG"
        log() { :; }
        rig_error() { echo "rig error: $*"; exit 2; }
        hook() { echo "verdict $1: $2"; }
        ON_DAEMON_WRONG=$1
        eval "$(fnc daemon_wrong)"; eval "$(fnc end_daemon)"
        if [ "${2:-}" = hang ]; then
            # A stop that SIGTERM does not end, with serve_end's bounds
            # cut to a second.
            eval "$(fnc serve_end | sed 's/^serve_end()/serve_end_real()/')"
            serve_end() { serve_end_real 1; }
            bash -c 'trap "" TERM; while :; do /bin/sleep 0.1; done' > /dev/null 2>&1 & SERVE_PID=$!
            echo "$SERVE_PID" > "$T/ed.pid"
        elif [ "${2:-}" = unreaped ]; then
            # A stop that neither SIGTERM nor SIGKILL ends in time, with a
            # rig error that returns, to see what is left.
            serve_end() { return 1; }
            rig_error() { echo "rig error [${SERVE_PID:+set}]: $*"; }
            # daemon_wrong goes on to its hook after rig_error, which
            # the real one never returns from.
            daemon_wrong() { rig_error "$2"; }
            bash -c 'trap "" TERM; while :; do /bin/sleep 0.1; done' > /dev/null 2>&1 & SERVE_PID=$!
            echo "$SERVE_PID" > "$T/ed.pid"
        elif [ "${2:-}" = gone ]; then
            # Ended by itself, with 0, before the stop.
            eval "$(fnc serve_end)"
            ( exit 0 ) & SERVE_PID=$!
            while kill -0 "$SERVE_PID" 2>/dev/null; do /bin/sleep 0.05; done
        else
            eval "$(fnc serve_end)"
            bash -c 'trap "exit 1" TERM; while :; do /bin/sleep 0.1; done' & SERVE_PID=$!
        fi
        /bin/sleep 0.2
        end_daemon
        echo "went on, detached $([ -e "$RDIR/detach.log" ] && echo yes)"
        [ "${2:-}" != unreaped ] || echo "pid [$SERVE_PID]"
    )
    # A stand-in left running by a stop that did not kill it.
    if [ -s "$T/ed.pid" ]; then kill -9 "$(cat "$T/ed.pid")" 2>/dev/null; rm -f "$T/ed.pid"; fi
}
is "end_daemon: a stop that ends 1, with no hook" "$(ed_t '')" "rig error: skyzfsd serve ended with 1 on SIGTERM: lease kept"
is "end_daemon: a stop that ends 1, the hook's verdict, and on" "$(ed_t hook)" \
    "verdict daemon_stopped: skyzfsd serve ended with 1 on SIGTERM: lease kept
went on, detached yes"
# A stop that SIGTERM does not end: the hook's verdict, then SIGKILL, and
# the course goes on (Y09, Y10 in G1 of #163's review).
is "end_daemon: a stop that hangs, the hook's verdict, killed, and on" "$(ed_t hook hang)" \
    "verdict daemon_stopped: skyzfsd serve did not end 60 s after SIGTERM: lease kept
went on, detached yes"

# Unreaped after SIGKILL: the rig's error, and the pid let go (Q3 of
# #169's review).
# The pid is let go before the rig's error, which ends the recording
# (Q04 of #169's review): the stub, which returns, says whether it was.
is "end_daemon: unreaped after SIGKILL, its pid let go" "$(ed_t '' unreaped | grep -v '^went on')" \
    "rig error [set]: skyzfsd serve did not end 60 s after SIGTERM: lease kept
rig error []: skyzfsd serve did not end 10 s after SIGKILL
pid []"

# A daemon that had ended before the SIGTERM ended unasked, even with 0:
# the hook's verdict, and on; with no hook, the rig's error (G-b of
# #164's review).
is "end_daemon: a daemon ended before the stop, the hook's verdict, and on" "$(ed_t hook gone)" \
    "verdict daemon_stopped: skyzfsd serve had ended before SIGTERM (status 0): lease kept
went on, detached yes"
is "end_daemon: a daemon ended before the stop, with no hook" "$(ed_t '' gone)" \
    "rig error: skyzfsd serve had ended before SIGTERM (status 0): lease kept"

# cleanup: a command that failed under errexit in a course with a hook:
# the hook judges, once, and its 1 is the status (D10); with no hook or
# no failure, nothing.
cl() { # HOOK_RC|none fail|ok
    (
        OUT=$T/cl; rm -rf "${OUT:?}"; mkdir -p "$OUT"; : > "$OUT/recordings.tsv"; NAME=arare
        STRAY=""; HOLD_PID=""; WATCH_PID=""; WRITER=""; AGENT_PID=""; S3_IS_DOWN=""; SERVE_PID=""; LOWER_UP=""
        VLOOP=""; LLOOP=""; MLOOP=""; SLOOP=""; MH_SAVED=""; NOFLUSH=$T/none/x; POOL=skzcut
        # The export under lim, never timeout(1), which waits for a
        # child that cannot be killed (run 45828678468).
        timeout() { echo "timeout $*" >> "$T/calls"; }
        lim() { echo "lim $*" >> "$T/calls"; }
        dmsetup() { :; }; log() { :; }
        hook() { echo "hook: $1" >> "$T/calls"; return "$HOOK_RC"; }
        SERVER=${CL_SERVER:-}; VOL=${CL_VOL:-}; RUN=$T/run; SKYZFSD=skyzfsd
        eval "$(fnc cleanup)"
        trap cleanup EXIT
        set -e
        [ "$1" = none ] || ON_RIG_ERROR=hook
        HOOK_RC=$1
        [ "$2" != ok ] || ON_RIG_ERROR=""
        [ "$2" != fail ] || false
        exit 0
    )
    echo "$? $(tr '\n' ';' 2>/dev/null < "$T/calls")$(cut -f2,3 "$T/cl/recordings.tsv" | tr '\n\t' ';,')"
    rm -f "${T:?}/calls"
}
is "cleanup: errexit with a hook that finds a verdict" "$(cl 1 fail)" \
    "1 hook: a command failed (status 1); the job log names it;lim 120 zpool export -f skzcut;rig error,a command failed (status 1); the job log names it;"
is "cleanup: errexit with a hook that finds none" "$(cl 0 fail)" \
    "2 hook: a command failed (status 1); the job log names it;lim 120 zpool export -f skzcut;rig error,a command failed (status 1); the job log names it;"
is "cleanup: errexit with no hook" "$(cl none fail)" "1 lim 120 zpool export -f skzcut;"
is "cleanup: an end with no failure" "$(cl 1 ok)" "0 lim 120 zpool export -f skzcut;"
# A daemon that had ended by the cleanup: its volume's device deleted
# all the same, under lim; none where the volume is gone (#164's review).
mkdir -p "$T/clvol"
is "cleanup: the device deleted with no daemon serving" "$(CL_SERVER=daemon CL_VOL=$T/clvol cl none ok)" \
    "0 lim 120 zpool export -f skzcut;lim 60 skyzfsd detach --dir $T/clvol --run-dir $T/run;"
is "cleanup: no volume, no detach" "$(CL_SERVER=daemon CL_VOL=$T/clgone cl none ok)" "0 lim 120 zpool export -f skzcut;"
is "cleanup: not through the daemon, no detach" "$(CL_VOL=$T/clvol cl none ok)" "0 lim 120 zpool export -f skzcut;"

# end: the hooks cleared once the course is recorded, before its check
# (the nit on ON_RIG_ERROR).
is "end: the hooks cleared before the check" \
    "$(fnc end | grep -n 'ON_RIG_ERROR=""; ON_DAEMON_WRONG=""\|\$CHECK "\$NAME"' | cut -d: -f1 | tr '\n' ' ' | awk '{ print ($1 < $2) }')" 1

# agent_judged: the agent, the store, the writer and the pool put away
# before the check (D7); agent_quiet's steps, none of them fatal.
judged_order() {
    (
        OUT=$T/jo; RDIR=$T/jo; CDIR=""; NAME=arare; VDEV_MB=1; rm -rf "${OUT:?}"; mkdir -p "$OUT"
        agent_quiet() { echo quiet >> "$T/calls"; }
        chk() { echo check >> "$T/calls"; return 1; }
        CHECK=chk
        eval "$(fn agent_judged)"
        agent_judged "zfs failed"
        echo "$? $(tr '\n' ';' < "$T/calls") $(cat "$RDIR/rig-error.tsv")"
    )
    rm -f "${T:?}/calls"
}
is "agent_judged: quiet, then the check; no case under way named none" "$(judged_order)" "$(printf '1 quiet;check; none\tzfs failed')"
eval "$(fn agent_quiet)"
quiet_t() { # EXPORT_RC [serving|ended|none [SCEN [CASE [killed]]]]
    (
        case ${2:-serving} in
            serving) sleep 30 > /dev/null 2>&1 & SERVE_PID=$! ;;
            # Ended by itself with 3, not yet waited for.
            ended) ( exit 3 ) & SERVE_PID=$!
                   while kill -0 "$SERVE_PID" 2>/dev/null; do sleep 0.05; done ;;
            none) SERVE_PID="" ;;
        esac
        SCEN=${3:-}; SERVE_K=2
        local serve=$SERVE_PID
        RDIR=$T/q2; WORK=$T/q2w; rm -rf "${RDIR:?}" "${WORK:?}"; mkdir -p "$RDIR" "$WORK"; touch "$WORK/watch.pause"; POOL=skzcut; NAME=arare
        sleep 30 > /dev/null 2>&1 & AGENT_PID=$!; kill -STOP "$AGENT_PID"; S3_IS_DOWN=1; S3_UP="echo up >> $T/calls"
        local agent=$AGENT_PID
        # Its output away from the command substitution, which would
        # otherwise wait for a writer left running.
        bash -c 'for _ in $(seq 1 600); do [ ! -e "$1" ] || exit 0; sleep 0.1; done' _ "$WORK/writer.stop" > /dev/null 2>&1 & WRITER=$!
        session_end() { echo session_end >> "$T/calls"; }
        lim() { echo "lim $*" >> "$T/calls"; return "$EXPORT_RC"; }
        log() { echo "log $*" >> "$T/calls"; }
        CDIR=""
        if [ -n "${4:-}" ]; then CDIR=$RDIR/cases/$4; mkdir -p "$CDIR"; fi
        [ "${5:-}" != killed ] || printf 'killed_rc\t3\nserve\t1\n' > "$CDIR/kill.tsv"
        printf 'line 1\nended badly\n' > "$RDIR/serve-2.log"
        EXPORT_RC=$1 agent_quiet
        local rc=$?
        kill -0 "$agent" 2>/dev/null && { kill -9 "$agent"; AGENT_PID="$agent left"; }
        [ -z "$serve" ] || { kill -9 "$serve"; wait "$serve"; } 2>/dev/null || true
        echo "$rc ${AGENT_PID:-none} ${S3_IS_DOWN:-thawed} ${WRITER:-stopped} $([ -e "$WORK/watch.pause" ] && echo paused || echo watching) $(tr '\n' ';' < "$T/calls")$(cd "$RDIR" && for v in cases/*/verdicts.tsv; do [ ! -e "$v" ] || printf '|%s:%s' "$v" "$(tr '\t\n' ',;' < "$v")"; done)${SERVE_PID:+ pid kept}"
        touch "$WORK/writer.stop"
    )
    rm -f "${T:?}/calls"
}
is "agent_quiet: everything put away, the pool exported" "$(quiet_t 0)" \
    "0 none thawed stopped watching up;session_end;lim 120 zpool export skzcut;log arare: skzcut exported for the check after the rig's error; pid kept"
is "agent_quiet: a pool that does not export is said, not fatal" "$(quiet_t 1)" \
    "0 none thawed stopped watching up;session_end;lim 120 zpool export skzcut;log arare: skzcut did not export for the check: ; pid kept"
# With no daemon serving (the rig's error came while it was down), no
# export is tried: it would wait its limit on a device with no server
# (run 45828678468).
is "agent_quiet: no export with no daemon" "$(quiet_t 0 none)" \
    "0 none thawed stopped watching up;session_end;log arare: skzcut not exported for the check: no daemon serves its device;"
# A daemon that had ended by itself: a verdict with its status, in the
# case under way or the course's (G5 of #163's review), and no export;
# in a dhook case, said only.
is "agent_quiet: the daemon ended by itself, outside a case" "$(quiet_t 0 ended)" \
    "0 none thawed stopped watching up;session_end;log arare: case course: verdict daemon_serving: skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1;ended badly;log arare: skzcut not exported for the check: no daemon serves its device;|cases/course/verdicts.tsv:daemon_serving,skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1 ended badly;"
is "agent_quiet: the daemon ended by itself, in a case" "$(quiet_t 0 ended restart r1-k)" \
    "0 none thawed stopped watching up;session_end;log arare: case r1-k: verdict daemon_serving: skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1;ended badly;log arare: skzcut not exported for the check: no daemon serves its device;|cases/r1-k/verdicts.tsv:daemon_serving,skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1 ended badly;"
is "agent_quiet: the daemon ended in a dhook case, said only" "$(quiet_t 0 ended dhook h1)" \
    "0 none thawed stopped watching up;session_end;log arare: skyzfsd serve 2 had ended (status 3) in a dhook case, after the rig's own error;log arare: skzcut not exported for the check: no daemon serves its device;"
# After the hook's end is recorded, the instance served again has no
# hook: a verdict (G-a of #164's review).
is "agent_quiet: dhook's exemption only until the hook's end" "$(quiet_t 0 ended dhook h1 killed)" \
    "0 none thawed stopped watching up;session_end;log arare: case h1: verdict daemon_serving: skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1;ended badly;log arare: skzcut not exported for the check: no daemon serves its device;|cases/h1/verdicts.tsv:daemon_serving,skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1 ended badly;"
is "agent_quiet: dhook's exemption only in a case" "$(quiet_t 0 ended dhook)" \
    "0 none thawed stopped watching up;session_end;log arare: case course: verdict daemon_serving: skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1;ended badly;log arare: skzcut not exported for the check: no daemon serves its device;|cases/course/verdicts.tsv:daemon_serving,skyzfsd serve 2 had ended (status 3) with no kill of the rig's, seen after the rig's error: line 1 ended badly;"
is "agent_quiet: a serving daemon, no verdict" "$(quiet_t 0 serving restart r1-k)" \
    "0 none thawed stopped watching up;session_end;lim 120 zpool export skzcut;log arare: skzcut exported for the check after the rig's error; pid kept"
# Its waits are bounded: an agent and a writer that SIGKILL does not end
# (a kill stub here) do not hold it; seq is cut to one try (X25, X26 in
# G1 of #163's review).
quiet_hang() {
    # shellcheck disable=SC2329
    (
        RDIR=$T/qh; WORK=$T/qhw; rm -rf "${RDIR:?}" "${WORK:?}"; mkdir -p "$RDIR" "$WORK"
        POOL=skzcut; NAME=arare; SCEN=""; CDIR=""; S3_IS_DOWN=""; SERVE_PID=""
        sleep 20 > /dev/null 2>&1 & AGENT_PID=$!; local agent=$AGENT_PID
        sleep 20 > /dev/null 2>&1 & WRITER=$!; local writer=$WRITER
        kill() { [ "$1" = -9 ] || builtin kill "$@"; }
        # One try each, the bounds asked for kept (N17 of #164's review).
        seq() { echo "$*" >> "$T/qh.seq"; echo 1; }
        session_end() { :; }; log() { :; }; lim() { return 0; }
        local t0=$SECONDS took
        agent_quiet
        took=$((SECONDS - t0))
        builtin kill -9 "$agent" "$writer" 2>/dev/null; wait "$agent" "$writer" 2>/dev/null
        if [ "$took" -lt 8 ]; then echo "bounded ${AGENT_PID:-none} ${WRITER:-stopped}"; else echo "waited $took s"; fi
    )
}
rm -f "$T/qh.seq"
is "agent_quiet: an agent and a writer that do not end do not hold it" "$(quiet_hang)" "bounded none stopped"
# The bounds: 20 tries of 0.25 s for the agent, 120 of 0.5 s for the
# writer.
is "agent_quiet: its bounds" "$(tr '\n' ';' < "$T/qh.seq")" "1 20;1 120;"

# The run course (arun): its scenarios on a stand-in agent. The stand-in
# is Python: bash starts a command in the background with SIGINT
# ignored, and a bash stand-in could not trap it. FAKE_MODE: rounds
# (FAKE_TOOK's rounds, FAKE_GAP s apart, then 0 on a signal), end (exit
# 3 after them), killfirst (SIGKILL itself at its first start), twice
# (the second signal ends it 1; FAKE_LINGER s after the signal that
# ends it, in these three), bad (after them, waits for FAKE_SOCK
# to go, keeps the record it then finds, prints a failed round, exit 6).
# FAKE_TERM_LINE=1: a round line printed on the signal that ends it.
# FAKE_DIR/ready: the start's number, once its handlers are in.
cat > "$T/fake-agent" <<'EOF'
#!/usr/bin/env python3
import os, signal, sys, time
d, mode = os.environ['FAKE_DIR'], os.environ.get('FAKE_MODE', 'rounds')
took = [int(x) for x in os.environ.get('FAKE_TOOK', '3000 3000 3000').split()]
gap = float(os.environ.get('FAKE_GAP', '0.15'))
cnt = os.path.join(d, 'count')
n = int(open(cnt).read()) if os.path.exists(cnt) else 0
open(cnt, 'w').write(str(n + 1))
with open(os.path.join(d, 'argv'), 'a') as f:
    f.write(' '.join(sys.argv[1:]) + '\n')
# The handlers only note the signal; nap() records and ends. A handler
# that wrote and exited itself could run inside the other one (Python
# runs a pending handler between two steps of any code, a handler's
# too) and end the process before the outer one had written its signal.
got = []
def on(sig, _):
    got.append(sig)
def nap(t):
    end = time.monotonic() + t
    while True:
        if got and (mode != 'twice' or len(got) >= 2):
            with open(os.path.join(d, 'signals'), 'a') as f:
                f.write(''.join(signal.Signals(s).name + '\n' for s in list(got)))
            if os.environ.get('FAKE_TERM_LINE'):
                print('round 99 ok took_ms=1 late_ms=0 skipped=0 begun=r99 under_way=0', flush=True)
            time.sleep(float(os.environ.get('FAKE_LINGER', '0')))
            sys.exit(1 if mode == 'twice' else 0)
        if time.monotonic() >= end:
            return
        time.sleep(0.01)
signal.signal(signal.SIGTERM, on)
signal.signal(signal.SIGINT, on)
open(os.path.join(d, 'ready'), 'w').write(str(n + 1))
if mode == 'killfirst' and n == 0:
    os.kill(os.getpid(), signal.SIGKILL)
for k, t in enumerate(took, 1):
    print(f'round {k} ok took_ms={t} late_ms=0 skipped=0 begun=r{k} under_way=0', flush=True)
    print(f'snap/r{k} c', flush=True)
    nap(gap)
if mode == 'end':
    sys.exit(3)
if mode == 'bad':
    while os.path.exists(os.environ['FAKE_SOCK']):
        nap(0.05)
    with open(os.environ['FAKE_REC']) as f, open(os.path.join(d, 'seen'), 'w') as g:
        g.write(f.read())
    print(f'round {len(took) + 1} failed took_ms=1 late_ms=0 skipped=0 begun=- under_way=0', flush=True)
    sys.exit(6)
while True:
    nap(0.05)
EOF
chmod +x "$T/fake-agent"
for f in await_rounds round_left run_rounds_then_term rounds_then_term rt_rounds scen_run scen_runkill scen_runtwice scen_runheld scen_runbad other_remote rec_arun; do
    is "$f is in the script" "$([ -n "$(fn "$f")" ] && echo yes)" yes
done
is "RUN_EVERY is 10" "$(grep -c '^RUN_EVERY=10$' "$SCRIPT")" 1
# SCENARIO MODE TOOK [ARG] [GAP]: the scenario on the stand-in, the run
# directory left in $T/rc.
runt() {
    # shellcheck disable=SC2329
    (
        CDIR=$T/rc; ADIR=$CDIR/agent; VOL=$T/rvol; RUN=$T/rrun; DEV=/dev/null; POOL=skzcut; NAME=arun
        AGENT=$T/fake-agent
        rm -rf "${CDIR:?}" "${VOL:?}" "${RUN:?}"; mkdir -p "$ADIR" "$VOL" "$RUN/v"
        printf 'skyzfs-remote 1\nendpoint e\nbucket b\nvolume v\nid 01ARZ3NDEKTSV4RRFFQ69G5FA0\n' > "$VOL/remote"
        echo 'the record' > "$ADIR/record"; : > "$RUN/v/control"
        export FAKE_DIR=$CDIR FAKE_MODE=$2 FAKE_TOOK=$3 FAKE_GAP=${5:-0.15} FAKE_SOCK=$RUN/v/control FAKE_REC=$ADIR/record
        log() { :; }; vrun() { echo "$RUN/v"; }; case_name() { echo r1; }
        # The point is reached when this start of the stand-in has its
        # handlers in (Codex on #171: a fixed 0.3 s did not hold under
        # load, and a SIGTERM then killed it with the default action).
        wait_point() {
            local k r
            for k in $(seq 1 200); do
                r=$(cat "$CDIR/ready" 2>/dev/null)
                [ -n "$r" ] && [ "$r" = "$(cat "$CDIR/count" 2>/dev/null)" ] && return 0
                sleep 0.05
            done
            return 1
        }
        for f in verdict case_error acmd abg await_agent await_rounds round_left run_rounds_then_term rounds_then_term \
            rt_rounds other_remote \
            rewind_groups "scen_$1"; do
            eval "$(fn "$f")"
        done
        if [ -n "${RUNT_ACMD:-}" ]; then eval "acmd() { $RUNT_ACMD; }"; fi
        if [ -n "${RUNT_STUBS:-}" ]; then eval "$RUNT_STUBS"; fi
        RUN_EVERY=10 REWIND_BACK=8 REWIND_GROUPS=()
        "scen_$1" "${4:-}" --trace-points x
        echo "ADIR=${ADIR#"$T"/} VOL=${VOL#"$T"/}" > "$T/rc.vars"
    )
}
# LABEL: what the test reads of a run: its status, the rounds the rig
# saw come (numbered, in time order or not), the signals, whether the
# end came after the signal, and the verdicts.
seen() {
    local d=$T/rc l=$1
    printf 'rc=%s rounds=%s sig=%s ended=%s verdicts=%s' "$(cat "$d/$l.rc" 2>/dev/null)" \
        "$(if [ -e "$d/$l.rounds.tsv" ]; then
            cut -f1 "$d/$l.rounds.tsv" | tr '\n' ,
            awk -F '\t' 'NR > 1 && $2 < p { bad = 1 } { p = $2 } END { print bad ? " unordered" : " ordered" }' "$d/$l.rounds.tsv"
        else echo none; fi)" \
        "$(sort "$d/signals" 2>/dev/null | tr '\n' ,)" \
        "$(awk 'NR == FNR { t = $1; next } { print ($1 >= t ? "after" : "before") }' "$d/$l.term-at" "$d/$l.ended-at" 2>/dev/null)" \
        "$(cut -f1 "$d/verdicts.tsv" 2>/dev/null | tr '\n' ,)"
}
runt run rounds "3000 3000 3000"
is "run: three rounds seen, then SIGTERM, ended 0" "$(seen publish)" \
    "rc=0 rounds=1,2,3, ordered sig=SIGTERM, ended=after verdicts="
is "run: the run asked of the agent" "$(cat "$T/rc/argv")" \
    "run --volume $T/rvol --run $T/rrun --device /dev/null --pool skzcut --dir $T/rc/agent --every-s 10 --trace-points x"
FAKE_LINGER=0.6 runt run rounds "3000 3000 3000"
is "run: its end is when the agent ended, not when it was told" \
    "$(awk 'NR == FNR { t = $1; next } { print ($1 - t >= 0.5) ? "after its end" : $1 - t }' "$T/rc/publish.term-at" "$T/rc/publish.ended-at")" \
    "after its end"
runt run end "3000"
is "run: a run that ends before its rounds is a verdict, no signal" "$(seen publish)" \
    "rc=3 rounds=1, ordered sig= ended= verdicts=rounds,"
# Round 3 overran its tick (10.5 s of 10): the next began at once, and
# the signal waits for round 4, which left 7 s (Codex on #171).
runt run rounds "3000 3000 10500 3000"
is "run: no signal after a round that overran its tick; the next one's" "$(seen publish)" \
    "rc=0 rounds=1,2,3,4, ordered sig=SIGTERM, ended=after verdicts="
# Round 3 overran its tick, and the run ended 0.6 s after it, while the
# rig waited for round 4.
runt run end "3000 3000 10500" "" 0.6
is "run: a run that ended before a round with 3 s left is a verdict, no signal" \
    "$(seen publish) $(cut -f2 "$T/rc/verdicts.tsv" | sed 's/: .*//')" \
    "rc=3 rounds=1,2,3, ordered sig= ended= verdicts=rounds, the run ended after 3 round lines, before one with 3 s left to its next tick"
# A seventh round would leave 7 s, but the rig waits for three more
# rounds and no longer: after round 6, with the run alive, it is the
# rig's error (a run may overrun its tick), and the run is ended with a
# SIGTERM that no pin reads.
runt run end "3000 3000 10500 9000 8000 10500 3000" "" 0.6
is "run: the rig waits for three more rounds, not four; then its own error" \
    "$(seen publish) $([ -e "$T/rc/publish.term-at" ] && echo term-at) $(cat "$T/rc/rig-error.txt" 2>/dev/null)" \
    "rc=0 rounds=1,2,3,4,5,6, ordered sig=SIGTERM, ended= verdicts=  no round line with 3 s left to its next tick in 6 rounds at --every-s 10: no time between two rounds to signal the run in"
# A round line printed on the signal and the end at once: stamped
# after the end, so after the signal.
FAKE_TERM_LINE=1 runt run rounds "3000 3000 3000"
is "run: a round line just before the end is stamped, after the signal" \
    "$(seen publish) $(awk 'NR == FNR { t = $1; next } FNR == 4 { print ($2 >= t ? "after" : "before") }' "$T/rc/publish.term-at" "$T/rc/publish.rounds.tsv")" \
    "rc=0 rounds=1,2,3,4, ordered sig=SIGTERM, ended=after verdicts= after"
# The same where the line lands as the run's end is seen (the window
# between await_rounds' read and its look at the process): the stamp
# after the end has it.
RUNT_STUBS='await_agent() { wait "$AGENT_PID" 2>/dev/null; echo "round 4 ok took_ms=1 late_ms=0 skipped=0 begun=r4 under_way=0" >> "$CDIR/$1.out"; echo 0 > "$CDIR/$1.rc"; AGENT_PID=""; }' \
    runt run rounds "3000 3000 3000"
is "run: a round line seen only at the end is stamped" "$(seen publish)" \
    "rc=0 rounds=1,2,3,4, ordered sig=SIGTERM, ended=after verdicts="
FAKE_TERM_LINE=1 FAKE_LINGER=0.3 runt run rounds "3000 3000 3000"
is "run: a round line after the signal is stamped, after it" \
    "$(seen publish) $(awk 'NR == FNR { t = $1; next } FNR == 4 { print ($2 >= t ? "after" : "before") }' "$T/rc/publish.term-at" "$T/rc/publish.rounds.tsv")" \
    "rc=0 rounds=1,2,3,4, ordered sig=SIGTERM, ended=after verdicts= after"
# rounds_then_term (Z's second run, TG3 of #185's review): rounds that
# fill their tick, as while the store is down, still get their SIGTERM
# after the third line, and the end is read after it.
RUNT_STUBS='scen_rtt() { shift; abg publish run --every-s "$RUN_EVERY" "$@"; rounds_then_term publish 3; }' \
    runt rtt rounds "10500 10500 10500"
is "rounds_then_term: rounds that fill their tick, SIGTERM after the third, ended after it" "$(seen publish)" \
    "rc=0 rounds=1,2,3, ordered sig=SIGTERM, ended=after verdicts="
RUNT_STUBS='scen_rtt() { shift; abg publish run --every-s "$RUN_EVERY" "$@"; rounds_then_term publish 3; }' \
    runt rtt end "3000"
is "rounds_then_term: a run that ends before its rounds is a verdict" \
    "$(seen publish) $(cut -f2 "$T/rc/verdicts.tsv" | sed 's/: .*//')" \
    "rc=3 rounds=1, ordered sig= ended=after verdicts=rounds, the run printed 1 round lines, not 3"
# Its calls, in order: the first wait bounded at 120 s a round, the
# verdict when it fails, the SIGTERM, a bounded wait for the end, then
# the lines left.
is "rounds_then_term: its waits, bounded, and the signal" \
    "$(eval "$(fn rounds_then_term)"; CDIR=$T/rtt; mkdir -p "$CDIR"; : > "$CDIR/calls"; AGENT_PID=999999999
       await_rounds() { echo "await_rounds $*" >> "$CDIR/calls"; [ "$2" != 3 ]; }
       verdict() { echo "verdict $1" >> "$CDIR/calls"; }
       rt_rounds() { echo 2; }
       kill() { echo "kill $*" >> "$CDIR/calls"; }
       await_agent() { echo "await_agent $*" >> "$CDIR/calls"; }
       rounds_then_term x 3; tr '\n' ';' < "$CDIR/calls")" \
    "await_rounds x 3 360;verdict rounds;kill -TERM 999999999;await_agent x 60;await_rounds x 1000000 0;"
is "round_left: every less the last round's took and late" \
    "$(eval "$(fn round_left)"; CDIR=$T/rl RUN_EVERY=10; mkdir -p "$CDIR"
       printf 'round 1 ok took_ms=3000 late_ms=0 skipped=0 begun=a under_way=0\nsnap/a c\nround 2 ok took_ms=500 late_ms=1500 skipped=0 begun=b under_way=0 synced=0\n' > "$CDIR/x.out"
       : > "$CDIR/none.out"
       echo "$(round_left x) $(round_left none) $(round_left missing)")" "8000 0 0"
runt runkill killfirst "3000 3000"
is "runkill: the first run killed" "$(cat "$T/rc/publish.rc")" 137
is "runkill: a run started again, two rounds, SIGTERM" "$(seen run2)" \
    "rc=0 rounds=1,2, ordered sig=SIGTERM, ended=after verdicts="
is "runkill: the run started again has no hooks" "$(sed -n 2p "$T/rc/argv")" \
    "run --volume $T/rvol --run $T/rrun --device /dev/null --pool skzcut --dir $T/rc/agent --every-s 10"
runt runtwice twice "3000"
is "runtwice: two signals of two kinds; the second ends it 1" "$(seen publish)" \
    "rc=1 rounds=none sig=SIGINT,SIGTERM, ended=after verdicts="
RUNT_ACMD='echo "acmd $*" >> "$CDIR/calls"' runt runheld rounds "3000 3000 3000" "" 0.6
is "runheld: recover and settle beside the run" "$(tr '\n' ';' < "$T/rc/calls")" \
    "acmd held recover --name r1 --retry --limit-s 30;acmd held-settle settle --limit-s 30;"
is "runheld: the rounds before the refusals ended" "$(cat "$T/rc/held.rounds")" 1
is "runheld: then three rounds and SIGTERM" "$(seen publish)" \
    "rc=0 rounds=1,2,3, ordered sig=SIGTERM, ended=after verdicts="
is "other_remote: the id's last character changed" \
    "$(eval "$(fn other_remote)"; other_remote "$T/rvol/remote" | tr '\n' ';')" \
    "skyzfs-remote 1;endpoint e;bucket b;volume v;id 01ARZ3NDEKTSV4RRFFQ69G5FA1;"
is "other_remote: a last character but 0 becomes 0" \
    "$(eval "$(fn other_remote)"; printf 'skyzfs-remote 1\nid 01ARZ3NDEKTSV4RRFFQ69G5FAV\n' > "$T/rem"; other_remote "$T/rem" | tr '\n' ';')" \
    "skyzfs-remote 1;id 01ARZ3NDEKTSV4RRFFQ69G5FA0;"
# runbad: the rig acts after the first round with 3 s or more left to
# its tick (round 1 took 8 s of 10: 2 s left; round 2 took 3 s).
bad_seen() {
    printf '%s bad=%s seen=%s record=%s sock=%s' "$(seen publish)" "$(cat "$T/rc/bad.rounds" 2>/dev/null || echo none)" \
        "$(cat "$T/rc/seen" 2>/dev/null)" "$(cat "$T/rc/agent/record")" \
        "$([ -e "$T/rrun/v/control" ] && [ ! -e "$T/rrun/v/control.away" ] && echo back)"
}
runt runbad bad "8000 3000" corrupt 0.6
is "runbad corrupt: the record made corrupt after round 2, then put back" "$(bad_seen)" \
    "rc=6 rounds=1,2, ordered sig= ended= verdicts= bad=2 seen=not a record record=the record sock=back"
is "runbad corrupt: no other volume" "$(cat "$T/rc/bad.kind") $([ -e "$T/rc/other-vol" ] || echo none)" "corrupt none"
RUNT_ACMD='echo "acmd $* ${ADIR#"$T"/} ${VOL#"$T"/}" >> "$CDIR/calls"; echo "volume other" > "$ADIR/record"' \
    runt runbad bad "8000 3000" volume 0.6
is "runbad volume: another volume's record in its place" "$(bad_seen)" \
    "rc=6 rounds=1,2, ordered sig= ended= verdicts= bad=2 seen=volume other record=the record sock=back"
is "runbad volume: the agent's own publish for the other volume" "$(cat "$T/rc/calls")" \
    "acmd other publish --limit-s 30 rc/other rc/other-vol"
is "runbad volume: the other volume's remote" "$(tail -n 1 "$T/rc/other-vol/remote")" "id 01ARZ3NDEKTSV4RRFFQ69G5FA1"
is "runbad volume: the case's directories as they were" "$(cat "$T/rc.vars")" "ADIR=rc/agent VOL=rvol"
RUNT_ACMD='echo "acmd $*" >> "$CDIR/calls"; : > "$CDIR/$1.err"' runt runbad bad "8000 3000" volume 0.6
is "runbad volume: no record of the other volume is the rig's error, no run" \
    "$(cut -c1-34 "$T/rc/rig-error.txt"; [ -e "$T/rc/count" ] || echo none)" "no record of another volume: 
none"
runt runbad end "8000 8000 8000" corrupt 0.6
is "runbad: no round with 3 s left is a verdict; nothing changed" "$(bad_seen)" \
    "rc=3 rounds=1,2,3, ordered sig= ended= verdicts=rounds, bad=none seen= record=the record sock=back"
# runrewind: stand-ins for the pool, the store and the daemon. Each
# sync commits one group that wrote, above group 101, the newest before
# the case (RW_GROW=0: none).
RW_STUBS='
    MNT=$T/rmnt RDIR=$T/rc; mkdir -p "$MNT"
    call() { echo "$*" >> "$CDIR/calls"; }
    writer_off() { call writer_off; }
    writer_on() { call "writer_on after $(grep -c "^round " "$CDIR/publish.out" 2>/dev/null) rounds"; }
    freeze() { call freeze; }; thaw() { call thaw; }
    committed() { printf "100\n101\n"; }
    z() { call "z $*"; echo $(( $(cat "$CDIR/syncs" 2>/dev/null || echo 0) + 1 )) > "$CDIR/syncs"; }
    groups_written() { seq 95 $((101 + ${RW_GROW:-1} * $(cat "$CDIR/syncs" 2>/dev/null || echo 0))); }
    export_pool() { call export; }; import_pool() { call "import $*"; }
    pagent() { call "pagent $*"; echo "cuts group=110 opens=rewind"; }
'
RUNT_STUBS=$RW_STUBS runt runrewind rounds "14000 3000"
is "runrewind: frozen, nine syncs, exported, imported at the eighth group back, thawed" \
    "$(grep -v '^z ' "$T/rc/calls" | tr '\n' ';') $(grep -c '^z 60 zpool sync skzcut$' "$T/rc/calls")" \
    "writer_off;freeze;export;pagent ask cuts;import -T 103;thaw;pagent ask cuts;writer_on after 1 rounds; 9"
is "runrewind: the import's group and the cuts read" \
    "$(cat "$T/rc/rewind-txg" "$T/rc/rewind-top.txt" "$T/rc/rewind-cuts.txt" | tr '\n' ';')" \
    "103;cuts group=110 opens=rewind;cuts group=110 opens=rewind;"
is "runrewind: two rounds, then SIGTERM" "$(seen publish)" \
    "rc=0 rounds=1,2, ordered sig=SIGTERM, ended=after verdicts="
is "runrewind: the run asked of the agent" "$(cat "$T/rc/argv")" \
    "run --volume $T/rvol --run $T/rrun --device /dev/null --pool skzcut --dir $T/rc/agent --every-s 10 --trace-points x"
RW_GROW=0 RUNT_STUBS=$RW_STUBS runt runrewind rounds "3000 3000"
is "runrewind: too few groups is the rig's error; no import, no run, the writer back" \
    "$(cat "$T/rc/rig-error.txt"; grep -v '^z ' "$T/rc/calls" | tr '\n' ';'; [ -e "$T/rc/argv" ] || echo " no run")" \
    "0 groups committed in twelve syncs with the store frozen, not 9
writer_off;freeze;writer_on after  rounds; no run"
arun_cases() {
    (
        agent_begin() { :; }; agent_end() { :; }
        acase() { printf '%s|' "$*"; }
        eval "$(fn rec_arun)"
        rec_arun
    )
}
is "arun: its cases" "$(arun_cases)" \
    "R-run run|R-kill runkill intent:after:2|R-twice runtwice|R-held runheld|R-corrupt runbad  corrupt|R-volume runbad  volume|R-rewind runrewind|"

# The failure course (afail).
is "a zed that is neither on nor off" "$(refused CUT_AGENT=/bin/true CUT_S3_DOWN=x CUT_S3_UP=y CUT_AGENT_ZED=maybe)" \
    "64 CUT_AGENT_ZED is on or off, not maybe"
for f in astamp_now astamp afinish astop fail_now failed_end note_stat fcase frun fail_unknown reopen_ps fail_wait afail_zed afail_end rec_afail; do
    is "$f is in the script" "$([ -n "$(fn "$f")" ] && echo yes)" yes
done
# astamp: each line of the run's output and errors stamped once; 0 on a
# line that matches, 1 at the run's end (its time written), 2 at the
# limit.
stamps() {
    (
        CDIR=$T/as; rm -rf "$CDIR"; mkdir -p "$CDIR"
        eval "$(fn astamp_now)"; eval "$(fn astamp)"
        ( echo "round 1 a"; sleep 0.3; echo "lost x"; echo e1 >&2; sleep 0.3; printf 'round 2 b\nhalf' ) \
            > "$CDIR/p.out" 2> "$CDIR/p.err" &
        AGENT_PID=$!
        r1=0; astamp p 10 '^lost ' || r1=$?
        r2=0; astamp p 10 || r2=$?
        sleep 5 & AGENT_PID=$!
        r3=0; astamp q 1 || r3=$?
        kill "$AGENT_PID"
        echo "$r1 $r2 $r3 $(cut -f1 "$CDIR/p.out.tsv" | tr '\n' ,) $(cut -f1 "$CDIR/p.err.tsv" | tr '\n' ,)" \
            "$([ -s "$CDIR/p.ended-at" ] && echo ended)" \
            "$(awk -F '\t' 'NR > 1 && $2 < t { print "unordered" } { t = $2 }' "$CDIR/p.out.tsv")"
    )
}
is "astamp: stamps, a match, the end, the limit; a line with no newline not stamped" "$(stamps)" "0 1 2 1,2,3, 1, ended "
# A line that arrives between astamp's stamps and its match (here, as
# grep runs) is stamped before astamp returns.
stamplate() {
    (
        CDIR=$T/al; rm -rf "$CDIR"; mkdir -p "$CDIR"
        eval "$(fn astamp_now)"; eval "$(fn astamp)"
        echo "snap/x a" > "$CDIR/r.out"; : > "$CDIR/r.err"
        grep() { [ -e "$CDIR/came" ] || { echo "round 1 ok" >> "$CDIR/r.out"; touch "$CDIR/came"; }; command grep "$@"; }
        sleep 5 & AGENT_PID=$!
        r=0; astamp r 5 '^round 1 ' || r=$?
        kill "$AGENT_PID"
        echo "$r $(cut -f1 "$CDIR/r.out.tsv" | tr '\n' ,)"
    )
}
is "astamp: the line matched is stamped before the return" "$(stamplate)" "0 1,2,"
# The course's cases, in order, and a case's line.
is "afail: zed, the begin, U, W, the end" "$(
    afail_zed() { printf 'zed;'; }; agent_begin() { printf 'begin;'; }; fcase() { printf '%s;' "$*"; }
    afail_end() { printf 'end;'; }
    eval "$(fn rec_afail)"; rec_afail)" "zed;begin;U unknown;W wait;end;"
fcases() {
    (
        RDIR=$T/fc; rm -rf "$RDIR"; mkdir -p "$RDIR"
        log() { :; }
        fail_unknown() { echo "$*" > "$CDIR/args"; echo 12 > "$CDIR/publish.rc"; }
        eval "$(fn fcase)"
        fcase U unknown
        echo "$(cat "$RDIR/cases.tsv") [$(cat "$RDIR/cases/U/args")] [$CDIR] $([ -d "$RDIR/cases/U/agent" ] && echo agent)"
    )
}
is "fcase: the case's line, its trace, its own agent directory" "$(fcases)" \
    "$(printf 'U\tunknown\t-\t12\t-') [--trace-points $T/fc/cases/U/trace.tsv] [] agent"
# The failed daemon's end and the note.
fends() {
    (
        CDIR=$T/fe; rm -rf "$CDIR"; mkdir -p "$CDIR/run"; SERVE_K=2
        verdict() { echo "verdict $1" >> "$CDIR/v"; }
        serve_log() { echo /dev/null; }
        vrun() { echo "$CDIR/run"; }
        eval "$(fn failed_end)"; eval "$(fn note_stat)"
        bash -c 'exit 3' & FAILED_PID=$!
        failed_end
        note_stat before
        printf 'n' > "$CDIR/run/failed"
        note_stat after
        echo "$(cat "$CDIR/failed.rc") [$FAILED_PID] $(cut -f1,3 "$CDIR/note.tsv" | tr '\t\n' ' ;')" \
            "$(awk -F '\t' 'NR == 2 { print ($2 ~ /^[0-9]+\.[0-9]+$/) ? "mtime" : "no mtime" }' "$CDIR/note.tsv")"
    )
}
is "failed_end and note_stat" "$(fends)" "3 [] before -;after 1; mtime"
# A daemon that has not ended 60 s after the signal: a verdict, and
# `timeout` for its status.
fhang() {
    (
        CDIR=$T/fh; rm -rf "$CDIR"; mkdir -p "$CDIR"; SERVE_K=2
        verdict() { echo "verdict $1" >> "$CDIR/v"; }
        serve_log() { echo /dev/null; }
        seq() { echo 1; }
        sleep 30 & FAILED_PID=$!
        eval "$(fn failed_end)"
        failed_end
        kill "$FAILED_PID" 2>/dev/null
        echo "$(cat "$CDIR/failed.rc") $(cat "$CDIR/v")"
    )
}
is "failed_end: a daemon still running is a verdict" "$(fhang)" "timeout verdict daemon_failed"
# fail_now: SIGUSR1 to the daemon, the two clocks, and the daemon handed
# from SERVE_PID to FAILED_PID.
fnow() {
    (
        CDIR=$T/fn; rm -rf "$CDIR"; mkdir -p "$CDIR"; SERVE_K=1
        log() { :; }; rig_error() { echo "rig_error $*"; }
        sleep 30 & SERVE_PID=$!; pid=$SERVE_PID
        eval "$(fn fail_now)"
        DAEMON_GONE="" POOL_LOST=""
        fail_now
        st=0; wait "$pid" || st=$?
        echo "[$SERVE_PID] $([ "$FAILED_PID" = "$pid" ] && echo handed) $st" \
            "$(awk -F '\t' 'NF == 2 && $1 ~ /^[0-9]+\.[0-9]+$/ && $2 ~ /^[0-9]+$/ { print "clocks" }' "$CDIR/fail-at")" \
            "gone=$DAEMON_GONE lost=$POOL_LOST"
    )
}
is "fail_now: the signal, both clocks, SERVE_PID emptied, no daemon to stop and no pool to export from then on" \
    "$(fnow)" "[] handed $((128 + 10)) clocks gone=1 lost=1"
# afail_end: the flags as the cases left them; the watcher stopped as
# after any recording, its status kept (watcher_stop); zed's journal
# read before it, since a watcher's rig error ends the recording.
fend() { # WATCH_PID DAEMON_GONE POOL_LOST -> the calls and the flags
    (
        WRITER="" WATCH_PID=$1 S3_IS_DOWN="" DAEMON_GONE=$2 POOL_LOST=$3
        afail_zed_log() { printf 'zed;'; }; watcher_stop() { printf 'watcher_stop;'; }
        eval "$(fn afail_end)"
        afail_end
        echo "gone=$DAEMON_GONE lost=$POOL_LOST"
    )
}
is "afail_end: after a failure, zed's journal, the watcher stopped" "$(fend 123 1 1)" "zed;watcher_stop;gone=1 lost=1"
is "afail_end: after a W that ended before its failure, the daemon and the pool as U left them" "$(fend 123 "" "")" \
    "zed;watcher_stop;gone= lost="
is "afail_end: no watcher" "$(fend "" 1 1)" "zed;gone=1 lost=1"
# astop: the run killed after the rig's own error, its lines stamped,
# status `killed`, and no verdict (afinish would make one).
fstop() {
    (
        CDIR=$T/fs; rm -rf "$CDIR"; mkdir -p "$CDIR"
        printf 'round 1 x\n' > "$CDIR/publish.out"; : > "$CDIR/publish.err"
        eval "$(fn astamp_now)"; eval "$(fn astop)"
        sleep 30 & AGENT_PID=$!; pid=$AGENT_PID
        astop publish
        echo "$(cat "$CDIR/publish.rc") [$AGENT_PID] $(kill -0 "$pid" 2>/dev/null && echo alive || echo gone)" \
            "$(wc -l < "$CDIR/publish.out.tsv") $([ -e "$CDIR/verdicts.tsv" ] && echo verdict || echo no-verdict)"
    )
}
is "astop: killed, stamped, no verdict" "$(fstop)" "killed [] gone 1 no-verdict"
# U's steps with stand-ins, and its error where round 1 leaves too little
# time to export the pool before the next round.
fu() { # TOOK_MS -> the calls
    (
        CDIR=$T/fu; rm -rf "$CDIR"; mkdir -p "$CDIR"; SERVE_K=1; AGENT_SERVE=(--lease-ttl-s 300)
        VOL=$T/fuv RUN=$T/fur
        printf '#!/bin/sh\necho "$@" > %s/skz.args\nexit 4\n' "$CDIR" > "$T/skz"; chmod +x "$T/skz"; SKYZFSD=$T/skz
        c() { echo "$*" >> "$CDIR/calls"; }
        frun() { c frun "$*"; echo "round 1 ok took_ms=$took late_ms=0 skipped=0 begun=a under_way=0" > "$CDIR/publish.out"; }
        astamp() { c astamp "$*"; }
        afinish() { c afinish "$*"; }
        writer_off() { c writer_off; }; writer_on() { c writer_on; }
        export_pool() { c export; }
        udevadm() { :; }
        failed_end() { c failed_end; }; note_stat() { c note "$1"; }
        serve_start() { c serve_start "$*" "[${SERVE_ARGS[*]}]" "gone=$DAEMON_GONE"; }
        import_pool() { c import "lost=$POOL_LOST"; }
        fail_now() { c fail_now; DAEMON_GONE=1 POOL_LOST=1; }
        case_error() { c case_error "$*"; }
        verdict() { c verdict "$*"; }
        astop() { c astop "$*"; }
        eval "$(fn fail_unknown)"
        took=$1 DAEMON_GONE="" POOL_LOST=""
        fail_unknown --trace-points x
        tr '\n' ';' < "$CDIR/calls"; echo " rc=$(cat "$CDIR/refused.rc" 2>/dev/null) [$(cat "$CDIR/skz.args" 2>/dev/null)]" \
            "gone=$DAEMON_GONE lost=$POOL_LOST"
    )
}
is "U: round 1, the export, the failure, the refused start, round 3, the acknowledged start, the import, the end" "$(fu 9000)" \
    "frun publish --trace-points x;astamp publish 180 ^round 1 ;writer_off;export;fail_now;astamp publish 90 ^lost ;failed_end;note failed;note refused;astamp publish 150 ^round 3 ;serve_start 2 acknowledged [--lease-ttl-s 300] gone=1;import lost=1;note served;writer_on;afinish publish 150; rc=4 [serve --dir $T/fuv --run-dir $T/fur --lease-ttl-s 300] gone= lost="
is "U: round 1 with less than 20 s to its tick is the rig's error, the run stopped with no verdict" "$(fu 41000)" \
    "frun publish --trace-points x;astamp publish 180 ^round 1 ;case_error round 1 left 19000 ms to its tick, not 20 s or more: no time to export the pool between two rounds;astop publish; rc= [] gone= lost="
# W's steps with stand-ins; a run that ended before the failure is a
# verdict, and nothing fails the volume.
fw() { # ASTAMP_STATUS -> the calls
    (
        CDIR=$T/fw; rm -rf "$CDIR"; mkdir -p "$CDIR"; : > "$CDIR/publish.err"; POOL=nopool FAIL_AFTER=12
        c() { echo "$*" >> "$CDIR/calls"; }
        freeze() { c freeze; }
        frun() { c frun "$*"; }
        wait_point() { c wait_point "$*"; }
        astamp() { c astamp "$*"; return "$ST"; }
        afinish() { c afinish "$*"; }
        fail_now() { c fail_now; }; failed_end() { c failed_end; }; note_stat() { c note "$1"; }
        verdict() { c verdict "$1"; }
        lim() { c lim "$2 $3"; }
        reopen_ps() { sleep 0.3; c reopen_ps; }
        eval "$(fn fail_wait)"
        ST=$1 fail_wait --trace-points x
        tr '\n' ';' < "$CDIR/calls"
    )
}
# The listing runs in the background (here it takes 0.3 s) and is
# waited for before the daemon's end is read.
is "W: frozen, asked, 12 s, the failure, the end, the reopen listing, the note, run again" "$(fw 2)" \
    "freeze;frun publish --trace-points x;wait_point asked after 120;astamp publish 12;fail_now;afinish publish 90;reopen_ps;failed_end;note failed;frun again;afinish again 90;lim zpool status;lim bash -c;"
is "W: the reopen listing runs in the background beside the run's end, into reopen-ps.txt, and is waited for" \
    "$(fn fail_wait | grep -cE '^    reopen_ps > "\$CDIR/reopen-ps.txt" 2>&1 &$|^    ps_pid=\$!$|^    wait "\$ps_pid" 2>/dev/null \|\| true$')" 3
# reopen_ps with a stand-in /proc is not possible; its listing's form,
# from a run with no zpool process, a lost line already there and no
# wait.
is "reopen_ps: the header, then nothing where no zpool reopen runs" "$(
    CDIR=$T/rps; rm -rf "$CDIR"; mkdir -p "$CDIR"; echo 'lost pool=p' > "$CDIR/publish.out"
    REOPEN_PS_AFTER=0
    eval "$(fn reopen_ps)"; reopen_ps | sed -E 's/[0-9]+\.[0-9]+/T/g')" \
    "at	T	lost_seen	T"
is "W: a run that ended before the failure" "$(fw 1)" \
    "freeze;frun publish --trace-points x;wait_point asked after 120;astamp publish 12;verdict publish_waiting;afinish publish 1;"

# The retention course (aretain).
for f in rt_datasets rt_snaps rt_status rt_first rt_nth rt_rounds rcase rt_after ret_keep ret_stuck ret_retkill ret_backlog ret_storedown ret_aold ret_aperson aforget ret_forget rec_aretain await_point; do
    is "$f is in the script" "$([ -n "$(fn "$f")" ] && echo yes)" yes
done
is "aretain: the children, then its cases in order" "$(
    agent_begin() { printf 'begin|'; }; agent_end() { printf 'end|'; }; rt_datasets() { printf 'children|'; }
    rcase() { printf '%s|' "$*"; }
    eval "$(fn rec_aretain)"; rec_aretain)" \
    "begin|children|K keep|S stuck|X-retire retkill retire:after:1|X-retain retkill retain:before:1|X-destroy retkill destroy-member:after:1|B backlog|Z storedown|A-old aold|A-nothing aperson intent:after:1|A-members aperson taken:after:1|O forget|end|"
# rcase: its own directory, the status before, the scenario with the
# trace and the kill, recover, then rt_after; CDIR emptied.
rcases() { # KILL
    (
        RDIR=$T/rt; rm -rf "$RDIR"; mkdir -p "$RDIR/cases/X/old"
        rt_status() { echo "status $1 $SCEN" >> "$RDIR/calls"; }
        ret_scen() { echo "scen $* adir=${ADIR#"$RDIR"/} $([ -d "$ADIR" ] && echo fresh)" >> "$RDIR/calls"; }
        recover() { echo recover >> "$RDIR/calls"; }
        rt_after() { echo "after ${CDIR#"$RDIR"/} kill=$KILL" >> "$RDIR/calls"; }
        eval "$(fn rcase)"
        rcase X scen "$1"
        tr '\n' ';' < "$RDIR/calls"; echo "cdir=$CDIR old=$([ -e "$RDIR/cases/X/old" ] && echo kept || echo gone)"
    )
}
is "rcase: no kill" "$(rcases "")" \
    "status status-before scen;scen --trace-points $T/rt/cases/X/trace.tsv adir=cases/X/agent fresh;recover;after cases/X kill=;cdir= old=gone"
is "rcase: a kill" "$(rcases retire:after:1)" \
    "status status-before scen;scen --trace-points $T/rt/cases/X/trace.tsv --kill-at retire:after:1 adir=cases/X/agent fresh;recover;after cases/X kill=retire:after:1;cdir= old=gone"
# rt_after: the rig's hold let go, the names the runs named asked of node
# B, the agent's holds released, the case's line.
rtafter() { # RIG_HOLD
    (
        RDIR=$T/ra; CDIR=$RDIR/cases/K; rm -rf "$RDIR"; mkdir -p "$CDIR"; : > "$RDIR/cases.tsv"
        SCEN=keep KILL="" NAME=aretain POOL=skzcut HOLD_TAG=skyzfs-publish RIG_TAG=skz-rig RIG_HOLD=$1
        printf 'snap/t1 ab\nround 1 ok\nretired t0\nsnap/t2 cd\n' > "$CDIR/publish.out"
        printf 'abandoned t3 person\n' > "$CDIR/giveup.out"
        echo t4 > "$CDIR/names.txt"; echo 0 > "$CDIR/publish.rc"
        c() { echo "$*" >> "$RDIR/calls"; }
        adump() { c adump "$1"; }; rt_snaps() { c snaps "$1"; }; rt_status() { c status "$1"; }
        snaprow() { c snaprow "$1" "$2"; }
        log() { :; }; rig_error() { c rig_error "$*"; }
        # zfs as a program, for xargs.
        mkdir -p "$RDIR/bin"
        printf '#!/bin/bash\ncase $1 in\n  list) echo skzcut@t1; echo skzcut@t2 ;;\n  holds) shift; for s in "$@"; do [ "$s" != skzcut@t1 ] || printf "skzcut@t1\\tskyzfs-publish\\tx\\n"; [ "$s" != skzcut@t2 ] || printf "skzcut@t2\\tother\\tx\\n"; done ;;\n  *) echo "zfs $*" >> %s/calls ;;\nesac\n' "$RDIR" > "$RDIR/bin/zfs"
        chmod +x "$RDIR/bin/zfs"; PATH=$RDIR/bin:$PATH
        eval "$(fn rt_after)"
        rt_after
        tr '\n' ';' < "$RDIR/calls"; echo " hold=$RIG_HOLD [$(tr '\n' ' ' < "$CDIR/printed.txt")]" \
            "[$(cat "$CDIR/holds-released.txt")] [$(cat "$RDIR/cases.tsv")] [$(cat "$CDIR/recovered.txt" 2>/dev/null)]"
    )
}
is "rt_after: the rig's hold, the names, the agent's hold" "$(rtafter skzcut/c1@t1)" \
    "zfs release skz-rig skzcut/c1@t1;adump record-after;snaps snaps-after;status status-after;snaprow t1 row-t1.txt;snaprow t2 row-t2.txt;snaprow t3 row-t3.txt;snaprow t4 row-t4.txt;zfs release skyzfs-publish skzcut@t1; hold= [t1 t2 t3 t4 ] [skzcut@t1] [K	keep	-	0	-] [the rig's hold on skzcut/c1@t1 released]"
is "rt_after: no hold of the rig's" "$(rtafter "" | cut -d';' -f1)" "adump record-after"
# The scenarios with stand-ins: the calls in order.
rtscen() { # SCENARIO ROUND1/ROUND4 NAME [ARG...] -> the calls (a round's await: 0 came, 1 not); RS_CASE: the case
    (
        CDIR=$T/rs/${RS_CASE:-rs}; rm -rf "$T/rs"; mkdir -p "$CDIR"; : > "$CDIR/publish.err"
        POOL=skzcut RUN_EVERY=10 RIG_TAG=skz-rig RIG_HOLD=""
        scen=$1 ok=$2 name=$3; shift 3
        c() { echo "$*" >> "$CDIR/calls"; }
        abg() { local ns; c abg "$*"; read -ra ns <<< "$name"; [ -z "$name" ] || printf 'snap/%s ab\n' "${ns[@]}" > "$CDIR/$1.out"; }
        acmd() { c acmd "$*"; }
        await_rounds() { c await_rounds "$*"; if [ "$2" = 4 ]; then return "${ok#*/}"; fi; return "${ok%/*}"; }
        astamp() { c astamp "$*"; [ -z "${ASTAMP_OUT:-}" ] || printf '%b' "$ASTAMP_OUT" >> "$CDIR/publish.out"; return "${ASTAMP_RC:-0}"; }
        await_point() { c await_point "${1#"$CDIR"/}" "$(printf '%s' "$2" | tr '\t' '~')" "$3"; return "${POINT_RC:-0}"; }
        await_agent() { c await_agent "$*"; }
        run_rounds_then_term() { c rrtt "$*"; }; rounds_then_term() { c rtt "$*"; }
        rt_rounds() { c rt_rounds "$1"; echo 1; }
        case_name() { echo "$name"; }
        zfs() { c zfs "$*"; [ "$1" != get ] || echo "${RS_GUID-300}"; }
        adump() { c adump "$1"; [ "$1" != stopped-dump ] || printf '%b' "${RS_DUMP-}" > "$CDIR/$1.txt"; }
        rt_snaps() { c snaps "$1"; }; snaprow() { c snaprow "$*"; }
        nodeb() { c nodeb "$*"; return "${RS_NODEB_RC:-0}"; }; aforget() { c aforget "$*"; }
        freeze() { c freeze; }; thaw() { c thaw; }
        case_error() { c case_error "$*"; }; verdict() { c verdict "$1"; }; rig_error() { c rig_error "$*"; }
        eval "$(fn rt_first)"; eval "$(fn rt_nth)"; eval "$(fn "ret_$scen")"
        "ret_$scen" "$@"
        tr '\n' ';' < "$CDIR/calls"
        [ ! -e "$CDIR/others.tsv" ] || printf ' [%s]' "$(tr '\t\n' ' ;' < "$CDIR/others.tsv")"
        [ ! -e "$CDIR/names.txt" ] || printf ' names=%s' "$(cat "$CDIR/names.txt")"
        printf ' hold=%s' "$RIG_HOLD"
    )
}
is "K: keep 2, the two snapshots under t1 not the agent's, seven rounds" "$(rtscen keep 0/0 t1 --trace-points x)" \
    "abg publish run --every-s 10 --keep 2 --trace-points x;await_rounds publish 1 120;zfs get -Hp -o value guid skzcut/c2@t1;zfs create skzcut/late;zfs snapshot skzcut/late@t1;zfs destroy skzcut/c2@t1;zfs snapshot skzcut/c2@t1;zfs get -Hp -o value guid skzcut/late@t1;zfs get -Hp -o value guid skzcut/c2@t1;rt_rounds publish;rrtt publish 7; [late skzcut/late@t1 - 300;remade skzcut/c2@t1 300 300;] hold="
is "K: a GUID of c2@t1 that is not read is the rig's error" \
    "$(RS_GUID="" rtscen keep 0/0 t1 --trace-points x | cut -d';' -f1-4)" \
    "abg publish run --every-s 10 --keep 2 --trace-points x;await_rounds publish 1 120;zfs get -Hp -o value guid skzcut/c2@t1;rig_error zfs get guid of skzcut/c2@t1 gave '', not a number"
is "K: no name in round 1 is the rig's error, and nothing is made" "$(rtscen keep 0/0 "" --trace-points x)" \
    "abg publish run --every-s 10 --keep 2 --trace-points x;await_rounds publish 1 120;case_error round 1 published no name: ; hold="
is "K: no round 1" "$(rtscen keep 1/0 t1 --trace-points x)" \
    "abg publish run --every-s 10 --keep 2 --trace-points x;await_rounds publish 1 120;case_error round 1 published no name: ; hold="
is "S: the hold after round 1, the looks once round 4 is over and t2 retired, the release, seven rounds" \
    "$(rtscen stuck 0/0 s1 --trace-points x)" \
    "abg publish run --every-s 10 --keep 1 --trace-points x;await_rounds publish 1 120;zfs hold skz-rig skzcut/c1@s1;rt_rounds publish;await_rounds publish 4 240;astamp publish 120 ^retired ;adump stuck-dump;snaps stuck-snaps;snaprow s1 stuck-row.txt;zfs release skz-rig skzcut/c1@s1;rt_rounds publish;rrtt publish 7; hold="
is "S: the hold kept until the round of t2's retire has ended" \
    "$(ASTAMP_OUT='round 1 ok\nround 2 ok\nround 3 ok\nround 4 ok\nretired s2\n' rtscen stuck 0/0 s1 --trace-points x | cut -d';' -f6-9)" \
    "astamp publish 120 ^retired ;await_rounds publish 5 60;adump stuck-dump;snaps stuck-snaps"
is "S: a retire said in round 6 is waited out to round 6" \
    "$(ASTAMP_OUT='round 1 ok\nround 2 ok\nround 3 ok\nround 4 ok\nround 5 ok\nretired s2\n' rtscen stuck 0/0 s1 --trace-points x | cut -d';' -f6-8)" \
    "astamp publish 120 ^retired ;await_rounds publish 6 60;adump stuck-dump"
is "S: no retire of t2 within its bound: the looks and the release all the same (the check judges)" \
    "$(ASTAMP_RC=2 rtscen stuck 0/0 s1 --trace-points x)" \
    "abg publish run --every-s 10 --keep 1 --trace-points x;await_rounds publish 1 120;zfs hold skz-rig skzcut/c1@s1;rt_rounds publish;await_rounds publish 4 240;astamp publish 120 ^retired ;adump stuck-dump;snaps stuck-snaps;snaprow s1 stuck-row.txt;zfs release skz-rig skzcut/c1@s1;rt_rounds publish;rrtt publish 7; hold="
is "S: no round 4 is a verdict, the hold left to rt_after" "$(rtscen stuck 0/1 s1 --trace-points x)" \
    "abg publish run --every-s 10 --keep 1 --trace-points x;await_rounds publish 1 120;zfs hold skz-rig skzcut/c1@s1;rt_rounds publish;await_rounds publish 4 240;rt_rounds publish;verdict rounds; hold=skzcut/c1@s1"
is "X: killed, the snapshots, run2 two rounds" "$(rtscen retkill 0/0 "" --trace-points x --kill-at retire:after:1)" \
    "abg publish run --every-s 10 --keep 1 --trace-points x --kill-at retire:after:1;await_agent publish 120;snaps killed-snaps;abg run2 run --every-s 10 --keep 1;rrtt run2 2; hold="
is "Z: keep 60 four rounds, the store frozen, keep 1 three rounds, the store thawed, keep 1 three rounds" \
    "$(rtscen storedown 0/0 "" --trace-points x)" \
    "abg publish run --every-s 10 --keep 60 --trace-points x;rrtt publish 4;freeze;abg run2 run --every-s 10 --keep 1 --trace-points $T/rs/rs/run2.trace.tsv;rtt run2 3;thaw;abg run run --every-s 10 --keep 1;rrtt run 3; hold="
is "B: keep 60 ten rounds, then keep 1 three" "$(rtscen backlog 0/0 "" --trace-points x)" \
    "abg publish run --every-s 10 --keep 60 --trace-points x;rrtt publish 10;abg run2 run --every-s 10 --keep 1;rrtt run2 3; hold="
is "A-old: frozen, too old at 8 s, the thaw after round 1, the dump after the give-up, four rounds" "$(rtscen aold 0/0 "" --trace-points x)" \
    "freeze;abg publish run --every-s 10 --age-max-s 8 --abandoned-keep-s 5 --trace-points x;await_rounds publish 1 120;thaw;astamp publish 60 ^abandoned ;await_point trace.tsv ~abandon~after~ 60;adump given-up;rrtt publish 4; hold="
# The record is read after the agent's last save of the give-up, not at
# its line (run 47287916567); a point that never comes does not stop the
# course (the check judges the record).
is "A-old: no point after the save within its bound: the dump all the same" \
    "$(POINT_RC=1 rtscen aold 0/0 "" --trace-points x | cut -d';' -f6-8)" \
    "await_point trace.tsv ~abandon~after~ 60;adump given-up;rrtt publish 4"
# S4 and S5 of #226's next look: the wait's outcome is kept, and a wait
# that runs out does not end the course under errexit.
is "A-old: the wait's outcome is kept, 1 at the limit and 0 at the point" \
    "$(POINT_RC=1 rtscen aold 0/0 "" --trace-points x > /dev/null; cat "$T/rs/rs/given-up.wait")/$(rtscen aold 0/0 "" --trace-points x > /dev/null; cat "$T/rs/rs/given-up.wait")" "1/0"
is "A-old: a wait that runs out under errexit: the course goes on" \
    "$(set -e; POINT_RC=1 rtscen aold 0/0 "" --trace-points x | cut -d';' -f7-8)" "adump given-up;rrtt publish 4"
is "A-old: no round 1, no thaw (recover thaws)" "$(rtscen aold 1/0 "" --trace-points x)" \
    "freeze;abg publish run --every-s 10 --age-max-s 8 --abandoned-keep-s 5 --trace-points x;await_rounds publish 1 120;rrtt publish 4; hold="
is "A-nothing: killed, given up, the dump, the run three rounds, traced" \
    "$(RS_CASE=A-nothing rtscen aperson 0/0 n1 --trace-points x --kill-at intent:after:1)" \
    "acmd publish publish --limit-s 600 --trace-points x --kill-at intent:after:1;acmd giveup recover --name n1 --give-up --limit-s 120;adump given-up;abg run run --every-s 10 --abandoned-keep-s 5 --trace-points $T/rs/A-nothing/trace.tsv;rrtt run 3; names=n1 hold="
is "A-members: as A-nothing, with two rounds of a keep of 3600 s first, the pool and the record read after them" \
    "$(RS_CASE=A-members rtscen aperson 0/0 m1 --trace-points x --kill-at taken:after:1)" \
    "acmd publish publish --limit-s 600 --trace-points x --kill-at taken:after:1;acmd giveup recover --name m1 --give-up --limit-s 120;adump given-up;abg young run --every-s 10 --abandoned-keep-s 3600;rrtt young 2;snaps young-snaps;adump young-dump;abg run run --every-s 10 --abandoned-keep-s 5 --trace-points $T/rs/A-members/trace.tsv;rrtt run 3; names=m1 hold="
is "A-*: no name before the kill" "$(rtscen aperson 0/0 "" --trace-points x --kill-at intent:after:1)" \
    "acmd publish publish --limit-s 600 --trace-points x --kill-at intent:after:1;case_error no name in the trace before the kill; names=- hold="
O_DUMP='published o1 commit=ab group=1 members=4 at_ms=1 retire=other\npublished o6 commit=cd group=2 members=4 at_ms=2 retire=-\npublished o7 commit=ef group=3 members=4 at_ms=3 retire=-\n'
is "O: keep 60 two rounds, node B's move, run2 three rounds, the held run with a forget, the dump and the pool, two forgets refused, the person's destroy, the forget, run two rounds" \
    "$(RS_DUMP=$O_DUMP rtscen forget 0/0 "o1 o2" --trace-points x)" \
    "abg publish run --every-s 10 --keep 60 --trace-points x;rrtt publish 2;nodeb move-snap --snapshot o1 --to snap/o2;snaprow o1 row-moved.txt;abg run2 run --every-s 10 --keep 1;rrtt run2 3;abg held run --every-s 10 --keep 1;await_rounds held 1 120;aforget forget-held o1;rrtt held 2;adump stopped-dump;snaps person-snaps;aforget forget-absent skz-no-such-name;aforget forget-kept o7;zfs destroy -r skzcut@o1;aforget forget o1;adump forgotten-dump;abg run run --every-s 10 --keep 1;rrtt run 2; hold="
is "O: one name published is the rig's error, and nothing is moved" "$(rtscen forget 0/0 o1 --trace-points x)" \
    "abg publish run --every-s 10 --keep 60 --trace-points x;rrtt publish 2;case_error the first run published fewer than two names: ; hold="
is "O: a move that fails is the rig's error" "$(RS_NODEB_RC=2 RS_DUMP=$O_DUMP rtscen forget 0/0 "o1 o2" | cut -d';' -f3-4)" \
    "nodeb move-snap --snapshot o1 --to snap/o2;rig_error node B move-snap o1 to snap/o2 failed: "
is "O: a ref absent at the move is a verdict, and the case stops" \
    "$(RS_NODEB_RC=3 RS_DUMP=$O_DUMP rtscen forget 0/0 "o1 o2" | cut -d';' -f3-)" \
    "nodeb move-snap --snapshot o1 --to snap/o2;verdict moved; hold="
is "O: no round of the held run: a verdict, no forget while held, the rest as before" \
    "$(RS_DUMP=$O_DUMP rtscen forget 1/0 "o1 o2" | cut -d';' -f7-12)" \
    "abg held run --every-s 10 --keep 1;await_rounds held 1 120;verdict rounds;rrtt held 2;adump stopped-dump;snaps person-snaps"
is "O: no name kept: no forget of one" "$(RS_DUMP='' rtscen forget 0/0 "o1 o2" | cut -d';' -f13-15)" \
    "aforget forget-absent skz-no-such-name;zfs destroy -r skzcut@o1;aforget forget o1"
is "O: the kept name written for the check" "$(RS_DUMP=$O_DUMP rtscen forget 0/0 "o1 o2" >/dev/null; cat "$T/rs/rs/kept-name.txt")" "o7"
is "rt_nth: the second name, none past the last" "$(CDIR=$T/nth; mkdir -p "$CDIR"; printf 'snap/a x\nround 1 ok\nsnap/b y\nretired a\n' > "$CDIR/p.out"; eval "$(fn rt_nth)"; echo "$(rt_nth p 2)|$(rt_nth p 3)|$(rt_nth p 1)")" "b||a"
# aforget: forget's --name and --dir alone, as a person types it; its
# output and status kept.
eval "$(fn aforget)"
printf '#!/bin/bash\necho "$*"\necho "held" >&2\nexit 8\n' > "$T/agent8"
chmod +x "$T/agent8"
AGENT=$T/agent8 ADIR=$T/ad aforget forget-held o1
is "aforget: the options, the output, the status" \
    "$(cat "$CDIR/forget-held.out") | $(cat "$CDIR/forget-held.err") | $(cat "$CDIR/forget-held.rc")" \
    "forget --name o1 --dir $T/ad | held | 8"

# await_point itself: a line that comes, and one that never does.
(
    eval "$(fn await_point)"
    pf=$T/point.tsv; : > "$pf"
    ( sleep 0.3; printf '1\tabandon\tbefore\tn\n2\tabandon\tafter\tn\n' >> "$pf" ) &
    rc=0; await_point "$pf" $'\tabandon\tafter\t' 5 || rc=$?
    wait
    rc2=0; await_point "$pf" $'\tretire\tafter\t' 1 || rc2=$?
    echo "$rc $rc2" > "$T/point.rc"
)
is "await_point: 0 once the line is there, 1 at its limit" "$(cat "$T/point.rc")" "0 1"

[ "$fails" = 0 ] && echo "all passed"
exit $((fails > 0))
