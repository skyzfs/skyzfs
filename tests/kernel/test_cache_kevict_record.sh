#!/bin/bash
# Tests of the course ckevict (cache-kevict-record.sh): the chunks read
# from each hook's line, the hooks offered as the daemon's help says them,
# the seed's initialize between its create and its files and its fill at
# the export, the course's order (the record before the first kill, a
# stop before each round, the pool before the control, the control last
# with its plant), a round's steps against fakes (the fill, the store
# down, the nudge, the record, the store back, the kill, the restart, the
# reads, the restart's nudge), an armed serve killed with the store down,
# an armed serve killed before it is ready, and the wiring into
# cut-record.sh, cache_check.py and the cache rig's workflow. No kernel,
# no daemon.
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
# before its files; at its export the zero chunks filled, and the pool
# imported and exported again; both put back after the seed.
(
    load; : > "$T/seed"
    create_pool() { echo "create $*" >> "$T/seed"; }
    export_pool() { echo export >> "$T/seed"; }
    import_pool() { echo import >> "$T/seed"; }
    kev_fill() { echo fill >> "$T/seed"; }
    z() { shift; echo "$*" >> "$T/seed"; }
    cache_seed() { create_pool -o x; echo load >> "$T/seed"; export_pool; echo end_row >> "$T/seed"; }
    POOL=skzcut
    kev_seed
    echo "after" >> "$T/seed"
    create_pool -o y; export_pool
)
is "the seed: create, zpool initialize -w, its files, the export, the fill, an import and an export; both put back" \
    "$(tr '\n' '|' < "$T/seed")" \
    "create -o x|zpool initialize -w skzcut|load|export|fill|import|export|end_row|after|create -o y|export|"
# The fill, against a file: the check's filler, by O_DIRECT, its status
# kept, and a fill that does not end 0 is the rig's error.
(
    load; CDIR=$T/f; mkdir -p "$CDIR"; DEV=$T/f/dev; head -c $((3 << 20)) /dev/zero > "$DEV"; KEV_FILL_S=60
    eval "$(sed -n '/^kev_fill() {$/,/^}$/p' "$SCRIPT" | sed 's/--fill-zeros "\$DEV"/--fill-zeros "$DEV" --no-direct/')"
    kev_fill
    echo "$(cat "$CDIR/seed-fill.rc") $(tr '\n' ' ' < "$CDIR/seed-fill.tsv")"
    DEV=$T/f/none
    kev_fill
) > "$T/f-got" 2> /dev/null
is "the seed's fill: the chunk with no label filled, its status kept; a fill that fails is the rig's error" \
    "$(head -n 1 "$T/f-got")|$(grep -c "filling the seed's zero chunks ended 1" "$T/rig-error.txt")" "0 F	1 end	3145728	ok |1"
is "the fill goes through the check's filler, with no --no-direct" \
    "$(body_of kev_fill | grep -c 'cache_kevict_check.py" --fill-zeros "\$DEV"')" 1

