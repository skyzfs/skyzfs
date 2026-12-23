# shellcheck shell=bash
# The sweep rig's courses (M4.T0's sweep courses,
# docs/skyzfs-sweep-courses-plan.md §2; skyzfs-sweep-rig.yml), sourced by
# cut-record.sh and made by name only where the daemon uploads
# (CUT_UPLOAD=1), with sweep_check.py as their CUT_CHECK. They are the
# only courses that serve with --sweep: every existing course's table was
# fixed on a daemon that never deletes (the plan's §1), which
# test_cut_record.sh pins.
#
#   srestart  S0: a forced sweep at a restart, judged exact. Instance 1
#             (no --sweep) loads a pool with three snapshots, each
#             uploaded before the next, the pool is
#             exported and the uploader comes to rest (end_row), and
#             instance 1 ends on SIGTERM. Instance 2 serves the volume
#             with --sweep and --sweep-first-s 86400 (no sweep runs but
#             the ones asked, so the forced one is its first; a departure
#             from the plan's §2 setup line, which says 1: with 1 the
#             cadence's own first sweep would run about 1 s after the
#             lease is held, outside the quiet premise and before the
#             judged sweep, and S0 asks about the forced one) and nothing
#             writes to the device. After 35 s with no PUT but of refs
#             (E1), a forced sweep; then node B's listing (E2) must show
#             every key but refs older than the sweep's reference less
#             16 s, or the course waits and sweeps again (three tries).
#             Instance 2 ends on SIGTERM, and node B checks the store at
#             rest: objects (E2), fsck --exact and fsck (E3), the reader
#             rows and head. Last, the rig PUTs one key under the
#             volume's prefix that nothing reaches, straight to MinIO,
#             and fsck --exact runs again: the control on the real store.
#   splain    S1 and S2: a retired snapshot's keys are collected, and
#             nothing a root reaches is deleted. One serve, with --sweep
#             from its start (sw_pre_splain, the course's PRE_CREATE) and
#             --sweep-first-s 86400 (no sweep but the one asked, as
#             srestart's second instance, and a departure from the plan's
#             setup line for the same reason), loads a pool, publishes t1
#             and t2 (publish_agent.py's flow, as pretire's), reads both
#             snapshot rows (node B snap-row: each names its SnapId,
#             whose keys snap/<SnapId> and skyzfs/manifest/<SnapId> the
#             judge then looks for), retires t1, exports the pool and lets
#             the uploader come to rest. The quiet premise's wait (35 s
#             with no PUT but of refs: more than the plan's 20 s, since
#             the sweep's reference can lag it by a third of the lease)
#             stands for the plan's wait past the 15 s age margin; then
#             one forced sweep, node B's refs, the serve ended on SIGTERM,
#             and at rest node B's listing, refs, fsck and fsck --exact.
#             Node B's whole reads of snap/t2 and head (E4) are the
#             judge's (sweep_check.py), as the publish rig's check makes
#             them.
#   skillput  S1's segment phase: the segments a killed upload left are
#             collected. Instance 1 (sw_pre_skillput, the course's
#             PRE_CREATE) serves without --sweep, with ukillput's writer
#             on the pool, and its hook kills it once its fifth segment
#             PUT has landed (--kill-at-upload put:5): what it PUT after
#             its last commit no commit names. Instance 2 takes the
#             device over with --sweep and --sweep-first-s 86400 (as
#             splain's serve), the writer stops, t2 is published, the pool
#             is exported and the uploader comes to rest; then the quiet
#             premise's wait, one forced sweep and the store at rest, as
#             splain's.
#   senc      S14: splain's acts on an encrypted volume (M4.5g). The
#             create, the serve and every read of node B after the create
#             are given one passphrase file (sw_pre_senc), written anew by
#             the rig, mode 0600, under WORK and never kept in DIR; the
#             create also gets --no-recovery-key, a setting for this test
#             only. The slot is made at the KDF's own parameters:
#             `--slot-params floor` is a test hook that a default build
#             refuses, and the course does not use it. Beside splain's
#             evidence it keeps, once the uploader is at rest and before
#             the quiet wait (sw_senc_maps), node B's `map` of every
#             commit on head's chain (what each uploaded, stored and
#             plaintext) and node B's `clone-of --plain`, which must refuse
#             the volume.
#
# The daemon talks to MinIO through the counting proxy put_count.py, E1
# (DIR/proxy/put-log.tsv: every request it sends, DELETEs included, on
# CLOCK_MONOTONIC), started before the volume is made (PRE_CREATE,
# sweep_proxy_start) so that the volume's `remote` names it; node B and
# the rig's own requests go to MinIO directly. sweep_check.py says what
# each file holds and how it is judged.
#
# The names this file sets for cut-record.sh (SERVE_ARGS, AFTER_DETACH,
# DAEMON_ENDPOINT, DAEMON_GONE) are read there, which the linter does not
# see from here; the functions are called by name.
# shellcheck disable=SC2034,SC2329

