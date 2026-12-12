#!/bin/bash
# Tests of the courses chold and cfloor and their controls
# (cache-hold-record.sh): the courses' kinds and families, the poller's
# row, the plant asked of the daemon's help, the copies' term, the probe
# and the bound against a fake skyzfsd, the uplink gone (chold), the
# writer and its watch (one that ends, one held with the store up,
# the floor's writer that stops past the fallback's entry and the store
# brought back at its limit), the return to the bound, the read-back's
# last digest of each file, the order of the course's steps on which
# the check's premises rest, a control whose plant the daemon does not
# offer, and the wiring into cut-record.sh, cache_check.py and the
# workflow. No kernel, no daemon.
# Run: bash tests/kernel/test_cache_hold_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-hold-record.sh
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
    RECS=""; UPLOAD=1; CHOLD_NAMED="chold choldhe choldnw cfloor cfloornf"; S3_DOWN=d; S3_UP=u
    UNDER_OPT=--bound; UNDER_PARAM=zfs_dirty_data_max
    UNDER_GIVE_SED='s/.*Give --bound \([0-9][0-9]*\) or more.*/\1/p'
    # shellcheck source=tests/kernel/cache-hold-record.sh
    . "$SCRIPT"
}

is "the courses' kinds" \
    "$( (src; for c in chold choldhe choldnw cfloor cfloornf cevict; do ch_kind "$c" || echo none; done | tr '\n' ' ') )" \
    "plain hold-error no-wake plain no-fallback none "
is "the courses' families" \
    "$( (src; for c in chold choldhe choldnw cfloor cfloornf cevict; do ch_family "$c" || echo none; done | tr '\n' ' ') )" \
    "hold hold hold floor floor none "
is "a floor course with no store commands is refused at the start" \
    "$( (RECS=cfloor; UPLOAD=1; CHOLD_NAMED="chold choldhe choldnw cfloor cfloornf"; S3_DOWN=""; S3_UP=""
         # shellcheck source=tests/kernel/cache-hold-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran) ; echo "rc $?")" "rc 64"
is "... and a hold course too" \
    "$( (RECS=chold; UPLOAD=1; CHOLD_NAMED="chold choldhe choldnw cfloor cfloornf"; S3_DOWN=""; S3_UP=""
         # shellcheck source=tests/kernel/cache-hold-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran) ; echo "rc $?")" "rc 64"
is "... and a course with no uploads" \
    "$( (RECS=chold; UPLOAD=0; CHOLD_NAMED="chold choldhe choldnw cfloor cfloornf"
         # shellcheck source=tests/kernel/cache-hold-record.sh
         . "$SCRIPT" 2>/dev/null; echo ran) ; echo "rc $?")" "rc 64"

# The poller's row: the columns of CH_KEYS, in order, empty where the
# status has no such key, the first value of a key twice.
row=$( (src; CH_KEYS="state cache_hold cache_passes cache_bound"
        printf 'state serving\ncache_bound 123\ncache_hold bound\ncache_bound 9\n' | ch_row) )
is "the poller's row: a column a key, in order, empty where absent" "$row" "serving	bound		123"
is "the poll's columns are the check's" \
    "$( (src; echo "$CH_KEYS") )" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import test_cache_hold_check as t; print(" ".join(t.COLS[1:]))' "$HERE")"
is "the poll takes a status every CH_POLL_S, 0.1 s unless given" "$( (src; echo "$CH_POLL_S") )" 0.1

# The plant asked of the help.
plant_with() { # HELP-LINE RC PLANT -> known, unknown or rig_error
    (
        src
        CDIR=$T/p; mkdir -p "$CDIR"
        printf '#!/bin/sh\nprintf "skyzfsd serve --dir D\\n  %%s\\n" "%s"\nexit %s\n' "$1" "$2" > "$T/help-skyzfsd"
        chmod +x "$T/help-skyzfsd"; SKYZFSD=$T/help-skyzfsd
        rig_error() { echo rig_error; exit 0; }
        if ch_plant_known "$3"; then echo known; else echo unknown; fi
    )
}
is "a help that offers the plant" "$(plant_with '[--plant hold-error|no-fallback|no-evict|no-wake|punch-first]' 0 no-wake)" known
is "... the first of them" "$(plant_with '[--plant hold-error|no-fallback]' 0 hold-error)" known
is "a help whose plants do not include it" "$(plant_with '[--plant no-wakey|hold-error]' 0 no-wake)" unknown
is "a help with no --plant" "$(plant_with '[--kill-at-upload put:N] no-fallback' 0 no-fallback)" unknown
is "a help that ends nonzero is the rig's" "$(plant_with '[--plant no-wake]' 1 no-wake)" rig_error

