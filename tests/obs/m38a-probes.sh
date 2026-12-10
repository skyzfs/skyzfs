#!/usr/bin/env bash
# M3.8a: what a pool does when the writes to its only data device are
# held for minutes and its reads are let through, the way M3.8's daemon
# holds writes when its local store is full (docs/skyzfs-m3-notes.md,
# "Unverified, to pin on a kernel before M3.8 is built", items 1 to 4,
# and the numbers that "The bound can deadlock with a half-written
# group" needs to choose among its three ways out).
#
#   m38a-probes.sh OUT WORK [COURSES [HOLD_S]]
#
# COURSES, in quotes: `main ctl` unless given; `continue` is run alone,
# last, because it lets ZFS re-issue a held write (its own step in the
# workflow, so that what came before is uploaded if it takes the machine
# down). HOLD_S: how long the main course holds the writes, 900 unless
# given (past zfs_deadman_ziotime_ms, 300 s, and
# zfs_deadman_synctime_ms, 600 s).
#
# The hold: dm-delay between the pool and its device (a file on the
# runner's disk through a loop device), with a read delay of 0 (reads
# pass straight through), a write delay far longer than the hold, and,
# where the kernel has the third class, a flush delay of 0 (the notes'
# daemon does not hold a flush for space). The hold ends when the table
# is replaced by one with no delays: the suspend that replacing implies
# hands every held write on at once. To ZFS a held write is what the
# daemon's would be, a request that does not complete; unlike the
# daemon's, it takes no tag of the device below (its count is measured:
# held_writes_max, from dm-delay's status, against skyzfsd's default
# depth of 64; dm's own in-flight counter, inflight_writes_max, reads 0
# for a request the target holds).
#
#   main  a pool with a local log device (not held), postgres under
#         pgbench (tpcb-like) for WARM_S, the writes held HOLD_S, AFTER_S
#         more. During the hold: a reader of a file whose data the ARC
#         does not keep (primarycache=metadata, so every read reaches
#         the device), a writer that dirties as fast as it can from
#         FILL_AT_S into the hold, and the zpool and zfs commands of
#         item 4, each under `lim`, from half the hold (CHECK4: `on`,
#         the default; `off`, none; `scrub`, the scrub and the status
#         after it alone). ftrace records every write ZFS hands the held
#         device (the groups' blocks and regions); the zil kstat is read
#         every 0.1 s (what of a group is the intent log's); a watcher
#         writes where the reader waits whenever a read has not ended
#         for 2 s. Then the control of check 1's resume: a short hold
#         whose release is followed by a server that stays stopped
#         CTLR_LATE_S. Then a shorter hold, SHUT_HOLD_S, in which
#         postgres is stopped and the pool exported, as a shutdown
#         would; then the pool is imported again, postgres checked and
#         a scrub run.
#   ctl   the controls, each a fault planted where a pin must catch it,
#         on a small pool of their own: reads held too (check 2), no
#         hold at all (checks 3 and 4), the failmode parameter set to
#         `continue` (check 3), writes failed by dm-flakey (check 1's
#         pool errors); and an export of a held idle pool. pgbench's own
#         failing script, the control of check 1's application errors,
#         runs in `main` where postgres is.
#   continue  zfs_deadman_failmode `wait` and then `continue`, with the
#         deadman's times cut to seconds, each over a short hold with a
#         writer: what `continue` does to a held write. `panic` is never
#         written; what it would do is read in the source.
#
# OUT/results.tsv gets "key<TAB>value" lines; the pins (`pin_*`) and the
# controls (`ctl_*_caught`) are judged by m38a_probe.py. Exit 0 when
# every pin that ran passed and every control was caught, 1 when not, 2
# when the machine could not be set up. Meant for a throwaway machine.
set -uo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
# shellcheck source=tests/lib/gnu-dd.sh
. "$HERE/../lib/gnu-dd.sh"
# shellcheck source=tests/kernel/klog.sh
. "$HERE/../kernel/klog.sh"
# shellcheck source=tests/obs/m38a-limit.sh
. "$HERE/m38a-limit.sh"

OUT=${1:?usage: m38a-probes.sh OUT WORK [COURSES [HOLD_S]]}
WORK=${2:?work directory}
COURSES=" ${3:-main ctl} "
HOLD_S=${4:-900}
[ "$(id -u)" = 0 ] || { echo "needs root" >&2; exit 64; }
[[ $HOLD_S =~ ^[1-9][0-9]*$ ]] || { echo "HOLD_S is a count of seconds: $HOLD_S" >&2; exit 64; }
for c in $COURSES; do
    case $c in main|ctl|continue) ;; *) echo "not a course: $c (main ctl continue)" >&2; exit 64 ;; esac
done
want() { case $COURSES in *" $1 "*) return 0 ;; esac; return 1; }

WARM_S=${WARM_S:-120}
AFTER_S=${AFTER_S:-180}
FILL_AT_S=${FILL_AT_S:-$(( HOLD_S / 4 < 60 ? HOLD_S / 4 : 60 ))}
CMD_AT_S=${CMD_AT_S:-$(( HOLD_S / 2 ))}
CMD_LIM_S=${CMD_LIM_S:-20}
SHUT_HOLD_S=${SHUT_HOLD_S:-120}
CTL_HOLD_S=${CTL_HOLD_S:-45}
CONT_HOLD_S=${CONT_HOLD_S:-150}
SAMPLE_S=${SAMPLE_S:-5}
DATA_GB=${DATA_GB:-16}
COLD_MB=${COLD_MB:-2048}
# Check 4's commands during the main hold: on (all of them), off (none:
# the hold with no admin command), scrub (`zpool scrub` and the status
# after it alone).
CHECK4=${CHECK4:-on}
case $CHECK4 in on|off|scrub) ;; *) echo "CHECK4 is on, off or scrub: $CHECK4" >&2; exit 64 ;; esac
# The control of check 1's resume: writes held CTLR_HOLD_S under
# pgbench, then the server stopped (SIGSTOP), the writes released, and
# the server let go on CTLR_LATE_S later: work that resumes late after a
# release, which pin1_resume must fail on.
CTLR_HOLD_S=${CTLR_HOLD_S:-30}
CTLR_LATE_S=${CTLR_LATE_S:-75}
# Aging the main pool before the hold (0: a new pool): rounds of filling
# a dataset to AGE_PCT of the device with files of random sizes and
# deleting a random half of them.
AGE_ROUNDS=${AGE_ROUNDS:-0}
AGE_PCT=${AGE_PCT:-50}
[[ $DATA_GB =~ ^[1-9][0-9]*$ && $AGE_ROUNDS =~ ^[0-9]+$ && $AGE_PCT =~ ^[1-9][0-9]?$ ]] \
    || { echo "DATA_GB, AGE_ROUNDS and AGE_PCT are counts (AGE_PCT 1 to 99): $DATA_GB $AGE_ROUNDS $AGE_PCT" >&2; exit 64; }
# Each course's limit, past the longest it takes when every `lim` in it
# runs to its end; and the cleanup's.
MAIN_LIM_S=${MAIN_LIM_S:-$(( WARM_S + HOLD_S + AFTER_S + SHUT_HOLD_S + CTLR_HOLD_S + CTLR_LATE_S + 2600 + AGE_ROUNDS * 900 ))}
CTL_LIM_S=${CTL_LIM_S:-$(( 4 * CTL_HOLD_S + 1200 ))}
CONT_LIM_S=${CONT_LIM_S:-$(( 2 * CONT_HOLD_S + 1800 ))}
CLEANUP_LIM_S=${CLEANUP_LIM_S:-900}
PG_SCALE=${PG_SCALE:-50}
PG_CLIENTS=${PG_CLIENTS:-8}
PG_PORT=5444
# The writes' delay: far longer than any hold, which ends by a reload.
FOREVER_MS=$(( (HOLD_S + 7200) * 1000 ))

mkdir -p "$OUT" "$WORK"
OUT=$(cd "$OUT" && pwd)
WORK=$(cd "$WORK" && pwd)
R=$OUT/results.tsv
# What an earlier run in WORK left is not this run's.
rm -f "$WORK/state.sh" "$WORK/params.saved"
[ -e "$R" ] || : > "$R"
export DEBIAN_FRONTEND=noninteractive
P=(python3 "$HERE/m38a_probe.py")
PZ=/sys/module/zfs/parameters
TR=/sys/kernel/tracing

