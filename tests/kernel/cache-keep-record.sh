# shellcheck shell=bash
# The cache rig's courses of `rebase --keep-local` (M3.10;
# docs/skyzfs-m3-notes.md, "M3.10 plan: rebase --keep-local", "The rig
# courses testing must build", and "M3.10 part 1: as built", #285):
# kkeep, kkeep-blocks, kkeep-kills, kkeep-refuse, kkeep-rule and
# kkeep-cost. cache_keep_check.py (handed the courses by cache_check.py,
# the rig's CUT_CHECK) judges what they leave in DIR/k; its docstring
# names each file and the pin that reads it. Sourced by cut-record.sh after
# cache-rebase-record.sh, whose helpers it uses (rb_refuse, rb_wait,
# rb_wait_at_least, rb_nb, rb_head, rb_move, rb_read, rb_read_head,
# rb_files, rb_detach, rb_serve, rb_swap_kill, rb_start_13, rb_status,
# rb_fs_size), with cache-record.sh's seed and stop (cache_seed,
# cache_stop, cache_verdict) and cache-under-record.sh's store
# (under_store, UNDER_OPT, UNDER_GIVE_SED). Called by name (rec_kkeep,
# rec_kkeep-blocks, ...: bash takes a `-` in a function's name).
#
# #285 is the daemon's part: `skyzfsd rebase --keep-local`; #286 the
# agent's `rebase --keep-local`. kkeep's dry run and keep go through the
# agent, as an operator runs them; the other courses drive skyzfsd
# itself, with the pool exported and the device detached
# (`--pool-exported`, the operator's form), for its kill points and
# plants, which only skyzfsd has. The agent's own refusals are recorded
# where its help offers `--keep-local` (features.txt; the check says
# WAITING otherwise).
#
# Each course begins with the seed (cache_seed, with one 4 KiB block of
# random bytes written raw at KP_AT_H, in the boot area ZFS never touches,
# before its last export: the old base's own content there), copied to
# the ref snap/kp-s1, and the volume's directories on an ext4 file system
# of the rig's own (a loop device of a file under WORK, sized past the
# daemon's reserve as crebase's). A volume of the course is a fresh cache
# volume of head (`create --cache-of-head`); node B then commits onto head
# (rb_move, a block of 0x5a at an offset the course names), so that the
# volume's first serve stops for want of a descent; the pool is imported,
# written and synced until a cut is held (LABEL-wait.tsv on cuts_held),
# exported, and the device read whole with its misses passed through
# (`scrub running=yes` on the daemon's socket, publish_agent.py raw,
# told again every KP_TELL_S while the read runs: nothing fetched is
# stored, so the keep still has blocks to fetch; LABEL-passed.tsv, and a
# read that filled a block is the rig's error). Then the serve is stopped
# (SIGTERM), the device detached, and the present map's header read
# (cache_keep_check.py --header).
#
# 1. kkeep: the control cycle (`--plant keep-base-early`), then the
#    course's own, each on a volume of S1's: the dry run (kk_dry_run, a
#    refusal: its directory read before and after), node B's read of H
#    (kk-head), the keep (keep.*), the header and files after it; served:
#    the device read whole (kk-read); with the store down, the pool
#    imported, its files and its snapshot kk1 read (pool-after,
#    snap-after), a scrub, a write, the export; the store up and the first
#    upload seen alone (kk-first-wait.tsv on uploaded), the drain,
#    node B's log (log.txt); the serve stopped; node B's log from H, by a
#    ref made while head was H (snap/kk-h: rolled back to it and then to
#    where head was, h-log.txt); volume-name.txt and snap.txt for node B's
#    import. The control's: ctl-base-early-{stop-read,keep,read}.
# 2. kkeep-blocks: zfs_dirty_data_max lowered (as ckevict, so that a
#    bound below the volume is allowed), the least bound probed, each
#    volume bounded at the least plus KP_BOUND_EXTRA. The three blocks are
#    the course's own (KP_B_H, KP_B_BOTH, KP_B_HOLE, kp_blocks_at): at the
#    middle of the volume, h_only and hole in one region of the intent map
#    (4 MiB) and both in another, away from region 0, which every group
#    names (its labels), so that eviction may take them where a defect
#    lets it; the seed's block is written raw at KP_B_H too. Each volume
#    first commits a cut (serve kb0: its regions named since then are the
#    few it writes after), then node B commits onto head three times (h1
#    at KP_B_H, h2 at KP_B_BOTH, h at KP_B_HOLE); the rig writes its own
#    random block at KP_B_BOTH through the device in the stop. blocks.tsv:
#    each block's want (node B's read of S1 at KP_B_H and KP_B_HOLE, the
#    rig's block at KP_B_BOTH) and head's (node B's read of H). After the keep, a serve with MinIO up until the
#    status says eviction allowed, then MinIO stopped KP_EVICT_S, so that
#    the whole first cut cannot commit while the passes run, and started
#    again: the three blocks read (blocks-evict-read.tsv) and the status
#    (kb-evict-status.txt) at once; then the blocks again
#    (blocks-read.tsv) and the device whole (kb-read.tsv, against the
#    stop's read, kb-want.tsv). Eviction's hand walks the present map's
#    slots in order and the bound is the least plus 16 MiB, so that most
#    of the image is evicted where the intent map lets it (run
#    49265771388: with every region named, as a volume that never
#    committed a cut has, nothing was evictable and the control
#    keep-evict-early was not seen). Controls first: keep-evict-early (its
#    evict phase), keep-base-early (its blocks read), each on a volume of
#    S1's with the same blocks; then the course's own.
# 3. kkeep-kills (its own job): a volume of KP_KILLS_MB a point. For each
#    point of KP_KILLS (KILLS in the check), on a fresh volume of head:
#    the stop (header-kx_S-stop.tsv, kx_S-stop-read.tsv, the pool's files
#    in kx_S-pool.sha256), the keep killed at the point (kx_S_kill), a
#    start (kx_S_start, 13), before R3 the abort (kx_S_abort, its header
#    and files) and a serve (kx_S-abort-wait.tsv on no_descent) with the
#    pool copied out (kx_S-copyout.*), at R3 or past it the abort refused
#    (kx_S_abort); before R3 the keep then killed at the point again
#    (kx_S_kill2, files-kx_S-resume.txt: the begun record the re-run takes
#    up) and a re-run onto another head (kx_S_other_onto, KP_OTHER_ONTO:
#    2, nothing changed); the re-run (kx_S_rerun; after the record's removal a refusal
#    with 12) and the device read whole in a serve (kx_S-read).
#    At `abort`: a keep killed at begun, the abort killed at its point,
#    a start, the abort again, a serve and a copy-out. kills.txt: the
#    points run. Then K2 on demand (k2): a keep killed at fetch:1, the
#    old base's commit object deleted from the bucket (k2-removed.rc),
#    the re-run (k2_rerun, 17), its files and header; and the control,
#    the same with `--plant keep-copies-first` (ctl-copies-first-k2*).
#    Deleting the old base breaks it for good: these run last.
# 4. kkeep-refuse: one volume, its refusals in turn (each with the
#    directory read before and after): kr_held (served), kr_not_cache (a
#    complete volume), kr_both, kr_head_moved (onto the head of a dry run,
#    then node B's commit), kr_no_space (a filler file leaving the file
#    system less free than the dry run's free_needed_bytes:
#    kr_no_space-fs.tsv and kr_no_space-dry.out), the control
#    (`--plant keep-no-refusal`, ctl-refuse-*.sha256; then the filler
#    removed and the keep aborted), kr_enospc (a keep killed at fetch:1,
#    a filler leaving KP_ENOSPC_LEFT_MB, the re-run: 18 inside K2 with the
#    record kept; the filler removed and the keep aborted), kr_other_mode
#    (a keep killed at begun, then a discard; aborted), kr_abort_past (a
#    keep killed at copies, then the abort; the re-run ends it), and
#    kr_lock (the volume's lock held by the rig with no server: 5);
#    through the agent (#286), with serve kr1 live: ka_held (15),
#    kr_under_way (1: record ag2 holds a publish under way, made on serve
#    kr0 with the store down), and with the pool imported kr_imported
#    (14), then the order 8, 6, 1, 14 where two hold: ka_order_under_way
#    (1 before 14), ka_order_corrupt (record ag3 corrupt: 6 before 14),
#    ka_order_held (ag3's directory locked by the rig: 8 before 6); after
#    kr_lock, kr_abort_under_way (a keep killed at begun, then the agent's
#    abort with ag2's publish under way: not refused, 0; ag2's record is
#    this volume's); before kr_enospc's kill its dry run (kr_enospc-dry,
#    the absent bytes the filler must leave short); kr_old_base last
#    (node B's commit, the old base's commit object deleted, the keep:
#    17 at K0). The agent's are recorded where its help offers
#    `--keep-local` (features.txt).
# 5. kkeep-rule: the keep onto H (ru_keep), node B's commit again
#    (ru-moved), a serve that must stop again (ru-wait); the keep onto
#    that head (ru2_keep), the ref snap/ru-h2, a serve killed at swap:1
#    (rb_swap_kill, ru-kill.tsv, serve-ru.log), node B's row and its
#    rollback to snap/ru-h2 (ru-killed-row.txt, ru-rolled.txt), a serve
#    that must judge head_moved and upload nothing (ru2-wait.tsv,
#    ru2-end-status.txt, ru2-row-after.txt). No control: the narrow rule
#    widened is a unit test's defect only (check.rs), with no --plant.
# 6. kkeep-cost (its own job; INFO only): for 1 and 8 GiB (the second
#    seed a volume of its own, cut-NAME-8g), idle and under a writer: the
#    keep (kc_ROW_keep.err holds its batch lines), a serve, the pool
#    imported, the writer where there is one, and the status
#    KP_COST_STOP_S after the serve was ready (kc_ROW-status.txt,
#    kc_ROW-time.tsv).
#
# The names this file uses that cut-record.sh, cache-record.sh,
# cache-under-record.sh and cache-rebase-record.sh set are not visible to
# the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# skz_plain_create (tests/lib/skz-plain.sh): the choice of encryption of
# a create with --endpoint. Sourced here too, so that a test that sources
# this file alone has it.
# shellcheck source=tests/lib/skz-plain.sh
. "$(dirname "${BASH_SOURCE[0]}")/../lib/skz-plain.sh"