# The copies' term: 1/256 of the size, 256 MiB at least.
is "the copies' term" "$( (src; ch_term $((512 << 20)); ch_term $((128 << 30))) | tr '\n' ' ')" \
    "268435456 536870912 "

# The probe and the bound: a fake create that refuses under M with the
# words and makes the volume at M or more.
M=$((330 << 20))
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
status) echo "state serving" ;;
esac
EOF
chmod +x "$T/skyzfsd"
create_with() { # EXTRA
    rm -f "$T/calls"; rm -rf "${T:?}/v"
    (
        src
        CDIR=$T/v; VOL=$T/v/vol; WORK=$T/v; RUN=$T/v/run; VDEV_MB=512; SKYZFSD=$T/skyzfsd
        S3_ENDPOINT=e; S3_BUCKET=b; NAME=chold; CACHE_CREATE=(--cache-of-head)
        mkdir -p "$CDIR"
        rig_error() { echo "rig_error $*" >> "$T/calls"; exit 2; }
        ch_create "$1"
    )
}
create_with $((8 << 20))
is "the probe gives 4096 and the volume the least plus the extra" \
    "$(cut -d' ' -f1-2 "$T/calls" | tr '\n' ' ')" "create 4096 create $((M + (8 << 20))) "
is "... the least and the bound kept" "$(cat "$T/v/least.txt") $(cat "$T/v/bound.txt")" "$M $((M + (8 << 20)))"
is "... the probe's directory left behind by nothing" "$([ -e "$T/v/chold-probe" ] && echo left || echo gone)" gone
is "... and no copies.img made by the rig" "$([ -e "$T/v/vol/copies.img" ] && echo made || echo none)" none
create_with 0
is "cfloor's: the least itself" "$(cat "$T/v/bound.txt")" "$M"

# The uplink gone (chold): serve stopped past its lease, node B's take,
# serve let go on, and its status read until lease_lost.
uplink_with() { # NODEB-LINE LOST-FROM
    rm -rf "${T:?}/u"; mkdir -p "$T/u"
    printf '#!/bin/bash\necho x >> %s/reads; n=$(wc -l < %s/reads)\nif [ "$n" -ge %s ]; then echo "upload_state lease_lost"; else echo "upload_state idle"; fi\n' \
        "$T/u" "$T/u" "$2" > "$T/u/st"
    chmod +x "$T/u/st"
    sleep 60 & local pid=$!
    (src; CDIR=$T/u; SKYZFSD=$T/u/st; VOL=v; RUN=r; NAME=chold; SERVE_PID=$pid
     log() { :; }
     rig_error() { echo "rig_error" >> "$T/u/calls"; exit 2; }
     sleep() { echo "sleep $1" >> "$T/u/calls"; }
     kill() { echo "kill $1" >> "$T/u/calls"; command kill "$@"; }
     eval "nodeb() { echo \"nodeb \$*\" >> '$T/u/calls'; printf '%s\n' '$1'; }"
     ch_uplink_gone)
    command kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/u/calls" | sed 's/sleep 0.25 //g')" \
        "$(awk -F'\t' '$1 == "state" { s = $2 } $1 == "gone_ms" { g = ($2 ~ /^[0-9]{13}$/) } END { print s, g }' "$T/u/uplink.tsv" 2>/dev/null)"
}
is "the uplink gone: stopped past the lease, node B takes it, let go on, lease_lost read" \
    "$(uplink_with "$(printf 'lease\tacquired\t2')" 3)" \
    "kill -STOP sleep 8 nodeb lease --holder other-node --ttl-s 3600 kill -CONT |lease_lost 1"
is "... node B that did not take it: the rig's error" \
    "$(uplink_with "$(printf 'lease\theld\tx')" 1)" \
    "kill -STOP sleep 8 nodeb lease --holder other-node --ttl-s 3600 kill -CONT rig_error |"
is "... a state never lost is kept for the check" \
    "$(uplink_with "$(printf 'lease\tacquired\t2')" 999 | cut -d'|' -f2)" "idle 1"
