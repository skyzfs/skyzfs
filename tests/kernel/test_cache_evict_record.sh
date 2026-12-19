#!/bin/bash
# Tests of the course cevict and its controls (cache-evict-record.sh):
# the poller's row, the plant asked of the daemon's help, the probe and
# the bound against a fake skyzfsd, the writer (one that ends, one held
# and rescued, one never ended, each with its work.tsv), the read-back's
# last digest of each file, the order of the course's steps on which the
# check's premises rest, a control whose plant the daemon does not offer,
# and the wiring into cut-record.sh, cache_check.py and the workflow. No
# kernel, no daemon.
# Run: bash tests/kernel/test_cache_evict_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-evict-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

# The script sourced as cut-record.sh would, with cache-under-record.sh's
# names it uses.
src() {
    RECS=""; UPLOAD=1; EVICT_NAMED="cevict cevictne"
    UNDER_OPT=--bound; UNDER_PARAM=zfs_dirty_data_max
    UNDER_GIVE_SED='s/.*Give --bound \([0-9][0-9]*\) or more.*/\1/p'
    # shellcheck source=tests/kernel/cache-evict-record.sh
    . "$SCRIPT"
}

# The poller's row: the columns of EVICT_KEYS, in order, empty where the
# status has no such key, the first value of a key twice.
row=$( (src; EVICT_KEYS="state cache_hold cache_evicted cache_bound"
        printf 'state serving\ncache_bound 123\ncache_hold bound\ncache_bound 9\n' | evict_row) )
is "the poller's row: a column a key, in order, empty where absent" "$row" "serving	bound		123"
hdr=$( (src; printf 'ms\t%s\n' "$(tr ' ' '\t' <<< "$EVICT_KEYS")") )
is "the poll's header names the keys the check reads" \
    "$(tr '\t' '\n' <<< "$hdr" | grep -cxE 'ms|state|cache_used_image|cache_used_copies|cache_used_state|cache_bound|cache_since_cut|cache_hold|cache_writes_held|cache_writes_held_max|cache_held_oldest_ms|cache_past_bound|cache_evicted|cache_passes|cache_fs_free|cache_reserve')" 16

# The plant asked of the help.
plant_with() { # HELP-LINE RC PLANT -> known, unknown or rig_error
    (
        src
        CDIR=$T/p; mkdir -p "$CDIR"
        printf '#!/bin/sh\nprintf "skyzfsd serve --dir D\\n  %%s\\n" "%s"\nexit %s\n' "$1" "$2" > "$T/help-skyzfsd"
        chmod +x "$T/help-skyzfsd"; SKYZFSD=$T/help-skyzfsd
        rig_error() { echo rig_error; exit 0; }
        if evict_plant_known "$3"; then echo known; else echo unknown; fi
    )
}
is "a help that offers the plant" "$(plant_with '[--plant no-evict|no-wake|hold-error]' 0 no-evict)" known
is "... among others" "$(plant_with '[--plant hold-error|no-evict]' 0 no-evict)" known
is "a help whose plants do not include it" "$(plant_with '[--plant no-evictx|hold-error]' 0 no-evict)" unknown
is "a help with no --plant" "$(plant_with '[--kill-at-upload put:N] no-evict' 0 no-evict)" unknown
is "a help that ends nonzero is the rig's" "$(plant_with '[--plant no-evict]' 1 no-evict)" rig_error

