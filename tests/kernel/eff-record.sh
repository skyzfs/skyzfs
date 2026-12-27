#!/usr/bin/env bash
# The efficiency harness's recording (M4.T0b; docs/skyzfs-m4-t0-plan.md
# §2, §6, §7): a pool on a volume that skyzfsd serves and uploads through
# the counting proxy (put_count.py) to MinIO, aged, then a window of K
# commits under a churning load, the ctl_lost phase, the seed, and each
# window commit read back by hash for zdb. The judge is eff_check.py.
#
#   eff-record.sh OUT          record and judge; exit as the judge (0, 1, 2)
#   eff-record.sh --probe      the disk probe: df, and the largest vol_gib
#                              that fits (plan §2, Q-9)
#   eff-record.sh --check OUT  the argument and disk checks only, no root
#   eff-record.sh --need VOL_GIB MULT, --fits AVAIL: the disk rule's
#                              figures (test_eff_record.sh)
#   eff-record.sh --store PHASE OUT  one check of the store's room
#                              (test_eff_record.sh, with EFF_TEST_STATUS)
#
# Knobs (environment): EFF_SKYZFSD (a release build), EFF_NODEB
# (skyzfs-nodeb), EFF_K (20), EFF_RATE_MIB (6), EFF_SNAP_S (5),
# EFF_VOL_GIB (4, a power of two), EFF_VOL_WHY (why that size),
# EFF_AUTOTRIM (on|off), EFF_VERIFY_ALL (0|1), EFF_SEED (1), EFF_AGING_MULT
# (2), EFF_AGING_MAX_S (1500), EFF_SEED_PHASE (1), EFF_WORK (default: the
# mounted filesystem with the most free space). The run makes its own new
# directory WORK there (skz-eff.XXXXXX) and deletes nothing that was
# there. MinIO is started on WORK (tests/bench/minio.sh) with its local
# keys.
#
# The disk a run needs (docs/skyzfs-m4-t0c-plan.md §2): the image (vol),
# the bucket's cap C = 8 x vol (everything PUT is kept: no GC on main),
# the read-back RB = vol + 256 MiB, the daemon's reserve R = 3 x
# zfs_dirty_data_max rounded up to whole 4 MiB regions (as the daemon's
# floor()), and 4 GiB of slack. Below it the run refuses to start, exit
# 2; so does an aging multiple other than 2, the only one C rests on.
# At every poll the rig checks the store's room (store_check): before cK
# the bucket (the ok PUTs' offered bytes) must stay within C less the
# window's allowance W (2 GiB and 64 MiB for ctl_lost), after cK within
# C; skyzfsd status's cache_fs_free must stay at or above R + RB + the
# cap's room + the slack, and cache_reserve must be R; a PUT refused 507
# before cK is a full store. A full store before cK ends the run NOT
# MEASURED (store full); after cK the seed is given up. EFF_TEST_STATUS
# and EFF_TEST_DIRTY_MAX stand in for skyzfsd status and the zfs
# parameter in test_eff_record.sh.
#
# The seed (plan §7, Q-3, coding's answer from skyzfs-local's
# volume.rs): a new cut state begins when another open of the volume's
# directory changes its 16-byte start token (volume.start) between two
# serves; a plain restart takes the state over. After the window the
# daemon is stopped, the token is written anew as any other open writes
# it, and the next serve must say "held cuts: a new state"; the first
# commit after it is the seed (seed.txt), and its start lines are kept
# (seed-start.txt).
#
# Exit: the judge's (0 every pin PASS and control CAUGHT, 1 a verdict),
# 2 the rig's own error, 64 a missing kernel feature or a usage error.
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
# skz_plain_create: the choice of encryption (--no-encryption) of a
# create with --endpoint, where the build offers it (M4.5f10).
# shellcheck source=tests/lib/skz-plain.sh
. "$HERE/../lib/skz-plain.sh"

K=${EFF_K:-20}
RATE=${EFF_RATE_MIB:-6}
SNAP_S=${EFF_SNAP_S:-5}
VOL_GIB=${EFF_VOL_GIB:-4}
VOL_WHY=${EFF_VOL_WHY:-the default}
AUTOTRIM=${EFF_AUTOTRIM:-on}
VERIFY_ALL=${EFF_VERIFY_ALL:-0}
SEED=${EFF_SEED:-1}
AGING_MULT=${EFF_AGING_MULT:-2}
AGING_MAX_S=${EFF_AGING_MAX_S:-1500}
SEED_PHASE=${EFF_SEED_PHASE:-1}
POOL=skzeff
MNT=/skzeff
PORT=9100
BUCKET=skyzfs-eff
VOLNAME=eff
S3=http://127.0.0.1:9000

usage() { echo "eff-record.sh: $*" >&2; exit 64; }

# The store's budget (docs/skyzfs-m4-t0c-plan.md §2), from VOL_GIB.
GIB=$((1 << 30)); MIB=$((1 << 20))
REGION=$((4 * MIB))                       # the daemon's FLOOR_REGION (bound.rs)
store_budget() {
    CAP=$((8 * VOL_GIB * GIB))            # the bucket's cap C
    ALLOW=$((2 * GIB + 64 * MIB))         # W: the window and the ctl_lost phase, held back before cK
    RB=$((VOL_GIB * GIB + 256 * MIB))     # the read-back: the image and the log device's copy
    SLACK=$((4 * GIB))
    SEED_ALLOW=$((VOL_GIB * GIB * 3 / 2)) # what the seed may PUT: it is given up when it would pass C
}
# zfs_dirty_data_max: EFF_TEST_DIRTY_MAX, the module's parameter, or (the
# disk probe, where no zfs module is loaded) OpenZFS's default, 10% of the
# memory and at most 4 GiB.
dirty_max() {
    local f=/sys/module/zfs/parameters/zfs_dirty_data_max
    if [ -n "${EFF_TEST_DIRTY_MAX:-}" ]; then echo "$EFF_TEST_DIRTY_MAX"
    elif [ -r "$f" ]; then cat "$f"
    elif [ "${DIRTY_ESTIMATE:-0}" = 1 ]; then
        awk '$1 == "MemTotal:" {d = int($2 * 1024 / 10); m = 4 * 1024 * 1024 * 1024; print (d < m ? d : m)}' /proc/meminfo
    else return 1
    fi
}
# D -> the daemon's reserve: 3 x D rounded up to whole 4 MiB regions (floor(), bound.rs:54-58).
reserve_of() { echo $(( (3 * $1 + REGION - 1) / REGION * REGION )); }

