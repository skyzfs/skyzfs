#!/bin/bash
# Tests of the agent rig's bound course (bound-record.sh): the order of
# its steps, on which its premises rest, and its wiring into
# cut-record.sh, agent_check.py and the workflow. No kernel.
# Run: bash tests/kernel/test_bound_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2034,SC2030,SC2031,SC2317
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/bound-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-agent-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/^if ! //; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

# The first commit is the cut after the abandonment: the lease before the
# freeze, the freeze before the pool (so the seed is never committed), the
# publish asked before the writes (so the cut after the abandonment is
# past T), the writes before the thaw, the reads from the thaw on, then
# node B's row.
is "abound: lease, freeze, pool, T's files, publish asked, T's digests, writes, frozen status, thaw, reads, the publish's end, node B's row, export" \
    "$(order_of rec_abound '^    (bound_until_word|freeze|create_pool|rfiles|abg publish|wait_point|published|for k|ustatus b/status-frozen|thaw|bound_after_thaw|await_agent|if ! snaprow|export_pool)')" \
    "bound_until_word freeze create_pool rfiles abg wait_point published for ustatus thaw bound_after_thaw await_agent snaprow export_pool "
is "abound: the publish is traced (wait_point and case_name read the trace)" \
    "$(body_of rec_abound | grep -c -- '--trace-points "\$CDIR/trace.tsv"')" 1
is "abound: no lease in 60 s is the rig's error" \
    "$(body_of rec_abound | grep -cE '^    bound_until_word b/status-leased.txt lease held 60 \|\| rig_error ')" 1
is "abound: the writes stop at the first abandonment" \
    "$(body_of rec_abound | grep -cE '^        \[\[ \$v =~ \^\[0-9\]\+\$ \]\] && \[ "\$v" -ge 1 \] && break$')" 1
is "abound: each write is 32 MiB and synced, with the status after it" \
    "$(body_of rec_abound | grep -cE '^        (dd if=/dev/urandom of="\$MNT/b\$k" bs=1M count=32 status=none|z 60 zpool sync "\$POOL"|ustatus "b/status-write-\$k.txt")$')" 3
is "abound: a failed publish and a missing snap/T go to verdicts.tsv" \
    "$(body_of rec_abound | grep -cE 'verdict publish_(exit|ref) ')" 2
is "bound_after_thaw: it ends at the read that names T published" \
    "$(body_of bound_after_thaw | grep -c 'grep -qxF "publish_last \$1" "\$CDIR/status-poll.txt" && return 0')" 1
is "bound_after_thaw: a read the same as the one before is not written" \
    "$(body_of bound_after_thaw | grep -c '\[ "\$cur" = "\$prev" \] || printf')" 1

# aboundd: the base committed and read before the freeze; A and the kept
# files in one sync with the parameters raised, then put back; A removed
# and its frees made reusable before T is asked; the writes stop at the
# first abandonment after the base's count.
is "aboundd: lease, pool, base, filler, base committed, row, base image, row, freeze, tune, kept files, A, sync, untune, rm A, publish asked, T's digests, writes, frozen status, thaw, reads, the publish's end, node B's row, export" \
    "$(order_of rec_aboundd '^    (bound_until_word|bound_until_base|create_pool|rfiles|dd if=/dev/urandom of="\$MNT/(fill|A)"|nodeb (row|get)|freeze|zfs_tune zfs_txg_timeout|zfs_untune|rm "\$MNT/A"|abg publish|published|for k in \$\(seq|ustatus b/status-frozen|thaw|bound_after_thaw|await_agent|if ! snaprow|export_pool)')" \
    "bound_until_word create_pool rfiles dd bound_until_base nodeb nodeb nodeb freeze zfs_tune rfiles dd zfs_untune rm abg published for ustatus thaw bound_after_thaw await_agent snaprow export_pool "
is "aboundd: one sync between A and the untune" \
    "$(body_of rec_aboundd | sed -n '/^    dd if=\/dev\/urandom of="\$MNT\/A"/,/^    zfs_untune$/p' | grep -c 'zpool sync')" 1