SW_PROXY=""; SW_PREFIX=""
# The quiet premise (the plan's §2): seconds with no PUT but of refs
# before a judged sweep, and how many sweeps a course asks before the
# check after it holds.
SW_QUIET_S=35
SW_TRIES=3

sw_now() { python3 -c 'import time; print(time.monotonic_ns())'; }

# Before the create (PRE_CREATE): the volume's prefix from node B
# (clone-of names the id a name has before the volume exists), and the
# proxy in front of MinIO on a port of its own, which the daemon's
# endpoint then names (DAEMON_ENDPOINT).
sweep_proxy_start() {
    local id hp port _i
    nodeb clone-of > "$RDIR/clone-of.txt" 2>&1 || rig_error "node B's clone-of failed: $(tail -n 2 "$RDIR/clone-of.txt")"
    id=$(sed -n 's/^volume\t//p' "$RDIR/clone-of.txt")
    [ -n "$id" ] || rig_error "node B named no volume id for cut-$NAME"
    SW_PREFIX="skynbd/v1/$id/"
    printf '%s\n' "$SW_PREFIX" > "$RDIR/prefix.txt"
    hp=${S3_ENDPOINT#http://}; hp=${hp%%/*}
    [[ $S3_ENDPOINT == http://* && $hp == *:* ]] || rig_error "the proxy needs an endpoint http://HOST:PORT, not $S3_ENDPOINT"
    python3 -I "$HERE/put_count.py" --listen 127.0.0.1:0 --upstream "$hp" --bucket "$S3_BUCKET" \
        --refs-key "${SW_PREFIX}refs" --out "$RDIR/proxy" > "$RDIR/proxy.out" 2> "$RDIR/proxy.err" &
    SW_PROXY=$!
    AFTER_DETACH=sweep_proxy_kill
    for _i in $(seq 1 50); do grep -q '^listening ' "$RDIR/proxy.out" && break; sleep 0.2; done
    port=$(sed -n 's/^listening \([0-9][0-9]*\)$/\1/p' "$RDIR/proxy.out")
    [ -n "$port" ] || rig_error "the proxy did not listen: $(tail -n 2 "$RDIR/proxy.err")"
    DAEMON_ENDPOINT="http://127.0.0.1:$port"
    log "$NAME: the daemon talks to MinIO through the proxy on $port"
}
# Once the daemon has ended: the proxy writes its total line on SIGTERM
# and ends 0.
sweep_proxy_stop() {
    local _i rc=0
    kill -TERM "$SW_PROXY" 2>/dev/null || rig_error "the proxy had ended before its stop: $(tail -n 2 "$RDIR/proxy.err")"
    for _i in $(seq 1 40); do kill -0 "$SW_PROXY" 2>/dev/null || break; sleep 0.25; done
    kill -0 "$SW_PROXY" 2>/dev/null && rig_error "the proxy did not end 10 s after SIGTERM"
    wait "$SW_PROXY" || rc=$?
    SW_PROXY=""
    [ "$rc" = 0 ] || rig_error "the proxy ended with $rc: $(tail -n 2 "$RDIR/proxy.err")"
}
# The cleanup's (AFTER_DETACH), on every path.
sweep_proxy_kill() { [ -z "$SW_PROXY" ] || { kill "$SW_PROXY" 2>/dev/null; wait "$SW_PROXY" 2>/dev/null; SW_PROXY=""; }; }

# K: the serve running ends on SIGTERM; DIR/stop-K.txt says how (0 for
# exit 0), for the judge's pin_stops. The device stays for the next
# serve.
sw_stop() {
    local how
    if ! kill -TERM "$SERVE_PID" 2>/dev/null; then
        how="unknown"; if serve_end 5; then how=$SERVE_RC; fi
        how="ended before SIGTERM (status $how)"
    elif serve_end 60; then
        how=$SERVE_RC
    else
        kill -9 "$SERVE_PID" 2>/dev/null || true
        serve_end 10 || SERVE_PID=""
        how="did not end 60 s after SIGTERM"
    fi
    SERVE_PID=""
    printf '%s\n' "$how" > "$RDIR/stop-$1.txt"
    log "$NAME: serve $1 stopped: $how"
}

# Wait until no PUT or POST but of refs has ended in the last SW_QUIET_S
# seconds of E1, for up to 300 s; past that the course goes on and the
# judge's premise_quiet_before says what broke the quiet.
sw_quiet_wait() {
    local t0=$SECONDS last now
    while :; do
        last=$(python3 -I "$HERE/sweep_check.py" last-write "$RDIR/proxy/put-log.tsv" "${SW_PREFIX}refs") \
            || rig_error "the proxy's log does not read"
        now=$(sw_now)
        [ $((now - last)) -lt $((SW_QUIET_S * 1000000000)) ] || return 0
        [ $((SECONDS - t0)) -lt 300 ] || { log "$NAME: no ${SW_QUIET_S} s of quiet in 300 s"; return 0; }
        sleep 1
    done
}

# The four counts of sweeps that ended, from the status in DIR/FILE.
sw_ended() {
    awk '$1 ~ /^sweeps_(done|given_up|refused|failed)$/ && $2 ~ /^[0-9]+$/ { n += $2; k++ } END { if (k == 4) print n }' "$RDIR/$1"
}

# K: the Kth forced sweep, judged by its try line in DIR/sweep-tries.tsv:
# `K ASK_NS ANSWER QUIET` (QUIET: yes or no, the check after it; - where
# it was not made). Before the ask: the reader rows, the status and node
# B's listing (sweep-K-objects-before.tsv, splain's ctl_keep_all);
# after an `accepted`, the status once one more sweep has ended (up to
# 300 s) and node B's listing. 1 when the answer was not `accepted`:
# asking again is of no use, and the judge's pin says it.
sw_sweep() {
    local k=$1 ask ans rc=0 ended _i q=no
    nodeb rows --prefix skyzfs/reader/ > "$RDIR/sweep-$k-readers.txt" 2> "$RDIR/sweep-$k-readers.err" \
        || rig_error "node B rows failed: $(tail -n 2 "$RDIR/sweep-$k-readers.err")"
    ustatus "sweep-$k-before.txt"
    ended=$(sw_ended "sweep-$k-before.txt")
    [ -n "$ended" ] || rig_error "the status has no sweeps_* counts: a daemon from before M4.4?"
    nodeb objects > "$RDIR/sweep-$k-objects-before.tsv" 2> "$RDIR/sweep-$k-objects-before.err" \
        || rig_error "node B objects failed: $(tail -n 2 "$RDIR/sweep-$k-objects-before.err")"
    ask=$(sw_now)
    ans=$(timeout 60 "$SKYZFSD" sweep --dir "$VOL" --run-dir "$RUN" --force 2> "$RDIR/sweep-$k.err") || rc=$?
    ans=$(printf '%s' "${ans:-none (exit $rc)}" | tr '\t\n' '  ')
    if [ "$ans" != accepted ]; then
        printf '%s\t%s\t%s\t-\n' "$k" "$ask" "$ans" >> "$RDIR/sweep-tries.tsv"
        return 1
    fi
    for _i in $(seq 1 1500); do
        ustatus "sweep-$k-status.txt"
        [ "$(sw_ended "sweep-$k-status.txt")" -le "$ended" ] || break
        sleep 0.2
    done
    nodeb objects > "$RDIR/sweep-$k-objects.tsv" 2> "$RDIR/sweep-$k-objects.err" \
        || rig_error "node B objects failed: $(tail -n 2 "$RDIR/sweep-$k-objects.err")"
    python3 -I "$HERE/sweep_check.py" quiet-after "$RDIR/sweep-$k-objects.tsv" "$RDIR/sweep-$k-status.txt" \
        "${SW_PREFIX}refs" > "$RDIR/sweep-$k-quiet.txt" 2>&1 && q=yes
    printf '%s\t%s\t%s\t%s\n' "$k" "$ask" "$ans" "$q" >> "$RDIR/sweep-tries.tsv"
}

# The store at rest, every daemon ended: node B's listing, fsck --exact
# and fsck (exit 2 is node B's own error, the rig's), the reader rows,
# head; then the planted key and fsck --exact again.
sw_at_rest() {
    nodeb objects > "$RDIR/objects-rest.tsv" 2> "$RDIR/objects-rest.err" \
        || rig_error "node B objects failed: $(tail -n 2 "$RDIR/objects-rest.err")"
    sw_fsck fsck-exact --exact
    sw_fsck fsck
    nodeb rows --prefix skyzfs/reader/ > "$RDIR/rows-reader-rest.txt" 2> "$RDIR/rows-reader-rest.err" \
        || rig_error "node B rows failed: $(tail -n 2 "$RDIR/rows-reader-rest.err")"
    nbrow row-rest.txt
    sw_plant
    sw_fsck fsck-exact-planted --exact
}
# FILE [--exact]: node B's fsck into DIR/FILE.txt, its exit in FILE.rc;
# 2, node B's own error, is the rig's.
sw_fsck() {
    local f=$1 rc=0
    shift
    nodeb fsck "$@" > "$RDIR/$f.txt" 2> "$RDIR/$f.err" || rc=$?
    echo "$rc" > "$RDIR/$f.rc"
    [ "$rc" != 2 ] || rig_error "node B's fsck $* ended with its own error: $(tail -n 2 "$RDIR/$f.err")"
}
# One key under the volume's prefix that nothing reaches, PUT straight to
# MinIO (not through the proxy: E1 stays the daemon's), signed by curl
# with the keys from the environment, read from a config on a pipe and
# not from the command line.
sw_plant() {
    local key=${SW_PREFIX}rig/planted-extra rc=0
    printf '%s\n' "$key" > "$RDIR/planted-key.txt"
    printf 'a key no root reaches, planted by the sweep rig\n' > "$RDIR/planted.bin"
    curl -sS -f -m 60 -K <(printf 'user = "%s:%s"\n' "${AWS_ACCESS_KEY_ID:-}" "${AWS_SECRET_ACCESS_KEY:-}") \
        --aws-sigv4 "aws:amz:${AWS_REGION:-us-east-1}:s3" -H 'x-amz-content-sha256: UNSIGNED-PAYLOAD' \
        -X PUT --data-binary @"$RDIR/planted.bin" "${S3_ENDPOINT%/}/$S3_BUCKET/$key" > "$RDIR/planted-put.txt" 2>&1 || rc=$?
    echo "$rc" > "$RDIR/planted-put.rc"
}

rec_srestart() {
    local k
    create_pool
    # A round at a time, each uploaded before the next, so that instance 1
    # commits a cut of each and the uploader does not replace them: the
    # restart then has commits beyond head and head's parent to collect
    # (the judge's premise_garbage).
    for k in 1 2 3; do
        load 1
        drain "load-$k-drain.txt"
    done
    export_pool
    end_row
    watcher_stop
    sw_stop 1
    sw_now > "$RDIR/serve2-begin-ns.txt"
    SERVE_ARGS=(--sweep --sweep-first-s 86400)
    serve_start 2
    : > "$RDIR/sweep-tries.tsv"
    for k in $(seq 1 "$SW_TRIES"); do
        sw_quiet_wait
        sw_sweep "$k" || break
        [ "$(tail -n 1 "$RDIR/sweep-tries.tsv" | cut -f4)" != yes ] || break
        log "$NAME: a key younger than the reference less 16 s after sweep $k: $(head -n 1 "$RDIR/sweep-$k-quiet.txt")"
    done
    nbrow row-after-sweep.txt
    sw_stop 2
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$RDIR/detach.log" 2>&1 \
        || rig_error "skyzfsd detach failed: $(tail -n 2 "$RDIR/detach.log")"
    rm -rf "${VOL:?}" "$VOL.ready"
    DAEMON_GONE=1
    sweep_proxy_stop
    sw_at_rest
}

# T: node B's snap-row of T into DIR/T-row.txt, the SnapId splain's judge
# names T's keys by.
sw_snap_row() {
    nodeb snap-row --snapshot "$1" > "$RDIR/$1-row.txt" 2> "$RDIR/$1-row.err" \
        || rig_error "node B snap-row $1 failed: $(tail -n 2 "$RDIR/$1-row.err")"
}
# FILE: node B's refs into DIR/FILE.
sw_refs() {
    nodeb refs > "$RDIR/$1" 2> "$RDIR/$1.err" || rig_error "node B refs failed: $(tail -n 2 "$RDIR/$1.err")"
}

# splain's PRE_CREATE (record()): the proxy before the create, and the
# course's one serve with --sweep from its start.
sw_pre_splain() {
    sweep_proxy_start
    SERVE_ARGS=(--sweep --sweep-first-s 86400)
}

# senc's PRE_CREATE (record()): splain's, then the choice of encryption.
# The proxy's start asks node B for the volume's id by its name, before
# there is a superblock for a passphrase to open, so node B's passphrase
# is set after it.
sw_pre_senc() {
    local pass=$WORK/senc.pass
    sw_pre_splain
    rm -f "$pass"
    (umask 077; head -c 32 /dev/urandom | base64 -w 0 > "$pass") || rig_error "the passphrase file could not be written"
    CREATE_ARGS=(--passphrase-file "$pass" --no-recovery-key)
    SERVE_ARGS+=(--passphrase-file "$pass")
    export SKZ_NODEB_PASSPHRASE_FILE=$pass
}

# Head (DIR/refs-maps.txt) and node B's map of every commit on its chain
# (DIR/maps-log.tsv, .err and .rc, then DIR/maps/HEX.tsv, .err and .rc),
# before the sweep can delete one, the pool exported; then
# node B's clone-of, which reads the volume's superblock, told that the
# volume is plain (DIR/plain-read.txt and .rc).
# Node B's own error (2) at the log or a map is the rig's; an exit that
# says a commit is not there or does not read is the judge's to read.
sw_senc_maps() {
    local h rc
    local -a hs
    mkdir -p "$RDIR/maps"
    sw_refs refs-maps.txt
    rc=0
    nodeb log > "$RDIR/maps-log.tsv" 2> "$RDIR/maps-log.err" || rc=$?
    echo "$rc" > "$RDIR/maps-log.rc"
    case $rc in
        0|4) ;;
        *) rig_error "node B log ended with $rc: $(tail -n 2 "$RDIR/maps-log.err")" ;;
    esac
    mapfile -t hs < <(awk -F '\t' '$1 == "commit" && $2 != "none" { print $2 }' "$RDIR/maps-log.tsv")
    [ "${#hs[@]}" -gt 0 ] || [ "$rc" = 4 ] || rig_error "node B's log names no commit"
    for h in "${hs[@]}"; do
        rc=0
        nodeb map --commit "$h" > "$RDIR/maps/$h.tsv" 2> "$RDIR/maps/$h.err" || rc=$?
        echo "$rc" > "$RDIR/maps/$h.rc"
        case $rc in
            0|3|4) ;;
            *) rig_error "node B map of $h ended with $rc: $(tail -n 2 "$RDIR/maps/$h.err")" ;;
        esac
    done
    rc=0
    timeout 60 "$NODEB" clone-of --plain --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" \
        > "$RDIR/plain-read.txt" 2>&1 || rc=$?
    echo "$rc" > "$RDIR/plain-read.rc"
}

