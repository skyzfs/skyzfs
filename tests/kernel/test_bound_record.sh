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
    "$(for k in uploaded uploaded_whole upload_rule upload_blocks upload_zero_blocks upload_cut publish_last cuts_abandoned; do grep -c "^BOUND_KEYS=.*\b$k\b" "$SCRIPT"; done | tr -d '\n')" 11111111

# Wiring.
is "cut-record.sh knows abound by name only, with the uploads" \
    "$(grep -c '^BOUND_NAMED="abound"$' "$CUT")" 1
is "cut-record.sh serves abound as the agent courses, on a volume with no holes" \
    "$(grep -cE '^ +abound\) SERVE_ARGS=\("\$\{AGENT_SERVE\[@\]\}"\); CREATE_ARGS=\(--zero-fill\) ;;$' "$CUT")" 1
is "cut-record.sh sources the course" \
    "$(grep -c '^\. "\$HERE/bound-record.sh"$' "$CUT")" 1
is "agent_check.py hands abound on" \
    "$(grep -c 'sys.exit(agent_bound_check.main(sys.argv\[1:3\] + sys.argv\[5:6\]))' "$HERE/agent_check.py")" 1
is "the workflow's part b records abound" \
    "$(grep -cE '^ +b\) rec=abound shard=1/1 ;;$' "$WF")" 1
is "part b is among the default parts and the ones the plan takes" \
    "$(grep -c '"rt","b"\]' "$WF")$(grep -c '"rt", "b") for x in w' "$WF")" 21

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
