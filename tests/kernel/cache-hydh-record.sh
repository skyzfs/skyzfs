# shellcheck shell=bash
# The cache rig's course chydh (M3.7, a cut held across the promotion;
# docs/skyzfs-m3-notes.md, "The cuts across the promotion"; the module
# docs of crates/skyzfs-local/src/inplace/hydrate.rs, "The cuts across
# it"). The defect it is for (fixed by #392): a `cache` volume's first cut
# leaves the blocks absent at its instant to its base; hydration filled
# them and promoted the volume while the cut was held; the next start in
# the same boot took the cut up as a `complete` volume's and committed
# those blocks as the image had them, a later write included.
# cache_hydh_check.py (handed the course by cache_check.py) judges what it
# leaves. Sourced by cut-record.sh after cache-hydu-record.sh, whose
# helpers it uses (hu_*), with cache-hydm-record.sh's course (hb_course)
# and helpers and cache-hyd-record.sh's (hy_*); called by name (rec_chydh).
#
# chydh, in phase ext4 alone (the base as chydm's, hb_head), one round
# R = ext4-h: a cache volume of head, unbounded.
#   Another holder (node B, HH_OTHER) takes the volume's lease
#   (R-lease.txt): --serve-without-upload serves with no uploader only
#   where the lease is another's, so no cut is uploaded until it is let go.
#   Serve 1, plain, --serve-without-upload: the pool imported, a file
#   nudge-R-u1 written and synced, the pool exported (hu_nudge): cuts
#   taken with most blocks absent, and held. The status (R-held.txt);
#   stopped. The image's holes (R-holes.tsv): the blocks still absent, so
#   absent at the instant of every cut held; HH_T, a chunk that lies whole
#   in a hole, the nearest to the middle (R-chunk.txt), and head's chunk
#   there (ext4-base-chunk-T.bin).
#   Serve 2, `--hydrate=HH_RATE --serve-without-upload`: the status until
#   every block is local (R-hydrated-wait.tsv), then until the promotion
#   came or the serve said it waits for a held cut, HH_DECIDED_S at most
#   (R-decided.txt: promoted, waits or neither); the status
#   (R-hydrated.txt) and the volume file (R-vfile-hydrated.txt); the
#   device read whole and its label chunks (R-u1-dev*): the volume at the
#   newest cut's instant, but for the labels the export wrote after it.
#   Then block HH_T_BLOCK of chunk T written by O_DIRECT with random bytes
#   (R-writes.tsv, R-wBLOCK.bin), no pool imported, so that no cut is
#   taken; chunk T read back (R-written-chunk.bin), the status
#   (R-written.txt), kill -9, the volume file (R-vfile-killed.txt).
#   The other holder lets the lease go. Serve 3, in the same boot,
#   `--hydrate=HH_RATE`, uploads: its first status (R-s3-start.txt), the
#   uploader drained (R-u1-drain.txt), node B's row, its image of head and
#   the image imported read-only (R-u1-*, hu_nodeb), node B's log
#   (R-log.txt), and chunk T of each commit after the phase's head
#   (R-commits.tsv: `K HEX`, R-commit-K.bin). The status until promoted
#   (R-polls.tsv), the volume file (R-vfile.txt), the device read whole
#   (R-read.tsv), and one more upload across the promotion, chydu's
#   (R-u2-*): the later write is in it.
#
# The names this file uses that cut-record.sh and the files it sources set
# are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The daemon's words (#392). Fix them here and in cache_hydh_check.py
# together. ---
HH_WAITS_LINE='the promotion to complete waits for held cut'

# --- The course's own figures. ---
HH_RATE=${CUT_HH_RATE:-64}
HH_OTHER=other-node
HH_T_BLOCK=1
HH_DECIDED_S=${CUT_HH_DECIDED_S:-60}