# B7 of the second look at #201: the reservation's cap lowered for A's
# write only, and the dmu_tx kstat kept on each side of A's group.
is "aboundd: tune, open group, sync, open group, turn kept, dmu_tx before, kept files, A, sync, dmu_tx after, untune" \
    "$(body_of rec_aboundd | sed -n '/^    zfs_tune spa_asize_inflation 1$/,/^    zfs_untune$/p' \
        | grep -E '^    (zfs_tune|g[01]=\$\(open_txg "/proc/spl/kstat/zfs/\$POOL/txgs"\) \|\| rig_error |z (60|120) zpool sync "\$POOL"$|\[ "\$g1" -gt "\$g0" \] \|\| rig_error |echo "\$g0 \$g1" > "\$CDIR/txg-turn.txt"$|cat "\$DMU_TX" > "\$CDIR/dmu_tx-(before|after).txt" 2>&1 \|\| true$|rfiles|dd )' \
        | sed 's/^ *//; s/[ =].*//' | tr '\n' ' ')" \
    "zfs_tune g0 z g1 [ echo cat rfiles dd z cat "
is "aboundd: the three parameters are raised before the sync that turns the open group" \
    "$(body_of rec_aboundd | sed -n '/^    zfs_tune zfs_txg_timeout 600$/,/^    z 60 zpool sync /p' | grep -c '^    zfs_tune ')" 3
is "aboundd: each failure of the turn is the rig's error, and says which" \
    "$(body_of rec_aboundd | grep -oE '(no open group in the txgs kstat of \$POOL after (zfs_txg_timeout was raised|zpool sync)|zpool sync of \$POOL left group \$g0 open)' | tr '\n' '|')" \
    'no open group in the txgs kstat of $POOL after zfs_txg_timeout was raised|no open group in the txgs kstat of $POOL after zpool sync|zpool sync of $POOL left group $g0 open|'
is "aboundd: the kstat read is /proc/spl/kstat/zfs/dmu_tx" "$(grep -c '^DMU_TX=/proc/spl/kstat/zfs/dmu_tx$' "$SCRIPT")" 1
is "aboundd: the writes stop at the first abandonment after the base's" \
    "$(body_of rec_aboundd | grep -cE '^        \[\[ \$v =~ \^\[0-9\]\+\$ \]\] && \[ "\$v" -gt "\$a0" \] && break$')" 1
is "aboundd: fill.txt holds the available bytes, the filler and A, as the check reads it" \
    "$(body_of rec_aboundd | grep -cE '^    echo "\$avail \$fill \$BOUNDD_A_MB" > "\$CDIR/fill.txt"$')" 1
is "aboundd: the base's abandonments read from the base's status" \
    "$(body_of rec_aboundd | grep -cE '^    a0=\$\(skey b/status-base.txt cuts_abandoned\)$')" 1
is "aboundd: the base image is removed at the end" \
    "$(body_of rec_aboundd | grep -cE '^    RM_AT_END=\$WORK/aboundd-base.img$')" 1
is "aboundd: A's frees made reusable with three synced groups before T is asked" \
    "$(body_of rec_aboundd | sed -n '/^    rm "\$MNT\/A"$/,/^    abg publish/p' | grep -cE 'for k in 1 2 3; do|z 60 zpool sync')" 2

# open_txg, run against a made-up txgs kstat.
kstat_of() { # the open group: a txgs kstat with groups up to it
    printf '%s\n' '18 1 0x01 5 640 1234 5678' 'txg      birth            state ndirty       nread        nwritten     reads    writes   otime        qtime        wtime        stime'
    printf '%s 100 C 0 0 0 0 0 5119997521 7384 31129 44958\n' $(seq $(($1 - 2)) $(($1 - 1)))
    printf '%s 200 O 0 0 0 0 0 0 0 0 0\n' "$1"
}
opened=$(
    eval "$(body_of open_txg)"
    k=$(mktemp)
    kstat_of 39 > "$k"; a=$(open_txg "$k"); ra=$?
    kstat_of 39 | grep -v ' O ' > "$k"; b=$(open_txg "$k"); rb=$?
    c=$(open_txg "$k.none" 2> /dev/null); rc=$?
    rm -f "$k"; echo "$ra $a|$rb $b|$rc $c"
)
is "open_txg: the group in state O, and 1 with none or no kstat" "$opened" "0 39|1 |1 "

