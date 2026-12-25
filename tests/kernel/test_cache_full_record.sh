#!/bin/bash
# Tests of the courses cfull, cfullb and cfullu (cache-full-record.sh):
# the floor the rig works out against the check's, the order of each
# phase's steps (on which the check's pins rest: a sync begun in the
# hold and read at the release, the release after it), the background
# sync and the marks against fakes, a volume lost caught, the agent's
# settings put back after each run, and the wiring into cut-record.sh,
# cache_check.py and the cache rig's workflow. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_full_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-full-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT
# The course's file sourced as cut-record.sh does, with its names set.
load() {
    RECS=""; UPLOAD=1; WORK=$T/w; FULL_NAMED="cfull cfullb cfullu"
    # shellcheck source=tests/lib/lim.sh
    . "$HERE/../lib/lim.sh"
    # shellcheck source=tests/kernel/cache-full-record.sh
    . "$SCRIPT"
    eval "$(sed -n '/^cache_verdict() {$/,/^}$/p' "$HERE/cache-record.sh")"
    eval "$(sed -n '/^serve_end() {$/,/^}$/p' "$CUT")"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
}
mkdir -p "$T/w"

# The floor: 3 x D in whole 4 MiB regions, as the check works it out.
for d in $((16 << 20)) $((1 << 20)) 1717986918 $(((4 << 20) / 3 + 1)); do
    got=$( (load; full_floor "$d") )
    want=$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_under_check as u; print(u.floor_of(int(sys.argv[2])))' "$HERE" "$d")
    is "the floor of $d is the check's" "$got" "$want"
done

# The marks: the time and serve's standard error's length.
(
    load; CDIR=$T/m; mkdir -p "$CDIR"; : > "$CDIR/phases.tsv"
    SERVE_LOG=$T/m/serve.log; printf 'abc\n' > "$SERVE_LOG"
    full_mark a-begin
    printf 'more\n' >> "$SERVE_LOG"
    full_mark a-held
)
is "a mark names the length of standard error then" "$(cut -f1,3 "$T/m/phases.tsv" | tr '\t\n' ': ')" "a-begin:4 a-held:9 "
is "a mark's time is in ms" "$(cut -f2 "$T/m/phases.tsv" | head -n 1 | grep -cE '^[0-9]{13}$')" 1

# The time owes nothing to date(1): a date that prints the time as uutils'
# date 0.9.0 to 0.12.0 does in the first 100 ms of a second (`%3N` with
# the nanoseconds' leading zeros dropped: 0.0691 s as 691 ms, run
# 48887222597) is not read, and the times rise as the clock does.
mkdir -p "$T/dbin"
printf '#!/bin/sh\necho 1797029214691\n' > "$T/dbin/date"; chmod +x "$T/dbin/date"
(
    load; PATH=$T/dbin:$PATH
    a=$(full_now)
    t=${EPOCHREALTIME/[^0-9]/}
    prev=0; down=0
    for _i in $(seq 1 300); do n=$(full_now); [ "$n" -ge "$prev" ] || down=$((down + 1)); prev=$n; done
    echo "$(( a - 10#$t / 1000 <= 0 && 10#$t / 1000 - a <= 100 )) $down" > "$T/m/now.txt"
)
is "the time is bash's clock in ms, not a date that misprints it, and never goes back" "$(cat "$T/m/now.txt")" "1 0"

# The sync in the background: pending while zpool sync has not returned,
# then begun, returned and its status.
mkdir -p "$T/bin"
printf '#!/bin/sh\nsleep 1\nexit 0\n' > "$T/bin/zpool"; chmod +x "$T/bin/zpool"
(
    load; CDIR=$T/s; mkdir -p "$CDIR"; POOL=p; PATH=$T/bin:$PATH
    full_sync_bg a
    full_sync_at_release a
    FULL_WAKE_S=10
    full_sync_wait a
)
is "a sync still in the kernel at the release reads pending" "$(cat "$T/s/sync-a-at-release.txt")" pending
is "the sync, once returned: begun, returned, status 0" "$(awk -F '\t' '{ print NF, ($2 >= $1), $3 }' "$T/s/sync-a.tsv")" "3 1 0"

