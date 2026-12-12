#!/bin/bash
# Tests of the course chtags and its control chtagsc
# (cache-tags-record.sh): the kinds, the refusals at the start, the
# poller's row, the copies' term, the probe and the bound against a fake
# skyzfsd, the parameters set and read back, the ballast to its fill,
# serve 2's premise, the wait for the hold, the writers (their cap, their
# stop, one held past its limit), the store's steps, the queue sampler's
# rows, the reader started and stopped, the read-back, the order of the
# course's steps on which the check's premises rest, and the wiring into
# cut-record.sh, cache_check.py and the workflow. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_tags_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-tags-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
# FUNC FROM PATTERN: as order_of, from the first line matching FROM on.
order_from() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | sed -n "/$2/,\$p" | grep -nE "$3" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

# The script sourced as cut-record.sh would, with the names it uses of
# cache-under-record.sh.
src() {
    RECS=""; UPLOAD=1; CTAGS_NAMED="chtags chtagsc"; S3_DOWN=d; S3_UP=u
    UNDER_OPT=--bound; UNDER_PARAM=zfs_dirty_data_max
    UNDER_GIVE_SED='s/.*Give --bound \([0-9][0-9]*\) or more.*/\1/p'
    # shellcheck source=tests/kernel/cache-tags-record.sh
    . "$SCRIPT"
}

is "the kinds" "$( (src; for c in chtags chtagsc chold; do ct_kind "$c" || echo none; done | tr '\n' ' ') )" \
    "sized forced none "
is "a course with no uploads is refused at the start" \
    "$( (RECS=chtags; UPLOAD=0; CTAGS_NAMED="chtags chtagsc"; S3_DOWN=d; S3_UP=u
         # shellcheck source=tests/kernel/cache-tags-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?")" "rc 64"
is "... and one with no store commands" \
    "$( (RECS=chtagsc; UPLOAD=1; CTAGS_NAMED="chtags chtagsc"; S3_DOWN=""; S3_UP=""
         # shellcheck source=tests/kernel/cache-tags-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?")" "rc 64"
is "another course is not refused" \
    "$( (RECS=chold; UPLOAD=0; CTAGS_NAMED="chtags chtagsc"; S3_DOWN=""; S3_UP=""
         # shellcheck source=tests/kernel/cache-tags-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran))" "ran"
is "the control's depth is the check's" "$( (src; echo "$CT_DEPTH_OPT $CT_CTL_DEPTH") )" \
    "--depth $(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_tags_check as c; print(c.CTL_DEPTH)' "$HERE")"
is "the control's depth is 4 (the lead's ruling on #260: 16 held at most 6)" "$( (src; echo "$CT_CTL_DEPTH") )" 4

# The poller's row.
row=$( (src; CT_KEYS="state cache_hold depth cache_bound"
        printf 'state serving\ncache_bound 123\ncache_hold bound\ncache_bound 9\n' | ct_row) )
is "the poller's row: a column a key, in order, empty where absent" "$row" "serving	bound		123"
is "the poll's columns are the check's" "$( (src; echo "$CT_KEYS") )" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import test_cache_tags_check as t; print(" ".join(t.COLS[1:]))' "$HERE")"
is "the copies' term" "$( (src; ct_term $((3 << 30)); ct_term $((128 << 30))) | tr '\n' ' ')" "268435456 536870912 "
is "the course's volume is 4 GiB unless given" "$( (src; echo "$CT_VDEV_MB") )" 4096
is "ZFS taken to 1000 writes active, the async class's max before its min" "$( (src; echo "$CT_TUNE") )" \
    "zfs_dirty_data_sync_percent:80 zfs_vdev_async_write_max_active:1000 zfs_vdev_async_write_min_active:1000"

# The probe and the bound.
M=$((640 << 20))
cat > "$T/skyzfsd" <<EOF
#!/bin/bash
cmd=\$1; shift; bound=none; dir=""
while [ \$# -gt 0 ]; do case \$1 in --bound) bound=\$2; shift ;; --dir) dir=\$2; shift ;; esac; shift; done
echo "\$cmd \$bound \$dir" >> "$T/calls"
case \$cmd in
create)
    if [ "\$bound" != none ] && [ "\$bound" -lt $M ]; then
        printf '%s\n' "skyzfsd create: --bound \$bound is under the least this node allows, $M bytes:" \
            "the floor 1 (3 x zfs_dirty_data_max 1, in 4 MiB regions), the copies' bound 1," \
            "the state 1 and the labels 1048576. Give --bound $M or more, or lower" \
            "zfs_dirty_data_max on this node. Nothing was made." >&2
        exit 2
    fi
    mkdir -p "\$dir"; echo made ;;
