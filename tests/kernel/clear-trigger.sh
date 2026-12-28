#!/bin/bash
# A pool that suspends while its txg_sync thread is outside spa_sync()
# with work due, and then `zpool clear`: the trigger of the hang of
# openzfs/zfs#19512 (tests/kernel/zfs-stuck.sh, zfs_spin_say, says how
# it hangs), as often as asked or until the first hang.
#
#   clear-trigger.sh OUT WORK TRIALS
#
# No ublk and no daemon: the pool is on a device-mapper device over a
# loop device, and the device's table is switched to the `error` target
# and back. What makes the trigger sure, by the source of ZFS 2.4.1:
# - Nothing writes to the pool when the device fails. Reads fail, the
#   probe of the device fails, and a read that ends in ENXIO suspends
#   the pool. No sync fails, so txg_sync does not wait inside spa_sync.
# - `zpool sync` runs in a loop. On a pool with nothing to write each
#   goes through empty transaction groups that do no I/O, so txg_sync
#   comes round its loop with a waiter on it, finds the pool suspended,
#   and in an unfixed ZFS goes round for ever with tx_sync_lock held.
# - One more read once the pool is suspended, of a file not read before.
#   The root zio of a failed read is finished by the pool's one
#   z_null_int thread, which calls zio_suspend() and waits there for
#   tx_sync_lock. The clear's probe needs that thread. Without this read
#   the reads in flight at the failure decide it: in run 52184732508
#   txg_sync span in 169 of 177 trials of the unfixed builds, and the
#   clear hung in 18 (in 15 of them behind z_null_int).
#
# Each trial is a new pool, and its facts are in OUT/trial-N.tsv (key,
# tab, value). clear_trigger_check.py judges them, and this script goes
# on only while the word is RESUMED: after a hang no zpool command on
# the machine returns. Exit 0 when the trials ended (a hang is a
# result), 2 when the rig could not do its part.
#
# Runs as root on a machine to throw away. A hang leaves processes that
# cannot be killed and a pool that cannot be destroyed.
set -u
OUT=${1:?output directory}; WORK=${2:?work directory}; TRIALS=${3:?number of trials}
HERE=$(cd "$(dirname "$0")" && pwd)
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 2; }
[[ $TRIALS =~ ^[1-9][0-9]*$ ]] || { echo "trials is a count: '$TRIALS'"; exit 64; }
mkdir -p "$OUT" "$WORK" || exit 2
OUT=$(cd "$OUT" && pwd); WORK=$(cd "$WORK" && pwd)
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
# shellcheck source=tests/lib/gnu-dd.sh
. "$HERE/../lib/gnu-dd.sh"
# shellcheck source=tests/kernel/klog.sh
. "$HERE/klog.sh"
# shellcheck source=tests/kernel/zfs-stuck.sh
. "$HERE/zfs-stuck.sh"
# shellcheck disable=SC2034  # read by zfs_stuck_say
ZS_STACKS=$OUT/stacks.txt
DM=skz-clear
DEV=/dev/mapper/$DM
READERS=8
CLEAR_S=60 # a clear that works takes well under a second

