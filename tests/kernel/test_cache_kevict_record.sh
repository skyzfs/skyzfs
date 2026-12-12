#!/bin/bash
# Tests of the course ckevict (cache-kevict-record.sh): the chunks read
# from each hook's line, the hooks offered as the daemon's help says them,
# the seed's initialize between its create and its files, the course's
# order (the record before the first kill, a stop before each round, the
# pool before the control, the control last with its plant), a round's
# kill and restart against fakes, an armed serve killed before it is
# ready, and the wiring into cut-record.sh, cache_check.py and the cache
# rig's workflow. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_kevict_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-kevict-record.sh
CUT=$HERE/cut-record.sh
CLI=$HERE/../../bins/skyzfsd/src/cli.rs
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT
# The course's file sourced as cut-record.sh does, with its names set.
load() {
    RECS=""; UPLOAD=1; WORK=$T/w; KEVICT_NAMED="ckevict"; NAME=ckevict
    # shellcheck source=tests/lib/lim.sh
    . "$HERE/../lib/lim.sh"
    # shellcheck source=tests/kernel/cache-kevict-record.sh
    . "$SCRIPT"
    eval "$(sed -n '/^cache_verdict() {$/,/^}$/p' "$HERE/cache-record.sh")"
    eval "$(sed -n '/^serve_end() {$/,/^}$/p' "$CUT")"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
}
mkdir -p "$T/w"

# The chunks each hook's line names, in the daemon's words (evict.rs).
(
    load; mkdir -p "$T/n"
    printf 'x\nskyzfsd: test hook --kill-at-evict: killed mark:1: eviction 1 cleared the marks of chunks [12, 13, 140] in memory, before the map'"'"'s pages are written\n' > "$T/n/mark"
    printf 'skyzfsd: test hook --kill-at-evict: killed punch:1: eviction 1 punched chunk 77\n' > "$T/n/punch"
    printf 'skyzfsd: test hook --kill-at-evict: killed page:1: eviction 1 wrote the map'"'"'s pages, before the map'"'"'s sync\n' > "$T/n/page"
    : > "$T/n/none"
    for p in mark punch page none; do printf '%s|' "$(kev_named "$T/n/$p")"; done > "$T/n/got"
)
is "mark names its batch, punch its chunk, page none, no line none" "$(cat "$T/n/got")" "12 13 140|77|||"
is "the rig reads the hook's lines as the daemon writes them" \
    "$(grep -c 'cleared the marks of chunks {chunks:?} in memory' "$HERE/../../crates/skyzfs-local/src/inplace/evict.rs")$(grep -c '"eviction {e} punched chunk {chunk}"' "$HERE/../../crates/skyzfs-local/src/inplace/evict.rs")$(grep -c 'killed("--kill-at-evict", reached)' "$HERE/../../bins/skyzfsd/src/kill.rs")" 111

# The hooks offered, against the help the daemon's source prints.
mkdir -p "$T/h/k"
sed -n '/^pub const HOOKS_USAGE: &str = "/,/";$/p' "$CLI" > "$T/h/usage"
for v in full nokill noplant nonoevict; do
    {
        echo "usage: skyzfsd create ..."
        case $v in
            full) cat "$T/h/usage" ;;
            nokill) grep -v -- '--kill-at-evict' "$T/h/usage" ;;
            noplant) sed 's/|punch-first\]/]/' "$T/h/usage" ;;
            nonoevict) sed 's/|no-evict|/|/' "$T/h/usage" ;;
        esac
    } > "$T/h/help-$v"
    printf '#!/bin/sh\ncat %s\n' "$T/h/help-$v" > "$T/h/skyzfsd-$v"; chmod +x "$T/h/skyzfsd-$v"
    ( load; CDIR=$T/h/k; SKYZFSD=$T/h/skyzfsd-$v; kev_hooks_known; echo "$? $(cat "$CDIR/hooks.txt")" ) > "$T/h/got-$v"
done
is "the source's help offers both hooks" "$(cat "$T/h/got-full")" "0 ok"
is "a help with no --kill-at-evict: the course waits" "$(cat "$T/h/got-nokill")" "1 missing --kill-at-evict"
is "a help with no punch-first: the course waits" "$(cat "$T/h/got-noplant")" "1 missing --plant punch-first"
is "a help with no no-evict (the control's restart): the course waits" "$(cat "$T/h/got-nonoevict")" "1 missing --plant no-evict"
is "the source's help has the plant and the kill points" \
    "$(grep -c 'punch-first' "$T/h/usage")$(grep -c 'kill-at-evict mark:N|page:N|sync:N|punch:N' "$T/h/usage")" 11