is "chold's serve 1 has --hold-cuts and the lease of CH_LEASE_TTL_S, cfloor's not" \
    "$(body_of ch_course | grep -c '\[ "\$family" = floor \] || SERVE_ARGS+=(--hold-cuts --lease-ttl-s "\$CH_LEASE_TTL_S")')$( (src; echo " $CH_LEASE_TTL_S") )" "1 3"

# The wide range (chold): the scrub, the filler to leave the wide range
# and its spare, the filler committed, the store down, the wide range
# written and synced, the store back after CH_WIDE_DOWN_S, the uplink
# gone, cuts_held read, the wide file removed; wide.tsv.
wide_with() { # AVAIL-MIB SETTLED(yes|no) HELD STATE-ONCE-UP
    rm -rf "${T:?}/x"; mkdir -p "$T/x/mnt"
    cat > "$T/x/st" <<EOF2
#!/bin/bash
if [ -e "$T/x/up" ]; then echo "upload_state $4"; else echo "upload_state idle"; fi
printf 'cache_since_cut %s\nuploaded 7\nupload_cut 5\ncuts_held $3\ncache_used_copies 9\ncache_evictable 8\n' $([ "$2" = yes ] && echo 1024 || echo 999999999)
EOF2
    chmod +x "$T/x/st"
    (src; CDIR=$T/x; MNT=$T/x/mnt; POOL=p; SKYZFSD=$T/x/st; VOL=v; RUN=r; NAME=chold; CH_FIRST_S=1
     CH_WIDE_MB=3; CH_WIDE_SPARE_MB=1; CH_WIDE_DOWN_S=0
     log() { :; }
     rig_error() { echo "rig_error" >> "$T/x/calls"; exit 2; }
     sleep() { SECONDS=$((SECONDS + 1)); }
     eval "zfs() { echo \"zfs \$1\" >> '$T/x/calls'; echo $(( $1 << 20 )); }"
     zpool() { echo "zpool $1" >> "$T/x/calls"; }
     lim() { shift; "$@"; }
     dd() { local a; for a in "$@"; do case $a in of=*) echo "dd ${a#of="$MNT"/}" >> "$T/x/calls" ;; count=*) echo "count ${a#count=}" >> "$T/x/calls" ;; esac; done; }
     ch_store() { echo "store $1" >> "$T/x/calls"; [ "$1" != up ] || touch "$T/x/up"; }
     ch_uplink_gone() { echo uplink >> "$T/x/calls"; }
     touch "$MNT/wide"
     ch_wide; echo "files $CH_NFILES" >> "$T/x/calls")
    printf '%s|%s|%s\n' "$(tr '\n' ' ' < "$T/x/calls")" "$(tr '\t\n' ': ' 2>/dev/null < "$T/x/wide.tsv")" \
        "$([ -e "$T/x/mnt/wide" ] && echo kept || echo removed)"
}
is "the wide range: filler, committed, store down, wide, store up, the cut taken, uplink gone, the file removed" \
    "$(wide_with 10 yes 2 reading)" \
    "zpool scrub zfs get dd fill count 6 zpool sync store down dd wide count 3 zpool sync store up uplink zpool sync files 0 |avail:10485760 fill:6291456 wide:3145728 taken:reading uploaded_before:7 uploaded_gone:7 cuts_held:2 copies:9 since_cut:1024 evictable:8 |removed"
is "... checking is taken too" "$(wide_with 10 yes 2 checking | grep -o 'taken:[a-z]*')" "taken:checking"
is "... a cut not taken in 60 s, or one already committing, is kept as none for the check" \
    "$(wide_with 10 yes 2 idle | grep -o 'taken:[a-z]*') $(wide_with 10 yes 2 committing | grep -o 'taken:[a-z]*')" "taken:none taken:none"
is "... a pool with no room for it: the rig's" "$(wide_with 3 yes 2 reading | cut -d'|' -f1)" "zpool scrub zfs get rig_error "
is "... a filler never committed: the rig's" "$(wide_with 10 no 2 reading | cut -d'|' -f1)" \
    "zpool scrub zfs get dd fill count 6 zpool sync rig_error "
is "... no cut held is kept for the check" "$(wide_with 10 yes 0 reading | cut -d'|' -f2 | grep -o 'cuts_held:[0-9]*')" "cuts_held:0"
is "... the writer's files in the wide range less its spare" "$( (src; CH_WIDE_MB=200; CH_WIDE_SPARE_MB=16; echo $(( (CH_WIDE_MB - CH_WIDE_SPARE_MB) / CH_FILE_MB ))) )" 46
is "... and the writer rewrites that many" "$(grep -c 'n=h\$((k % \${CH_NFILES:-\$CH_FILES}))' "$SCRIPT")" 1

