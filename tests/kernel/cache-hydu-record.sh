# shellcheck shell=bash
# The cache rig's course chydu (M3.7, an upload across the promotion;
# docs/skyzfs-m3-notes.md, "M3.7: as built (PR 1 ...)", its paragraph
# "The promotion" (the serve that promoted keeps its map in memory, and
# the uploader's base changes go to the removed map's open file), and the
# list "What testing's rigs must build for M3.7": "An upload across the
# promotion"). cache_hydu_check.py (handed the course by cache_check.py)
# judges what it leaves. Sourced by cut-record.sh after
# cache-hydm-record.sh, whose course (hb_course) and helpers it uses,
# cache-hyd-record.sh's (hy_*) and cache-kevict-record.sh's nudge
# (kev_nudge); called by name (rec_chydu).
#
# chydu, in phase ext4 alone (the base as chydm's, hb_head), one round
# R = ext4-u: a cache volume of head, unbounded. Serve 1
# `--hydrate=HU_RATE`: the status until promoted (R-polls.tsv), the volume
# file (R-vfile.txt), the device read whole (R-read.tsv). Then upload U1,
# in the serve that promoted: the status (R-u1-before.txt), the nudge (as
# kev_nudge's: the pool imported, a file nudge-R-u1 of random bytes
# written and synced, the pool exported; the file's NAME DIGEST added to
# R-nudges.tsv), the uploader drained (R-u1-drain.txt: idle, no cut
# held), the device read whole (R-u1-dev.tsv) and its label chunks, the
# first and the last, by O_DIRECT (R-u1-dev-chunk-N.bin, .rc), node B's
# row (R-u1-row.txt), its image of head read whole (R-u1-nodeb.tsv, .rc)
# and its label chunks (R-u1-nodeb-chunk-N.bin), and the image imported
# read-only on a read-only loop device (R-u1-import.rc, .out): where it
# imported, each nudge file so far read back, `NAME WANT GOT` in
# R-u1-digests.tsv (GOT `unreadable` where the read failed), and the
# pool exported. An import that hangs is the course's verdict u1_import
# and the rig's error (the pool cannot be let go). Serve 1 stopped; serve
# 2, the restart, plain: its status (R-restart.txt), the volume file
# (R-vfile-restart.txt), and upload U2 the same way (R-u2-*). Node B has
# only the bucket: what it reads is what was uploaded.
#
# chydh (cache-hydh-record.sh) uses the helpers here too (hu_*).
#
# The names this file uses that cut-record.sh and the files it sources set
# are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The course's own figures. ---
HU_RATE=${CUT_HU_RATE:-64}

# The label chunks: the first and the last of the device.
hu_labels() { echo 0 $((VDEV_MB - 1)); }