# zfs_tune and zfs_untune, run: each parameter put back as it was.
# shellcheck disable=SC2329  # stubs that the eval'd function calls
tuned=$(
    eval "$(body_of zfs_tune)"; eval "$(body_of zfs_untune)"
    rig_error() { echo "rig_error $*"; exit 2; }; log() { :; }
    ZFS_PARAMS=$(mktemp -d); ZFS_TUNED=""
    echo 5 > "$ZFS_PARAMS/zfs_txg_timeout"; echo 20 > "$ZFS_PARAMS/zfs_dirty_data_sync_percent"
    zfs_tune zfs_txg_timeout 600; zfs_tune zfs_dirty_data_sync_percent 100
    printf '%s %s ' "$(cat "$ZFS_PARAMS/zfs_txg_timeout")" "$(cat "$ZFS_PARAMS/zfs_dirty_data_sync_percent")"
    zfs_untune
    printf '%s %s [%s]' "$(cat "$ZFS_PARAMS/zfs_txg_timeout")" "$(cat "$ZFS_PARAMS/zfs_dirty_data_sync_percent")" "$ZFS_TUNED"
    rm -rf "${ZFS_PARAMS:?}"
)
is "zfs_tune sets, zfs_untune puts back and forgets" "$tuned" "600 100 5 20 []"
# shellcheck disable=SC2329  # stubs that the eval'd function calls
missing=$(
    eval "$(body_of zfs_tune)"
    rig_error() { echo "rig_error $*"; rm -rf "${ZFS_PARAMS:?}"; exit 2; }
    ZFS_PARAMS=$(mktemp -d); ZFS_TUNED=""
    zfs_tune zfs_nothing 1 2>/dev/null; echo "went on"
    rm -rf "${ZFS_PARAMS:?}"
)
is "zfs_tune: a parameter that is not there is the rig's error" "$missing" "rig_error no ZFS module parameter zfs_nothing"

# bound_until_word, run: the lease is a word (`held`), not a number.
# shellcheck disable=SC2329  # stubs that the eval'd function calls
words=$(
    eval "$(body_of bound_until_word)"
    n=0; ustatus() { n=$((n + 1)); printf 'lease %s\n' "$([ "$n" -ge 3 ] && echo held || echo none)" > "$D/$1"; }
    skey() { sed -n "s/^$2 //p" "$D/$1"; }
    log() { :; }; sleep() { :; }
    D=$(mktemp -d); bound_until_word s.txt lease held 60; echo "rc=$? n=$n"; rm -rf "$D"
)
is "bound_until_word: it reads until the key is the word" "$words" "rc=0 n=3"
# shellcheck disable=SC2329  # stubs that the eval'd function calls
words=$(
    eval "$(body_of bound_until_word)"
    ustatus() { echo 'lease 1' > "$D/$1"; }
    skey() { sed -n "s/^$2 //p" "$D/$1"; }
    log() { :; }; sleep() { SECONDS=$((SECONDS + 30)); }
    D=$(mktemp -d); bound_until_word s.txt lease held 60; echo "rc=$?"; rm -rf "$D"
)
is "bound_until_word: a number is not the word, and the limit ends it" "$words" "rc=1"

# bound_keys, run.
keys=$(
    BOUND_KEYS="uploaded upload_cut publish_last"
    eval "$(body_of bound_keys)"
    f=$(mktemp); printf 'uploaded 1\nupload_cut 7\nother 3\npublish_last skz-1\n' > "$f"
    bound_keys "$f"; rm -f "$f"
)
is "bound_keys: KEY=VALUE of each key, tab-separated, in BOUND_KEYS' order" "$keys" "$(printf 'uploaded=1\tupload_cut=7\tpublish_last=skz-1')"
is "BOUND_KEYS has what the check reads" \
    "$(for k in uploaded uploaded_whole upload_rule upload_blocks upload_zero_blocks upload_cut publish_last cuts_abandoned upload_mismatches upload_abandoned_at_mismatch; do grep -c "^BOUND_KEYS=.*\b$k\b" "$SCRIPT"; done | tr -d '\n')" 1111111111