esac
EOF
chmod +x "$T/skyzfsd"
rm -f "$T/calls"
(
    src
    CDIR=$T/v; VOL=$T/v/vol; WORK=$T/v; RUN=$T/v/run; VDEV_MB=4096; SKYZFSD=$T/skyzfsd
    S3_ENDPOINT=e; S3_BUCKET=b; NAME=chtags; CACHE_CREATE=(--cache-of-head)
    mkdir -p "$CDIR"
    rig_error() { echo "rig_error $*" >> "$T/calls"; exit 2; }
    ct_create "$CT_EXTRA"
)
is "the probe gives 4096 and the volume the least plus CT_EXTRA" \
    "$(cut -d' ' -f1-2 "$T/calls" | tr '\n' ' ')" "create 4096 create $((M + (1024 << 20))) "
is "... the least and the bound kept" "$(cat "$T/v/least.txt") $(cat "$T/v/bound.txt")" "$M $((M + (1024 << 20)))"
is "... the probe's directory gone" "$([ -e "$T/v/ct-probe" ] && echo left || echo gone)" gone

# The parameters: set in order, read back, kept in tune.txt.
tune_with() { # MISSING-PARAM
    rm -rf "${T:?}/z"; mkdir -p "$T/z/p" "$T/z/c"
    for p in zfs_dirty_data_sync_percent zfs_vdev_async_write_max_active zfs_vdev_async_write_min_active \
        zio_dva_throttle_enabled; do
        [ "$p" = "$1" ] || echo 7 > "$T/z/p/$p"
    done
    (
        src
        ZFS_PARAMS=$T/z/p; CDIR=$T/z/c; ZFS_TUNED=""
        rig_error() { echo "rig_error" >> "$T/z/calls"; exit 2; }
        zfs_tune() { echo "$1" >> "$T/z/calls"; echo "$2" > "$ZFS_PARAMS/$1"; }
        ct_tune
    )
}
tune_with none
is "the parameters set in order, then the throttle's where the module has them" "$(tr '\n' ' ' < "$T/z/calls")" \
    "zfs_dirty_data_sync_percent zfs_vdev_async_write_max_active zfs_vdev_async_write_min_active zio_dva_throttle_enabled "
is "... each with its value before and as set, the absent said so" "$(cut -f 2,3 "$T/z/c/tune.txt" | tr '\t\n' ': ')" \
    "7:80 7:1000 7:1000 7:0 absent:- absent:- "
tune_with zfs_vdev_async_write_min_active
is "a parameter the module has not is the rig's error" "$(tail -n 1 "$T/z/calls")" rig_error

# The ballast: files until cache_used_image is CT_FILL_PCT of the share;
# the fake status counts 16 MiB a file in POOL/b.
cat > "$T/bstatus" <<EOF
#!/bin/bash
n=\$(ls "$T/b/mnt/b" 2>/dev/null | wc -l)
echo "cache_bound $(( (256 << 20) + (2 << 20) + (100 << 20) ))"
echo "cache_used_state $((2 << 20))"
echo "cache_used_image \$(( n * (16 << 20) ))"
EOF
chmod +x "$T/bstatus"
ballast_with() { # VDEV_MB
    rm -rf "${T:?}/b/mnt" "$T/b/c"; mkdir -p "$T/b/mnt" "$T/b/c"
    (
        src
        CDIR=$T/b/c; MNT=$T/b/mnt; WORK=$T/b; POOL=skzcut; SKYZFSD=$T/bstatus; VDEV_MB=$1; CT_BALLAST_MB=1
        CT_COLD_MB=1
        echo $((3 << 30)) > "$CDIR/size.txt"
        z() { shift; [ "$1 $2" != "zfs create" ] || mkdir -p "$MNT/${*: -1}"; [ "$1" = zfs ] || true; }
        z() { local a=("$@"); [ "${a[1]} ${a[2]}" != "zfs create" ] || mkdir -p "$MNT/${a[-1]#skzcut/}"; }
        rig_error() { echo "rig_error $*" > "$T/b/c/err"; exit 2; }
        ct_ballast
    )
}
ballast_with 3072
is "the ballast: files until the image is 80 % of the share (100 MiB): 5 of 16 MiB" \
    "$(cut -f 2 "$T/b/c/ballast.tsv" | tr '\n' ' ')" "5 $((5 << 24)) $((100 << 20)) $((80 << 20)) yes "
