#!/usr/bin/env bash
# What a pool does when one request on its device is held for a long
# time: what M3's `cache` policy does to a read that misses the local
# store while object storage does not answer (design §5.1, §9 M3: "ten
# minutes without object storage, under load with the `cache` policy,
# produce no application error and no pool error"). It decides whether
# the daemon needs more than waiting. Observations only: it judges
# nothing. Exit 0 when at least one course ran; 2 when none did (each
# course that could not run says why), or when the machine could not be
# set up.
#
#   held-pool-obs.sh OUT WORK SKYZFSD [COURSES [HOLD_S]]
#
# SKYZFSD is a build of the daemon with its test hooks
# (`serve --hold-one-request`). COURSES is a list in quotes, both if
# left out; HOLD_S is the hold, 660 by default (past
# zfs_deadman_synctime_ms, 600 s by default, and twice
# zfs_deadman_ziotime_ms, 300 s).
#
#   read   a pool with a local log device and a writer in another
#          dataset; a file of 16 MiB, synced; the pool exported and the
#          volume served again with its first data block's first read
#          held; imported (a cold cache), and the file read. Like a
#          read that misses the local store.
#   write  the same pool, served again with the write of one uberblock
#          slot of label 0 held, that of the group a dozen after the
#          export's (the import itself takes about six): the group's
#          sync waits for it, which is where
#          zfs_deadman_synctime_ms applies. Like a write held when the
#          local store is full.
#
# Each course writes, in OUT/results.tsv ("key<TAB>value"): the
# parameters in force, the held request (asked; when the kernel issued
# it to the device and when it completed, by the block trace,
# OUT/<course>-ftrace.txt; and as the application saw it), the
# application's exit and errors and whether the data read back, the
# pool's state before, during (OUT/<course>-timeline.tsv, every 15 s)
# and after, its error
# counters, `zpool events` (OUT/<course>-events.txt, under a limit), a
# scrub after, and the kernel log of the course (I/O errors, timeouts,
# aborts, blocked tasks, ublk and deadman lines).
#
# Meant for a throwaway machine: a course that does not end leaves its
# pool behind. It lives in tests/obs and not tests/kernel so that a
# change to it does not start the kernel rigs, none of which runs it.
set -uo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=tests/lib/gnu-dd.sh
. "$HERE/../lib/gnu-dd.sh"
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
# shellcheck source=tests/lib/net-try.sh
. "$HERE/../lib/net-try.sh"
# shellcheck source=tests/kernel/klog.sh
. "$HERE/../kernel/klog.sh"
# shellcheck source=tests/kernel/blktrace.sh
. "$HERE/../kernel/blktrace.sh"

OUT=${1:?usage: held-pool-obs.sh OUT WORK SKYZFSD [COURSES [HOLD_S]]}
WORK=${2:?work directory}
SKYZFSD=${3:?a test-hooks build of skyzfsd}
COURSES=" ${4:-read write} "
HOLD_S=${5:-660}
[ "$(id -u)" = 0 ] || { echo "needs root" >&2; exit 64; }
[[ $HOLD_S =~ ^[1-9][0-9]*$ ]] || { echo "HOLD_S is a count of seconds: $HOLD_S" >&2; exit 64; }
for c in $COURSES; do
    case $c in read|write) ;; *) echo "not a course: $c (read write)" >&2; exit 64 ;; esac
done
[ -x "$SKYZFSD" ] || { echo "no daemon at $SKYZFSD" >&2; exit 64; }
mkdir -p "$OUT" "$WORK"
OUT=$(cd "$OUT" && pwd)
R=$OUT/results.tsv
: > "$R"
export DEBIAN_FRONTEND=noninteractive