# The kick: its own source copied into the pool, a sync, how each ended;
# the source removed. One that hangs is killed with what it runs, and
# the handle forgotten.
mkdir -p "$T/k/pool" "$T/kbin"
printf '#!/bin/sh\nexit 0\n' > "$T/kbin/zpool"; chmod +x "$T/kbin/zpool"
(
    load; CDIR=$T/k; MNT=$T/k/pool; POOL=p; PATH=$T/kbin:$PATH
    head -c 4096 /dev/urandom > "$T/k/src-1"
    sha256sum < "$T/k/src-1" > "$T/k/want"
    full_kick 1 "$T/k/src-1" & FULL_KICKS=" $!"
    FULL_WAKE_S=10
    full_kicks_wait
    echo "${FULL_KICKS:-none}" > "$T/k/after"
)
is "the kick: copied, synced, its source removed, its handle forgotten after the wait" \
    "$(tr '\t\n' ': ' < "$T/k/kick-1.tsv")|$(sha256sum < "$T/k/pool/k1" | cmp -s - "$T/k/want" && echo same)|$([ -e "$T/k/src-1" ] || echo gone)|$(cat "$T/k/after")" \
    "cp:0 sync:0 |same|gone|none"
# The fake sync keeps its own pid, so that the test looks at it alone.
printf '#!/bin/sh\necho $$ > %s/k/sync.pid\nexec sleep 30\n' "$T" > "$T/kbin/zpool"
(
    load; CDIR=$T/k; MNT=$T/k/pool; POOL=p; PATH=$T/kbin:$PATH
    head -c 4096 /dev/urandom > "$T/k/src-2"
    full_kick 2 "$T/k/src-2" & FULL_KICKS=" $!"
    sleep 1
    { [ -s "$T/k/sync.pid" ] && kill -0 "$(cat "$T/k/sync.pid")" && echo running; } > "$T/k/before" 2>/dev/null || true
    t0=$(date +%s)
    full_kicks_kill
    echo "$(($(date +%s) - t0)) ${FULL_KICKS:-none}" > "$T/k/killed"
)
sleep 0.5
is "a kick that hangs is killed with its sync, at once" \
    "$(cat "$T/k/before")|$(cut -d' ' -f2 "$T/k/killed")|$(awk '{ print ($1 <= 2) }' "$T/k/killed")|$(kill -0 "$(cat "$T/k/sync.pid")" 2>/dev/null && echo alive || echo 0)" \
    "running|none|1|0"
is "a lost volume and the cleanup kill the kicks" \
    "$(body_of full_lost | grep -c '^    full_kicks_kill$')$(body_of full_cleanup | grep -c '^    full_kicks_kill$')" 11

# A sync that returned before the release reads returned, not pending.
printf '#!/bin/sh\nexit 0\n' > "$T/bin/zpool"
(
    load; CDIR=$T/s2; mkdir -p "$CDIR"; POOL=p; PATH=$T/bin:$PATH
    full_sync_bg a
    FULL_WAKE_S=10
    full_sync_wait a
    full_sync_at_release a
)
is "a sync that returned before the release reads returned" "$(cat "$T/s2/sync-a-at-release.txt")" returned

# The agent's settings put back by the cleanup when the course ends in
# the middle of a run (the rig's error, a kill), and left alone where
# nothing was saved.
mkdir -p "$T/r/params"
echo wait > "$T/r/params/zfs_deadman_failmode"; echo 0 > "$T/r/hung"
(
    load; CDIR=$T/r; ZFS_PARAMS=$T/r/params; FULL_HUNG=$T/r/hung
    trap full_cleanup EXIT
    FULL_SAVED_FAILMODE=$(cat "$ZFS_PARAMS/$FULL_FAILMODE"); FULL_SAVED_HUNG=$(cat "$FULL_HUNG")
    echo panic > "$ZFS_PARAMS/$FULL_FAILMODE"; echo 1 > "$FULL_HUNG"
    exit 2
)
is "a course ended in the middle of the agent's runs: the settings put back" \
    "$(cat "$T/r/params/zfs_deadman_failmode") $(cat "$T/r/hung")" "wait 0"
echo continue > "$T/r/params/zfs_deadman_failmode"
(
    load; CDIR=$T/r; ZFS_PARAMS=$T/r/params; FULL_HUNG=$T/r/hung
    full_cleanup
)
is "nothing saved: the cleanup leaves the node's settings alone" "$(cat "$T/r/params/zfs_deadman_failmode")" continue

# A volume lost: serve has ended.
(
    load; CDIR=$T/l; mkdir -p "$CDIR"; : > "$CDIR/verdicts.tsv"
    SERVE_LOG=$T/l/serve.log; echo "skyzfsd: the volume failed: write: No space left on device" > "$SERVE_LOG"
    sleep 0 & SERVE_PID=$!; wait "$SERVE_PID"
    if full_alive; then echo alive > "$CDIR/said"; else echo lost > "$CDIR/said"; fi
)
is "serve ended: lost, with lost.txt and the verdict not_failed" \
    "$(cat "$T/l/said")|$(grep -c 'No space left' "$T/l/lost.txt")|$(cut -f1 "$T/l/verdicts.tsv")" "lost|1|not_failed"

