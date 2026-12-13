#!/usr/bin/env bash
# M3.9's pilot: calibration figures for the exit run, no verdicts.
#
#   sudo env SKYZFSD=... AGENT=... LAUNCHER=... REGUID=... M39_BUCKET=B \
#       AWS_ACCESS_KEY_ID=... AWS_SECRET_ACCESS_KEY=... \
#       tests/kernel/m39-pilot.sh OUT WORK
#
# What it measures, each from files it leaves in OUT (m39_pilot.py
# figures OUT reads them):
#  1. the machine: nproc, RAM, free space of / and WORK (facts.txt);
#  2. the seed: a sparse volume of M39_SIZE_GB, served with its uploads,
#     its pool loaded with pgbench -i -s M39_SCALE, until every cut is
#     uploaded and the uploader is idle (m39-seed/);
#  3. tpcb on that pool, the volume served complete with uploads, at 0 ms
#     (m39-tpcb/): tps and the device's write rate;
#  then the real agent publishes the pool (m39-publish/) and the source
#  is exported, drained and stopped;
#  7. mount time: `skyzfs-agent restore` (the product restore path:
#     clone, GUID tool, import, mount) of that snapshot on a cold cache,
#     at a 10 ms origin and at 0 ms, M39_MOUNT_REPS times each (mNNx/);
#  6. the held-write figures under tpcb with the store stopped, on cache
#     volumes of the source's head (`create --cache-of-head --bound`):
#     one at the least bound, depth 256, no warm-up (hold-info/, not
#     judged), and one at M39_HOLD_BOUND_GB served at each depth of
#     M39_HOLD_DEPTHS with a warm-up and `skyzfsd detach` between
#     (hold-warm-DEPTH/); hold() says how;
#  4. hydration at a 10 ms origin: a restore with --hydrate (the rate not
#     given) for M39_HYD_DEFAULT_S, and one with --hydrate=4096 until it
#     promotes or M39_HYD_MAX_S (hyd32/, hydmax/);
#  5. du of the image after the promotion; where the volume of
#     M39_SIZE_GB did not promote (the disk guard, or the limit), the
#     same at M39_HYD_FALLBACK_GB on a volume of its own (hydf/);
#  8. ahead_dropped: grep of the status writer (ahead-dropped.txt).
#
# Postgres runs as the benchmark runs it (tests/bench/topology-bench.sh's
# zfs topology): recordsize 8k, lz4, full_page_writes off, in a cgroup of
# its own with memory.max M39_PG_MEM, shared_buffers M39_SHARED_BUFFERS,
# the ARC capped at the difference.
#
# Nothing here is a verdict: a phase that fails is a line of
# OUT/phase-errors.tsv (the rig's own error), the phases that need it are
# not run, and the script ends 2; otherwise 0. The disk guard
# (M39_GUARD_GB free under WORK) ends a hydration leg, and says so.
set -uo pipefail

OUT=${1:?usage: m39-pilot.sh OUT WORK}
WORK=${2:?usage: m39-pilot.sh OUT WORK}
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
# shellcheck source=/dev/null
. "$REPO/tests/lib/lim.sh"
MINIO_SH=$REPO/tests/bench/minio.sh
PY=$HERE/m39_pilot.py

for v in SKYZFSD AGENT LAUNCHER REGUID; do
    [ -x "${!v:-}" ] || { echo "m39-pilot.sh needs $v, an executable" >&2; exit 64; }
