# shellcheck shell=bash
# The agent rig's bound course (abound, part b; M2's exit, gap (2): "an
# abandoned cut, and node B's import of the cut committed after it").
# The real agent (bins/skyzfs-agent, built with its test hooks) publishes
# pool@T of a real pool whose device the real daemon serves with its
# uploads (cut-record.sh's CUT_UPLOAD=1), on a volume made with
# `create --zero-fill`, so that its image has no holes (M2.4e) and every
# write into it while the seed is held is copied. Sourced by
# cut-record.sh, which calls the course by name (rec_abound);
# agent_bound_check.py (handed on by agent_check.py, the agent rig's
# CUT_CHECK) judges it.
#
# How the cut after the abandonment comes to publish T: the daemon takes
# its lease with nothing on the volume (no cut yet); object storage is
# then frozen (CUT_S3_DOWN), so that no cut can commit; the pool is made
# (its first cut, the seed, holds the whole volume, and the uploader
# holds it) and T's files written and synced; the agent's publish takes
# pool@T and asks the daemon, and pends (`asked:after`). Then 32 MiB
# files are written, each synced (a cut each), until the status counts a
# cut abandoned at the bound (`cuts_abandoned`): the seed, whose copies
# passed the bound (design §5.2; the bound is 1/256 of the volume, at
# least 256 MiB). Its map goes to the cut that waits, which is uploaded
# next, whole. The store thaws (CUT_S3_UP) and the rig reads the status
# every half second until it names T published: the first cut this
# volume commits is the one after the abandonment, and it publishes T,
# since its group is past T's. Node B (the check) imports snap/T from
# the bucket alone and checks T's files and every copy of every block.
#
# A publish that fails or does not end, one that leaves node B no
# snap/T, and a daemon that does not stop 0 at the end are written to
# verdicts.tsv: verdicts against the daemon or the agent, since the
# course is the uploader's path past an abandonment.
#
# Its files are in DIR/b:
# - agent/: the agent's directory of the volume; trace.tsv, the points
#   its publish reached; publish.{out,err,rc}; name.txt, T;
# - status-leased.txt: the status once the lease is held, before the
#   freeze (no cut yet); status-seed.txt: after T's files were synced;
#   status-write-K.txt: after the Kth 32 MiB file; writes.txt, how many
#   were written; status-frozen.txt: before the thaw;
# - after-thaw.tsv: from the thaw on, each status read that differs from
#   the one before: seconds since the thaw, then KEY=VALUE for each of
#   BOUND_KEYS (tab-separated); the last read is the first that names T
#   published;
# - verdicts.tsv: what the agent or the daemon did wrong (PIN, text);
# - snaprow.txt: node B's `snap-row` of T once the publish has ended.
# DIR/published.tsv and DIR/snap-T.sha256 are agent-record.sh's
# (published).
#
# Needs CUT_AGENT, CUT_S3_DOWN and CUT_S3_UP, as the agent courses do.
# The names this file uses that cut-record.sh and agent-record.sh set are
# not visible to shellcheck.
# shellcheck disable=SC2034,SC2153,SC2329
BOUND_FILES=16
BOUND_WRITES=12
BOUND_KEYS="upload_state upload_cut uploaded uploaded_whole upload_rule upload_blocks upload_zero_blocks cuts cuts_held cuts_abandoned cut_copied_bytes publish_last publish_last_cut"
for r in $RECS; do
    [[ " $BOUND_NAMED " == *" $r "* ]] || continue
    [ -x "$AGENT" ] || { echo "$r needs CUT_AGENT, the agent's binary built with its test hooks" >&2; exit 64; }
    if [ -z "$S3_DOWN" ] || [ -z "$S3_UP" ]; then echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; fi
done