# The time owes nothing to date(1) (#253).
mkdir -p "$T/dbin"
printf '#!/bin/sh\necho 1797029214691\n' > "$T/dbin/date"; chmod +x "$T/dbin/date"
now=$( (src; PATH=$T/dbin:$PATH
        a=$(ch_now); t=${EPOCHREALTIME/[^0-9]/}
        prev=0; down=0
        for _i in $(seq 1 300); do n=$(ch_now); [ "$n" -ge "$prev" ] || down=$((down + 1)); prev=$n; done
        echo "$(( a - 10#$t / 1000 <= 0 && 10#$t / 1000 - a <= 100 )) $down $(grep -c '^[0-9]\{13\}$' <<< "$a")") )
is "the time is bash's clock in ms, and never goes back" "$now" "1 0 1"
is "... and no date(1) in the courses" "$(grep -c '\bdate\b *+' "$SCRIPT")" 0

# The writer and its watch. CP_HANG_FROM makes the fake cp of the Kth file
# and after hang until WORK/go exists; the fake status says
# cache_past_bound PAST from the PAST_FROMth read on.
work_with() { # FAMILY HANG_FROM STALL_S WORK_S DOWN_S MORE_S PAST_FROM [GO_ON_UP: yes|no]
    rm -rf "${T:?}/w"; mkdir -p "$T/w/h" "$T/w/mnt"
    cat > "$T/w/st" <<EOF2
#!/bin/bash
echo x >> "$T/w/reads"; n=\$(wc -l < "$T/w/reads")
if [ "\$n" -ge $7 ]; then echo "cache_past_bound 2"; else echo "cache_past_bound 0"; fi
EOF2
    chmod +x "$T/w/st"
    (
        src
        CDIR=$T/w/h; WORK=$T/w; MNT=$T/w/mnt; POOL=p; NAME=chold; SKYZFSD=$T/w/st; VOL=v; RUN=r
        CH_STALL_S=$3; CH_WORK_S=$4; CH_DOWN_S=$5; CH_MORE_S=$6; CH_FILE_MB=1; CH_PACE_S=0
        log() { :; }
        rig_error() { echo "rig_error $*" >> "$T/w/calls"; exit 2; }
        cache_verdict() { echo "verdict $1" >> "$T/w/calls"; }
        lim() { shift; "$@"; }
        zpool() { echo "zpool $1" >> "$T/w/zpool"; }
        ch_first_commit() { echo 3; }
        ch_wide() { echo wide >> "$T/w/calls"; }
        S3_DOWN="echo down >> '$T/w/calls'"; S3_UP="echo up >> '$T/w/calls'"
        [ "${8:-yes}" = no ] || S3_UP="$S3_UP; touch '$T/w/go'"
        eval "cp() {
            local n; n=\$(ls '$T/w/mnt' | wc -l)
            if [ \"\$n\" -ge $2 ]; then while [ ! -e '$T/w/go' ]; do sleep 0.2; done; fi
            command cp \"\$@\"
        }"
        rc=0; ch_work "$1" $((6 << 20)) || rc=$?
        # A writer the watch gave up on (ch_lost kills it in a course).
        [ -z "$WRITER" ] || { kill "$WRITER" 2>/dev/null; wait "$WRITER" 2>/dev/null; }
        [ -z "$S3_IS_DOWN" ] || echo still-down >> "$T/w/calls"
        echo "rc $rc" >> "$T/w/calls"
    ) > "$T/w/out" 2>&1
    touch "$T/w/go"
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/w/calls" 2>/dev/null)" \
        "$(awk -F'\t' '$1 ~ /^(ended|rc|first)$/ { printf "%s=%s ", $1, $2 } $1 == "past_ms" { printf "past=%s ", ($2 == "none" ? "none" : "yes") }' "$T/w/h/work.tsv")"
}
is "chold: the wide range and the uplink gone, then a writer that ends: work.tsv says so" "$(work_with hold 99 5 60 99 99 99)" "wide rc 0 |rc=0 ended=yes first=3 past=none "
is "... each write's digest kept, the files rewritten in turn" \
    "$(cut -f1,3 "$T/w/h/files.tsv" | tr '\t\n' ': ')" "h1:1 h2:2 h3:3 h4:4 h5:5 h6:6 "