now_ms() { echo $((${EPOCHREALTIME/[.,]/} / 1000)); }
pool_state() { cat "/proc/spl/kstat/zfs/$1/state" 2>/dev/null || echo unknown; }
rec() { printf '%s\t%s\n' "$1" "$(printf '%s' "$2" | tr '\t\n' '  ')" | tee -a "$FACTS"; }
dm_to() { # linear or error: what the device does from now on
    local table="0 $SECTORS linear $LOOP 0"
    [ "$1" = linear ] || table="0 $SECTORS error"
    lim 60 dmsetup suspend --nolockfs "$DM" || return 1
    printf '%s\n' "$table" | lim 30 dmsetup load "$DM" || { lim 60 dmsetup resume "$DM"; return 1; }
    lim 60 dmsetup resume "$DM"
}
logged() { # log command...: its status in RC, or 125 (lim's own for "not started") when the log cannot be opened and nothing ran
    local log=$1; shift
    RC=125
    { "$@"; RC=$?; } > "$log" 2>&1
}
write_after() { # directory log: a write with fsync after the clear, or the rig's error when none was made
    logged "$2" lim 60 "$DD" if=/dev/zero of="$1/after" bs=1M count=4 conv=fsync status=none
    case $RC in
        0) rec write_after_clear ok ;;
        124) rec write_after_clear "not done in 60 s" ;;
        125|126|127) rec error "the write after the clear was never started: status $RC" ;;
        *) rec write_after_clear "failed with $RC: $(tail -n 1 "$2")" ;;
    esac
}
helpers_stop() { # they may be blocked on the pool: told, killed, not waited for
    touch "$STOP"
    [ "${#HELPERS[@]}" = 0 ] || kill -9 "${HELPERS[@]}" 2>/dev/null
}
trial() { # number: writes the facts; "error" is the rig's own failure
    local pool=skzc-$1 mnt=$WORK/mnt-$1 i st t0 rc mark reads0
    STOP=$WORK/stop-$1; HELPERS=()
    mkdir -p "$mnt"
    lim 120 zpool create -f -o ashift=12 -o cachefile=none -o failmode=wait \
        -O mountpoint="$mnt" -O compression=off -O atime=off -O primarycache=metadata \
        "$pool" "$DEV" > "$OUT/create-$1.log" 2>&1 || { rec error "zpool create: $(tail -n 1 "$OUT/create-$1.log")"; return; }
    for i in $(seq 1 $READERS) late; do
        lim 120 "$DD" if=/dev/urandom of="$mnt/f$i" bs=1M count=16 conv=fsync status=none || { rec error "the files could not be written"; return; }
    done
    lim 120 zpool sync "$pool" || { rec error "zpool sync before the readers"; return; }
    for i in $(seq 1 $READERS); do
        # shellcheck disable=SC2094
        ( n=0; while [ ! -e "$STOP" ]; do
              if cat "$mnt/f$i" > /dev/null 2>> "$OUT/reader-$1.log"; then n=$((n + 1)); echo "$n" > "$WORK/reads-$1-$i"; else sleep 0.1; fi
          done ) &
        HELPERS+=($!)
    done
    for i in 1 2; do
        ( while [ ! -e "$STOP" ]; do zpool sync "$pool" 2>/dev/null || sleep 0.1; done ) &
        HELPERS+=($!)
    done
    sleep 3
    for i in $(seq 1 600); do # a runner's disk can stand still for some seconds
        reads0=$(cat "$WORK/reads-$1-"* 2>/dev/null | awk '{ s += $1 } END { print s + 0 }')
        [ "$reads0" -lt $((READERS * 2)) ] || break
        sleep 0.1
    done
    rec reads_before_the_failure "$reads0"
    [ "$reads0" -ge $((READERS * 2)) ] || { rec error "only $reads0 files were read in a minute: $(zfs_stuck_say)"; helpers_stop; return; }
    mark=$(klog_mark)
    t0=$(now_ms)
    dm_to error || { rec error "the device could not be made to fail"; helpers_stop; return; }
    for i in $(seq 1 600); do st=$(pool_state "$pool"); [ "$st" != SUSPENDED ] || break; sleep 0.1; done
    rec state_when_failing "$st"
    rec suspended_after_ms "$(($(now_ms) - t0))"
    if [ "$st" != SUSPENDED ]; then rec error "the pool did not suspend in 60 s"; dm_to linear; helpers_stop; return; fi
    sleep 3
    rec spin_when_suspended "$(zfs_spin_say)"
    # The late read, of a file nobody has read: see the head.
    cat "$mnt/flate" > /dev/null 2>> "$OUT/reader-$1.log" &
    HELPERS+=($!)
    sleep 2
    rec spin_before_clear "$(zfs_spin_say)"
    dm_to linear || { rec error "the device could not be brought back"; return; }
    if lim 30 "$DD" if="$DEV" of=/dev/null bs=1M count=8 iflag=direct status=none 2> "$OUT/back-$1.log"; then rec device_back ok; else rec device_back "does not read: $(tail -n 1 "$OUT/back-$1.log")"; fi
    t0=$(now_ms)
    logged "$OUT/clear-$1.log" lim $CLEAR_S zpool clear "$pool"; rc=$RC
    rec clear_rc "$rc"
    rec clear_ms "$(($(now_ms) - t0))"
    if [ "$rc" = 124 ]; then
        rec spin_after_clear "$(zfs_spin_say)"
        rec stuck "$(zfs_stuck_say "$mark")"
        rec state_after_clear "$(pool_state "$pool")"
        klog_since "$mark" > "$OUT/kernel-$1.log" || rec kernel_log lost
        return
    fi
    for i in $(seq 1 300); do st=$(pool_state "$pool"); [ "$st" != ONLINE ] || break; sleep 0.1; done
    rec state_after_clear "$st"
    write_after "$mnt" "$OUT/write-$1.log"
    klog_since "$mark" > "$OUT/kernel-$1.log" || rec kernel_log lost
    helpers_stop
    # Not `wait`: lim's children are this shell's too.
    for i in $(seq 1 300); do pgrep -f "$mnt/f|zpool sync $pool\$" > /dev/null || break; sleep 0.1; done
    rc=1
    for i in 1 2 3; do
        if lim 60 zpool destroy -f "$pool" > "$OUT/destroy-$1.log" 2>&1; then rc=0; break; fi
        sleep 2
    done
    if [ $rc = 0 ]; then rec destroyed ok; else rec destroyed "$(tail -n 1 "$OUT/destroy-$1.log")"; fi
}

FACTS=$OUT/machine.tsv
rec kernel "$(uname -r)"
rec cpus "$(nproc)"
rec module_version_at_trials "$(cat /sys/module/zfs/version 2>/dev/null)"
rec module_srcversion_at_trials "$(cat /sys/module/zfs/srcversion 2>/dev/null)"
rec userland "$(lim 30 zfs version 2>&1 | head -n 1)"
zed=$(systemctl is-active zfs-zed 2>/dev/null)
rec zed "$zed"
case $zed in inactive|failed) ;; *) rec error "zed is '$zed', and would act on the failed device by itself"; exit 2 ;; esac
modprobe dm-mod 2>/dev/null
if ! truncate -s 1G "$WORK/disk.img" || ! LOOP=$(losetup --find --show "$WORK/disk.img"); then rec error "no loop device"; exit 2; fi
SECTORS=$(blockdev --getsz "$LOOP")
echo "0 $SECTORS linear $LOOP 0" | dmsetup create "$DM" || { rec error "no device-mapper device"; exit 2; }
udevadm settle -t 30 || true
word=""
for n in $(seq 1 "$TRIALS"); do
    echo "== trial $n of $TRIALS"
    FACTS=$OUT/trial-$n.tsv; : > "$FACTS"
    trial "$n"
    word=$(python3 -I "$HERE/clear_trigger_check.py" trial "$FACTS") || word=ERROR
    echo "== trial $n: $word"
    [ "$word" = RESUMED ] || break
    [ "$(awk -F'\t' '$1 == "destroyed" { print $2 }' "$FACTS")" = ok ] || { echo "the pool could not be destroyed: no further trial"; break; }
done
[ "$word" != ERROR ] || exit 2
