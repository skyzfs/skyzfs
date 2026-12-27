#!/bin/bash
# Tests of the efficiency harness's recording (eff-record.sh): its
# argument checks, the disk rule (plan §2, Q-9), and its wiring into the
# workflow. No kernel, no root.
# Run: bash tests/kernel/test_eff_record.sh
# shellcheck disable=SC2016
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/eff-record.sh
WF=$HERE/../../.github/workflows/skyzfs-eff-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
rc_of() { local rc=0; env "$@" bash "$SCRIPT" --check "$T/out" > /dev/null 2>&1 || rc=$?; echo "$rc"; }
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
G=$((1 << 30)); M=$((1 << 20))
# zfs_dirty_data_max for the disk rule: 3 x it is 5028000003, not a whole
# number of 4 MiB regions; the daemon's floor() rounds it up to 5028970496
# (1199 regions, ubuntu-26.04's reserve in the runs).
export EFF_TEST_DIRTY_MAX=1676000001
R=5028970496

# The disk rule (docs/skyzfs-m4-t0c-plan.md §2): vol + 8 x vol + (vol +
# 256 MiB) + R + 4 GiB.
is "need at 4 GiB and 2x: 4 + 32 + 4.25 GiB + R + 4" "$(bash "$SCRIPT" --need 4 2)" $((44 * G + 256 * M + R))
is "need at 1 GiB and 2x" "$(bash "$SCRIPT" --need 1 2)" $((14 * G + 256 * M + R))
is "need: R rounded up to whole 4 MiB regions" "$(( ($(bash "$SCRIPT" --need 4 2) - 44 * G - 256 * M) % (4 * M) ))" 0
rc=0; bash "$SCRIPT" --need 4 3 > /dev/null 2>&1 || rc=$?
is "need: an aging multiple other than 2 is refused" "$rc" 2
need4=$(bash "$SCRIPT" --need 4 2)
need2=$(bash "$SCRIPT" --need 2 2)
is "fits: exactly the need of 4 GiB" "$(bash "$SCRIPT" --fits "$need4")" 4
is "fits: one byte under it drops to 2" "$(bash "$SCRIPT" --fits $((need4 - 1)))" 2
is "fits: under the need of 2 GiB drops to 1" "$(bash "$SCRIPT" --fits $((need2 - 1)))" 1
is "fits: under the need of 1 GiB is 0" "$(bash "$SCRIPT" --fits 1000)" 0