# The agent: each run with its setting, put back after it, its status kept.
mkdir -p "$T/a/params"
echo wait > "$T/a/params/zfs_deadman_failmode"; echo 0 > "$T/a/hung"
cat > "$T/a/agent" <<EOF
#!/bin/sh
m=\$(cat $T/a/params/zfs_deadman_failmode); h=\$(cat $T/a/hung)
echo "\$m \$h" >> $T/a/seen
if [ "\$m" != wait ] || [ "\$h" != 0 ]; then echo "skyzfs-agent: the pool is refused a publish: ..." >&2; exit 5; fi
echo "snap/t published"
EOF
chmod +x "$T/a/agent"
(
    load; CDIR=$T/a/c; mkdir -p "$CDIR"; ZFS_PARAMS=$T/a/params; FULL_HUNG=$T/a/hung; AGENT=$T/a/agent
    VOL=v; RUN=r; DEV=d; POOL=p
    full_agents
)
is "the agent ran with each setting, in order" "$(tr '\n' '|' < "$T/a/seen")" "continue 0|panic 0|wait 1|wait 0|"
is "each run's setting recorded as the check reads it" \
    "$(for l in continue panic hung accepted; do cat "$T/a/c/agent-$l.set"; done | tr '\n' '|')" "continue 0|panic 0|wait 1|wait 0|"
is "each run's status" "$(for l in continue panic hung accepted; do cat "$T/a/c/agent-$l.rc"; done | tr '\n' ' ')" "5 5 5 0 "
is "the node's settings put back" "$(cat "$T/a/params/zfs_deadman_failmode") $(cat "$T/a/hung")" "wait 0"

# The phases' order, on which the check's pins rest.
is "phase A: the ballast, the writer, the hold seen, its statuses around the sync, the release after the look at the sync" \
    "$(order_of full_phase_a '^    (\[ "\$ballast"|full_writer_start|if ! full_until_held|full_mark a-held|full_status a[123]|full_sync_bg|sleep|full_sync_at_release|full_mark a-release|rm -f|full_sync_wait|full_until_free)')" \
    "[ full_writer_start if full_mark full_status full_sync_bg sleep full_status full_sync_at_release full_mark rm full_sync_wait full_until_free full_status "
is "phase B: the lane empty, the mark, the writer unpaced, the fill and a sync at once, the hold seen, the sync, the release after the look at it, paced again" \
    "$(order_of full_phase_b '^    (full_until_free|full_fill|\( lim 600 zpool sync|full_mark "b\$k-(fill|held|release)"|full_sync_bg|full_sync_at_release|rm -f|touch|full_sync_wait|full_status)')" \
    "full_until_free full_mark rm full_fill full_mark full_status full_sync_bg full_status full_sync_at_release full_mark touch rm full_sync_wait full_until_free full_status "
is "phase B's first rm unpaces the writer; the writer sleeps only while paced" \
    "$(body_of full_phase_b | grep -c '^    rm -f "\$WORK/cfull.pace"$')$(body_of full_writer_start | grep -c '\[ ! -e "\$WORK/cfull.pace" \] || sleep "\$FULL_PACE_S"')" 11
is "the course: the start's status, the poll, A, B, the writer's end, the kicks ended, the next sync, zpool status, export, import, digests, the agent" \
    "$(order_of full_course '^    (full_status s0|full_poll_start|if ! full_phase_a|if ! full_phase_b|full_writer_end|full_kicks_wait|full_sync_bg final|lim 60 zpool status|export_pool|import_pool|full_digests|\[ "\$1" != complete \] \|\| full_agents|full_status end)')" \
    "full_status full_poll_start if full_writer_end full_kicks_wait full_sync_bg lim export_pool import_pool full_digests lim [ full_status export_pool "
is "the tries of phase B end at the one with the ENOSPC line" "$(body_of full_course | grep -c 'tries.txt" \] || break')" 1
is "the fill takes every byte: the kick's own source and digest, fallocate, the kick at once with its handle kept, then direct writes" \
    "$(order_of full_fill '^    (local free s src=\$WORK/cfull-kick-\$1.tmp|printf|\[ "\$free"|full_kick "\$1" "\$src" &|FULL_KICKS="\$FULL_KICKS \$!"|"\$DD")')" 'local printf [ full_kick FULL_KICKS="$FULL_KICKS "$DD" '
