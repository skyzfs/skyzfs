# shellcheck shell=bash
# The cache rig's courses chyd, chydk and chydc (M3.7, hydration and
# promotion of a `cache` volume; docs/skyzfs-m3-notes.md, "M3.7: as built
# (PR 1, hydration and promotion ...)" and its list "What testing's rigs
# must build for M3.7"; N2's "Promotion (M3.7)"; the module docs of
# crates/skyzfs-local/src/inplace/hydrate.rs). cache_hyd_check.py (handed
# the courses by cache_check.py, the rig's CUT_CHECK) judges what they
# leave. Sourced by cut-record.sh after cache-rebase-record.sh; it uses
# cache-kevict-record.sh's seed (kev_seed), cache-record.sh's stop and
# verdicts (cache_stop, cache_verdict), cache-under-record.sh's store and
# bound words (under_store, UNDER_OPT, UNDER_GIVE_SED) and bound-record.sh's
# zfs_tune; called by name (rec_chyd, rec_chydk, rec_chydc).
#
# The base. A pool on the complete volume cut-NAME whose free blocks
# hold zpool initialize's pattern and whose zero chunks are filled
# (kev_seed, ckevict's), uploaded: head is then a base in which a block
# that reads as zeros is almost never right (the label chunks at each end
# keep their zeros). Each phase reads head through node B (`get`) into
# F-base.tsv (cache_kevict_check.py's reader: per 1 MiB chunk its SHA-256
# and its zero blocks), with node B's row (F-row.txt), and the chunk
# HY_T's bytes (F-base-chunk.bin): what every read of the phase is held
# against. zfs_dirty_data_max is lowered to HY_D_LOW after the seed (the
# least bound of a create is then small: round a's bound is what
# hydration needs). Each volume's directory is on a loop file system of
# the course's own, ext4 (phase ext4) and then XFS (phase xfs), each
# sized past the reserve, the walk's headroom and the volume.
#
# chyd (plain), in each phase F, two rounds:
#   a. A cache volume of head with a bound at what hydration needs (the
#      least bound, probed with --bound 4096; then a serve --hydrate at
#      that bound is refused and names what it needs: the volume is made
#      again at the larger), so that eviction, were it on, would evict.
#      Serve 1 (no --hydrate) imports the pool, writes a file and exports
#      it, and waits for the uploader to be idle with no cut held
#      (F-a-drain.txt): a cut committed, without which no chunk may be
#      evicted. It reads every chunk but the HY_ABSENT_MB before the last
#      (F-a-part.tsv: what the device must read there) and comes to
#      rest (F-a-rest.txt: cache_present_blocks P); it stops: the image is
#      then near its share of the bound, and holds chunks a pass could
#      evict. Head, moved by the cut, is read again (F-a-row.txt,
#      F-a-base.tsv): the round's base. The round is its phase's last. Serve 2
#      `--hydrate=HY_RATE_A` takes the device over; its status every
#      0.5 s until `cache_hydrate promoted` (F-a-polls.tsv), the volume
#      file and the directory (F-a-vfile.txt), the device read whole
#      (F-a-read.tsv), the status HY_SETTLE_S later (F-a-after.txt).
#      Serve 3, the restart, plain: its status, the volume file, the
#      device read whole (F-a-restart-read.tsv), the image's allocated
#      bytes and holes (F-a-holes.tsv).
#   c. A cache volume of head, unbounded. Serve 1 reads every chunk but
#      HY_T and stops. MinIO stopped; serve 2 `--hydrate`: the walk's
#      fetch of HY_T's first blocks cannot end; once the status says
#      `cache_hydrate waiting` (F-c-waiting-wait.tsv), the block
#      HY_T x 256 + HY_T_BLOCK is written whole by O_DIRECT with random
#      bytes (F-c-written.bin, F-c-write.rc) and the status read
#      (F-c-after-write.txt); MinIO back; the status until promoted
#      (F-c-polls.tsv); chunk HY_T read by O_DIRECT (F-c-chunk.bin), the
#      device read whole (F-c-read.tsv). Serve 3, the restart: the same
#      reads (F-c-restart-chunk.bin, F-c-restart-read.tsv).
# chydk (kill), in each phase F, a round for each point P of HY_POINTS:
#   a cache volume of head, unbounded; serve 1 `--hydrate=HY_RATE_K
#   --kill-at-promote P` (a test-hooks build) until it ends (F-P-kill.tsv:
#   how it ended and its status; F-P-armed.log); the volume file and the
#   directory (F-P-vfile-killed.txt); the restart in the same boot, plain,
#   which may be refused (F-P-restart.tsv, F-P-restart.log): its status,
#   the volume file, the device read whole (F-P-read.tsv). At new, then
#   serve 3 `--hydrate`: the status until promoted (F-new-promote-*), the
#   volume file (F-new-vfile-promote.txt).
# chydc (planted), phase ext4 only, one round a plant (`serve --plant
#   NAME`, test hooks), each on the serve that hydrates: round c under
#   hydrate-overwrites, the round of new under promote-map-first (on the
#   armed serve), round a under hydrate-evicts. A plant this skyzfsd's
#   help does not offer is recorded (`missing NAME` in plant.txt) and its
#   round not run.
#
# A daemon whose help offers no --hydrate (or, for chydk and chydc, no
# --kill-at-promote) is recorded in hooks.txt and nothing is run.
#
# Its files are in DIR/h: kind.txt, hooks.txt, help.txt, plant.txt
# (chydc), size.txt, rounds.tsv (each round begun: LABEL and its plant),
# dirty-0.txt, dirty.txt, fs-size.tsv, fs-ext4.txt, fs-xfs.txt, the
# seed's (cache_seed's and kev_seed's), each phase's and round's (above;
# a serve's standard error is LABEL.log, its first status LABEL-start.txt;
# a create's LABEL-create.log; a round a's bound F-a-bound.tsv), store.log
# and store.tsv, verdicts.tsv, rig-error.txt (the rig's own error, if any).
#
# The names this file uses that cut-record.sh, cache-record.sh,
# cache-under-record.sh, bound-record.sh and cache-kevict-record.sh set
# are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