# The disk check refuses below the need with 2, and takes it at the need.
is "check: at the need" "$(rc_of EFF_WORK="$T/w" EFF_TEST_AVAIL="$need4")" 0
is "check: a byte under the need is the rig's error" "$(rc_of EFF_WORK="$T/w" EFF_TEST_AVAIL=$((need4 - 1)))" 2
# The paths under WORK are set in the script's own shell (a pipeline's
# subshell left them unset in the first run on a runner).
# WORK is a new directory of the run's own under EFF_WORK: what was there
# stays (the review of #303: a caller's directory was deleted as root).
mkdir -p "$T/w/earlier-run"; echo keep > "$T/w/earlier-run/sentinel"
vol=$(EFF_WORK="$T/w" EFF_TEST_AVAIL="$need4" bash "$SCRIPT" --check "$T/out" 2> /dev/null | sed -n 's/^vol //p')
case "$vol" in "$T"/w/skz-eff.*/vol) ok=yes ;; *) ok="$vol" ;; esac
is "check: the volume's path under a new WORK in EFF_WORK" "$ok" yes
is "check: the new WORK is empty" "$(find "${vol%/vol}" -mindepth 1 | wc -l)" 0
is "check: what was in EFF_WORK stays" "$(cat "$T/w/earlier-run/sentinel")" keep
is "check: the disk lines kept" "$(grep -c -e "^disk_base $T/w " -e "^work ${vol%/vol}\$" "$T/out/disk.txt")" 2
is "check: the disk lines name the reserve" "$(grep -c " reserve $R\$" "$T/out/disk.txt")" 1
is "no rm -rf of a work directory" "$(grep -cE 'rm -rf "\$\{?(WORK|BASE)' "$SCRIPT")" 0

# The orphan lookup takes every commit object PUT ok in the run, before
# the window's opening too (the review of #303).
eval "$(sed -n '/^commit_puts() {/p' "$SCRIPT")"
printf '%s\n' "1	5	6	PUT	skynbd/v1/V/commit/aa11	500	500	600	200	ok	-	-" \
    "2	7	8	PUT	skynbd/v1/V/commit/bb22	500	250	300	-	aborted	-	-" \
    "3	9	9	PUT	skynbd/v1/V/seg/S1	5	5	5	200	ok	-	-" \
    "4	10	11	PUT	skynbd/v1/V/commit/cc33	500	500	600	200	ok	-	-" \
    "5	12	13	GET	skynbd/v1/V/commit/dd44	0	0	0	200	ok	-	-" \
    "total	4	0	0	0" > "$T/put-log.tsv"
is "commit_puts: every ok commit PUT, none other" "$(commit_puts "$T/put-log.tsv" | tr '\n' ' ')" "aa11 cc33 "
is "check: 2 GiB at its need" "$(rc_of EFF_WORK="$T/w" EFF_VOL_GIB=2 EFF_TEST_AVAIL="$need2")" 0
is "check: aging multiple 3 is the rig's error" "$(rc_of EFF_WORK="$T/w" EFF_AGING_MULT=3 EFF_TEST_AVAIL=$((need4 * 2)))" 2
probe=$(env -u EFF_TEST_DIRTY_MAX bash "$SCRIPT" --probe 2> /dev/null | grep -c '^fits_vol_gib [0-9]')
is "probe: a size with no zfs module (the reserve estimated)" "$probe" 1

# The store's room at a poll (docs/skyzfs-m4-t0c-plan.md §2), at vol 4:
# C = 32 GiB, W = 2 GiB + 64 MiB (C - W = 29.94 GiB), RB = 4.25 GiB.
store_of() { # PHASE BUCKET FREE [N507 [RESERVE [PENDING [HI]]]] -> "STATUS STATE CAUSE"
    local d=$T/st rc=0
    rm -rf "$d"; mkdir -p "$d"
    printf '1\t1\t2\tPUT\tskynbd/v1/V/seg/A\t%s\t%s\t0\t200\tok\t-\t-\n' "$2" "$2" > "$d/put-log.tsv"
    for _ in $(seq 1 "${4:-0}"); do printf '2\t3\t4\tPUT\tskynbd/v1/V/seg/B\t9\t9\t0\t507\trefused\t-\t-\n' >> "$d/put-log.tsv"; done
    printf 'cuts 3\ncache_reserve %s\ncache_fs_free %s\n' "${5:-$R}" "$3" > "$d/status"
    EFF_TEST_STATUS=$d/status EFF_TEST_PENDING=${6:-0} EFF_TEST_HI=${7:-0} bash "$SCRIPT" --store "$1" "$d" > /dev/null 2>&1 || rc=$?
    echo "$rc $(sed -n 's/^state\t//p; s/^cause\t//p' "$d/store.txt" 2>/dev/null | paste -sd ' ')"
}
F=$((80 * G))
is "store: room in the window" "$(store_of window $((20 * G)) $F)" "0 room none"
# The seed is not held back before cK (a plant that reserves it trips here).
is "store: 25 GiB before cK is room" "$(store_of window $((25 * G)) $F)" "0 room none"
is "store: past C - W before cK is full (cap)" "$(store_of window $((30 * G)) $F)" "1 full cap"
is "store: past C - W during the catch-up is full (cap)" "$(store_of catchup $((30 * G)) $F)" "1 full cap"
is "store: within C after cK is room" "$(store_of after_ck $((30 * G)) $F)" "0 room none"
is "store: past C after cK is full (cap)" "$(store_of after_ck $((32 * G + 1)) $F)" "1 full cap"
is "store: the seed's allowance counted before the seed" "$(store_of after_ck $((27 * G)) $F 0 "$R" $((6 * G)))" "1 full cap"
# The floor at a bucket of 20 GiB: R + 4.25 GiB + 12 GiB + 4 GiB.
floor=$((R + 4 * G + 256 * M + 12 * G + 4 * G))
is "store: at the floor is room" "$(store_of window $((20 * G)) "$floor")" "0 room none"
is "store: under the floor is full (floor)" "$(store_of window $((20 * G)) $((floor - 1)))" "1 full floor"
is "store: a 507 before cK is full" "$(store_of window $((20 * G)) $F 1)" "1 full 507"
is "store: a 507 after cK leaves room (ratio_seed says it)" "$(store_of after_ck $((20 * G)) $F 1)" "0 room none"
# Once cK has swapped (the review of #310): the 507s (seq 2) count only up to its swap.
is "store: a 507 after cK's swap leaves the window measured" "$(store_of window $((20 * G)) $F 1 "$R" 0 1)" "0 room none"
is "store: a 507 at cK's swap is full" "$(store_of window $((20 * G)) $F 1 "$R" 0 2)" "1 full 507"
# cK's swap: the first ok refs PUT whose head names it (a stub decode-refs
# prints each body as it is).
eval "$(sed -n '/^swap_seq() {/,/^}/p' "$SCRIPT")"
sw=$T/sw; mkdir -p "$sw/refs-bodies"
printf '#!/bin/sh\ncat "$3"\n' > "$sw/decode"; chmod +x "$sw/decode"
for x in "3 ok aa" "5 refused ck" "6 ok ck" "7 ok ck"; do
    read -r q o h <<< "$x"
    printf '%s\t1\t2\tPUT\tskynbd/v1/V/refs\t9\t9\t0\t200\t%s\t-\t-\n' "$q" "$o" >> "$sw/put-log.tsv"
    printf 'ref\thead\t%s\t1\nref\tsnap/t\tck\t1\n' "$h" > "$sw/refs-bodies/$q.bin"
done
printf '4\t1\t2\tPUT\tskynbd/v1/V/seg/ck\t9\t9\t0\t200\tok\t-\t-\n' >> "$sw/put-log.tsv"
is "swap_seq: the first ok refs PUT whose head is cK" "$(OUT=$sw NODEB=$sw/decode REFS_KEY=skynbd/v1/V/refs swap_seq ck)" 6
is "swap_seq: none names it" "$(OUT=$sw NODEB=$sw/decode REFS_KEY=skynbd/v1/V/refs swap_seq zz || echo none)" none
is "store: cache_reserve 0 is the rig's error" "$(store_of window $((20 * G)) $F 0 0 | cut -d' ' -f1)" 2
is "store: a cache_reserve other than R is the rig's error" \
    "$(store_of window $((20 * G)) $F 0 $((R + 4 * M)) | cut -d' ' -f1)" 2
store_of window $((20 * G)) $F 2 > /dev/null
is "store: store.txt has every key the judge reads" \
    "$(cut -f1 "$T/st/store.txt" | paste -sd ' ')" "state phase cause fs_free reserve floor bucket cap limit n507 put_lines proxy_notes"

# The arguments: each out of its range is a usage error, 64.
for bad in EFF_K=0 EFF_K=x EFF_RATE_MIB=0 EFF_SNAP_S=-1 EFF_VOL_GIB=3 EFF_VOL_GIB=128 EFF_AUTOTRIM=yes \
    EFF_VERIFY_ALL=2 EFF_SEED=a EFF_AGING_MULT=0 EFF_AGING_MAX_S=0 EFF_SEED_PHASE=x; do
    is "argument $bad" "$(rc_of "$bad" EFF_WORK="$T/w" EFF_TEST_AVAIL="$need4")" 64
done
rc=0; bash "$SCRIPT" > /dev/null 2>&1 || rc=$?
is "no argument" "$rc" 64
rc=0; bash "$SCRIPT" "$T/out" > /dev/null 2>&1 || rc=$?
[ "$(id -u)" = 0 ] || is "a recording needs root" "$rc" 64

# node B's log is never piped into a reader that stops early: under
# pipefail the writer's broken pipe ends the script with no word.
is "node B's log is not piped" "$(grep -cE 'nodeb log[^>]*\|' "$SCRIPT")" 0

# MinIO's keys are in the environment before node B's first call at the
# script's top level (node B refuses to start without them).
first_call=$(grep -nE '^(nodeb |[A-Z_]+=\$\((nodeb|head_commit|above_of))' "$SCRIPT" | head -n 1 | cut -d: -f1)
keys_at=$(grep -n '^export AWS_ACCESS_KEY_ID=' "$SCRIPT" | head -n 1 | cut -d: -f1)
is "the keys exported before node B's first call" "$([ -n "$keys_at" ] && [ "$keys_at" -lt "$first_call" ] && echo yes)" yes

# The PUT log, which the workflow keeps compressed only, is compressed by
# the exit trap too, so a run that ends with the rig's error keeps it.
is "the exit trap compresses the PUT log" \
    "$(sed -n '/^cleanup() {/,/^}/p' "$SCRIPT" | grep -c 'for f in put-log.tsv churn-aging.tsv; do .*gzip -kf')" 1
is "the workflow leaves the plain PUT log out" "$(grep -c '!eff-out/put-log.tsv' "$WF")" 1

# The window opens after the catch-up (the review of #303): the pool's
# last committed group, and the catch-up's commits.
eval "$(sed -n '/^pool_txg() {/p; /^backlog_of() {/p' "$SCRIPT")"
printf '%s\n' "15 0 0 0 0 0 0 0 0 0 0 0" "txg      birth            state ndirty nread" \
    "410 100 C 5 0" "411 200 C 7 0" "412 300 S 0 0" "413 400 O 0 0" > "$T/txgs"
is "pool_txg: the last committed group" "$(pool_txg "$T/txgs")" 411
printf 'commit\t%s\t%s\t%s\t1\n' e d 415 d c 413 c b 411 b a 405 a none 41 > "$T/log"
is "backlog_of: above the aging's head, up to the first past its group" \
    "$(backlog_of "$T/log" a 411 | tr '\n' ' ')" "b c d "
is "backlog_of: up to the first past the group, not beyond" \
    "$(backlog_of "$T/log" a 405 | tr '\n' ' ')" "b c "
is "backlog_of: the aging's head is head" "$(backlog_of "$T/log" e 411 | wc -l)" 0
rc=0; backlog_of "$T/log" zz 411 > /dev/null || rc=$?
is "backlog_of: an aging head not on the chain" "$rc" 1
is "the opening waits for head's group past the aging's" \
    "$(grep -c '\[ "\$hg" -gt "\$AGED_GROUP" \]' "$SCRIPT")" 1
# The catch-up bound (the lead's ruling on #303): recorded and judged as
# NOT MEASURED, not ended as the rig's error.
is "the catch-up bound is recorded as bound_hit" "$(grep -c '^    catchup_txt bound_hit$' "$SCRIPT")" 1
# The catch-up wait is bounded by the clock (the review of 9648319a): a
# head read past G by a poll that began after the limit is the bound, not
# an opening recorded past the limit (which pin_catchup FAILs). Here the
# limit is 4 s, each poll takes 2 s and the second poll sees head past G.
loop=$(sed -n '/^t_wait=\$SECONDS$/,/^done$/p; /^catchup_txt() {/,/^}/p' "$SCRIPT")
# shellcheck disable=SC2034,SC2329,SC2030,SC2031 # read by the loop that eval runs
ct_of() (
    AGED_GROUP=10 CATCHUP_LIMIT_S=4 WORK=$T/ct OUT=$T/ct C0="" n=0
    mkdir -p "$OUT" && : > "$OUT/put-log.tsv"
    log_now() { sleep 2; n=$((n + 1)); printf 'x\tc%s\tp\t%s\n' "$n" $((n > 1 ? 11 : 9)) > "$WORK/log-now.tsv"; }
    store_check() { return 0; }
    eval "$loop"
    catchup_txt "$([ -n "$C0" ] && echo opened || echo bound_hit)"
    sed -n 's/^state\t//p; s/^seconds\t//p' "$OUT/catchup.txt" | paste -sd ' '
)
read -r ct_state ct_s <<< "$(ct_of)"
if [ "$ct_state" = bound_hit ]; then ct=$([ "$ct_s" -ge 4 ] && echo ok || echo "bound at $ct_s s")
else ct=$([ "$ct_s" -lt 4 ] && echo ok || echo "$ct_state at $ct_s s, past the limit"); fi
is "the catch-up wait: an opening within the limit, a bound at or past it" "$ct" ok
is "the bound stops and runs the judge" "$(sed -n '/^    catchup_txt bound_hit$/,/^fi$/p' "$SCRIPT" | grep -c '^    stop_and_judge ')" 1
is "stop_and_judge runs the judge" "$(sed -n '/^stop_and_judge() {/,/^}/p' "$SCRIPT" | grep -c 'eff_check.py" judge')" 1
is "the bound's cause is read before the load stops" \
    "$(sed -n '/^    catchup_txt bound_hit$/,/^    stop_and_judge /p' "$SCRIPT" | grep -c 'eff_check.py" bound "\$OUT"')" 1
is "a full store's cause is read before the load stops" \
    "$(sed -n '/^store_full() {/,/^}/p' "$SCRIPT" | sed -n '/eff_check.py" store "\$OUT"/,/stop_and_judge/p' | grep -c stop_and_judge)" 1
# The refs bodies, decoded when a full store is read: a refs PUT refused 412
# is told by its body (eff_check.refused_races).
is "a full store's refs bodies are decoded before its cause is read" \
    "$(sed -n '/^store_full() {/,/^}/p' "$SCRIPT" | grep -oE '^    decode_bodies$|eff_check.py" store' | tr -d ' ' | tr '\n' ' ')" \
    'decode_bodies eff_check.py"store '
eval "$(sed -n '/^decode_bodies() {/,/^}/p' "$SCRIPT")"
db=$T/decode; mkdir -p "$db/refs-bodies" "$db/refs-decoded"
echo one > "$db/refs-bodies/11.bin"; echo bad > "$db/refs-bodies/13.bin"; : > "$db/refs-bodies/13.incomplete"
printf '#!/bin/sh\n[ "$1 $2 $4" = "decode-refs --file --plain" ] || exit 9\ncat "$3"\n! grep -q bad "$3" || exit 4\n' > "$db/nodeb"
chmod +x "$db/nodeb"
(set -euo pipefail; OUT=$db NODEB=$db/nodeb decode_bodies); is "decode_bodies: a body it cannot decode is no error" "$?" 0
is "decode_bodies: each body, its lines and its status" \
    "$(cd "$db/refs-decoded" && grep . -- * | tr '\n' ' ')" "11.rc:0 11.tsv:one 13.rc:4 13.tsv:bad "
rm -rf "$db/refs-bodies"
(set -euo pipefail; OUT=$db NODEB=false decode_bodies); is "decode_bodies: no body kept" "$?" 0
is "a full store in the catch-up is recorded" "$(sed -n '/^store_full() {/,/^}/p' "$SCRIPT" | grep -c 'catchup_txt store_full')" 1
is "the catch-up wait checks the store at every poll" \
    "$(sed -n '/^t_wait=\$SECONDS$/,/^done$/p' "$SCRIPT" | grep -c '^    store_check catchup || store_full catchup$')" 1
is "the window wait checks the store at every poll" \
    "$(sed -n '/^B=\$(tail -n 1/,/^done$/p' "$SCRIPT" | grep -c '^    store_check window || store_full window$')" 1
is "the store is checked once more when cK has swapped, its 507s up to the swap" \
    "$(grep -c '^store_check window 0 "\$CK_SWAP" || store_full window$' "$SCRIPT")" 1
is "the seed's wait checks the store" "$(grep -c 'if ! store_check after_ck; then' "$SCRIPT")" 1
is "the seed is given up when it would pass the cap" "$(grep -c 'store_check after_ck "\$SEED_ALLOW"' "$SCRIPT")" 1
is "the tail is read back" "$(grep -c '^one_commit "\${CS\[0\]}" plain$' "$SCRIPT")" 1

# The window (docs/skyzfs-m4-t0c-plan.md §1): c0 is T, B's child, and
# the window is the K commits above it; the wait is bounded by the clock
# (the 900-poll count it had before).
is "window: the wait's limit is 1800 s" "$(grep -c '^WINDOW_LIMIT_S=1800$' "$SCRIPT")" 1
wloop=$(sed -n '/^B=\$(tail -n 1/,/^done$/p' "$SCRIPT" | grep -v '^WINDOW_LIMIT_S=1800$')
# shellcheck disable=SC2034,SC2329,SC2030,SC2031 # read by the loop that eval runs
win_of() ( # LIMIT LOGS...: each poll's log (head first), then "C0 ABOVE c0.txt ELAPSED"
    WORK=$T/win OUT=$T/win K=2 WINDOW_LIMIT_S=$1 n=0; shift
    rm -rf "$WORK"; mkdir -p "$WORK"; printf 'a\nb\n' > "$WORK/backlog.list"
    logs=("$@")
    # A loop with no clock would never end: the 20th poll ends the fixture.
    log_now() { [ "$n" -lt 20 ] || { echo "none none none no-clock"; exit 0; }
        local i=$((n < ${#logs[@]} ? n : ${#logs[@]} - 1)); printf '%b' "${logs[$i]}" > "$WORK/log-now.tsv"; n=$((n + 1)); }
    store_check() { return 0; }
    status() { :; }
    sleep() { command sleep 1; }
    t0=$SECONDS
    eval "$wloop"
    echo "${C0:-none} ${above:-none} $(cat "$OUT/c0.txt" 2>/dev/null || echo none) $((SECONDS - t0))"
)
l1='commit\tb\ta\t100\t1\n'
l2='commit\tt\tb\t101\t1\ncommit\tb\ta\t100\t1\n'
l3='commit\td\tc\t103\t1\ncommit\tc\tt\t102\t1\ncommit\tt\tb\t101\t1\ncommit\tb\ta\t100\t1\n'
read -r w_c0 w_above w_file _ <<< "$(win_of 60 "$l1" "$l2" "$l3")"
is "window: c0 is B's child, the tail" "$w_c0" t
is "window: K commits above the tail" "$w_above" 2
is "window: c0.txt names the tail" "$w_file" t
read -r w_c0 w_above _ w_s <<< "$(win_of 3 "$l1" "$l2")"
is "window: the wait ends by the clock" "$([ "$w_above" = 0 ] && [ "$w_s" -ge 3 ] && [ "$w_s" -le 6 ] && echo ok || echo "above $w_above after $w_s s")" ok
# cK, read once the wait ends: K commits above the tail on head's chain.
# shellcheck disable=SC2034 # read by the line that eval runs
ck_of() ( K=$1 above=$2 WORK=$T/ck; mkdir -p "$WORK"; printf '%b' "$3" > "$WORK/log-now.tsv"
    eval "$(grep '^CK=' "$SCRIPT")"; echo "$CK" )
is "cK is K commits above the tail" "$(ck_of 2 2 "$l3")" d
is "cK of a window with one more commit" "$(ck_of 1 2 "$l3")" c
is "the exit trap waits on nothing without a bound" \
    "$(sed -n '/^cleanup() {/,/^}/p' "$SCRIPT" | grep -cE '(^|[^_])wait "')" 0
is "the bound is not the rig's error" "$(grep -c "rig_error \"head's group did not pass" "$SCRIPT")" 0
is "an opened window is recorded" "$(grep -c '^catchup_txt opened$' "$SCRIPT")" 1
is "the backlog's commits are mapped" "$(grep -c 'for h in "\${BL\[@\]}"; do one_commit "\$h" map; done' "$SCRIPT")" 1

# The workflow's wiring: the probe, the inputs passed on, the artifact.
is "workflow: the probe runs --probe" "$(grep -c 'bash tests/kernel/eff-record.sh --probe' "$WF")" 1
for v in EFF_K EFF_RATE_MIB EFF_SNAP_S EFF_VOL_GIB EFF_AUTOTRIM EFF_VERIFY_ALL EFF_SKYZFSD EFF_NODEB; do
    is "workflow passes $v" "$(grep -c "$v=" "$WF")" 1
done
is "workflow: artifacts named eff-rig-IMAGE-autotrim-ARM" \
    "$(grep -c 'name: eff-rig-${{ matrix.image }}-autotrim-${{ matrix.autotrim }}' "$WF")" 1
is "workflow: the package mirrors' fallback after checkout" "$(grep -c 'bash tests/lib/apt-fallback.sh' "$WF")" 2
[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