# The arguments: each a number in its range, or exit 64.
check_args() {
    [[ $K =~ ^[1-9][0-9]*$ ]] || usage "EFF_K is a count: $K"
    [[ $RATE =~ ^[1-9][0-9]*$ ]] || usage "EFF_RATE_MIB is whole MiB/s above 0: $RATE"
    [[ $SNAP_S =~ ^[1-9][0-9]*$ ]] || usage "EFF_SNAP_S is whole seconds above 0: $SNAP_S"
    [[ $VOL_GIB =~ ^(1|2|4|8|16|32|64)$ ]] || usage "EFF_VOL_GIB is a power of two, 1 to 64: $VOL_GIB"
    [[ $AUTOTRIM =~ ^(on|off)$ ]] || usage "EFF_AUTOTRIM is on or off: $AUTOTRIM"
    [[ $VERIFY_ALL =~ ^[01]$ ]] || usage "EFF_VERIFY_ALL is 0 or 1: $VERIFY_ALL"
    [[ $SEED =~ ^[0-9]+$ ]] || usage "EFF_SEED is a number: $SEED"
    [[ $AGING_MULT =~ ^[1-9]$ ]] || usage "EFF_AGING_MULT is 1 to 9: $AGING_MULT"
    [[ $AGING_MAX_S =~ ^[1-9][0-9]*$ ]] || usage "EFF_AGING_MAX_S is whole seconds: $AGING_MAX_S"
    [[ $SEED_PHASE =~ ^[01]$ ]] || usage "EFF_SEED_PHASE is 0 or 1: $SEED_PHASE"
}

# VOL_GIB MULT -> the bytes a run needs (above): vol + C + RB + R + slack.
# Status 2 for a multiple other than 2, or no zfs_dirty_data_max.
need_bytes() {
    local v=$1 d
    if [ "$2" != 2 ]; then echo "eff-record.sh: the bucket's cap 8 x vol rests on aging multiple 2 only, not $2" >&2; return 2; fi
    d=$(dirty_max) || { echo "eff-record.sh: no zfs_dirty_data_max (no zfs module)" >&2; return 2; }
    echo $(( v * GIB + 8 * v * GIB + v * GIB + 256 * MIB + $(reserve_of "$d") + 4 * GIB ))
}

# The mounted filesystem with the most free space: "AVAIL TARGET".
largest_fs() {
    df -B1 --output=avail,target -x tmpfs -x devtmpfs -x overlay -x squashfs 2>/dev/null \
        | tail -n +2 | sort -n | tail -n 1 | awk '{print $1, $2}'
}

# The largest power of two (1 to 64 GiB) whose need fits in AVAIL bytes, or 0.
fits_vol_gib() {
    local avail=$1 g n best=0
    for g in 1 2 4 8 16 32 64; do
        n=$(need_bytes "$g" "$AGING_MULT") || break
        [ "$n" -le "$avail" ] && best=$g
    done
    echo "$best"
}

# BASE (the directory the run's own WORK is made in: EFF_WORK, or the
# filesystem with the most free space) and whether it has room.
check_disk() {
    local avail target need
    if [ -n "${EFF_WORK:-}" ]; then
        BASE=$EFF_WORK
        mkdir -p "$BASE"
        # EFF_TEST_AVAIL stands in for df's figure in test_eff_record.sh.
        avail=${EFF_TEST_AVAIL:-$(df -B1 --output=avail "$BASE" | tail -n 1 | tr -d ' ')}
    else
        read -r avail target < <(largest_fs)
        BASE=${target%/}
    fi
    need=$(need_bytes "$VOL_GIB" "$AGING_MULT") || exit 2
    echo "disk_base $BASE avail $avail need $need vol_gib $VOL_GIB reserve $(reserve_of "$(dirty_max)")"
    if [ "$avail" -lt "$need" ]; then
        echo "eff-record.sh: $BASE has $avail bytes free, a run of $VOL_GIB GiB needs $need" >&2
        exit 2
    fi
}

# Sets WORK, a new directory of this run's own under BASE (nothing that
# was there is touched or deleted), and the paths under it, in this
# shell (not in a pipeline's subshell: the paths are used after it), and
# keeps the check's lines.
work_paths() {
    check_disk > "$OUT/disk.txt"
    WORK=$(mktemp -d "$BASE/skz-eff.XXXXXX")
    echo "work $WORK" >> "$OUT/disk.txt"
    cat "$OUT/disk.txt"
    VOL=$WORK/vol
    RUN=$WORK/run
    ZDIR=$WORK/zdb
}
# KSTAT (the pool's txgs) -> its last committed group.
pool_txg() { awk '$3 == "C" {t = $1} END {print t}' "$1"; }
# LOG AGED_HEAD G -> the catch-up's commits, oldest first: those above
# AGED_HEAD on LOG (head first), up to the first whose group is past G.
# Exit 1 when AGED_HEAD is not on LOG.
backlog_of() { awk -F'\t' -v a="$2" -v g="$3" '$2 == a {f = 1; exit} {h[NR] = $2; gr[NR] = $4} END {if (!f) exit 1; for (i = NR - 1; i >= 1; i--) {print h[i]; if (gr[i] ~ /^[0-9]+$/ && gr[i] + 0 > g + 0) exit}}' "$1"; }
# STATUS-FILE -> the uploader's counts, for a rig error's text.
uploader_said() { awk '$1 ~ /^(cuts|uploaded|cuts_replaced|cuts_abandoned|upload_cuts_lost|upload_errors|upload_state)$/ {printf "%s%s %s", s, $1, $2; s = ", "}' "$OUT/$1"; }
# PUT-LOG -> the hash of every commit object PUT ok in the whole run
# (an orphan's lookup must not miss one PUT before the window's clock).
commit_puts() { awk -F'\t' '$4 == "PUT" && $10 == "ok" && $5 ~ /\/commit\/[0-9a-f]+$/ { n = split($5, p, "/"); print p[n] }' "$1" | sort -u; }