rec() {
    local v=${2//$'\t'/ }
    v=${v//$'\n'/; }
    printf '%s\t%s\n' "$1" "$v" >> "$R"
    printf '== %s: %s\n' "$1" "$v"
}
recall() { # prefix: key<TAB>value lines on stdin, each recorded under the prefix
    local k v
    while IFS=$'\t' read -r k v; do [ -n "$k" ] && rec "$1$k" "$v"; done
}
step() { printf '\n######## %s\n' "$*"; }
now() { date +%s.%N; }
until_t() { # epoch: sleep until then
    local s
    s=$(awk -v t="$1" -v n="$(now)" 'BEGIN { d = t - n; print (d > 0 ? d : 0) }')
    sleep "$s"
}
sub() { awk -v a="$1" -v b="$2" 'BEGIN { printf "%.1f", a - b }'; }
alive() { [ -n "$1" ] && [ -e "/proc/$1" ] && [ "$(sed 's/^.*) //' "/proc/$1/stat" 2>/dev/null | cut -c1)" != Z ]; }
param() { cat "$PZ/$1" 2>/dev/null || echo unreadable; }
# pset NAME VALUE: write a module parameter, under a limit. Setting
# zfs_deadman_failmode takes the pools' namespace lock and waits for
# ever while a stuck pool command holds it (26.04-arm, run 48480378992).
# shellcheck disable=SC2016  # expanded by the inner shell
pset() { lim 20 bash -c 'echo "$1" > "$0"' "$PZ/$1" "$2" > /dev/null 2>&1; }

# ------------------------------------------------------------ state
# Each course runs in a subshell of its own (below, "the courses"), and
# what it made has to be undone by the shell that outlives it: the
# devices, the log devices, the pools and postgres are written to
# WORK/state.sh as they are made, and read back by the next course and
# by the cleanup.
state_save() {
    declare -p LOOP SECT POOLS SLOGS DM3 PGBIN PGDATA 2>/dev/null \
        | sed 's/^declare -- /declare -g /; s/^declare -\([A-Za-z]*\) /declare -g\1 /' > "$WORK/state.sh.new" \
        && mv "$WORK/state.sh.new" "$WORK/state.sh"
}
# shellcheck disable=SC1091
state_load() { [ -r "$WORK/state.sh" ] && . "$WORK/state.sh"; return 0; }

# ------------------------------------------------------------ devices
# NAME: a loop device on WORK/NAME.img and the dm-delay device
# /dev/mapper/m38a-NAME on it; LOOP_<NAME>, SECT_<NAME>.
DM3=""
declare -A LOOP SECT
mkdev() { # name gigabytes
    local name=$1 img=$WORK/$1.img l s
    truncate -s "${2}G" "$img"
    l=$(losetup --find --show --direct-io=on "$img" 2>/dev/null || losetup --find --show "$img") || return 1
    s=$(blockdev --getsz "$l")
    LOOP[$name]=$l; SECT[$name]=$s
    state_save
    if [ -z "$DM3" ]; then
        if dmsetup create "m38a-$name" --table "0 $s delay $l 0 0 $l 0 0 $l 0 0" 2>> "$OUT/dm.log"; then
            DM3=yes
        else
            DM3=no
            dmsetup create "m38a-$name" --table "0 $s delay $l 0 0 $l 0 0" 2>> "$OUT/dm.log" || return 1
        fi
        rec dm_delay_flush_class "$([ "$DM3" = yes ] && echo "yes: flushes pass with a delay of 0 while writes are held" \
            || echo "no: this kernel's dm-delay has two classes, so flushes are held with the writes")"
    else
        dmsetup create "m38a-$name" --table "$(table "$name" 0 0)" 2>> "$OUT/dm.log" || return 1
    fi
    state_save
    udevadm settle 2>/dev/null
}
table() { # name read_ms write_ms
    local l=${LOOP[$1]} s=${SECT[$1]}
    if [ "$DM3" = yes ]; then echo "0 $s delay $l 0 $2 $l 0 $3 $l 0 0"
    else echo "0 $s delay $l 0 $2 $l 0 $3"; fi
}
retable() { # name table: load and resume, bounded; prints the seconds it took
    local t0 rc
    t0=$(now)
    # No wait for udev: its probe of the device reads it, and a table
    # that holds reads would hold that probe and the wait for ever.
    lim 30 dmsetup --noudevsync load "m38a-$1" --table "$2" >> "$OUT/dm.log" 2>&1 || { echo "load-failed"; return 1; }
    lim 600 dmsetup --noudevsync resume "m38a-$1" >> "$OUT/dm.log" 2>&1; rc=$?
    [ "$rc" = 0 ] || { echo "resume-failed-$rc"; return 1; }
    sub "$(now)" "$t0"
}
dmdev() { basename "$(readlink -f "/dev/mapper/m38a-$1")"; }
SLOGS=()
SLOG=""
mkslog() { # name megabytes: SLOG, the loop device
    local f=$WORK/$1.slog
    rm -f "$f"
    SLOG=""
    "$DD" if=/dev/zero of="$f" bs=1M count="$2" conv=fsync status=none || return 1
    SLOG=$(losetup --find --show --direct-io=on "$f" 2>/dev/null || losetup --find --show "$f") || return 1
    SLOGS+=("$SLOG")
    state_save
}

# ------------------------------------------------------------ the sampler
# Every SAMPLE_S seconds, into FILE: the pool's txgs kstat, dmu_tx, the
# held device's requests in flight and counts; every third time zpool
# status, every sixth the count of events, each under a limit and not
# started again while the last one is still there.
SAMPLER_PID=""
sampler() { # pool dmname file stopfile
    local pool=$1 dm file=$3 stop=$4 i=0 t st_pid="" ev_pid="" sf=$WORK/sampler-status.pid ef=$WORK/sampler-events.pid
    dm=$(dmdev "$2")
    rm -f "$sf" "$ef"
    while [ ! -e "$stop" ]; do
        t=$(now)
        {
            echo "@@ $t txgs"; tail -n 14 "/proc/spl/kstat/zfs/$pool/txgs" 2>&1
            echo "@@ $t dmu_tx"; cat /proc/spl/kstat/zfs/dmu_tx 2>&1
            echo "@@ $t zil"; cat /proc/spl/kstat/zfs/zil 2>&1
            echo "@@ $t dm_inflight"; cat "/sys/block/$dm/inflight" 2>&1
            # The delay target's status: the reads, writes (and flushes)
            # it holds. An ioctl that does not wait for the device.
            echo "@@ $t dm_held"; lim 5 dmsetup status "m38a-$2" 2>&1
            echo "@@ $t dm_stat"; cat "/sys/block/$dm/stat" 2>&1
            echo "@@ $t pool_state"; cat "/proc/spl/kstat/zfs/$pool/state" 2>&1
            echo "@@ $t arc"; grep -E '^(size|c|c_max|anon_size|anon_data|anon_metadata|memory_free_bytes|memory_throttle_count) ' /proc/spl/kstat/zfs/arcstats 2>&1
        } >> "$file"
        if [ $((i % 3)) = 0 ]; then
            st_pid=$(cat "$sf" 2>/dev/null)
            if alive "$st_pid"; then
                printf '@@ %s status\nskipped: the zpool status begun earlier (pid %s) is still there\n' "$t" "$st_pid" >> "$file"
            else
                # shellcheck disable=SC2016  # expanded by the inner shell
                { echo "@@ $t status"
                  lim 10 bash -c 'echo $$ > "$0"; zpool status -p -s "$1"' "$sf" "$pool" 2>&1 || echo "zpool status: rc $?"
                  # How full the log device is: its own section, so that
                  # the status parse does not read it.
                  echo "@@ $t list"
                  lim 10 bash -c 'echo $$ > "$0"; exec zpool list -v -p -H "$1"' "$sf" "$pool" 2>&1 || echo "zpool list: rc $?"
                } >> "$file"
            fi
        fi
        if [ $((i % 6)) = 0 ]; then
            ev_pid=$(cat "$ef" 2>/dev/null)
            if ! alive "$ev_pid"; then
                # shellcheck disable=SC2016  # expanded by the inner shell
                { echo "@@ $t events"
                  lim 20 bash -c 'echo $$ > "$0"; zpool events -H 2>/dev/null | head -n 500000 | wc -l' "$ef" 2>&1 || echo "- zpool events: rc $?"
                } >> "$file"
            fi
        fi
        i=$((i + 1))
        sleep "$SAMPLE_S"
    done
}
sampler_on() { rm -f "$4"; sampler "$@" & SAMPLER_PID=$!; }
sampler_off() { # stopfile
    touch "$1"
    local i
    for i in $(seq 1 120); do alive "$SAMPLER_PID" || break; sleep 0.5; done
    SAMPLER_PID=""
}

# ------------------------------------------------------------ the trace
TRACE_PID=""
trace_on() { # file dmname
    local devt maj min e=$TR/events/block/block_bio_queue
    [ -d "$e" ] || { echo "no ftrace event block/block_bio_queue"; return 1; }
    IFS=: read -r maj min < "/sys/block/$(dmdev "$2")/dev"
    devt=$(( (maj << 20) | min ))
    echo 0 > "$TR/tracing_on"
    echo nop > "$TR/current_tracer"
    echo > "$TR/trace"
    echo 32768 > "$TR/buffer_size_kb"
    echo mono > "$TR/trace_clock" || { echo "no trace clock mono"; return 1; }
    echo "dev == $devt" > "$e/filter" || { echo "the filter dev == $devt was refused"; return 1; }
    echo 1 > "$e/enable"
    cat "$TR/trace_pipe" > "$1" &
    TRACE_PID=$!
    echo 1 > "$TR/tracing_on"
    trace_mark start
}
trace_mark() { echo "m38a $1 $(now)" > "$TR/trace_marker" 2>/dev/null; }
trace_off() {
    [ -n "$TRACE_PID" ] || return 0
    trace_mark stop
    echo 0 > "$TR/tracing_on"
    sleep 2
    kill "$TRACE_PID" 2>/dev/null
    wait "$TRACE_PID" 2>/dev/null
    TRACE_PID=""
    echo 0 > "$TR/events/block/block_bio_queue/enable"
    echo 0 > "$TR/events/block/block_bio_queue/filter"
    echo > "$TR/trace"
    echo local > "$TR/trace_clock"
}

# ------------------------------------------------------------ commands under a limit
# A command's line in FILE: name needs_sync began ran rc outcome gone.
# A stuck one (alive after lim's kill: an uninterruptible wait) is
# watched by `watch_left` until it is gone.
declare -A LEFT_PID LEFT_LINE
runc() { # file name needs_sync limit command...
    local f=$1 name=$2 need=$3 l=$4 pidf=$WORK/cmd-$2.pid b e rc pid outcome
    shift 4
    rm -f "$pidf"
    b=$(now)
    # shellcheck disable=SC2016  # expanded by the inner shell
    lim "$l" bash -c 'echo $$ > "$0"; exec "$@"' "$pidf" "$@" > "$OUT/$(basename "$f" .tsv)-$name.out" 2>&1; rc=$?
    e=$(now)
    pid=$(cat "$pidf" 2>/dev/null)
    if [ "$rc" = 124 ]; then
        if alive "$pid"; then
            outcome=stuck
            { echo "== wchan: $(cat "/proc/$pid/wchan" 2>/dev/null)"; cat "/proc/$pid/stack" 2>/dev/null; } \
                >> "$OUT/$(basename "$f" .tsv)-$name.out"
            LEFT_PID[$f:$name]=$pid
            LEFT_LINE[$f:$name]="$name	$need	$b	$(sub "$e" "$b")	$rc	$outcome"
            echo "   $name: stuck after $l s"
            return 0
        fi
        outcome=killed
    else
        outcome=ended
    fi
    printf '%s\t%s\t%s\t%s\t%s\t%s\t-\n' "$name" "$need" "$b" "$(sub "$e" "$b")" "$rc" "$outcome" >> "$f"
    echo "   $name: $outcome rc $rc after $(sub "$e" "$b") s"
}
watch_left() { # file seconds: wait for the file's stuck commands, then write their lines
    local f=$1 end k gone
    end=$(( $(date +%s) + $2 ))
    for k in "${!LEFT_PID[@]}"; do
        [[ $k == "$f:"* ]] || continue
        while alive "${LEFT_PID[$k]}" && [ "$(date +%s)" -lt "$end" ]; do sleep 0.5; done
        if alive "${LEFT_PID[$k]}"; then gone=-; else gone=$(now); fi
        printf '%s\t%s\n' "${LEFT_LINE[$k]}" "$gone" >> "$f"
        unset "LEFT_PID[$k]" "LEFT_LINE[$k]"
    done
}

events_dump() { # file: the events, under a limit; classes recorded under the prefix
    lim 60 bash -c 'zpool events -v 2>/dev/null | head -n 400000' > "$1.v" 2>&1
    lim 60 bash -c 'zpool events -H 2>/dev/null | head -n 500000' > "$1" 2>&1
    awk -F'\t' 'NF >= 2 { print $2 }' "$1" | sort | uniq -c | sort -rn | awk '{ printf "%s %s; ", $2, $1 }'
}
dbgmsg() { # file: the deadman's lines of the ZFS debug log
    grep -iE 'deadman|hung|restarting|waiting for' /proc/spl/kstat/zfs/dbgmsg > "$1" 2>/dev/null
    printf 'lines %s; waiting %s; restarting %s' "$(wc -l < "$1")" "$(grep -c 'waiting for hung' "$1")" "$(grep -c 'restarting hung' "$1")"
}
status_rec() { # pool prefix file
    lim 30 zpool status -p -s "$1" > "$3" 2>&1 || echo "zpool status: rc $?" >> "$3"
    "${P[@]}" status "$3" > "$3.kv"
    rec "${2}pool_state_after" "$(awk -F'\t' '$1 == "state" { print $2 }' "$3.kv")"
    rec "${2}pool_errors_after" "$(awk -F'\t' '$1 == "errors" { print $2 }' "$3.kv")"
    rec "${2}slow_ios_after" "$(awk -F'\t' '$1 == "slow" { print $2 }' "$3.kv")"
    rec "${2}vdevs_after" "$(awk -F'\t' '$1 == "vdevs" { print $2 }' "$3.kv")"
}
klog_rec() { # mark prefix file
    klog_since "$1" > "$3" || { rec "${2}klog" "lost: the mark is not in the kernel log"; return; }
    rec "${2}klog" "bad lines $(klog_bad "$3"); blocked tasks: $(klog_hung "$3" | head -c 300); zfs/spl lines $(grep -ciE 'zfs|spl|zio|deadman' "$3"); call traces $(grep -c 'Call Trace' "$3"); Oops/BUG/WARNING $(grep -cE 'Oops|BUG:|WARNING:' "$3")"
}

# ------------------------------------------------------------ cleanup
POOLS=()
pool_add() { POOLS+=("$1"); state_save; }
# What a course made, undone; the parameters a course changed, put back.
# Every command that can wait on a pool or a device is under `lim`, and
# the whole of it under a limit of its own (CLEANUP_LIM_S).
# shellcheck disable=SC2329  # called by cleanup, through the trap
cleanup_body() {
    set +e
    trace_off
    touch "$WORK/stop-all"
    pkill -x pgbench 2>/dev/null
    # The control of check 1's resume stops the server; never leave it so.
    pkill -CONT -x postgres 2>/dev/null
    local p n v
    if [ -r "$WORK/params.saved" ]; then
        while read -r n v; do pset "$n" "$v"; done < "$WORK/params.saved"
        echo "the parameters put back by the cleanup: $(tr '\n' ' ' < "$WORK/params.saved")"
    fi
    for n in main ctl cont; do
        [ -e "/dev/mapper/m38a-$n" ] && [ -n "${LOOP[$n]:-}" ] && retable "$n" "$(table "$n" 0 0)" > /dev/null
    done
    [ -n "${PGBIN:-}" ] && [ -d "${PGDATA:-/nonexistent}" ] && lim 60 sudo -u postgres "$PGBIN/pg_ctl" -D "$PGDATA" -m immediate stop > /dev/null 2>&1
    for p in "${POOLS[@]}"; do lim 60 zpool export -f "$p" > /dev/null 2>&1 || lim 60 zpool destroy -f "$p" > /dev/null 2>&1; done
    for n in main ctl cont; do lim 30 dmsetup remove "m38a-$n" > /dev/null 2>&1; done
    for p in "${SLOGS[@]}" "${LOOP[@]}"; do lim 30 losetup -d "$p" > /dev/null 2>&1; done
    return 0
}
# shellcheck disable=SC2317,SC2329  # reached through the trap
cleanup() {
    set +e
    [ -n "$SAMPLER_PID" ] && kill "$SAMPLER_PID" 2>/dev/null
    state_load
    HANG_COURSE=cleanup
    local cl=$CLEANUP_LIM_S
    # After a course that hung, much of the cleanup waits as well.
    [ -n "$HUNG" ] && [ "$cl" -gt 300 ] && cl=300
    cleanup_body &
    limit_wait "$!" "$cl" hang_evidence
    [ $? = 124 ] && rec hang_cleanup "HANG: the cleanup did not end within $cl s (left: ${LIMITED_LEFT:-none}); see hang-cleanup/"
    dmesg > "$OUT/dmesg.txt" 2>/dev/null
    local p
    for p in "$OUT"/*.trace "$OUT"/*-timeline.txt "$OUT"/*-reads.tsv "$OUT"/*-fill.tsv "$OUT"/*-xtrace.txt "$OUT"/*-zil.txt; do [ -s "$p" ] && gzip -f "$p"; done
    chmod -R a+rX "$OUT"
}
trap cleanup EXIT

# ------------------------------------------------------------ a course that does not end
# hang_evidence PID: what the machine says while HANG_COURSE's tasks are
# stuck, into OUT/hang-COURSE/, and its rows hang_COURSE_*: the tasks in
# uninterruptible sleep and the course's own with their kernel stacks,
# the kernel's list of blocked tasks (sysrq w) and its hung-task lines,
# the deadman's parameters, zpool status and events, the pools' states,
# ZFS's debug log, the devices, and the last commands the course began
# (its xtrace, without the polling of lim and of the sampler).
# shellcheck disable=SC2329  # called by limit_wait
hang_evidence() {
    local c=$HANG_COURSE pid=$1 d p n
    d=$OUT/hang-$c
    mkdir -p "$d"
    tree_pids "$pid" > "$d/tree.txt"
    # shellcheck disable=SC2046  # one pid a word
    lim 60 "${P[@]}" stuck /proc "$d/stuck.txt" $(cat "$d/tree.txt") | recall "hang_${c}_"
    echo w > /proc/sysrq-trigger 2>/dev/null
    sleep 2
    dmesg > "$d/dmesg.txt" 2>&1
    rec "hang_${c}_klog" "blocked tasks: $(klog_hung "$d/dmesg.txt" | head -c 300); sysrq w dumps $(grep -c 'Show Blocked State' "$d/dmesg.txt"); Oops/BUG/WARNING $(grep -cE 'Oops|BUG:|WARNING:' "$d/dmesg.txt")"
    # Each read that can wait on a pool is under a limit: what holds the
    # course can hold these as well.
    rec "hang_${c}_klog_first" "$(grep -m1 'blocked for more than' "$d/dmesg.txt" | cut -c1-160)"
    # shellcheck disable=SC2016  # expanded by the inner shell
    lim 20 bash -c 'for p in "$0"/zfs_deadman_* "$0"/zio_slow_io_ms; do printf "%s=%s\n" "${p##*/}" "$(cat "$p")"; done' "$PZ" > "$d/params.txt" 2>&1 \
        || echo "rc $? (lim 20)" >> "$d/params.txt"
    rec "hang_${c}_params" "$(tr '\n' ' ' < "$d/params.txt")"
    # shellcheck disable=SC2016
    lim 20 bash -c 'for p in /proc/spl/kstat/zfs/*/state; do [ -e "$p" ] && printf "%s %s\n" "$(basename "$(dirname "$p")")" "$(cat "$p")"; done' > "$d/pool-states.txt" 2>&1 \
        || echo "rc $? (lim 20)" >> "$d/pool-states.txt"
    rec "hang_${c}_pools" "$(tr '\n' ' ' < "$d/pool-states.txt")"
    lim 30 zpool status -p -s > "$d/zpool-status.txt" 2>&1 || echo "zpool status: rc $? (lim 30)" >> "$d/zpool-status.txt"
    lim 60 bash -c 'zpool events -v 2>/dev/null | head -n 200000' > "$d/zpool-events.txt" 2>&1 || echo "zpool events: rc $? (lim 60)" >> "$d/zpool-events.txt"
    rec "hang_${c}_events" "$(sed -n 's/^ *class = "\(.*\)"$/\1/p' "$d/zpool-events.txt" | sort | uniq -c | sort -rn | awk '{ printf "%s %s; ", $2, $1 }')"
    lim 30 tail -n 5000 /proc/spl/kstat/zfs/dbgmsg > "$d/dbgmsg.txt" 2>&1
    # shellcheck disable=SC2016
    { lim 20 dmsetup table; lim 20 dmsetup status; lim 20 dmsetup info -c; lim 20 losetup -a
      lim 20 bash -c 'for p in /sys/block/dm-*; do [ -e "$p/inflight" ] && echo "${p##*/} inflight $(cat "$p/inflight")"; done'
    } > "$d/devices.txt" 2>&1
    if [ -s "$OUT/$c-xtrace.txt" ]; then
        grep -avE '^\++ [0-9.]+ (lim|sampler|alive|task_state|until_t|now|sub|wait_pid):' "$OUT/$c-xtrace.txt" | tail -n 300 > "$d/xtrace-tail.txt"
        rec "hang_${c}_last" "$(tail -n 3 "$d/xtrace-tail.txt" | cut -c1-200)"
    fi
    n=$(find "$d" -type f -size +0 | wc -l)
    rec "hang_${c}_evidence" "$n"
}

# ------------------------------------------------------------ the courses
# Each course runs in a subshell of its own under a limit (COURSE_LIM_S
# and the like below). One that is still there at its limit is a row
# "hang_COURSE  HANG: ...", with the evidence of hang_evidence, and the
# courses after it do not run: what the machine is left in is not known.
# A hang of main or ctl counts as a failure (their pins did not run); a
# hang of continue, which pins nothing, is a measurement.
HUNG=""
course_body() { # course: in the subshell
    local xfd
    exec {xfd}>> "$OUT/$1-xtrace.txt"
    BASH_XTRACEFD=$xfd
    PS4='+ ${EPOCHREALTIME:-} ${FUNCNAME[0]:-top}:${LINENO}: '
    state_load
    FAILS=0
    set -x
    case $1 in
        main) main_course || { rec main "did not run to its end"; FAILS=$((FAILS + 1)); } ;;
        ctl) ctl_course ;;
        continue) cont_course || rec cont "did not run to its end" ;;
    esac
    set +x
    exit $(( FAILS > 100 ? 100 : FAILS ))
}
course() { # course limit_s
    local c=$1 rc
    if [ -n "$HUNG" ]; then
        rec "${c}_course" "not run: the course $HUNG did not end within its limit"
        [ "$c" = continue ] || FAILS=$((FAILS + 1))
        return 0
    fi
    rec "${c}_limit_s" "$2"
    HANG_COURSE=$c
    course_body "$c" &
    limit_wait "$!" "$2" hang_evidence; rc=$?
    state_load
    if [ "$rc" = 124 ]; then
        HUNG=$c
        rec "hang_$c" "HANG: the course $c did not end within $2 s; tasks left after TERM and KILL: ${LIMITED_LEFT:-none}; evidence $LIMITED_EVIDENCE; see hang-$c/"
        [ "$c" = continue ] || FAILS=$((FAILS + 1))
    else
        FAILS=$((FAILS + rc))
    fi
    return 0
}