is "... cold.bin in the dataset of its own, its digest in files.tsv" \
    "$(cut -f 1 "$T/b/c/files.tsv") $( [ -s "$T/b/mnt/cold/cold.bin" ] && echo written)" "cold/cold.bin written"
# 60 % of a pool of 6 MiB is 3 files of 1 MiB: 48 MiB of image, under 80.
ballast_with 6
is "a ballast that cannot reach its fill in the pool's room is the rig's error" \
    "$(sed 's/ to .*//' "$T/b/c/err" 2>/dev/null) $(sed -n 's/^reached\t//p' "$T/b/c/ballast.tsv")" \
    "rig_error the ballast did not bring cache_used_image $((3 << 24)) no"

# Serve 2's premise, against a status that comes to it after N reads.
premise_with() { # N
    rm -rf "${T:?}/p"; mkdir -p "$T/p"
    printf '#!/bin/bash\necho x >> %s/reads; n=$(wc -l < %s/reads)\nif [ "$n" -ge %s ]; then printf "lease held\\nupload_state idle\\nupload_eviction not_told\\n"; else printf "lease none\\nupload_state no_lease\\nupload_eviction not_told\\n"; fi\n' \
        "$T/p" "$T/p" "$1" > "$T/p/st"
    chmod +x "$T/p/st"
    ( src; CDIR=$T/p; SKYZFSD=$T/p/st; VOL=v; RUN=r; CT_PREMISE_S=2
      rig_error() { echo "rig_error" > "$T/p/err"; exit 2; }
      sleep() { :; }
      ct_premise )
}
premise_with 3
is "the premise: the lease held, idle, eviction not told" "$(cut -f 2 "$T/p/premise.tsv" | head -n 3 | tr '\n' ' ')" \
    "held idle not_told "
is "... and no error" "$([ -e "$T/p/err" ] && echo error || echo none)" none
premise_with 100000
is "a premise not come to in its time is the rig's error" "$(cat "$T/p/err")" rig_error

# The wait for the hold.
hold_with() { # N
    rm -rf "${T:?}/h"; mkdir -p "$T/h"
    printf '#!/bin/bash\necho x >> %s/reads; n=$(wc -l < %s/reads)\nif [ "$n" -ge %s ]; then echo "cache_hold bound"; else echo "cache_hold none"; fi\n' \
        "$T/h" "$T/h" "$1" > "$T/h/st"
    chmod +x "$T/h/st"
    ( src; CDIR=$T/h; SKYZFSD=$T/h/st; VOL=v; RUN=r; CT_HOLD_WAIT_S=2
      sleep() { :; }
      if ct_wait_hold; then echo held; else echo none; fi )
}
is "the hold seen" "$(hold_with 4)" held
is "... its ms kept" "$(sed -n 's/^held_ms\t//p' "$T/h/hold.tsv" | grep -cE '^[0-9]{13}$')" 1
is "no hold in the time: none" "$(hold_with 100000) $(sed -n 's/^held_ms\t//p' "$T/h/hold.tsv")" "none none"

# The wait for the release: a status with no write held (review of #260, B2).
release_with() { # N
    rm -rf "${T:?}/l"; mkdir -p "$T/l"
    printf '#!/bin/bash\necho x >> %s/reads; n=$(wc -l < %s/reads)\nif [ "$n" -ge %s ]; then echo "cache_writes_held 0"; else echo "cache_writes_held 3"; fi\n' \
        "$T/l" "$T/l" "$1" > "$T/l/st"
    chmod +x "$T/l/st"
    ( src; CDIR=$T/l; SKYZFSD=$T/l/st; VOL=v; RUN=r; CT_RELEASE_S=2
      sleep() { echo "$1" >> "$T/l/slept"; }
      ct_wait_release )
}
release_with 4
is "the release seen: its ms, after 4 statuses" \
    "$(sed -n 's/^released_ms\t//p' "$T/l/release.tsv" | grep -cE '^[0-9]{13}$') $(wc -l < "$T/l/reads")" "1 4"
is "... then the pad before the reader stops" "$(tail -n 1 "$T/l/slept")" 3
release_with 100000
is "no release in the time: none" "$(sed -n 's/^released_ms\t//p' "$T/l/release.tsv")" none