# senc is splain with its volume encrypted, and the maps taken.
rec_senc() { rec_splain; }

rec_splain() {
    create_pool
    load 1
    pflow t1 t1 --sync --limit-s 300
    pflow t2 t2 --sync --limit-s 300
    sw_snap_row t1
    sw_snap_row t2
    pask t1-retire retire t1 "$(pcommit t1)"
    export_pool
    end_row
    watcher_stop
    [ "$NAME" != senc ] || sw_senc_maps
    : > "$RDIR/sweep-tries.tsv"
    sw_quiet_wait
    sw_sweep 1 || log "$NAME: the forced sweep was not accepted: $(cut -f3 "$RDIR/sweep-tries.tsv")"
    sw_refs refs-after-sweep.txt
    sw_stop 1
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$RDIR/detach.log" 2>&1 \
        || rig_error "skyzfsd detach failed: $(tail -n 2 "$RDIR/detach.log")"
    rm -rf "${VOL:?}" "$VOL.ready"
    DAEMON_GONE=1
    sweep_proxy_stop
    nodeb objects > "$RDIR/objects-rest.tsv" 2> "$RDIR/objects-rest.err" \
        || rig_error "node B objects failed: $(tail -n 2 "$RDIR/objects-rest.err")"
    sw_refs refs-rest.txt
    sw_fsck fsck
    sw_fsck fsck-exact --exact
}