# The course's order, against fakes of its steps.
(
    load; CDIR=""; RDIR=$T/c; mkdir -p "$T/c"; VDEV_MB=4; ZFS_PARAMS=$T/c; UNDER_PARAM=dirty; echo 16777216 > "$T/c/dirty"
    : > "$T/c/order"
    kev_hooks_known() { echo ok > "$CDIR/hooks.txt"; }
    kev_seed() { echo seed >> "$T/c/order"; }
    cache_start_plant() { echo "start-plant $1" >> "$T/c/order"; }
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
is "the course: the start check's plant asked of the help, seed, D lowered, the volume, its files, the record, then each point after a stop, the pool, a stop, the control" \
    "$(tr '\n' '|' < "$T/c/order")" \
    "start-plant start-plant.txt|seed|tune 16777216|volume|write|read record|status record|stop 1|round mark mark|stop 3|round page page|stop 5|round sync sync|stop 7|round punch punch|pool|stop 9|round ctl punch punch-first|"
(
    load; RDIR=$T/c2; mkdir -p "$T/c2"; VDEV_MB=4; : > "$T/c2/order"
    SKYZFSD=$T/h/skyzfsd-noplant
    kev_seed() { echo seed >> "$T/c2/order"; }
    kev_course
)
is "a daemon without the hooks: the course records it and runs nothing" "$(cat "$T/c2/order")$(cat "$T/c2/k/hooks.txt")" "missing --plant punch-first"

# A round, against a fake daemon: the armed serve is killed by its hook
# before it is ready (the control's early end), and the restart serves;
# the files the check reads.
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
# The fakes a round's later steps call: each says itself in CALLS.
fakes() {
    serve_start() { echo "start $1 ${SERVE_ARGS[*]}" >> "$CALLS"; echo "state serving" > "$RDIR/status-start-$1.txt"; SERVE_LOG=$RDIR/serve-$1.log; : > "$SERVE_LOG"; }
    kev_read() { echo "read $*" >> "$CALLS"; echo 0 > "$CDIR/$1.rc"; }
    kev_status() { echo "status $1" >> "$CALLS"; }
    kev_nudge() { echo "nudge $1" >> "$CALLS"; }
    cache_stop() { echo "stop $1" >> "$CALLS"; }
    under_store() { echo "store $1" >> "$CALLS"; [ "$1" != up ] || touch "$T/store-up"; [ "$1" != down ] || touch "$T/store-down"; }
    drain() { echo "drain $*" >> "$CALLS"; : > "$RDIR/$1"; }
    status_until() { echo "until $*" >> "$CALLS"; echo "cache_evicted 1" > "$RDIR/$1"; }
    ustatus() { echo "ustatus $1" >> "$CALLS"; echo "cache_evicted 0" > "$RDIR/$1"; }
}
(
    load; fakes; RDIR=$T/r; CDIR=$T/r/k; VOL=$T/r/vol; RUN=$T/r/run; DEV=/dev/null; SKYZFSD=$T/r/bin/skyzfsd; KEV_K=4
    CALLS=$T/r/calls; : > "$CDIR/rounds.tsv"; : > "$RDIR/instances.tsv"
    kev_round ctl punch punch-first
    echo "$KEV_K" > "$T/r/k-after"
)
is "the armed serve killed by its hook before ready: early, status 137, the plant's and the hook's lines kept" \
    "$(cut -f1,2 "$T/r/k/ctl-kill.tsv" | tr '\t' ' ')|$(grep -c 'planted' "$T/r/k/ctl-armed.log")$(grep -c 'killed punch:1' "$T/r/k/ctl-armed.log")" \
    "137 early|11"
is "the control's restart under no-evict; its status before the named read kept" \
    "$(grep -c '^cache_evicted 2$' "$T/r/k/ctl-prenamed.txt")" 1
is "an early end: no fill, no record; the restart with no hook (no-evict for the control), the named chunk first, the whole device, no nudge, the status once" \
    "$(tr '\n' '|' < "$T/r/calls")" "start 6 --plant no-evict|read ctl-named 7|read ctl-read|ustatus ctl-after.txt|"
is "the round recorded with its point and plant; KEV_K counts both serves; the after status kept" \
    "$(cat "$T/r/k/rounds.tsv" | tr '\t' ' ')|$(cat "$T/r/k-after")|$([ -e "$T/r/k/ctl-after.txt" ] && echo after)" \
    "ctl punch punch-first|6|after"

# A whole round, against a fake armed serve that its hook kills once the
# store is back (as the uploader's check would let the pass begin).
mkdir -p "$T/w2/k"
(
    load; fakes; RDIR=$T/w2; CDIR=$T/w2/k; VOL=$T/w2/vol; RUN=$T/w2/run; DEV=/dev/null; SKYZFSD=$T/r/bin/skyzfsd; KEV_K=2
    CALLS=$T/w2/calls; : > "$CDIR/rounds.tsv"; : > "$CDIR/verdicts.tsv"; rm -f "$T/store-up" "$T/store-down"
    kev_serve_armed() {
        echo "armed $1 ${*:2}" >> "$CALLS"
        SERVE_LOG=$RDIR/serve-$1.log; : > "$SERVE_LOG"
        ( trap '' TERM; for _ in $(seq 1 200); do [ -e "$T/store-up" ] && break; sleep 0.05; done
          echo "skyzfsd: test hook --kill-at-evict: killed mark:1: eviction 1 cleared the marks of chunks [5, 9] in memory, before the map's pages are written" >> "$SERVE_LOG"
          kill -9 "$BASHPID" ) &
        SERVE_PID=$!; KEV_READY=yes
    }
    kev_round mark mark
    echo "$KEV_K" > "$T/w2/k-after"
)
is "a round: armed with the lease, the fill, the store down, the nudge, the record and its status, the store back, the kill, the restart under no-evict, the named chunks, the whole device, its status, then a serve with no plant, a nudge, the drain, the eviction awaited" \
    "$(tr '\n' '|' < "$T/w2/calls")" \
    "armed 3 --lease-ttl-s 900 --kill-at-evict mark:1|read mark-fill|status mark-fill|store down|nudge mark|read mark-record|status mark-record|store up|start 4 --plant no-evict|read mark-named 5 9|read mark-read|ustatus mark-after.txt|stop 4|start 5 |nudge mark-r|drain mark-drain.txt idle 1|until mark-evict.txt cache_evicted 1 120|"
is "the kill by the hook after the store came back: status 137, how hook; KEV_K counts three serves; the after, drain and evict statuses and both logs kept" \
    "$(cut -f1,2 "$T/w2/k/mark-kill.tsv" | tr '\t' ' ')|$(cat "$T/w2/k-after")|$(n=0; for x in after.txt drain.txt evict.txt restart.log evict.log; do [ -e "$T/w2/k/mark-$x" ] && n=$((n + 1)); done; echo "$n")" "137 hook|5|5"

# The armed serve's args (#267): a point's round under the start check's
# plant where offered, before its lease and hook; the control's under its
# own plant alone (a serve takes one --plant until #267 makes it
# repeatable).
for sp in "--plant no-start-check" ""; do
    for r in "sync sync" "ctl punch punch-first"; do
        got=$( (load; fakes; RDIR=$T/a; CDIR=$T/a/k; mkdir -p "$CDIR"; : > "$CDIR/rounds.tsv"; KEV_K=0
               read -r -a START_PLANT <<< "$sp"
               kev_serve_armed() { echo "armed ${*:2}"; exit 0; }
               read -r -a rr <<< "$r"; kev_round "${rr[@]}") )
        if [ "${r%% *}" = ctl ]; then want="armed --plant punch-first --lease-ttl-s 900 --kill-at-evict punch:1"
        else want="armed ${sp:+$sp }--lease-ttl-s 900 --kill-at-evict sync:1"; fi
        is "the armed serve of ${r%% *}, the start plant '${sp:-not offered}'" "$got" "$want"
    done
done

# An armed serve whose hook is never reached: its status taken before the
# rig kills it (P_reached's premise, the review of d3caf91, N1).
mkdir -p "$T/w4/k"
(
    load; fakes; RDIR=$T/w4; CDIR=$T/w4/k; VOL=$T/w4/vol; RUN=$T/w4/run; DEV=/dev/null; SKYZFSD=$T/r/bin/skyzfsd; KEV_K=2
    CALLS=$T/w4/calls; : > "$CDIR/rounds.tsv"; : > "$CDIR/verdicts.tsv"; KEV_KILL_S=1
    kev_serve_armed() { SERVE_LOG=$RDIR/serve-$1.log; : > "$SERVE_LOG"; sleep 30 & SERVE_PID=$!; KEV_READY=yes; }
    kev_round sync sync
) 2> /dev/null
is "an armed serve the rig must kill: its status first, then the kill; how rig" \
    "$(sed -n '/^store up$/,/^start /p' "$T/w4/calls" | tr '\n' '|')$(cut -f2 "$T/w4/k/sync-kill.tsv")" "store up|status sync-rig|start 4 --plant no-evict|rig"

# An armed serve whose hook fires while the store is down: the round's
# verdict armed_alive, and the rig's error.
mkdir -p "$T/w3/k"
(
    load; fakes; RDIR=$T/w3; CDIR=$T/w3/k; VOL=$T/w3/vol; RUN=$T/w3/run; DEV=/dev/null; SKYZFSD=$T/r/bin/skyzfsd; KEV_K=2
    CALLS=$T/w3/calls; : > "$CDIR/rounds.tsv"; : > "$CDIR/verdicts.tsv"; rm -f "$T/store-up" "$T/store-down"
    kev_serve_armed() {
        SERVE_LOG=$RDIR/serve-$1.log; : > "$SERVE_LOG"
        ( for _ in $(seq 1 200); do [ -e "$T/store-down" ] && break; sleep 0.05; done
          echo "skyzfsd: test hook --kill-at-evict: killed page:1: eviction 1 wrote the map's pages" >> "$SERVE_LOG"
          kill -9 "$BASHPID" ) &
        SERVE_PID=$!; KEV_READY=yes
    }
    under_store() { echo "store $1" >> "$CALLS"; [ "$1" != down ] || { touch "$T/store-down"; sleep 1; }; }
    kev_round page page
) 2> /dev/null
is "a hook that fires with the store down: the round's armed_alive verdict, and the rig's error" \
    "$(cut -f1 "$T/w3/k/verdicts.tsv")|$(grep -c 'before object storage came back' "$T/rig-error.txt")" "page_armed_alive|1"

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

is "every restart is under no-evict, set before it serves; the serve after it has no plant" \
    "$(body_of kev_round | grep -E '^ +(SERVE_ARGS=.*|serve_start "\$KEV_K")$' | sed 's/^ *//' | tr '\n' '|')" \
    'SERVE_ARGS=("$KEV_PLANT_OPT" "$KEV_RESTART_PLANT")|serve_start "$KEV_K"|SERVE_ARGS=()|serve_start "$KEV_K"|'

# The clock: bash's, not date(1).
is "the times come from EPOCHREALTIME, never a command date" \
    "$(grep -c '^kev_now() { local t=\${EPOCHREALTIME/\[^0-9\]/}; echo \$((10#\$t / 1000)); }$' "$SCRIPT")$(grep -v '^ *#' "$SCRIPT" | grep -cE '(^|[^a-z_])date( |\)|$)')" 10
(
    load; a=$(kev_now); t=${EPOCHREALTIME/[^0-9]/}
    echo $(( a - 10#$t / 1000 <= 0 && 10#$t / 1000 - a <= 100 ))
) > "$T/now"
is "kev_now is the epoch in ms" "$(cat "$T/now")" 1
# The reads are the check's reader, by O_DIRECT.
is "every read goes through the check's reader, with no --no-direct" \
    "$(body_of kev_read | grep -c 'cache_kevict_check.py" --read "\$DEV"')$(grep -c -- '--no-direct' "$SCRIPT")" 10
is "the nudge: an import, 64 KiB written, a sync, the export" \
    "$(body_of kev_nudge | grep -cE '^    (import_pool|head -c 65536 /dev/urandom > "\$MNT/nudge-\$1".*|z 60 zpool sync "\$POOL"|export_pool)$')" 4
is "the course needs the store's down and up" "$(grep -c 'needs CUT_S3_DOWN and CUT_S3_UP' "$SCRIPT")" 1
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
    "$(grep -c 'Empty: the thirteen. By name: [a-z ]*ckevict"$' "$WF")$(grep 'RECORDINGS:-' "$WF" | grep -c ckevict)" 10

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