is "phase B's tries are read from the fill mark's own offset" \
    "$(body_of full_phase_b | grep -A2 '^    full_mark "b\$k-fill"$' | grep -c '^    off=\$(tail -n 1 "\$CDIR/phases.tsv" | cut -f3)$')$(body_of full_phase_b | grep -c 'stat -c %s')" 10
is "the writer's pace is slower than the reserve a second (8 MiB/s against 48 MiB)" \
    "$( (load; awk -v p="$FULL_PACE_S" -v m="$FULL_FILE_MB" -v d="$FULL_D" 'BEGIN { print (m / p < 3 * d / 1048576) }') )" 1

# Wiring.
is "cut-record.sh knows the three by name, with the uploads" \
    "$(grep -c '^FULL_NAMED="cfull cfullb cfullu"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$FULL_NAMED[ \"]' "$CUT")" 11
is "cut-record.sh sources the courses" "$(grep -c '^\. "\$HERE/cache-full-record.sh"$' "$CUT")" 1
is "record() sets them up before begin; cleanup takes the file system down last, after the detach" \
    "$(grep -c '^        cfull|cfullb|cfullu) full_pre "\$1" ;;$' "$CUT")$(sed -n '/^cleanup() {$/,/^}$/p' "$CUT" | grep -nE 'detach --dir|AFTER_DETACH" \] \|\||exit "\$rc"' | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' ')$(grep -c 'AFTER_END' "$CUT" "$SCRIPT" | awk -F: '{ s += $2 } END { print s }')" \
    '1lim [ exit 0'
is "the course's hooks are set before the file system is made, the step after the detach its taking down" \
    "$(order_of full_pre '^    (AT_CLEANUP=full_cleanup|AFTER_DETACH=full_fs_down|full_fs_up|zfs_tune)')" \
    "AT_CLEANUP=full_cleanup AFTER_DETACH=full_fs_down full_fs_up zfs_tune "

# A mount that fails after the loop device is made: the cleanup still
# takes the loop device and its file down.
mkdir -p "$T/p/bin"
# The fake loop device: attached at --find, listed by -j while attached,
# detached by -d.
cat > "$T/p/bin/losetup" <<EOF
#!/bin/sh
echo "\$*" >> $T/p/calls
case "\$1" in
    --find) touch $T/p/attached; echo /dev/loop9 ;;
    -n) [ ! -e $T/p/attached ] || echo /dev/loop9 ;;
    -d) rm -f $T/p/attached ;;
esac
EOF
printf '#!/bin/sh\nexit 0\n' > "$T/p/bin/mkfs.ext4"
printf '#!/bin/sh\nexit 32\n' > "$T/p/bin/mount"
printf '#!/bin/sh\nexit 1\n' > "$T/p/bin/mountpoint"
chmod +x "$T/p/bin/"*
(
    load; PATH=$T/p/bin:$PATH; FULL_IMG=$T/p/fs.img; FULL_MNT=$T/p/mnt
    zfs_tune() { :; }
    rig_error() { echo "$*" > "$T/p/error"; [ -z "$AFTER_DETACH" ] || "$AFTER_DETACH"; exit 2; }
    full_pre cfull
) > /dev/null
is "a mount that fails: the rig's error, the loop device detached and its file removed" \
    "$(grep -c 'mounting /dev/loop9' "$T/p/error")|$([ -e "$T/p/fs.img" ] && echo left || echo gone)|$(grep -c -- '^-d /dev/loop9$' "$T/p/calls")|$([ -e "$T/p/attached" ] && echo attached || echo detached)" \
    "1|gone|1|detached"
is "cache_check.py hands them to their check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c; print(c.FULL_COURSES)' "$HERE")" \
    "('cfull', 'cfullb', 'cfullu')"
is "the workflow runs both tests" \
    "$(grep -c 'python3 tests/kernel/test_cache_full_check.py -v' "$WF")$(grep -c 'bash tests/kernel/test_cache_full_record.sh' "$WF")" 11
is "the workflow builds the agent from the daemon's source and hands it to the courses" \
    "$(grep -c 'cargo build --release --locked -p skyzfs-agent-cli' "$WF")$(grep -c 'CUT_AGENT="\$SKYZFS_AGENT"' "$WF")" 21