# The probe and the bound: a fake create that refuses under M with the
# words and makes the volume at M or more; the serve and the pool stubbed.
M=$((330 << 20))
cat > "$T/skyzfsd" <<EOF
#!/bin/bash
# The help, which skz_plain_create asks before each create, offers the
# plain choice as a build of M4.5f5 or later does; it is not a call.
[ "\$1" != help ] || { echo "  [--generate-passphrase-file PATH | --no-encryption]"; exit 0; }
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
status) echo "state serving" ;;
esac
EOF
chmod +x "$T/skyzfsd"
(
    src
    CDIR=$T/v; VOL=$T/v/vol; WORK=$T/v; RUN=$T/v/run; VDEV_MB=512; SKYZFSD=$T/skyzfsd
    S3_ENDPOINT=e; S3_BUCKET=b; NAME=cevict; CACHE_CREATE=(--cache-of-head)
    mkdir -p "$CDIR"
    rig_error() { echo "rig_error $*" >> "$T/calls"; exit 2; }
    serve_start() { echo "serve_start $* ${SERVE_ARGS[*]}" >> "$T/calls"; }
    import_pool() { echo import_pool >> "$T/calls"; }
    SERVE_ARGS=(--plant no-evict)
    evict_volume
)
is "the probe gives 4096 and the volume the least plus EVICT_EXTRA" \
    "$(cut -d' ' -f1-2 "$T/calls" | head -n 2 | tr '\n' ' ')" "create 4096 create $((M + (16 << 20))) "
is "... the least and the bound kept" "$(cat "$T/v/least.txt") $(cat "$T/v/bound.txt")" "$M $((M + (16 << 20)))"
is "... the probe's directory left behind by nothing" "$([ -e "$T/v/cevict-probe" ] && echo left || echo gone)" gone
is "... then serve 1 with the plant, the pool, the status s0" \
    "$(sed -n '3,4p' "$T/calls" | tr '\n' ' ')$(grep -c '^state serving' "$T/v/status-s0.txt")" \
    "serve_start 1 --plant no-evict import_pool 1"

# The writer: CP_SLEEP makes the fake cp of the Kth file and after hang
# until WORK/rescued exists (the rescue's serve 2 lets the held writes go)
# or for ever (none).
work_with() { # HANG_FROM RESCUE(yes|no) STALL_S WORK_S
    rm -rf "${T:?}/w"; mkdir -p "$T/w/e" "$T/w/mnt"
    (
        src
        CDIR=$T/w/e; WORK=$T/w; MNT=$T/w/mnt; POOL=p; NAME=cevict
        EVICT_STALL_S=$3; EVICT_WORK_S=$4; EVICT_FILE_MB=1
        log() { :; }
        rig_error() { echo "rig_error $*" >> "$T/w/calls"; exit 2; }
        cache_verdict() { echo "verdict $1" >> "$T/w/calls"; }
        eval "evict_rescue() { echo rescue >> '$T/w/calls'; [ '$2' = no ] || touch '$T/w/rescued'; }"
        zpool() { :; }
        evict_first_commit() { echo 3; }
        EVICT_PACE_S=0
        eval "cp() {
            local n; n=\$(ls '$T/w/mnt' | wc -l)
            if [ \"\$n\" -ge $1 ]; then while [ ! -e '$T/w/rescued' ]; do sleep 0.2; done; fi
            command cp \"\$@\"
        }"
        rc=0; evict_work $((6 << 20)) || rc=$?
        echo "rc $rc" >> "$T/w/calls"
    ) > "$T/w/out" 2>&1
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/w/calls" 2>/dev/null)" \
        "$(awk -F'\t' '$1 ~ /^(ended|stall|rescued|rc|first|rescue_ms)$/ { printf "%s=%s ", $1, ($1 ~ /^(stall|rescue_ms)$/ && $2 != "none" ? "N" : $2) }' "$T/w/e/work.tsv")"
}
is "a writer that ends: work.tsv says so, no rescue" "$(work_with 99 yes 5 60)" "rc 0 |rc=0 ended=yes stall=none rescued=no first=3 rescue_ms=none "
is "... each write's digest kept, the files rewritten in turn" \
    "$(cut -f1,3 "$T/w/e/files.tsv" | tr '\t\n' ': ')" "e1:1 e2:2 e3:3 e4:4 e5:5 e6:6 "
is "... and each digest is the file's" \
    "$(cd "$T/w/mnt" && sha256sum e3 | cut -d' ' -f1)" "$(awk -F'\t' '$1 == "e3" { print $2 }' "$T/w/e/files.tsv")"