# skillput's PRE_CREATE (record()): the proxy before the create, and
# instance 1's serve, without --sweep, killed by its hook once its fifth
# segment PUT has landed (ukillput's act).
sw_pre_skillput() {
    sweep_proxy_start
    SERVE_ARGS=(--kill-at-upload put:5)
}

rec_skillput() {
    local k
    create_pool
    # ukillput's writer (rec_ukill): the uploads it makes carry instance 1
    # to its fifth segment PUT, and it writes on across the take-over.
    rm -f "$WORK/writer.stop"
    ( k=0
      while [ ! -e "$WORK/writer.stop" ] && [ "$k" -lt 2000 ]; do
          k=$((k + 1))
          dd if=/dev/urandom of="$MNT/k$((k % 40))" bs=64K count=16 status=none
          zpool sync "$POOL"
      done
      echo "$k files" ) > "$RDIR/kill-writer.log" 2>&1 &
    WRITER=$!
    for k in $(seq 1 1200); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
    kill -0 "$SERVE_PID" 2>/dev/null && rig_error "the daemon had not killed itself 300 s on: $(tail -n 2 "$RDIR/serve.log")"
    serve_end 5 || rig_error "the daemon's pid went away and serve_end did not see it end"
    printf 'killed_rc\t%s\n' "$SERVE_RC" > "$RDIR/kill.tsv"
    # Every request of E1 begun from here on is instance 2's.
    sw_now > "$RDIR/serve2-begin-ns.txt"
    SERVE_ARGS=(--sweep --sweep-first-s 86400)
    serve_start 2
    sleep 3
    touch "$WORK/writer.stop"
    for k in $(seq 1 300); do kill -0 "$WRITER" 2>/dev/null || break; sleep 1; done
    if kill -0 "$WRITER" 2>/dev/null; then
        kill -9 "$WRITER" 2>/dev/null
        rig_error "the writer did not end 300 s after the take-over"
    fi
    wait "$WRITER" || rig_error "the writer failed across the kill: $(tail -n 2 "$RDIR/kill-writer.log")"
    WRITER=""
    drain takeover-drain.txt
    pflow t2 t2 --sync --limit-s 300
    export_pool
    end_row
    watcher_stop
    : > "$RDIR/sweep-tries.tsv"
    sw_quiet_wait
    sw_sweep 1 || log "$NAME: the forced sweep was not accepted: $(cut -f3 "$RDIR/sweep-tries.tsv")"
    sw_refs refs-after-sweep.txt
    sw_stop 2
    timeout 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$RDIR/detach.log" 2>&1 \
        || rig_error "skyzfsd detach failed: $(tail -n 2 "$RDIR/detach.log")"
    rm -rf "${VOL:?}" "$VOL.ready"
    DAEMON_GONE=1
    sweep_proxy_stop
    nodeb objects > "$RDIR/objects-rest.tsv" 2> "$RDIR/objects-rest.err" \
        || rig_error "node B objects failed: $(tail -n 2 "$RDIR/objects-rest.err")"
    sw_refs refs-rest.txt
    sw_fsck fsck
    sw_fsck fsck-exact --exact
}