# Every refs PUT's body kept so far, decoded by node B into
# refs-decoded/SEQ.tsv, with decode-refs's status in SEQ.rc.
decode_bodies() {
    local f s rc
    for f in "$OUT"/refs-bodies/*.bin; do
        [ -e "$f" ] || continue
        s=$(basename "$f" .bin)
        rc=0
        "$NODEB" decode-refs --file "$f" --plain > "$OUT/refs-decoded/$s.tsv" 2> /dev/null || rc=$?
        echo "$rc" > "$OUT/refs-decoded/$s.rc"
    done
}

# skyzfsd status, or EFF_TEST_STATUS's file in test_eff_record.sh.
store_status() {
    if [ -n "${EFF_TEST_STATUS:-}" ]; then cat "$EFF_TEST_STATUS"
    else timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1 || true
    fi
}
# PHASE [PENDING [HI]]: the store's room now (docs/skyzfs-m4-t0c-plan.md §2)
# into OUT/store.txt; status 1 when it is full. PHASE is catchup or
# window (before cK: the cap less W, and a 507 is a full store) or
# after_ck (the cap); PENDING bytes are counted as if already PUT (the
# seed's allowance, before the seed); HI, when above 0, counts only the
# 507s of PUT log seqs up to it (cK's swap, at the check once cK has
# swapped: a 507 after it leaves the window measured). Sets STORE_BUCKET.
store_check() {
    local phase=$1 pending=${2:-0} hi=${3:-0} st r free n507 lines notes room floor limit cause=none state=room
    st=$(store_status)
    r=$(awk '$1 == "cache_reserve" {print $2}' <<< "$st")
    free=$(awk '$1 == "cache_fs_free" {print $2}' <<< "$st")
    [[ $r =~ ^[1-9][0-9]*$ ]] || rig_error "skyzfsd status gave no cache_reserve above 0 ('$r')"
    [ "$r" = "$R0" ] || rig_error "skyzfsd status's cache_reserve $r is not the start check's $R0 (3 x zfs_dirty_data_max in 4 MiB regions)"
    [[ $free =~ ^[0-9]+$ ]] || rig_error "skyzfsd status gave no cache_fs_free ('$free')"
    read -r STORE_BUCKET n507 < <(awk -F'\t' -v hi="$hi" '$4 == "PUT" && $10 == "ok" {b += $6} $4 == "PUT" && $10 == "refused" && $9 == "507" && (hi == 0 || $1 + 0 <= hi + 0) {n++} END {printf "%.0f %d\n", b, n}' "$OUT/put-log.tsv" 2>/dev/null)
    lines=$(wc -l < "$OUT/put-log.tsv" 2>/dev/null || echo 0)
    notes=$(cat "$OUT/put-count.log" 2>/dev/null | wc -l)
    room=$((CAP - STORE_BUCKET)); [ "$room" -ge 0 ] || room=0
    floor=$((r + RB + room + SLACK))
    if [ "$phase" = after_ck ]; then limit=$CAP; else limit=$((CAP - ALLOW)); fi
    [ $((STORE_BUCKET + pending)) -le "$limit" ] || cause=cap
    [ "$free" -ge "$floor" ] || cause=floor
    [ "$phase" = after_ck ] || [ "$n507" = 0 ] || cause=507
    [ "$cause" = none ] || state=full
    printf 'state\t%s\nphase\t%s\ncause\t%s\nfs_free\t%s\nreserve\t%s\nfloor\t%s\nbucket\t%s\ncap\t%s\nlimit\t%s\nn507\t%s\nput_lines\t%s\nproxy_notes\t%s\n' \
        "$state" "$phase" "$cause" "$free" "$r" "$floor" "$STORE_BUCKET" "$CAP" "$limit" "$n507" "$lines" "$notes" > "$OUT/store.txt"
    [ "$state" = room ]
}

# CK -> the PUT log's seq of cK's swap: the first ok refs PUT whose body's
# head names CK (as eff_check.swaps_of); status 1 when there is none.
swap_seq() {
    local s h
    while read -r s; do
        h=$("$NODEB" decode-refs --file "$OUT/refs-bodies/$s.bin" --plain 2> /dev/null | awk -F'\t' '$1 == "ref" && $2 == "head" {print $3}')
        if [ "$h" = "$1" ]; then echo "$s"; return 0; fi
    done < <(awk -F'\t' -v k="$REFS_KEY" '$4 == "PUT" && $5 == k && $10 == "ok" {print $1}' "$OUT/put-log.tsv")
    return 1
}

probe() {
    local avail target
    df -B1 --output=source,avail,target
    read -r avail target < <(largest_fs)
    echo "largest $target $avail"
    echo "fits_vol_gib $(fits_vol_gib "$avail")"
}

case "${1:-}" in
    --probe) check_args; DIRTY_ESTIMATE=1; probe; exit 0 ;;
    --check) OUT=${2:?usage: eff-record.sh --check OUT}; check_args; mkdir -p "$OUT"; work_paths; echo "vol $VOL"; exit 0 ;;
    --need) check_args; need_bytes "${2:?VOL_GIB}" "${3:?MULT}" || exit 2; exit 0 ;;
    --fits) check_args; fits_vol_gib "${2:?AVAIL}"; exit 0 ;;
    --store)
        OUT=${3:?usage: eff-record.sh --store PHASE OUT}; check_args; store_budget
        rig_error() { echo "eff-record.sh: $*" >&2; exit 2; }
        R0=$(reserve_of "$(dirty_max)") || exit 2
        rc=0; store_check "${2:?PHASE}" "${EFF_TEST_PENDING:-0}" "${EFF_TEST_HI:-0}" || rc=$?; exit "$rc" ;;
    '' | -*) usage "usage: eff-record.sh OUT | --probe | --check OUT" ;;
esac
OUT=$1
check_args
store_budget
[ "$(id -u)" = 0 ] || { echo "needs root" >&2; exit 64; }
# The zfs module first: the start check reads zfs_dirty_data_max.
for m in zfs ublk_drv; do modprobe "$m" 2>/dev/null || true; done
SKYZFSD=${EFF_SKYZFSD:?EFF_SKYZFSD names the daemon}
NODEB=${EFF_NODEB:?EFF_NODEB names skyzfs-nodeb}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
work_paths
R0=$(reserve_of "$(dirty_max)")
df -B1 --output=source,avail,target > "$OUT/df.txt" 2>&1 || true
INFO=$OUT/info.tsv
: > "$INFO"

log() { echo "eff-record: $(date +%T) $*" >&2; }
rig_error() {
    log "the rig's own error: $*"
    printf '%s\n' "$*" > "$OUT/rig-error.txt"
    exit 2
}
info() { printf '%s\t%s\t%s\n' "$1" "$2" "${3:-}" >> "$INFO"; }
z() { local s=$1; shift; lim "$s" "$@" || rig_error "$* failed (status $?)"; }
nodeb() { "$NODEB" "$1" --plain --endpoint "$S3" --bucket "$BUCKET" --volume "$VOLNAME" "${@:2}"; }
# PID SECS: wait for a child of this shell to end, at most SECS seconds
# -> its status, or 124 when it has not ended (lim cannot wait for a
# child of this shell: its command runs in a subshell).
wait_for() {
    local pid=$1 secs=$2 rc=0
    for _ in $(seq 1 $((secs * 4))); do
        kill -0 "$pid" 2>/dev/null || { wait "$pid" || rc=$?; return "$rc"; }
        sleep 0.25
    done
    return 124
}
# node B's log of head's chain, whole, into WORK/log-now.tsv. Never piped
# into a reader that stops early (head, awk's exit): under pipefail the
# writer's broken pipe would end the script with no word.
log_now() {
    local rc=0
    nodeb log > "$WORK/log-now.tsv" 2> "$WORK/log-now.err" || rc=$?
    [ "$rc" = 0 ] || rig_error "node B's log ended with $rc: $(tail -n 1 "$WORK/log-now.err")"
}
head_commit() { log_now; head -n 1 "$WORK/log-now.tsv" | cut -f2; }
# C -> the count of commits above C in head's chain, or nothing.
above_of() { log_now; awk -F'\t' -v c="$1" '$2 == c {print NR - 1; exit}' "$WORK/log-now.tsv"; }

SERVE_PID=""; PROXY_PID=""; CHURN_PID=""; SNAP_PID=""; LOOP=""
# shellcheck disable=SC2329  # called by the trap
cleanup() {
    local rc=$?
    set +e
    touch "$WORK/churn.stop" "$WORK/snap.stop" 2>/dev/null
    # Every wait bounded: a writer on a pool whose disk is full or whose
    # server is gone may never end (CLAUDE.md, "Easy to miss").
    for p in "$CHURN_PID" "$SNAP_PID"; do
        [ -z "$p" ] || { kill "$p"; wait_for "$p" 30 || kill -KILL "$p"; } 2>/dev/null
    done
    lim 120 zpool export -f "$POOL" > /dev/null 2>&1
    [ -z "$SERVE_PID" ] || { kill -TERM "$SERVE_PID"; wait_for "$SERVE_PID" 60 || kill -KILL "$SERVE_PID"; } 2>/dev/null
    [ ! -d "$VOL" ] || lim 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > /dev/null 2>&1
    [ -z "$PROXY_PID" ] || { kill -TERM "$PROXY_PID"; wait_for "$PROXY_PID" 60 || kill -KILL "$PROXY_PID"; } 2>/dev/null
    [ -z "$LOOP" ] || losetup -d "$LOOP" 2>/dev/null
    # The workflow keeps these two compressed only: kept on any exit.
    for f in put-log.tsv churn-aging.tsv; do [ ! -f "$OUT/$f" ] || gzip -kf "$OUT/$f"; done
    exit "$rc"
}
trap cleanup EXIT

# ---- the machine
[ -r /proc/spl/kstat/zfs/arcstats ] || { echo "the zfs kernel module is not loaded" >&2; exit 64; }
[ -e /dev/ublk-control ] || { echo "no ublk driver" >&2; exit 64; }
command -v zdb > /dev/null || { echo "no zdb" >&2; exit 64; }
zfs version > "$OUT/zfs-version.txt" 2>&1 || true
user=$(sed -n 's/^zfs-\([0-9]*\.[0-9]*\).*/\1/p' "$OUT/zfs-version.txt" | head -n 1)
kmod=$(sed -n 's/^zfs-kmod-\([0-9]*\.[0-9]*\).*/\1/p' "$OUT/zfs-version.txt" | head -n 1)
[ -n "$user" ] && [ "$user" = "$kmod" ] || { echo "zfs userland $user and module $kmod differ" >&2; exit 64; }
timeout 60 zpool export -f "$POOL" 2>/dev/null || true
mkdir -p "$ZDIR" "$OUT/map" "$OUT/get" "$OUT/zdb" "$OUT/zdbc" "$OUT/refs-decoded"

for kv in "vol_gib $VOL_GIB" "vol_why $VOL_WHY" "autotrim $AUTOTRIM" "k $K" "rate_mib $RATE" "snap_s $SNAP_S" \
    "seed $SEED" "aging_mult $AGING_MULT" "aging_max_s $AGING_MAX_S" "fill 0.70, band 0.65 to 0.75" \
    "pool ashift=12 atime=off compression=on(lz4) recordsize=128K, a 256 MiB log device on a loop file" \
    "aging snapshot every 2 s keep 8; window snapshot every ${SNAP_S} s keep 12" "zfs $user" \
    "daemon ${EFF_DAEMON_DESC:-the checkout}" "proxy on (put_count.py)" "store_cap $CAP" "store_allowance $ALLOW" \
    "reserve $R0"; do
    info "param_${kv%% *}" "${kv#* }"
done
[ "$VOL_GIB" -ge 4 ] || info param_small_pool "under 4 GiB" "ZFS's reserve (1/32 of the pool, at least 128 MiB) is a larger share: its deferral of reuse ends earlier (design §5.2)"

# ---- MinIO, the proxy, the volume
bash "$HERE/../bench/minio.sh" up "$WORK/minio-data" "$BUCKET" > "$OUT/minio.log" 2>&1 \
    || rig_error "MinIO did not come up: $(tail -n 2 "$OUT/minio.log")"
# MinIO's local keys, not secrets; node B and the daemon read them here.
export AWS_ACCESS_KEY_ID=minioadmin AWS_SECRET_ACCESS_KEY=minioadmin AWS_REGION=us-east-1
rc=0
nodeb clone-of > "$OUT/clone-of.txt" 2>&1 || rc=$?
[ "$rc" = 0 ] || rig_error "node B's clone-of ended with $rc: $(tail -n 1 "$OUT/clone-of.txt")"
VOLID=$(sed -n 's/^volume\t//p' "$OUT/clone-of.txt")
[ -n "$VOLID" ] || rig_error "node B named no volume id for $VOLNAME"
REFS_KEY="skynbd/v1/$VOLID/refs"
echo "$REFS_KEY" > "$OUT/refs-key.txt"
python3 -I "$HERE/put_count.py" --listen 127.0.0.1:$PORT --upstream 127.0.0.1:9000 --bucket "$BUCKET" \
    --refs-key "$REFS_KEY" --out "$OUT" --arm "$OUT/arm" --abort-put 1 --refuse-put 3 \
    > "$OUT/proxy.out" 2> "$OUT/proxy.err" &
PROXY_PID=$!
for _ in $(seq 1 50); do grep -q '^listening ' "$OUT/proxy.out" && break; sleep 0.2; done
grep -q '^listening ' "$OUT/proxy.out" || rig_error "the proxy did not listen: $(tail -n 2 "$OUT/proxy.err")"
mkdir -p "$RUN"
skz_plain_create "$SKYZFSD"
timeout 90 "$SKYZFSD" create --dir "$VOL" --size $((VOL_GIB << 30)) --run-dir "$RUN" \
    --endpoint "http://127.0.0.1:$PORT" --bucket "$BUCKET" --volume "$VOLNAME" "${SKZ_PLAIN_CREATE[@]}" > "$OUT/create.log" 2>&1 \
    || rig_error "skyzfsd create failed: $(tail -n 2 "$OUT/create.log")"

# K: serve the volume, the K-th instance; DEV is its device.
serve_start() {
    local k=$1 slog=$OUT/serve-$1.log
    : > "$VOL.ready"; : > "$slog"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" > "$VOL.ready" 2> "$slog" &
    SERVE_PID=$!; DEV=""
    for _ in $(seq 1 480); do
        DEV=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$VOL.ready" | head -n 1)
        [ -z "$DEV" ] || [ ! -b "$DEV" ] || break
        kill -0 "$SERVE_PID" 2>/dev/null || rig_error "skyzfsd serve $k ended before it was ready: $(tail -n 3 "$slog")"
        sleep 0.25
    done
    [ -n "$DEV" ] && [ -b "$DEV" ] || rig_error "skyzfsd serve $k was not ready in 120 s"
    log "serve $k on $DEV"
}
serve_stop() {
    kill -TERM "$SERVE_PID" 2>/dev/null || rig_error "skyzfsd serve had ended before SIGTERM: $(tail -n 2 "$OUT"/serve-*.log)"
    local rc=0
    wait_for "$SERVE_PID" 60 || rc=$?
    [ "$rc" = 0 ] || rig_error "skyzfsd serve ended with $rc on SIGTERM"
    SERVE_PID=""
    z 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN"
}
status() { timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$OUT/$1" 2>&1 || rig_error "status failed"; }
# FILE: up to 300 s for the uploader to come to rest (upload_state idle,
# no cut held), its status then in FILE.
drain() {
    local st="" t0=$SECONDS
    for _ in $(seq 1 300); do
        st=$(timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        grep -qx 'upload_state idle' <<< "$st" && grep -qx 'cuts_held 0' <<< "$st" && break
        sleep 1
    done
    { echo "seconds $((SECONDS - t0))"; printf '%s\n' "$st"; } > "$OUT/$1"
    grep -qx 'cuts_held 0' <<< "$st" || rig_error "the uploader did not drain in 300 s ($1)"
}
serve_start 1

# ---- the pool
truncate -s 256M "$WORK/log.img"
LOOP=$(losetup --find --show "$WORK/log.img")
z 120 zpool create -f -o ashift=12 -o cachefile=none -o autotrim="$AUTOTRIM" -O mountpoint="$MNT" \
    -O atime=off -O compression=on -O recordsize=128K "$POOL" "$DEV" log "$LOOP"
z 120 zpool export "$POOL"
cp --sparse=always "$WORK/log.img" "$ZDIR/log-device.img"
z 120 zpool import -d "$DEV" -d "$LOOP" -o cachefile=none "$POOL"
SIZE=$(zpool list -Hp -o size "$POOL")

# ---- aging (plan §2)
churn() { # TSV ARGS...
    local tsv=$1; shift
    rm -f "$WORK/churn.stop"
    python3 -I "$HERE/churn.py" run "$MNT" "$OUT/$tsv" --seed "$SEED" --stop "$WORK/churn.stop" "$@" \
        2>> "$OUT/churn.err" &
    CHURN_PID=$!
}
snaps() { # EVERY KEEP LOG
    rm -f "$WORK/snap.stop"
    python3 -I "$HERE/churn.py" snapshots "$POOL" "$OUT/$3" --every "$1" --keep "$2" --stop "$WORK/snap.stop" \
        2>> "$OUT/snap.err" &
    SNAP_PID=$!
}
stop_load() {
    touch "$WORK/churn.stop" "$WORK/snap.stop"
    local rc=0
    if [ -n "$CHURN_PID" ]; then wait_for "$CHURN_PID" 600 || rc=$?; CHURN_PID=""; fi
    [ "$rc" = 0 ] || rig_error "the generator ended with $rc: $(tail -n 2 "$OUT/churn.err")"
    if [ -n "$SNAP_PID" ]; then wait_for "$SNAP_PID" 300 || rc=$?; SNAP_PID=""; fi
    [ "$rc" = 0 ] || rig_error "the snapshotter ended with $rc: $(tail -n 2 "$OUT/snap.err")"
}
written() { awk -F'\t' '$1 == "end" {print $2}' "$OUT/$1" | tail -n 1; }

log "aging: fill to 70%"
t0=$SECONDS
churn churn-fill.tsv --mode fill --target 0.70
wait_for "$CHURN_PID" $((AGING_MAX_S + 600)) || rig_error "the fill ended with $?: $(tail -n 2 "$OUT/churn.err")"
CHURN_PID=""
log "aging: churn to ${AGING_MULT}x the pool ($SIZE bytes) or $AGING_MAX_S s"
snaps 2 8 snaps-aging.tsv
churn churn-aging.tsv --max-bytes $((SIZE * AGING_MULT)) --max-seconds "$AGING_MAX_S"
wait_for "$CHURN_PID" $((AGING_MAX_S + 600)) || rig_error "the aging churn ended with $?: $(tail -n 2 "$OUT/churn.err")"
CHURN_PID=""
stop_load
# The aging's end: the pool's last committed group, and head. The window
# opens only once head's group is past it (below).
z 60 zpool sync "$POOL"
AGED_GROUP=$(pool_txg "/proc/spl/kstat/zfs/$POOL/txgs")
[[ $AGED_GROUP =~ ^[0-9]+$ ]] || rig_error "the pool's txgs kstat names no committed group"
C_AGED=$(head_commit)
[[ $C_AGED =~ ^[0-9a-f]{64}$ ]] || rig_error "node B read no head at the aging's end"
info aged_group "$AGED_GROUP" "the pool's last committed group when the aging ended"
aged=$(written churn-aging.tsv)
info aged_seconds $((SECONDS - t0))
info aged_written "$aged" "bytes written by the aging churn"
info aged_multiple "$(python3 -c "print(f'{$aged / $SIZE:.2f}')")"
info aged_zpool "$(zpool list -Hp -o size,alloc,free,frag "$POOL" | tr '\t' ' ')" "size alloc free frag"
info aged_snapshots "$(zfs list -H -t snapshot -o name -r "$POOL" | wc -l)"
info aged_fill_written "$(written churn-fill.tsv)"
[ "$((aged * 2))" -ge "$((SIZE * 3))" ] || rig_error "the aging wrote $aged bytes, under 1.5x the pool's $SIZE: the pool is not aged"

# ---- the window (plan §7)
log "window: the load at $RATE MiB/s, a snapshot every $SNAP_S s"
snaps "$SNAP_S" 12 snaps-window.tsv
churn churn-window.tsv --rate "$RATE"
t_load=$SECONDS
sleep 60
# The opening (plan §7, the review of #303): the uploader is far behind
# the aging when it ends, and its first commit after it maps the whole
# backlog. c0 is head once head's group is past the aging's last group,
# so c1 .. cK are cuts of the window's load; the commits of the catch-up
# are reported beside the window (backlog.txt, backlog_*), never in its
# ratio. At most 30 minutes (CATCHUP_LIMIT_S). When head's group has
# not passed G by then (the lead's ruling on #303) the run is NOT
# MEASURED: catchup.txt says so with the counts at that moment, the load
# and the daemon stop, and the judge reads what it can; an uploader
# error or a proxy fault there is still the rig's error.
C0=""
CATCHUP_LIMIT_S=1800
catchup_txt() { # STATE: catchup.txt, with the PUT log's and the proxy's notes' lines now
    printf 'state\t%s\nhead_group\t%s\naged_group\t%s\nseconds\t%s\nlimit\t%s\nput_lines\t%s\nproxy_notes\t%s\n' \
        "$1" "${hg:-0}" "$AGED_GROUP" "$t_poll" "$CATCHUP_LIMIT_S" \
        "$(wc -l < "$OUT/put-log.tsv")" "$(cat "$OUT/put-count.log" 2>/dev/null | wc -l)" > "$OUT/catchup.txt"
}
# WHY: the load, the pool, the daemon and the proxy stopped, then the
# judge; exit as the judge (the catch-up bound, a full store before cK).
stop_and_judge() {
    stop_load
    z 300 zpool export "$POOL"
    kill -TERM "$SERVE_PID" 2>/dev/null || true
    if ! wait_for "$SERVE_PID" 60; then
        kill -KILL "$SERVE_PID" 2>/dev/null || true
        wait_for "$SERVE_PID" 30 || true
    fi
    SERVE_PID=""
    losetup -d "$LOOP"; LOOP=""
    kill -TERM "$PROXY_PID"
    wait_for "$PROXY_PID" 60 || rig_error "the proxy did not end on SIGTERM"
    PROXY_PID=""
    local rc=0
    python3 -I "$HERE/eff_check.py" judge "$OUT" > "$OUT/judge.txt" 2> "$OUT/judge.err" || rc=$?
    log "$1; the judge ended with $rc"
    exit "$rc"
}
# PHASE: the store is full before cK (store.txt says why). Its cause is
# read at once, as the bound's: anything but the store is the rig's error.
# The refs bodies are decoded first: a swap and a lease renewal that raced
# for the refs version leave a PUT refused 412, and only the bodies tell it
# from another writer's (eff_check.refused_races; runs 51933785638 and
# 52115486283 ended with the rig's error on one).
store_full() {
    [ "$1" != catchup ] || catchup_txt store_full
    status status-close.txt
    decode_bodies
    local rc=0
    python3 -I "$HERE/eff_check.py" store "$OUT" > "$OUT/store-stop.txt" 2> "$OUT/store-stop.err" || rc=$?
    [ "$rc" = 0 ] || rig_error "$(tail -n 1 "$OUT/store-stop.txt" 2>/dev/null)$(tail -n 1 "$OUT/store-stop.err")"
    log "$(cat "$OUT/store-stop.txt")"
    stop_and_judge "the store filled in the $1"
}
t_wait=$SECONDS
# Bounded by the clock and not by a count of polls (each poll is a node B
# log besides the sleep): t_poll is when the poll that read head began, so
# an opening is always within the limit and a bound always at or past it.
while :; do
    t_poll=$((SECONDS - t_wait))
    [ "$t_poll" -lt "$CATCHUP_LIMIT_S" ] || break
    store_check catchup || store_full catchup
    log_now
    hg=$(head -n 1 "$WORK/log-now.tsv" | cut -f4)
    if [[ $hg =~ ^[0-9]+$ ]] && [ "$hg" -gt "$AGED_GROUP" ]; then
        C0=$(head -n 1 "$WORK/log-now.tsv" | cut -f2)
        break
    fi
    sleep 2
done
if [ -z "$C0" ]; then
    catchup_txt bound_hit
    status status-close.txt
    # The cause, read at once and before anything is stopped: an uploader
    # error, a proxy fault or a missing counter ends the run here, with
    # the bound and the error in the summary and rig-error.txt (run
    # 49671923224 waited on a stuck generator and said only that).
    rc=0
    python3 -I "$HERE/eff_check.py" bound "$OUT" > "$OUT/bound.txt" 2> "$OUT/bound.err" || rc=$?
    [ "$rc" = 0 ] || rig_error "$(tail -n 1 "$OUT/bound.txt" 2>/dev/null)$(tail -n 1 "$OUT/bound.err")"
    log "$(cat "$OUT/bound.txt")"
    stop_and_judge "the catch-up bound was hit"
fi
catchup_txt opened
info catchup_seconds $((SECONDS - t_load)) "from the window's load starting to c0, the settling minute included"
backlog_of "$WORK/log-now.tsv" "$C_AGED" "$AGED_GROUP" > "$WORK/backlog.list" \
    || rig_error "head at the aging's end ($C_AGED) is not on head's chain"
{ printf 'aged_group\t%s\n' "$AGED_GROUP"; sed 's/^/backlog\t/' "$WORK/backlog.list"; } > "$OUT/backlog.txt"
echo "$K" > "$OUT/k.txt"
# The window (docs/skyzfs-m4-t0c-plan.md §1): B, the first commit past G,
# is the backlog's last; its child T, the tail, carries the window's load
# merged while B uploaded, and is c0: the window is the K commits above
# it. Bounded by the clock, as the catch-up's wait.
B=$(tail -n 1 "$WORK/backlog.list")
C0=""; above=""
WINDOW_LIMIT_S=1800
t_win=$SECONDS
while :; do
    t_wpoll=$((SECONDS - t_win))
    [ "$t_wpoll" -lt "$WINDOW_LIMIT_S" ] || break
    store_check window || store_full window
    log_now
    if [ -z "$C0" ]; then
        C0=$(awk -F'\t' -v b="$B" '$3 == b {print $2; exit}' "$WORK/log-now.tsv")
        if [ -n "$C0" ]; then
            echo "$C0" > "$OUT/c0.txt"
            status status-open.txt
            w0=$SECONDS
        fi
    fi
    if [ -n "$C0" ]; then
        above=$(awk -F'\t' -v c="$C0" '$2 == c {print NR - 1; exit}' "$WORK/log-now.tsv")
        [ -n "$above" ] && [ "$above" -ge "$K" ] && break
    fi
    sleep 2
done
if ! { [ -n "$above" ] && [ "$above" -ge "$K" ]; }; then
    # Not a verdict: no ratio over K commits can be read. What the
    # uploader did meanwhile says why.
    status status-close.txt
    rig_error "head's chain holds ${above:-no} commits above the tail (${C0:-not yet committed}) after $WINDOW_LIMIT_S s ($(uploader_said status-close.txt))"
fi
# cK has swapped: every PUT before its swap is in the PUT log now. A 507
# after the swap is not the window's (the review of #310): only those up
# to it count.
CK=$(awk -F'\t' -v n=$((above + 1 - K)) 'NR == n {print $2}' "$WORK/log-now.tsv")
CK_SWAP=$(swap_seq "$CK") || rig_error "no ok refs PUT names cK ${CK:-(none)} as head"
store_check window 0 "$CK_SWAP" || store_full window
status status-close.txt
info window_seconds $((SECONDS - w0))

# ---- ctl_lost (plan §8): one segment PUT aborted at half, one refused 503
touch "$OUT/arm"
FAULT_HEAD=""
for _ in $(seq 1 300); do
    if awk -F'\t' '$4 == "PUT" && $5 ~ /\/seg\// && $10 == "aborted"' "$OUT/put-log.tsv" | grep -q . \
        && awk -F'\t' '$4 == "PUT" && $5 ~ /\/seg\// && $10 == "refused"' "$OUT/put-log.tsv" | grep -q .; then
        FAULT_HEAD=$(head_commit); break
    fi
    sleep 1
done
[ -n "$FAULT_HEAD" ] || rig_error "the ctl_lost phase did not see both faults in 300 s"
# The cut in progress at the faults commits after the head read then.
for _ in $(seq 1 300); do
    above=$(above_of "$FAULT_HEAD")
    [ -n "$above" ] && [ "$above" -ge 2 ] && break
    sleep 1
done
[ -n "$above" ] && [ "$above" -ge 2 ] || rig_error "no two commits in 300 s after the ctl_lost faults"
touch "$OUT/lost-phase.txt"
stop_load

# ---- the seed (plan §7, Q-3); given up when it would pass the bucket's
# cap (docs/skyzfs-m4-t0c-plan.md §2): ratio_seed is then NOT MEASURED.
z 300 zpool export "$POOL"
drain drain.txt
SEED_GIVEN_UP=0
if [ "$SEED_PHASE" = 1 ] && ! store_check after_ck "$SEED_ALLOW"; then
    echo "none store full: the bucket's $STORE_BUCKET bytes and the seed's allowance $SEED_ALLOW would pass the cap $CAP (store.txt)" > "$OUT/seed.txt"
elif [ "$SEED_PHASE" = 1 ]; then
    BEFORE=$(head_commit)
    serve_stop
    # As any other open of the directory writes it (volume.rs: every open
    # writes a new token, synced, before it changes anything else).
    head -c 16 /dev/urandom > "$VOL/volume.start.new" && sync "$VOL/volume.start.new"
    mv "$VOL/volume.start.new" "$VOL/volume.start" && sync "$VOL"
    serve_start 2
    grep -E 'held cuts:|intent map:' "$OUT/serve-2.log" > "$OUT/seed-start.txt" || true
    if ! grep -q 'held cuts: a new state' "$OUT/seed-start.txt"; then
        echo "none the serve after the token was written anew did not say a new cut state: $(head -c 300 "$OUT/seed-start.txt")" > "$OUT/seed.txt"
        z 120 zpool import -d "$DEV" -d "$LOOP" -o cachefile=none "$POOL"
    else
        z 120 zpool import -d "$DEV" -d "$LOOP" -o cachefile=none "$POOL"
        dd if=/dev/urandom of="$MNT/seed-mark" bs=1M count=4 status=none
        z 60 zpool sync "$POOL"
        for _ in $(seq 1 600); do
            if ! store_check after_ck; then
                SEED_GIVEN_UP=1
                echo "none store full while the seed uploaded (store.txt)" > "$OUT/seed.txt"
                break
            fi
            above=$(above_of "$BEFORE")
            [ -n "$above" ] && [ "$above" -ge 1 ] && break
            sleep 1
        done
        if [ "$SEED_GIVEN_UP" = 1 ]; then
            :
        elif [ -n "$above" ] && [ "$above" -ge 1 ]; then
            log_now
            echo "seed $(awk -F'\t' -v c="$BEFORE" '$3 == c {print $2; exit}' "$WORK/log-now.tsv")" > "$OUT/seed.txt"
        else
            echo "none no commit after the new state in 600 s" > "$OUT/seed.txt"
        fi
    fi
    z 300 zpool export "$POOL"
    # A seed given up is not drained: its upload would pass the cap.
    [ "$SEED_GIVEN_UP" = 1 ] || drain drain-seed.txt
fi
store_check after_ck || true
if [ "$SEED_GIVEN_UP" = 1 ]; then
    kill -TERM "$SERVE_PID" 2>/dev/null || true
    wait_for "$SERVE_PID" 60 || { kill -KILL "$SERVE_PID" 2>/dev/null; wait_for "$SERVE_PID" 30 || true; }
    SERVE_PID=""
    z 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN"
else
    serve_stop
fi
losetup -d "$LOOP"; LOOP=""

# ---- the listing (MinIO directly), then the proxy's total
PREFIX="skynbd/v1/$VOLID/"
token=""; n=0
mkdir -p "$OUT/listing"
while :; do
    q="list-type=2&prefix=$(python3 -c 'import sys, urllib.parse; print(urllib.parse.quote(sys.argv[1], safe=""))' "$PREFIX")"
    [ -z "$token" ] || q="$q&continuation-token=$(python3 -c 'import sys, urllib.parse; print(urllib.parse.quote(sys.argv[1], safe=""))' "$token")"
    n=$((n + 1))
    code=$(curl -s -o "$OUT/listing/page-$n.xml" -w '%{http_code}' --user minioadmin:minioadmin \
        --aws-sigv4 "aws:amz:us-east-1:s3" "$S3/$BUCKET?$q")
    [ "$code" = 200 ] || rig_error "the listing answered $code"
    token=$(python3 -c '
import sys, xml.etree.ElementTree as ET
r = ET.parse(sys.argv[1]).getroot()
ns = r.tag.split("}")[0] + "}" if r.tag.startswith("{") else ""
t = r.find(ns + "IsTruncated")
c = r.find(ns + "NextContinuationToken")
print(c.text if t is not None and t.text == "true" and c is not None else "")' "$OUT/listing/page-$n.xml")
    [ -n "$token" ] || break
done
python3 -I "$HERE/eff_check.py" listing "$OUT"/listing/page-*.xml > "$OUT/listing.tsv"
kill -TERM "$PROXY_PID"
wait_for "$PROXY_PID" 60 || rig_error "the proxy did not end on SIGTERM"
PROXY_PID=""

# ---- node B: the log, the refs bodies, the commits' parents
nodeb log > "$OUT/log.tsv" || rig_error "node B's log ended with $?"
decode_bodies
cp "$OUT/log.tsv" "$OUT/commits.tsv"
cp "$OUT/log.tsv" "$WORK/chain.tsv"
commit_puts "$OUT/put-log.tsv" | while read -r h; do
    grep -q "^commit	$h	" "$WORK/chain.tsv" && continue
    rc=0
    nodeb log --from "$h" > "$WORK/log-from.tsv" 2> /dev/null || rc=$?
    line=$(head -n 1 "$WORK/log-from.tsv")
    if [ "$rc" = 0 ] && [ -n "$line" ]; then echo "$line"; else printf 'unreadable\t%s\n' "$h"; fi
done >> "$OUT/commits.tsv"

# ---- each window commit read back by hash (plan §6)
mapfile -t CS < <(python3 -I "$HERE/eff_check.py" window "$OUT") || rig_error "the window could not be read"
[ "${#CS[@]}" -eq $((K + 1)) ] || rig_error "the window holds ${#CS[@]} commits with c0, not K+1"
SEEDC=""
if grep -q '^seed ' "$OUT/seed.txt" 2>/dev/null; then SEEDC=$(cut -d' ' -f2 "$OUT/seed.txt"); fi
one_commit() { # HEX VERIFY
    local h=$1 rc=0
    nodeb map --commit "$h" > "$OUT/map/$h.tsv" 2> "$OUT/map/$h.err" || rc=$?
    echo "$rc" > "$OUT/map/$h.rc"
    [ "$2" != map ] || return 0
    rm -f "$ZDIR/nodeb.img"
    rc=0
    nodeb get --commit "$h" --out "$ZDIR/nodeb.img" > "$OUT/get/$h.txt" 2>&1 || rc=$?
    echo "$rc" > "$OUT/get/$h.rc"
    rc=0
    lim 600 zdb -e -p "$ZDIR" -C "$POOL" > "$OUT/zdbc/$h.txt" 2>&1 || rc=$?
    rc=0
    lim 600 zdb -e -p "$ZDIR" -bbbbb "$POOL" > "$OUT/zdb/$h.txt" 2>&1 || rc=$?
    echo "$rc" > "$OUT/zdb/$h.rc"
    local v=()
    [ "$2" != verify ] || v=(--verify)
    python3 -I "$HERE/eff_check.py" commit "$OUT" "$h" "$ZDIR/nodeb.img" "${v[@]}" > /dev/null 2> "$OUT/facts-$h.err" \
        || rig_error "the facts of $h: $(tail -n 1 "$OUT/facts-$h.err")"
    rm -f "$ZDIR/nodeb.img"
    gzip -f "$OUT/zdb/$h.txt"
}
# The tail (c0) is read back too, for tail_l (docs/skyzfs-m4-t0c-plan.md §1).
log "the tail: ${CS[0]}"
one_commit "${CS[0]}" plain
mapfile -t BL < <(sed -n 's/^backlog\t//p' "$OUT/backlog.txt")
for h in "${BL[@]}"; do one_commit "$h" map; done
for i in $(seq 1 "$K"); do
    how=plain
    if [ "$VERIFY_ALL" = 1 ] || [ "$i" = 1 ] || [ "$i" = "$K" ]; then how=verify; fi
    log "commit $i of $K: ${CS[$i]}"
    one_commit "${CS[$i]}" "$how"
done
[ -z "$SEEDC" ] || one_commit "$SEEDC" plain

# ---- the judge
rc=0
python3 -I "$HERE/eff_check.py" judge "$OUT" > "$OUT/judge.txt" 2> "$OUT/judge.err" || rc=$?
for f in put-log.tsv churn-aging.tsv; do gzip -kf "$OUT/$f"; done
tar -C "$OUT" -czf "$OUT/refs-bodies.tar.gz" refs-bodies refs-decoded && rm -rf "${OUT:?}/refs-bodies" "$OUT/refs-decoded"
log "the judge ended with $rc"
exit "$rc"