# ------------------------------------------------------------ setup
step "setup"
rec kernel "$(uname -r) $(uname -m)"
# Which cloud the runner is on (the kernel's flavour says it too: -azure, -aws).
rec machine_cloud "$(cat /sys/class/dmi/id/sys_vendor 2>/dev/null || echo unknown) / $(cat /sys/class/dmi/id/product_name 2>/dev/null || echo unknown)"
# shellcheck disable=SC1091
rec os "$(. /etc/os-release && echo "$PRETTY_NAME")"
rec machine "$(nproc) CPUs, $(awk '/MemTotal/ { printf "%.1f GiB", $2 / 1048576 }' /proc/meminfo), work on $(df -h --output=source,size,avail "$WORK" | tail -n 1 | tr -s ' ')"
apt-get update > "$OUT/apt.log" 2>&1
pkgs=(zfsutils-linux zfs-zed python3)
want main && pkgs+=(postgresql postgresql-contrib)
apt-get install -y --no-install-recommends "${pkgs[@]}" >> "$OUT/apt.log" 2>&1
for mod in zfs dm_delay dm_flakey; do
    modprobe "$mod" 2>> "$OUT/apt.log" || {
        apt-get install -y --no-install-recommends "linux-modules-extra-$(uname -r)" >> "$OUT/apt.log" 2>&1
        modprobe "$mod" 2>> "$OUT/apt.log"
    }
