# shellcheck shell=bash
# The cache rig's course chydm (M3.7, hydration: object storage out of
# reach during the walk; docs/skyzfs-m3-notes.md, "M3.7: as built (PR 1
# ...)", its paragraph "Object storage out of reach", and the list "What
# testing's rigs must build for M3.7", "A MinIO-down course"; the module
# docs of crates/skyzfs-local/src/inplace/hydrate.rs), and the helpers
# that chydl (cache-hydl-record.sh), chydu (cache-hydu-record.sh) and
# chydh (cache-hydh-record.sh) share with it (hb_*). cache_hydm_check.py (handed the course by
# cache_check.py, the rig's CUT_CHECK) judges what it leaves. Sourced by
# cut-record.sh after cache-hyd-record.sh, whose helpers it uses (hy_*:
# the hooks' look at the help, the loop file systems, create, serve, stop,
# drop, the reads, the volume file, the wait for a word and the polls, the
# rig's error judged), with cache-kevict-record.sh's seed and nudge
# (kev_seed, kev_nudge), cache-record.sh's verdicts (cache_verdict),
# cache-under-record.sh's store (under_store, UNDER_PARAM) and
# bound-record.sh's zfs_tune; called by name (rec_chydm).
#
# The base, as chyd's: a pool on the complete volume cut-NAME whose free
# blocks hold zpool initialize's pattern and whose zero chunks are
# filled (kev_seed), uploaded; zfs_dirty_data_max lowered to HY_D_LOW;
# ext4 and XFS loop file systems (hy_fs_up). Each phase F reads head
# through node B (hb_head): its row (F-row.txt), the image read whole
# (F-base.tsv, .rc), and the image kept until the phase ends, for the
# chunks a round wrote into (F-base-chunk-N.bin, hb_base_chunk).
#
# chydm, a round m in each phase F (ext4, then xfs), and on ext4 a round
# mc under --plant hydrate-overwrites (the control) where the help offers
# it (plant.txt):
#   A cache volume of head, unbounded. Serve 1 (plain) reads the first
#   HM_P chunks (R-part.tsv) and comes to rest (R-rest.txt): the rest
#   is absent. Serve 2 `--hydrate=HM_RATE`: the status until the walk
#   has made HM_LEAD blocks past those local (R-lead-*); object storage
#   stopped (under_store down); the status until `cache_hydrate waiting`
#   (R-waiting-*: the status there names the walk's fetches asked and
#   filled); the present chunks read by O_DIRECT while it is down, in
#   HM_OUTAGE_READ_S (R-present.tsv, .rc); then 4 KiB written by O_DIRECT
#   with random bytes (R-writes.tsv: `BLOCK KIND RC`, the bytes
#   R-wBLOCK.bin): one block in a present chunk (`present`), one far ahead
#   of the walk (`ahead`), and one in each of the walk's eight newest
#   fetches (`asked`: block A0 + fetched - 32 - 64 k, A0 the first absent
#   block, as the walk asks in block order, 64 blocks a fetch, a chunk's
#   four fetches aligned); the status every 0.5 s for HM_HOLD_S
#   (R-outage-polls.tsv), and once more (R-outage-end.txt). Object
#   storage back; the status until promoted (R-polls.tsv); the volume file
#   (R-vfile.txt); the device read whole (R-read.tsv); each written chunk
#   read by O_DIRECT (R-chunk-N.bin) and head's (F-base-chunk-N.bin).
#   Serve 3, the restart, plain: its status (R-restart.txt), the volume
#   file, the device read whole and the written chunks again
#   (R-restart-read.tsv, R-restart-chunk-N.bin).
#
# A daemon whose help offers no --hydrate is recorded in hooks.txt and
# nothing is run.
#
# Its files are in DIR/h: kind.txt, hooks.txt, help.txt, plant.txt,
# size.txt, rounds.tsv, dirty-0.txt, dirty.txt, fs-size.tsv, fs-ext4.txt,
# fs-xfs.txt, the seed's, each phase's and round's (above; a serve's
# standard error is LABEL.log, its first status LABEL-start.txt), store.log
# and store.tsv, verdicts.tsv, rig-error.txt (the rig's own error, if any).
#
# The names this file uses that cut-record.sh and the files it sources set
# are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The daemon's words (M3.7, #271 and its PR 2). Fix them here and in
# cache_hydm_check.py together. ---
HM_PLANT=hydrate-overwrites
# The walk's fetch, in blocks (HYDRATE_FETCH_BLOCKS), and how many of its
# own it has under way at most (HYDRATE_IN_FLIGHT, eight since PR 2).
HB_FETCH_BLOCKS=64
HM_IN_FLIGHT=8