# FILE: BOUND_KEYS of the status in FILE as KEY=VALUE, tab-separated.
bound_keys() {
    local k line=""
    for k in $BOUND_KEYS; do line+="$k=$(sed -n "s/^$k //p" "$1" | head -n 1)"$'\t'; done
    printf '%s' "${line%$'\t'}"
}
# FILE KEY WORD SECONDS: the status (DIR/FILE) read again until KEY is
# WORD (the lease is a word, `held`); 1 when it was not within SECONDS.
bound_until_word() {
    local t0=$SECONDS v=""
    while :; do
        ustatus "$1"; v=$(skey "$1" "$2")
        [ "$v" = "$3" ] && return 0
        [ $((SECONDS - t0)) -lt "$4" ] || break
        sleep 0.2
    done
    log "$NAME: the status's $2 was ${v:-nothing}, not $3, $4 s on"
    return 1
}
# NAME SECONDS: the status read every half second from the thaw on, each
# read that differs from the one before as a line of CDIR/after-thaw.tsv,
# until it names NAME published; 1 when it did not within SECONDS.
bound_after_thaw() {
    local t0=$SECONDS prev="" cur
    : > "$CDIR/after-thaw.tsv"
    while [ $((SECONDS - t0)) -lt "$2" ]; do
        timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/status-poll.txt" 2>&1 \
            || rig_error "skyzfsd status failed: $(tail -n 2 "$CDIR/status-poll.txt")"
        cur=$(bound_keys "$CDIR/status-poll.txt")
        [ "$cur" = "$prev" ] || printf '%s\t%s\n' "$((SECONDS - t0))" "$cur" >> "$CDIR/after-thaw.tsv"
        prev=$cur
        grep -qxF "publish_last $1" "$CDIR/status-poll.txt" && return 0
        sleep 0.5
    done
    return 1
}
rec_abound() {
    local t k v prc
    SERVE_K=1
    CDIR=$RDIR/b; ADIR=$CDIR/agent
    mkdir -p "$ADIR"
    : > "$RDIR/published.tsv"; : > "$RDIR/published-gone.tsv"
    ON_DAEMON_WRONG=agent_daemon_wrong
    # The lease first, with nothing on the volume: the seed is then the
    # volume's first cut, and nothing commits before the thaw.
    bound_until_word b/status-leased.txt lease held 60 || rig_error "the daemon held no lease 60 s after its start (b/status-leased.txt)"
    freeze
    create_pool
    # shellcheck disable=SC2046 # the names are t1 to tN
    rfiles "$MNT" $(seq -f 't%g' 1 "$BOUND_FILES")
    z 60 zpool sync "$POOL"
    ustatus b/status-seed.txt
    abg publish publish --limit-s 900 --trace-points "$CDIR/trace.tsv"
    wait_point asked after 60 || rig_error "the agent did not reach asked:after in 60 s: $(tail -n 2 "$CDIR/publish.err")"
    t=$(case_name)
    [ -n "$t" ] || rig_error "the agent's trace names no snapshot"
    echo "$t" > "$CDIR/name.txt"
    mark "bound-t-$t"
    published "$t"
    # Copies past the bound: each file is new blocks on a volume the seed
    # holds whole. The writes stop at the first abandonment, so that the
    # cut after it is not abandoned in turn.
    for k in $(seq 1 "$BOUND_WRITES"); do
        dd if=/dev/urandom of="$MNT/b$k" bs=1M count=32 status=none
        z 60 zpool sync "$POOL"
        ustatus "b/status-write-$k.txt"
        v=$(skey "b/status-write-$k.txt" cuts_abandoned)
        [[ $v =~ ^[0-9]+$ ]] && [ "$v" -ge 1 ] && break
    done
    echo "$k" > "$CDIR/writes.txt"
    sleep 2
    ustatus b/status-frozen.txt
    mark bound-thaw
    thaw
    bound_after_thaw "$t" 900 || log "$NAME: the status did not name $t published 900 s after the thaw (b/after-thaw.tsv)"
    await_agent publish 120
    prc=$(cat "$CDIR/publish.rc")
    # A publish that did not end has its verdict from await_agent.
    case $prc in
        0|timeout) ;;
        *) verdict publish_exit "the agent's publish of $t ended $prc: $(tail -n 2 "$CDIR/publish.err")" ;;
    esac
    if ! snaprow "$t" snaprow.txt && [ "$prc" = 0 ]; then
        verdict publish_ref "the agent's publish of $t ended 0 and node B finds no snap/$t"
    fi
    export_pool
}