# LABEL: kev_nudge's nudge, the file's digest kept: `nudge-LABEL DIGEST`
# added to the round's nudges.tsv (LABEL less its last part).
hu_nudge() {
    local u=$1 src=$WORK/chydu-nudge sum
    head -c 65536 /dev/urandom > "$src" || rig_error "writing the nudge's bytes ($u) failed"
    sum=$(sha256sum < "$src") || rig_error "the nudge's digest ($u) failed"
    printf 'nudge-%s\t%s\n' "$u" "${sum%% *}" >> "$CDIR/${u%-*}-nudges.tsv"
    import_pool
    cp "$src" "$MNT/nudge-$u" || rig_error "writing nudge-$u failed"
    z 60 zpool sync "$POOL"
    export_pool
    rm -f "$src"
}
# LABEL IMG: node B's image imported read-only on a read-only loop
# device, each nudge so far read back, the pool exported.
hu_import() {
    local u=$1 img=$2 loop rc=0 name want got alt=$WORK/chydu-alt
    loop=$(losetup -r --find --show "$img") || rig_error "no loop device for node B's image ($u)"
    lim 180 zpool import -d "$loop" -o readonly=on -o cachefile=none -f -R "$alt" "$POOL" \
        > "$CDIR/$u-import.out" 2>&1 || rc=$?
    echo "$rc" > "$CDIR/$u-import.rc"
    : > "$CDIR/$u-digests.tsv"
    if [ "$rc" = 124 ]; then
        "$ON_DAEMON_WRONG" "${u#*-*-}_import" "the read-only import of node B's head ($u) did not end in 180 s"
        rig_error "the read-only import of node B's head ($u) did not end: the pool cannot be let go"
    fi
    if [ "$rc" = 0 ]; then
        while IFS=$'\t' read -r name want; do
            got=$(lim 60 sha256sum 2>/dev/null < "$alt$MNT/$name") || got=unreadable
            printf '%s\t%s\t%s\n' "$name" "$want" "${got%% *}" >> "$CDIR/$u-digests.tsv"
        done < "$CDIR/${u%-*}-nudges.tsv"
        # Refused as busy, tried again and what held the pool recorded
        # (export-busy.tsv), as every other export: run 51808650175 had
        # one such refusal, right after the nudges were read back.
        export_retry "$CDIR/$u-import-export.out" "exporting node B's pool ($u)"
    fi
    losetup -d "$loop" || rig_error "letting go of the loop device of node B's image ($u) failed"
}
# LABEL: the uploader drained (LABEL-drain.txt: idle, no cut held).
hu_drained() {
    drain "$1-drain.txt" idle 1
    mv "$RDIR/$1-drain.txt" "$CDIR/"
}
# LABEL: the device read whole, and its label chunks.
hu_device() {
    local n
    hy_read "$1-dev"
    for n in $(hu_labels); do hb_chunk "$1-dev-chunk-$n" "$n"; done
}
# LABEL: node B's row, its image of head read whole, its label chunks, and
# the image imported read-only.
hu_nodeb() {
    local u=$1 img=$WORK/chydu-head.img rc=0 n
    nodeb row > "$CDIR/$u-row.txt" 2> "$CDIR/$u-row.err" || rig_error "node B's row ($u) failed: $(tail -n 2 "$CDIR/$u-row.err")"
    rm -f "$img"
    nodeb get --ref head --out "$img" > "$CDIR/$u-nodeb.get" 2>&1 \
        || rig_error "node B's get of head ($u) failed: $(tail -n 2 "$CDIR/$u-nodeb.get")"
    lim "$HY_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$img" "$CDIR/$u-nodeb.tsv" --no-direct \
        > /dev/null 2> "$CDIR/$u-nodeb.err" || rc=$?
    echo "$rc" > "$CDIR/$u-nodeb.rc"
    for n in $(hu_labels); do
        "$DD" if="$img" of="$CDIR/$u-nodeb-chunk-$n.bin" bs=1M skip="$n" count=1 status=none \
            || rig_error "copying chunk $n of node B's image ($u) failed"
    done
    hu_import "$u" "$img"
    rm -f "$img"
}
# LABEL: an upload: the status before, the nudge, the drain, the device
# read whole and its label chunks, node B's row, its image of head read
# whole, its label chunks, and the image imported read-only.
hu_upload() {
    hy_status "$1-before.txt"
    hu_nudge "$1"
    hu_drained "$1"
    hu_device "$1"
    hu_nodeb "$1"
}
hu_course() {
    local l=ext4-u
    hb_head ext4
    hb_head_drop
    hy_begun "$l"
    VOL=$(hy_fsdir ext4)/u
    hy_create "$l"
    hy_serve "$l-s1" --hydrate="$HU_RATE"
    hy_volume "$l-volume"
    hy_poll "$l" "$HY_PROMOTE_S"
    hy_vfile "$l-vfile"
    hy_read "$l-read"
    hu_upload "$l-u1"
    hy_stop "$l-s1"
    hy_serve "$l-s2"
    sleep 1
    hy_status "$l-restart.txt"
    hy_vfile "$l-vfile-restart"
    hu_upload "$l-u2"
    hy_stop "$l-s2"
    hy_drop "$l"
}
rec_chydu() { hb_course chydu; }
