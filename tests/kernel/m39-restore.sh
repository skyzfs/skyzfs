#!/usr/bin/env bash
# M3.9's exit run, the restore courses crst and chhalf (design §9, M3's
# first two criteria). m39_restore.py judges what this leaves in OUT.
#
#   sudo env SKYZFSD=... AGENT=... LAUNCHER=... REGUID=... M39_BUCKET=B \
#       AWS_ACCESS_KEY_ID=... AWS_SECRET_ACCESS_KEY=... \
#       tests/kernel/m39-restore.sh OUT WORK
#
# Sources. One volume per size of M39R_SIZES (GiB, sparse), made with its
# uploads, its pool loaded with pgbench -i -s M39R_SCALE (the same data at
# every size), drained, published by the real agent (`skyzfs-agent
# publish`), exported and stopped (seed-sN/, publish-sN/).
#
# crst: the mount time of the product restore path. For each size, rep
# 1..M39R_REPS and each delay of M39R_DELAYS (netem on MinIO,
# tests/bench/minio.sh delay): `skyzfs-agent restore` of the published
# snapshot into a new clone, on a cold cache (a new clone, the page cache
# dropped, a pool the ARC has never seen), then a read of a file of the
# restored dataset (PG_VERSION). mount_ns is from the restore's start to
# that read's end (crst/cSIZE-DELAY-REP/leg.tsv). The status after gives
# the blocks fetched (cache_filled), the agent's steps the import's time.
#
# chhalf: half the hydrated tpcb throughput within 5 min at a 10 ms
# origin, on the volume of M39R_HH_GB (M39R_HH_FALLBACK_GB where the disk
# cannot hold a promoted image of M39R_HH_GB; chhalf/plan.tsv says why).
#  - ref-a, ref-b: the reference, before and after the cold legs. The
#    source volume served complete (no cache) at 0 ms, its pool imported,
#    postgres started, M39R_REF_WARM_S of tpcb not counted, then
#    M39R_REF_S of tpcb (its tps is the bracket's figure).
#  - hyd: `skyzfs-agent restore --hydrate=M39R_HH_RATE` (128, the rate the
#    criterion is judged at; another rate reads INFO) at 10 ms on a cold
#    cache, postgres started on the restored pool, tpcb for M39R_COLD_S
#    with a progress line a second (epoch times). t=0 is the restore's
#    start.
#  - nohyd: the same with no --hydrate (INFO).
#
# chsweep: chhalf's method with one cold leg per rate of M39R_SWEEP_RATES
# (swRATE, --hydrate=RATE) between the brackets, in chsweep/. INFO for its
# throughput only: a leg whose restore ended non-zero, whose file was not
# read, or whose pgbench failed is FAILED. Not in the default courses:
# M39R_COURSES=chsweep.
#
# Every cold leg logs a sample of its transactions (pgbench -l
# --sampling-rate M39R_TXLOG_RATE: latency and end time of each, txlog.gz)
# for the foreground's latency while the walk runs and after it.
# The cache volume's status is polled every 2 s (the walk's rate, the
# promotion).
#
# Postgres and the ARC as the pilot (tests/kernel/m39-pilot.sh) and the
# benchmark: postgres in a cgroup of memory.max M39R_PG_MEM, shared_buffers
# M39R_SHARED_BUFFERS, the ARC capped at the difference.
#
# A step of the rig that fails is a line of OUT/phase-errors.tsv and the
# script ends 2; the verdicts are the judge's. A failed restore or an
# application error is recorded for the judge, not as the rig's error.
set -uo pipefail

OUT=${1:?usage: m39-restore.sh OUT WORK}
WORK=${2:?usage: m39-restore.sh OUT WORK}
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
# shellcheck source=/dev/null
. "$REPO/tests/lib/lim.sh"
# skz_plain_create: the choice of encryption (--no-encryption) of a
# create with --endpoint, where the build offers it (M4.5f10).
# shellcheck source=/dev/null
. "$REPO/tests/lib/skz-plain.sh"
MINIO_SH=$REPO/tests/bench/minio.sh
PILOT_PY=$HERE/m39_pilot.py

for v in SKYZFSD AGENT LAUNCHER REGUID; do
    [ -x "${!v:-}" ] || { echo "m39-restore.sh needs $v, an executable" >&2; exit 64; }