rec() { # key value
    local v=${2//$'\t'/ }
    v=${v//$'\n'/; }
    printf '%s\t%s\n' "$1" "$v" >> "$R"
    printf '== %s: %s\n' "$1" "$v"
}
now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
RUN_DIR=$WORK/run
VOL_BYTES=$((8 << 30))
SLOG_MB=512
SAMPLE_S=15
# The uberblock ring of label 0: 128 KiB in, slots of 4 KiB at ashift
# 12, 32 of them (vdev_impl.h: VDEV_UBERBLOCK_RING; a slot is
# 1 << MIN(MAX(ashift, 10), 13)), the slot of group G being G % 32. The
# held write is the first write covering the slot's first byte; AHEAD:
# how many groups after the export's that slot's group is. A group that
# changes nothing writes no uberblock, and the slot's next write is then
# 32 groups later: the writer keeps every group busy, and the block
# trace says which request was held and when.
UB_RING=$((128 << 10)); UB_SLOT=4096; UB_SLOTS=32; AHEAD=12
# A data block's place on the device: the DVA's offset plus the two
# front labels and the boot block (VDEV_LABEL_START_SIZE, 4 MiB).
LABEL_START=$((4 << 20))

# ------------------------------------------------------------ the volume
SERVE_PID=""; BDEV=""; SLOG=""; POOL=""
serve() { # dir [serve arguments]: SERVE_PID and BDEV, or 1
    local dir=$1 i; shift
    : > "$dir.ready"
    "$SKYZFSD" serve --dir "$dir" --run-dir "$RUN_DIR" "$@" > "$dir.ready" 2>> "$dir.serve.log" &
    SERVE_PID=$!; BDEV=""
    for i in $(seq 1 480); do
        BDEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$dir.ready" | head -n 1)
        [ -n "$BDEV" ] && [ -b "$BDEV" ] && return 0
        kill -0 "$SERVE_PID" 2>/dev/null || { wait "$SERVE_PID"; rec serve_failed "$dir: exit $? $(tail -n 2 "$dir.serve.log")"; return 1; }
        sleep 0.25
    done
    rec serve_failed "$dir: not ready in 120 s"; return 1
}
unserve() { # dir: stop the server, wait up to 60 s, detach the device
    local i
    if [ -n "$SERVE_PID" ]; then
        kill -TERM "$SERVE_PID" 2>/dev/null
        for i in $(seq 1 240); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
        if kill -0 "$SERVE_PID" 2>/dev/null; then rec "unserve_$(basename "$1")" "the server did not stop in 60 s"; else wait "$SERVE_PID" 2>/dev/null; fi
        SERVE_PID=""
    fi
    lim 90 "$SKYZFSD" detach --dir "$1" --run-dir "$RUN_DIR" > /dev/null 2>&1
}
# The daemon's `held` is every request fetched and not yet answered
# (in_flight), not the one request held: the hold itself is read from
# the block trace (hold_trace).
in_flight_now() { lim 30 "$SKYZFSD" status --dir "$1" --run-dir "$RUN_DIR" 2>/dev/null | awk '$1 == "held" { print $2; exit }'; }
mono_s() { python3 -I -c 'import time; print(f"{time.monotonic():.6f}")'; }
# The block trace of one course: only the device's requests that start
# in the 4 MiB up to the held sector (a filter on each event), so that
# it stays small however long the load runs. dev is the kernel's
# dev_t: major << 20 | minor.
hold_trace_on() { # file bdev sector
    local mm e lo
    mm=$(cat "/sys/block/${2#/dev/}/dev") || return 1
    lo=$(( $3 >= 8191 ? $3 - 8191 : 0 ))
    for e in $BLKTRACE_EVENTS; do
        echo "dev == $(( (${mm%%:*} << 20) | ${mm##*:} )) && sector >= $lo && sector <= $3" \
            > "$BLKTRACE_T/events/block/$e/filter" || return 1
    done
    blktrace_on "$1"
}
hold_trace_off() {
    local e
    blktrace_off
    for e in $BLKTRACE_EVENTS; do echo 0 > "$BLKTRACE_T/events/block/$e/filter" 2>/dev/null; done
}
# The held request in the trace: the first issue of the kind (R or W in
# its rwbs) whose sectors cover the held one, and the first completion
# of the same kind and sectors after it. Prints "ISSUE COMPLETE SECTORS" in
# seconds from T0 (the trace's clock, mono), `-` for one not seen.
hold_times() { # trace sector R|W t0 -> "ISSUE COMPLETE SECTORS REQUESTS" (REQUESTS: issues in the trace)
    python3 -I - "$@" <<'PY'
import re, sys
path, sector, op, t0 = sys.argv[1], int(sys.argv[2]), sys.argv[3], float(sys.argv[4])
pat = re.compile(r'\s(\d+\.\d+): (block_rq_issue|block_rq_complete): \d+,\d+ (\S+) .*?\(\S*\) (\d+) \+ (\d+)')
issue = done = None
issues = 0
for line in open(path, errors='replace'):
    m = pat.search(line)
    if not m:
        continue
    ts, ev, rwbs, start, n = float(m.group(1)), m.group(2), m.group(3), int(m.group(4)), int(m.group(5))
    issues += ev == 'block_rq_issue'
    if issue is None:
        if ev == 'block_rq_issue' and op in rwbs and start <= sector < start + n:
            issue = (ts, start, n)
    elif done is None and ev == 'block_rq_complete' and op in rwbs and (start, n) == issue[1:]:
        done = ts
fmt = lambda t: '-' if t is None else f'{t - t0:.1f}'
print(fmt(issue and issue[0]), fmt(done), f'{issue[1]}+{issue[2]}' if issue else '-', issues)
PY
}
pool_state() { cat "/proc/spl/kstat/zfs/$1/state" 2>/dev/null || echo unknown; }
pool_txg() { awk 'NR > 2 { t = $1 } END { print t + 0 }' "/proc/spl/kstat/zfs/$1/txgs" 2>/dev/null; }
pool_errors() { # "read r write w checksum c; errors: ..." or why not
    local rc=0
    lim 60 zpool status -p "$1" > "$OUT/status.tmp" 2>&1 || rc=$?
    [ "$rc" = 124 ] && { echo "zpool status did not answer in 60 s"; return; }
    [ "$rc" = 0 ] || { echo "zpool status failed with $rc"; return; }
    awk '$2 ~ /^(ONLINE|DEGRADED|FAULTED|UNAVAIL|REMOVED|SUSPENDED)$/ && NF >= 5 { r += $3; w += $4; c += $5 }
         /^ *state:/ { st = $2 } /^errors:/ { sub(/^errors: */, ""); err = $0 }
         /^ *scan:/ { sub(/^ *scan: */, ""); scan = $0 }
         END { printf "state %s, vdev read %d write %d checksum %d; scan: %s; errors: %s", st, r, w, c, scan, err }' "$OUT/status.tmp"
}
events_count() { # lines of `zpool events -H`, of every pool, under a limit
    local n
    n=$(lim 20 zpool events -H 2>/dev/null | head -n 100000 | wc -l)
    echo "${n:-none}"
}
# A small load beside the held request: 1 MiB files, each written and
# fsynced, in a dataset of its own; one line per file that returned.
writer() { # dir record log stop
    local n=0
    while [ ! -e "$4" ] && [ ! -e "$WORK/stop-all" ]; do
        if "$DD" if=/dev/urandom of="$1/w.$((n % 32))" bs=1M count=1 conv=fsync status=none 2>> "$3"; then
            echo "$n $(date +%s)" >> "$2"
        else
            echo "write $n failed at $(date +%s)" >> "$3"
        fi
        n=$((n + 1))
    done
}
job_end() { # pid seconds: 1 if it did not end; it is then left behind
    local i=0
    while kill -0 "$1" 2>/dev/null && [ "$i" -lt $(($2 * 4)) ]; do sleep 0.25; i=$((i + 1)); done
    kill -0 "$1" 2>/dev/null && return 1
    wait "$1" 2>/dev/null
    return 0
}

# shellcheck disable=SC2317,SC2329  # reached through the trap
cleanup() {
    set +e
    hold_trace_off
    touch "$WORK/stop-all"
    [ -z "$POOL" ] || [ "$(pool_state "$POOL")" != ONLINE ] || lim 60 zpool export -f "$POOL" > /dev/null 2>&1
    [ -z "$SERVE_PID" ] || kill -TERM "$SERVE_PID" 2>/dev/null
    [ -z "$SLOG" ] || losetup -d "$SLOG" 2>/dev/null
    dmesg > "$OUT/dmesg.txt" 2>/dev/null
    [ -z "${HUNG_WAS:-}" ] || echo "$HUNG_WAS" > /proc/sys/kernel/hung_task_warnings 2>/dev/null
    chmod -R a+rX "$OUT"
}
trap cleanup EXIT

# ------------------------------------------------------------ setup
rec kernel "$(uname -r)"
# shellcheck disable=SC1091
rec os "$(. /etc/os-release && echo "$PRETTY_NAME")"
HUNG_WAS=$(cat /proc/sys/kernel/hung_task_warnings 2>/dev/null)
echo -1 > /proc/sys/kernel/hung_task_warnings 2>/dev/null
rec hung_task "timeout $(cat /proc/sys/kernel/hung_task_timeout_secs 2>/dev/null || echo unreadable) s, warnings ${HUNG_WAS:-unreadable}, set to $(cat /proc/sys/kernel/hung_task_warnings 2>/dev/null) for the run"
# shellcheck disable=SC2317,SC2329  # run through net_try
setup_packages() { apt-get update && apt-get install -y --no-install-recommends zfsutils-linux util-linux python3; }
net_try setup_packages > "$OUT/apt.log" 2>&1 || { rec setup "zfsutils-linux not installed: $(net_why "$OUT/apt.log")"; exit 2; }
[ -e /dev/ublk-control ] || modprobe ublk_drv 2>> "$OUT/apt.log" || {
    net_try apt-get install -y --no-install-recommends "linux-modules-extra-$(uname -r)" >> "$OUT/apt.log" 2>&1
    modprobe ublk_drv 2>> "$OUT/apt.log" || { rec setup "no ublk driver"; exit 2; }
}
modprobe zfs 2>> "$OUT/apt.log" || { rec setup "modprobe zfs failed"; exit 2; }
rec zfs "module $(cat /sys/module/zfs/version 2>/dev/null), $(zfs version 2>&1 | head -n 1)"
for p in /sys/module/zfs/parameters/zfs_deadman_* /sys/module/zfs/parameters/zfs_txg_timeout \
         /sys/module/zfs/parameters/zfs_dirty_data_max; do
    [ -e "$p" ] && rec "param_$(basename "$p")" "$(cat "$p")"
done
rec hold_s "$HOLD_S"

# course: prepare a pool on a new volume, with a file TARGET synced, and
# export it. VOL, POOL, SLOG set; 1 if it could not.
prepare() {
    local name=$1
    VOL=$WORK/vol-$name; POOL=skzh-$name
    lim 60 "$SKYZFSD" create --dir "$VOL" --size "$VOL_BYTES" > /dev/null 2>> "$OUT/$name-setup.log" || { rec "${name}_setup" "create failed"; return 1; }
    serve "$VOL" || return 1
    truncate -s "${SLOG_MB}M" "$WORK/$name.slog"
    SLOG=$(losetup --find --show "$WORK/$name.slog")
    mkdir -p "$WORK/mnt/$POOL"
    lim 180 zpool create -f -o ashift=12 -o cachefile=none -o failmode=wait \
        -O mountpoint="$WORK/mnt/$POOL" -O compression=off -O atime=off "$POOL" "$BDEV" log "$SLOG" \
        >> "$OUT/$name-setup.log" 2>&1 || { rec "${name}_setup" "zpool create failed: $(tail -n 1 "$OUT/$name-setup.log")"; return 1; }
    if ! { lim 60 zfs create "$POOL/data" && lim 60 zfs create "$POOL/load"; }; then rec "${name}_setup" "zfs create failed"; return 1; fi
    "$DD" if=/dev/urandom of="$WORK/$name.target" bs=1M count=16 status=none
    sha256sum < "$WORK/$name.target" | cut -d' ' -f1 > "$WORK/$name.sum"
    if ! { cp "$WORK/$name.target" "$WORK/mnt/$POOL/data/target" && lim 120 sync -f "$WORK/mnt/$POOL/data/target" &&
           lim 120 zpool sync "$POOL"; }; then
        rec "${name}_setup" "the file was not written"; return 1
    fi
    OBJ=$(stat -c %i "$WORK/mnt/$POOL/data/target")
    lim 120 zpool export "$POOL" >> "$OUT/$name-setup.log" 2>&1 || { rec "${name}_setup" "export failed"; return 1; }
    # The pool is found by a search of /dev (the volume and the log).
    lim 300 zdb -e -p /dev -ddddd "$POOL/data" "$OBJ" > "$OUT/$name-zdb.txt" 2>&1
    lim 120 zdb -e -p /dev -u "$POOL" > "$OUT/$name-zdb-u.txt" 2>&1
    unserve "$VOL"
    return 0
}

# The byte whose first read is held: the target's first L0 block, its
# second 4 KiB (zdb's offset is in bytes; + 4096 keeps the byte inside
# the block whatever the request's alignment, and the block must be
# larger than that: 128 KiB at the default recordsize).
read_offset() {
    python3 -I - "$OUT/$1-zdb.txt" "$LABEL_START" <<'PY'
import re, sys
for line in open(sys.argv[1], errors='replace'):
    m = re.search(r'\bL0\s+(\d+):([0-9a-f]+):([0-9a-f]+)', line)
    if m:
        if m.group(1) != '0':
            sys.exit(f'the first L0 block is on vdev {m.group(1)}, not the data device')
        if int(m.group(3), 16) <= 4096:
            sys.exit(f'the first L0 block is {int(m.group(3), 16)} bytes: no second 4 KiB to hold')
        print(int(m.group(2), 16) + int(sys.argv[2]) + 4096)
        break
else:
    sys.exit('zdb named no L0 block of the file')
PY
}
ub_txg() { sed -n 's/^[[:space:]]*txg = \([0-9]*\).*/\1/p' "$OUT/$1-zdb-u.txt" | head -n 1; }

# course hold-argument: serve with the hold, import, run the load and
# the application, sample, and record.
course() {
    local name=$1 hold=$2 t0 t_imp i h reader rc st writer_pid mark app_rc app_ms sector op m0 is=- ds=- rq=- nreq=0 why ran=0
    mark=$(klog_mark)
    sector=$(( ${hold##*:} / 512 ))
    op=$( [ "$name" = read ] && echo R || echo W )
    serve "$VOL" --hold-one-request "$hold" || return 1
    rec "${name}_hold" "--hold-one-request $hold on $BDEV, io_timeout $(cat "/sys/block/${BDEV#/dev/}/queue/io_timeout" 2>/dev/null || echo unreadable) ms"
    why=$(blktrace_ready) || { rec "${name}_course" "no block trace: $why"; return 1; }
    hold_trace_on "$OUT/$name-ftrace.txt" "$BDEV" "$sector" || { rec "${name}_course" "the block trace could not be set"; hold_trace_off; return 1; }
    lim 60 zpool events -c > /dev/null 2>&1
    t0=$(now_ms)
    # The import runs under its own limit: a write held during it holds it.
    lim $((HOLD_S + 300)) zpool import -d "$BDEV" -d "$SLOG" "$POOL" > "$OUT/$name-import.log" 2>&1; rc=$?
    t_imp=$(( $(now_ms) - t0 ))
    rec "${name}_import" "exit $rc after $t_imp ms; state $(pool_state "$POOL"); txg $(pool_txg "$POOL")"
    [ "$rc" = 0 ] || { hold_trace_off; return 1; }
    rec "${name}_pool_before" "$(pool_errors "$POOL")"
    : > "$WORK/$name.wrec"; : > "$WORK/$name.wlog"; rm -f "$WORK/$name.stop"
    writer "$WORK/mnt/$POOL/load" "$WORK/$name.wrec" "$WORK/$name.wlog" "$WORK/$name.stop" &
    writer_pid=$!
    if [ "$name" = read ]; then
        # The application: read the file through the dataset.
        ( t=$(now_ms); "$DD" if="$WORK/mnt/$POOL/data/target" of="$WORK/$name.got" bs=1M status=none 2> "$WORK/$name.app.err"
          echo "$? $(( $(now_ms) - t ))" > "$WORK/$name.app" ) &
        reader=$!
    else
        reader=""
    fi
    # held: the held request issued and not completed, by the trace;
    # in_flight: the daemon's count of requests fetched and not answered.
    printf 't_s\tstate\theld\tin_flight\tevents\ttxg\twrites_done\twrite_errors\n' > "$OUT/$name-timeline.tsv"
    t0=$(now_ms); m0=$(mono_s)
    for i in $(seq 1 $(( (HOLD_S + 600) / SAMPLE_S ))); do
        read -r is ds rq nreq < <(hold_times "$OUT/$name-ftrace.txt" "$sector" "$op" "$m0") || { is=-; ds=-; rq=-; nreq=0; }
        h=$(in_flight_now "$VOL"); st=$(pool_state "$POOL")
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' $(( ($(now_ms) - t0) / 1000 )) "$st" \
            "$( [ "$is" != - ] && [ "$ds" = - ] && echo 1 || echo 0)" "${h:-none}" "$(events_count)" \
            "$(pool_txg "$POOL")" "$(wc -l < "$WORK/$name.wrec")" "$(grep -c failed "$WORK/$name.wlog")" >> "$OUT/$name-timeline.tsv"
        # Done: the held request completed, and the application (if any)
        # ended; or nothing was held within 300 s.
        if [ "$ds" != - ] && { [ -z "$reader" ] || ! kill -0 "$reader" 2>/dev/null; }; then break; fi
        if [ "$is" = - ] && [ $(( $(now_ms) - t0 )) -gt 300000 ]; then break; fi
        sleep "$SAMPLE_S"
    done
    # The last word on the hold, from the whole trace, once the trace
    # is off and what was still buffered is in the file.
    hold_trace_off
    read -r is ds rq nreq < <(hold_times "$OUT/$name-ftrace.txt" "$sector" "$op" "$m0") || { is=-; ds=-; rq=-; nreq=0; }
    if [ "${nreq:-0}" = 0 ]; then
        # A trace with no request in its window says nothing about the
        # hold: the course's own error, and the course does not count.
        rec "${name}_held" "the block trace saw no request in its window: the course's own error, not counted as run"
        ran=3
    elif [ "$is" = - ]; then
        rec "${name}_held" "never issued to the device in 300 s, by the block trace ($nreq requests traced)"
    elif [ "$ds" = - ]; then
        rec "${name}_held" "issued at $is s after the sampling began (sectors $rq), not completed by its end, by the block trace ($nreq requests traced)"
    else
        rec "${name}_held" "issued at $is s and completed at $ds s after the sampling began (sectors $rq): $(python3 -I -c "print(f'{$ds - $is:.1f}')") s, by the block trace ($nreq requests traced)"
    fi
    if [ -n "$reader" ]; then
        job_end "$reader" 120 || rec "${name}_app" "the reader had not ended 120 s after the sampling"
        read -r app_rc app_ms < "$WORK/$name.app" 2>/dev/null || { app_rc=none; app_ms=0; }
        rec "${name}_app" "the file read exited $app_rc after $((app_ms / 1000)) s; its data $( [ "$(sha256sum < "$WORK/$name.got" 2>/dev/null | cut -d' ' -f1)" = "$(cat "$WORK/$name.sum")" ] && echo 'matches what was written' || echo 'DIFFERS from what was written'); stderr: $(head -c 300 "$WORK/$name.app.err")"
    fi
    touch "$WORK/$name.stop"
    job_end "$writer_pid" 120 || rec "${name}_writer" "the writer had not ended 120 s after it was told to stop"
    rec "${name}_writer" "$(wc -l < "$WORK/$name.wrec") files written and fsynced, $(grep -c failed "$WORK/$name.wlog") failed; longest gap between two returns $(awk 'NR > 1 && $2 - p > g { g = $2 - p } { p = $2 } END { print g + 0 }' "$WORK/$name.wrec") s; stderr: $(grep -v '^write' "$WORK/$name.wlog" | head -c 300)"
    rec "${name}_pool_after" "$(pool_errors "$POOL"); kstat state $(pool_state "$POOL")"
    lim 60 zpool events -v 2> /dev/null | head -n 20000 > "$OUT/$name-events.txt"
    rec "${name}_events" "$(grep -c '^[A-Z][a-z][a-z] ' "$OUT/$name-events.txt") events; classes: $(sed -n 's/^[A-Za-z]\{3\} [0-9 ]\{2\} [0-9]\{4\} [0-9:.]* *\([a-z][a-z._]*\).*/\1/p' "$OUT/$name-events.txt" | sort | uniq -c | sort -rn | tr -s ' \n' ' ')"
    lim $((HOLD_S + 300)) zpool scrub -w "$POOL" > "$OUT/$name-scrub.log" 2>&1; rc=$?
    rec "${name}_scrub" "exit $rc; $(pool_errors "$POOL")"
    if ! klog_since "$mark" > "$OUT/$name-dmesg.log"; then
        rec "${name}_kernel_log" "the rig's marker is gone from the kernel log: none for this course"
    else
        rec "${name}_kernel_log" "$(wc -l < "$OUT/$name-dmesg.log") lines; I/O errors, timeouts, aborts: $(klog_bad "$OUT/$name-dmesg.log"); tasks reported blocked: $(klog_hung "$OUT/$name-dmesg.log"); ublk lines: $(grep -ci ublk "$OUT/$name-dmesg.log"); deadman or zio lines: $(grep -ciE 'deadman|zio' "$OUT/$name-dmesg.log")"
    fi
    lim 120 zpool export "$POOL" > /dev/null 2>&1 || rec "${name}_export" "export failed or did not answer"
    unserve "$VOL"
    losetup -d "$SLOG" 2>/dev/null; SLOG=""; POOL=""
    return "$ran"
}

# A course that ended early: its pool exported if it can be, its
# server stopped, its log device let go.
finish() {
    hold_trace_off
    [ -z "$POOL" ] || [ "$(pool_state "$POOL")" != ONLINE ] || lim 120 zpool export -f "$POOL" > /dev/null 2>&1
    unserve "$VOL"
    [ -z "$SLOG" ] || losetup -d "$SLOG" 2>/dev/null
    SLOG=""; POOL=""
}

RAN=0
for c in $COURSES; do
    printf '\n######## %s\n' "$c"
    prepare "$c" || { rec "${c}_course" "not run: its setup failed"; finish; continue; }
    if [ "$c" = read ]; then
        off=$(read_offset read 2>&1) || { rec read_course "not run: $off"; finish; continue; }
        rec read_target "object $OBJ of $POOL/data, first L0 block's byte $off on the device"
        course read "$HOLD_S:read:$off"; rc=$?
        case $rc in 0) RAN=$((RAN + 1)) ;; 3) ;; *) rec read_course "ended early"; finish ;; esac
    else
        txg=$(ub_txg write)
        [ -n "$txg" ] || { rec write_course "not run: zdb -u named no txg"; finish; continue; }
        slot=$(( (txg + AHEAD) % UB_SLOTS ))
        off=$(( UB_RING + slot * UB_SLOT ))
        rec write_target "uberblock slot $slot of label 0 (byte $off), the slot of group $((txg + AHEAD)); the export's group was $txg"
        course write "$HOLD_S:write:$off"; rc=$?
        case $rc in 0) RAN=$((RAN + 1)) ;; 3) ;; *) rec write_course "ended early"; finish ;; esac
    fi
done
rec courses_run "$RAN of $(echo "$COURSES" | wc -w)"
[ "$RAN" -gt 0 ] || exit 2
exit 0