# The seed: the pool's free blocks initialized after its create and
# before its files.
(
    load; : > "$T/seed"
    create_pool() { echo "create $*" >> "$T/seed"; }
    z() { shift; echo "$*" >> "$T/seed"; }
    cache_seed() { create_pool -o x; echo load >> "$T/seed"; }
    POOL=skzcut
    kev_seed
)
is "the seed: create, then zpool initialize -w, then its files" "$(tr '\n' '|' < "$T/seed")" "create -o x|zpool initialize -w skzcut|load|"

# The course's order, against fakes of its steps.
(
    load; CDIR=""; RDIR=$T/c; mkdir -p "$T/c"; VDEV_MB=4; ZFS_PARAMS=$T/c; UNDER_PARAM=dirty; echo 16777216 > "$T/c/dirty"
    : > "$T/c/order"
    kev_hooks_known() { echo ok > "$CDIR/hooks.txt"; }
    kev_seed() { echo seed >> "$T/c/order"; }
    zfs_tune() { echo "tune $2" >> "$T/c/order"; }
    kev_volume() { echo volume >> "$T/c/order"; }
    kev_write() { echo write >> "$T/c/order"; }
    kev_read() { echo "read $*" >> "$T/c/order"; }
    kev_status() { echo "status $1" >> "$T/c/order"; }
    cache_stop() { echo "stop $1" >> "$T/c/order"; }
    kev_round() { echo "round $*" >> "$T/c/order"; KEV_K=$((KEV_K + 2)); }
    kev_pool() { echo pool >> "$T/c/order"; }
    kev_course
)
is "the course: seed, D lowered, the volume, its files, the record, then each point after a stop, the pool, a stop, the control" \
    "$(tr '\n' '|' < "$T/c/order")" \
    "seed|tune 16777216|volume|write|read record|status record|stop 1|round mark mark|stop 3|round page page|stop 5|round sync sync|stop 7|round punch punch|pool|stop 9|round ctl punch punch-first|"
(
    load; RDIR=$T/c2; mkdir -p "$T/c2"; VDEV_MB=4; : > "$T/c2/order"
    SKYZFSD=$T/h/skyzfsd-noplant
    kev_seed() { echo seed >> "$T/c2/order"; }
    kev_course
)
is "a daemon without the hooks: the course records it and runs nothing" "$(cat "$T/c2/order")$(cat "$T/c2/k/hooks.txt")" "missing --plant punch-first"

# A round, against a fake daemon: the armed serve is killed by its hook
# while the trigger reads, and the restart serves; the files the check reads.
mkdir -p "$T/r/k" "$T/r/bin"
# The plants' line as the daemon's source says it (serve.rs), not the
# check's constant (#255's review, B1).
PLANTED=$(sed -n 's/.*"\(skyzfsd: test hook --plant {name}: planted[^"\\]*\)\\n".*/\1/p' "$HERE/../../bins/skyzfsd/src/serve.rs" | head -n 1)
is "the daemon's source says a plant's line" "$(grep -c ', the store breaks this rule on purpose$' <<< "$PLANTED")" 1
cat > "$T/r/bin/skyzfsd" <<EOF
#!/bin/bash
case "\$1" in
    status) echo "state serving"; echo "cache_evicted 2" ;;
    serve)
        if [[ " \$* " == *" --kill-at-evict punch:1 "* ]]; then
            echo "skyzfsd: serving device 0 (taken over)" >&2
            [[ " \$* " != *" --plant punch-first "* ]] || echo "${PLANTED/\{name\}/punch-first}" >&2
            echo "skyzfsd: test hook --kill-at-evict: killed punch:1: eviction 1 punched chunk 7" >&2
            kill -9 \$\$
        fi
        echo "skyzfsd: serving device 0 (taken over)" >&2
        sleep 30 ;;
esac
EOF
chmod +x "$T/r/bin/skyzfsd"
(
    load; RDIR=$T/r; CDIR=$T/r/k; VOL=$T/r/vol; RUN=$T/r/run; DEV=/dev/null; SKYZFSD=$T/r/bin/skyzfsd; KEV_K=4
    : > "$CDIR/rounds.tsv"; : > "$RDIR/instances.tsv"
    serve_start() { echo "start $1 ${SERVE_ARGS[*]}" >> "$T/r/calls"; echo "state serving" > "$RDIR/status-start-$1.txt"; SERVE_LOG=$RDIR/serve-$1.log; : > "$SERVE_LOG"; }
    kev_read() { echo "read $*" >> "$T/r/calls"; echo 0 > "$CDIR/$1.rc"; }
    status_until() { echo "until $*" >> "$T/r/calls"; echo "cache_evicted 1" > "$RDIR/$1"; }
    kev_round ctl punch punch-first
    echo "$KEV_K" > "$T/r/k-after"
)
is "the armed serve killed by its hook before ready: early, status 137, the plant's and the hook's lines kept" \
    "$(cut -f1,2 "$T/r/k/ctl-kill.tsv" | tr '\t' ' ')|$(grep -c 'planted' "$T/r/k/ctl-armed.log")$(grep -c 'killed punch:1' "$T/r/k/ctl-armed.log")" \
    "137 early|11"