is "... and each digest is the file's" \
    "$(cd "$T/w/mnt" && sha256sum h3 | cut -d' ' -f1)" "$(awk -F'\t' '$1 == "h3" { print $2 }' "$T/w/h/files.tsv")"
is "... a sync after each file" "$(grep -c 'zpool sync' "$T/w/zpool")" 6
is "... the store never down, no scrub before" "$(grep -c 'down\|scrub' "$T/w/calls" "$T/w/zpool" | cut -d: -f2 | tr '\n' ' ')" "0 0 "
is "chold: a writer held with the store up: a verdict, lost.txt, and the course ends" "$(work_with hold 2 1 60 99 99 99)" \
    "wide verdict workload rc 1 |rc=none ended=stall first=3 past=none "
is "... lost.txt says why" "$(grep -c 'wrote nothing for 1 s with the store up' "$T/w/h/lost.txt")" 1
is "a writer not ended at the limit: a verdict" "$(work_with hold 2 99 2 99 99 99)" \
    "wide verdict workload rc 1 |rc=none ended=limit first=3 past=none "
is "... and the writer's start in work.tsv" "$(awk -F'\t' '$1 == "start_ms" && $2 ~ /^[0-9]{13}$/' "$T/w/h/work.tsv" | wc -l)" 1
is "cfloor: the scrub, the store down, the writer until MORE_S past the fallback's entry, the store left down" \
    "$(work_with floor 99 5 60 99 1 3)" "down still-down rc 0 |rc=0 ended=yes first=3 past=yes "
is "... no sync in the writer, the scrub before the store goes" "$(tr '\n' ' ' < "$T/w/zpool")" "zpool scrub "
is "... the status read before the store goes (past_before), then after each file until the fallback, none after" \
    "$(wc -l < "$T/w/reads") $(awk -F'\t' '$1 == "past_before" { print $2 }' "$T/w/h/work.tsv")" "3 0"
is "... when it was first read in work.tsv" "$(awk -F'\t' '$1 == "past_ms" && $2 ~ /^[0-9]{13}$/' "$T/w/h/work.tsv" | wc -l)" 1
is "cfloor: a cache_past_bound already above 0 before the store goes is not the fallback's entry" \
    "$(work_with floor 99 5 60 2 1 1)" "down still-down rc 0 |rc=0 ended=yes first=3 past=none "
is "... past_before says it" "$(awk -F'\t' '$1 == "past_before" { print $2 }' "$T/w/h/work.tsv")" 2
is "cfloor: a writer held while down is not a stall; the store back at DOWN_S lets it go" \
    "$(work_with floor 2 2 60 2 99 99)" "down up rc 0 |rc=0 ended=yes first=3 past=none "
is "cfloor: held still once the store is back: a verdict" \
    "$( (work_with floor 2 1 60 1 99 99 no) | sed 's/ up / UP /')" "down UP verdict workload rc 1 |rc=none ended=stall first=3 past=none "

# The return to the bound: a fake status with overshoot from the third read.
back_with() { # READS-UNTIL-ZERO BACK_S
    rm -f "$T/reads"
    cat > "$T/st-skyzfsd" <<EOF2
#!/bin/bash
echo x >> "$T/reads"; n=\$(wc -l < "$T/reads")
if [ "\$n" -ge $1 ]; then echo "cache_overshoot 0"; else echo "cache_overshoot 4096"; fi
echo "cache_overshoot_max 4096"
EOF2
    chmod +x "$T/st-skyzfsd"
    mkdir -p "$T/b"; rm -f "$T/b/back.tsv"
    printf 'down\t1\nup\t%s\n' "$(( ${EPOCHREALTIME/[^0-9]/} / 1000 ))" > "$T/b/store.tsv"
    (src; CDIR=$T/b; SKYZFSD=$T/st-skyzfsd; VOL=v; RUN=r; CH_BACK_S=$2
     sleep() { SECONDS=$((SECONDS + 1)); }; ch_back)
    awk -F'\t' '$1 == "seconds" { s = ($2 == "none" ? "none" : "n") } $1 == "limit" { l = $2 } END { print s, l }' "$T/b/back.tsv"
}
is "the return to the bound: the seconds from the store's return" "$(back_with 3 100)" "n 100"
is "... none where the overshoot stays" "$(back_with 999 3)" "none 3"
is "... cache_overshoot read, not its most" "$(body_of ch_back | grep -c "s/^cache_overshoot //p")" 1