is "a writer held: rescued once, and work.tsv says when" "$(work_with 2 yes 1 60)" \
    "rescue rc 0 |rc=0 ended=yes stall=N rescued=yes first=3 rescue_ms=N "
is "a writer held for good: a verdict, lost.txt, and the course ends" "$(work_with 2 no 1 4)" \
    "rescue verdict workload rc 1 |rc=none ended=limit stall=N rescued=yes first=3 rescue_ms=N "
is "... lost.txt says why" "$(grep -c 'had not ended 4 s on' "$T/w/e/lost.txt")" 1

is "... and the writer's start in work.tsv" "$(awk -F'\t' '$1 == "start_ms" && $2 ~ /^[0-9]{13}$/' "$T/w/e/work.tsv" | wc -l)" 1
is "... and when serve 2 came ready, after the writer's start" \
    "$(awk -F'\t' '$1 == "start_ms" { s = $2 } $1 == "rescue_ms" && $2 ~ /^[0-9]{13}$/ && $2 >= s { n++ } END { print n + 0 }' "$T/w/e/work.tsv")" 1
is "the time serve 2 came ready is taken after the rescue, before the writer is watched again" \
    "$(body_of evict_work | grep -cE '^ *evict_rescue; rescue_ms=\$\(evict_now\)$')" 1

# The time owes nothing to date(1): a date that prints the time as uutils'
# date 0.9.0 to 0.12.0 does in the first 100 ms of a second (0.0691 s as
# 691 ms) is not read, the time is bash's clock in ms, and it never goes
# back.
mkdir -p "$T/dbin"
printf '#!/bin/sh\necho 1797029214691\n' > "$T/dbin/date"; chmod +x "$T/dbin/date"
now=$( (src; PATH=$T/dbin:$PATH
        a=$(evict_now); t=${EPOCHREALTIME/[^0-9]/}
        prev=0; down=0
        for _i in $(seq 1 300); do n=$(evict_now); [ "$n" -ge "$prev" ] || down=$((down + 1)); prev=$n; done
        echo "$(( a - 10#$t / 1000 <= 0 && 10#$t / 1000 - a <= 100 )) $down $(grep -c '^[0-9]\{13\}$' <<< "$a")") )
is "the time is bash's clock in ms, not a date that misprints it, and never goes back" "$now" "1 0 1"
is "... and no date(1) in the course" "$(grep -c '\bdate\b *+' "$SCRIPT")" 0

# The share from a status, and the wait for the first commit: a fake
# status whose cache_since_cut falls under the share on its third read.
share=$( (src; CDIR=$T; echo $((512 << 20)) > "$T/size.txt"
          printf 'cache_bound %s\ncache_used_state %s\n' $((340 << 20)) $((3 << 20)) | evict_share) )
is "the share: the bound less the copies' bound (256 MiB at least) and the state" "$share" $((81 << 20))
# The stub sleep moves the shell's clock on by 10 s (SECONDS), so that the
# limit is of the time gone and a real second's tick changes nothing.
first_with() { # READS-UNTIL-UNDER FIRST_S [STATUS-DELAY-S]
    rm -f "$T/reads"
    cat > "$T/st-skyzfsd" <<EOF2
#!/bin/bash
echo x >> "$T/reads"; n=\$(wc -l < "$T/reads")
sleep ${3:-0}
printf 'cache_bound %s\ncache_used_state %s\n' $((340 << 20)) $((3 << 20))
if [ "\$n" -ge $1 ]; then echo "cache_since_cut 4194304"; else echo "cache_since_cut 536870912"; fi
EOF2
    chmod +x "$T/st-skyzfsd"
    (src; CDIR=$T; SKYZFSD=$T/st-skyzfsd; VOL=v; RUN=r; EVICT_FIRST_S=$2
     sleep() { SECONDS=$((SECONDS + 10)); }; evict_first_commit)
}
is "the first commit seen once cache_since_cut is within the share" "$(first_with 3 100)|$(wc -l < "$T/reads")" "20|3"
is "... none where it never is, the limit of the time gone" "$(first_with 99 25)|$(wc -l < "$T/reads")" "none|3"
is "... a status slower than the time left is cut there, and its read not taken" \
    "$(first_with 1 1 3)|$(wc -l < "$T/reads")" "none|1"