done
[ -n "${M39_BUCKET:-}" ] || { echo "m39-restore.sh needs M39_BUCKET" >&2; exit 64; }
[ "$(id -u)" = 0 ] || { echo "m39-restore.sh runs as root" >&2; exit 64; }
[[ $WORK == /* && $OUT == /* ]] || { echo "OUT and WORK are absolute paths" >&2; exit 64; }

ENDPOINT=${M39_ENDPOINT:-http://127.0.0.1:9000}
SIZES=${M39R_SIZES:-4 16 64}
SIZES=${SIZES//,/ }
DELAYS=${M39R_DELAYS:-10 0}
DELAYS=${DELAYS//,/ }
REPS=${M39R_REPS:-5}
SCALE=${M39R_SCALE:-100}
CLIENTS=${M39R_CLIENTS:-8}
JOBS=${M39R_JOBS:-4}
PG_MEM=${M39R_PG_MEM:-1G}
SHARED_BUFFERS=${M39R_SHARED_BUFFERS:-256MB}
HH_GB=${M39R_HH_GB:-64}
HH_FALLBACK_GB=${M39R_HH_FALLBACK_GB:-16}
HH_MARGIN_GB=${M39R_HH_MARGIN_GB:-12}
HH_RATE=${M39R_HH_RATE:-128}
HH_DELAY=${M39R_HH_DELAY:-10}
REF_WARM_S=${M39R_REF_WARM_S:-60}
REF_S=${M39R_REF_S:-120}
COLD_S=${M39R_COLD_S:-420}
GUARD_GB=${M39R_GUARD_GB:-6}
SEED_LIMIT_S=${M39R_SEED_LIMIT_S:-1800}
MINIO_DIR=${M39_MINIO_DIR:-}
SWEEP_RATES=${M39R_SWEEP_RATES:-64 128 256}
SWEEP_RATES=${SWEEP_RATES//,/ }
TXLOG_RATE=${M39R_TXLOG_RATE:-0.1}
COURSES=${M39R_COURSES:-crst chhalf}
COURSES=${COURSES//,/ }
for v in REPS SCALE CLIENTS JOBS HH_GB HH_FALLBACK_GB HH_MARGIN_GB HH_RATE HH_DELAY REF_WARM_S REF_S COLD_S \
    GUARD_GB SEED_LIMIT_S; do
    [[ ${!v} =~ ^[0-9]+$ ]] || { echo "$v is a whole number: '${!v}'" >&2; exit 64; }
done
for v in $SIZES $DELAYS; do [[ $v =~ ^[0-9]+$ ]] || { echo "M39R_SIZES/M39R_DELAYS: '$v'" >&2; exit 64; }; done
for v in $COURSES; do [[ $v == crst || $v == chhalf || $v == chsweep ]] || { echo "M39R_COURSES: '$v'" >&2; exit 64; }; done
for v in $SWEEP_RATES; do [[ $v =~ ^[1-9][0-9]*$ ]] || { echo "M39R_SWEEP_RATES: '$v'" >&2; exit 64; }; done
[[ $TXLOG_RATE =~ ^(0\.[0-9]+|1)$ ]] || { echo "M39R_TXLOG_RATE is a fraction (0.1): '$TXLOG_RATE'" >&2; exit 64; }
[ "$REPS" -ge 1 ] && [ "$REPS" -le 9 ] || { echo "M39R_REPS is 1 to 9" >&2; exit 64; }
export AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID:-minioadmin}
export AWS_SECRET_ACCESS_KEY=${AWS_SECRET_ACCESS_KEY:-minioadmin}
export AWS_REGION=${AWS_REGION:-us-east-1}

RUN=$WORK/run
CRUN=$WORK/crun
ALTS=$WORK/alts
SOCK=$WORK/sock
PGLOG=$WORK/pglog/pg.log
CGROUP=/sys/fs/cgroup/m39r-pg
PGU=postgres

mkdir -p "$OUT" "$WORK"
chmod 0755 "$WORK"
id -u "$PGU" > /dev/null 2>&1 || { echo "no user $PGU (the postgresql package makes it)" >&2; exit 64; }
mkdir -p "$RUN" "$CRUN" "$SOCK" "$WORK/pglog"
chown "$PGU" "$SOCK" "$WORK/pglog"
rm -rf -- "$ALTS"
mkdir -m 0700 "$ALTS"
: > "$OUT/marks.tsv"
: > "$OUT/phase-errors.tsv"
: > "$OUT/log.txt"

log() { echo "m39r $(date +%T) $*" | tee -a "$OUT/log.txt" >&2; }
mark() { printf '%s\t%s\n' "$1" "$(date +%s%3N)" >> "$OUT/marks.tsv"; }
now_ms() { date +%s%3N; }
FAILED=""
phase_fail() {
    printf '%s\t%s\n' "$1" "$2" >> "$OUT/phase-errors.tsv"
    log "PHASE $1 FAILED: $2"
    FAILED=1
    return 1
}
want() { [[ " $COURSES " == *" $1 "* ]]; }
free_bytes() { df -B1 --output=avail "$WORK" | tail -n 1 | tr -d ' '; }
dfline() { printf '%s\t%s\n' "$1" "$(free_bytes)" >> "$OUT/free.tsv"; }
cold_caches() { sync; echo 3 > /proc/sys/vm/drop_caches; }

# ------------------------------------------------------------ postgres
if command -v pg_ctl > /dev/null; then
    PG_BIN=$(dirname "$(command -v pg_ctl)")
else
    PG_BIN=$(printf '%s\n' /usr/lib/postgresql/*/bin | sort -V | tail -n 1)
fi
[ -x "$PG_BIN/pg_ctl" ] || { echo "no PostgreSQL server binaries (pg_ctl)" >&2; exit 64; }
PGBENCH=$PG_BIN/pgbench
[ -x "$PGBENCH" ] || PGBENCH=$(command -v pgbench)
as_pg() { runuser -u "$PGU" -- "$@"; }
PGDATA=""
PG_UP=""
pg_conf() {
    cat >> "$PGDATA/postgresql.conf" << EOF
listen_addresses = ''
unix_socket_directories = '$SOCK'
shared_buffers = $SHARED_BUFFERS
checkpoint_timeout = 60s
max_wal_size = 2GB
min_wal_size = 256MB
wal_compression = off
synchronous_commit = on
autovacuum = on
track_io_timing = on
log_checkpoints = on
logging_collector = off
full_page_writes = off
wal_init_zero = off
wal_recycle = off
EOF
}
# Postgres in its own cgroup, the postmaster's tree moved in after the
# start (as the benchmark and the pilot).
pg_start() {
    lim 600 runuser -u "$PGU" -- "$PG_BIN/pg_ctl" -D "$PGDATA" -l "$PGLOG" -t 590 start -w > /dev/null || return 1
    PG_UP=1
    local p
    for p in $(pgrep -u "$PGU" postgres); do echo "$p" > "$CGROUP/cgroup.procs" 2> /dev/null || true; done
}
pg_stop() {
    [ -n "$PG_UP" ] || return 0
    lim 300 runuser -u "$PGU" -- "$PG_BIN/pg_ctl" -D "$PGDATA" stop -m fast -w > /dev/null 2>&1 || {
        log "pg_ctl stop failed or passed 300 s"
        pkill -9 -u "$PGU" postgres || true
    }
    PG_UP=""
}
# FILE SECONDS [OPTION...]: tpcb-like, a progress line a second with its
# epoch time.
pgb_ts() {
    local f=$1 t=$2
    shift 2
    as_pg "$PGBENCH" -h "$SOCK" -c "$CLIENTS" -j "$JOBS" -T "$t" -P 1 --progress-timestamp "$@" bench > "$f" 2>&1
}

# --------------------------------------------------------------- serve
SERVE_PID=""; DEV=""; SERVE_LABEL=""
serve_up() {
    local label=$1 vol=$2 _i
    shift 2
    echo "serve --dir $vol --run-dir $RUN $*" > "$OUT/serve-$label.args"
    "$SKYZFSD" serve --dir "$vol" --run-dir "$RUN" "$@" > "$OUT/serve-$label.out" 2> "$OUT/serve-$label.err" &
    SERVE_PID=$!; SERVE_LABEL=$label; DEV=""
    for _i in $(seq 1 480); do
        DEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$OUT/serve-$label.out" | head -n 1)
        [ -z "$DEV" ] || [ ! -b "$DEV" ] || break
        DEV=""
        if ! kill -0 "$SERVE_PID" 2> /dev/null; then
            wait "$SERVE_PID"; echo "$?" > "$OUT/serve-$label.rc"
            SERVE_PID=""
            return 1
        fi
        sleep 0.25
    done
    [ -n "$DEV" ] || return 1
    mark "serve-$label-ready"
}
serve_down() {
    local _i rc
    [ -n "$SERVE_PID" ] || return 0
    kill -TERM "$SERVE_PID" 2> /dev/null || true
    for _i in $(seq 1 720); do kill -0 "$SERVE_PID" 2> /dev/null || break; sleep 0.25; done
    if kill -0 "$SERVE_PID" 2> /dev/null; then
        log "serve $SERVE_LABEL had not stopped 180 s after SIGTERM: -9"
        kill -9 "$SERVE_PID" 2> /dev/null || true
    fi
    wait "$SERVE_PID"; rc=$?
    echo "$rc" > "$OUT/serve-$SERVE_LABEL.rc"
    mark "serve-$SERVE_LABEL-end"
    SERVE_PID=""; DEV=""
    return 0
}
status() { lim 20 "$SKYZFSD" status --dir "$1" --run-dir "$2"; }
sget() { sed -n "s/^$1 //p" <<< "$2" | head -n 1; }
drain() {
    local t0=$SECONDS st=""
    while [ $((SECONDS - t0)) -lt "$4" ]; do
        st=$(status "$1" "$2" 2> /dev/null) || st=""
        if grep -q '^upload_state idle' <<< "$st" && grep -qx 'cuts_held 0' <<< "$st"; then
            { echo "seconds $((SECONDS - t0))"; echo "$st"; } > "$3"; return 0
        fi
        sleep 1
    done
    { echo "seconds $((SECONDS - t0)) NOT DRAINED"; echo "$st"; } > "$3"
    return 1
}

# -------------------------------------------------------------- poller
POLL_PID=""; POLL_STOP=""
# FILE VOL RUNDIR EVERY [IMAGE]: the pilot's poller in the background.
poll_start() {
    local img=()
    [ -z "${5:-}" ] || img=(--image "$5")
    POLL_STOP=$1.stop
    rm -f "$POLL_STOP"
    python3 -I "$PILOT_PY" poll --skyzfsd "$SKYZFSD" --dir "$2" --run-dir "$3" --out "$1" --every "$4" \
        --stop "$POLL_STOP" --df "$WORK" "${img[@]}" 2>> "$OUT/poll.err" &
    POLL_PID=$!
}
poll_stop() {
    [ -n "$POLL_PID" ] || return 0
    touch "$POLL_STOP"
    # shellcheck disable=SC2016 # the inner shell expands $1
    lim 60 sh -c 'while kill -0 "$1" 2>/dev/null; do sleep 0.2; done' sh "$POLL_PID" || kill -9 "$POLL_PID" 2> /dev/null
    wait "$POLL_PID" 2> /dev/null
    POLL_PID=""
}

store_delay() { bash "$MINIO_SH" delay "$1"; }

# ---------------------------------------------------------------- pools
LOGLOOPS=()
pool_of() { echo "m39$1"; }
# PREFIX: the pool's devices as links in WORK/PREFIX-devs.
devlinks() {
    rm -rf -- "${WORK:?}/$1-devs"
    mkdir -p "$WORK/$1-devs"
    ln -s "$DEV" "$WORK/$1-devs/data"
    ln -s "$(cat "$WORK/$1-logloop")" "$WORK/$1-devs/log"
}
pool_export() {
    local rc=0
    lim 300 zpool export "$1" > /dev/null 2>&1 || rc=$?
    echo "$rc"
}

facts() {
    {
        echo "nproc $(nproc)"
        awk '/^(MemTotal|MemAvailable|SwapTotal):/ {print $1, $2 * 1024}' /proc/meminfo
        df -B1 --output=target,size,avail / | tail -n 1 | awk '{print "df", $1, $2, $3, "root"}'
        df -B1 --output=target,size,avail "$WORK" | tail -n 1 | awk '{print "df", $1, $2, $3, "WORK"}'
        echo "kernel $(uname -r)"
        echo "machine $(uname -m)"
        echo "cpu $(awk -F': ' '/^model name/ {print $2; exit}' /proc/cpuinfo)"
        echo "zfs $(zfs version 2> /dev/null | tr '\n' ' ')"
        echo "postgres $("$PG_BIN/postgres" --version)"
        local k
        for k in zfs_dirty_data_max zfs_vdev_max_active zfs_arc_max zfs_arc_min; do
            echo "zfs_param $k $(cat "/sys/module/zfs/parameters/$k" 2> /dev/null || echo unknown)"
        done
    } > "$OUT/facts.txt"
    df -B1 > "$OUT/df.txt"
    lscpu > "$OUT/lscpu.txt" 2>&1 || true
}
ARC_MAX_MIB=""
arc_cap() {
    local mem sb arc p=/sys/module/zfs/parameters
    mem=$(numfmt --from=iec "$PG_MEM")
    sb=$(numfmt --from=iec "${SHARED_BUFFERS%B}")
    arc=$((mem - sb))
    [ "$arc" -ge $((64 << 20)) ] || arc=$((64 << 20))
    echo $((64 << 20)) > "$p/zfs_arc_min" 2> /dev/null || true
    echo "$arc" > "$p/zfs_arc_max" || return 1
    ARC_MAX_MIB=$((arc >> 20))
    echo "arc_max $(cat "$p/zfs_arc_max") arc_min $(cat "$p/zfs_arc_min")" >> "$OUT/log.txt"
    grep -qw memory /sys/fs/cgroup/cgroup.subtree_control || echo +memory > /sys/fs/cgroup/cgroup.subtree_control
    mkdir -p "$CGROUP"
    echo "$PG_MEM" > "$CGROUP/memory.max"
}

# ------------------------------------------------------------- sources
# PREFIX SIZE_GB: the volume PREFIX-src, served with its uploads, its pool
# made and loaded, until the cuts are uploaded and the uploader is idle.
# Leaves the pool imported on that serve, postgres stopped.
seed() {
    local p=$1 gb=$2 d=$OUT/seed-$1 vol=$WORK/$1-vol pool st="" i loop
    pool=$(pool_of "$p")
    mkdir -p "$d"
    skz_plain_create "$SKYZFSD"
    lim 120 "$SKYZFSD" create --dir "$vol" --size $((gb << 30)) --run-dir "$RUN" \
        --endpoint "$ENDPOINT" --bucket "$M39_BUCKET" --volume "$p-src" "${SKZ_PLAIN_CREATE[@]}" > "$d/create.out" 2>&1 \
        || { phase_fail "seed-$p" "skyzfsd create: $(tail -n 2 "$d/create.out")"; return 1; }
    printf 'scale\t%s\nsize_bytes\t%s\nserve_ms\t%s\n' "$SCALE" $((gb << 30)) "$(now_ms)" >> "$d/leg.tsv"
    serve_up "$p-src" "$vol" --lease-ttl-s 300 \
        || { phase_fail "seed-$p" "serve: $(tail -n 2 "$OUT/serve-$p-src.err")"; return 1; }
    rm -f "$WORK/$p-log.img"
    fallocate -l 1G "$WORK/$p-log.img" || { phase_fail "seed-$p" "fallocate of the log device"; return 1; }
    loop=$(losetup --find --show "$WORK/$p-log.img") || { phase_fail "seed-$p" "losetup of the log device"; return 1; }
    LOGLOOPS+=("$loop")
    echo "$loop" > "$WORK/$p-logloop"
    lim 120 zpool create -f -o ashift=12 -o cachefile=none -O mountpoint=none -O atime=off -O xattr=sa \
        -O redundant_metadata=most -O compression=lz4 "$pool" "$DEV" log "$loop" > "$d/zpool-create.txt" 2>&1 \
        || { phase_fail "seed-$p" "zpool create: $(tail -n 2 "$d/zpool-create.txt")"; return 1; }
    zfs create -o mountpoint="$WORK/$p-pg" -o recordsize=8k "$pool/pg" || { phase_fail "seed-$p" "zfs create pg"; return 1; }
    zfs create -o mountpoint="$WORK/$p-nudge" "$pool/nudge" || { phase_fail "seed-$p" "zfs create nudge"; return 1; }
    PGDATA=$WORK/$p-pg/data
    install -d -o "$PGU" -m 700 "$PGDATA"
    as_pg "$PG_BIN/initdb" -D "$PGDATA" -A trust > "$d/initdb.txt" 2>&1 \
        || { phase_fail "seed-$p" "initdb: $(tail -n 2 "$d/initdb.txt")"; return 1; }
    pg_conf
    pg_start || { phase_fail "seed-$p" "postgres did not start: $(tail -n 3 "$PGLOG")"; return 1; }
    as_pg "$PG_BIN/createdb" -h "$SOCK" bench || { phase_fail "seed-$p" "createdb"; return 1; }
    as_pg "$PGBENCH" -h "$SOCK" -i -s "$SCALE" -q bench > "$d/pgbench-init.txt" 2>&1 \
        || { phase_fail "seed-$p" "pgbench -i: $(tail -n 2 "$d/pgbench-init.txt")"; return 1; }
    as_pg "$PG_BIN/psql" -h "$SOCK" -d bench -Atq -c CHECKPOINT > /dev/null 2>&1 || true
    pg_stop
    lim 120 zpool sync "$pool"
    zfs list -p -o name,used,logicalused,compressratio -r "$pool" > "$d/zfs-list.txt" 2>&1
    for i in $(seq 1 "$SEED_LIMIT_S"); do
        st=$(status "$vol" "$RUN" 2> /dev/null) || st=""
        if [ "$(sget uploaded "$st")" -ge 1 ] 2> /dev/null && grep -q '^upload_state idle' <<< "$st" \
            && grep -qx 'cuts_held 0' <<< "$st"; then
            printf 'done_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
            break
        fi
        if [ "$((i % 60))" = 0 ] && [ "$(free_bytes)" -lt $((GUARD_GB << 30)) ]; then
            log "seed $p: under ${GUARD_GB} GiB free"; break
        fi
        sleep 1
    done
    echo "$st" > "$d/status-end.txt"
    dfline "after-seed-$p"
    grep -q '^done_ms' "$d/leg.tsv" || { phase_fail "seed-$p" "not uploaded and idle in ${SEED_LIMIT_S} s"; return 1; }
}
# PREFIX: the agent's publish of the pool; T in OUT/publish-PREFIX/name.txt.
publish() {
    local p=$1 d=$OUT/publish-$1 adir=$WORK/$1-agent pool rc=0 nudge t
    pool=$(pool_of "$p")
    mkdir -p "$d"
    rm -rf -- "$adir"; mkdir -p "$adir"
    # Something to write and sync while the publish waits for a cut past
    # its snapshot: an idle pool's sync makes no cut.
    (
        i=0
        while [ ! -f "$d/nudge.stop" ]; do
            i=$((i + 1))
            head -c 65536 /dev/urandom > "$WORK/$p-nudge/n$((i % 8))" 2> /dev/null
            lim 30 zpool sync "$pool" > /dev/null 2>&1
            sleep 3
        done
    ) &
    nudge=$!
    lim 900 "$AGENT" publish --volume "$WORK/$p-vol" --run "$RUN" --device "$DEV" --pool "$pool" --dir "$adir" \
        --limit-s 600 > "$d/publish.out" 2> "$d/publish.err" || rc=$?
    echo "$rc" > "$d/publish.rc"
    touch "$d/nudge.stop"; wait "$nudge"
    "$AGENT" record --dir "$adir" > "$d/record.txt" 2>&1 || true
    t=$(sed -n 's/^published \([^ ]*\) .*/\1/p' "$d/record.txt" | tail -n 1)
    [ "$rc" = 0 ] && [ -n "$t" ] || { phase_fail "publish-$p" "the agent's publish ended $rc: $(tail -n 2 "$d/publish.err")"; return 1; }
    echo "$t" > "$d/name.txt"
}
# PREFIX: the source's pool exported, its uploads drained, its serve
# stopped (SIGTERM: the lease let go).
stop_src() {
    local p=$1 rc
    rc=$(pool_export "$(pool_of "$p")")
    drain "$WORK/$p-vol" "$RUN" "$OUT/drain-$p-$(now_ms).txt" 600 || log "the source $p did not drain in 600 s"
    serve_down
    [ "$rc" = 0 ] || { phase_fail "stop-$p" "export ended $rc"; return 1; }
}
# PREFIX SIZE_GB: a source made, published and stopped.
source_up() {
    seed "$1" "$2" || { serve_down; return 1; }
    if ! publish "$1"; then stop_src "$1" || true; return 1; fi
    stop_src "$1"
}

# --------------------------------------------------------------- restore
RESTORE_LEFT=""
# DIR LABEL DELAY PREFIX [OPTION...]: `skyzfs-agent restore` of PREFIX's
# published snapshot into the pool rLABEL on a cold cache (a new clone,
# the page cache dropped), then a read of PG_VERSION in the restored
# dataset. DIR/leg.tsv gets rc (the agent's exit status, or `delay` when
# the origin delay could not be set), wall_ns (the agent's run),
# mount_ns (from the restore's start to the read's end), read_ok, t0_ms.
# Leaves the clone served and its pool imported, mounted under
# ALTS/LABEL. 0 when restored and read.
restore_cold() {
    local d=$1 label=$2 delay=$3 p=$4 work alt rc=0 t0 t1 t2 t read_ok=0
    shift 4
    work=$WORK/rw-$label; alt=$ALTS/$label
    mkdir -p "$d"
    t=$(cat "$OUT/publish-$p/name.txt")
    # The agent's private directory: no bit for group or other.
    chmod 0700 "$ALTS"
    mkdir -p "$alt"
    rm -f "$WORK/rlog-$label.img"
    fallocate -l 256M "$WORK/rlog-$label.img" || { printf 'rc\tsetup\nerr\tfallocate of the log file\n' >> "$d/leg.tsv"; return 1; }
    if ! store_delay "$delay" > "$d/qdisc.txt" 2>&1; then
        printf 'rc\tdelay\nerr\tminio.sh delay %s: %s\n' "$delay" "$(tail -n 1 "$d/qdisc.txt")" >> "$d/leg.tsv"
        return 1
    fi
    cold_caches
    RESTORE_LEFT=$label
    t0=$(date +%s%N)
    skz_plain_agent "$AGENT" "$@"
    lim 1800 "$AGENT" restore --endpoint "$ENDPOINT" --bucket "$M39_BUCKET" --source "$p-src" --snapshot "$t" \
        --clone "c-$label" --pool "r$label" --altroot "$alt" --work "$work" --log "$WORK/rlog-$label.img" \
        --launcher "$LAUNCHER" --reguid "$REGUID" --skyzfsd "$SKYZFSD" --run-dir "$CRUN" "$@" "${SKZ_PLAIN_AGENT[@]}" \
        > "$d/restore.out" 2> "$d/restore.err" || rc=$?
    t1=$(date +%s%N)
    if [ "$rc" = 0 ] && lim 120 head -c 64 "$alt$WORK/$p-pg/data/PG_VERSION" > "$d/pg_version.txt" 2>&1 \
        && [ -s "$d/pg_version.txt" ]; then
        read_ok=1
    fi
    t2=$(date +%s%N)
    printf '%s\t%s\n' rc "$rc" wall_ns $((t1 - t0)) mount_ns $((t2 - t0)) read_ok "$read_ok" t0_ms $((t0 / 1000000)) \
        delay_ms "$delay" snapshot "$t" options "$*" err "$(tail -n 1 "$d/restore.err" | cut -c1-200)" >> "$d/leg.tsv"
    status "$work/vol" "$CRUN" > "$d/status-after.txt" 2>&1 || true
    zfs list -H -o name,mounted,mountpoint -r "r$label" > "$d/zfs-list.txt" 2>&1 || true
    [ "$rc" = 0 ] && [ "$read_ok" = 1 ]
}
# DIR LABEL: what the restore left, undone.
restore_clean() {
    local d=$1 label=$2 work=$WORK/rw-$2 pool=r$2 mp pid _i f
    while read -r mp; do
        lim 60 umount "$mp" || log "umount $mp failed"
    done < <(awk -v p="$pool" '$1 == p || index($1, p "/") == 1 { print $2 }' /proc/self/mounts | sort -r)
    if lim 30 zpool list -H "$pool" > /dev/null 2>&1; then
        lim 300 zpool export "$pool" > /dev/null 2>&1 || lim 300 zpool export -f "$pool" > /dev/null 2>&1 \
            || log "the export of $pool failed"
    fi
    for f in serve.out serve.err; do [ ! -f "$work/$f" ] || cp "$work/$f" "$d/clone-$f"; done
    pid=$(cat "$work/serve.pid" 2> /dev/null) || pid=""
    if [[ $pid =~ ^[0-9]+$ ]]; then
        kill -TERM "$pid" 2> /dev/null || true
        for _i in $(seq 1 480); do kill -0 "$pid" 2> /dev/null || break; sleep 0.25; done
        ! kill -0 "$pid" 2> /dev/null || kill -9 "$pid" 2> /dev/null || true
    fi
    rm -rf -- "${work:?}" "$WORK/rlog-$label.img" "${ALTS:?}/$label"
    chmod 0700 "$ALTS"
    RESTORE_LEFT=""; RESTORE_DIR=""
}
RESTORE_DIR=""

# ------------------------------------------------------------------ crst
crst() {
    local gb rep delay label d letters=(a b c d e f g h i) ok
    mkdir -p "$OUT/crst"
    printf 'sizes\t%s\nreps\t%s\ndelays\t%s\nscale\t%s\n' "$SIZES" "$REPS" "$DELAYS" "$SCALE" > "$OUT/crst/plan.tsv"
    for gb in $SIZES; do
        if [ ! -s "$OUT/publish-s$gb/name.txt" ]; then
            log "crst: no source of $gb GiB"
            continue
        fi
        for rep in $(seq 1 "$REPS"); do
            for delay in $DELAYS; do
                label=c${gb}${letters[rep - 1]}${delay}
                d=$OUT/crst/$label
                mkdir -p "$d"
                printf 'size_gib\t%s\nrep\t%s\n' "$gb" "$rep" > "$d/leg.tsv"
                log "crst $label: $gb GiB, rep $rep, $delay ms"
                RESTORE_DIR=$d
                ok=1
                restore_cold "$d" "$label" "$delay" "s$gb" || ok=0
                [ "$ok" = 1 ] || log "crst $label: $(grep -E '^(rc|read_ok|err)' "$d/leg.tsv" | tr '\t\n' ': ')"
                restore_clean "$d" "$label"
            done
        done
    done
    store_delay 0 > /dev/null 2>&1 || true
}

# ---------------------------------------------------------------- chhalf
# The course's directory: OUT/chhalf or OUT/chsweep.
HH_DIR=$OUT/chhalf
# LABEL PREFIX: a bracket of the reference: the source served complete at
# 0 ms, tpcb after a warm-up.
hh_ref() {
    local label=$1 p=$2 d=$HH_DIR/ref-$1 pool rc=0 xrc
    pool=$(pool_of "$p")
    mkdir -p "$d"
    printf 'prefix\t%s\nwarm_s\t%s\nseconds\t%s\nclients\t%s\njobs\t%s\n' "$p" "$REF_WARM_S" "$REF_S" "$CLIENTS" "$JOBS" \
        > "$d/leg.tsv"
    store_delay 0 > "$d/qdisc.txt" 2>&1 || { phase_fail "ref-$label" "minio.sh delay 0"; return 1; }
    cold_caches
    serve_up "ref-$label" "$WORK/$p-vol" --lease-ttl-s 300 \
        || { phase_fail "ref-$label" "serve: $(tail -n 2 "$OUT/serve-ref-$label.err")"; return 1; }
    devlinks "$p"
    if ! lim 600 zpool import -d "$WORK/$p-devs" -o cachefile=none "$pool" > "$d/import.txt" 2>&1; then
        serve_down; phase_fail "ref-$label" "import: $(tail -n 2 "$d/import.txt")"; return 1
    fi
    PGDATA=$WORK/$p-pg/data
    if ! pg_start; then
        pool_export "$pool" > /dev/null; serve_down
        phase_fail "ref-$label" "postgres did not start: $(tail -n 2 "$PGLOG")"; return 1
    fi
    pgb_ts "$d/warm.pgbench" "$REF_WARM_S" || log "ref $label: the warm-up ended $?"
    printf 'pgbench_begin_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
    pgb_ts "$d/tpcb.pgbench" "$REF_S" || rc=$?
    printf 'pgbench_end_ms\t%s\npgbench_rc\t%s\n' "$(now_ms)" "$rc" >> "$d/leg.tsv"
    pg_stop
    printf 'pool_state\t%s\n' "$(lim 30 zpool status -x "$pool" 2>&1 | head -n 1)" >> "$d/leg.tsv"
    status "$WORK/$p-vol" "$RUN" > "$d/status-after.txt" 2>&1 || true
    xrc=$(pool_export "$pool")
    drain "$WORK/$p-vol" "$RUN" "$d/drain.txt" 600 || log "ref $label: not drained in 600 s"
    serve_down
    printf 'export_rc\t%s\n' "$xrc" >> "$d/leg.tsv"
    [ "$xrc" = 0 ] || { phase_fail "ref-$label" "export ended $xrc"; return 1; }
}
# LABEL RATE PREFIX GB: a cold leg: the restore at HH_DELAY ms (with
# --hydrate=RATE, or none), postgres started on the restored pool, tpcb
# for COLD_S. The disk guard ends it (guard 1).
hh_cold() {
    local label=$1 rate=$2 p=$3 gb=$4 d=$HH_DIR/$1 rl=hh$1 opts=() work pgpid rc=0 pool guard=0 st txd
    work=$WORK/rw-$rl; pool=r$rl
    mkdir -p "$d"
    [ "$rate" = none ] || opts=(--hydrate="$rate")
    printf '%s\t%s\n' size_gib "$gb" rate "$rate" seconds "$COLD_S" clients "$CLIENTS" jobs "$JOBS" > "$d/leg.tsv"
    RESTORE_DIR=$d
    if ! restore_cold "$d" "$rl" "$HH_DELAY" "$p" "${opts[@]}"; then
        log "chhalf $label: $(grep -E '^(rc|read_ok|err)' "$d/leg.tsv" | tr '\t\n' ': ')"
        restore_clean "$d" "$rl"
        store_delay 0 > /dev/null 2>&1 || true
        return 0
    fi
    poll_start "$d/polls.jsonl" "$work/vol" "$CRUN" 2 "$work/vol/home.img"
    # postgres (not root) goes through the agent's private directory to
    # its data: the bit to pass, none to read, until restore_clean.
    chmod 0711 "$ALTS"
    PGDATA=$ALTS/$rl$WORK/$p-pg/data
    if ! pg_start; then
        printf 'pg_start\tfailed\n' >> "$d/leg.tsv"
        tail -n 20 "$PGLOG" > "$d/pg-start.txt" 2>&1
    else
        printf 'pg_start\tok\npg_ready_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
        txd=$WORK/txlog-$rl
        rm -rf -- "$txd"; install -d -o "$PGU" "$txd"
        printf 'pgbench_begin_ms\t%s\ntxlog_rate\t%s\n' "$(now_ms)" "$TXLOG_RATE" >> "$d/leg.tsv"
        pgb_ts "$d/tpcb.pgbench" "$COLD_S" -l --sampling-rate="$TXLOG_RATE" --log-prefix="$txd/tx" &
        pgpid=$!
        while kill -0 "$pgpid" 2> /dev/null; do
            if [ "$(free_bytes)" -lt $((GUARD_GB << 30)) ]; then
                guard=1
                log "chhalf $label: under ${GUARD_GB} GiB free under $WORK: pgbench stopped"
                pkill -TERM -u "$PGU" -x pgbench || true
                break
            fi
            sleep 2
        done
        wait "$pgpid"; rc=$?
        printf 'pgbench_end_ms\t%s\npgbench_rc\t%s\n' "$(now_ms)" "$rc" >> "$d/leg.tsv"
        pg_stop
        cat "$txd"/tx* 2> /dev/null | gzip > "$d/txlog.gz"
        rm -rf -- "$txd"
    fi
    printf 'guard\t%s\n' "$guard" >> "$d/leg.tsv"
    printf 'pool_state\t%s\n' "$(lim 30 zpool status -x "$pool" 2>&1 | head -n 1)" >> "$d/leg.tsv"
    st=$(status "$work/vol" "$CRUN" 2> /dev/null) || st=""
    echo "$st" > "$d/status-end.txt"
    poll_stop
    {
        printf 'du_bytes\t%s\n' "$(du -B1 "$work/vol/home.img" 2> /dev/null | cut -f1)"
        printf 'apparent_bytes\t%s\n' "$(du -B1 --apparent-size "$work/vol/home.img" 2> /dev/null | cut -f1)"
        printf 'free_bytes\t%s\n' "$(free_bytes)"
    } > "$d/du.tsv"
    restore_clean "$d" "$rl"
    store_delay 0 > /dev/null 2>&1 || true
    dfline "after-$(basename "$HH_DIR")-$label"
}
# COURSE: chhalf (the judged leg at HH_RATE and the leg with no
# --hydrate) or chsweep (a leg per rate of SWEEP_RATES).
chhalf() {
    local course=${1:-chhalf} gb=$HH_GB why need free r
    HH_DIR=$OUT/$course
    mkdir -p "$HH_DIR"
    free=$(free_bytes)
    need=$(((HH_GB + GUARD_GB + HH_MARGIN_GB) << 30))
    why="the free space under WORK ($free bytes) holds a promoted image of $HH_GB GiB, the guard and the margin ($need bytes)"
    if [ "$free" -lt "$need" ]; then
        gb=$HH_FALLBACK_GB
        why="the free space under WORK ($free bytes) is under a promoted image of $HH_GB GiB, the guard and the margin ($need bytes): the fallback"
    fi
    printf '%s\t%s\n' size_gib "$gb" asked_gib "$HH_GB" why "$why" free_bytes "$free" need_bytes "$need" \
        rate "$HH_RATE" delay_ms "$HH_DELAY" sweep_rates "$SWEEP_RATES" > "$HH_DIR/plan.tsv"
    log "$course: $gb GiB ($why)"
    if [ ! -s "$OUT/publish-s$gb/name.txt" ]; then
        phase_fail "$course" "no source of $gb GiB"; return 1
    fi
    hh_ref a "s$gb" || return 1
    if [ "$course" = chsweep ]; then
        for r in $SWEEP_RATES; do hh_cold "sw$r" "$r" "s$gb" "$gb"; done
    else
        hh_cold hyd "$HH_RATE" "s$gb" "$gb"
        hh_cold nohyd none "s$gb" "$gb"
    fi
    hh_ref b "s$gb" || return 1
}

# ---------------------------------------------------------------- cleanup
# shellcheck disable=SC2329 # called by the trap
cleanup() {
    poll_stop
    pg_stop
    [ -z "$RESTORE_LEFT" ] || restore_clean "${RESTORE_DIR:-$OUT}" "$RESTORE_LEFT"
    local pl l
    for pl in $(zpool list -H -o name 2> /dev/null); do
        [[ $pl == m39* || $pl == r* ]] || continue
        lim 120 zpool export "$pl" > /dev/null 2>&1 || true
    done
    serve_down
    store_delay 0 > /dev/null 2>&1 || true
    for l in "${LOGLOOPS[@]}"; do losetup -d "$l" 2> /dev/null || true; done
    cp "$PGLOG" "$OUT/pg.log" 2> /dev/null || true
    dfline end
}
trap cleanup EXIT

# ------------------------------------------------------------------- main
facts
echo "$COURSES" > "$OUT/courses.txt"
dfline start
arc_cap || { phase_fail setup "the ARC cap"; exit 2; }
echo "arc_max_mib $ARC_MAX_MIB" >> "$OUT/facts.txt"
# The sources: every size crst asks for, and chhalf's (its fallback too).
WANT_SIZES=""
want crst && WANT_SIZES="$SIZES"
want chhalf || want chsweep && WANT_SIZES="$WANT_SIZES $HH_GB $HH_FALLBACK_GB"
for gb in $(tr ' ' '\n' <<< "$WANT_SIZES" | grep -E '^[0-9]+$' | sort -nu); do
    mark "source-s$gb-begin"
    source_up "s$gb" "$gb" || log "the source of $gb GiB failed"
    mark "source-s$gb-end"
done
[ -z "$MINIO_DIR" ] || bash "$MINIO_SH" usage "$MINIO_DIR" "$M39_BUCKET" > "$OUT/minio-usage.txt" 2>&1 || true
if want crst; then mark crst-begin; crst; mark crst-end; fi
if want chhalf; then mark chhalf-begin; chhalf chhalf || true; mark chhalf-end; fi
if want chsweep; then mark chsweep-begin; chhalf chsweep || true; mark chsweep-end; fi
[ -z "$FAILED" ] && [ ! -s "$OUT/phase-errors.tsv" ] || exit 2
exit 0