done
rec modules "zfs $(cat /sys/module/zfs/version 2>/dev/null || echo missing); dm_delay $([ -d /sys/module/dm_delay ] && echo yes || echo missing); dm_flakey $([ -d /sys/module/dm_flakey ] && echo yes || echo missing)"
rec zfs_userland "$(zfs version 2>&1 | tr '\n' ' ')"
if [ ! -r /proc/spl/kstat/zfs/arcstats ] || [ ! -d /sys/module/dm_delay ] || ! command -v zpool > /dev/null; then
    rec setup "FAILED: no ZFS or no dm-delay; see apt.log (with no dm-delay the hold has to be the ublk stand-in's)"
    exit 2
fi
# The parameters the probes read; what zed would need.
ps_=""
for p in zfs_deadman_enabled zfs_deadman_failmode zfs_deadman_ziotime_ms zfs_deadman_synctime_ms \
    zfs_deadman_checktime_ms zio_slow_io_ms zfs_dirty_data_max zfs_dirty_data_max_max zfs_dirty_data_max_percent \
    zfs_dirty_data_sync_percent zfs_delay_min_dirty_percent zfs_delay_scale zfs_txg_timeout zfs_wrlog_data_max \
    zfs_vdev_async_write_max_active zfs_vdev_async_write_min_active zfs_vdev_sync_write_max_active \
    zfs_vdev_sync_read_max_active zfs_vdev_async_read_max_active zfs_vdev_max_active zfs_vdev_aggregation_limit \
    zfs_arc_max zfs_zevent_len_max zfs_dbgmsg_enable spa_asize_inflation spa_slop_shift; do
    ps_+="$p=$(param "$p") "
done
rec params "$ps_"
ks=""
for k in hung_task_panic hung_task_timeout_secs hung_task_warnings hung_task_check_count panic panic_on_oops softlockup_panic panic_on_warn; do
    ks+="kernel.$k=$(cat "/proc/sys/kernel/$k" 2>/dev/null || echo absent) "
done
rec sysctls "$ks"
# The events kept in the kernel's queue: enough for a long hold's.
echo 100000 > "$PZ/zfs_zevent_len_max" 2>/dev/null
echo 1 > "$PZ/zfs_dbgmsg_enable" 2>/dev/null
systemctl enable --now zfs-zed > /dev/null 2>&1 || systemctl start zfs-zed > /dev/null 2>&1
rec zed "$(systemctl is-active zfs-zed 2>/dev/null || echo unknown); $(pgrep -c -x zed 2>/dev/null || echo 0) zed process(es)"
rec setup ok

FAILS=0
pin() { # prefix pin key
    local v
    v=$("${P[@]}" judge "$R" "$1" "$2")
    rec "$3" "$v"
    [[ $v == PASS:* ]] || FAILS=$((FAILS + 1))
}
ctl() { # prefix pin key
    local v
    v=$("${P[@]}" control "$R" "$1" "$2")
    rec "$3" "$v"
    [[ $v == CAUGHT:* ]] || FAILS=$((FAILS + 1))
}

# ------------------------------------------------------------ check 3: the parameters
param_course() {
    step "check 3: zfs_deadman_failmode"
    rec main_failmode "$(param zfs_deadman_failmode)"
    rec failmode_per_pool "the module's parameters hold one value; pool properties named deadman: none is read here, see zpool get below"
    local before after
    before=$(param zfs_deadman_failmode)
    if echo bogus > "$PZ/zfs_deadman_failmode" 2>/dev/null; then rec failmode_bogus "ACCEPTED: the write of 'bogus' did not fail"
    else rec failmode_bogus "refused"; fi
    after=$(param zfs_deadman_failmode)
    rec failmode_after_bogus "$after (was $before)"
    pin main_ param pin3_param
}

# ------------------------------------------------------------ main
PGBIN=""; PGDATA=""; SOCK=$WORK/pgsock
pg() { sudo -u postgres "$@"; }
pg_setup() { # mountpoint
    PGBIN=$(find /usr/lib/postgresql -maxdepth 2 -name bin -type d 2>/dev/null | sort -V | tail -n 1)
    [ -x "$PGBIN/initdb" ] || { rec main_setup "FAILED: no postgres binaries"; return 1; }
    systemctl stop postgresql > /dev/null 2>&1
    PGDATA=$1/data
    state_save
    mkdir -p "$SOCK"
    chown postgres: "$1" "$SOCK"
    : > "$WORK/pg.log"; chown postgres: "$WORK/pg.log"
    pg "$PGBIN/initdb" -D "$PGDATA" -A trust -U postgres > "$OUT/initdb.log" 2>&1 || { rec main_setup "FAILED: initdb"; return 1; }
    cat >> "$PGDATA/postgresql.conf" <<EOF
port = $PG_PORT
listen_addresses = ''
unix_socket_directories = '$SOCK'
shared_buffers = 512MB
max_wal_size = 4GB
checkpoint_timeout = 5min
full_page_writes = off
EOF
    lim 180 sudo -u postgres "$PGBIN/pg_ctl" -D "$PGDATA" -l "$WORK/pg.log" -w -t 120 start > "$OUT/pg-start.log" 2>&1 \
        || { rec main_setup "FAILED: postgres did not start"; return 1; }
    rec postgres "$("$PGBIN/postgres" --version)"
    lim 900 sudo -u postgres "$PGBIN/pgbench" -h "$SOCK" -p "$PG_PORT" -i -s "$PG_SCALE" -q postgres > "$OUT/pgbench-init.log" 2>&1 \
        || { rec main_setup "FAILED: pgbench -i"; return 1; }
}
pgbench_bg() { # seconds out err: PGB_PID
    # shellcheck disable=SC2024  # the files are root's, written by this shell
    sudo -u postgres "$PGBIN/pgbench" -h "$SOCK" -p "$PG_PORT" -c "$PG_CLIENTS" -j 4 -T "$1" -P 5 --progress-timestamp postgres > "$2" 2> "$3" &
    PGB_PID=$!
}
wait_pid() { # pid seconds: the exit status, or 124 when still there
    local i
    for i in $(seq 1 $(( $2 * 2 ))); do alive "$1" || break; sleep 0.5; done
    alive "$1" && return 124
    wait "$1"
}