# The sync after the writer: within its limit, or the course lost.
sync_with() { # LIM-RC
    rm -rf "${T:?}/s"; mkdir -p "$T/s"
    (src; CDIR=$T/s; POOL=p; CH_SYNC_S=7
     eval "lim() { echo \"lim \$1 \$2 \$3\" >> '$T/s/calls'; return $1; }"
     cache_verdict() { echo "verdict $1" >> "$T/s/calls"; }
     rc=0; ch_sync || rc=$?; echo "rc $rc" >> "$T/s/calls")
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/s/calls")" "$(awk -F'\t' '$1 == "rc" { print $2 }' "$T/s/sync.tsv")"
}
is "the sync after the writer, within its limit" "$(sync_with 0)" "lim 7 zpool sync rc 0 |0"
is "... one that ends nonzero: a verdict, lost.txt, and the course ends" "$(sync_with 1)" "lim 7 zpool sync verdict workload rc 1 |1"
is "... lost.txt says so" "$(grep -c 'zpool sync after the writer ended 1' "$T/s/lost.txt")" 1
is "... one at the limit: a verdict, lost.txt, and the course ends" "$(sync_with 124)" "lim 7 zpool sync verdict workload rc 1 |124"
is "... lost.txt says why" "$(grep -c 'had not ended 7 s after the writer ended' "$T/s/lost.txt")" 1

# The read-back: the last digest of each name; the seed's own sums kept.
(
    src
    CDIR=$T/r/h; RDIR=$T/r; MNT=$T/r/mnt
    mkdir -p "$CDIR" "$MNT/.zfs/snapshot/s2"
    printf 'old' > "$MNT/h1"; printf 'new' > "$MNT/h2"; printf 'seed' > "$MNT/.zfs/snapshot/s2/f1"
    s_new=$(printf 'new' | sha256sum | cut -d' ' -f1); s_old=$(printf 'old' | sha256sum | cut -d' ' -f1)
    printf 'h1\t%s\t1\nh2\t%s\t2\nh1\t%s\t3\n' "$s_new" "$s_new" "$s_old" > "$CDIR/files.tsv"
    printf 's1\t5\t1\ns2\t9\t1\n' > "$RDIR/snaps.tsv"
    printf 'x  f1\n' > "$RDIR/snap-s2.sha256"
    rig_error() { echo "rig_error $*"; exit 2; }
    lim() { shift; "$@"; }
    ch_read_back
)
is "the read-back: each name once, against its last write" \
    "$(awk -F'\t' '{ printf "%s:%s ", $1, ($2 == $3 ? "same" : "differs") }' "$T/r/h/digests.tsv")" "h1:same h2:same "
is "... the seed's last snapshot read, its sums kept beside" \
    "$(cat "$T/r/h/seed-snap.txt") $(cut -c1 "$T/r/h/seed-want.sha256") $(awk '{ print $2 }' "$T/r/h/seed-read.sha256")" "s2 x f1"

# The metaslabs kept loaded where the module has the parameters.
(
    src
    CDIR=$T/m; mkdir -p "$CDIR"; ZFS_PARAMS=$T/m/params; mkdir -p "$ZFS_PARAMS"; echo 0 > "$ZFS_PARAMS/metaslab_debug_load"
    zfs_tune() { echo 1 > "$ZFS_PARAMS/$1"; echo "tune $1" >> "$T/m/calls"; }
    ch_tune_loaded
)
is "metaslab_debug_load set where the module has it, the other said absent" \
    "$(tr '\t\n' ': ' < "$T/m/tune.txt")$(cat "$T/m/calls")" "metaslab_debug_load:1 metaslab_debug_unload:absent tune metaslab_debug_load"

# A control whose plant the daemon does not offer: nothing run.
(
    src
    RDIR=$T/c; mkdir -p "$RDIR"; VDEV_MB=512
    log() { :; }
    ch_plant_known() { return 1; }
    cache_seed() { echo cache_seed >> "$T/c/calls"; }
    ch_create() { echo ch_create >> "$T/c/calls"; }
    ch_course choldnw
)
is "a plant not offered: plant.txt says so and the course runs nothing" \
    "$(cat "$T/c/h/plant.txt" "$T/c/h/kind.txt" "$T/c/h/family.txt" | tr '\n' ' ')$([ -e "$T/c/calls" ] && echo ran || echo nothing)" \
    "missing no-wake no-wake hold nothing"