# LABEL: once every block is local, wait until the walk's end is decided:
# the status says promoted, or the serve said that the promotion waits for
# a held cut; LABEL-decided.txt says which, `neither` after HH_DECIDED_S.
hh_decided() {
    local t0=$SECONDS got=neither
    while :; do
        if grep -qF -- "$HH_WAITS_LINE" "$SERVE_LOG"; then got=waits; break; fi
        if timeout 10 "$SKYZFSD" status --dir "$VOL" --run-dir "$RUN" 2>/dev/null | grep -qx 'cache_hydrate promoted'; then
            got=promoted; break
        fi
        [ $((SECONDS - t0)) -lt "$HH_DECIDED_S" ] || break
        sleep 0.5
    done
    echo "$got" > "$CDIR/$1-decided.txt"
}
# LABEL T: node B's log of head, and chunk T of each commit after the
# phase's head, from head down.
hh_commits() {
    local l=$1 t=$2 img=$WORK/chydh-commit.img base hex k=0
    cache_log "$l-log.txt"
    base=$(sed -n 's/^head\t\([0-9a-f]*\)\t.*/\1/p' "$CDIR/ext4-row.txt" | head -n 1)
    : > "$CDIR/$l-commits.tsv"
    while read -r hex; do
        [ "$hex" != "$base" ] || break
        k=$((k + 1))
        rm -f "$img"
        nodeb get --commit "$hex" --out "$img" < /dev/null > "$CDIR/$l-commit-$k.get" 2>&1 \
            || rig_error "node B's get of commit $hex ($l) failed: $(tail -n 2 "$CDIR/$l-commit-$k.get")"
        "$DD" if="$img" of="$CDIR/$l-commit-$k.bin" bs=1M skip="$t" count=1 status=none \
            || rig_error "copying chunk $t of commit $hex ($l) failed"
        printf '%s\t%s\n' "$k" "$hex" >> "$CDIR/$l-commits.tsv"
    done < <(cut -f 2 "$CDIR/$l-log.txt")
    rm -f "$img"
}
hh_course() {
    local l=ext4-h t b
    hb_head ext4
    hy_begun "$l"
    VOL=$(hy_fsdir ext4)/h
    hy_create "$l"
    nodeb lease --holder "$HH_OTHER" --ttl-s 3600 > "$CDIR/$l-lease.txt" 2>&1 \
        || rig_error "node B could not take the lease: $(tail -n 2 "$CDIR/$l-lease.txt")"
    hy_serve "$l-s1" --serve-without-upload
    hy_volume "$l-volume"
    hu_nudge "$l-u1"
    sleep 2
    hy_status "$l-held.txt"
    hy_stop "$l-s1"
    python3 -I "$HERE/cache_hyd_check.py" --holes "$VOL/home.img" "$CDIR/$l-holes.tsv" 2> "$CDIR/$l-holes.err" \
        || rig_error "reading the image's holes failed: $(tail -n 2 "$CDIR/$l-holes.err")"
    t=$(python3 -I "$HERE/cache_hydh_check.py" --pick "$CDIR/$l-holes.tsv" $((VDEV_MB << 20))) \
        || rig_error "no chunk of the image lies whole in a hole: no block is known to be absent at the cuts"
    echo "$t" > "$CDIR/$l-chunk.txt"
    b=$((t * 256 + HH_T_BLOCK))
    hb_base_chunk ext4 "$t"
    hb_head_drop
    hy_serve "$l-s2" --hydrate="$HH_RATE" --serve-without-upload
    hy_wait "$l-hydrated" cache_hydrated $((VDEV_MB * 256)) "$HY_PROMOTE_S"
    hh_decided "$l"
    sleep 1
    hy_status "$l-hydrated.txt"
    hy_vfile "$l-vfile-hydrated"
    hu_device "$l-u1"
    hb_write "$l" "$b" filled
    hb_chunk "$l-written-chunk" "$t"
    sleep 1
    hy_status "$l-written.txt"
    cp "$SERVE_LOG" "$CDIR/$l-s2.log"
    kill_serve
    hy_vfile "$l-vfile-killed"
    nodeb release --holder "$HH_OTHER" > "$CDIR/$l-release.txt" 2>&1 \
        || rig_error "node B could not let the lease go: $(tail -n 2 "$CDIR/$l-release.txt")"
    hy_serve "$l-s3" --hydrate="$HH_RATE"
    hu_drained "$l-u1"
    hu_nodeb "$l-u1"
    hh_commits "$l" "$t"
    hy_poll "$l" "$HY_PROMOTE_S"
    hy_vfile "$l-vfile"
    hy_read "$l-read"
    hu_upload "$l-u2"
    hy_stop "$l-s3"
    hy_drop "$l"
}
rec_chydh() { hb_course chydh; }