# The writers: new files up to their share of CT_WRITE_MB, then their end.
writers_with() { # WRITE_MB STOP-AT-ONCE [KIND]
    rm -rf "${T:?}/w"; mkdir -p "$T/w/mnt" "$T/w/c"
    (
        src
        CDIR=$T/w/c; MNT=$T/w/mnt; WORK=$T/w; POOL=skzcut; CT_FILE_MB=1; CT_WRITE_MB=$1; CT_END_S=20
        ct_writers_for "${3:-sized}"
        z() { local a=("$@"); [ "${a[1]} ${a[2]}" != "zfs create" ] || mkdir -p "$MNT/${a[-1]#skzcut/}"; }
        # dd as the direct writers call it, logged, copying as cp would
        # (O_DIRECT itself needs a file system that has it: the rig's).
        dd() { local a i o; echo "$*" >> "$T/w/dd.log"
               for a; do case $a in if=*) i=${a#if=} ;; of=*) o=${a#of=} ;; esac; done; cp "$i" "$o"; }
        cache_verdict() { echo "$1" > "$T/w/c/verdict"; }
        ct_writers_start
        if [ "$2" = yes ]; then
            touch "$WORK/ct.writer.stop"
        else
            # Until each has written its share: the end asks them to stop.
            for _i in $(seq 1 100); do
                [ "$(cat "$CDIR"/written-*.txt | sort -u)" = $(( (CT_WRITE_MB << 20) / CT_WRITERS )) ] && break
                sleep 0.1
            done
        fi
        ct_writers_end; echo "end $?" > "$T/w/c/end"
    )
}
writers_with 8 no
is "four writers of their share of 8 MiB: 2 files each, all digested" \
    "$(find "$T/w/mnt/w" -type f | wc -l) $(wc -l < "$T/w/c/writers-files.tsv")" "8 8"
is "... work.tsv: each ended 0, the bytes written" \
    "$(sed -n 's/^rc\t//p; s/^ended\t//p; s/^written\t//p' "$T/w/c/work.tsv" | tr '\n' '|')" "0 0 0 0|yes|8388608|"
is "... a digest is the file's" \
    "$(head -n 1 "$T/w/c/writers-files.tsv" | { IFS=$'\t' read -r n d; [ "$(sha256sum < "$T/w/mnt/$n" | cut -d' ' -f1)" = "$d" ] && echo same; })" same
is "... buffered: no dd" "$([ -e "$T/w/dd.log" ] && echo dd || echo cp) $(tr '\n\t' '  ' < "$T/w/c/writers.txt")" \
    "cp writers 4 io buffered direct - "
writers_with 16 no forced
is "the control's writers: eight, each 2 files of its 2 MiB share, all digested" \
    "$(find "$T/w/mnt/w" -type f | wc -l) $(wc -l < "$T/w/c/writers-files.tsv") $(sed -n 's/^writers\t//p' "$T/w/c/writers.txt")" "16 16 8"
is "... each file written with O_DIRECT, 1 MiB at a time" \
    "$(grep -c 'bs=1M oflag=direct' "$T/w/dd.log") $(sed -n 's/^io\t//p' "$T/w/c/writers.txt")" "16 direct"
is "... and read back as written" \
    "$(while IFS=$'\t' read -r n d; do [ "$(sha256sum < "$T/w/mnt/$n" | cut -d' ' -f1)" = "$d" ] || echo bad; done < "$T/w/c/writers-files.tsv" | wc -l)" 0
is "the writers by kind: the control's, then the sized course's again" \
    "$( (src; CDIR=$T/w/c; ct_writers_for forced; echo "$CT_WRITERS $CT_WRITE_IO"; ct_writers_for sized; echo "$CT_WRITERS $CT_WRITE_IO") | tr '\n' ' ')" \
    "8 direct 4 buffered "
is "more direct writers than the control's tags" "$( (src; [ "$CT_CTL_WRITERS" -gt "$CT_CTL_DEPTH" ] && echo more) )" more
is "only the writers' files may be direct (not cold.bin, not the ballast)" "$(grep -c 'ct_file .*"\$CT_WRITE_IO"' "$SCRIPT")" 1
is "the course sets its writers by kind before serve 1" \
    "$(order_of ct_course 'ct_writers_for "\$kind"|serve_start 1')" "ct_writers_for serve_start "
writers_with 100000 yes
is "writers asked to stop end" "$(cat "$T/w/c/end") $(sed -n 's/^ended\t//p' "$T/w/c/work.tsv")" "end 0 yes"
# A writer held (cp that does not return) past CT_END_S: lost.
rm -rf "${T:?}/w"; mkdir -p "$T/w/mnt" "$T/w/c"
(
    src
    CDIR=$T/w/c; MNT=$T/w/mnt; WORK=$T/w; CT_END_S=1; CT_WRITERS=1
    cache_verdict() { echo "$1" > "$T/w/c/verdict"; }
    sleep 30 & CT_WRITERS_PIDS=$!
    echo 0 > "$CDIR/written-1.txt"
    ct_writers_end; echo "end $?" > "$T/w/c/end"
    kill "$CT_WRITERS_PIDS" 2>/dev/null
)
is "a writer that has not ended in CT_END_S: lost, a verdict" \
    "$(cat "$T/w/c/end") $(sed -n 's/^ended\t//p' "$T/w/c/work.tsv") $(cat "$T/w/c/verdict") $(cut -c1-40 "$T/w/c/lost.txt")" \
    "end 1 limit workload the writers had not ended 1 s after the "

# The store's steps.
rm -rf "${T:?}/s"; mkdir -p "$T/s"
(
    src
    CDIR=$T/s; S3_DOWN="echo down >> $T/s/cmds"; S3_UP="echo up >> $T/s/cmds"; S3_IS_DOWN=""
    ct_store up; ct_store down; echo "is $S3_IS_DOWN" >> "$T/s/cmds"; ct_store up; echo "is ${S3_IS_DOWN:-none}" >> "$T/s/cmds"
)
is "the store: up while up does nothing, down, up" "$(tr '\n' ' ' < "$T/s/cmds")" "down is 1 up is none "
is "... store.tsv has each step's ms" "$(cut -f 1 "$T/s/store.tsv" | tr '\n' ' ') $(cut -f 2 "$T/s/store.tsv" | grep -cE '^[0-9]{13}$')" "down up  2"

# The queue sampler: the device's inflight and `zpool iostat -q`'s row.
rm -rf "${T:?}/q"; mkdir -p "$T/q/bin" "$T/q/c" "$T/q/sys"
cat > "$T/q/bin/zpool" <<'EOF'
#!/bin/bash
if [ "$3" = -H ]; then printf 'skzcut\t1\t2\t3\t4\t5\t6\t0\t0\t0\t9\t0\t0\t0\t300\n'
else printf '   capacity operations bandwidth syncq_read syncq_write asyncq_read asyncq_write\npool alloc free read write read write pend activ pend activ pend activ pend activ\n'; fi
EOF
chmod +x "$T/q/bin/zpool"
(
    src
    PATH=$T/q/bin:$PATH; CDIR=$T/q/c; WORK=$T/q; POOL=skzcut; DEV=/dev/ublkbX; CT_POLL_S=0.05
    lim() { shift; "$@"; }
    ct_queue_start; command sleep 0.5; ct_queue_stop
)
is "the queue's header kept for the check" "$(head -n 1 "$T/q/c/iostat-head.txt" | awk '{ print $NF }')" asyncq_write
is "... rows: ms, inflight (none here), the iostat row" \
    "$(sed -n 2p "$T/q/c/queue.tsv" | awk -F '\t' '{ print ($1 ~ /^[0-9]{13}$/), $2 == "", $3 }')" \
    "1 1 skzcut 1 2 3 4 5 6 0 0 0 9 0 0 0 300"
is "... the check reads ZFS's active writes from them" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_tags_check as c
f = c.Facts(sys.argv[2]); f.cdir = sys.argv[2]; print(f.queue()[0][2])' "$HERE" "$T/q/c")" 309

# The reader, started and stopped (the check's own, on a file).
rm -rf "${T:?}/r"; mkdir -p "$T/r/mnt/cold" "$T/r/c"
head -c $((1 << 20)) /dev/urandom > "$T/r/mnt/cold/cold.bin"
(
    src
    CDIR=$T/r/c; MNT=$T/r/mnt; WORK=$T/r
    ct_reader_start; sleep 0.5; ct_reader_stop
)
is "the reader read and ended 0 when asked" "$(cat "$T/r/c/reader.rc") $([ "$(wc -l < "$T/r/c/reads.tsv")" -gt 3 ] && echo reads)" "0 reads"
is "... its stop's ms kept, among its reads (it reads until it sees the stop)" \
    "$(awk -F '\t' 'NR == FNR { if ($1 == "stop_ms") s = $2; next } FNR == 1 { f = $1 } { e = $2 }
        END { print (s ~ /^[0-9]{13}$/ && s >= f && s <= e + 1000) }' "$T/r/c/reader-stop.tsv" "$T/r/c/reads.tsv")" 1

# The read-back: cold.bin and the writers' files, each against its digest.
rm -rf "${T:?}/d"; mkdir -p "$T/d/mnt/w" "$T/d/c"
echo a > "$T/d/mnt/w/x"; echo b > "$T/d/mnt/cold.bin"
printf 'cold.bin\t%s\n' "$(sha256sum < "$T/d/mnt/cold.bin" | cut -d' ' -f1)" > "$T/d/c/files.tsv"
printf 'w/x\t%s\n' "0000" > "$T/d/c/writers-files.tsv"
( src; CDIR=$T/d/c; MNT=$T/d/mnt; lim() { shift; "$@"; }; ct_read_back )
is "the read-back: each file's digest beside its want" \
    "$(awk -F '\t' '{ print $1, ($2 == $3) }' "$T/d/c/digests.tsv" | tr '\n' ' ')" "cold.bin 1 w/x 0 "

# The course's order, on which the check's premises rest.
is "serve 1: the ballast, the scrub, the export, the drain, the stop, the detach" \
    "$(order_of ct_course 'ct_ballast|zpool scrub -w "\$POOL"$|^    export_pool|drain fill|cache_stop 1|SKYZFSD" detach|serve_start 2' | cut -d' ' -f1-7)" \
    "ct_ballast z export_pool drain cache_stop timeout serve_start"
is "serve 2: the premise, then the store down, then the import, then the reader, the sampler, the writers" \
    "$(order_from ct_course 'serve_start 2' 'serve_start 2|ct_premise|ct_store down|^    import_pool|ct_reader_start|ct_queue_start|ct_writers_start' | cut -d' ' -f1-7)" \
    "serve_start ct_premise ct_store import_pool ct_reader_start ct_queue_start ct_writers_start"
is "the hold, then the store back, then the writers asked to end" \
    "$(order_of ct_course 'ct_wait_hold|sleep "\$CT_HOLD_S"|ct_store up|ct_writers_end')" \
    "if sleep ct_store if "
is "the writers' end, then the release, then the reader stopped" \
    "$(order_of ct_course 'ct_writers_end|ct_wait_release|ct_reader_stop')" "if ct_wait_release ct_reader_stop "
is "the control serves 2 with --depth CT_CTL_DEPTH, the course with nothing" \
    "$(grep -c 'if \[ "\$kind" = forced \]; then SERVE_ARGS=("\$CT_DEPTH_OPT" "\$CT_CTL_DEPTH"); else SERVE_ARGS=(); fi' "$SCRIPT")" 1
is "the courses by name" "$(grep -cE '^rec_chtags\(\) \{ ct_course chtags; \}$|^rec_chtagsc\(\) \{ ct_course chtagsc; \}$' "$SCRIPT")" 2

# The wiring.
is "cut-record.sh names them by name only and sources the file" \
    "$(grep -c '^CTAGS_NAMED="chtags chtagsc"$' "$CUT") $(grep -c '\$EVICT_NAMED \$CTAGS_NAMED \$BUSY_NAMED"; }$' "$CUT") $(grep -cE '^ALL=.*chtags' "$CUT") $(grep -c '^\. "\$HERE/cache-tags-record.sh"$' "$CUT")" \
    "1 1 0 1"
is "... and gives them their volume" "$(grep -c '^        chtags|chtagsc) VDEV_MB=\$CT_VDEV_MB ;;$' "$CUT")" 1
is "cache_check.py hands them to their check" \
    "$(grep -c "^TAGS_COURSES = ('chtags', 'chtagsc')$" "$HERE/cache_check.py") $(grep -c '^        import cache_tags_check$' "$HERE/cache_check.py")" "1 1"
# By name only: the input's description lists the default list alone
# (test_cache_full_record.sh holds it so); the header says so.
is "the workflow runs the tests, says them by name only, not in its default list" \
    "$(grep -c 'run: python3 tests/kernel/test_cache_tags_check.py -v$' "$WF") $(grep -c 'run: bash tests/kernel/test_cache_tags_record.sh$' "$WF") $(grep -c '^# The course chtags and its control chtagsc (M3.8 item 5, by name only$' "$WF") $(grep -E 'RECORDINGS:-' "$WF" | grep -c chtags)" \
    "1 1 1 0"

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