main_course() {
    local pool=m38a mnt=$WORK/mnt/m38a slog T0 H0 H1 E tl rc mark pglines pgstop fill_err pg_err s
    step "main: the pool"
    mkdev main "$DATA_GB" || { rec main_setup "FAILED: the held device"; return 1; }
    rec main_data_gb "$DATA_GB"
    mkslog main 1024 || { rec main_setup "FAILED: the log device"; return 1; }
    slog=$SLOG
    mkdir -p "$mnt"
    lim 180 zpool create -f -o ashift=12 -o cachefile=none -o failmode=wait -O mountpoint="$mnt" -O compression=off \
        -O atime=off "$pool" /dev/mapper/m38a-main log "$slog" > "$OUT/main-create.log" 2>&1 \
        || { rec main_setup "FAILED: zpool create: $(tail -n 1 "$OUT/main-create.log")"; return 1; }
    pool_add "$pool"
    rec main_vdev "$(zpool status -P "$pool" | grep -E 'mapper|loop' | awk '{ print $1 }' | tr '\n' ' '); partitions: $(find /dev/mapper -name 'm38a-main?*' | tr '\n' ' ')"
    lim 30 zpool get all "$pool" > "$OUT/main-zpool-get.txt" 2>&1
    rec main_pool_deadman_props "$(grep -ci deadman "$OUT/main-zpool-get.txt") pool properties named deadman"
    lim 30 zpool get all "$pool" all-vdevs > "$OUT/main-vdev-props.txt" 2>&1
    rec main_vdev_slow_props "$(grep -E 'io_n|io_t|slow' "$OUT/main-vdev-props.txt" | grep m38a-main | awk '{ printf "%s=%s ", $2, $3 }' || true)"
    zfs create -o recordsize=8k -o logbias=latency "$pool/pg"
    zfs create -o primarycache=metadata "$pool/cold"
    zfs create "$pool/fill"
    zfs create "$pool/misc"
    if [ "$AGE_ROUNDS" -gt 0 ]; then
        # An aged pool: its free space in holes of every size, so that
        # the groups' writes land as on a pool used for a while, and not
        # in the long runs of a new one.
        step "main: aging the pool, $AGE_ROUNDS rounds to $AGE_PCT% of $DATA_GB GiB"
        zfs create "$pool/age"
        s=$(lim 7200 "${P[@]}" age "$mnt/age" $(( DATA_GB * AGE_PCT * 1073741824 / 100 )) "$AGE_ROUNDS" 2>&1)
        lim 300 zpool sync "$pool"
        rec main_age "$s; $(lim 30 zpool list -H -p -o frag,cap,free "$pool" | awk '{ printf "frag %s%%, cap %s%%, free %.0f MiB", $1, $2, $3 / 1048576 }')"
    else
        rec main_age "not aged: a new pool"
    fi
    "$DD" if=/dev/urandom of="$mnt/cold/cold.bin" bs=1M count="$COLD_MB" conv=fsync status=none
    pg_setup "$mnt/pg" || return 1
    param_course

    step "control of check 1: an application error (pgbench's script fails)"
    echo 'SELECT 1/0;' > "$WORK/div0.sql"; chmod a+r "$WORK/div0.sql"
    T0=$(now)
    pg "$PGBIN/pgbench" -h "$SOCK" -p "$PG_PORT" -n -c 1 -t 1 -f "$WORK/div0.sql" postgres > "$OUT/ctl-pgbench.out" 2> "$OUT/ctl-pgbench.err"; rc=$?
    "${P[@]}" pgbench "$OUT/ctl-pgbench.err" "$rc" "$T0" "$T0" "$T0" "$(now)" | recall ctl_app_
    ctl ctl_app_pg_ app ctl1_app_caught

    step "main: pgbench, $WARM_S s before the hold"
    lim 60 zpool sync "$pool"
    lim 30 zpool events -c > /dev/null 2>&1
    echo 0 > /proc/spl/kstat/zfs/dbgmsg 2>/dev/null
    pglines=$(wc -l < "$WORK/pg.log")
    tl=$OUT/main-timeline.txt
    trace_on "$OUT/main-bio.trace" main > "$WORK/trace.err" 2>&1 || rec main_trace "not traced: $(cat "$WORK/trace.err")"
    sampler_on "$pool" main "$tl" "$WORK/main-sampler.stop"
    rm -f "$WORK/main-reader.stop" "$WORK/main-fill.stop"
    "${P[@]}" reader "$mnt/cold/cold.bin" "$OUT/main-reads.tsv" "$WORK/main-reader.stop" &
    local READER=$!
    # The intent log's counters every 0.1 s: what of a group's writes are
    # its blocks. Where the reader waits whenever a read has not ended for
    # 2 s (the read held 362 s in run 48491172335, 26.04-arm).
    rm -f "$WORK/main-zil.stop"
    "${P[@]}" zilsampler /proc/spl/kstat/zfs/zil "$OUT/main-zil.txt" "$WORK/main-zil.stop" > /dev/null &
    local ZILS=$!
    "${P[@]}" watchreader /proc "$READER" "$OUT/main-reads.tsv" "$WORK/main-reader.stop" "$OUT/reader-watch" \
        > "$OUT/reader-watch.count" 2>&1 &
    local WATCH=$!
    T0=$(now)
    # Long enough for any hold (the commands of check 4 can make it run
    # past HOLD_S); stopped AFTER_S after the release.
    pgbench_bg $((WARM_S + HOLD_S + AFTER_S + 3600)) "$OUT/main-pgbench.out" "$OUT/main-pgbench.err"
    local PGB=$PGB_PID
    until_t "$(awk -v t="$T0" -v w="$WARM_S" 'BEGIN { printf "%.3f", t + w }')"

    step "main: writes held for $HOLD_S s"
    # The space a transaction is reserved against (dsl_dir_tempreserve_space
    # reserves spa_asize_inflation times its size): what the writers
    # stop at, when it is not zfs_dirty_data_max.
    rec main_space_at_hold "$(lim 10 zfs get -H -p -o value available "$pool" | awk '{ printf "available %.0f MiB", $1 / 1048576 }'); $(lim 10 zpool list -H -p -o size,alloc,free "$pool" | awk '{ printf "size %.0f MiB, alloc %.0f MiB, free %.0f MiB", $1 / 1048576, $2 / 1048576, $3 / 1048576 }')"
    mark=$(klog_mark)
    trace_mark hold
    H0=$(now)
    rec main_hold_begin_s "$(retable main "$(table main 0 "$FOREVER_MS")")"
    rec main_hold "the writes of /dev/mapper/m38a-main held from $(date -d "@${H0%.*}" +%T)"
    until_t "$(awk -v t="$H0" -v w="$FILL_AT_S" 'BEGIN { printf "%.3f", t + w }')"
    local FILLT
    FILLT=$(now)
    "${P[@]}" filler "$mnt/fill/fill.bin" "$OUT/main-fill.tsv" "$WORK/main-fill.stop" &
    local FILLER=$!
    until_t "$(awk -v t="$H0" -v w="$CMD_AT_S" 'BEGIN { printf "%.3f", t + w }')"

    step "main: commands during the hold (check 4: $CHECK4)"
    local cf=$OUT/main-cmds.tsv
    printf 'name\tneeds_sync\tbegan\tran\trc\toutcome\tgone\n' > "$cf"
    rec main_check4 "$CHECK4"
    if [ "$CHECK4" = scrub ]; then
        runc "$cf" scrub 0 "$CMD_LIM_S" zpool scrub "$pool"
        runc "$cf" status_after_scrub 0 "$CMD_LIM_S" zpool status -p "$pool"
    fi
    if [ "$CHECK4" = on ]; then
        runc "$cf" status 0 "$CMD_LIM_S" zpool status -p "$pool"
        runc "$cf" list 0 "$CMD_LIM_S" zfs list -r -p "$pool"
        runc "$cf" get 0 "$CMD_LIM_S" zpool get -p all "$pool"
        runc "$cf" set 1 "$CMD_LIM_S" zfs set org.skyzfs:held=1 "$pool/misc"
        runc "$cf" snapshot 1 "$CMD_LIM_S" zfs snapshot "$pool/misc@held"
        runc "$cf" create 1 "$CMD_LIM_S" zfs create "$pool/heldnew"
        runc "$cf" sync 1 "$CMD_LIM_S" zpool sync "$pool"
        # A zpool status after each command that may keep a lock every pool
        # command takes: the first one that does not return names it.
        runc "$cf" status_after_sync 0 "$CMD_LIM_S" zpool status -p "$pool"
        runc "$cf" scrub 0 "$CMD_LIM_S" zpool scrub "$pool"
        runc "$cf" status_after_scrub 0 "$CMD_LIM_S" zpool status -p "$pool"
        runc "$cf" scrubstop 0 "$CMD_LIM_S" zpool scrub -s "$pool"
        runc "$cf" status_after_scrubstop 0 "$CMD_LIM_S" zpool status -p "$pool"
        runc "$cf" clear 0 "$CMD_LIM_S" zpool clear "$pool"
        runc "$cf" status_after_clear 0 "$CMD_LIM_S" zpool status -p "$pool"
        runc "$cf" sync_other 0 "$CMD_LIM_S" sync
    fi
    until_t "$(awk -v t="$H0" -v w="$HOLD_S" 'BEGIN { printf "%.3f", t + w }')"

    step "main: the release"
    cp /proc/spl/kstat/zfs/arcstats "$OUT/main-arcstats-hold.txt" 2>/dev/null
    rec main_dbgmsg_hold "$(dbgmsg "$OUT/main-dbgmsg.txt")"
    rec main_events_hold "$(events_dump "$OUT/main-events-hold.txt")"
    trace_mark release
    H1=$(now)
    rec main_release_s "$(retable main "$(table main 0 0)")"
    rec main_hold_s "$(sub "$H1" "$H0")"
    klog_rec "$mark" main_hold_ "$OUT/main-klog-hold.txt"
    watch_left "$cf" 300
    sleep 30
    touch "$WORK/main-fill.stop"
    wait_pid "$FILLER" 300 > /dev/null; fill_err=$?
    rec main_filler_exit "$fill_err"
    until_t "$(awk -v t="$H1" -v w="$AFTER_S" 'BEGIN { printf "%.3f", t + w }')"
    E=$(now)
    # The server's log is judged up to here: the TERM below ends the
    # clients' connections, which the server logs as FATAL.
    pgstop=$(wc -l < "$WORK/pg.log")
    if alive "$PGB"; then
        # Still running, as it should: stopped here with TERM (a job begun
        # with & ignores SIGINT). Its status must then be that of TERM,
        # 143; that one alone is read as 0. An error that had ended it
        # is in its lines and its status.
        pkill -TERM -x pgbench
        wait_pid "$PGB" 60 > /dev/null; rc=$?
        if [ "$rc" = 143 ]; then
            rec main_pgbench_end "running until the probe stopped it with TERM $(sub "$E" "$H1") s after the release: status 143, read as 0"
            rc=0
        else
            rec main_pgbench_end "running $(sub "$E" "$H1") s after the release, but TERM did not end it with 143: status $rc"
        fi
    else
        wait "$PGB"; rc=$?
        rec main_pgbench_end "ended by itself before the probe stopped it, status $rc"
    fi
    touch "$WORK/main-reader.stop"
    wait_pid "$READER" 60 > /dev/null
    wait_pid "$WATCH" 60 > /dev/null
    sampler_off "$WORK/main-sampler.stop"
    # The txgs kstat whole, once more: the rows of the groups that
    # committed after the sampler's last look.
    { echo "@@ $(now) txgs"; lim 10 cat "/proc/spl/kstat/zfs/$pool/txgs"; } >> "$tl" 2>&1
    trace_off
    touch "$WORK/main-zil.stop"
    wait_pid "$ZILS" 30 > /dev/null
    klog_rec "$mark" main_ "$OUT/main-klog.txt"

    step "main: what was measured"
    sed -n "$((pglines + 1)),${pgstop}p" "$WORK/pg.log" > "$OUT/main-pg.log"
    tail -n +"$((pgstop + 1))" "$WORK/pg.log" > "$OUT/main-pg-after-stop.log"
    "${P[@]}" pgbench "$OUT/main-pgbench.err" "$rc" "$T0" "$H0" "$H1" "$E" "$OUT/main-pg.log" | recall main_
    "${P[@]}" reads "$OUT/main-reads.tsv" "$(awk -v t="$H0" 'BEGIN { printf "%.3f", t + 5 }')" "$H1" | recall main_
    "${P[@]}" reads "$OUT/main-reads.tsv" "$(awk -v t="$T0" 'BEGIN { printf "%.3f", t + 10 }')" "$H0" | recall main_before_
    "${P[@]}" reads "$OUT/main-reads.tsv" "$H1" "$E" | recall main_after_
    "${P[@]}" filled "$OUT/main-fill.tsv" "$FILLT" | recall main_
    "${P[@]}" timeline "$tl" "$H0" "$H1" | recall main_
    "${P[@]}" cmds "$cf" "$H0" "$H1" | recall main_
    pg_err=$(awk -F'\t' '$1 == "main_pg_app_errors" { v = $2 } END { print v + 0 }' "$R")
    fill_err=$(awk -F'\t' '$1 == "main_fill_errors" { v = $2 } END { print v + 0 }' "$R")
    rec main_app_errors $((pg_err + fill_err))
    rec main_first_error "$(awk -F'\t' '$1 == "main_pg_first_error" { v = $2 } END { print v }' "$R")"
    rec main_resume_s "$(awk -F'\t' '$1 == "main_pg_resume_s" { v = $2 } END { print v }' "$R")"
    status_rec "$pool" main_ "$OUT/main-status-after.txt"
    rec main_events "$(events_dump "$OUT/main-events.txt")"
    rec main_dbgmsg "$(dbgmsg "$OUT/main-dbgmsg-after.txt")"
    journalctl -u zfs-zed --since "@${T0%.*}" --no-pager > "$OUT/main-zed.log" 2>&1
    rec main_zed "$(wc -l < "$OUT/main-zed.log") lines; delay $(grep -ci delay "$OUT/main-zed.log"), deadman $(grep -ci deadman "$OUT/main-zed.log"), degrade/fault $(grep -ciE 'degrad|fault' "$OUT/main-zed.log")"
    rec main_effects "set: $(lim 30 zfs get -H -o value org.skyzfs:held "$pool/misc" 2>&1); snapshot: $(lim 30 zfs list -H -o name "$pool/misc@held" 2>&1); create: $(lim 30 zfs list -H -o name "$pool/heldnew" 2>&1); scan: $(lim 30 zpool status "$pool" | sed -n 's/^ *scan: //p' | head -c 160)"
    if [ -s "$OUT/main-bio.trace" ]; then
        "${P[@]}" groups "$OUT/main-bio.trace" "$H0" "$H1" "$OUT/main-groups.tsv" | recall main_
        # Each group against its txg's dirty data and the intent log's
        # blocks on the held device.
        "${P[@]}" cost "$OUT/main-bio.trace" "$tl" "$OUT/main-zil.txt" "$H0" "$H1" "$OUT/main-cost.tsv" | recall main_
    else
        rec main_groups "no trace"
    fi
    # Where the writers stopped against zfs_dirty_data_max.
    local dmax
    dmax=$(param zfs_dirty_data_max)
    rec main_dirty_max_mib "$(awk -v d="$dmax" 'BEGIN { printf "%.0f", d / 1048576 }')"
    rec main_stall_over_dirty_max "$(awk -F'\t' -v d="$dmax" '$1 == "main_anon_max_mib" { v = $2 } END { if (v == "" || v == "-" || d + 0 == 0) print "-"; else printf "%.2f", v * 1048576 / d }' "$R")"
    "${P[@]}" readerwatch "$OUT/reader-watch/reader-watch.tsv" "$H0" "$H1" 2>/dev/null | recall main_ \
        || rec main_reader_stalls "- (no watch)"
    pin main_ app pin1_app
    pin main_ pool pin1_pool
    pin main_ resume pin1_resume
    pin main_ reads pin2_reads
    pin main_ nocommit pin3_nocommit
    if [ "$CHECK4" = on ]; then
        pin main_ status pin4_status
        pin main_ waited pin4_waited
        pin main_ ended pin4_ended
    else
        for s in pin4_status pin4_waited pin4_ended; do rec "$s" "SKIPPED: check 4's commands not run (CHECK4=$CHECK4)"; done
    fi
    resume_control "$pool"

    shutdown_course "$pool" "$mnt" "$slog"
    return 0
}

