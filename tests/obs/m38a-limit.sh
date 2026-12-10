# shellcheck shell=bash
# A course of the M3.8a probes under a time limit. Sourced, not run.
#
# A course that does not end is a finding of the rig and not a job that
# hangs until it is cancelled: a command on a held or suspended pool can
# sleep uninterruptibly in the kernel, and `lim` (tests/lib/lim.sh)
# abandons such a command but only where it is used. The limit here is
# around the whole course, which runs in the background of the calling
# shell: when it is still there at its limit, the caller's ON_HANG
# writes what the machine says while the tasks are still stuck, and the
# course's tree is ended (TERM, and KILL five seconds later). A task in
# uninterruptible sleep survives even that; it is left behind, the
# finding, on a throwaway machine.

# tree_pids PID: PID and each of its descendants, one per line, parents
# first. A descendant whose parent ended before the look is not in it.
tree_pids() {
    ps -e -o pid=,ppid= 2>/dev/null | awk -v root="$1" '
        { kids[$2] = kids[$2] " " $1 }
        END {
            n = 1; q[1] = root
            for (i = 1; i <= n; i++) {
                print q[i]
                m = split(kids[q[i]], a, " ")
                for (j = 1; j <= m; j++) q[++n] = a[j]
            }
        }'
}

# task_state PID: the state letter of /proc/PID/stat, empty when gone.
task_state() { sed 's/^.*) //' "/proc/$1/stat" 2>/dev/null | cut -c1 || true; }

# left_pids PID...: those still there and not a zombie.
left_pids() {
    local p s
    for p in "$@"; do
        s=$(task_state "$p")
        case $s in ''|Z|X) ;; *) echo "$p" ;; esac
    done
}

# limit_wait PID LIMIT_S ON_HANG: wait for PID, a background job of the
# calling shell; its status, or 124 when it was still there LIMIT_S
# seconds later. Then `ON_HANG PID` is run first, with the tree still
# there, in the background and for at most LIMITED_EVIDENCE_S seconds
# (it may itself be caught by what holds the course), and then the tree
# is ended. LIMITED_LEFT holds the pids of the tree still there after
# the KILL (empty when it ended), LIMITED_TREE the tree as it was, and
# LIMITED_EVIDENCE "ended" or "cut" for ON_HANG.
# shellcheck disable=SC2034  # read by the caller
LIMITED_LEFT=""
# shellcheck disable=SC2034
LIMITED_TREE=""
# shellcheck disable=SC2034
LIMITED_EVIDENCE=""
LIMITED_EVIDENCE_S=${LIMITED_EVIDENCE_S:-300}
# shellcheck disable=SC2034
limit_wait() {
    local pid=$1 secs=$2 on_hang=$3 end s tree hp i
    LIMITED_LEFT=""
    LIMITED_TREE=""
    LIMITED_EVIDENCE=""
    end=$(( $(date +%s) + secs ))
    while :; do
        s=$(task_state "$pid")
        case $s in ''|Z|X) wait "$pid"; return ;; esac
        [ "$(date +%s)" -lt "$end" ] || break
        sleep 1
    done
    tree=$(tree_pids "$pid")
    LIMITED_TREE=$(echo "$tree" | tr '\n' ' ')
    "$on_hang" "$pid" &
    hp=$!
    for (( i = 0; i < LIMITED_EVIDENCE_S; i++ )); do
        case $(task_state "$hp") in ''|Z|X) break ;; esac
        sleep 1
    done
    # shellcheck disable=SC2046  # one pid a word
    case $(task_state "$hp") in
        ''|Z|X) wait "$hp" 2>/dev/null; LIMITED_EVIDENCE="ended" ;;
        *) kill -KILL $(tree_pids "$hp") 2>/dev/null; LIMITED_EVIDENCE="cut" ;;
    esac
    # shellcheck disable=SC2086  # one pid a word
    kill -TERM $tree 2>/dev/null
    sleep 5
    # shellcheck disable=SC2046,SC2086
    kill -KILL $(left_pids $tree) 2>/dev/null
    sleep 1
    # shellcheck disable=SC2086
    LIMITED_LEFT=$(left_pids $tree | tr '\n' ' ')
    # The course's own shell is reaped when it ended; one that sleeps
    # uninterruptibly is not waited for.
    case $(task_state "$pid") in ''|Z|X) wait "$pid" 2>/dev/null ;; esac
    return 124
}

# run_limited LIMIT_S ON_HANG COMMAND...: COMMAND in the background,
# under limit_wait.
run_limited() {
    local secs=$1 on_hang=$2
    shift 2
    "$@" &
    limit_wait "$!" "$secs" "$on_hang"
}
