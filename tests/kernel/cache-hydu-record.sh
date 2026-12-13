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
# in the serve that promoted: the status (R-u1-before.txt), the pool
# imported, a file written and synced and the pool exported (kev_nudge),
# the uploader drained (R-u1-drain.txt: idle, no cut held), the device
# read whole (R-u1-dev.tsv), node B's row (R-u1-row.txt) and its image of
# head read whole (R-u1-nodeb.tsv, .rc). Serve 1 stopped; serve 2, the
# restart, plain: its status (R-restart.txt), the volume file
# (R-vfile-restart.txt), and upload U2 the same way (R-u2-*). Node B
# has only the bucket: what it reads is what was uploaded.
#
# The names this file uses that cut-record.sh and the files it sources set
# are not visible to the linter here.
# shellcheck disable=SC2034,SC2153,SC2329

# --- The course's own figures. ---
HU_RATE=${CUT_HU_RATE:-64}

# LABEL: an upload: the status before, the nudge, the drain, the device
# read whole, node B's row and its image of head read whole.
hu_upload() {
    local u=$1 img=$WORK/chydu-head.img rc=0
    hy_status "$u-before.txt"
    kev_nudge "$u"
    drain "$u-drain.txt" idle 1
    mv "$RDIR/$u-drain.txt" "$CDIR/"
    hy_read "$u-dev"
    nodeb row > "$CDIR/$u-row.txt" 2> "$CDIR/$u-row.err" || rig_error "node B's row ($u) failed: $(tail -n 2 "$CDIR/$u-row.err")"
    rm -f "$img"
    nodeb get --ref head --out "$img" > "$CDIR/$u-nodeb.get" 2>&1 \
        || rig_error "node B's get of head ($u) failed: $(tail -n 2 "$CDIR/$u-nodeb.get")"
    lim "$HY_READ_S" python3 -I "$HERE/cache_kevict_check.py" --read "$img" "$CDIR/$u-nodeb.tsv" --no-direct \
        > /dev/null 2> "$CDIR/$u-nodeb.err" || rc=$?
    echo "$rc" > "$CDIR/$u-nodeb.rc"
    rm -f "$img"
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