# A rig error after a verdict ends the recording 1, not 2 (#226's review,
# S7): each course sets cache_judged as its hook before its first
# rig_error or verdict, and rig_error, cache_judged and verdict, as the
# scripts have them, end 1 with a line in b/verdicts.tsv, else 2.
for c in rec_abound rec_aboundd; do
    first=$(body_of "$c" | grep -v '^ *#' | grep -nE 'ON_RIG_ERROR=|rig_error|verdict ' | head -n 1 | cut -d: -f2- | sed 's/^ *//')
    is "$c: cache_judged is its hook before its first rig_error or verdict" "$first" "ON_RIG_ERROR=cache_judged"
done
bound_rig() { # COURSE VERDICT(yes|no) -> rig_error's exit status, recordings.tsv's second column
    local t rc
    t=$(mktemp -d)
    (
        OUT=$t; : > "$OUT/recordings.tsv"; NAME=${1#rec_}; RDIR=$t/r; CDIR=$RDIR/b; mkdir -p "$CDIR"
        # shellcheck disable=SC2329 # the eval'd functions call it
        log() { :; }
        eval "$(sed -n '/^rig_error() {$/,/^}$/p' "$CUT")"
        eval "$(sed -n '/^cache_judged() {$/,/^}$/p' "$HERE/cache-record.sh")"
        eval "$(sed -n '/^verdict() {$/,/^}$/p' "$HERE/agent-record.sh")"
        eval "$(body_of "$1" | grep -E '^    ON_RIG_ERROR=')"
        [ "$2" != yes ] || verdict publish_exit "the agent's publish of t ended 1"
        rig_error "node B row failed"
    )
    rc=$?
    echo "$rc $(cut -f2 "$t/recordings.tsv" | tr '\n' ';')"
    rm -rf "$t"
}
for c in rec_abound rec_aboundd; do
    is "$c: a rig error after a verdict ends 1" "$(bound_rig "$c" yes)" "1 rig error;"
    is "$c: a rig error with no verdict ends 2" "$(bound_rig "$c" no)" "2 rig error;"
done

# Wiring.
is "cut-record.sh knows abound and aboundd by name only, with the uploads" \
    "$(grep -c '^BOUND_NAMED="abound aboundd"$' "$CUT")" 1
is "cut-record.sh serves aboundd as abound, on a volume of 1 GiB" \
    "$(grep -cE '^ +aboundd\) SERVE_ARGS=\("\$\{AGENT_SERVE\[@\]\}"\); CREATE_ARGS=\(--zero-fill\); VDEV_MB=1024 ;;$' "$CUT")" 1
is "cut-record.sh serves abound as the agent courses, on a volume with no holes" \
    "$(grep -cE '^ +abound\) SERVE_ARGS=\("\$\{AGENT_SERVE\[@\]\}"\); CREATE_ARGS=\(--zero-fill\) ;;$' "$CUT")" 1
is "cut-record.sh sources the course" \
    "$(grep -c '^\. "\$HERE/bound-record.sh"$' "$CUT")" 1
is "agent_check.py hands abound on" \
    "$(grep -c 'sys.exit(agent_bound_check.main(sys.argv\[1:3\] + sys.argv\[5:6\]))' "$HERE/agent_check.py")" 1
is "the workflow's part b records abound, part bd aboundd" \
    "$(grep -cE '^ +b\) rec=abound shard=1/1 ;;$' "$WF")$(grep -cE '^ +bd\) rec=aboundd shard=1/1 ;;$' "$WF")" 11
is "parts b and bd are among the default parts and the ones the plan takes" \
    "$(grep -c '"rt","b","bd"\]' "$WF")$(grep -c '"rt", "b", "bd") for x in w' "$WF")" 21
is "rfiles is cut-record.sh's, which every rig that uses it triggers on" \
    "$(grep -c '^rfiles() {$' "$CUT")$(grep -c '^rfiles() {$' "$HERE/restore-record.sh")" 10
is "the cleanup puts tuned ZFS parameters back and removes the course's file" \
    "$(grep -cE '^    \[ -z "\$ZFS_TUNED" \] \|\| zfs_untune$|^    \[ -z "\$RM_AT_END" \] \|\| rm -f -- "\$\{RM_AT_END:\?\}"$' "$CUT")" 2

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
