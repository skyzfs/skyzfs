#!/usr/bin/env bash
# What in a restore up to its first read grows with the volume's size or
# with the pool's metadata: one cell of the measurement (no pin, no
# verdict on a time). restore_scale.py summarises what this leaves in OUT.
#
#   sudo env SKYZFSD=... AGENT=... LAUNCHER=... REGUID=... RS_BUCKET=B \
#       RS_CELL=base tests/bench/restore-scale.sh OUT WORK
#
# A cell differs from `base` in one thing (`frag` in the volume's size
# too):
#   base   a sparse volume of 64 GiB, 10 datasets, pgbench -i -s 100
#   v1t    1 TiB
#   v4t    4 TiB
#   d1000  1000 datasets
#   s1000  1000 snapshots of the pool, so of each of its datasets
#   f2m    2 million files of 64 bytes (kept in their block pointers: the
#          cell adds dnodes and directories, and nearly no data)
#   frag   a volume of 24 GiB, filled to about 75% and churned
#          (tests/kernel/churn.py: overwrites, new files, deletes)
# RS_SIZE_GB, RS_DATASETS, RS_SNAPSHOTS, RS_FILES, RS_FILL_PCT and
# RS_CHURN_GB override a cell's figures. RS_SOURCE_ONLY=1 makes the pool,
# publishes it as the volume RS_SRC (scale-src) and ends there, with no
# restore: restore-profile.sh clones it itself.
#
# The pool is made once, at an origin with no delay: loaded, uploaded,
# published by the real agent, exported, its serve stopped. Then
# RS_REPS restores at each delay of RS_DELAYS (netem on MinIO,
# tests/bench/minio.sh delay; interleaved), each `skyzfs-agent restore`
# into a new clone on a cold cache (the page cache dropped, a pool the ARC
# has never seen), then a read of a file of the restored dataset. The
# restore runs under restore_scale.py leg, which polls it from outside
# (its own output, the clone's files, the daemon's status and /proc) for
# what the agent's steps do not say: the clone's end and the serve's
# ready line, what was fetched at each step, the daemon's peak memory.
#
# Last, the clone of one restore is served twice more with no delay on a
# cold page cache, once plain and once under strace, for the time and the
# bytes of present.map's load (present/).
#
# The tools' own time limits are not raised. A step that ends at one, and
# a limit of the runner or of this script (free space, the time given to
# the restores) is recorded with its words: phase-errors.tsv, limits.tsv,
# a leg's leg.json. Exit 2 where a step of the rig failed.
set -uo pipefail

OUT=${1:?usage: restore-scale.sh OUT WORK}
WORK=${2:?usage: restore-scale.sh OUT WORK}
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
# shellcheck source=/dev/null
. "$REPO/tests/lib/lim.sh"
# shellcheck source=/dev/null
. "$REPO/tests/lib/skz-plain.sh"
MINIO_SH=$HERE/minio.sh
SCALE_PY=$HERE/restore_scale.py
CHURN_PY=$REPO/tests/kernel/churn.py