# The control of pin1_resume: work that resumes late after a release.
# Writes held CTLR_HOLD_S under pgbench; then the server is stopped
# (SIGSTOP to every postgres process), and a progress interval later
# the writes are released: H1, the release the judge is told about. The
# server is let go on CTLR_LATE_S after H1 (H2). pgbench commits nothing
# from the stop to H2, so the first interval with work in it ends about
# CTLR_LATE_S after H1, and pin1_resume must fail on that measurement
# (a control caught for want of one is MISSED). The same run judged at
# H2 must pass: that is what shows the pin's failure is the late
# resume's and not a pgbench that never came back.
resume_control() { # pool
    local T0 H0 H1 H2 E rc
    step "control of check 1's resume: the server let go ${CTLR_LATE_S} s after the release"
    pgbench_bg $(( 20 + CTLR_HOLD_S + CTLR_LATE_S + 3600 )) "$OUT/ctlr-pgbench.out" "$OUT/ctlr-pgbench.err"
    local PGB=$PGB_PID
    T0=$(now)
    sleep 20
    H0=$(now)
    rec ctlr_hold_begin_s "$(retable main "$(table main 0 "$FOREVER_MS")")"
    sleep "$CTLR_HOLD_S"
    pkill -STOP -x postgres
    rec ctlr_server_stopped "$(pgrep -c -x postgres) postgres processes stopped"
    # Past one progress interval (5 s), so that no interval that ends
    # after H1 holds a transaction from before the stop.
    sleep 6
    H1=$(now)
    rec ctlr_release_s "$(retable main "$(table main 0 0)")"
    sleep "$CTLR_LATE_S"
    pkill -CONT -x postgres
    H2=$(now)
    rec ctlr_late_s "$(sub "$H2" "$H1")"
    sleep 30
    E=$(now)
    pkill -TERM -x pgbench
    wait_pid "$PGB" 60 > /dev/null; rc=$?
    [ "$rc" = 143 ] && rc=0
    "${P[@]}" pgbench "$OUT/ctlr-pgbench.err" "$rc" "$T0" "$H0" "$H1" "$E" | recall ctl_resume_
    rec ctl_resume_resume_s "$(awk -F'\t' '$1 == "ctl_resume_pg_resume_s" { v = $2 } END { print v }' "$R")"
    ctl ctl_resume_ resume ctl1_resume_caught
    "${P[@]}" pgbench "$OUT/ctlr-pgbench.err" "$rc" "$T0" "$H0" "$H2" "$E" | recall ctl_resume_true_
    rec ctl_resume_true_resume_s "$(awk -F'\t' '$1 == "ctl_resume_true_pg_resume_s" { v = $2 } END { print v }' "$R")"
    pin ctl_resume_true_ resume ctl1_resume_valid
}