# The three run on every pull request and dispatch with no recordings
# (M3.8 step 4, #248): each is a word of the run step's default list,
# and the input's description names that list.
in_default() { # WORKFLOW -> one 1 or 0 per course, then the description's
    local list c
    list=$(sed -n 's/^ *read -r -a recs <<< "\${RECORDINGS:-\(.*\)}"$/\1/p' "$1")
    for c in cfull cfullb cfullu; do
        case " $list " in *" $c "*) printf 1 ;; *) printf 0 ;; esac
    done
    # Courses run by name only may follow (ckevict).
    grep -cE "description: \"courses separated by spaces: $list\. Empty: the thirteen(\. By name: [a-z -]+)?\"" "$1"
}
is "the workflow's default list has cfull, cfullb and cfullu, and its description says so" "$(in_default "$WF")" 1111
# Planted: a workflow whose default list lost one of them (each in turn),
# and one whose description still calls them by name only.
for c in cfull cfullb cfullu; do
    sed "/^ *read -r -a recs <<< /s/ $c\([ }]\)/\1/" "$WF" > "$T/wf-$c.yml"
    is "planted: $c dropped from the default list is caught" \
        "$([ "$(in_default "$T/wf-$c.yml")" != 1111 ] && echo caught || echo missed)" caught
done
sed 's/cunder cfull cfullb cfullu\. Empty/cunder, and by name cfull cfullb cfullu. Empty/' "$WF" > "$T/wf-desc.yml"
is "planted: a description that still names them by name only is caught" \
    "$([ "$(in_default "$T/wf-desc.yml")" != 1111 ] && echo caught || echo missed)" caught

# The description names every course of the cache rig: every list that
# cut-record.sh's KNOWN takes with the uploads, but the other rigs' (the
# sweep rig's SWEEP_NAMED among them: the cache rigs never sweep, plan
# docs/skyzfs-sweep-courses-plan.md §1).
cache_courses() { # CUT -> the cache rig's courses, one per line
    local vars v
    vars=$(sed -n 's/^\[ "\$UPLOAD" != 1 \] || { ALL=.*; KNOWN="\$ALL \(.*\)"; }$/\1/p' "$1" | tr -d '$')
    for v in $vars; do
        case $v in UPLOAD_NAMED|PUBLISH_NAMED|AGENT_NAMED|RESTORE_NAMED|BOUND_NAMED|BUSY_NAMED|SWEEP_NAMED) continue ;; esac
        sed -n "s/^$v=\"\(.*\)\"\$/\1/p" "$1"
    done | tr ' ' '\n' | sed '/^$/d'
}
unnamed() { # WORKFLOW CUT -> the cache rig's courses its description does not name
    local desc c
    desc=" $(sed -n 's/^ *description: "courses separated by spaces: \(.*\)"$/\1/p' "$1" | tr -d '.:') "
    for c in $(cache_courses "$2"); do
        case $desc in *" $c "*) ;; *) printf '%s ' "$c" ;; esac
    done
}
is "the cache rig's courses: every list of them read" "$(cache_courses "$CUT" | wc -l)" 41
is "the description names every course of the cache rig" "$(unnamed "$WF" "$CUT")" ""
is "no sweep course is a cache course" \
    "$(sed -n 's/^SWEEP_NAMED="\(.*\)"$/\1/p' "$CUT" | tr ' ' '\n' | grep -cxF -f <(cache_courses "$CUT"))" 0
# Planted: a sweep course put into a cache rig's list is caught, by the
# count and by the description.
sed 's/^CACHE_NAMED="\(.*\)"$/CACHE_NAMED="\1 srestart"/' "$CUT" > "$T/cut-sweep.sh"
is "planted: srestart in CACHE_NAMED is counted" "$(cache_courses "$T/cut-sweep.sh" | wc -l)" 42
is "planted: srestart in CACHE_NAMED is not named by the description" "$(unnamed "$WF" "$T/cut-sweep.sh")" "srestart "
is "planted: srestart in CACHE_NAMED is caught as a sweep course" \
    "$(sed -n 's/^SWEEP_NAMED="\(.*\)"$/\1/p' "$T/cut-sweep.sh" | tr ' ' '\n' | grep -cxF -f <(cache_courses "$T/cut-sweep.sh"))" 1
for c in kkeep-blocks chold cfloornf chtagsc chydu chydh; do
    sed "/description: \"courses separated by spaces/s/ $c\([ \".]\)/\1/" "$WF" > "$T/wf-no-$c.yml"
    is "planted: $c dropped from the description is caught" "$(unnamed "$T/wf-no-$c.yml" "$CUT")" "$c "
done
sed 's/^CHYDB_NAMED=.*/&\nCNEW_NAMED="cnew"/; s/\$CHYDB_NAMED /$CHYDB_NAMED $CNEW_NAMED /' "$CUT" > "$T/cut-new.sh"
is "planted: a new list of courses that the description does not name is caught" "$(unnamed "$WF" "$T/cut-new.sh")" "cnew "

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