# --- The daemon's words (M3.7, #271). Fix them here and in
# cache_hyd_check.py together. ---
HY_PLANTS="hydrate-evicts hydrate-overwrites promote-map-first"
HY_POINTS=${CUT_HY_POINTS:-new rename sync remove}
# The refusal of --hydrate at a bound too small: what it needs, on the
# words with their whitespace made single spaces.
HY_NEEDS_SED='s/.*hydrating it needs \([0-9][0-9]*\) bytes.*/\1/p'

# --- The course's own figures. ---
HY_D_LOW=${CUT_HY_D_LOW:-$((16 << 20))}
# Round a: the chunks at the end that serve 1 leaves absent (16 of 512:
# the image comes to 97 % of its share, which is the volume's size at a
# bound of what hydration needs, and serve 1's own passes take it to
# 90 % and no lower, so that the walk soon takes it past the 95 % where a
# pass begins; with 64 chunks read it reached 95 % only in the walk's last
# seconds), and the walk's rate (MiB a second): slow enough that the
# uploader's start check allows eviction while the walk is under way.
HY_ABSENT_MB=${CUT_HY_ABSENT_MB:-16}
HY_RATE_A=${CUT_HY_RATE_A:-1}
# The kill rounds' rate.
HY_RATE_K=${CUT_HY_RATE_K:-64}
# The chunk round c writes into, and its block there.
HY_T_BLOCK=1
# How long a walk has to be promoted; for the status to say waiting; for
# an armed serve to reach its point; a whole read; after a promotion.
HY_PROMOTE_S=${CUT_HY_PROMOTE_S:-300}
HY_WAIT_S=${CUT_HY_WAIT_S:-60}
HY_KILL_S=${CUT_HY_KILL_S:-300}
HY_READ_S=${CUT_HY_READ_S:-900}
HY_SETTLE_S=${CUT_HY_SETTLE_S:-10}
# Each loop file system's room past the reserve and four volumes.
HY_FS_MARGIN_MB=${CUT_HY_FS_MARGIN_MB:-1024}
HY_EXT4=$WORK/chyd-ext4
HY_XFS=$WORK/chyd-xfs
# The status keys of a poll, in its columns.
HY_POLL_KEYS="cache_hydrate cache_hydrated cache_hydrate_total cache_hydrate_fetched cache_hydrate_filled cache_present_blocks cache_filled cache_evicted cache_passes upload_eviction cache_used_image"
HY_K=1
for r in $RECS; do
    [[ " $CHYD_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || { echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; }
    command -v mkfs.xfs > /dev/null || { echo "$r needs mkfs.xfs (xfsprogs)" >&2; exit 64; }
done

# COURSE -> its kind.
hy_kind() {
    case $1 in
        chyd) echo plain ;;
        chydk) echo kill ;;
        chydc) echo planted ;;
        *) return 1 ;;
    esac
}
# The time in ms since the epoch, from bash's clock (#253).
hy_now() { local t=${EPOCHREALTIME/[^0-9]/}; echo $((10#$t / 1000)); }
# FILE: the status into DIR/h/FILE.
hy_status() {
    timeout 30 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" > "$CDIR/$1" 2>&1 || true
}
# The phase F's file system's mount point.
hy_fsdir() { if [ "$1" = ext4 ]; then echo "$HY_EXT4"; else echo "$HY_XFS"; fi; }
# Whether this skyzfsd offers what the course KIND needs (hooks.txt `ok`,
# or `missing WHAT`, and then 1), and for planted each plant (plant.txt,
# `offered NAME` or `missing NAME`). A help that ends nonzero is the rig's
# error.
hy_hooks() {
    local rc=0 p
    timeout 30 "$SKYZFSD" help > "$CDIR/help.txt" 2>&1 || rc=$?
    if [ "$rc" != 0 ] || ! grep -q 'skyzfsd' "$CDIR/help.txt"; then
        rig_error "skyzfsd help ended $rc, or with no usage: $(tail -n 2 "$CDIR/help.txt")"
    fi
    if ! grep -qF -- '--hydrate[=MIB]' "$CDIR/help.txt"; then
        echo "missing --hydrate" > "$CDIR/hooks.txt"; return 1
    fi
    if [ "$1" != plain ] && ! grep -qF -- '--kill-at-promote new|rename|sync|remove' "$CDIR/help.txt"; then
        echo "missing --kill-at-promote" > "$CDIR/hooks.txt"; return 1
    fi
    echo ok > "$CDIR/hooks.txt"
    [ "$1" = planted ] || return 0
    : > "$CDIR/plant.txt"
    for p in $HY_PLANTS; do
        if grep -qE -- "--plant[^]]*(^|[^a-z-])${p}([^a-z-]|\$)" "$CDIR/help.txt"; then
            echo "offered $p" >> "$CDIR/plant.txt"
        else
            echo "missing $p" >> "$CDIR/plant.txt"
        fi
    done
    grep -q '^offered ' "$CDIR/plant.txt"
}
# NAME: whether plant.txt offers it.
hy_offered() { grep -qx "offered $1" "$CDIR/plant.txt"; }
# The two file systems, on loop devices of files under WORK, and
# anything left of an earlier run taken down first.
hy_fs_down() {
    local d l _i
    for d in "$HY_EXT4" "$HY_XFS"; do
        for _i in 1 2 3 4 5; do
            mountpoint -q "$d" 2>/dev/null || break
            umount "$d" 2>/dev/null || umount -l "$d" 2>/dev/null || true
        done
        for l in $(losetup -n -O NAME -j "$d.img" 2>/dev/null); do losetup -d "$l" 2>/dev/null || true; done
        rm -f "$d.img"
    done
}
# Each sized from zfs_dirty_data_max as it is now: the reserve (3 x it in
# whole 4 MiB regions) twice (the walk's headroom is the reserve again, at
# least 64 MiB), four volumes and HY_FS_MARGIN_MB; the figures in
# fs-size.tsv.
hy_fs_up() {
    local d mkfs loop dirty reserve_mb fs_mb
    dirty=$(cat "$ZFS_PARAMS/$UNDER_PARAM" 2>/dev/null) || dirty=""
    [[ $dirty =~ ^[0-9]+$ ]] || rig_error "$UNDER_PARAM cannot be read: the loop file systems cannot be sized"
    reserve_mb=$(( (3 * dirty + (4 << 20) - 1) / (4 << 20) ))
    reserve_mb=$((reserve_mb * 4))
    fs_mb=$((2 * reserve_mb + 64 + 4 * VDEV_MB + HY_FS_MARGIN_MB))
    printf 'dirty_data_max\t%s\nreserve_mb\t%s\nfs_mb\t%s\n' "$dirty" "$reserve_mb" "$fs_mb" > "$CDIR/fs-size.tsv"
    hy_fs_down
    AFTER_DETACH=hy_fs_down
    for d in "$HY_EXT4" "$HY_XFS"; do
        if [ "$d" = "$HY_EXT4" ]; then mkfs=(mkfs.ext4 -q -F); else mkfs=(mkfs.xfs -q -f); fi
        truncate -s "${fs_mb}M" "$d.img"
        loop=$(losetup --find --show "$d.img") || rig_error "no loop device for $d.img"
        "${mkfs[@]}" "$loop" > /dev/null 2>&1 || rig_error "${mkfs[0]} of $loop failed"
        mkdir -p "$d"
        mount "$loop" "$d" || rig_error "mounting $loop at $d failed"
        findmnt -n -o FSTYPE,SOURCE,OPTIONS --target "$d" > "$CDIR/fs-${d##*-}.txt"
    done
}
# LABEL [BOUND]: a cache volume of head at VOL (unbounded, or BOUND).
hy_create() {
    local b=()
    [ -z "${2:-}" ] || b=("$UNDER_OPT" "$2")
    rm -rf "${VOL:?}" "$VOL.ready"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "${b[@]}" \
        > "$CDIR/$1-create.log" 2>&1 \
        || rig_error "skyzfsd create of the cache volume ($1) failed: $(tail -n 2 "$CDIR/$1-create.log")"
}
# LABEL ARGS...: serve K (the next) of the volume at VOL with ARGS, as
# serve_start (a serve that ends before it is ready is a verdict and the
# rig's error); its first status as LABEL-start.txt.
hy_serve() {
    local label=$1
    shift
    HY_K=$((HY_K + 1))
    SERVE_ARGS=("$@")
    serve_start "$HY_K"
    cp "$RDIR/status-start-$HY_K.txt" "$CDIR/$label-start.txt" 2>/dev/null || true
}
# LABEL ARGS...: as hy_serve, but an end before it is ready is recorded and
# not the rig's error: LABEL.tsv says `outcome ready` (DEV its device) or
# `outcome ended` and `status RC` (1 then), and LABEL.log keeps the ended
# serve's standard error.
hy_try() {
    local label=$1 _i d kind
    shift
    HY_K=$((HY_K + 1))
    SERVE_LOG=$RDIR/serve-$HY_K.log
    : > "$VOL.ready"
    : > "$SERVE_LOG"
    "$SKYZFSD" serve --dir "$VOL" --run-dir "$RUN" "$@" --request-log "$RDIR/requests.tsv" > "$VOL.ready" 2> "$SERVE_LOG" &
    SERVE_PID=$!
    DEV=""
    for _i in $(seq 1 480); do
        d=$(sed -n 's/^ready \(\/dev\/ublkb[0-9]*\)$/\1/p' "$VOL.ready" | head -n 1)
        kind=$(sed -n 's/.*serving device [0-9]* (\(taken over\|added\)).*/\1/p' "$SERVE_LOG" | head -n 1)
        if [ -n "$d" ] && [ -b "$d" ] && [ -n "$kind" ]; then
            DEV=$d
            printf '%s\t%s\n' "$SERVE_PID" "${kind/ /-}" >> "$RDIR/instances.tsv"
            printf 'outcome\tready\n' > "$CDIR/$label.tsv"
            return 0
        fi
        if ! kill -0 "$SERVE_PID" 2>/dev/null; then
            SERVE_RC=unknown
            serve_end 5 || true
            SERVE_PID=""
            printf 'outcome\tended\nstatus\t%s\n' "$SERVE_RC" > "$CDIR/$label.tsv"
            cp "$SERVE_LOG" "$CDIR/$label.log"
            return 1
        fi
        sleep 0.25
    done
    rig_error "skyzfsd serve ($label) was neither ready nor ended in 120 s: $(tail -n 2 "$SERVE_LOG")"
}
# LABEL: the serve running stopped with SIGTERM (a verdict where it does
# not end 0), its standard error kept as LABEL.log.
hy_stop() {
    cache_stop "$HY_K"
    cp "$SERVE_LOG" "$CDIR/$1.log" 2>/dev/null || true
}
# LABEL: the volume's device deleted and its directory removed.
hy_drop() {
    lim 60 "$SKYZFSD" detach --dir "$VOL" --run-dir "$RUN" > "$CDIR/$1-detach.log" 2>&1 \
        || rig_error "skyzfsd detach ($1) failed: $(tail -n 2 "$CDIR/$1-detach.log")"
    rm -rf "${VOL:?}" "$VOL.ready"
}
# LABEL [CHUNK...]: the device read by O_DIRECT (cache_kevict_check.py's
# reader) into LABEL.tsv, its status in LABEL.rc (124: not done in
# HY_READ_S).
hy_read() {
    local label=$1 rc=0
    shift
    lim "$HY_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$DEV" "$CDIR/$label.tsv" "$@" \
        > /dev/null 2> "$CDIR/$label.err" || rc=$?
    echo "$rc" > "$CDIR/$label.rc"
}
# LABEL: chunk HY_T of the device read by O_DIRECT into LABEL.bin, the
# status in LABEL.rc.
hy_chunk() {
    local rc=0
    lim 60 "$DD" if="$DEV" of="$CDIR/$1.bin" bs=1M skip="$HY_T" count=1 iflag=direct status=none \
        2> "$CDIR/$1.err" || rc=$?
    echo "$rc" > "$CDIR/$1.rc"
}
# LABEL: the volume file and the directory's names (cache_hyd_check.py
# --vfile) into LABEL.txt.
hy_vfile() {
    python3 -I "$HERE/cache_hyd_check.py" --vfile "$VOL" "$CDIR/$1.txt" 2> "$CDIR/$1.err" \
        || rig_error "reading the volume file ($1) failed: $(tail -n 2 "$CDIR/$1.err")"
}
# LABEL: `skyzfsd volume` of the serve running into LABEL.txt.
hy_volume() {
    timeout 30 "$SKYZFSD" volume --dir "$VOL" --run-dir "$RUN" > "$CDIR/$1.txt" 2>&1 || true
}
# LABEL KEY VALUE SECONDS: the status until its KEY is VALUE, for up to
# SECONDS; the last status read in LABEL-status.txt, and LABEL-wait.tsv
# says how long it took (seconds none where it did not come).
hy_wait() {
    local label=$1 key=$2 want=$3 limit=$4 t0=$SECONDS st="" got=none
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        if [ "$(sed -n "s/^$key //p" <<< "$st" | head -n 1)" = "$want" ]; then got=$((SECONDS - t0)); break; fi
        [ $((SECONDS - t0)) -lt "$limit" ] || break
        sleep 0.5
    done
    printf '%s\n' "$st" > "$CDIR/$label-status.txt"
    printf 'seconds\t%s\nlimit\t%s\n' "$got" "$limit" > "$CDIR/$label-wait.tsv"
}
# LABEL SECONDS: the status every 0.5 s (HY_POLL_KEYS, a row each, in
# LABEL-polls.tsv) until it says cache_hydrate promoted or stopped, for up
# to SECONDS; the last status in LABEL-status.txt, LABEL-wait.tsv as
# hy_wait's with the last word.
hy_poll() {
    local label=$1 limit=$2 t0=$SECONDS st="" got=none w="" k row
    printf 'ms\t%s\n' "${HY_POLL_KEYS// /$'\t'}" > "$CDIR/$label-polls.tsv"
    while :; do
        st=$(timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>&1) || st=""
        row=$(hy_now)
        for k in $HY_POLL_KEYS; do row+=$'\t'$(sed -n "s/^$k //p" <<< "$st" | head -n 1); done
        printf '%s\n' "$row" >> "$CDIR/$label-polls.tsv"
        w=$(sed -n 's/^cache_hydrate //p' <<< "$st" | head -n 1)
        if [ "$w" = promoted ] || [ "$w" = stopped ]; then got=$((SECONDS - t0)); break; fi
        [ $((SECONDS - t0)) -lt "$limit" ] || break
        sleep 0.5
    done
    printf '%s\n' "$st" > "$CDIR/$label-status.txt"
    printf 'seconds\t%s\nword\t%s\nlimit\t%s\n' "$got" "${w:-none}" "$limit" > "$CDIR/$label-wait.tsv"
}
# F: the phase's base, head as node B reads it: its row (F-row.txt), the
# whole image read by the reader (F-base.tsv, .rc), chunk HY_T's bytes
# (F-base-chunk.bin). A get that fails is the rig's error.
hy_base() {
    local f=$1 img=$WORK/chyd-head.img rc=0
    nodeb row > "$CDIR/$f-row.txt" 2> "$CDIR/$f-row.err" || rig_error "node B's row ($f) failed: $(tail -n 2 "$CDIR/$f-row.err")"
    rm -f "$img"
    nodeb get --ref head --out "$img" > "$CDIR/$f-base.get" 2>&1 \
        || rig_error "node B's get of head ($f) failed: $(tail -n 2 "$CDIR/$f-base.get")"
    lim "$HY_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$img" "$CDIR/$f-base.tsv" --no-direct \
        > /dev/null 2> "$CDIR/$f-base.err" || rc=$?
    echo "$rc" > "$CDIR/$f-base.rc"
    "$DD" if="$img" of="$CDIR/$f-base-chunk.bin" bs=1M skip="$HY_T" count=1 status=none \
        || rig_error "copying chunk $HY_T of head ($f) failed"
    rm -f "$img"
    [ "$rc" = 0 ] || rig_error "reading node B's image of head ($f) ended $rc: $(tail -n 2 "$CDIR/$f-base.err")"
}
# LABEL: a bounded cache volume at VOL at the bound hydration needs: the
# least bound (the create's refusal of --bound 4096), then a serve
# --hydrate there, whose refusal names what it needs; made again at the
# larger. A serve that is not refused (the least holds every block) is
# stopped and the volume made again at the least. LABEL-bound.tsv: least,
# needed, bound.
hy_bounded() {
    local label=$1 rc=0 least needed bound
    rm -rf "${VOL:?}" "$VOL.ready"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$UNDER_OPT" 4096 \
        > "$CDIR/$label-probe.log" 2>&1 || rc=$?
    least=$(tr -s ' \t\n' ' ' < "$CDIR/$label-probe.log" | sed -n "$UNDER_GIVE_SED" | head -n 1)
    [ -n "$least" ] || rig_error "the create's refusal of $UNDER_OPT 4096 ($rc) named no least bound: $(tail -n 2 "$CDIR/$label-probe.log")"
    hy_create "$label-least" "$least"
    if hy_try "$label-needs" --hydrate; then
        needed=$least
        hy_stop "$label-needs"
        hy_drop "$label-needs"
    else
        needed=$(tr -s ' \t\n' ' ' < "$CDIR/$label-needs.log" | sed -n "$HY_NEEDS_SED" | head -n 1)
        [ -n "$needed" ] || rig_error "serve --hydrate at the least bound $least ended $(sed -n 's/^status\t//p' "$CDIR/$label-needs.tsv") and named no need: $(tail -n 2 "$CDIR/$label-needs.log")"
    fi
    bound=$(( needed > least ? needed : least ))
    printf 'least\t%s\nneeded\t%s\nbound\t%s\n' "$least" "$needed" "$bound" > "$CDIR/$label-bound.tsv"
    hy_create "$label" "$bound"
}
# LABEL PLANT: a round begun, in rounds.tsv.
hy_begun() { printf '%s\t%s\n' "$1" "${2:--}" >> "$CDIR/rounds.tsv"; log "$NAME: round $1${2:+ under --plant $2}"; }

# --- The rounds. ---

# F [PLANT]: round a (the walk, the promotion, the restart; bounded).
hy_round_a() {
    local f=$1 l=$1-a plant=() part
    [ -z "${2:-}" ] || plant=(--plant "$2")
    hy_begun "$l" "${2:-}"
    VOL=$(hy_fsdir "$f")/a
    hy_bounded "$l"
    hy_serve "$l-s1"
    hy_volume "$l-volume"
    # A cut committed: until a volume's first commit its intent map names
    # every region, and no chunk of it may be evicted (run 49108673940:
    # cache_evictable 0, nothing evicted under hydrate-evicts).
    kev_nudge "$l"
    drain "$l-drain.txt" idle 1
    mv "$RDIR/$l-drain.txt" "$CDIR/"
    # Every chunk but the HY_ABSENT_MB before the last: the last holds the
    # labels the export wrote after the cut, which the check takes from
    # this read and not from head.
    mapfile -t part < <(seq 0 $((VDEV_MB - HY_ABSENT_MB - 2)))
    part+=("$((VDEV_MB - 1))")
    hy_read "$l-part" "${part[@]}"
    lim 30 udevadm settle > /dev/null 2>&1 || true
    sleep 2
    hy_status "$l-rest.txt"
    hy_stop "$l-s1"
    # Head moved with the cut: the round's base is read again.
    hy_base "$l"
    hy_serve "$l-s2" --hydrate="$HY_RATE_A" "${plant[@]}"
    hy_poll "$l" "$HY_PROMOTE_S"
    hy_vfile "$l-vfile"
    hy_read "$l-read"
    sleep "$HY_SETTLE_S"
    hy_status "$l-after.txt"
    hy_stop "$l-s2"
    hy_serve "$l-s3"
    sleep 1
    hy_status "$l-restart.txt"
    hy_vfile "$l-vfile-restart"
    hy_read "$l-restart-read"
    python3 -I "$HERE/cache_hyd_check.py" --holes "$VOL/home.img" "$CDIR/$l-holes.tsv" 2> "$CDIR/$l-holes.err" || true
    hy_stop "$l-s3"
    hy_drop "$l"
}
# F [PLANT]: round c (a write into a block while the walk's fetch of it
# is under way).
hy_round_c() {
    local f=$1 l=$1-c plant=() rc=0 part
    [ -z "${2:-}" ] || plant=(--plant "$2")
    hy_begun "$l" "${2:-}"
    VOL=$(hy_fsdir "$f")/c
    hy_create "$l"
    hy_serve "$l-s1"
    hy_volume "$l-volume"
    # Every chunk but HY_T: the walk then finds HY_T alone absent.
    mapfile -t part < <(seq 0 $((VDEV_MB - 1)) | grep -vx "$HY_T")
    hy_read "$l-part" "${part[@]}"
    lim 30 udevadm settle > /dev/null 2>&1 || true
    sleep 2
    hy_status "$l-rest.txt"
    hy_stop "$l-s1"
    under_store down
    hy_serve "$l-s2" --hydrate "${plant[@]}"
    hy_wait "$l-waiting" cache_hydrate waiting "$HY_WAIT_S"
    head -c 4096 /dev/urandom > "$CDIR/$l-written.bin" || rig_error "reading /dev/urandom failed"
    lim 60 "$DD" if="$CDIR/$l-written.bin" of="$DEV" bs=4096 seek=$((HY_T * 256 + HY_T_BLOCK)) count=1 \
        oflag=direct conv=fsync,notrunc status=none 2> "$CDIR/$l-write.err" || rc=$?
    echo "$rc" > "$CDIR/$l-write.rc"
    hy_status "$l-after-write.txt"
    under_store up
    hy_poll "$l" "$HY_PROMOTE_S"
    hy_chunk "$l-chunk"
    hy_vfile "$l-vfile"
    hy_read "$l-read"
    hy_stop "$l-s2"
    hy_serve "$l-s3"
    sleep 1
    hy_status "$l-restart.txt"
    hy_chunk "$l-restart-chunk"
    hy_read "$l-restart-read"
    hy_stop "$l-s3"
    hy_drop "$l"
}
# F P [PLANT]: the round of the kill at P (the armed serve with PLANT).
hy_round_k() {
    local f=$1 p=$2 l=$1-$2 plant=() _i how=hook
    [ -z "${3:-}" ] || plant=(--plant "$3")
    hy_begun "$l" "${3:-}"
    VOL=$(hy_fsdir "$f")/k-$p
    hy_create "$l"
    if hy_try "$l-armed" --hydrate="$HY_RATE_K" --kill-at-promote "$p" "${plant[@]}"; then
        for _i in $(seq 1 $((HY_KILL_S * 4))); do kill -0 "$SERVE_PID" 2>/dev/null || break; sleep 0.25; done
        if kill -0 "$SERVE_PID" 2>/dev/null; then
            how=rig
            hy_status "$l-rig.txt"
            kill -9 "$SERVE_PID" 2>/dev/null || true
        fi
        serve_end 10 || rig_error "the armed serve ($l) did not end 10 s after its kill"
    else
        how=early
    fi
    printf 'status\t%s\nhow\t%s\n' "$SERVE_RC" "$how" > "$CDIR/$l-kill.tsv"
    cp "$SERVE_LOG" "$CDIR/$l-armed.log"
    SERVE_PID=""
    hy_vfile "$l-vfile-killed"
    if hy_try "$l-restart"; then
        sleep 1
        hy_status "$l-restart-status.txt"
        hy_vfile "$l-vfile-restart"
        hy_read "$l-read"
        hy_stop "$l-restart"
        if [ "$p" = new ]; then
            hy_serve "$l-promote-s" --hydrate
            hy_poll "$l-promote" 120
            hy_vfile "$l-vfile-promote"
            hy_stop "$l-promote-s"
        fi
    fi
    hy_drop "$l"
}
# MESSAGE: the rig failed in a round (cut-record.sh's ON_RIG_ERROR): the
# message in DIR/h/rig-error.txt, and the check judges what was done, so
# that each round not reached reads ERROR and each verdict found so far is
# kept; the recording ends 1 where the check found one, else 2.
hy_judged() {
    local rc=0
    printf '%s\n' "$1" > "$CDIR/rig-error.txt"
    [ "$CHECK" != none ] || return 2
    # shellcheck disable=SC2086 # CHECK is a command line
    $CHECK "$NAME" "$RDIR" - - $((VDEV_MB << 20)) || rc=$?
    printf '%s\tchecked\texit %s\n' "$NAME" "$rc" >> "$OUT/recordings.tsv"
    [ "$rc" = 1 ] && return 1
    return 2
}
hy_course() {
    local kind f p
    CDIR=$RDIR/h
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    : > "$CDIR/rounds.tsv"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=hy_judged
    kind=$(hy_kind "$1") || rig_error "no course $1"
    echo "$kind" > "$CDIR/kind.txt"
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    HY_T=$((VDEV_MB / 2))
    if ! hy_hooks "$kind"; then
        # begin() left the seed's volume served: end() stops it, and the
        # check says what is missing.
        log "$NAME: this skyzfsd lacks what the course needs: $(cat "$CDIR/hooks.txt") $(cat "$CDIR/plant.txt" 2>/dev/null | tr '\n' ' ')"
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
    plain)
        # Round a commits a cut, which moves head: it is each phase's last.
        for f in ext4 xfs; do hy_base "$f"; hy_round_c "$f"; hy_round_a "$f"; done ;;
    kill)
        for f in ext4 xfs; do hy_base "$f"; for p in $HY_POINTS; do hy_round_k "$f" "$p"; done; done ;;
    planted)
        hy_base ext4
        if hy_offered hydrate-overwrites; then hy_round_c ext4 hydrate-overwrites; fi
        if hy_offered promote-map-first; then hy_round_k ext4 new promote-map-first; fi
        if hy_offered hydrate-evicts; then hy_round_a ext4 hydrate-evicts; fi ;;
    esac
    # Every round stopped its serves and deleted its device: no daemon is
    # left for end() to stop.
    log "$NAME: every round's volume is stopped and detached"
    DAEMON_GONE=1
}
rec_chyd() { hy_course chyd; }
rec_chydk() { hy_course chydk; }
rec_chydc() { hy_course chydc; }