is "... each status given the time left, 10 s at most" \
    "$(body_of evict_first_commit | grep -c 'timeout "\$((left < 10 ? left : 10))" "\$SKYZFSD" status')" 1
is "the writer waits for the first commit, and a missing one is a verdict" \
    "$(order_of evict_work '^    (first=\$\(evict_first_commit\)|\[ "\$first" != none \] \|\| cache_verdict first_commit|start_ms=|\( w=0)')" \
    'first=$(evict_first_commit) [ start_ms=$(evict_now) ( '

# The read-back: the last digest of each name; the seed's own sums kept.
(
    src
    CDIR=$T/r/e; RDIR=$T/r; MNT=$T/r/mnt
    mkdir -p "$CDIR" "$MNT/.zfs/snapshot/s2"
    printf 'old' > "$MNT/e1"; printf 'new' > "$MNT/e2"; printf 'seed' > "$MNT/.zfs/snapshot/s2/f1"
    s_new=$(printf 'new' | sha256sum | cut -d' ' -f1); s_old=$(printf 'old' | sha256sum | cut -d' ' -f1)
    printf 'e1\t%s\t1\ne2\t%s\t2\ne1\t%s\t3\n' "$s_new" "$s_new" "$s_old" > "$CDIR/files.tsv"
    printf 's1\t5\t1\ns2\t9\t1\n' > "$RDIR/snaps.tsv"
    printf 'x  f1\n' > "$RDIR/snap-s2.sha256"
    rig_error() { echo "rig_error $*"; exit 2; }
    lim() { shift; "$@"; }
    evict_read_back
)
is "the read-back: each name once, against its last write" \
    "$(awk -F'\t' '{ printf "%s:%s ", $1, ($2 == $3 ? "same" : "differs") }' "$T/r/e/digests.tsv")" "e1:same e2:same "
is "... the seed's last snapshot read, its sums kept beside" \
    "$(cat "$T/r/e/seed-snap.txt") $(cut -c1 "$T/r/e/seed-want.sha256") $(awk '{ print $2 }' "$T/r/e/seed-read.sha256")" "s2 x f1"

# A control whose plant the daemon does not offer: nothing run.
(
    src
    RDIR=$T/c; mkdir -p "$RDIR"; VDEV_MB=512
    log() { :; }
    evict_plant_known() { return 1; }
    cache_seed() { echo cache_seed >> "$T/c/calls"; }
    evict_volume() { echo evict_volume >> "$T/c/calls"; }
    evict_course cevictne
)
is "a plant not offered: plant.txt says so and the course runs nothing" \
    "$(cat "$T/c/e/plant.txt" "$T/c/e/kind.txt" | tr '\n' ' ')$([ -e "$T/c/calls" ] && echo ran || echo nothing)" \
    "missing no-evict no-evict nothing"
is "the courses and their kinds; no-wake is chold's, not this course's" \
    "$( (src; for c in cevict cevictne cevictnw; do evict_kind "$c" || echo none; done | tr '\n' ' ') )" "plain no-evict none "

# The course's order.
is "the course: the plant, the seed, the value lowered and read back, the volume, the poll, the work" \
    "$(order_of evict_course '^    (if \[ "\$kind" = plain|elif evict_plant_known|cache_seed|zfs_tune|cat "\$ZFS_PARAMS/\$UNDER_PARAM" > "\$CDIR/dirty.txt"|evict_volume|evict_poll_start|if ! evict_work)')" \
    'if elif cache_seed zfs_tune cat evict_volume evict_poll_start if '
