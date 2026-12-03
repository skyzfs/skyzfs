#!/bin/bash
# Tests of the restore rig's course (restore-record.sh): the order of its
# steps, on which its premise rests, and its wiring into cut-record.sh
# and the workflow. No kernel.
# Run: bash tests/kernel/test_restore_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/restore-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-restore-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/^if ! //; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

# The cut that publishes T is later than T: the store frozen and a group
# synced before the agent asks (the uploader held on a cut from before
# T), node A's facts read at T before any change, the changes and the
# newer snapshot before the thaw, and node B's row after the publish.
is "rlater: freeze, a synced group, the publish asked, facts at T, the changes, a cut past the hold, thaw, the publish's end, node B's row, export" \
    "$(order_of rec_rlater '^    (freeze|z 60 zpool sync|abg publish|wait_point|restore_facts|restore_after|nudge_until|thaw|await_agent|if ! snaprow|export_pool)')" \
    "z freeze z abg wait_point restore_facts restore_after nudge_until thaw await_agent snaprow export_pool "
is "rlater: the agent's publish is traced (wait_point and case_name read the trace)" \
    "$(sed -n '/^rec_rlater() {$/,/^}$/p' "$SCRIPT" | grep -c -- '--trace-points "\$CDIR/trace.tsv"')" 1
is "restore_after: the newer snapshot is held with the agent's tag and synced, and its group recorded after" \
    "$(order_of restore_after '^    (z 60 zfs snapshot|z 60 zfs hold|z 60 zpool sync|printf)')" \
    "z z z printf "
is "restore_after: later.tsv holds the last group committed after the hold's sync (the premise's bound)" \
    "$(body_of restore_after | grep -c '"\$(committed | tail -n 1)" > "\$CDIR/later.tsv"')" 1
is "restore_facts records T's createtxg and node A's log devices" \
    "$(body_of restore_facts | grep -cE 'createtxg "\$POOL@\$t" > "\$CDIR/t-txg.txt"|zpool status -g "\$POOL" > "\$CDIR/t-status.txt"')" 2
is "rlater: the pool has a local log device, the product's layout" \
    "$(body_of rec_rlater | grep -c '"\$POOL" "\$DEV" log "\$SLOOP"$')" 1
is "rlater: the log device is let go after the export" \
    "$(order_of rec_rlater '^    (export_pool|losetup -d)')" "export_pool losetup "
is "rlater: a failed publish and a missing snap/T go to verdicts.tsv for the check, not out of the course" \
    "$(body_of rec_rlater | grep -cE 'verdict publish_(exit|ref) ')$(body_of rec_rlater | grep -c 'rig_error "the agent.s publish')" 20
is "rlater: the thaw waits for a cut at or past the hold's synced group (later.tsv's third field)" \
    "$(body_of rec_rlater | grep -cE 'synced=\$\(cut -f 3 "\$CDIR/later.tsv"\)$|nudge_until restore-cut.txt cut_group "\$synced" 60')" 2
is "rlater: no cut past the hold's group in 60 s is the rig's error, not a thaw on a cut too early" \
    "$(body_of rec_rlater | grep -cE '^        \|\| rig_error "no cut at or past group \$synced, ')" 1
is "restore_after: a quota set after T, which the restore cannot inherit away" \
    "$(body_of restore_after | grep -c '^    z 60 zfs set quota=1G "\$POOL/a/b"$')" 1
is "restore_after: the hold is the agent's tag" \
    "$(sed -n '/^restore_after() {$/,/^}$/p' "$SCRIPT" | grep -c 'zfs hold -r "\$HOLD_TAG"')" 1
is "restore_facts reads each file through .zfs/snapshot/T" \
    "$(sed -n '/^restore_facts() {$/,/^}$/p' "$SCRIPT" | grep -c '"\$mp/.zfs/snapshot/\$t"')" 1

# Wiring.
is "cut-record.sh knows rlater by name only, with the uploads" \
    "$(grep -c '^RESTORE_NAMED="rlater"$' "$CUT")" 1
is "cut-record.sh serves rlater as the agent courses" \
    "$(grep -cE '^ +aplain\|.*\|rlater\) SERVE_ARGS=\("\$\{AGENT_SERVE\[@\]\}"\) ;;$' "$CUT")" 1
is "cut-record.sh sources the course" \
    "$(grep -c '^\. "\$HERE/restore-record.sh"$' "$CUT")" 1
is "the workflow records rlater with restore_check.py as its check" \
    "$(grep -c 'CUT_CHECK="python3 -I \$PWD/tests/kernel/restore_check.py"' "$WF")" 1
is "the workflow names the course" \
    "$(grep -cE 'cut-record.sh "\$PWD/restore-out" /mnt/skz-cut rlater$' "$WF")" 1

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