# --- The course's own figures. ---
# The chunks serve 1 reads (the first half of the volume), the walk's
# rate (MiB a second: the rest, 256 MiB, takes about half a minute, so
# that object storage stops mid-walk), how far past the local blocks the
# walk goes before it stops (blocks), and in how long.
HM_P=${CUT_HM_P:-}
HM_RATE=${CUT_HM_RATE:-8}
HM_LEAD=${CUT_HM_LEAD:-2048}
HM_LEAD_S=${CUT_HM_LEAD_S:-120}
# How long the script waits for the status to say waiting (the check
# passes it within WAITS_S of cache_hydm_check.py, 10 s, with fetches
# under way when storage stops; the script waits longer so that a late
# word is recorded with its seconds: chyd's round c, whose serve starts
# with storage already down, took 29 s, run 49113274520); the read of
# the present chunks while storage is down; the polls of the outage.
HM_WAIT_S=${CUT_HM_WAIT_S:-90}
HM_OUTAGE_READ_S=${CUT_HM_OUTAGE_READ_S:-120}
HM_HOLD_S=${CUT_HM_HOLD_S:-15}
CHYDB_NAMED=${CHYDB_NAMED:-chydm chydl chydu chydh}
for r in $RECS; do
    [[ " $CHYDB_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || { echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; }
    command -v mkfs.xfs > /dev/null || { echo "$r needs mkfs.xfs (xfsprogs)" >&2; exit 64; }
done

# --- Shared by chydm, chydl, chydu and chydh. ---

# COURSE -> its kind.
hb_kind() {
    case $1 in
        chydm) echo outage ;;
        chydl) echo latency ;;
        chydu) echo upload ;;
        chydh) echo held ;;
        *) return 1 ;;
    esac
}
# KIND: whether this skyzfsd offers --hydrate (hooks.txt `ok`, or `missing
# --hydrate` and then 1); for outage, whether it offers HM_PLANT
# (plant.txt, `offered NAME` or `missing NAME`; the plain rounds run
# either way). A help that ends nonzero is the rig's error (hy_hooks).
hb_hooks() {
    hy_hooks plain || return 1
    [ "$1" = outage ] || return 0
    if grep -qE -- "--plant[^]]*(^|[^a-z-])${HM_PLANT}([^a-z-]|\$)" "$CDIR/help.txt"; then
        echo "offered $HM_PLANT" > "$CDIR/plant.txt"
    else
        echo "missing $HM_PLANT" > "$CDIR/plant.txt"
    fi
}
# F: the phase's base, head as node B reads it: its row (F-row.txt), the
# whole image read by the reader (F-base.tsv, .rc), the image kept at
# HB_IMG until hb_head_drop. A get or a read that fails is the rig's error.
hb_head() {
    local f=$1 rc=0
    HB_IMG=$WORK/chydb-head.img
    nodeb row > "$CDIR/$f-row.txt" 2> "$CDIR/$f-row.err" || rig_error "node B's row ($f) failed: $(tail -n 2 "$CDIR/$f-row.err")"
    rm -f "$HB_IMG"
    nodeb get --ref head --out "$HB_IMG" > "$CDIR/$f-base.get" 2>&1 \
        || rig_error "node B's get of head ($f) failed: $(tail -n 2 "$CDIR/$f-base.get")"
    lim "$HY_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$HB_IMG" "$CDIR/$f-base.tsv" --no-direct \
        > /dev/null 2> "$CDIR/$f-base.err" || rc=$?
    echo "$rc" > "$CDIR/$f-base.rc"
    [ "$rc" = 0 ] || rig_error "reading node B's image of head ($f) ended $rc: $(tail -n 2 "$CDIR/$f-base.err")"
}
hb_head_drop() { rm -f "${HB_IMG:?}"; }
# F N: chunk N of head's image into F-base-chunk-N.bin (once).
hb_base_chunk() {
    [ -e "$CDIR/$1-base-chunk-$2.bin" ] && return 0
    "$DD" if="$HB_IMG" of="$CDIR/$1-base-chunk-$2.bin" bs=1M skip="$2" count=1 status=none \
        || rig_error "copying chunk $2 of head ($1) failed"
}
# LABEL N: chunk N of the device read by O_DIRECT into LABEL.bin, the
# status in LABEL.rc.
hb_chunk() {
    local rc=0
    lim 60 "$DD" if="$DEV" of="$CDIR/$1.bin" bs=1M skip="$2" count=1 iflag=direct status=none \
        2> "$CDIR/$1.err" || rc=$?
    echo "$rc" > "$CDIR/$1.rc"
}
# LABEL BLOCK KIND: 4 KiB of random bytes (LABEL-wBLOCK.bin) written by
# O_DIRECT at BLOCK, in 60 s; `BLOCK KIND RC` added to LABEL-writes.tsv.
hb_write() {
    local rc=0
    head -c 4096 /dev/urandom > "$CDIR/$1-w$2.bin" || rig_error "reading /dev/urandom failed"
    lim 60 "$DD" if="$CDIR/$1-w$2.bin" of="$DEV" bs=4096 seek="$2" count=1 \
        oflag=direct conv=fsync,notrunc status=none 2>> "$CDIR/$1-writes.err" || rc=$?
    printf '%s\t%s\t%s\n' "$2" "$3" "$rc" >> "$CDIR/$1-writes.tsv"
}
# LABEL KEY MIN SECONDS: the status until its KEY is MIN or more, or its
# cache_hydrate is no longer running, for up to SECONDS; as hy_wait, the
# last status in LABEL-status.txt and LABEL-wait.tsv.
hb_until() {
    local label=$1 key=$2 min=$3 limit=$4 t0=$SECONDS st="" got=none v w
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        v=$(sed -n "s/^$key //p" <<< "$st" | head -n 1)
        w=$(sed -n 's/^cache_hydrate //p' <<< "$st" | head -n 1)
        if [[ $v =~ ^[0-9]+$ ]] && [ "$v" -ge "$min" ]; then got=$((SECONDS - t0)); break; fi
        [ -z "$w" ] || [ "$w" = running ] || break
        [ $((SECONDS - t0)) -lt "$limit" ] || break
        sleep 0.25
    done
    printf '%s\n' "$st" > "$CDIR/$label-status.txt"
    printf 'seconds\t%s\nlimit\t%s\n' "$got" "$limit" > "$CDIR/$label-wait.tsv"
}
# The course: as hy_course, with the rounds of KIND.
hb_course() {
    local kind
    CDIR=$RDIR/h
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    : > "$CDIR/rounds.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=hy_judged
    kind=$(hb_kind "$1") || rig_error "no course $1"
    echo "$kind" > "$CDIR/kind.txt"
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    HY_T=$((VDEV_MB / 2))
    HM_P=${HM_P:-$((VDEV_MB / 2))}
    if ! hb_hooks "$kind"; then
        log "$NAME: this skyzfsd lacks what the course needs: $(cat "$CDIR/hooks.txt")"
        return 0
    fi
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty-0.txt" || rig_error "reading $UNDER_PARAM failed"
    SERVE_ARGS=()
    kev_seed
    zfs_tune "$UNDER_PARAM" "$HY_D_LOW"
    cat "$ZFS_PARAMS/$UNDER_PARAM" > "$CDIR/dirty.txt" || rig_error "reading $UNDER_PARAM failed"
    [ "$(cat "$CDIR/dirty.txt")" = "$HY_D_LOW" ] \
        || rig_error "$UNDER_PARAM reads $(cat "$CDIR/dirty.txt") after it was set to $HY_D_LOW"
    hy_fs_up
    mkdir -p "$RUN"
    case $kind in
    outage)
        hb_head ext4
        hm_round ext4
        if grep -qx "offered $HM_PLANT" "$CDIR/plant.txt"; then hm_round ext4 "$HM_PLANT"; fi
        hb_head_drop
        hb_head xfs
        hm_round xfs
        hb_head_drop ;;
    latency) hl_course ;;
    upload) hu_course ;;
    held) hh_course ;;
    esac
    log "$NAME: every round's volume is stopped and detached"
    DAEMON_GONE=1
}