is "after the work: a status, sync, zpool status, export, import, read-back, scrub, status, export, drain, rest, the poll stopped" \
    "$(order_of evict_course '^    (evict_status|lim 600 zpool sync|lim 60 zpool status|export_pool|import_pool|evict_read_back|lim 900 zpool scrub|drain|evict_poll_stop)')" \
    "evict_status lim lim export_pool import_pool evict_read_back lim lim export_pool drain evict_status evict_poll_stop "
is "the work writes EVICT_WRITE_FACTOR times the bound" \
    "$(body_of evict_course | grep -c 'evict_work \$((\$(cat "\$CDIR/bound.txt") \* EVICT_WRITE_FACTOR))')" 1
is "a writer never ended ends the course with the pool left" \
    "$(body_of evict_course | grep -c 'if ! evict_work .*; then evict_lost; return 0; fi')" 1
is "the rescue kills serve with -9 before serve 2 takes over, with no plant" \
    "$(order_of evict_rescue '^    (kill -9|serve_end|SERVE_ARGS=\(\)|serve_start 2)')" "kill serve_end SERVE_ARGS=() serve_start "
# Serve 2's take-over (#267): cevictne's restarts at the bound with no
# cut under the start check's plant where offered; cevict's never.
for kind in plain no-evict; do
    for sp in "--plant no-start-check" ""; do
        got=$( (src; CDIR=$T/rs; mkdir -p "$CDIR"; echo "$kind" > "$CDIR/kind.txt"; read -r -a START_PLANT <<< "$sp"
               SERVE_PID=""; log() { :; }; serve_end() { :; }
               serve_start() { echo "serve_start $1 ${SERVE_ARGS[*]}"; }
               evict_rescue; echo "|$(cat "$CDIR/rescue-args.txt")") | tr -d '\n')
        want=""; [ "$kind" = plain ] || want=$sp
        is "serve 2's take-over, $kind, the plant '${sp:-not offered}'" "$got" "serve_start 2 $want|$want"
    done
done
is "the start check's plant is asked of the help after the store's plant, before the seed" \
    "$(order_of evict_course '^    (elif evict_plant_known|cache_start_plant start-plant.txt|cache_seed)')" \
    "elif cache_start_plant cache_seed "
is "the seed is served with no plant" \
    "$(body_of evict_course | grep -nE '^    (SERVE_ARGS=\(\)|cache_seed|SERVE_ARGS=\("\$\{plant)' | cut -d: -f2 | sed 's/^ *//' | tail -n 3 | tr '\n' ' ')" \
    'SERVE_ARGS=() cache_seed SERVE_ARGS=("${plant[@]}") '

# Wiring.
is "cut-record.sh knows the two by name, with the uploads" \
    "$(grep -c '^EVICT_NAMED="cevict cevictne"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$EVICT_NAMED[ \"]' "$CUT")" 11
is "cut-record.sh sources the course after cache-full-record.sh" \
    "$(grep -nE '^\. "\$HERE/cache-(full|evict)-record.sh"$' "$CUT" | cut -d'"' -f2 | tr '\n' ' ')" \
    '$HERE/cache-full-record.sh $HERE/cache-evict-record.sh '
is "cache_check.py hands the two to their check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c, cache_evict_check as e; print(c.EVICT_COURSES == tuple(e.COURSES))' "$HERE")" True
is "the check's courses are the script's" \
    "$( (src; echo "$EVICT_NAMED") )" "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_evict_check as e; print(" ".join(e.COURSES))' "$HERE")"
is "the check's plant words are the script's" \
    "$( (src; evict_kind cevictne) ) " \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_evict_check as e; print(" ".join(e.CTL) + " ")' "$HERE")"
is "the workflow runs both tests" \
    "$(grep -c 'test_cache_evict_check.py\|test_cache_evict_record.sh' "$WF")" 2
is "the workflow's default list does not name them yet" \
    "$(grep -E 'RECORDINGS:-' "$WF" | grep -c 'cevict')" 0

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