# The course's order.
is "the course: the plant, the seed, the value lowered and read back, the metaslabs, the volume, serve's arguments, serve, the poll, the work" \
    "$(order_of ch_course '^    (if \[ "\$kind" = plain|elif ch_plant_known|cache_seed|zfs_tune|cat "\$ZFS_PARAMS/\$UNDER_PARAM" > "\$CDIR/dirty.txt"|ch_tune_loaded|ch_create|\[ "\$family" = floor \] \|\| SERVE_ARGS|serve_start|import_pool|ch_poll_start|if ! ch_work)')" \
    'if elif cache_seed zfs_tune cat ch_tune_loaded ch_create [ serve_start import_pool ch_poll_start if import_pool '
is "cfloornf: the value put back after the create and before serve, read as serve finds it" \
    "$(order_of ch_course '^    (ch_create|if \[ "\$kind" = no-fallback \]|cat "\$ZFS_PARAMS/\$UNDER_PARAM" > "\$CDIR/dirty-serve.txt"|serve_start)')" \
    'ch_create if cat serve_start '
is "... from dirty-0.txt, the node's value before the course" \
    "$(body_of ch_course | grep -c 'cat "\$CDIR/dirty-0.txt" > "\$ZFS_PARAMS/\$UNDER_PARAM"')" 1
is "cfloor's bound is the least, chold's the least plus CH_EXTRA, the copies' term unless given" \
    "$(body_of ch_course | grep -c '\[ "\$family" = floor \] || extra=\${CH_EXTRA:-\$(ch_term \$((VDEV_MB << 20)))}')$( (src; echo " ${CH_EXTRA:-unset}") )" "1 unset"
is "after the work: the store back, a status, sync, the return (cfloor), zpool status, zed, export, import, read-back, scrub, status, export, drain, rest, the poll stopped" \
    "$(order_of ch_course '^    (ch_store up|ch_status|if ! ch_sync; then ch_lost; return 0; fi|\[ "\$family" = hold \] \|\| ch_back|lim 60 zpool status|ch_zed|export_pool|import_pool|ch_read_back|lim 900 zpool scrub|if \[ "\$family" = hold \]; then drain|ch_poll_stop)')" \
    "import_pool ch_status ch_store ch_status if [ lim ch_zed export_pool import_pool ch_read_back lim lim export_pool if ch_status ch_poll_stop "
is "... the drain: chold's uploader at lease_lost, cfloor's idle with no cut held" \
    "$(body_of ch_course | grep -c 'if \[ "\$family" = hold \]; then drain end-drain.txt lease_lost ""; else drain end-drain.txt idle 1; fi')" 1
is "a writer held or never ended ends the course with the pool left" \
    "$(body_of ch_course | grep -c 'if ! ch_work .*; then ch_lost; return 0; fi')" 1
is "the course lost: serve killed with -9, the pool left until the rescue" \
    "$(order_of ch_lost '^    (ch_status|ch_poll_stop|POOL_LOST=1|DAEMON_GONE=1|if \[ -n "\$SERVE_PID" \]|ch_rescue)') $(body_of ch_lost | grep -c 'kill -9 "\$SERVE_PID"')" \
    "ch_status ch_poll_stop POOL_LOST=1 DAEMON_GONE=1 if ch_rescue  1"
# The rescue: a fake serve that says ready (or ends), the pool commands stubbed.
rescue_with() { # SERVE: ready|refused  EXPORT-RC
    rm -rf "${T:?}/q"; mkdir -p "$T/q"
    if [ "$1" = ready ]; then
        printf '#!/bin/bash\necho "$*" > %s/args\necho ready /dev/ublkb0\nsleep 30\n' "$T/q" > "$T/q/skyzfsd"
    else
        printf '#!/bin/bash\necho "$*" > %s/args\necho refused >&2\nexit 4\n' "$T/q" > "$T/q/skyzfsd"
    fi
    chmod +x "$T/q/skyzfsd"
    (src; CDIR=$T/q; RDIR=$T/q; VOL=$T/q/vol; RUN=r; POOL=p; SKYZFSD=$T/q/skyzfsd; NAME=x; POOL_LOST=1
     log() { :; }
     eval "lim() { shift; echo \"\$*\" >> '$T/q/calls'; [ \"\$1 \$2\" != 'zpool export' ] || return $2; }"
     ch_rescue; echo "lost ${POOL_LOST:-no} pid ${SERVE_PID:+set}" >> "$T/q/calls"
     [ -z "$SERVE_PID" ] || kill "$SERVE_PID" 2>/dev/null)
    printf '%s|%s|%s%s\n' "$(tr '\n' ' ' < "$T/q/calls")" "$(tr '\t\n' ': ' < "$T/q/rescue.tsv")" \
        "$(grep -c -- '--plant\|--acknowledge-failure' "$T/q/args")" "$(grep -c -- '--serve-without-upload' "$T/q/args")"
}
is "the rescue: a serve with no plant, served without upload (node B may hold the lease), the pool cleared, synced and exported" "$(rescue_with ready 0)" \
    "zpool clear p zpool sync p zpool export p lost no pid set |ready:yes export:0 |01"