shutdown_course() { # pool mnt slog
    local pool=$1 mnt=$2 slog=$3 S0 S1 cf=$OUT/shut-cmds.tsv mark rc
    step "shutdown during a hold of $SHUT_HOLD_S s"
    pgbench_bg $((SHUT_HOLD_S + 300)) "$OUT/shut-pgbench.out" "$OUT/shut-pgbench.err"
    local PGB=$PGB_PID
    sleep 20
    mark=$(klog_mark)
    S0=$(now)
    rec shut_hold_begin_s "$(retable main "$(table main 0 "$FOREVER_MS")")"
    sleep 15
    printf 'name\tneeds_sync\tbegan\tran\trc\toutcome\tgone\n' > "$cf"
    runc "$cf" pgbench_term 0 30 pkill -TERM -x pgbench
    wait_pid "$PGB" 30 > /dev/null
    runc "$cf" pg_stop 0 90 sudo -u postgres "$PGBIN/pg_ctl" -D "$PGDATA" -m fast -t 80 stop
    runc "$cf" export 1 60 zpool export "$pool"
    runc "$cf" status 0 20 zpool status -p
    until_t "$(awk -v t="$S0" -v w="$SHUT_HOLD_S" 'BEGIN { printf "%.3f", t + w }')"
    S1=$(now)
    rec shut_release_s "$(retable main "$(table main 0 0)")"
    watch_left "$cf" 300
    "${P[@]}" cmds "$cf" "$S0" "$S1" | recall shut_
    klog_rec "$mark" shut_ "$OUT/shut-klog.txt"
    rec shut_pool_after "$(lim 30 zpool list -H -o name,health "$pool" 2>&1 | head -n 1)"
    if lim 30 zpool list -H "$pool" > /dev/null 2>&1; then
        if ! lim 90 sudo -u postgres "$PGBIN/pg_ctl" -D "$PGDATA" status > /dev/null 2>&1 \
            || lim 120 sudo -u postgres "$PGBIN/pg_ctl" -D "$PGDATA" -m fast -t 100 stop > /dev/null 2>&1; then
            lim 120 zpool export "$pool" > "$OUT/shut-export2.log" 2>&1; rec shut_export_again "rc $?: $(tail -n 1 "$OUT/shut-export2.log")"
        fi
    fi
    step "after the shutdown: import, postgres, scrub"
    if ! lim 30 zpool list -H "$pool" > /dev/null 2>&1; then
        lim 300 zpool import -d /dev/mapper/m38a-main -d "$slog" "$pool" > "$OUT/shut-import.log" 2>&1; rc=$?
        rec shut_import "rc $rc: $(tail -n 1 "$OUT/shut-import.log")"
    fi
    if lim 180 sudo -u postgres "$PGBIN/pg_ctl" -D "$PGDATA" -l "$WORK/pg.log" -w -t 120 start > "$OUT/pg-restart.log" 2>&1; then
        lim 120 sudo -u postgres "$PGBIN/pgbench" -h "$SOCK" -p "$PG_PORT" -c "$PG_CLIENTS" -j 4 -T 20 postgres > "$OUT/shut-pgbench-after.out" 2>&1
        rec shut_pgbench_after "rc $?: $(grep -E '^tps' "$OUT/shut-pgbench-after.out" | head -n 1)"
        rec consistency "$(lim 120 sudo -u postgres "$PGBIN/psql" -h "$SOCK" -p "$PG_PORT" -Atc \
            "select (select sum(abalance) from pgbench_accounts), (select sum(tbalance) from pgbench_tellers), (select sum(bbalance) from pgbench_branches)" postgres 2>&1 \
            | awk -F'|' 'NF == 3 { print ($1 == $2 && $2 == $3 ? "the three balances agree: " : "THE BALANCES DIFFER: ") $0; next } { print }')"
        lim 120 sudo -u postgres "$PGBIN/pg_ctl" -D "$PGDATA" -m fast -t 100 stop > /dev/null 2>&1
    else
        rec shut_pgbench_after "postgres did not start again: $(tail -n 2 "$OUT/pg-restart.log")"
    fi
    lim 900 zpool wait -t scrub "$pool" > /dev/null 2>&1
    lim 900 zpool scrub -w "$pool" > "$OUT/scrub.log" 2>&1
    rec scrub "rc $?: $(lim 30 zpool status "$pool" | sed -n 's/^ *scan: //p' | head -c 200)"
    status_rec "$pool" final_ "$OUT/final-status.txt"
    cp "$WORK/pg.log" "$OUT/pg.log" 2>/dev/null
    return 0
}

# ------------------------------------------------------------ ctl
ctl_course() {
    local pool=m38c mnt=$WORK/mnt/m38c slog H0 H1 mark tl cf FILLER READER s
    step "ctl: the control pool"
    mkdev ctl 4 || { rec ctl_setup "FAILED: the device"; FAILS=$((FAILS + 1)); return 1; }
    mkslog ctl 256 || { rec ctl_setup "FAILED: the log device"; FAILS=$((FAILS + 1)); return 1; }
    slog=$SLOG
    mkdir -p "$mnt"
    lim 180 zpool create -f -o ashift=12 -o cachefile=none -o failmode=wait -O mountpoint="$mnt" -O compression=off \
        -O atime=off "$pool" /dev/mapper/m38a-ctl log "$slog" > "$OUT/ctl-create.log" 2>&1 \
        || { rec ctl_setup "FAILED: zpool create: $(tail -n 1 "$OUT/ctl-create.log")"; FAILS=$((FAILS + 1)); return 1; }
    pool_add "$pool"
    zfs create -o primarycache=metadata "$pool/cold"
    zfs create "$pool/fill"
    zfs create "$pool/misc"
    "$DD" if=/dev/urandom of="$mnt/cold/cold.bin" bs=1M count=256 conv=fsync status=none

    step "control of check 3: the parameter set to continue"
    if echo continue > "$PZ/zfs_deadman_failmode"; then
        rec ctl_param_failmode "$(param zfs_deadman_failmode)"
        echo wait > "$PZ/zfs_deadman_failmode"
    else
        rec ctl_param_failmode "the write of continue was refused"
    fi
    rec ctl_param_restored "$(param zfs_deadman_failmode)"
    ctl ctl_param_ param ctl3_param_caught

    step "control of check 2: the reads held as well"
    rm -f "$WORK/ctl-reader.stop"
    tl=$OUT/ctl-rh-timeline.txt
    sampler_on "$pool" ctl "$tl" "$WORK/ctl-sampler.stop"
    "${P[@]}" reader "$mnt/cold/cold.bin" "$OUT/ctl-rh-reads.tsv" "$WORK/ctl-reader.stop" &
    READER=$!
    # The watcher of the main course's reader, on a read held for sure:
    # it must see the stall and say where the reader waits.
    "${P[@]}" watchreader /proc "$READER" "$OUT/ctl-rh-reads.tsv" "$WORK/ctl-reader.stop" "$OUT/ctl-rh-watch" \
        > /dev/null 2>&1 &
    local WATCH=$!
    sleep 10
    H0=$(now)
    rec ctl_rh_hold_begin_s "$(retable ctl "$(table ctl "$FOREVER_MS" "$FOREVER_MS")")"
    sleep "$CTL_HOLD_S"
    H1=$(now)
    rec ctl_rh_release_s "$(retable ctl "$(table ctl 0 0)")"
    sleep 5
    touch "$WORK/ctl-reader.stop"
    wait_pid "$READER" 60 > /dev/null
    wait_pid "$WATCH" 60 > /dev/null
    sampler_off "$WORK/ctl-sampler.stop"
    # From a second before: the read that is held began before the table
    # that holds it was in place.
    "${P[@]}" readerwatch "$OUT/ctl-rh-watch/reader-watch.tsv" "$(awk -v t="$H0" 'BEGIN { printf "%.3f", t - 1 }')" "$H1" 2>/dev/null | recall ctl_rh_
    ctl ctl_rh_ nostall ctl2_watch_caught
    "${P[@]}" reads "$OUT/ctl-rh-reads.tsv" "$(awk -v t="$H0" 'BEGIN { printf "%.3f", t + 5 }')" "$H1" | recall ctl_rh_
    "${P[@]}" timeline "$tl" "$H0" "$H1" | grep -E '^dev_reads' | recall ctl_rh_
    ctl ctl_rh_ reads ctl2_reads_caught

    step "control of checks 3 and 4: no hold"
    tl=$OUT/ctl-nh-timeline.txt
    rm -f "$WORK/ctl-fill.stop"
    sampler_on "$pool" ctl "$tl" "$WORK/ctl-sampler.stop"
    "${P[@]}" filler "$mnt/fill/fill.bin" "$OUT/ctl-nh-fill.tsv" "$WORK/ctl-fill.stop" 1048576 2147483648 1 &
    FILLER=$!
    H0=$(now)
    cf=$OUT/ctl-nh-cmds.tsv
    printf 'name\tneeds_sync\tbegan\tran\trc\toutcome\tgone\n' > "$cf"
    # After the 15 s in which the timeline does not count a group.
    sleep 20
    runc "$cf" status 0 "$CMD_LIM_S" zpool status -p "$pool"
    runc "$cf" set 1 "$CMD_LIM_S" zfs set org.skyzfs:held=1 "$pool/misc"
    runc "$cf" snapshot 1 "$CMD_LIM_S" zfs snapshot "$pool/misc@nohold"
    runc "$cf" create 1 "$CMD_LIM_S" zfs create "$pool/nohold"
    runc "$cf" sync 1 "$CMD_LIM_S" zpool sync "$pool"
    until_t "$(awk -v t="$H0" -v w="$CTL_HOLD_S" 'BEGIN { printf "%.3f", t + w }')"
    H1=$(now)
    touch "$WORK/ctl-fill.stop"
    wait_pid "$FILLER" 120 > /dev/null
    sampler_off "$WORK/ctl-sampler.stop"
    "${P[@]}" timeline "$tl" "$H0" "$H1" | grep -E '^txgs_committed' | recall ctl_nh_
    "${P[@]}" cmds "$cf" "$H0" "$H1" | recall ctl_nh_
    ctl ctl_nh_ nocommit ctl3_nocommit_caught
    ctl ctl_nh_ waited ctl4_waited_caught

    step "control of check 4's status: a status that does not return within its limit"
    cf=$OUT/ctl-st-cmds.tsv
    printf 'name\tneeds_sync\tbegan\tran\trc\toutcome\tgone\n' > "$cf"
    H0=$(now)
    runc "$cf" status 0 2 sleep 30
    "${P[@]}" cmds "$cf" "$H0" "$(now)" | recall ctl_st_
    ctl ctl_st_ status ctl4_status_caught

    step "observation: an export of a held pool that nothing uses"
    "$DD" if=/dev/urandom of="$mnt/fill/dirty.bin" bs=1M count=64 status=none
    H0=$(now)
    rec ctlx_hold_begin_s "$(retable ctl "$(table ctl 0 "$FOREVER_MS")")"
    cf=$OUT/ctlx-cmds.tsv
    printf 'name\tneeds_sync\tbegan\tran\trc\toutcome\tgone\n' > "$cf"
    runc "$cf" export 1 "$CMD_LIM_S" zpool export "$pool"
    runc "$cf" status_all 0 "$CMD_LIM_S" zpool status -p
    runc "$cf" list_main 0 "$CMD_LIM_S" zpool list
    until_t "$(awk -v t="$H0" -v w="$CTL_HOLD_S" 'BEGIN { printf "%.3f", t + w }')"
    H1=$(now)
    rec ctlx_release_s "$(retable ctl "$(table ctl 0 0)")"
    watch_left "$cf" 300
    "${P[@]}" cmds "$cf" "$H0" "$H1" | recall ctlx_
    rec ctlx_pool_after "$(lim 30 zpool list -H -o name,health "$pool" 2>&1 | head -n 1)"
    if ! lim 30 zpool list -H "$pool" > /dev/null 2>&1; then
        lim 300 zpool import -d /dev/mapper/m38a-ctl -d "$slog" "$pool" > "$OUT/ctlx-import.log" 2>&1
        rec ctlx_import "rc $?: $(tail -n 1 "$OUT/ctlx-import.log")"
    fi

    step "control of check 1: writes failed (dm-flakey), failmode=continue"
    if [ ! -d /sys/module/dm_flakey ]; then
        rec ctl_err "not run: no dm-flakey"; FAILS=$((FAILS + 1)); return 0
    fi
    lim 30 zpool set failmode=continue "$pool"
    lim 30 zpool events -c > /dev/null 2>&1
    tl=$OUT/ctl-err-timeline.txt
    rm -f "$WORK/ctl-fill.stop"
    sampler_on "$pool" ctl "$tl" "$WORK/ctl-sampler.stop"
    "${P[@]}" filler "$mnt/fill/err.bin" "$OUT/ctl-err-fill.tsv" "$WORK/ctl-fill.stop" 1048576 1073741824 1 0.05 &
    FILLER=$!
    sleep 5
    mark=$(klog_mark)
    H0=$(now)
    s=$(retable ctl "0 ${SECT[ctl]} flakey ${LOOP[ctl]} 0 0 3600 1 error_writes") || s="flakey refused: $s"
    rec ctl_err_flakey_s "$s"
    sleep 15
    H1=$(now)
    rec ctl_err_restore_s "$(retable ctl "$(table ctl 0 0)")"
    lim 60 zpool status -p -s "$pool" > "$OUT/ctl-err-status-before-clear.txt" 2>&1
    sleep 5
    lim 60 zpool clear "$pool" > "$OUT/ctl-err-clear.log" 2>&1
    rec ctl_err_clear "rc $?: $(tail -n 1 "$OUT/ctl-err-clear.log")"
    sleep 10
    touch "$WORK/ctl-fill.stop"
    wait_pid "$FILLER" 60 > /dev/null
    sampler_off "$WORK/ctl-sampler.stop"
    "${P[@]}" filled "$OUT/ctl-err-fill.tsv" "$H0" | recall ctl_err_
    rec ctl_err_app_errors "$(awk -F'\t' '$1 == "ctl_err_fill_errors" { v = $2 } END { print v + 0 }' "$R")"
    "${P[@]}" timeline "$tl" "$H0" "$H1" | grep -E '^(pool_errors_max|pool_states|vdev_states)' | recall ctl_err_
    "${P[@]}" status "$OUT/ctl-err-status-before-clear.txt" | recall ctl_err_before_clear_
    # zpool clear resets the counters: the most they read, sampled or
    # just before the clear.
    rec ctl_err_pool_errors_max "$(awk -F'\t' '$1 == "ctl_err_pool_errors_max" || $1 == "ctl_err_before_clear_errors" { if ($2 + 0 > m) m = $2 + 0 } END { print m + 0 }' "$R")"
    status_rec "$pool" ctl_err_ "$OUT/ctl-err-status.txt"
    rec ctl_err_events "$(events_dump "$OUT/ctl-err-events.txt")"
    klog_rec "$mark" ctl_err_ "$OUT/ctl-err-klog.txt"
    ctl ctl_err_ pool ctl1_pool_caught
    rec ctl_err_app "$("${P[@]}" judge "$R" ctl_err_ app) (not a control: whether the writer saw the errors)"
    lim 60 zpool destroy -f "$pool" > /dev/null 2>&1
    return 0
}