# --- The courses' figures. ---
# The offsets of node B's commits and of the rig's own block: in ZFS's
# boot area (512 KiB to 4 MiB), which no pool reads or writes, past what
# a probe of the device at its start reads ahead.
KP_AT_H=$((3 << 20))
KP_AT_BOTH=$(((3 << 20) + (256 << 10)))
KP_AT_HOLE=$(((3 << 20) + (512 << 10)))
# How often the pass-through is told again while a read runs (the daemon
# ends it 90 s after the last `yes`).
KP_TELL_S=${CUT_KP_TELL_S:-30}
# A keep's run, each: its limit.
KP_KEEP_S=${CUT_KP_KEEP_S:-1800}
# The first cut after a keep, which is whole: its wait.
KP_FIRST_S=${CUT_KP_FIRST_S:-900}
# kkeep-blocks: zfs_dirty_data_max while it runs, and the bound past the
# least; how long MinIO is down while the passes run.
KP_D_LOW=${CUT_KP_D_LOW:-$((16 << 20))}
KP_BOUND_EXTRA=${CUT_KP_BOUND_EXTRA:-$((16 << 20))}
KP_EVICT_S=${CUT_KP_EVICT_S:-20}
KP_ALLOWED_S=${CUT_KP_ALLOWED_S:-120}
# kkeep-refuse: what the filler leaves for ENOSPC inside K2.
KP_ENOSPC_LEFT_MB=${CUT_KP_ENOSPC_LEFT_MB:-8}
# kkeep-cost: the fixed stop, and the second seed's size.
KP_COST_STOP_S=120
KP_COST_8G_MB=8192
# The points of kkeep-kills, in the keep's order (the check's KILLS).
# A head no keep is begun onto, for the re-run that names another.
KP_OTHER_ONTO=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
KP_KILLS="record begun fetch:1 firm batch:1 copies token rebased removed abort"
# The plants (the check's PLANTS).
KP_PLANTS="keep-base-early keep-evict-early keep-copies-first keep-no-refusal"
# The kill points' words, as the help names them.
KP_KILL_WORDS="record begun fetch firm batch copies token rebased removed abort"
KP_FS=$WORK/ckeep-fs
# kkeep-blocks' three blocks (kp_blocks_at sets them for that course).
KP_B_H=$KP_AT_H
KP_B_BOTH=$KP_AT_BOTH
KP_B_HOLE=$KP_AT_HOLE
# The volumes of kkeep-kills (a point each) and of kkeep-cost's 1 GiB rows.
KP_KILLS_MB=${CUT_KP_KILLS_MB:-256}
KP_COST_1G_MB=1024
KP_STOP_MB=${CUT_KP_STOP_MB:-8}
for r in $RECS; do
    [[ " $CKEEP_NAMED " == *" $r "* ]] || continue
    [ "$UPLOAD" = 1 ] || { echo "$r needs CUT_UPLOAD=1" >&2; exit 64; }
    [ -n "$S3_DOWN" ] && [ -n "$S3_UP" ] || { echo "$r needs CUT_S3_DOWN and CUT_S3_UP" >&2; exit 64; }
    command -v mkfs.ext4 > /dev/null || { echo "$r needs mkfs.ext4" >&2; exit 64; }
    command -v curl > /dev/null || { echo "$r needs curl" >&2; exit 64; }
    [ -x "${CUT_AGENT:-}" ] || { echo "$r needs CUT_AGENT, the agent's binary (its help says what it offers)" >&2; exit 64; }
done

# --- Helpers. ---