done
[ -n "${M39_BUCKET:-}" ] || { echo "m39-pilot.sh needs M39_BUCKET" >&2; exit 64; }
[ "$(id -u)" = 0 ] || { echo "m39-pilot.sh runs as root" >&2; exit 64; }
[[ $WORK == /* && $OUT == /* ]] || { echo "OUT and WORK are absolute paths" >&2; exit 64; }

ENDPOINT=${M39_ENDPOINT:-http://127.0.0.1:9000}
SIZE_GB=${M39_SIZE_GB:-64}
SCALE=${M39_SCALE:-100}
CLIENTS=${M39_CLIENTS:-8}
JOBS=${M39_JOBS:-4}
TPCB_S=${M39_TPCB_S:-120}
PG_MEM=${M39_PG_MEM:-1G}
SHARED_BUFFERS=${M39_SHARED_BUFFERS:-256MB}
MOUNT_REPS=${M39_MOUNT_REPS:-2}
HYD_DEFAULT_S=${M39_HYD_DEFAULT_S:-300}
HYD_MAX_S=${M39_HYD_MAX_S:-1800}
HYD_FALLBACK_GB=${M39_HYD_FALLBACK_GB:-16}
GUARD_GB=${M39_GUARD_GB:-6}
# Lists separated by commas or spaces (the workflow's env input has no
# spaces in a value).
HOLD_DEPTHS=${M39_HOLD_DEPTHS:-64 256}
HOLD_DEPTHS=${HOLD_DEPTHS//,/ }
HOLD_UP_S=${M39_HOLD_UP_S:-120}
OUTAGE_S=${M39_OUTAGE_S:-600}
HOLD_BACK_S=${M39_HOLD_BACK_S:-120}
HOLD_BOUND_GB=${M39_HOLD_BOUND_GB:-8}
HOLD_INFO=${M39_HOLD_INFO:-1}
WARM_ROUND_S=${M39_WARM_ROUND_S:-60}
WARM_MAX_S=${M39_WARM_MAX_S:-1200}
WARM_FETCHES=${M39_WARM_FETCHES:-10}
LEASE_TTL_S=${M39_LEASE_TTL_S:-1200}
SEED_LIMIT_S=${M39_SEED_LIMIT_S:-3600}
# MinIO's data directory, for `minio.sh usage` (empty: not read).
MINIO_DIR=${M39_MINIO_DIR:-}
PHASES=${M39_PHASES:-seed tpcb publish mount hold hydrate}
PHASES=${PHASES//,/ }
for v in SIZE_GB SCALE CLIENTS JOBS TPCB_S MOUNT_REPS HYD_DEFAULT_S HYD_MAX_S HYD_FALLBACK_GB GUARD_GB \
    HOLD_UP_S OUTAGE_S HOLD_BACK_S HOLD_BOUND_GB HOLD_INFO WARM_ROUND_S WARM_MAX_S WARM_FETCHES LEASE_TTL_S \
    SEED_LIMIT_S; do
    [[ ${!v} =~ ^[0-9]+$ ]] || { echo "$v is a whole number: '${!v}'" >&2; exit 64; }
done
for v in $HOLD_DEPTHS; do [[ $v =~ ^[1-9][0-9]*$ ]] || { echo "M39_HOLD_DEPTHS: '$v'" >&2; exit 64; }; done
export AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID:-minioadmin}
export AWS_SECRET_ACCESS_KEY=${AWS_SECRET_ACCESS_KEY:-minioadmin}
export AWS_REGION=${AWS_REGION:-us-east-1}

RUN=$WORK/run
CRUN=$WORK/crun
ALTS=$WORK/alts
SOCK=$WORK/sock
PGLOG=$WORK/pglog/pg.log
CGROUP=/sys/fs/cgroup/m39-pg
PGU=postgres

mkdir -p "$OUT"
mkdir -p "$WORK"
chmod 0755 "$WORK"
id -u "$PGU" > /dev/null 2>&1 || { echo "no user $PGU (the postgresql package makes it)" >&2; exit 64; }
mkdir -p "$RUN" "$CRUN" "$SOCK" "$WORK/pglog"
chown "$PGU" "$SOCK" "$WORK/pglog"
rm -rf -- "$ALTS"
mkdir -m 0700 "$ALTS"
: > "$OUT/marks.tsv"
: > "$OUT/phase-errors.tsv"
: > "$OUT/log.txt"

log() { echo "m39 $(date +%T) $*" | tee -a "$OUT/log.txt" >&2; }
mark() { printf '%s\t%s\n' "$1" "$(date +%s%3N)" >> "$OUT/marks.tsv"; }
now_ms() { date +%s%3N; }
# PHASE WHY: the phase failed (the rig's own error); 1.
FAILED=""
phase_fail() {
    printf '%s\t%s\n' "$1" "$2" >> "$OUT/phase-errors.tsv"
    log "PHASE $1 FAILED: $2"
    FAILED=1
    return 1
}
want() { [[ " $PHASES " == *" $1 "* ]]; }
free_bytes() { df -B1 --output=avail "$WORK" | tail -n 1 | tr -d ' '; }
dfline() { printf '%s\t%s\n' "$1" "$(free_bytes)" >> "$OUT/free.tsv"; }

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
# Postgres in its own cgroup: the whole postmaster tree moved in after
# the start, as the benchmark does (runuser's PAM session would escape a
# cgroup joined before).
pg_start() {
    lim 300 runuser -u "$PGU" -- "$PG_BIN/pg_ctl" -D "$PGDATA" -l "$PGLOG" start -w > /dev/null || return 1
    PG_UP=1
    local p
    for p in $(pgrep -u "$PGU" postgres); do echo "$p" > "$CGROUP/cgroup.procs" 2> /dev/null || true; done
    echo "pg_cgroup $(wc -l < "$CGROUP/cgroup.procs") processes, memory.max $(cat "$CGROUP/memory.max")" >> "$OUT/log.txt"
}
pg_stop() {
    [ -n "$PG_UP" ] || return 0
    lim 300 runuser -u "$PGU" -- "$PG_BIN/pg_ctl" -D "$PGDATA" stop -m fast -w > /dev/null 2>&1 || {
        log "pg_ctl stop failed or passed 300 s"
        pkill -9 -u "$PGU" postgres || true
    }
    PG_UP=""
}
# LABEL SECONDS PROGRESS: tpcb-like into OUT/LABEL.pgbench (its summary
# and its progress lines).
pgb() {
    as_pg "$PGBENCH" -h "$SOCK" -c "$CLIENTS" -j "$JOBS" -T "$2" -P "$3" bench > "$1.pgbench" 2>&1
}

# --------------------------------------------------------------- serve
SERVE_PID=""; DEV=""; SERVE_LABEL=""
# LABEL VOL ARGS...: serve VOL, its device in DEV once it says ready.
serve_up() {
    local label=$1 vol=$2 _i
    shift 2
    : > "$OUT/serve-$label.out"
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
# SIGTERM, up to 180 s, then -9; its status in OUT/serve-LABEL.rc.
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
# VOL RUNDIR: one status, on stdout.
status() { lim 20 "$SKYZFSD" status --dir "$1" --run-dir "$2"; }
sget() { sed -n "s/^$1 //p" <<< "$2" | head -n 1; }
# VOL RUNDIR FILE SECONDS: until upload_state idle and cuts_held 0.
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
# FILE VOL RUNDIR EVERY [IMAGE]: m39_pilot.py poll in the background.
poll_start() {
    local img=()
    [ -z "${5:-}" ] || img=(--image "$5")
    POLL_STOP=$1.stop
    rm -f "$POLL_STOP"
    python3 -I "$PY" poll --skyzfsd "$SKYZFSD" --dir "$2" --run-dir "$3" --out "$1" --every "$4" \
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

# ---------------------------------------------------------------- store
store_delay() { bash "$MINIO_SH" delay "$1"; }
store_down() { docker stop -t 2 minio > /dev/null; }
store_up() {
    local _i
    docker start minio > /dev/null || return 1
    for _i in $(seq 1 120); do
        curl -sf -m 2 -o /dev/null "$ENDPOINT/minio/health/live" && return 0
        sleep 0.5
    done
    return 1
}

# ---------------------------------------------------------------- pools
LOGLOOPS=()
# PREFIX: the pool's devices as links in WORK/PREFIX-devs (DEV and the
# prefix's log loop, WORK/PREFIX-logloop), the only place an import
# looks.
devlinks() {
    rm -rf -- "${WORK:?}/$1-devs"
    mkdir -p "$WORK/$1-devs"
    ln -s "$DEV" "$WORK/$1-devs/data"
    ln -s "$(cat "$WORK/$1-logloop")" "$WORK/$1-devs/log"
}
pool_of() { if [ "$1" = m39 ]; then echo m39; else echo "m39$1"; fi; }

# PREFIX OUT: export with a limit; its rc on stdout.
pool_export() {
    local rc=0
    lim 300 zpool export "$1" > /dev/null 2>&1 || rc=$?
    echo "$rc"
}

# ----------------------------------------------------------------- facts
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
        for k in zfs_dirty_data_max zfs_dirty_data_max_max zfs_vdev_max_active zfs_arc_max zfs_arc_min; do
            echo "zfs_param $k $(cat "/sys/module/zfs/parameters/$k" 2> /dev/null || echo unknown)"
        done
    } > "$OUT/facts.txt"
    free -b > "$OUT/free.txt"
    df -B1 > "$OUT/df.txt"
    lscpu > "$OUT/lscpu.txt" 2>&1 || true
    nproc > "$OUT/nproc.txt"
}
# Figure 8: is ahead_dropped in the status? The status writer's file and
# every Rust or Markdown file that names it.
ahead() {
    local s=$REPO/crates/skyzfs-ublk/src/status.rs
    {
        if grep -q 'ahead_dropped' "$s"; then
            grep -n 'ahead_dropped' "$s" | sed 's/^/status.rs /'
        else
            echo "status.rs none ($(grep -c . "$s") lines; $(grep -n 'pub const VERSION' "$s" | head -n 1))"
        fi
        grep -rn 'ahead_dropped' "$REPO/crates" "$REPO/bins" "$REPO/docs" --include='*.rs' --include='*.md' \
            | sed "s#^$REPO/##" | cut -c1-160
    } > "$OUT/ahead-dropped.txt"
}
# ARC as the benchmark caps it: memory.max less shared_buffers.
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

# ------------------------------------------------------------------ seed
# PREFIX SIZE_GB: the volume PREFIX-src, served with its uploads (a serve
# uploads from its start: there is no serve that loads and uploads
# later), its pool made and loaded with pgbench -i, then watched until
# the cuts are uploaded and the uploader is idle (the seed). Leaves the
# pool imported on that serve, postgres stopped.
seed() {
    local p=$1 gb=$2 d=$OUT/$1-seed vol=$WORK/$1-vol pool t0 st="" i loop
    pool=$(pool_of "$p")
    mkdir -p "$d"
    lim 120 "$SKYZFSD" create --dir "$vol" --size $((gb << 30)) --run-dir "$RUN" \
        --endpoint "$ENDPOINT" --bucket "$M39_BUCKET" --volume "$p-src" > "$d/create.out" 2>&1 \
        || { phase_fail "seed-$p" "skyzfsd create: $(tail -n 2 "$d/create.out")"; return 1; }
    printf 'mode\tcontinuous\nscale\t%s\nsize_bytes\t%s\n' "$SCALE" $((gb << 30)) >> "$d/leg.tsv"
    poll_start "$d/polls.jsonl" "$vol" "$RUN" 1 "$vol/home.img"
    printf 'serve_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
    serve_up "$p-src" "$vol" --lease-ttl-s 300 \
        || { poll_stop; phase_fail "seed-$p" "serve: $(tail -n 2 "$OUT/serve-$p-src.err")"; return 1; }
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
    t0=$(now_ms)
    printf 'load_begin_ms\t%s\n' "$t0" >> "$d/leg.tsv"
    as_pg "$PGBENCH" -h "$SOCK" -i -s "$SCALE" -q bench > "$d/pgbench-init.txt" 2>&1 \
        || { phase_fail "seed-$p" "pgbench -i: $(tail -n 2 "$d/pgbench-init.txt")"; return 1; }
    as_pg "$PG_BIN/psql" -h "$SOCK" -d bench -Atq -c CHECKPOINT > /dev/null 2>&1 || true
    pg_stop
    lim 120 zpool sync "$pool"
    printf 'load_end_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
    zfs list -p -o name,used,logicalused,compressratio -r "$pool" > "$d/zfs-list.txt" 2>&1
    zpool list -p "$pool" > "$d/zpool-list.txt" 2>&1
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
    poll_stop
    [ -z "$MINIO_DIR" ] || bash "$MINIO_SH" usage "$MINIO_DIR" "$M39_BUCKET" > "$d/minio-usage.txt" 2>&1 || true
    dfline "after-seed-$p"
    grep -q '^done_ms' "$d/leg.tsv" || { phase_fail "seed-$p" "not uploaded and idle in ${SEED_LIMIT_S} s"; return 1; }
}

# ------------------------------------------------------------------ tpcb
tpcb() {
    local d=$OUT/m39-tpcb vol=$WORK/m39-vol name w0 r0 w1 r1 t0 t1
    mkdir -p "$d"
    poll_start "$d/polls.jsonl" "$vol" "$RUN" 2
    pg_start || { poll_stop; phase_fail tpcb "postgres did not start"; return 1; }
    pgb "$d/warmup" 30 10 || log "the warm-up's pgbench ended $?"
    name=$(basename "$DEV")
    read -r _ _ r0 _ _ _ w0 _ < "/sys/block/$name/stat"
    t0=$(now_ms)
    pgb "$d/tpcb" "$TPCB_S" 10
    echo "$?" > "$d/pgbench.rc"
    t1=$(now_ms)
    read -r _ _ r1 _ _ _ w1 _ < "/sys/block/$name/stat"
    printf '%s\t%s\n' dev "$DEV" t0_ms "$t0" t1_ms "$t1" wsect0 "$w0" wsect1 "$w1" rsect0 "$r0" rsect1 "$r1" \
        clients "$CLIENTS" jobs "$JOBS" seconds "$TPCB_S" scale "$SCALE" pg_mem "$PG_MEM" arc_max_mib "$ARC_MAX_MIB" \
        > "$d/dev.tsv"
    pg_stop
    poll_stop
    [ "$(cat "$d/pgbench.rc")" = 0 ] || { phase_fail tpcb "pgbench ended $(cat "$d/pgbench.rc")"; return 1; }
}

# --------------------------------------------------------------- publish
# PREFIX: the agent's publish of the pool; T in OUT/PREFIX-publish/name.txt.
publish() {
    local p=$1 d=$OUT/$1-publish adir=$WORK/$1-agent pool rc=0 nudge t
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
    local p=$1 pool rc
    pool=$(pool_of "$p")
    rc=$(pool_export "$pool")
    drain "$WORK/$p-vol" "$RUN" "$OUT/$p-drain.txt" 600 || log "the source $p did not drain in 600 s"
    serve_down
    [ "$rc" = 0 ] || { phase_fail "stop-$p" "export ended $rc"; return 1; }
}

# --------------------------------------------------------------- restore
RESTORE_LEFT=""
# LABEL DELAY_MS PREFIX SIZE_GB [OPTION...]: `skyzfs-agent restore` of
# PREFIX's published snapshot on a cold cache: a new clone, the page
# cache dropped. Leaves it served and its pool imported.
restore_leg() {
    local label=$1 delay=$2 p=$3 gb=$4 d=$OUT/$1 work=$WORK/rw-$1 alt=$ALTS/$1 rc=0 t0 t1 t
    shift 4
    mkdir -p "$d" "$alt"
    t=$(cat "$OUT/$p-publish/name.txt")
    rm -f "$WORK/rlog-$label.img"
    fallocate -l 256M "$WORK/rlog-$label.img"
    store_delay "$delay" > "$d/qdisc.txt" 2>&1 || { printf 'rc\tdelay\nerr\tminio.sh delay %s failed\n' "$delay" > "$d/leg.tsv"; return 1; }
    sync
    echo 3 > /proc/sys/vm/drop_caches
    RESTORE_LEFT=$label
    t0=$(date +%s%N)
    lim 1800 "$AGENT" restore --endpoint "$ENDPOINT" --bucket "$M39_BUCKET" --source "$p-src" --snapshot "$t" \
        --clone "c-$label" --pool "r$label" --altroot "$alt" --work "$work" --log "$WORK/rlog-$label.img" \
        --launcher "$LAUNCHER" --reguid "$REGUID" --skyzfsd "$SKYZFSD" --run-dir "$CRUN" "$@" \
        > "$d/restore.out" 2> "$d/restore.err" || rc=$?
    t1=$(date +%s%N)
    printf '%s\t%s\n' rc "$rc" wall_ns $((t1 - t0)) t0_ns "$t0" delay_ms "$delay" size_gib "$gb" snapshot "$t" \
        options "$*" err "$(tail -n 1 "$d/restore.err" | cut -c1-200)" > "$d/leg.tsv"
    status "$work/vol" "$CRUN" > "$d/status-after.txt" 2>&1 || true
    zfs list -H -o name,mounted,mountpoint -r "r$label" > "$d/zfs-list.txt" 2>&1 || true
    [ "$rc" = 0 ]
}
# LABEL: what the restore left, undone: unmounted, exported, its serve
# stopped, its work directory removed.
restore_clean() {
    local label=$1 work=$WORK/rw-$1 pool=r$1 mp pid _i
    while read -r mp; do
        lim 60 umount "$mp" || log "umount $mp failed"
    done < <(awk -v p="$pool" '$1 == p || index($1, p "/") == 1 { print $2 }' /proc/self/mounts | sort -r)
    if lim 30 zpool list -H "$pool" > /dev/null 2>&1; then
        lim 300 zpool export "$pool" > /dev/null 2>&1 || lim 300 zpool export -f "$pool" > /dev/null 2>&1 \
            || log "the export of $pool failed"
    fi
    for f in serve.out serve.err; do [ ! -f "$work/$f" ] || cp "$work/$f" "$OUT/$label/clone-$f"; done
    pid=$(cat "$work/serve.pid" 2> /dev/null) || pid=""
    if [[ $pid =~ ^[0-9]+$ ]]; then
        kill -TERM "$pid" 2> /dev/null || true
        for _i in $(seq 1 480); do kill -0 "$pid" 2> /dev/null || break; sleep 0.25; done
        ! kill -0 "$pid" 2> /dev/null || kill -9 "$pid" 2> /dev/null || true
    fi
    rm -rf -- "${work:?}" "$WORK/rlog-$label.img"
    RESTORE_LEFT=""
}

mount_legs() {
    local r delay label letters=(a b c d e f g h i)
    [ "$MOUNT_REPS" -le 9 ] || MOUNT_REPS=9
    for r in $(seq 1 "$MOUNT_REPS"); do
        for delay in 10 0; do
            label=m${delay}${letters[r - 1]}
            log "mount leg $label"
            restore_leg "$label" "$delay" m39 "$SIZE_GB" || phase_fail "mount-$label" "restore ended $(sed -n 's/^rc\t//p' "$OUT/$label/leg.tsv"): $(tail -n 1 "$OUT/$label/restore.err")"
            restore_clean "$label"
        done
    done
    store_delay 0 > /dev/null 2>&1 || true
}

# -------------------------------------------------------------- hydrate
# LABEL PREFIX SIZE_GB LIMIT_S RATE: a restore with --hydrate[=RATE] at
# 10 ms, then the walk watched until it promotes, stops, the limit, or
# the disk guard; du of the image. How it ended in HYD_END.
HYD_END=""
hyd_leg() {
    local label=$1 p=$2 gb=$3 limit=$4 rate=$5 d=$OUT/$1 work=$WORK/rw-$1 t0 st="" w end=limit opt=--hydrate pool
    HYD_END=error
    [ "$rate" = default ] || opt=--hydrate=$rate
    pool=r$label
    if ! restore_leg "$label" 10 "$p" "$gb" "$opt"; then
        phase_fail "hydrate-$label" "restore ended $(sed -n 's/^rc\t//p' "$d/leg.tsv"): $(tail -n 1 "$d/restore.err")"
        restore_clean "$label"
        return 1
    fi
    poll_start "$d/polls.jsonl" "$work/vol" "$CRUN" 2 "$work/vol/home.img"
    t0=$SECONDS
    while [ $((SECONDS - t0)) -lt "$limit" ]; do
        st=$(status "$work/vol" "$CRUN" 2> /dev/null) || st=""
        w=$(sget cache_hydrate "$st")
        case $w in
            promoted*) end=promoted; break ;;
            stopped*) end=stopped; break ;;
        esac
        if [ "$(free_bytes)" -lt $((GUARD_GB << 30)) ]; then
            end=guard
            log "hydrate $label: under ${GUARD_GB} GiB free under $WORK: the leg ends"
            break
        fi
        sleep 5
    done
    printf '%s\t%s\n' end "$end" waited_s $((SECONDS - t0)) >> "$d/leg.tsv"
    echo "$st" > "$d/status-end.txt"
    poll_stop
    {
        printf 'du_bytes\t%s\n' "$(du -B1 "$work/vol/home.img" | cut -f1)"
        printf 'apparent_bytes\t%s\n' "$(du -B1 --apparent-size "$work/vol/home.img" | cut -f1)"
        printf 'pool_alloc_bytes\t%s\n' "$(zpool list -Hp -o allocated "$pool" 2> /dev/null)"
        printf 'free_bytes\t%s\n' "$(free_bytes)"
    } > "$d/du.tsv"
    stat "$work/vol/home.img" > "$d/stat.txt" 2>&1 || true
    ls -la "$work/vol" > "$d/vol-ls.txt" 2>&1 || true
    restore_clean "$label"
    store_delay 0 > /dev/null 2>&1 || true
    dfline "after-$label"
    HYD_END=$end
}

# ----------------------------------------------------------------- hold
# The held-write figures (figure 6), each run a cache volume of the
# source's head (`create --cache-of-head --bound`) made just before it:
# - info (M39_HOLD_INFO=1): the least bound, depth 256, no warm-up: the
#   first pilot's stall (reads of blocks evicted before the outage wait
#   for the store), recorded and not judged;
# - warm: the bound M39_HOLD_BOUND_GB (at least the least), one volume
#   served at each depth of M39_HOLD_DEPTHS in turn, the daemon stopped
#   and the device deleted (`skyzfsd detach`) between, each with a
#   warm-up: tpcb with the store up in rounds of M39_WARM_ROUND_S until
#   a round evicts nothing and fetches at most M39_WARM_FETCHES, up to
#   M39_WARM_MAX_S (warm.tsv).
# Then each run: tpcb for M39_HOLD_UP_S with the store up, M39_OUTAGE_S
# with it stopped, M39_HOLD_BACK_S after. A serve whose status does not
# say the depth asked ends its run (depth_ok 0 in leg.tsv).
hold() {
    local d=$OUT/hold rc=0 least bound depth
    mkdir -p "$d"
    store_delay 0 > /dev/null 2>&1 || true
    rm -rf -- "$WORK/m39-probe"
    lim 180 "$SKYZFSD" create --dir "$WORK/m39-probe" --size $((SIZE_GB << 30)) --run-dir "$RUN" \
        --endpoint "$ENDPOINT" --bucket "$M39_BUCKET" --volume m39-src --cache-of-head --bound 4096 \
        > "$d/probe.out" 2>&1 || rc=$?
    rm -rf -- "$WORK/m39-probe"
    least=$(tr -s ' \t\n' ' ' < "$d/probe.out" | sed -n 's/.*Give --bound \([0-9][0-9]*\) or more.*/\1/p' | head -n 1)
    [ -n "$least" ] || { phase_fail hold "the probe (rc $rc) named no least bound: $(tail -n 2 "$d/probe.out")"; return 1; }
    bound=$((HOLD_BOUND_GB << 30))
    [ "$bound" -ge "$least" ] || bound=$least
    printf '%s\t%s\n' least "$least" warm_bound "$bound" dirty_data_max "$(cat /sys/module/zfs/parameters/zfs_dirty_data_max)" \
        > "$d/bound.tsv"
    if [ "$HOLD_INFO" = 1 ]; then
        hold_volume info "$least" || true
        hold_leg info 256 "$WORK/m39-cv-info" "$least" "$least" 0 || true
    fi
    hold_volume warm "$bound" || return 1
    for depth in $HOLD_DEPTHS; do
        hold_leg "warm-$depth" "$depth" "$WORK/m39-cv-warm" "$least" "$bound" 1 || true
    done
}
# KIND BOUND: the cache volume WORK/m39-cv-KIND of the source's head now.
hold_volume() {
    rm -rf -- "${WORK:?}/m39-cv-$1"
    lim 180 "$SKYZFSD" create --dir "$WORK/m39-cv-$1" --size $((SIZE_GB << 30)) --run-dir "$RUN" \
        --endpoint "$ENDPOINT" --bucket "$M39_BUCKET" --volume m39-src --cache-of-head --bound "$2" \
        > "$OUT/hold/create-$1.out" 2>&1 \
        || { phase_fail "hold-$1" "create --cache-of-head --bound $2: $(tail -n 2 "$OUT/hold/create-$1.out")"; return 1; }
}
# VOL KEY: one key of a status of VOL, or nothing.
skey() {
    local st
    st=$(status "$1" "$RUN" 2> /dev/null) || st=""
    sget "$2" "$st"
}
# LABEL VOL DIR: tpcb with the store up in rounds until a round evicts
# nothing and fetches at most WARM_FETCHES (warm.tsv); `settled` or
# `not-settled` in DIR/leg.tsv.
warm_up() {
    local vol=$2 d=$3 n=0 t0=$SECONDS e0 f0 e1 f1 res=not-settled
    printf 'round\tseconds\tevicted\tfetches\tpresent_blocks\tused_image\ttps\n' > "$d/warm.tsv"
    e0=$(skey "$vol" cache_evicted); f0=$(skey "$vol" cache_fetches)
    while [ $((SECONDS - t0)) -lt "$WARM_MAX_S" ]; do
        n=$((n + 1))
        pgb "$d/warm-$n" "$WARM_ROUND_S" 10 || log "$1: the warm-up's round $n ended $?"
        e1=$(skey "$vol" cache_evicted); f1=$(skey "$vol" cache_fetches)
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$n" $((SECONDS - t0)) "$e1" "$f1" "$(skey "$vol" cache_present_blocks)" \
            "$(skey "$vol" cache_used_image)" "$(sed -n 's/^tps = \([0-9.]*\) (without.*/\1/p' "$d/warm-$n.pgbench")" \
            >> "$d/warm.tsv"
        if [[ $e0$e1$f0$f1 =~ ^[0-9]+$ ]] && [ "$e1" = "$e0" ] && [ $((f1 - f0)) -le "$WARM_FETCHES" ]; then
            res=settled; break
        fi
        e0=$e1; f0=$f1
    done
    printf 'warm\t%s\nwarm_s\t%s\nwarm_rounds\t%s\n' "$res" $((SECONDS - t0)) "$n" >> "$d/leg.tsv"
}
# LABEL DEPTH CVOL LEAST BOUND WARM
hold_leg() {
    local label=$1 depth=$2 cvol=$3 d=$OUT/hold-$1 pgpid rc=0 _i t0 xrc got
    mkdir -p "$d"
    printf '%s\t%s\n' kind "${label%%-*}" depth "$depth" least "$4" bound "$5" clients "$CLIENTS" \
        dirty_data_max "$(cat /sys/module/zfs/parameters/zfs_dirty_data_max)" > "$d/leg.tsv"
    serve_up "hold-$label" "$cvol" --depth "$depth" --lease-ttl-s "$LEASE_TTL_S" \
        || { phase_fail "hold-$label" "serve: $(tail -n 2 "$OUT/serve-hold-$label.err")"; return 1; }
    grep -o 'serving device [0-9]* ([a-z ]*)' "$OUT/serve-hold-$label.err" | head -n 1 \
        | sed 's/^/device\t/' >> "$d/leg.tsv"
    got=$(skey "$cvol" depth)
    printf 'depth_status\t%s\n' "$got" >> "$d/leg.tsv"
    if [ "$got" != "$depth" ]; then
        printf 'depth_ok\t0\n' >> "$d/leg.tsv"
        serve_down
        lim 60 "$SKYZFSD" detach --dir "$cvol" --run-dir "$RUN" > "$d/detach.txt" 2>&1 || true
        phase_fail "hold-$label" "serve --depth $depth: the status says depth '$got'"; return 1
    fi
    printf 'depth_ok\t1\n' >> "$d/leg.tsv"
    poll_start "$d/polls.jsonl" "$cvol" "$RUN" 2 "$cvol/home.img"
    devlinks m39
    if ! lim 600 zpool import -d "$WORK/m39-devs" -o cachefile=none m39 > "$d/import.txt" 2>&1; then
        poll_stop; serve_down
        phase_fail "hold-$label" "import: $(tail -n 2 "$d/import.txt")"; return 1
    fi
    t0=$(now_ms)
    lim 1800 zpool scrub -w m39 > "$d/scrub.txt" 2>&1 || log "hold $label: the scrub ended $? or passed 1800 s"
    printf 'scrub_ms\t%s\n' $(($(now_ms) - t0)) >> "$d/leg.tsv"
    PGDATA=$WORK/m39-pg/data
    pg_start || { poll_stop; phase_fail "hold-$label" "postgres did not start"; return 1; }
    if [ "$6" = 1 ]; then warm_up "$label" "$cvol" "$d"; else printf 'warm\tnone\n' >> "$d/leg.tsv"; fi
    status "$cvol" "$RUN" > "$d/status-before.txt" 2>&1 || true
    printf 'pg_start_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
    pgb "$d/hold" $((HOLD_UP_S + OUTAGE_S + HOLD_BACK_S)) 5 &
    pgpid=$!
    sleep "$HOLD_UP_S"
    printf 'down_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
    store_down || log "docker stop minio failed"
    sleep "$OUTAGE_S"
    printf 'up_ms\t%s\n' "$(now_ms)" >> "$d/leg.tsv"
    store_up || log "MinIO did not answer 60 s after docker start"
    for _i in $(seq 1 $(((HOLD_BACK_S + 600) * 4))); do kill -0 "$pgpid" 2> /dev/null || break; sleep 0.25; done
    if kill -0 "$pgpid" 2> /dev/null; then
        log "hold $label: pgbench had not ended ${HOLD_BACK_S} + 600 s after the store came back"
        printf 'pgbench_overran\t1\n' >> "$d/leg.tsv"
        pkill -9 -f "$PGBENCH" || true
    fi
    wait "$pgpid"; rc=$?
    printf 'pgbench_rc\t%s\n' "$rc" >> "$d/leg.tsv"
    pg_stop
    lim 60 zpool status -p m39 > "$d/zpool-status.txt" 2>&1 || true
    printf 'pool_state\t%s\n' "$(lim 30 zpool status -x m39 2>&1 | head -n 1)" >> "$d/leg.tsv"
    status "$cvol" "$RUN" > "$d/status-after.txt" 2>&1 || true
    xrc=$(pool_export m39)
    printf 'export_rc\t%s\n' "$xrc" >> "$d/leg.tsv"
    drain "$cvol" "$RUN" "$d/drain.txt" 600 || log "hold $label: not drained in 600 s"
    poll_stop
    serve_down
    printf 'serve_rc\t%s\n' "$(cat "$OUT/serve-hold-$label.rc")" >> "$d/leg.tsv"
    # The device is kept by a SIGTERM and a later serve would take it
    # over at its own depth: delete it.
    rc=0
    lim 60 "$SKYZFSD" detach --dir "$cvol" --run-dir "$RUN" > "$d/detach.txt" 2>&1 || rc=$?
    printf 'detach_rc\t%s\n' "$rc" >> "$d/leg.tsv"
    dfline "after-hold-$label"
    [ "$xrc" = 0 ] || { phase_fail "hold-$label" "the export ended $xrc"; return 1; }
    [ "$rc" = 0 ] || { phase_fail "hold-$label" "skyzfsd detach ended $rc: $(tail -n 2 "$d/detach.txt")"; return 1; }
}

# ---------------------------------------------------------------- cleanup
# shellcheck disable=SC2329 # called by the trap
cleanup() {
    poll_stop
    pg_stop
    [ -z "$RESTORE_LEFT" ] || restore_clean "$RESTORE_LEFT"
    local pl
    for pl in $(zpool list -H -o name 2> /dev/null); do
        [[ $pl == m39* || $pl == rm* || $pl == rhyd* ]] || continue
        lim 120 zpool export "$pl" > /dev/null 2>&1 || true
    done
    serve_down
    store_up > /dev/null 2>&1 || true
    store_delay 0 > /dev/null 2>&1 || true
    local l
    for l in "${LOGLOOPS[@]}"; do losetup -d "$l" 2> /dev/null || true; done
    cp "$PGLOG" "$OUT/pg.log" 2> /dev/null || true
    dfline end
}
trap cleanup EXIT

# ------------------------------------------------------------------- main
facts
ahead
dfline start
arc_cap || { phase_fail setup "the ARC cap"; exit 2; }
SEED_OK=""; T=""
if want seed; then
    mark seed-begin
    seed m39 "$SIZE_GB" && SEED_OK=1
    mark seed-end
fi
if [ -n "$SEED_OK" ] && want tpcb; then
    mark tpcb-begin; tpcb || true; mark tpcb-end
fi
if [ -n "$SEED_OK" ] && want publish; then
    mark publish-begin
    publish m39 && T=$(cat "$OUT/m39-publish/name.txt")
    mark publish-end
fi
if [ -n "$SEED_OK" ]; then
    stop_src m39 || SEED_OK=""
fi
if [ -n "$T" ] && want mount; then
    mark mount-begin; mount_legs; mark mount-end
fi
if [ -n "$SEED_OK" ] && want hold; then
    mark hold-begin; hold || true; mark hold-end
fi
if [ -n "$T" ] && want hydrate; then
    mark hydrate-begin
    hyd_leg hyd32 m39 "$SIZE_GB" "$HYD_DEFAULT_S" default || true
    hyd_leg hydmax m39 "$SIZE_GB" "$HYD_MAX_S" 4096 || true
    log "the hydration at ${SIZE_GB} GiB ended: $HYD_END"
    if [ "$HYD_END" != promoted ] && [ "$HYD_FALLBACK_GB" -gt 0 ] && [ "$HYD_FALLBACK_GB" -lt "$SIZE_GB" ]; then
        log "fallback: the hydration's du at ${HYD_FALLBACK_GB} GiB"
        mark fallback-begin
        if seed f "$HYD_FALLBACK_GB" && publish f; then
            if stop_src f; then hyd_leg hydf f "$HYD_FALLBACK_GB" "$HYD_MAX_S" 4096 || true; fi
        else
            stop_src f || true
        fi
        mark fallback-end
    fi
    mark hydrate-end
fi
# A phase that failed in a subshell is in the file too.
[ -z "$FAILED" ] && [ ! -s "$OUT/phase-errors.tsv" ] || exit 2
exit 0