is "... an export that fails leaves the pool lost" "$(rescue_with ready 1)" \
    "zpool clear p zpool sync p zpool export p lost 1 pid set |ready:yes export:1 |01"
is "... a serve refused (a volume failed with a client) leaves it, and no daemon" "$(rescue_with refused 0)" \
    "lost 1 pid  |ready:no export:none |01"
is "the seed is served with no plant, serve 1 with it" \
    "$(body_of ch_course | grep -nE '^    (SERVE_ARGS=\(\)|cache_seed|SERVE_ARGS=\("\$\{plant)' | cut -d: -f2 | sed 's/^ *//' | tr '\n' ' ')" \
    'SERVE_ARGS=() cache_seed SERVE_ARGS=("${plant[@]}") '
is "the first commit waited for before the writer, a missing one a verdict" \
    "$(order_of ch_work '^    (first=\$\(ch_first_commit\)|\[ "\$first" != none \] \|\| cache_verdict first_commit|start_ms=|ch_writer)')" \
    'first=$(ch_first_commit) [ start_ms=$(ch_now) ch_writer '

is "chold: the wide range after the first commit and before the writer; cfloor: the scrub, past_before, the store down" \
    "$(body_of ch_work | grep -nE '^ +(first=\$\(ch_first_commit\)|ch_wide|rc=0; lim 900 zpool scrub|base=\$\(timeout|ch_store down|start_ms=|ch_writer)' | cut -d: -f2 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    'first=$(ch_first_commit) ch_wide rc=0; base=$(timeout ch_store start_ms=$(ch_now) ch_writer '
is "chold's writer: the wide range's size times the factor" \
    "$(body_of ch_course | grep -c 'if \[ "\$family" = hold \]; then want=\$(((CH_WIDE_MB << 20) \* CH_WRITE_FACTOR)); else want=0; fi')" 1

# Wiring.
is "cut-record.sh knows the five by name, with the uploads" \
    "$(grep -c '^CHOLD_NAMED="chold choldhe choldnw cfloor cfloornf"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$CHOLD_NAMED[ \"]' "$CUT")" 11
is "cut-record.sh sources the courses after cache-full-record.sh" \
    "$(grep -nE '^\. "\$HERE/cache-(full|hold)-record.sh"$' "$CUT" | cut -d'"' -f2 | tr '\n' ' ')" \
    '$HERE/cache-full-record.sh $HERE/cache-hold-record.sh '
is "cache_check.py hands the five to their check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c, cache_hold_check as h; print(c.HOLD_COURSES == tuple(h.COURSES))' "$HERE")" True
is "the check's courses are the script's" \
    "$( (src; echo "$CHOLD_NAMED") )" "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hold_check as h; print(" ".join(h.COURSES))' "$HERE")"
is "the check's kinds and families are the script's" \
    "$( (src; for c in $CHOLD_NAMED; do printf '%s:%s:%s ' "$c" "$(ch_kind "$c")" "$(ch_family "$c")"; done) )" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_hold_check as h; print("".join(f"{c}:{k}:{h.FAMILY[c]} " for c, k in h.COURSES.items()), end="")' "$HERE")"
is "the workflow runs both tests" \
    "$(grep -c 'test_cache_hold_check.py\|test_cache_hold_record.sh' "$WF")" 2
is "the workflow's default list does not name them" \
    "$(grep -E 'RECORDINGS:-' "$WF" | grep -cE 'chold|cfloor')" 0
is "the workflow's comments name the five, by name only" \
    "$(for c in chold choldhe choldnw cfloor cfloornf; do grep -qE "^#.*\b$c\b" "$WF" && printf 1 || printf 0; done)$(grep -c '^# The courses chold and cfloor and their controls (M3.8, by name only$' "$WF")" 111111

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