# skyzfsd's keep of the volume at VOL, with ARGS.
kp_skz() { "$SKYZFSD" rebase --dir "$VOL" --run-dir "$RUN" --keep-local --pool-exported "$@"; }
# N ARGS: the agent's rebase of the volume at VOL, its record in
# WORK/ckeep-agN (made where missing), with ARGS (the kind among them).
kp_agent() {
    local d=$WORK/ckeep-ag$1
    shift
    mkdir -p "$d"
    skz_plain_agent "$CUT_AGENT" "$@"
    "$CUT_AGENT" rebase --volume "$VOL" --run "$RUN" --device "$DEV" --pool "$POOL" --dir "$d" \
        --skyzfsd "$SKYZFSD" "$@" "${SKZ_PLAIN_AGENT[@]}"
}
# N SECONDS: a publish by the agent of record WORK/ckeep-agN, within
# SECONDS (agN-publish.*), and the record after it (agN-record.txt).
kp_publish() {
    local rc=0
    mkdir -p "$WORK/ckeep-ag$1"
    timeout $(($2 + 300)) "$CUT_AGENT" publish --volume "$VOL" --run "$RUN" --device "$DEV" --pool "$POOL" \
        --dir "$WORK/ckeep-ag$1" --limit-s "$2" > "$CDIR/ag$1-publish.out" 2> "$CDIR/ag$1-publish.err" || rc=$?
    echo "$rc" > "$CDIR/ag$1-publish.rc"
    timeout 60 "$CUT_AGENT" record --dir "$WORK/ckeep-ag$1" > "$CDIR/ag$1-record.txt" 2>&1 || true
}
# skyzfsd's abort of the keep begun at VOL, with ARGS.
# ARGS: kkeep's keep as an operator runs it: through the agent (its
# record in WORK/ckeep-agkk), or skyzfsd's own where the agent offers no
# --keep-local (a build from before #286).
kp_keeper() {
    if kp_offered agent:keep-local; then kp_agent kk --keep-local "$@"; else kp_skz "$@"; fi
}
kp_abort() { "$SKYZFSD" rebase --dir "$VOL" --run-dir "$RUN" --keep-local --abort --yes "$@"; }
# LABEL COMMAND...: a run that may change the directory: its line in
# LABEL.cmd, its output in LABEL.out and LABEL.err, its status in
# LABEL.rc (124: not ended in KP_KEEP_S).
kp_run() {
    local label=$1 rc=0
    shift
    printf '%s\n' "$*" > "$CDIR/$label.cmd"
    lim "$KP_KEEP_S" "$@" > "$CDIR/$label.out" 2> "$CDIR/$label.err" || rc=$?
    echo "$rc" > "$CDIR/$label.rc"
    log "$NAME: $label ended $rc"
}
# LABEL WANT: kp_run's status, and the rig's error where it is not WANT.
kp_rc_is() {
    [ "$(cat "$CDIR/$1.rc")" = "$2" ] || rig_error "$1 ended $(cat "$CDIR/$1.rc"), not $2: $(tail -n 2 "$CDIR/$1.err")"
}
# LABEL: the present map's header with its marks into DIR/k/header-LABEL.tsv.
kp_header() {
    python3 -I "$HERE/cache_keep_check.py" --header "$VOL/present.map" "$CDIR/header-$1.tsv" \
        2> "$CDIR/header-$1.err" || true
}
# FILE -> the base in DIR/k/FILE (a header).
kp_base() { awk '$1 == "base" { print $2; exit }' "$CDIR/$1"; }
# LABEL: every file of the pool, by name, with its SHA-256, into
# DIR/k/LABEL.sha256 (the snapshots' directory is not listed).
kp_pool_sums() {
    (cd "$MNT" && find . -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) > "$CDIR/$1.sha256" 2>&1 \
        || echo "kp_pool_sums failed" >> "$CDIR/$1.sha256"
}
# The socket of the volume at VOL (skyzfs-control's socket_path: the run
# directory's v-DEV-INODE of the volume's directory, in hex), so that a
# socket a killed serve left is not taken for it.
kp_sock() { printf '%s/v-%x-%x/control' "$RUN" "$(stat -c %d "$VOL")" "$(stat -c %i "$VOL")"; }
# yes|no LABEL: `scrub running=yes|no` on the volume's socket; the answer
# in DIR/k/LABEL-tell.txt; nonzero where the daemon did not echo it.
kp_send() {
    local out rc=0
    out=$(printf 'skyzfs-control ?\nscrub running=%s\n' "$1" \
        | python3 -I "$HERE/publish_agent.py" raw "$(kp_sock)" "$CDIR/agent.tsv" "$2" 2>> "$CDIR/agent.err") || rc=$?
    printf '%s\n' "$out" > "$CDIR/$2-tell.txt"
    [ "$rc" = 0 ] && [[ $out == *"scrub running=$1"* ]]
}
# yes|no LABEL: kp_send, and one the daemon did not take is the rig's error.
kp_tell() {
    kp_send "$1" "$2" || rig_error "the daemon did not take scrub running=$1: $(tr '\n' ' ' < "$CDIR/$2-tell.txt")"
}
# KEY FILE: the status's KEY in DIR/k/FILE.
kp_key() { sed -n "s/^$1 //p" "$CDIR/$2" 2>/dev/null | head -n 1; }
# LABEL: the device read whole with its misses passed through: the
# status before and after (LABEL-pass-pre.txt, LABEL-pass-post.txt),
# the figures in LABEL-passed.tsv; a read that filled a block is the
# rig's error (the keep would have less to fetch than the course says).
kp_read_passed() {
    local label=$1 teller
    rb_status "$label-pass-pre"
    kp_tell yes "$label-yes"
    # Told again in the background: by kp_send, so that no rig error is
    # taken in a subshell, its output away from the recorder's.
    ( exec > /dev/null 2>&1; while sleep "$KP_TELL_S"; do kp_send yes "$label-again" || true; done ) &
    teller=$!
    rb_read "$label"
    pkill -P "$teller" 2>/dev/null || true
    kill "$teller" 2>/dev/null || true
    wait "$teller" 2>/dev/null || true
    kp_tell no "$label-no"
    rb_status "$label-pass-post"
    printf 'filled_before\t%s\nfilled_after\t%s\npassed_before\t%s\npassed_after\t%s\n' \
        "$(kp_key cache_filled "$label-pass-pre.txt")" "$(kp_key cache_filled "$label-pass-post.txt")" \
        "$(kp_key cache_passed "$label-pass-pre.txt")" "$(kp_key cache_passed "$label-pass-post.txt")" \
        > "$CDIR/$label-passed.tsv"
    [ "$(cat "$CDIR/$label.rc")" = 0 ] || rig_error "the passed read $label ended $(cat "$CDIR/$label.rc")"
    [ "$(kp_key cache_filled "$label-pass-pre.txt")" = "$(kp_key cache_filled "$label-pass-post.txt")" ] \
        || rig_error "the passed read $label filled blocks: $(tr '\n' ' ' < "$CDIR/$label-passed.tsv")"
}
# NAME HELP: whether the kill point NAME is in the help's --kill-at-rebase lines.
kp_kill_offered() { grep -- '--kill-at-rebase' "$2" | grep -qE -- "(\[--kill-at-rebase |\|)$1(:N)?(\||\])"; }
# The helps (help-skyzfsd.txt, help-skyzfs-agent.txt) and what they offer
# into features.txt (the check's names); a help that ends nonzero or with
# no usage is the rig's error.
kp_features() {
    local bin rc w p sk=$CDIR/help-skyzfsd.txt ag=$CDIR/help-skyzfs-agent.txt
    for bin in skyzfsd skyzfs-agent; do
        rc=0
        if [ "$bin" = skyzfsd ]; then timeout 30 "$SKYZFSD" help > "$sk" 2>&1 || rc=$?
        else timeout 30 "$CUT_AGENT" help > "$ag" 2>&1 || rc=$?; fi
        if [ "$rc" != 0 ] || ! grep -q "$bin" "$CDIR/help-$bin.txt"; then
            rig_error "$bin help ended $rc, or with no usage: $(tail -n 2 "$CDIR/help-$bin.txt")"
        fi
    done
    {
        if grep -q -- '--keep-local' "$sk"; then echo "offered skyzfsd:keep-local"; else echo "missing skyzfsd:keep-local"; fi
        if grep -q -- 'keep-local' "$ag"; then echo "offered agent:keep-local"; else echo "missing agent:keep-local"; fi
        if grep -q -- '--keep-local --abort' "$sk"; then echo "offered abort"; else echo "missing abort"; fi
        for w in $KP_KILL_WORDS; do
            if kp_kill_offered "$w" "$sk"; then echo "offered kill:$w"; else echo "missing kill:$w"; fi
        done
        for p in $KP_PLANTS; do
            if grep -qE -- "--plant[^]]*(^|[^a-z-])${p}([^a-z-]|\$)" "$sk"; then echo "offered plant:$p"
            else echo "missing plant:$p"; fi
        done
    } > "$CDIR/features.txt"
}
# NAME -> whether features.txt offers NAME.
kp_offered() { grep -qx "offered $1" "$CDIR/features.txt"; }
# The file system of the volumes: ext4 on a loop device of a file under
# WORK, sized as crebase's (rb_fs_size: past the reserve, four times the
# volume), or MB where given.
kp_fs_down() {
    local l _i
    for _i in 1 2 3 4 5; do
        mountpoint -q "$KP_FS" 2>/dev/null || break
        umount "$KP_FS" 2>/dev/null || umount -l "$KP_FS" 2>/dev/null || true
    done
    for l in $(losetup -n -O NAME -j "$KP_FS.img" 2>/dev/null); do losetup -d "$l" 2>/dev/null || true; done
    rm -f "$KP_FS.img"
}
kp_fs_up() {
    local loop fs_mb=${1:-} reserve_mb
    if [ -z "$fs_mb" ]; then
        # The keep asks for the volume whole, its copies' bound (a 256th
        # of it, 256 MiB at least) and its state, plus the reserve and
        # the headroom (the reserve again): crebase's size, with the
        # reserve and two volumes more (run 49260636389: 1 GiB needed
        # 11374678016 bytes, crebase's size gave 9564237824).
        rb_fs_size
        reserve_mb=$(sed -n 's/^reserve_mb\t//p' "$CDIR/fs-size.tsv")
        fs_mb=$(($(sed -n 's/^fs_mb\t//p' "$CDIR/fs-size.tsv") + reserve_mb + 2 * VDEV_MB + 1024))
        echo "keep_fs_mb	$fs_mb" >> "$CDIR/fs-size.tsv"
    fi
    kp_fs_down
    AFTER_DETACH=kp_fs_down
    truncate -s "${fs_mb}M" "$KP_FS.img"
    loop=$(losetup --find --show "$KP_FS.img") || rig_error "no loop device for $KP_FS.img"
    # No blocks reserved for root (-m 0): the daemon runs as root, and the
    # filler leaves what df says is free to others (run 49277216808: the
    # keep with 8 MiB left ended 0, in ext4's 5 % kept for root).
    mkfs.ext4 -q -F -m 0 "$loop" > /dev/null 2>&1 || rig_error "mkfs.ext4 of $loop failed"
    mkdir -p "$KP_FS"
    mount "$loop" "$KP_FS" || rig_error "mounting $loop at $KP_FS failed"
    findmnt -n -o FSTYPE,SOURCE,OPTIONS --target "$KP_FS" > "$CDIR/fs.txt"
}
# The bytes free on the volumes' file system.
kp_free() { df -B1 --output=avail "$KP_FS" | tail -n 1 | tr -d ' '; }
# LABEL BYTES: a filler file leaving BYTES free (none where it cannot);
# what was left in DIR/k/LABEL-fs.tsv (`free BYTES`).
kp_fill() {
    local free=$(($(kp_free) - $2))
    rm -f "$KP_FS/filler"
    [ "$free" -le 0 ] || fallocate -l "$free" "$KP_FS/filler" || rig_error "fallocate of $free bytes failed"
    printf 'free\t%s\nwanted\t%s\n' "$(kp_free)" "$2" > "$CDIR/$1-fs.tsv"
}
kp_unfill() { rm -f "$KP_FS/filler"; }
# The seed (cache_seed), with KP_AT_H's block written raw on the seed's
# device before its export (WORK/ckeep-h.blk), at KP_B_H as well where
# that is another, and the ref snap/kp-s1.
kp_seed() {
    dd if=/dev/urandom of="$WORK/ckeep-h.blk" bs=4096 count=1 status=none
    dd if=/dev/urandom of="$WORK/ckeep-both.blk" bs=4096 count=1 status=none
    eval "kp_export_pool() $(declare -f export_pool | sed 1d)"
    export_pool() {
        kp_raw "$WORK/ckeep-h.blk" "$KP_AT_H"
        [ "$KP_B_H" = "$KP_AT_H" ] || kp_raw "$WORK/ckeep-h.blk" "$KP_B_H"
        kp_export_pool
    }
    cache_seed
    eval "export_pool() $(declare -f kp_export_pool | sed 1d)"
    rb_nb s1-ref.txt copy-ref --ref head --to snap/kp-s1 || rig_error "node B could not copy head to snap/kp-s1"
    rb_nb s1-row.txt row
}
# FILE OFFSET: FILE's 4 KiB written raw at OFFSET on DEV.
kp_raw() {
    dd if="$1" of="$DEV" bs=4096 seek=$(($2 / 4096)) count=1 oflag=direct conv=notrunc,fsync status=none \
        || rig_error "writing $1 at $2 on $DEV failed"
}
# LABEL [ARGS]: a fresh cache volume of head at KP_FS/vol-LABEL (VOL),
# the one before it removed; ARGS for its create.
kp_volume() {
    local label=$1
    shift
    [ -z "${VOL:-}" ] || [[ $VOL != "$KP_FS"/* ]] || rm -rf "${VOL:?}" "$VOL.ready"
    mkdir -p "$RUN"
    VOL=$KP_FS/vol-$label
    rm -rf "${VOL:?}" "$VOL.ready"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}" "$@"
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$@" \
        > "$CDIR/create-$label.log" 2>&1 \
        || rig_error "skyzfsd create of $label failed: $(tail -n 2 "$CDIR/create-$label.log")"
    echo "$VOL" > "$CDIR/volume-$label.txt"
}
# LABEL K: serve K of the volume (stopped for want of a descent), the
# pool imported, KP_STOP_MB written in files and synced until a cut is
# held (LABEL-wait.tsv), with the pool's files after (LABEL-pool.sha256)
# and the pool exported.
kp_stop() {
    local label=$1 k=$2
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "$k"
    import_pool
    rb_write "kp-$label" "$KP_STOP_MB"
    z 60 zpool sync "$POOL"
    rb_wait_at_least "$label" cuts_held 1 "$RB_WAIT_S"
    kp_pool_sums "$label-pool"
    export_pool
}
# K: serve K stopped (SIGTERM), its log kept, its device detached.
kp_down() {
    cache_stop "$1"
    cp "$SERVE_LOG" "$CDIR/serve-$1.log" 2>/dev/null || true
    rb_detach "$1"
}
# LABEL: the ref snap/LABEL made of head.
kp_ref() { rb_nb "$1-ref.txt" copy-ref --ref head --to "snap/$1" || rig_error "node B could not copy head to snap/$1"; }
# LABEL: head rolled back to S1 (snap/kp-s1). The refs row still names
# the commit before the rollback, so a volume made onto head now could
# never commit a cut (head's commit not the row's: upload_checked
# head_moved, run 49288173105): node B commits onto it once more, in the
# boot area, so that the row names head again (LABEL-row-moved.txt).
kp_rollback() {
    rb_nb "$1-rolled.txt" rollback --snapshot kp-s1 || rig_error "node B's rollback to kp-s1 ended $(cat "$CDIR/$1-rolled.txt.rc")"
}
# LABEL: after kp_rollback, the row made to name head's commit, as a
# writer that rolled back would write it (set-row STATE:NUMBER:GROUP names
# the commit head holds; CACHE_FOREIGN_STATE, as cache-record.sh's node B
# writes it), guarded by the row read (LABEL-row.txt): LABEL-set.txt.
# A rollback swaps head and leaves the row naming the commit from before
# it, and the upload check then judges every cut of a fresh volume of head
# head_moved (check.rs, as kkeep-rule pins): run 49300997915's kb0 serves
# uploaded nothing in 900 s.
kp_row_head() {
    local cut
    rb_nb "$1-row.txt" row
    cut=$(rb_rowcut "$1-row.txt")
    [ -n "$cut" ] || rig_error "node B's row after the rollback names no cut: $(tr '\t\n' '  ' < "$CDIR/$1-row.txt")"
    rb_nb "$1-set.txt" set-row --row "$CACHE_FOREIGN_STATE:1:$(( ${cut##*:} + 1000 ))" --expect-row "$cut" \
        || rig_error "node B could not make the row name head: $(tr '\t\n' '  ' < "$CDIR/$1-set.txt")"
}
# LABEL BASE: the old base BASE's commit object deleted from the bucket
# (its key found in the bucket's listing, CUT_S3_LIST; the delete and a
# read after it by S3's own API, signed with the keys of the
# environment). LABEL.rc: 0 where it is gone.
kp_rm_base() {
    local label=$1 base=$2 key code rc=0 sig
    sig=(--aws-sigv4 "aws:amz:${AWS_REGION:-us-east-1}:s3" --user "${AWS_ACCESS_KEY_ID:-}:${AWS_SECRET_ACCESS_KEY:-}")
    lim 600 bash -c "$S3_LIST" > "$CDIR/$label-list.txt" 2> "$CDIR/$label-list.err" || rc=$?
    key=$(kp_commit_key "$CDIR/$label-list.txt" "$base")
    echo "${key:-none}" > "$CDIR/$label-key.txt"
    if [ -z "$key" ]; then
        rc=3
    else
        curl -s -o /dev/null -X DELETE "${sig[@]}" "$S3_ENDPOINT/$S3_BUCKET/$key" || rc=$?
        code=$(curl -s -o /dev/null -w '%{http_code}' "${sig[@]}" "$S3_ENDPOINT/$S3_BUCKET/$key") || code=none
        echo "$code" > "$CDIR/$label-code.txt"
        [ "$code" = 404 ] || rc=4
    fi
    echo "$rc" > "$CDIR/$label.rc"
    log "$NAME: the old base $base deleted: $rc"
}
# LISTING BASE -> the key of BASE's commit object in MinIO's data
# directory listing (`BUCKET/KEY/xl.meta` or `BUCKET/KEY`); a name not
# under BUCKET is not the bucket's.
kp_commit_key() {
    awk -v b="$2" -v bk="$S3_BUCKET" '{
        p = $0; sub(/\/xl\.meta$/, "", p); sub(/\/$/, "", p)
        if (index(p, bk "/") == 1 && p ~ ("/commit/" b "$")) { print substr(p, length(bk) + 2); exit }
    }' "$1"
}
# FILE LABEL [direct]: three blocks (KP_B_H, KP_B_BOTH, KP_B_HOLE) read from FILE,
# `NAME OFFSET SHA` into DIR/k/LABEL.tsv.
kp_blocks() {
    local file=$1 label=$2 n off flag=()
    [ "${3:-}" = direct ] && flag=(iflag=direct)
    : > "$CDIR/$label.tsv"
    for n in h_only both hole; do
        case $n in h_only) off=$KP_B_H ;; both) off=$KP_B_BOTH ;; hole) off=$KP_B_HOLE ;; esac
        printf '%s\t%s\t%s\n' "$n" "$off" \
            "$(dd if="$file" bs=4096 skip=$((off / 4096)) count=1 "${flag[@]}" status=none | sha256sum | cut -d' ' -f1)" \
            >> "$CDIR/$label.tsv"
    done
}
# LABEL: node B's read of head, its three blocks into DIR/k/LABEL.tsv.
kp_head_blocks() {
    local f=$WORK/ckeep-head.img
    rm -f "$f"
    rb_nb "$1.get" get --ref head --out "$f" || rig_error "node B could not read head ($1)"
    kp_blocks "$f" "$1"
    rm -f "$f"
}
# The course's end: no daemon left to stop (end() skips it).
kp_end() { DAEMON_GONE=1; }

# --- kkeep. ---

# PREFIX [PLANT]: a cycle of kkeep on a volume of S1's.
kp_kkeep_cycle() {
    local p=$1 plant=() h sr=kk-stop-read
    [ -z "${2:-}" ] || plant=(--plant "$2")
    [ -z "$p" ] || sr=${p}stop-read
    [ "$KP_CYCLES" = 0 ] || kp_rollback "${p}s1"
    KP_CYCLES=$((KP_CYCLES + 1))
    kp_volume "${p}kk"
    rb_move "${p}h" "$KP_AT_H"
    h=$(rb_head "${p}h-moved.txt")
    [ -n "$p" ] || kp_ref kk-h
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "${p}kk1"
    import_pool
    rb_write "kk-a" "$KP_STOP_MB"
    z 60 zfs snapshot "$POOL@kk1"
    rb_write "kk-b" "$KP_STOP_MB"
    z 60 zpool sync "$POOL"
    rb_wait_at_least "${p}kk-stop" cuts_held 1 "$RB_WAIT_S"
    rb_write "kk-c" 2
    if [ -z "$p" ]; then
        kp_pool_sums pool-before
        (cd "$MNT/.zfs/snapshot/kk1" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
            > "$CDIR/snap-before.sha256" 2>&1 || true
        echo kk1 > "$CDIR/snap.txt"
    fi
    export_pool
    kp_read_passed "$sr"
    kp_down "${p}kk1"
    kp_header "${p}stop"
    if [ -n "$p" ]; then
        kp_run "${p}keep" kp_skz --onto "$h" --yes "${plant[@]}"
        SERVE_ARGS=(--lease-ttl-s 300)
        rb_serve "${p}kk2"
        rb_read "${p}read"
        kp_down "${p}kk2"
        return 0
    fi
    # As an operator runs it: the dry run, then the keep.
    rb_refuse kk_dry_run kp_keeper
    rb_read_head kk-head
    kp_run keep kp_keeper --onto "$h" --yes
    kp_header kept
    rb_files kept
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve kk2
    rb_read kk-read
    # The first upload seen alone: the store down while the pool is
    # imported, read, scrubbed, written and exported, so that the cuts of
    # those syncs are held and replaced; then the store up with the pool
    # exported, so that the newest cut goes up and none comes after it.
    # Read after the steps with the store up, or watched from the serve's
    # start, the status had two uploads within 5 s, a whole and a delta
    # (runs 49314467810 and 49323605367); a raw write and its flush make
    # no cut, a ZFS sync does (run 49326180470: writes 1, flushes 1,
    # cuts 0).
    under_store down
    import_pool
    kp_pool_sums pool-after
    (cd "$MNT/.zfs/snapshot/kk1" && find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) \
        > "$CDIR/snap-after.sha256" 2>&1 || true
    local rc=0
    lim 900 zpool scrub -w "$POOL" > "$CDIR/scrub.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/scrub.rc"
    lim 60 zpool status "$POOL" > "$CDIR/scrub-status.txt" 2>&1 || true
    rb_write kk-d 4
    z 60 zpool sync "$POOL"
    export_pool
    under_store up
    rb_wait_at_least kk-first uploaded 1 "$KP_FIRST_S"
    drain kk-rest.txt idle 1
    mv "$RDIR/kk-rest.txt" "$CDIR/"
    rb_nb log.txt log || true
    kp_down kk2
    kp_ref kk-end
    rb_nb h-rolled.txt rollback --snapshot kk-h || rig_error "node B's rollback to kk-h ended $(cat "$CDIR/h-rolled.txt.rc")"
    rb_nb h-log.txt log || true
    rb_nb end-rolled.txt rollback --snapshot kk-end || rig_error "node B's rollback to kk-end ended $(cat "$CDIR/end-rolled.txt.rc")"
    echo "cut-$NAME" > "$CDIR/volume-name.txt"
}
kp_kkeep() {
    KP_CYCLES=0
    if kp_offered plant:keep-base-early; then kp_kkeep_cycle ctl-base-early- keep-base-early; fi
    kp_kkeep_cycle ""
}

# --- kkeep-blocks. ---

# kkeep-blocks' blocks: at the volume's middle, on a region of 4 MiB,
# h_only and hole in one region, both in the next but one.
kp_blocks_at() {
    KP_B_H=$(( ((VDEV_MB << 20) / 2) & ~((4 << 20) - 1) ))
    KP_B_HOLE=$((KP_B_H + (512 << 10)))
    KP_B_BOTH=$((KP_B_H + (8 << 20)))
    printf 'h_only\t%s\nboth\t%s\nhole\t%s\n' "$KP_B_H" "$KP_B_BOTH" "$KP_B_HOLE" > "$CDIR/blocks-at.tsv"
}
# The least bound the node allows, probed; the bound into bound.txt.
kp_bound() {
    local rc=0 least
    rm -rf "${WORK:?}/ckeep-probe"
    skz_plain_create "$SKYZFSD" "${CACHE_CREATE[@]}"
    timeout 180 "$SKYZFSD" create --dir "$WORK/ckeep-probe" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${CACHE_CREATE[@]}" "${SKZ_PLAIN_CREATE[@]}" "$UNDER_OPT" 4096 \
        > "$CDIR/probe.out" 2> "$CDIR/probe.err" || rc=$?
    echo "$rc" > "$CDIR/probe.rc"
    rm -rf "${WORK:?}/ckeep-probe"
    least=$(cat "$CDIR/probe.out" "$CDIR/probe.err" | tr -s ' \t\n' ' ' | sed -n "$UNDER_GIVE_SED" | head -n 1)
    [ -n "$least" ] || rig_error "the create's refusal of $UNDER_OPT 4096 named no least bound: $(tail -n 2 "$CDIR/probe.err")"
    echo "$least" > "$CDIR/least.txt"
    KP_BOUND=$((least + KP_BOUND_EXTRA))
    echo "$KP_BOUND" > "$CDIR/bound.txt"
    [ "$KP_BOUND" -lt $((VDEV_MB << 20)) ] || rig_error "the bound $KP_BOUND is not below the volume's $((VDEV_MB << 20)) bytes"
}
# LABEL: after a keep, a serve whose first whole cut cannot commit while
# the passes run: MinIO up until eviction is allowed (LABEL-allowed-*),
# then stopped KP_EVICT_S, started again, and at once the three blocks
# (LABEL-blocks-read.tsv) and the status (LABEL-evict-status.txt).
kp_evict_phase() {
    local label=$1
    SERVE_ARGS=(--lease-ttl-s 300)
    serve_start "$label-ev"
    rb_wait "$label-allowed" upload_eviction allowed "$KP_ALLOWED_S"
    under_store down
    sleep "$KP_EVICT_S"
    under_store up
    kp_blocks "$DEV" "$label-blocks-read" direct
    rb_status "$label-evict-status"
}
# PREFIX [PLANT]: a cycle of kkeep-blocks on a volume of S1's.
kp_blocks_cycle() {
    local p=$1 plant=() h
    [ -z "${2:-}" ] || plant=(--plant "$2")
    if [ "$KP_CYCLES" != 0 ]; then
        kp_rollback "${p}s1"
        kp_row_head "${p}s1-row"
    fi
    KP_CYCLES=$((KP_CYCLES + 1))
    kp_volume "${p}kb" "$UNDER_OPT" "$KP_BOUND"
    kp_head_blocks "${p}base-blocks"
    # A cut committed first: the intent map then names only the regions
    # written after it.
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "${p}kb0"
    import_pool
    rb_write "kb-0" 2
    z 60 zpool sync "$POOL"
    rb_wait_at_least "${p}kb0-cut" uploaded 1 "$KP_FIRST_S"
    export_pool
    kp_down "${p}kb0"
    rb_move "${p}h1" "$KP_B_H"
    rb_move "${p}h2" "$KP_B_BOTH"
    rb_move "${p}h" "$KP_B_HOLE"
    h=$(rb_head "${p}h-moved.txt")
    kp_head_blocks "${p}head-blocks"
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "${p}kb1"
    [ -n "$p" ] || cp "$CDIR/status-start-kb1.txt" "$CDIR/kb-serve-status.txt"
    kp_raw "$WORK/ckeep-both.blk" "$KP_B_BOTH"
    import_pool
    rb_write kb-a "$KP_STOP_MB"
    z 60 zpool sync "$POOL"
    rb_wait_at_least "${p}kb-stop" cuts_held 1 "$RB_WAIT_S"
    export_pool
    kp_read_passed "${p}kb-want"
    kp_down "${p}kb1"
    kp_header "${p}stop"
    # The table: S1's blocks at h_only and hole, the rig's at both;
    # head's from node B's read of H.
    paste <(cut -f 1,2 "$CDIR/${p}base-blocks.tsv") \
        <(awk -F '\t' -v w="$(sha256sum < "$WORK/ckeep-both.blk" | cut -d' ' -f1)" '{ print ($1 == "both" ? w : $3) }' \
            "$CDIR/${p}base-blocks.tsv") \
        <(cut -f 3 "$CDIR/${p}head-blocks.tsv") > "$CDIR/${p}blocks.tsv"
    kp_run "${p}keep" kp_skz --onto "$h" --yes "${plant[@]}"
    case $p in
        ctl-base-early-)
            SERVE_ARGS=(--lease-ttl-s 300)
            rb_serve "${p}kb2"
            kp_blocks "$DEV" "${p}blocks-read" direct
            kp_down "${p}kb2" ;;
        ctl-evict-early-)
            kp_evict_phase ctl-evict-early
            kp_down ctl-evict-early-ev ;;
        *)
            kp_evict_phase kb
            mv "$CDIR/kb-blocks-read.tsv" "$CDIR/blocks-evict-read.tsv"
            kp_blocks "$DEV" blocks-read direct
            rb_read kb-read
            kp_down kb-ev ;;
    esac
}
kp_kkeep_blocks() {
    KP_CYCLES=0
    zfs_tune "$UNDER_PARAM" "$KP_D_LOW"
    kp_bound
    if kp_offered plant:keep-evict-early; then kp_blocks_cycle ctl-evict-early- keep-evict-early; fi
    if kp_offered plant:keep-base-early; then kp_blocks_cycle ctl-base-early- keep-base-early; fi
    kp_blocks_cycle ""
}

# --- kkeep-kills. ---

# P -> its phase (the check's KILLS).
kp_phase() {
    case $1 in
        record|begun|fetch:*|firm|batch:*) echo before_r3 ;;
        copies|token|rebased) echo r3_on ;;
        removed) echo "done" ;;
        abort) echo abort ;;
        *) return 1 ;;
    esac
}
# S: a fresh volume of head in the stop, read whole passed through, its
# device detached: header-S-stop.tsv, S-stop-read.tsv, S-pool.sha256;
# KP_H the head node B made.
kp_kill_ready() {
    local s=$1
    kp_volume "$s"
    rb_move "$s-h" "$KP_AT_H"
    KP_H=$(rb_head "$s-h-moved.txt")
    kp_stop "$s-stop" "$s-1"
    mv "$CDIR/$s-stop-pool.sha256" "$CDIR/$s-pool.sha256"
    kp_read_passed "$s-stop-read"
    kp_down "$s-1"
    kp_header "$s-stop"
}
# S: before R3, or at the abort's point: the abort, its header and
# files, a serve that stops (S-abort-wait.tsv) with the pool imported
# read-only and copied out.
kp_aborted() {
    local s=$1 rc=0 d=$WORK/ckeep-copyout
    kp_run "${s}_abort" kp_abort
    kp_header "$s-abort"
    rb_files "$s-abort"
    [ "$(cat "$CDIR/${s}_abort.rc")" = 0 ] || return 0
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "$s-2"
    rb_wait "$s-abort" upload_state no_descent "$RB_WAIT_S"
    # Read-only: a writable import writes the labels and a group, and the
    # re-run's read is held against the stop's (run 49265771388: 5 of 256
    # chunks differed in each row before R3, chunks 0 and 255 the labels').
    import_pool -o readonly=on
    rm -rf "${d:?}"; mkdir -p "$d"
    cp -a "$MNT/." "$d/" 2> "$CDIR/$s-copyout.err" || rc=$?
    echo "$rc" > "$CDIR/$s-copyout.rc"
    (cd "$d" && find . -type f -printf '%P\n' | LC_ALL=C sort | xargs -r sha256sum --) > "$CDIR/$s-copyout.sha256" 2>&1 || true
    rm -rf "${d:?}"
    export_pool
    kp_down "$s-2"
}
# P: the row of the kill at P.
kp_kill_row() {
    local p=$1 s phase
    s=kx_${p//:/_}
    phase=$(kp_phase "$p") || rig_error "no phase for the kill point $p"
    kp_kill_ready "$s"
    if [ "$phase" = abort ]; then
        kp_run "$s-pre" kp_skz --onto "$KP_H" --yes --kill-at-rebase begun
        kp_rc_is "$s-pre" 137
        kp_run "${s}_kill" kp_abort --kill-at-rebase abort
    else
        kp_run "${s}_kill" kp_skz --onto "$KP_H" --yes --kill-at-rebase "$p"
    fi
    echo "$p" >> "$CDIR/kills.txt"
    [ "$phase" = "done" ] || rb_start_13 "${s}_start"
    case $phase in
        before_r3|abort) kp_aborted "$s" ;;
        r3_on) rb_refuse "${s}_abort" kp_abort ;;
    esac
    [ "$phase" != abort ] || return 0
    if [ "$phase" = before_r3 ]; then
        # The abort's arm is done. The re-run's arm on a fresh volume S-r
        # in the stop: the blocks a firm batch fetched stay present after
        # the abort, so at batch:1 the same volume had nothing left to
        # fetch and the point never came (run 49300997915). The keep killed
        # at P there, so that the re-run below takes up a begun record
        # (its directory before it: files-S-resume.txt).
        kp_kill_ready "$s-r"
        kp_run "${s}_kill2" kp_skz --onto "$KP_H" --yes --kill-at-rebase "$p"
        rb_files "$s-resume"
        # A re-run that names another head is refused (2) and changes nothing.
        rb_refuse "${s}_other_onto" kp_skz --onto "$KP_OTHER_ONTO" --yes
    fi
    if [ "$phase" = "done" ]; then
        rb_refuse "${s}_rerun" kp_skz --onto "$KP_H" --yes
    else
        kp_run "${s}_rerun" kp_skz --onto "$KP_H" --yes
    fi
    case $(cat "$CDIR/${s}_rerun.rc") in
        0|12)
            SERVE_ARGS=(--lease-ttl-s 300)
            rb_serve "$s-3"
            rb_read "$s-read"
            kp_down "$s-3" ;;
    esac
}
# PREFIX [PLANT]: K2 failing on demand: a keep killed at fetch:1, the old
# base deleted, the re-run.
kp_k2() {
    local p=$1 plant=() base
    [ -z "${2:-}" ] || plant=(--plant "$2")
    kp_volume "${p}k2"
    rb_move "${p}k2-h" "$KP_AT_H"
    KP_H=$(rb_head "${p}k2-h-moved.txt")
    kp_stop "${p}k2-stop" "${p}k2-1"
    kp_down "${p}k2-1"
    kp_header "${p}k2-stop"
    base=$(kp_base "header-${p}k2-stop.tsv")
    [ -n "$base" ] || rig_error "header-${p}k2-stop.tsv names no base"
    kp_run "${p}k2_kill" kp_skz --onto "$KP_H" --yes --kill-at-rebase fetch:1 "${plant[@]}"
    kp_rm_base "${p}k2-removed" "$base"
    kp_run "${p}k2_rerun" kp_skz --onto "$KP_H" --yes "${plant[@]}"
    rb_files "${p}k2"
    kp_header "${p}k2"
}
kp_kkeep_kills() {
    local p
    : > "$CDIR/kills.txt"
    for p in $KP_KILLS; do
        if kp_offered "kill:${p%%:*}"; then kp_kill_row "$p"; fi
    done
    if kp_offered kill:fetch; then
        kp_k2 ""
        if kp_offered plant:keep-copies-first; then kp_k2 ctl-copies-first- keep-copies-first; fi
    fi
}

# --- kkeep-refuse. ---

# LABEL -> the dry run's free space needed, and its head, from LABEL.out.
kp_needed() { sed -n 's/^free_needed_bytes \([0-9][0-9]*\)$/\1/p' "$CDIR/$1.out" | head -n 1; }
kp_dry_head() { sed -n 's/^head \([0-9a-f]\{64\}\)$/\1/p' "$CDIR/$1.out" | head -n 1; }
# The agent's refusals of a keep (#286), with serve K live and the pool
# exported: its record WORK/ckeep-ag1 empty, ag2 holding a publish under
# way, ag3 a corrupt record. Lock first: the checks run 8, 6, 1, 14, each
# shown before the next where both hold; the daemon's lock is the
# agent's 15.
kp_agent_refusals() {
    local h=$1 fd
    rb_refuse ka_held kp_agent 1 --keep-local --onto "$h" --yes
    rb_refuse kr_under_way kp_agent 2 --keep-local --onto "$h" --yes
    mkdir -p "$WORK/ckeep-ag3"
    printf 'not a record\n' > "$WORK/ckeep-ag3/record"
    import_pool
    rb_refuse kr_imported kp_agent 1 --keep-local --onto "$h" --yes
    rb_refuse ka_order_under_way kp_agent 2 --keep-local --onto "$h" --yes
    rb_refuse ka_order_corrupt kp_agent 3 --keep-local --onto "$h" --yes
    # The record's directory taken as an agent takes it (flock on its
    # lock file), with the record corrupt and the pool imported.
    : >> "$WORK/ckeep-ag3/lock"
    exec {fd}< "$WORK/ckeep-ag3/lock"
    if flock -x -n "$fd"; then echo held > "$CDIR/ka-lock-held.txt"; else echo "not taken" > "$CDIR/ka-lock-held.txt"; fi
    rb_refuse ka_order_held kp_agent 3 --keep-local --onto "$h" --yes
    exec {fd}<&-
    export_pool
}
kp_kkeep_refuse() {
    local h needed d=$WORK/ckeep-complete v fd
    kp_volume kr
    if kp_offered agent:keep-local; then
        # A publish under way in the agent's record ag2: asked while the
        # volume descends, with the store down past its limit.
        SERVE_ARGS=(--lease-ttl-s 300)
        rb_serve kr0
        import_pool
        rb_write kr-0 2
        z 60 zpool sync "$POOL"
        under_store down
        kp_publish 2 "$RB_UNDER_WAY_S"
        under_store up
        export_pool
        kp_down kr0
    fi
    rb_move kr-h "$KP_AT_H"
    h=$(rb_head kr-h-moved.txt)
    kp_stop kr-stop kr1
    rb_refuse kr_held kp_skz --onto "$h" --yes
    if kp_offered agent:keep-local; then kp_agent_refusals "$h"; fi
    kp_down kr1
    # The volume's lock held with no server: as a daemon takes it.
    exec {fd}< "$VOL/lock"
    if flock -x -n "$fd"; then echo held > "$CDIR/kr-lock-held.txt"; else echo "not taken" > "$CDIR/kr-lock-held.txt"; fi
    rb_refuse kr_lock kp_skz --onto "$h" --yes
    exec {fd}<&-
    if kp_offered agent:keep-local; then
        # The abort through the agent whose record (ag2, of this volume)
        # holds a publish under way: not refused (the lead's ruling, #286).
        kp_run kr_auw-kill kp_skz --onto "$h" --yes --kill-at-rebase begun
        kp_rc_is kr_auw-kill 137
        kp_run kr_abort_under_way kp_agent 2 --keep-local --abort --yes
        rb_files kr_abort_under_way
        kp_header kr_abort_under_way
        [ ! -e "$VOL/rebase.record" ] || { kp_run kr_auw-abort kp_abort; kp_rc_is kr_auw-abort 0; }
    fi
    # A complete volume.
    rm -rf "${d:?}"
    timeout 90 "$SKYZFSD" create --dir "$d" --size $((64 << 20)) --run-dir "$RUN" > "$CDIR/complete-create.log" 2>&1 \
        || rig_error "skyzfsd create of a complete volume failed: $(tail -n 2 "$CDIR/complete-create.log")"
    v=$VOL; VOL=$d
    rb_refuse kr_not_cache kp_skz --onto "$h" --yes
    VOL=$v
    rm -rf "${d:?}"
    rb_refuse kr_both kp_skz --discard-local --onto "$h" --yes
    # Head moved after the dry run.
    rb_refuse kr_hm-dry kp_skz
    rb_move kr-hm "$KP_AT_HOLE"
    [ -n "$(kp_dry_head kr_hm-dry)" ] || rig_error "the dry run said no head: $(tail -n 2 "$CDIR/kr_hm-dry.err")"
    rb_refuse kr_head_moved kp_skz --onto "$(kp_dry_head kr_hm-dry)" --yes
    h=$(rb_head kr-hm-moved.txt)
    # No space: a filler leaving half of what the dry run needs.
    rb_refuse kr_no_space-dry0 kp_skz
    needed=$(kp_needed kr_no_space-dry0)
    [ -n "$needed" ] || rig_error "the dry run said no free_needed_bytes: $(tail -n 2 "$CDIR/kr_no_space-dry0.out")"
    kp_fill kr_no_space $((needed / 2))
    rb_refuse kr_no_space-dry kp_skz
    rb_refuse kr_no_space kp_skz --onto "$h" --yes
    if kp_offered plant:keep-no-refusal; then
        rb_refuse ctl-refuse kp_skz --onto "$h" --yes --plant keep-no-refusal
        kp_unfill
        [ ! -e "$VOL/rebase.record" ] || { kp_run ctl-refuse-abort kp_abort; kp_rc_is ctl-refuse-abort 0; }
    fi
    kp_unfill
    # The planted keep may have ended (the filler left it room) and
    # fetched every block (run 49265771388: the kill at fetch:1 below was
    # then never reached): a fresh volume in the stop again.
    kp_volume kr2
    rb_move kr2-h "$KP_AT_HOLE"
    h=$(rb_head kr2-h-moved.txt)
    kp_stop kr2-stop kr2-1
    kp_down kr2-1
    # ENOSPC inside K2.
    # The dry run first: what the keep has to fetch, against which the
    # check holds the filler's free bytes (kr_enospc-dry.out).
    rb_refuse kr_enospc-dry kp_skz
    kp_run kr_enospc-kill kp_skz --onto "$h" --yes --kill-at-rebase fetch:1
    kp_rc_is kr_enospc-kill 137
    kp_fill kr_enospc $((KP_ENOSPC_LEFT_MB << 20))
    kp_run kr_enospc kp_skz --onto "$h" --yes
    rb_files kr_enospc
    kp_header kr_enospc
    kp_unfill
    [ ! -e "$VOL/rebase.record" ] || { kp_run kr_enospc-abort kp_abort; kp_rc_is kr_enospc-abort 0; }
    # Another mode on a keep's record.
    kp_run kr_other_mode-kill kp_skz --onto "$h" --yes --kill-at-rebase begun
    kp_rc_is kr_other_mode-kill 137
    rb_refuse kr_other_mode "$SKYZFSD" rebase --dir "$VOL" --run-dir "$RUN" --discard-local --pool-exported --onto "$h" --yes
    [ ! -e "$VOL/rebase.record" ] || { kp_run kr_other_mode-abort kp_abort; kp_rc_is kr_other_mode-abort 0; }
    # The abort past R3; the re-run ends the keep.
    kp_run kr_abort_past-kill kp_skz --onto "$h" --yes --kill-at-rebase copies
    kp_rc_is kr_abort_past-kill 137
    rb_refuse kr_abort_past kp_abort
    kp_run kr_abort_past-rerun kp_skz --onto "$h" --yes
    kp_rc_is kr_abort_past-rerun 0
    # The old base collected: K0's 17.
    rb_move kr-ob "$KP_AT_H"
    h=$(rb_head kr-ob-moved.txt)
    kp_header kr-ob
    kp_rm_base kr-ob-removed "$(kp_base header-kr-ob.tsv)"
    kp_rc_is kr-ob-removed 0
    rb_refuse kr_old_base kp_skz --onto "$h" --yes
}

# --- kkeep-rule. ---

kp_kkeep_rule() {
    local h h2
    kp_volume ru
    rb_move h "$KP_AT_H"
    h=$(rb_head h-moved.txt)
    kp_stop ru-stop ru1
    kp_down ru1
    kp_run ru_keep kp_skz --onto "$h" --yes
    rb_move ru "$KP_AT_HOLE"
    h2=$(rb_head ru-moved.txt)
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve ru-a
    rb_wait ru upload_state no_descent "$RB_WAIT_S"
    kp_down ru-a
    kp_run ru2_keep kp_skz --onto "$h2" --yes
    kp_ref ru-h2
    SERVE_ARGS=(--lease-ttl-s 300 --kill-at-upload swap:1)
    rb_serve ru
    rb_swap_kill ru ru
    rb_detach ru
    rb_nb ru-killed-row.txt row
    rb_nb ru-rolled.txt rollback --snapshot ru-h2 || rig_error "node B's rollback to ru-h2 ended $(cat "$CDIR/ru-rolled.txt.rc")"
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve ru2
    rb_wait ru2-first upload_checked head_moved 20
    if [ "$(sed -n 's/^seconds\t//p' "$CDIR/ru2-first-wait.tsv")" = none ]; then
        import_pool
        rb_write ru2 4
        z 60 zpool sync "$POOL"
        export_pool
    fi
    rb_wait ru2 upload_checked head_moved "$RB_WAIT_S"
    sleep 20
    rb_status ru2-end-status
    rb_nb ru2-row-after.txt row
    kp_down ru2
}

# --- kkeep-cost. ---

# ROW SIZE LOAD: one row on a fresh volume of head.
kp_cost_row() {
    local row=$1 size=$2 load=$3 t0 writer="" k=0
    kp_volume "$row"
    rb_move "$row-h" "$KP_AT_H"
    kp_stop "$row-stop" "$row-1"
    kp_down "$row-1"
    kp_run "${row}_keep" kp_skz --onto "$(rb_head "$row-h-moved.txt")" --yes
    kp_rc_is "${row}_keep" 0
    SERVE_ARGS=(--lease-ttl-s 300)
    rb_serve "$row-2"
    t0=$SECONDS
    import_pool
    if [ "$load" = load ]; then
        rm -f "${WORK:?}/ckeep-writer.stop"
        ( while [ ! -e "$WORK/ckeep-writer.stop" ]; do
              k=$((k + 1))
              dd if=/dev/urandom of="$MNT/kc-w$((k % 64))" bs=1M count=4 status=none || true
              zpool sync "$POOL" 2>/dev/null || true
          done ) &
        writer=$!
    fi
    while [ $((SECONDS - t0)) -lt "$KP_COST_STOP_S" ]; do sleep 1; done
    rb_status "$row-status"
    printf 'stop_s\t%s\nsize_bytes\t%s\nready_s\t%s\n' "$KP_COST_STOP_S" "$size" "$t0" > "$CDIR/$row-time.tsv"
    if [ -n "$writer" ]; then
        touch "$WORK/ckeep-writer.stop"
        wait "$writer" 2>/dev/null || true
    fi
    export_pool
    kp_down "$row-2"
}
# SUFFIX MB: a second seed, a volume cut-NAME-SUFFIX of MB, as the first
# (its pool, two loads, the export, the drain), its directory removed.
kp_seed_other() {
    local d=$WORK/ckeep-seed-$1
    NAME=$KP_NAME-$1; VDEV_MB=$2; VOL=$d
    rm -rf "${VOL:?}" "$VOL.ready"
    skz_plain_create "$SKYZFSD"
    timeout 180 "$SKYZFSD" create --dir "$VOL" --size $((VDEV_MB << 20)) --run-dir "$RUN" \
        --endpoint "$S3_ENDPOINT" --bucket "$S3_BUCKET" --volume "cut-$NAME" "${SKZ_PLAIN_CREATE[@]}" > "$CDIR/create-seed-$1.log" 2>&1 \
        || rig_error "skyzfsd create of the seed $1 failed: $(tail -n 2 "$CDIR/create-seed-$1.log")"
    SERVE_ARGS=()
    serve_start "seed-$1"
    create_pool
    load 1
    export_pool
    drain "seed-$1-rest.txt" idle 1
    mv "$RDIR/seed-$1-rest.txt" "$CDIR/"
    kp_down "seed-$1"
    rm -rf "${VOL:?}" "$VOL.ready"
}
kp_kkeep_cost() {
    local size load mb
    KP_NAME=$NAME
    for size in 1g 8g; do
        if [ "$size" = 8g ]; then
            mb=$VDEV_MB
            # The second seed sets NAME and VDEV_MB, which the rows and the
            # file system's size read.
            kp_seed_other 8g "$KP_COST_8G_MB"
            kp_fs_up
        fi
        for load in idle load; do
            kp_cost_row "kc_${size}_$load" $((VDEV_MB << 20)) "$load"
        done
    done
    NAME=$KP_NAME
    [ -z "${mb:-}" ] || VDEV_MB=$mb
}

# --- The courses. ---

# MESSAGE: the rig failed (cut-record.sh's ON_RIG_ERROR): the message in
# DIR/k/rig-error.txt, and the check judges what was done; the recording
# ends 1 where the check found a verdict, else 2.
kp_judged() {
    local rc=0
    [ -z "${KP_NAME:-}" ] || NAME=$KP_NAME
    printf '%s\n' "$1" > "$CDIR/rig-error.txt"
    [ "$CHECK" != none ] || return 2
    # shellcheck disable=SC2086 # CHECK is a command line
    $CHECK "$NAME" "$RDIR" - - $((VDEV_MB << 20)) || rc=$?
    printf '%s\tchecked\texit %s\n' "$NAME" "$rc" >> "$OUT/recordings.tsv"
    [ "$rc" = 1 ] && return 1
    return 2
}
kp_course() {
    CDIR=$RDIR/k
    mkdir -p "$CDIR"
    : > "$CDIR/verdicts.tsv"
    echo "$1" > "$CDIR/course.txt"
    ON_DAEMON_WRONG=cache_verdict
    ON_RIG_ERROR=kp_judged
    kp_features
    if ! kp_offered skyzfsd:keep-local; then
        # begin() left the seed's volume served: end() stops it, and the
        # check says every line waits.
        log "$NAME: this skyzfsd offers no rebase --keep-local; the course waits for it"
        return 0
    fi
    echo $((VDEV_MB << 20)) > "$CDIR/size.txt"
    kp_fs_up
    [ "$1" != kkeep-blocks ] || kp_blocks_at
    kp_seed
    case $1 in
        kkeep) kp_kkeep ;;
        kkeep-blocks) kp_kkeep_blocks ;;
        kkeep-kills) kp_kkeep_kills ;;
        kkeep-refuse) kp_kkeep_refuse ;;
        kkeep-rule) kp_kkeep_rule ;;
        kkeep-cost) kp_kkeep_cost ;;
        *) rig_error "no course $1" ;;
    esac
    kp_end
}
rec_kkeep() { kp_course kkeep; }
rec_kkeep-blocks() { kp_course kkeep-blocks; }
rec_kkeep-kills() { kp_course kkeep-kills; }
rec_kkeep-refuse() { kp_course kkeep-refuse; }
rec_kkeep-rule() { kp_course kkeep-rule; }
rec_kkeep-cost() { kp_course kkeep-cost; }