# ------------------------------------------------------------ continue
cont_course() {
    local pool=m38k mnt=$WORK/mnt/m38k slog mode H0 H1 mark tl FILLER s saved=()
    local names=(zfs_deadman_failmode zfs_deadman_ziotime_ms zfs_deadman_synctime_ms zfs_deadman_checktime_ms)
    local n
    for n in "${names[@]}"; do saved+=("$(param "$n")"); done
    rec cont_saved "${names[*]} = ${saved[*]}"
    # For the cleanup, should the course not come to its end.
    for i in "${!names[@]}"; do printf '%s %s\n' "${names[$i]}" "${saved[$i]}"; done > "$WORK/params.saved"
    mkdev cont 16 || { rec cont_setup "FAILED: the device"; return 1; }
    mkslog cont 256 || { rec cont_setup "FAILED: the log device"; return 1; }
    slog=$SLOG
    mkdir -p "$mnt"
    lim 180 zpool create -f -o ashift=12 -o cachefile=none -o failmode=wait -O mountpoint="$mnt" -O compression=off \
        -O atime=off "$pool" /dev/mapper/m38a-cont log "$slog" > "$OUT/cont-create.log" 2>&1 \
        || { rec cont_setup "FAILED: zpool create"; return 1; }
    pool_add "$pool"
    pset zfs_deadman_ziotime_ms 20000
    pset zfs_deadman_synctime_ms 40000
    pset zfs_deadman_checktime_ms 5000
    for mode in wait continue; do
        step "continue course: failmode $mode, writes held $CONT_HOLD_S s"
        pset zfs_deadman_failmode "$mode" || { rec "cont_${mode}" "not run: the write of zfs_deadman_failmode=$mode did not return within 20 s"; continue; }
        rec "cont_${mode}_params" "failmode=$(param zfs_deadman_failmode) ziotime=$(param zfs_deadman_ziotime_ms) synctime=$(param zfs_deadman_synctime_ms) checktime=$(param zfs_deadman_checktime_ms)"
        lim 30 zpool events -c > /dev/null 2>&1
        echo 0 > /proc/spl/kstat/zfs/dbgmsg 2>/dev/null
        tl=$OUT/cont-$mode-timeline.txt
        rm -f "$WORK/cont-fill.stop"
        sampler_on "$pool" cont "$tl" "$WORK/cont-sampler.stop"
        # Paced (about 50 MiB/s), so that it is still writing when the
        # writes are held and goes on until ZFS stops it.
        "${P[@]}" filler "$mnt/$mode.bin" "$OUT/cont-$mode-fill.tsv" "$WORK/cont-fill.stop" 1048576 6442450944 8 0.02 &
        FILLER=$!
        sleep 10
        mark=$(klog_mark)
        H0=$(now)
        rec "cont_${mode}_hold_begin_s" "$(retable cont "$(table cont 0 "$FOREVER_MS")")"
        sleep "$CONT_HOLD_S"
        rec "cont_${mode}_dbgmsg" "$(dbgmsg "$OUT/cont-$mode-dbgmsg.txt")"
        cp /proc/spl/kstat/zfs/arcstats "$OUT/cont-$mode-arcstats-hold.txt" 2>/dev/null
        H1=$(now)
        rec "cont_${mode}_release_s" "$(retable cont "$(table cont 0 0)")"
        sleep 20
        touch "$WORK/cont-fill.stop"
        wait_pid "$FILLER" 120 > /dev/null
        sampler_off "$WORK/cont-sampler.stop"
        "${P[@]}" timeline "$tl" "$H0" "$H1" | recall "cont_${mode}_"
        "${P[@]}" filled "$OUT/cont-$mode-fill.tsv" "$H0" | recall "cont_${mode}_"
        rec "cont_${mode}_events" "$(events_dump "$OUT/cont-$mode-events.txt")"
        klog_rec "$mark" "cont_${mode}_" "$OUT/cont-$mode-klog.txt"
        # What the pool is left in: its health, SUSPENDED, or WEDGED when a
        # pool command does not return (a group's sync waits for a write
        # that never ends, and a command holding the namespace lock waits
        # behind it: every pool command and the parameter write wait too).
        lim 30 zpool list -H -o health "$pool" > "$OUT/cont-$mode-health.txt" 2>&1; s=$?
        if [ "$s" = 124 ]; then
            rec "cont_${mode}_outcome" "WEDGED: zpool list did not return within 30 s; the kernel's blocked tasks: $(klog_hung "$OUT/cont-$mode-klog.txt")"
            rec "cont_${mode}_verify" "skipped: the pool is wedged"
            continue
        fi
        rec "cont_${mode}_outcome" "$(head -n 1 "$OUT/cont-$mode-health.txt") (rc $s)"
        lim 600 zpool scrub -w "$pool" > /dev/null 2>&1
        status_rec "$pool" "cont_${mode}_" "$OUT/cont-$mode-status.txt"
        rec "cont_${mode}_verify" "$(lim 300 "${P[@]}" verify "$mnt/$mode.bin" 2>&1)"
        # An unlink needs a group's sync: on a suspended pool it waits
        # for ever, uninterruptibly.
        lim 60 rm -f "$mnt/$mode.bin" > "$OUT/cont-$mode-rm.log" 2>&1
        rec "cont_${mode}_rm" "rc $?"
    done
    local unset_=""
    for i in "${!names[@]}"; do pset "${names[$i]}" "${saved[$i]}" || unset_+="${names[$i]} "; done
    if [ -n "$unset_" ]; then
        rec cont_restore "FAILED: the write of ${unset_}did not return within 20 s"
    else
        rm -f "$WORK/params.saved"
    fi
    rec cont_restored "$(for n in "${names[@]}"; do printf '%s ' "$(param "$n")"; done)"
    return 0
}

# The control of the limit: a course that ignores TERM and does not end
# within a limit of a few seconds must be cut there, its tasks ended and
# its evidence written.
step "control of the course limit: a course that does not end"
planted() { trap '' TERM; sleep 3600 & wait; }
HANG_COURSE=planted
planted &
limit_wait "$!" 3 hang_evidence; rec ctl_hang_rc "$?"
# shellcheck disable=SC2086  # one pid a word
rec ctl_hang_left "$(left_pids $LIMITED_TREE | wc -l)"
rec ctl_hang_evidence "$(awk -F'\t' '$1 == "hang_planted_evidence" { v = $2 } END { print v + 0 }' "$R")"
ctl ctl_hang_ limit ctl_hang_caught

want main && course main "$MAIN_LIM_S"
want ctl && course ctl "$CTL_LIM_S"
want continue && course continue "$CONT_LIM_S"
rec failures "$FAILS"
[ "$FAILS" = 0 ] || exit 1
exit 0