die() { echo "restore-scale.sh: $*" >&2; exit 64; }
for v in SKYZFSD AGENT LAUNCHER REGUID; do [ -x "${!v:-}" ] || die "$v is not an executable"; done
[ -n "${RS_BUCKET:-}" ] || die "RS_BUCKET is not set"
[ "$(id -u)" = 0 ] || die "runs as root"
[[ $WORK == /* && $OUT == /* ]] || die "OUT and WORK are absolute paths"

CELL=${RS_CELL:-base}
size=64; datasets=10; snapshots=0; files=0; fill=0; churn=0
case $CELL in
    base) ;;
    v1t) size=1024 ;;
    v4t) size=4096 ;;
    d1000) datasets=1000 ;;
    s1000) snapshots=1000 ;;
    f2m) files=2000000 ;;
    frag) size=24; fill=70; churn=16 ;;
    *) die "RS_CELL is base, v1t, v4t, d1000, s1000, f2m or frag, not '$CELL'" ;;
esac
SIZE_GB=${RS_SIZE_GB:-$size}
DATASETS=${RS_DATASETS:-$datasets}
SNAPSHOTS=${RS_SNAPSHOTS:-$snapshots}
FILES=${RS_FILES:-$files}
FILL_PCT=${RS_FILL_PCT:-$fill}
CHURN_GB=${RS_CHURN_GB:-$churn}
SCALE=${RS_SCALE:-100}
REPS=${RS_REPS:-3}
DELAYS=${RS_DELAYS:-10 100}
DELAYS=${DELAYS//,/ }
# The most a restore is let run, and the most the restores take together:
# none is started past it (the rest read NOT RUN).
LEG_LIMIT_S=${RS_LEG_LIMIT_S:-5400}
BUDGET_S=${RS_BUDGET_S:-14400}
IDLE_LIMIT_S=${RS_IDLE_LIMIT_S:-3600}
PUBLISH_LIMIT_S=${RS_PUBLISH_LIMIT_S:-3600}
GUARD_GB=${RS_GUARD_GB:-6}
ARC_MIB=${RS_ARC_MIB:-768}
for v in SIZE_GB DATASETS SNAPSHOTS FILES FILL_PCT CHURN_GB SCALE REPS LEG_LIMIT_S BUDGET_S IDLE_LIMIT_S \
    PUBLISH_LIMIT_S GUARD_GB ARC_MIB; do
    [[ ${!v} =~ ^(0|[1-9][0-9]*)$ ]] || die "$v is a whole number: '${!v}'"
done
for v in $DELAYS; do [[ $v =~ ^(0|[1-9][0-9]{0,2})$ ]] || die "RS_DELAYS: '$v'"; done
[ -z "$(tr ' ' '\n' <<< "$DELAYS" | grep . | sort | uniq -d)" ] || die "RS_DELAYS names a delay twice: '$DELAYS' (RS_REPS repeats)"
[ "$DATASETS" -ge 3 ] && [ "$DATASETS" -le 9999 ] || die "RS_DATASETS is 3 to 9999"
[ "$FILL_PCT" -le 85 ] || die "RS_FILL_PCT is at most 85"
[ "$REPS" -ge 1 ] && [ "$REPS" -le 9 ] || die "RS_REPS is 1 to 9"

# A run begins with nothing of an earlier one: a WORK whose restore could
# not be undone may still hold mounts, and an OUT its measurements.
[ -z "$(ls -A "$WORK" 2> /dev/null)" ] || die "$WORK is not empty: what an earlier run left there is not touched"
[ ! -e "$OUT/plan.tsv" ] && [ ! -e "$OUT/legs" ] || die "$OUT holds an earlier run's results"

ENDPOINT=${RS_ENDPOINT:-http://127.0.0.1:9000}
export AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID:-minioadmin}
export AWS_SECRET_ACCESS_KEY=${AWS_SECRET_ACCESS_KEY:-minioadmin}
export AWS_REGION=${AWS_REGION:-us-east-1}

VOL=$WORK/vol
RUN=$WORK/run
CRUN=$WORK/crun
ALTS=$WORK/alts
SOCK=$WORK/sock
MNT=$WORK/mnt
PGLOG=$WORK/pglog/pg.log
PGU=postgres
POOL=rscale
SRC=${RS_SRC:-scale-src}
SOURCE_ONLY=${RS_SOURCE_ONLY:-0}
[[ $SRC =~ ^[a-z0-9][a-z0-9-]{0,40}$ ]] || die "RS_SRC: '$SRC'"
[[ $SOURCE_ONLY =~ ^[01]$ ]] || die "RS_SOURCE_ONLY is 0 or 1"

mkdir -p "$OUT" "$WORK"
chmod 0755 "$WORK"
id -u "$PGU" > /dev/null 2>&1 || die "no user $PGU (the postgresql package makes it)"
mkdir -p "$RUN" "$CRUN" "$SOCK" "$MNT" "$WORK/pglog"
chown "$PGU" "$SOCK" "$WORK/pglog"
mkdir -m 0700 "$ALTS"
for f in log.txt phases.tsv phase-errors.tsv limits.tsv free.tsv; do : > "$OUT/$f"; done
printf '%s\t%s\n' cell "$CELL" image "${RS_IMAGE:-here}" size_gib "$SIZE_GB" datasets "$DATASETS" snapshots "$SNAPSHOTS" files "$FILES" \
    fill_pct "$FILL_PCT" churn_gib "$CHURN_GB" scale "$SCALE" reps "$REPS" delays "$DELAYS" leg_limit_s "$LEG_LIMIT_S" \
    budget_s "$BUDGET_S" > "$OUT/plan.tsv"

log() { echo "scale $(date +%T) $*" | tee -a "$OUT/log.txt" >&2; }
one_line() { tr '\t\n' '  ' <<< "$1" | cut -c1-600; }
# A step of the rig, or of the product before any restore, that failed.
phase_fail() {
    printf '%s\t%s\n' "$1" "$(one_line "$2")" >> "$OUT/phase-errors.tsv"
    log "PHASE $1 FAILED: $2"
    return 1
}
# A limit of the runner or of this script that was met.
limit_met() { printf '%s\t%s\n' "$1" "$(one_line "$2")" >> "$OUT/limits.tsv"; log "LIMIT $1: $2"; }
free_bytes() { df -B1 --output=avail "$WORK" | tail -n 1 | tr -d ' '; }
dfline() { printf '%s\t%s\n' "$1" "$(free_bytes)" >> "$OUT/free.tsv"; }
under_guard() { [ "$(free_bytes)" -lt $((GUARD_GB << 30)) ]; }
PHASE_T0=0
phase_begin() { PHASE_T0=$(date +%s%N); log "phase $1"; }
phase_end() { printf '%s\t%s\n' "$1" $((($(date +%s%N) - PHASE_T0) / 1000000)) >> "$OUT/phases.tsv"; dfline "$1"; }
store_delay() { bash "$MINIO_SH" delay "$1"; }
status() { lim 20 "$SKYZFSD" status --dir "$1" --run-dir "$2"; }
sget() { sed -n "s/^$1 //p" <<< "$2" | head -n 1; }

# ------------------------------------------------------------ postgres
if command -v pg_ctl > /dev/null; then
    PG_BIN=$(dirname "$(command -v pg_ctl)")
else
    PG_BIN=$(printf '%s\n' /usr/lib/postgresql/*/bin | sort -V | tail -n 1)
fi
[ -x "$PG_BIN/pg_ctl" ] || die "no PostgreSQL server binaries (pg_ctl)"
PGBENCH=$PG_BIN/pgbench
[ -x "$PGBENCH" ] || PGBENCH=$(command -v pgbench)
as_pg() { runuser -u "$PGU" -- "$@"; }
PGDATA=$MNT/pg/data
PG_UP=""
pg_stop() {
    [ -n "$PG_UP" ] || return 0
    lim 300 runuser -u "$PGU" -- "$PG_BIN/pg_ctl" -D "$PGDATA" stop -m fast -w > /dev/null 2>&1 \
        || pkill -9 -u "$PGU" postgres || true
    PG_UP=""
}

# --------------------------------------------------------------- serve
SERVE_PID=""; DEV=""; LOOP=""
serve_up() {
    local _i
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" --lease-ttl-s 300 > "$OUT/serve-src.out" 2> "$OUT/serve-src.err" &
    SERVE_PID=$!
    for _i in $(seq 1 1200); do
        DEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$OUT/serve-src.out" | head -n 1)
        [ -z "$DEV" ] || [ ! -b "$DEV" ] || return 0
        kill -0 "$SERVE_PID" 2> /dev/null || { SERVE_PID=""; return 1; }
        sleep 0.25
    done
    return 1
}
# PID SECONDS: SIGTERM, then -9 past SECONDS.
end_pid() {
    local pid=$1 _i
    kill -TERM "$pid" 2> /dev/null || true
    for _i in $(seq 1 $(($2 * 4))); do kill -0 "$pid" 2> /dev/null || return 0; sleep 0.25; done
    log "pid $pid had not ended $2 s after SIGTERM: -9"
    kill -9 "$pid" 2> /dev/null || true
    return 1
}
serve_down() {
    [ -n "$SERVE_PID" ] || return 0
    grep -E '^(VmHWM|VmLck|VmRSS):' "/proc/$SERVE_PID/status" > "$OUT/serve-src.mem" 2> /dev/null || true
    end_pid "$SERVE_PID" 180 || true
    wait "$SERVE_PID" 2> /dev/null
    echo "$?" > "$OUT/serve-src.rc"
    SERVE_PID=""; DEV=""
}
# FILE: until the uploader is idle with no cut held.
idle() {
    local t0=$SECONDS st=""
    while [ $((SECONDS - t0)) -lt "$IDLE_LIMIT_S" ]; do
        st=$(status "$VOL" "$RUN" 2> /dev/null) || st=""
        if [ "$(sget uploaded "$st")" -ge 1 ] 2> /dev/null && grep -q '^upload_state idle' <<< "$st" \
            && grep -qx 'cuts_held 0' <<< "$st"; then
            echo "$st" > "$1"
            return 0
        fi
        if under_guard; then limit_met disk "under ${GUARD_GB} GiB free while the source uploads"; echo "$st" > "$1"; return 1; fi
        sleep 1
    done
    echo "$st" > "$1"
    limit_met upload "the source was not uploaded and idle in ${IDLE_LIMIT_S} s"
    return 1
}

# --------------------------------------------------------------- source
facts() {
    {
        echo "nproc $(nproc)"
        awk '/^(MemTotal|MemAvailable|SwapTotal):/ {print $1, $2 * 1024}' /proc/meminfo
        df -B1 --output=target,size,avail "$WORK" | tail -n 1 | awk '{print "df", $1, $2, $3}'
        echo "kernel $(uname -r)"
        echo "machine $(uname -m)"
        echo "cpu $(awk -F': ' '/^model name/ {print $2; exit}' /proc/cpuinfo)"
        echo "zfs $(zfs version 2> /dev/null | tr '\n' ' ')"
    } > "$OUT/facts.txt"
}
arc_cap() {
    local p=/sys/module/zfs/parameters
    echo $((64 << 20)) > "$p/zfs_arc_min" 2> /dev/null || true
    echo $((ARC_MIB << 20)) > "$p/zfs_arc_max" || return 1
    echo "arc_max $(cat "$p/zfs_arc_max")" >> "$OUT/facts.txt"
}
load_pg() {
    local d=$OUT/source
    install -d -o "$PGU" -m 700 "$PGDATA"
    as_pg "$PG_BIN/initdb" -D "$PGDATA" -A trust > "$d/initdb.txt" 2>&1 \
        || { phase_fail load "initdb: $(tail -n 2 "$d/initdb.txt")"; return 1; }
    cat >> "$PGDATA/postgresql.conf" << EOC
listen_addresses = ''
unix_socket_directories = '$SOCK'
shared_buffers = 256MB
max_wal_size = 2GB
min_wal_size = 256MB
wal_compression = off
full_page_writes = off
wal_init_zero = off
wal_recycle = off
logging_collector = off
EOC
    lim 600 runuser -u "$PGU" -- "$PG_BIN/pg_ctl" -D "$PGDATA" -l "$PGLOG" -t 590 start -w > /dev/null \
        || { phase_fail load "postgres did not start: $(tail -n 3 "$PGLOG")"; return 1; }
    PG_UP=1
    as_pg "$PG_BIN/createdb" -h "$SOCK" bench || { phase_fail load createdb; return 1; }
    as_pg "$PGBENCH" -h "$SOCK" -i -s "$SCALE" -q bench > "$d/pgbench-init.txt" 2>&1 \
        || { phase_fail load "pgbench -i: $(tail -n 2 "$d/pgbench-init.txt")"; return 1; }
    as_pg "$PG_BIN/psql" -h "$SOCK" -d bench -Atq -c CHECKPOINT > /dev/null 2>&1 || true
    pg_stop
}
# The datasets after pg and nudge: POOL/d0003 and on, each with a file.
make_datasets() {
    local i n
    for i in $(seq 3 "$DATASETS"); do
        n=$(printf 'd%04d' "$i")
        zfs create -o mountpoint="$MNT/$n" "$POOL/$n" 2> "$OUT/source/zfs-create.txt" \
            || { phase_fail datasets "zfs create $n: $(tail -n 1 "$OUT/source/zfs-create.txt")"; return 1; }
        echo "$n" > "$MNT/$n/name"
    done
}
make_snapshots() {
    local i
    for i in $(seq 1 "$SNAPSHOTS"); do
        # Something in each dataset differs from one snapshot to the next.
        for n in "$MNT"/*/; do echo "$i" > "${n}snap-no"; done
        lim 120 zfs snapshot -r "$(printf '%s@s%04d' "$POOL" "$i")" 2> "$OUT/source/zfs-snapshot.txt" \
            || { phase_fail snapshots "zfs snapshot $i: $(tail -n 1 "$OUT/source/zfs-snapshot.txt")"; return 1; }
    done
}
make_files() {
    local roots=()
    for n in "$MNT"/d*/; do roots+=("${n%/}"); done
    python3 -I "$SCALE_PY" mkfiles --count "$FILES" "${roots[@]}" > "$OUT/source/mkfiles.txt" 2>&1 \
        || { phase_fail files "mkfiles: $(tail -n 1 "$OUT/source/mkfiles.txt")"; return 1; }
}
# One run of churn.py: under the band it makes files (and overwrites), in
# it it overwrites, deletes and makes, until the bytes of the fill and
# RS_CHURN_GB more are written.
make_churn() {
    local d=$OUT/source stop=$WORK/churn.stop pid rc=0
    rm -f "$stop"
    zfs set recordsize=16k "$POOL/d0003" || { phase_fail churn "zfs set recordsize"; return 1; }
    python3 -I "$CHURN_PY" run "$MNT/d0003" "$d/churn.tsv" --seed 7 --mode churn \
        --band "0.$((FILL_PCT - 5))" "0.$FILL_PCT" --rate 100 --stop "$stop" --max-seconds 2400 \
        --max-bytes $((((SIZE_GB * FILL_PCT / 100) + CHURN_GB) << 30)) 2> "$d/churn.err" &
    pid=$!
    while kill -0 "$pid" 2> /dev/null; do
        if [ ! -f "$stop" ] && under_guard; then
            touch "$stop"
            limit_met disk "under ${GUARD_GB} GiB free during the churn: stopped there"
        fi
        sleep 2
    done
    wait "$pid" || rc=$?
    [ "$rc" = 0 ] || { phase_fail churn "churn.py ended $rc: $(tail -n 1 "$d/churn.err")"; return 1; }
}
source_up() {
    local d=$OUT/source
    mkdir -p "$d"
    phase_begin create
    skz_plain_create "$SKYZFSD"
    lim 300 "$SKYZFSD" create --dir "$VOL" --size $((SIZE_GB << 30)) --run-dir "$RUN" \
        --endpoint "$ENDPOINT" --bucket "$RS_BUCKET" --volume "$SRC" "${SKZ_PLAIN_CREATE[@]}" > "$d/create.out" 2>&1 \
        || { phase_fail create "skyzfsd create: $(tail -n 2 "$d/create.out")"; return 1; }
    phase_end create
    phase_begin pool
    serve_up || { phase_fail serve "the source's serve: $(tail -n 2 "$OUT/serve-src.err")"; return 1; }
    fallocate -l 1G "$WORK/log.img" || { phase_fail pool "fallocate of the log device"; return 1; }
    LOOP=$(losetup --find --show "$WORK/log.img") || { phase_fail pool "losetup of the log device"; return 1; }
    lim 300 zpool create -f -o ashift=12 -o cachefile=none -O mountpoint=none -O atime=off -O xattr=sa \
        -O redundant_metadata=most -O compression=lz4 "$POOL" "$DEV" log "$LOOP" > "$d/zpool-create.txt" 2>&1 \
        || { phase_fail pool "zpool create: $(tail -n 2 "$d/zpool-create.txt")"; return 1; }
    zfs create -o mountpoint="$MNT/pg" -o recordsize=8k "$POOL/pg" || { phase_fail pool "zfs create pg"; return 1; }
    zfs create -o mountpoint="$MNT/nudge" "$POOL/nudge" || { phase_fail pool "zfs create nudge"; return 1; }
    phase_end pool
    phase_begin load; load_pg || return 1; phase_end load
    phase_begin datasets; make_datasets || return 1; phase_end datasets
    if [ "$FILES" -gt 0 ]; then phase_begin files; make_files || return 1; phase_end files; fi
    if [ "$FILL_PCT" -gt 0 ]; then phase_begin churn; make_churn || return 1; phase_end churn; fi
    if [ "$SNAPSHOTS" -gt 0 ]; then phase_begin snapshots; make_snapshots || return 1; phase_end snapshots; fi
    lim 600 zpool sync "$POOL"
    phase_begin upload
    idle "$d/status-uploaded.txt" || { phase_fail upload "the source's upload (limits.tsv)"; return 1; }
    phase_end upload
    phase_begin publish; publish || return 1; phase_end publish
    {
        zpool get -Hp -o property,value size,allocated,fragmentation,capacity "$POOL"
        printf 'filesystems\t%s\n' "$(zfs list -H -o name -t filesystem -r "$POOL" | wc -l)"
        printf 'snapshots\t%s\n' "$(zfs list -H -o name -t snapshot -r "$POOL" | wc -l)"
    } > "$d/pool.tsv" 2>&1
    zfs list -Hp -o name,used,referenced -r "$POOL" 2>&1 | head -n 40 > "$d/zfs-list.txt"
    phase_begin stop
    lim 600 zpool export "$POOL" > "$d/export.txt" 2>&1 || { phase_fail stop "zpool export: $(tail -n 1 "$d/export.txt")"; return 1; }
    idle "$d/status-end.txt" || true
    serve_down
    phase_end stop
}
# The agent's publish, with writes and syncs beside it (an idle pool makes
# no cut); its name in OUT/source/name.txt.
publish() {
    local d=$OUT/source adir=$WORK/agent rc=0 nudge t
    mkdir -p "$adir"
    (
        i=0
        while [ ! -f "$WORK/nudge.stop" ]; do
            i=$((i + 1))
            head -c 65536 /dev/urandom > "$MNT/nudge/n$((i % 8))" 2> /dev/null
            lim 30 zpool sync "$POOL" > /dev/null 2>&1
            sleep 3
        done
    ) &
    nudge=$!
    lim $((PUBLISH_LIMIT_S + 300)) "$AGENT" publish --volume "$VOL" --run "$RUN" --device "$DEV" --pool "$POOL" \
        --dir "$adir" --limit-s "$PUBLISH_LIMIT_S" > "$d/publish.out" 2> "$d/publish.err" || rc=$?
    touch "$WORK/nudge.stop"; wait "$nudge"
    "$AGENT" record --dir "$adir" > "$d/record.txt" 2>&1 || true
    t=$(sed -n 's/^published \([^ ]*\) .*/\1/p' "$d/record.txt" | tail -n 1)
    if [ "$rc" != 0 ] || [ -z "$t" ]; then
        phase_fail publish "the agent's publish ended $rc: $(tail -n 3 "$d/publish.err") $(tail -n 2 "$d/publish.out")"
        return 1
    fi
    echo "$t" > "$d/name.txt"
}

# ------------------------------------------------------------- restores
LEFT=""
# LABEL DELAY REP: one restore, into OUT/legs/LABEL (leg.json).
leg() {
    local label=$1 delay=$2 rep=$3 d=$OUT/legs/$1 work=$WORK/rw-$1 alt=$ALTS/$1 mpid
    mkdir -p "$d"
    LEFT=$label
    chmod 0700 "$ALTS"; mkdir -p "$alt"
    fallocate -l 256M "$WORK/rlog-$label.img" || { phase_fail "leg-$label" "fallocate of the log file"; return 1; }
    store_delay "$delay" > "$d/qdisc.txt" 2>&1 \
        || { phase_fail "leg-$label" "minio.sh delay $delay: $(tail -n 1 "$d/qdisc.txt")"; return 1; }
    mpid=$(docker inspect -f '{{.State.Pid}}' minio)
    skz_plain_agent "$AGENT"
    sync; echo 3 > /proc/sys/vm/drop_caches
    python3 -I "$SCALE_PY" leg --dir "$d" --work "$work" --run-dir "$CRUN" --skyzfsd "$SKYZFSD" --pool "r$label" \
        --delay "$delay" --rep "$rep" --limit "$LEG_LIMIT_S" --store-pid "$mpid" --read "$alt$PGDATA/PG_VERSION" \
        --datasets "$((DATASETS + 1))" -- \
        "$AGENT" restore --endpoint "$ENDPOINT" --bucket "$RS_BUCKET" --source "$SRC" --snapshot "$(cat "$OUT/source/name.txt")" \
        --clone "c-$label" --pool "r$label" --altroot "$alt" --work "$work" --log "$WORK/rlog-$label.img" \
        --launcher "$LAUNCHER" --reguid "$REGUID" --skyzfsd "$SKYZFSD" --run-dir "$CRUN" "${SKZ_PLAIN_AGENT[@]}" \
        2>> "$OUT/leg.err" || { phase_fail "leg-$label" "restore_scale.py leg: $(tail -n 1 "$OUT/leg.err")"; return 1; }
}
# POOL: it is not imported, as far as `zpool list` says; a list that
# fails or does not end says nothing.
pool_gone() {
    local names
    names=$(lim 60 zpool list -H -o name 2> /dev/null) || return 1
    ! grep -qxF -- "$1" <<< "$names"
}
# POOL ALTROOT: something of the pool, or at or under the altroot, is
# mounted.
still_mounted() {
    awk -v p="$1" -v a="$2" '$1 == p || index($1, p "/") == 1 || index($2 "/", a "/") == 1 { n = 1 } END { exit !n }' "$MOUNTS"
}
MOUNTS=/proc/self/mounts
# LABEL [keep]: what the restore left, undone; with keep, the clone's
# volume is left in WORK/rw-LABEL (its pool exported, its serve ended).
# Where the pool cannot be shown to be exported, nothing under it is
# stopped or removed, and the caller starts no other restore.
leg_clean() {
    local label=$1 work=$WORK/rw-$1 pool=r$1 pid mp f
    store_delay 0 > /dev/null 2>&1 || true
    if ! pool_gone "$pool"; then
        if ! lim 900 zpool export "$pool" > /dev/null 2>&1; then
            while read -r mp; do lim 60 umount "$mp" || true
            done < <(awk -v p="$pool" '$1 == p || index($1, p "/") == 1 { print $2 }' "$MOUNTS" | sort -r)
            lim 300 zpool export -f "$pool" > /dev/null 2>&1 || log "the export of $pool failed"
        fi
        if ! pool_gone "$pool"; then
            phase_fail "clean-$label" "the pool $pool may still be imported: its files are kept and no other restore is started"
            return 1
        fi
    fi
    if still_mounted "$pool" "$ALTS/$label"; then
        phase_fail "clean-$label" "something is still mounted under $ALTS/$label: it is kept and no other restore is started"
        return 1
    fi
    for f in serve.out serve.err; do [ ! -f "$work/$f" ] || cp "$work/$f" "$OUT/legs/$label/clone-$f"; done
    pid=$(cat "$work/serve.pid" 2> /dev/null) || pid=""
    [[ ! $pid =~ ^[0-9]+$ ]] || end_pid "$pid" 180 || true
    LEFT=""
    rm -rf --one-file-system -- "${WORK:?}/rlog-$label.img" "${ALTS:?}/$label"
    [ "${2:-}" = keep ] || rm -rf --one-file-system -- "${work:?}"
}
legs() {
    local rep delay label letters=(a b c d e f g h i) t0=$SECONDS kept="" keep
    mkdir -p "$OUT/legs"
    for rep in $(seq 1 "$REPS"); do
        for delay in $DELAYS; do
            label=l${delay}${letters[rep - 1]}
            if [ $((SECONDS - t0)) -ge "$BUDGET_S" ]; then
                limit_met time "the restores' $BUDGET_S s were used up before $label"
                continue
            fi
            if under_guard; then limit_met disk "under ${GUARD_GB} GiB free before $label"; continue; fi
            log "restore $label: $delay ms, repetition $rep"
            keep=""
            leg "$label" "$delay" "$rep" || true
            # The first clone that was restored is kept for the map's load.
            if [ -z "$kept" ] && grep -q '"rc": 0' "$OUT/legs/$label/leg.json" 2> /dev/null; then kept=$label; keep=keep; fi
            leg_clean "$label" $keep || return 1
            dfline "$label"
        done
    done
    [ -z "$kept" ] || present_load "$kept"
}
# LABEL: the kept clone served again on a cold page cache, plain and under
# strace, for present.map's load.
present_load() {
    local vol=$WORK/rw-$1/vol d=$OUT/present kind t0 pid sp dev _i
    mkdir -p "$d"
    {
        printf 'clone\t%s\n' "$1"
        for f in present.map intent.map home.img; do
            printf '%s\t%s\n' "$f.bytes" "$(stat -c %s "$vol/$f" 2> /dev/null)" \
                "$f.allocated" "$(($(stat -c %b "$vol/$f" 2> /dev/null || echo 0) * 512))"
        done
    } > "$d/files.tsv"
    for kind in plain traced; do
        sync; echo 3 > /proc/sys/vm/drop_caches
        local trace=()
        [ "$kind" = plain ] || trace=(strace -f -y -ttt -T -o "$d/strace.txt" -e "trace=pread64,pwrite64,mmap,munmap,fdatasync")
        t0=$(date +%s%N)
        "${trace[@]}" "$SKYZFSD" serve --dir "$vol" --run-dir "$CRUN" > "$d/$kind.out" 2> "$d/$kind.err" &
        sp=$!
        dev=""
        for _i in $(seq 1 6000); do
            dev=$(sed -n 's/^ready //p' "$d/$kind.out" | head -n 1)
            [ -z "$dev" ] || break
            kill -0 "$sp" 2> /dev/null || break
            sleep 0.05
        done
        printf '%s_ready\t%s\n%s_ms\t%s\n' "$kind" "${dev:-none}" "$kind" $((($(date +%s%N) - t0) / 1000000)) >> "$d/files.tsv"
        # Only the start is read: the calls up to the ready line.
        [ "$kind" = plain ] || head -n "$(wc -l < "$d/strace.txt")" "$d/strace.txt" > "$d/start.txt"
        pid=$sp
        [ "$kind" = plain ] || pid=$(cat "/proc/$sp/task/$sp/children" 2> /dev/null | tr -d ' ')
        if [[ $pid =~ ^[0-9]+$ ]]; then
            grep -E '^(VmHWM|VmLck|VmRSS):' "/proc/$pid/status" > "$d/$kind.mem" 2> /dev/null || true
            end_pid "$pid" 180 || true
        fi
        wait "$sp" 2> /dev/null || true
        [ -n "$dev" ] || { phase_fail present "the clone's serve ($kind) gave no device: $(tail -n 1 "$d/$kind.err")"; break; }
    done
    if [ -f "$d/start.txt" ]; then
        python3 -I "$SCALE_PY" present "$d/start.txt" > "$d/load.tsv"
        gzip -f "$d/start.txt"
        rm -f "$d/strace.txt"
    fi
    rm -rf -- "${WORK:?}/rw-$1"
}

# shellcheck disable=SC2329 # called by the trap
cleanup() {
    pg_stop
    touch "$WORK/nudge.stop"
    [ -z "$LEFT" ] || leg_clean "$LEFT" || true
    lim 60 zpool list -H "$POOL" > /dev/null 2>&1 && lim 300 zpool export -f "$POOL" > /dev/null 2>&1
    serve_down
    store_delay 0 > /dev/null 2>&1 || true
    [ -z "$LOOP" ] || losetup -d "$LOOP" 2> /dev/null || true
    cp "$PGLOG" "$OUT/pg.log" 2> /dev/null || true
    dfline end
}
trap cleanup EXIT

facts
dfline start
arc_cap || { phase_fail setup "the ARC cap"; exit 2; }
if source_up; then
    [ -z "${RS_MINIO_DIR:-}" ] || bash "$MINIO_SH" usage "$RS_MINIO_DIR" "$RS_BUCKET" > "$OUT/minio-usage.txt" 2>&1 || true
    [ "$SOURCE_ONLY" = 1 ] || legs
fi
[ ! -s "$OUT/phase-errors.tsv" ] || exit 2
exit 0
