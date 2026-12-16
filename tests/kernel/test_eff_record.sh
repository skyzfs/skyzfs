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
G=$((1 << 30))

# The disk rule: vol x (0.7 + multiple) + 1 GiB, 2 x vol, 4 GiB.
is "need at 4 GiB and 2x is about 24 GiB" "$(bash "$SCRIPT" --need 4 2)" $((4 * G * 27 / 10 + G + 8 * G + 4 * G))
is "need at 1 GiB and 2x" "$(bash "$SCRIPT" --need 1 2)" $((G * 27 / 10 + G + 2 * G + 4 * G))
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
# shellcheck disable=SC2034,SC2329 # read by the loop that eval runs
ct_of() (
    AGED_GROUP=10 CATCHUP_LIMIT_S=4 WORK=$T/ct OUT=$T/ct C0="" n=0
    mkdir -p "$OUT" && : > "$OUT/put-log.tsv"
    log_now() { sleep 2; n=$((n + 1)); printf 'x\tc%s\tp\t%s\n' "$n" $((n > 1 ? 11 : 9)) > "$WORK/log-now.tsv"; }
    eval "$loop"
    catchup_txt "$([ -n "$C0" ] && echo opened || echo bound_hit)"
    sed -n 's/^state\t//p; s/^seconds\t//p' "$OUT/catchup.txt" | paste -sd ' '
)
read -r ct_state ct_s <<< "$(ct_of)"
if [ "$ct_state" = bound_hit ]; then ct=$([ "$ct_s" -ge 4 ] && echo ok || echo "bound at $ct_s s")
else ct=$([ "$ct_s" -lt 4 ] && echo ok || echo "$ct_state at $ct_s s, past the limit"); fi
is "the catch-up wait: an opening within the limit, a bound at or past it" "$ct" ok
is "the bound runs the judge" "$(sed -n '/^    catchup_txt bound_hit$/,/^fi$/p' "$SCRIPT" | grep -c 'eff_check.py" judge')" 1
is "the bound's cause is read before the load stops" \
    "$(sed -n '/^    catchup_txt bound_hit$/,/^    stop_load$/p' "$SCRIPT" | grep -c 'eff_check.py" bound "\$OUT"')" 1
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
