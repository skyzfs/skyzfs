# shellcheck shell=bash
# zfs_stuck_say [mark]: what holds ZFS when a zpool command has run out
# of its limit, in one line (M1.T25). It judges nothing.
#
# Seen on arm64 (run 43389048554): after a pool suspended, txg_sync
# stayed running for 18 minutes while the first zpool status held the
# namespace lock, and every zpool command after it waited behind that
# one. The rig's lines then read "rc 124" and "zpool create failed",
# which looked like a limit too short.
#
# The line has:
# - the zpool processes in uninterruptible sleep, counted by the ZFS
#   function each waits in (from its kernel stack). Those waiting for
#   the namespace lock are only counted; the others, among them the
#   holder, are named by pid;
# - the states of the txg_sync threads;
# - since MARK: the kernel's reports of hung tasks, how many times
#   txg_sync was shown in them and how many of those it was running,
#   and the owners they name of the locks waited on. A mark that is not
#   in the log says so;
# - what zfs_spin_say measures, below.
#
# Every read of a kernel stack is under a limit of 5 s (a stack read can
# wait for the task). Needs lim (tests/lib/lim.sh), klog_since (klog.sh)
# and OUT. ZS_PROC is /proc, or a made-up tree in the tests.
#
# The mark (M1.T32). In the stuck state seen on arm64 (runs 43389048554
# and 43545561531) a zpool command holds the namespace lock while it
# waits in spa_config_enter, every zpool command after it waits for
# that lock, and the state lasted to the end of the job. So ZFS on this
# machine counts as stuck when, at a call (each comes after a zpool
# command ran out of its limit), a zpool process waits in the kernel in
# spa_namespace_enter or in spa_config_enter. Any zpool process counts,
# not only the one whose command ran out. A zpool process waiting
# elsewhere does not: the rig's own `zpool sync` loop waits in
# txg_wait_synced on a pool it suspends on purpose, and a command that
# was only slow is not a stuck ZFS. Then, when ZS_FILE is set, the
# first such call writes ZS_WHERE (what the rig was doing) and its line
# to ZS_FILE, which zfs_stuck_since reads; the call is often in a
# command substitution, so the mark is a file and not a variable.
# Every call that finds a zpool process waiting in the kernel also adds
# to ZS_STACKS, when set, the kernel stack of each task waiting in the
# kernel and of each txg_sync thread, under the time of the call: what
# holds which lock is then in the artifact, whatever the kernel's
# hung-task reports said.
zfs_stuck_say() {
    local proc=${ZS_PROC:-/proc} p c st fn ns=0 locks=0 named="" n_d=0 txg="" k n shown run owners
    for p in "$proc"/[0-9]*; do
        c=$(cat "$p/comm" 2>/dev/null) || continue
        case $c in zpool|txg_sync) ;; *) continue ;; esac
        st=$(sed 's/^.*) //' "$p/stat" 2>/dev/null | cut -c1)
        if [ "$c" = txg_sync ]; then txg+="${st:-?}"; continue; fi
        [ "$st" = D ] || continue
        n_d=$((n_d + 1))
        fn=$(lim 5 cat "$p/stack" 2>/dev/null | grep -oE '(spa_namespace_enter|spa_config_enter|txg_wait_synced|spa_vdev_state_enter|zfs_ioc_[a-z_]+)' | head -n 1)
        if [ "$fn" = spa_namespace_enter ]; then ns=$((ns + 1)); else named+="${named:+, }${p##*/} in ${fn:-?}"; fi
        case $fn in spa_namespace_enter|spa_config_enter) locks=$((locks + 1)) ;; esac
    done
    k="zpool processes waiting in the kernel: $n_d"
    [ "$n_d" = 0 ] || k+=" ($ns for the namespace lock${named:+; $named})"
    k+="; txg_sync threads' states: ${txg:-none}"
    if [ -n "${1:-}" ]; then
        if klog_since "$1" > "$OUT/stuck.tmp"; then
            n=$(grep -c 'blocked for more than' "$OUT/stuck.tmp" || true)
            shown=$(grep -c 'task:txg_sync ' "$OUT/stuck.tmp" || true)
            run=$(grep -c 'task:txg_sync .*state:R' "$OUT/stuck.tmp" || true)
            owners=$(grep -oE 'likely owned by task [^ ]+' "$OUT/stuck.tmp" | awk '{ sub(/\.$/, "", $NF); print $NF }' | sort | uniq -c | sort -rn | head -n 4 | awk '{ printf "%s%s x%s", (NR > 1 ? ", " : ""), $2, $1 }')
            k+="; the kernel since the mark: $n hung-task reports, txg_sync shown $shown times and running in $run of them, lock owners named: ${owners:-none}"
        else
            k+="; the kernel log since the mark is lost"
        fi
    fi
    k+="; $(zfs_spin_say)"
    if [ "$n_d" != 0 ]; then
        [ -z "${ZS_STACKS:-}" ] || zs_stacks "${ZS_WHERE:-}" >> "$ZS_STACKS" 2>&1
        if [ "$locks" != 0 ] && [ -n "${ZS_FILE:-}" ] && [ ! -s "$ZS_FILE" ]; then
            printf '%s\t%s\n' "${ZS_WHERE:-somewhere the rig did not name}" "$k" > "$ZS_FILE"
        fi
    fi
    echo "$k"
}
# zfs_spin_say: the CPU time each txg_sync thread used over about 2 s,
# and the tasks that wait in the kernel inside zio_suspend, in one line.
# It judges nothing.
#
# The hang of check d's `zpool clear` is openzfs/zfs#19512, in ZFS
# 2.2.4 to 2.2.12, 2.3.0 to 2.3.9 and 2.4.0 to 2.4.4 (fixed in 2.3.10
# and 2.4.5): txg_sync_thread() goes round with a bare `continue` while
# the pool is suspended, never sleeps, and
# holds tx_sync_lock. zio_suspend() takes that lock (txg_wait_kick), so
# the pool's one z_null_int thread waits there for good; the probe that
# `zpool clear` waits for needs that thread, and only the clear would
# end the suspension. A sampled state R does not show a spin and a
# hung-task report names no lock. This does: a thread that spins used
# about all of the ticks, one that waits used none, and the tasks in
# zio_suspend are those the lock holds up. Taken before the clear, it
# also says whether the pool was stuck before the clear was given.
zfs_spin_say() {
    local proc=${ZS_PROC:-/proc} p c st t1 us hz said="" held="" i
    local -a pids=() before=() sampled=()
    for p in "$proc"/[0-9]*; do
        c=$(cat "$p/comm" 2>/dev/null) || continue
        if [ "$c" = txg_sync ]; then pids+=("${p##*/}"); continue; fi
        # The zpool processes are zfs_stuck_say's: it names what they wait in.
        [ "$c" != zpool ] || continue
        st=$(sed 's/^.*) //' "$p/stat" 2>/dev/null | cut -c1)
        [ "$st" = D ] || continue
        if lim 5 cat "$p/stack" 2>/dev/null | grep -q ' zio_suspend+'; then held+="${held:+, }$c ${p##*/}"; fi
    done
    # Only now, after the stacks: reading one can take 5 s, and what a
    # thread used in that time must not count against the pause.
    for i in "${!pids[@]}"; do before[i]=$(zs_ticks "$proc/${pids[i]}"); sampled[i]=$(zs_now); done
    [ "${#pids[@]}" = 0 ] || zs_pause
    for i in "${!pids[@]}"; do
        t1=$(zs_ticks "$proc/${pids[i]}")
        us=$(($(zs_now) - sampled[i])); hz=$(getconf CLK_TCK)
        said+="${said:+, }${pids[i]} "
        if [ -n "${before[i]}" ] && [ -n "$t1" ]; then said+="$((t1 - before[i])) of $((us * hz / 1000000)) ticks"; else said+="not read"; fi
    done
    echo "txg_sync threads' CPU time: ${said:-none}; tasks waiting in zio_suspend: ${held:-none}"
}
# The tests put their own in the place of these two.
zs_pause() { sleep 2; }
zs_now() { echo "${EPOCHREALTIME/[.,]/}"; } # in microseconds
# directory in /proc: the task's CPU time in ticks, utime + stime
# (fields 14 and 15 of stat); empty when they cannot be read.
zs_ticks() {
    sed 's/^.*) //' "$1/stat" 2>/dev/null | awk 'NF >= 13 { print $12 + $13 }'
}
# zfs_stuck_since: prints where ZFS was marked stuck and exits 0, or
# exits 1 when it was not (or when ZS_FILE is not set).
zfs_stuck_since() {
    [ -n "${ZS_FILE:-}" ] && [ -s "$ZS_FILE" ] || return 1
    cut -f1 "$ZS_FILE" | head -n 1
}
# zs_stacks [where]: every task waiting in the kernel (state D) and
# every txg_sync thread, each with its kernel stack (read under 5 s).
zs_stacks() {
    local proc=${ZS_PROC:-/proc} p c st
    echo "== $(date -u +%FT%TZ) ${1:-}"
    for p in "$proc"/[0-9]*; do
        c=$(cat "$p/comm" 2>/dev/null) || continue
        st=$(sed 's/^.*) //' "$p/stat" 2>/dev/null | cut -c1)
        [ "$st" = D ] || [ "$c" = txg_sync ] || continue
        echo "-- ${p##*/} $c $st"
        lim 5 cat "$p/stack" 2>/dev/null || echo "(the stack was not read in 5 s)"
    done
}