is "the control's restart under no-evict; its status before the named read kept" \
    "$(grep -c '^cache_evicted 2$' "$T/r/k/ctl-prenamed.txt")" 1
is "the restart with no hook (no-evict for the control), then the named chunk first, the whole device, the eviction awaited" \
    "$(tr '\n' '|' < "$T/r/calls")" "start 6 --plant no-evict|read ctl-named 7|read ctl-read|until ctl-after.txt cache_evicted 1 $(cd "$HERE" && (load; echo "$KEV_EVICT_S"))|"
is "the round recorded with its point and plant; no trigger after an early end; KEV_K counts both serves" \
    "$(cat "$T/r/k/rounds.tsv" | tr '\t' ' ')|$(cat "$T/r/k/ctl-trigger.rc")|$(cat "$T/r/k-after")|$([ -e "$T/r/k/ctl-after.txt" ] && echo after)" \
    "ctl punch punch-first|none|6|after"

# An armed serve that ends before ready with no line of its hook: a
# verdict of the round, and the rig's error.
cat > "$T/r/bin/skyzfsd-dies" <<'EOF'
#!/bin/sh
echo "skyzfsd: no such volume" >&2
exit 1
EOF
chmod +x "$T/r/bin/skyzfsd-dies"
(
    load; RDIR=$T/r2; CDIR=$T/r2/k; mkdir -p "$CDIR"; : > "$CDIR/verdicts.tsv"; VOL=$T/r2/vol; RUN=$T/r2/run
    SKYZFSD=$T/r/bin/skyzfsd-dies; KEV_ROUND=sync
    kev_serve_armed 3 --kill-at-evict sync:1
) 2> /dev/null
is "an armed serve that dies with no hook's line: the round's daemon_ready verdict, and the rig's error" \
    "$(cut -f1 "$T/r2/k/verdicts.tsv")|$(grep -c 'with no line of its hook' "$T/rig-error.txt")" "sync_daemon_ready|1"

is "only the control's restart is under no-evict, and it is set before the restart" \
    "$(body_of kev_round | grep -nE '^    (\[ -z "\$plant" \] \|\| SERVE_ARGS=\("\$KEV_PLANT_OPT" "\$KEV_RESTART_PLANT"\)|serve_start "\$KEV_K")$' | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "[ serve_start "

# The clock: bash's, not date(1).
is "the times come from EPOCHREALTIME, never a command date" \
    "$(grep -c '^kev_now() { local t=\${EPOCHREALTIME/\[^0-9\]/}; echo \$((10#\$t / 1000)); }$' "$SCRIPT")$(grep -v '^ *#' "$SCRIPT" | grep -cE '(^|[^a-z_])date( |\)|$)')" 10
(
    load; a=$(kev_now); t=${EPOCHREALTIME/[^0-9]/}
    echo $(( a - 10#$t / 1000 <= 0 && 10#$t / 1000 - a <= 100 ))
) > "$T/now"
is "kev_now is the epoch in ms" "$(cat "$T/now")" 1
# The reads are the check's reader, by O_DIRECT; the trigger GNU dd's.
is "every read goes through the check's reader, with no --no-direct" \
    "$(body_of kev_read | grep -c 'cache_kevict_check.py" --read "\$DEV"')$(grep -c -- '--no-direct' "$SCRIPT")" 10
is "the trigger is \$DD with iflag=direct" "$(body_of kev_trigger | grep -c '"\$DD" if="\$DEV" of=/dev/null iflag=direct')" 1
is "the pool is imported read-only" "$(body_of kev_pool | grep -c 'zpool import -d "\$DEV" -o cachefile=none -o readonly=on')" 1

# Wiring.
is "cut-record.sh knows the course by name, with the uploads, not in ALL" \
    "$(grep -c '^KEVICT_NAMED="ckevict"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$KEVICT_NAMED[ \"]' "$CUT")$(grep -cE '^ALL=.*ckevict' "$CUT")" 110
is "cut-record.sh sources the course" "$(grep -c '^\. "\$HERE/cache-kevict-record.sh"$' "$CUT")" 1
is "cache_check.py hands it to its check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c; print(c.KEVICT_COURSES)' "$HERE")" \
    "('ckevict',)"
is "the workflow runs both tests" \
    "$(grep -c 'python3 tests/kernel/test_cache_kevict_check.py -v' "$WF")$(grep -c 'bash tests/kernel/test_cache_kevict_record.sh' "$WF")" 11
is "the workflow names it by name and not in its default list" \
    "$(grep -c 'by name cfull cfullb cfullu.*ckevict' "$WF")$(grep 'RECORDINGS:-' "$WF" | grep -c ckevict)" 10

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