# --- chydm. ---

# F [PLANT]: round m (mc under PLANT).
hm_round() {
    local f=$1 l=$1-m plant=() part a0 fetched k b c chunks
    if [ -n "${2:-}" ]; then plant=(--plant "$2"); l=$1-mc; fi
    hy_begun "$l" "${2:-}"
    VOL=$(hy_fsdir "$f")/${l#"$f"-}
    hy_create "$l"
    hy_serve "$l-s1"
    hy_volume "$l-volume"
    mapfile -t part < <(seq 0 $((HM_P - 1)))
    hy_read "$l-part" "${part[@]}"
    lim 30 udevadm settle > /dev/null 2>&1 || true
    sleep 2
    hy_status "$l-rest.txt"
    hy_stop "$l-s1"
    a0=$((HM_P * 256))
    hy_serve "$l-s2" --hydrate="$HM_RATE" "${plant[@]}"
    hb_until "$l-lead" cache_hydrated $((a0 + HM_LEAD)) "$HM_LEAD_S"
    under_store down
    hy_wait "$l-waiting" cache_hydrate waiting "$HM_WAIT_S"
    # The present chunks while storage is down: before any write, so that
    # every one of them must read as head.
    HY_READ_S=$HM_OUTAGE_READ_S hy_read "$l-present" "${part[@]}"
    : > "$CDIR/$l-writes.tsv"
    hb_write "$l" $((HM_P * 256 / 2 + 1)) present
    hb_write "$l" $(((VDEV_MB - 3) * 256 + 1)) ahead
    fetched=$(sed -n 's/^cache_hydrate_fetched //p' "$CDIR/$l-waiting-status.txt" | head -n 1)
    if [[ $fetched =~ ^[0-9]+$ ]]; then
        for k in $(seq 0 $((HM_IN_FLIGHT - 1))); do
            b=$((a0 + fetched - HB_FETCH_BLOCKS / 2 - HB_FETCH_BLOCKS * k))
            [ "$b" -ge "$a0" ] || break
            hb_write "$l" "$b" asked
        done
    fi
    hy_poll "$l-outage" "$HM_HOLD_S"
    hy_status "$l-outage-end.txt"
    under_store up
    hy_poll "$l" "$HY_PROMOTE_S"
    hy_vfile "$l-vfile"
    hy_read "$l-read"
    chunks=$(cut -f 1 "$CDIR/$l-writes.tsv" | awk '{ print int($1 / 256) }' | sort -n -u)
    for c in $chunks; do hb_chunk "$l-chunk-$c" "$c"; hb_base_chunk "$f" "$c"; done
    hy_stop "$l-s2"
    hy_serve "$l-s3"
    sleep 1
    hy_status "$l-restart.txt"
    hy_vfile "$l-vfile-restart"
    hy_read "$l-restart-read"
    for c in $chunks; do hb_chunk "$l-restart-chunk-$c" "$c"; done
    hy_stop "$l-s3"
    hy_drop "$l"
}
rec_chydm() { hb_course chydm; }
