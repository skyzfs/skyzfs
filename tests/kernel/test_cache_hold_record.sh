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

# chold's committed image (ch_commit_fill): the scrub, a filler to
# CH_COMMIT_PCT % of the share, synced, committed; fill.tsv. A fake
# status: size 512 MiB (the term 256 MiB), the bound 600 MiB, the state
# 4 MiB: the share 340 MiB; the image IMAGE MiB.
fill_with() { # IMAGE-MIB SETTLED(yes|no)
    rm -rf "${T:?}/f"; mkdir -p "$T/f/mnt"
    printf '#!/bin/bash\nprintf "cache_bound %s\\ncache_used_state %s\\ncache_used_image %s\\ncache_since_cut 4096\\ncache_passes 0\\nupload_state idle\\n"\n' \
        $((600 << 20)) $((4 << 20)) $(($1 << 20)) > "$T/f/st"
    chmod +x "$T/f/st"
    echo $((512 << 20)) > "$T/f/size.txt"
    (src; CDIR=$T/f; MNT=$T/f/mnt; POOL=p; SKYZFSD=$T/f/st; VOL=v; RUN=r; NAME=chold
     log() { :; }
     rig_error() { echo "rig_error" >> "$T/f/calls"; exit 2; }
     lim() { shift; "$@"; }
     zpool() { echo "zpool $1 $2" >> "$T/f/calls"; }
     dd() { local a; for a in "$@"; do case $a in of=*) echo "dd ${a#of="$MNT"/}" >> "$T/f/calls" ;; count=*) echo "count ${a#count=}" >> "$T/f/calls" ;; esac; done; }
     eval "ch_settled() { echo settled >> '$T/f/calls'; [ $2 = yes ]; }"
     ch_commit_fill)
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/f/calls")" "$(tr '\t\n' ': ' 2>/dev/null < "$T/f/fill.tsv")"
}
is "chold's image: every block fetched, the filler to 85 % of the share, synced, committed; fill.tsv" \
    "$(fill_with 100 yes)" \
    "zpool scrub -w dd fill count 189 zpool sync p settled |image_before:104857600 share:356515840 fill:198180864 image:104857600 since_cut:4096 passes:0 "
is "... a filler not committed: the rig's" "$(fill_with 100 no | cut -d'|' -f1)" "zpool scrub -w dd fill count 189 zpool sync p settled rig_error "
is "... an image at 85 % already: the rig's" "$(fill_with 289 yes | cut -d'|' -f1)" "zpool scrub -w rig_error "
is "... the scrub's exit kept for the check" "$(cat "$T/f/prescrub.rc" 2>/dev/null)" 0
is "... committed: since-cut at most 64 MiB and the uploader idle" \
    "$( (src; printf '%s %s ' "$CH_SETTLED" "$CH_COMMIT_PCT"); body_of ch_settled | grep -c '\[ "\$since" -le "\$CH_SETTLED" \] && \[ "\$state" = idle \]')" "67108864 85 1"

# Serve 2's plant (ch_s2_plant): chold's `--plant no-start-check` where
# the help offers it, none where not; a control's own plant.
s2plant_with() { # KIND HELP-PLANTS
    rm -rf "${T:?}/sp"; mkdir -p "$T/sp"
    printf '#!/bin/sh\nprintf "skyzfsd serve --dir D\\n  [--plant %%s]\\n" "%s"\n' "$2" > "$T/sp/skyzfsd"
    chmod +x "$T/sp/skyzfsd"
    (src; CDIR=$T/sp; SKYZFSD=$T/sp/skyzfsd
     rig_error() { echo rig_error; exit 2; }
     ch_s2_plant "$1"; echo "${CH_S2_PLANT[*]}|$(cat "$CDIR/start-check.txt")")
}
is "chold's serve 2: --plant no-start-check where the help offers it" \
    "$(s2plant_with plain 'hold-error|no-wake|no-start-check|punch-first')" "--plant no-start-check|planted"
is "... none where it does not (no start check to plant away)" \
    "$(s2plant_with plain 'hold-error|no-wake|punch-first')" "|not offered"
is "... a control: its own plant, then --plant no-start-check" \
    "$(s2plant_with no-wake 'no-wake|no-start-check') $(s2plant_with hold-error 'no-start-check|hold-error')" \
    "--plant no-wake --plant no-start-check|planted --plant hold-error --plant no-start-check|planted"
is "... its own plant alone where the help does not offer it" \
    "$(s2plant_with no-wake 'hold-error|no-wake')" "--plant no-wake|not offered"
is "... and the course hands it to serve 2 (ch_hold, ch_restart), serve 1 none" \
    "$(body_of ch_course | grep -nE '^ +(ch_s2_plant "\$kind"|if ! ch_hold "\$\{CH_S2_PLANT\[@\]\}"; then ch_lost; return 0; fi|\[ "\$family" = hold \] \|\| SERVE_ARGS=)' | cut -d: -f2 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "[ ch_s2_plant if "

# chold's serve 2 (ch_restart): serve 1 let go with no cut held, serve 2
# with the plant and a long lease, up to 30 s for its uploader idle.
restart_with() { # IDLE-FROM
    rm -rf "${T:?}/s2"; mkdir -p "$T/s2/h"
    (src; CDIR=$T/s2/h; RDIR=$T/s2; NAME=chold
     export_pool() { echo export >> "$T/s2/calls"; }
     drain() { echo "drain $*" >> "$T/s2/calls"; echo "seconds 1" > "$RDIR/$1"; }
     cache_stop() { echo "stop $1 [$(cut -f1 "$CDIR/restart.tsv" 2>/dev/null | tr '\n' ' ')]" >> "$T/s2/calls"; }
     serve_start() { echo "serve $1 ${SERVE_ARGS[*]} [$(cut -f1 "$CDIR/restart.tsv" 2>/dev/null | tr '\n' ' ')]" >> "$T/s2/calls"; }
     sleep() { :; }
     eval "ch_status() { echo status >> '$T/s2/calls'; n=\$(grep -c status '$T/s2/calls')
         if [ \"\$n\" -ge $1 ]; then echo 'upload_state idle' > \"\$CDIR/status-\$1.txt\"; else echo 'upload_state reading' > \"\$CDIR/status-\$1.txt\"; fi; }"
     ch_restart --plant no-wake)
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/s2/calls" | sed 's/\(status \)\{2,\}/statuses /')" "$(head -n 1 "$T/s2/h/s1-drain.txt" 2>/dev/null)"
}
is "serve 2: serve 1's pool exported and drained with no cut held, stopped, serve 2 with the plant and the lease, its uploader idle" \
    "$(restart_with 3)" "export drain s1-drain.txt idle 1 stop 1 [stop_ms ] serve 2 --plant no-wake --lease-ttl-s 600 [stop_ms ] statuses |seconds 1"
is "... restart.tsv: the ms before serve 1's stop and after serve 2 came ready" \
    "$(awk -F'\t' '$2 ~ /^[0-9]{13}$/ { printf "%s ", $1; v[NR] = $2 } END { print (v[2] >= v[1]) }' "$T/s2/h/restart.tsv")" "stop_ms ready_ms 1"
is "... the first idle status ends the wait" "$(restart_with 1 | cut -d'|' -f1)" \
    "export drain s1-drain.txt idle 1 stop 1 [stop_ms ] serve 2 --plant no-wake --lease-ttl-s 600 [stop_ms ] status "
is "... and none in 120 reads leaves it to the check" "$(restart_with 999 | cut -d'|' -f1)" \
    "export drain s1-drain.txt idle 1 stop 1 [stop_ms ] serve 2 --plant no-wake --lease-ttl-s 600 [stop_ms ] statuses "

# The bytes to write (ch_want): the bound less the state and the image,
# CH_OVER_MB more, in whole files; the rig's error past the share. Size
# 1536 MiB (the term 256 MiB), the bound 820 MiB, the state 3 MiB: the
# share 561 MiB.
want_with() { # IMAGE-MIB SINCE-MIB
    rm -rf "${T:?}/wa"; mkdir -p "$T/wa"
    echo $((1536 << 20)) > "$T/wa/size.txt"; echo $((820 << 20)) > "$T/wa/bound.txt"
    printf 'cache_bound %s\ncache_used_state %s\ncache_used_image %s\ncache_since_cut %s\n' \
        $((820 << 20)) $((3 << 20)) $(($1 << 20)) $(($2 << 20)) > "$T/wa/status-s2.txt"
    (src; CDIR=$T/wa
     rig_error() { echo rig_error; exit 2; }
     ch_want; echo $((CH_WANT >> 20)))
}
is "the bytes to write: the bound less the state and the image, 64 MiB more, in whole files" \
    "$(want_with 477 4) $(want_with 478 4)" "404 404"
is "... where they would pass the share with 64 MiB more: the rig's" "$(want_with 477 94) $(want_with 477 93)" "rig_error 404"
is "... a status without the figures: the rig's" "$(: > "$T/wa/status-s2.txt"; (src; CDIR=$T/wa; rig_error() { echo rig_error; exit 2; }; ch_want))" rig_error

# chold's course of the hold (ch_hold): the first commit, the image
# committed, serve 2, the bytes, the store down, the import, the writer.
hold_with() { # FIRST
    rm -rf "${T:?}/ho"; mkdir -p "$T/ho"
    (src; CDIR=$T/ho; NAME=chold
     log() { :; }
     eval "ch_first_commit() { echo $1; }"
     cache_verdict() { echo "verdict $1" >> "$T/ho/calls"; }
     ch_commit_fill() { echo fill >> "$T/ho/calls"; }
     echo $((512 << 20)) > "$CDIR/size.txt"
     ch_restart() { echo "restart $*" >> "$T/ho/calls"
         printf 'cache_bound %s\ncache_used_state 3\ncache_used_image 5\ncache_since_cut 6\nupload_state idle\nupload_eviction not_told\n' $((300 << 20)) > "$CDIR/status-s2.txt"; }
     ch_want() { echo want >> "$T/ho/calls"; CH_WANT=77; }
     ch_store() { echo "store $1" >> "$T/ho/calls"; }
     import_pool() { echo import >> "$T/ho/calls"; }
     ch_work() { echo "work $*" >> "$T/ho/calls"; }
     ch_hold --plant hold-error)
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/ho/calls")" "$(tr '\t\n' ': ' < "$T/ho/hold.tsv" | sed 's/import_s:[0-9]* /import_s:N /')"
}
is "the hold: the first commit, the image committed, serve 2 with the plant, the bytes, the store down, the import, the writer; hold.tsv" \
    "$(hold_with 3)" \
    "fill restart --plant hold-error want store down import work hold 77 3 |image:5 since_cut:6 state:3 share:$(((300 << 20) - (256 << 20) - 3)) upload_state:idle upload_eviction:not_told want:77 import_s:N "
is "... no first commit: a verdict, and on" "$(hold_with none | cut -d'|' -f1)" \
    "verdict first_commit fill restart --plant hold-error want store down import work hold 77 none "
is "chold's volume: CH_HOLD_VDEV_MB, 1536 MiB unless given, set by record()" \
    "$( (src; echo "$CH_HOLD_VDEV_MB") ) $(grep -c '^        chold|choldhe|choldnw) VDEV_MB=\$CH_HOLD_VDEV_MB ;;$' "$CUT")" "1536 1"

# The store's steps: up_begin stamped before CUT_S3_UP runs, up after it.
store_with() {
    rm -rf "${T:?}/sw"; mkdir -p "$T/sw"
    (src; CDIR=$T/sw
     rig_error() { echo rig_error; exit 2; }
     S3_DOWN="echo down >> '$T/sw/calls'"
     S3_UP="echo \"up \$(cut -f1 '$T/sw/store.tsv' | tr '\n' ' ')\" >> '$T/sw/calls'"
     ch_store down; ch_store up; ch_store up)
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/sw/calls")" "$(awk -F'\t' '$2 ~ /^[0-9]{13}$/ { printf "%s ", $1 }' "$T/sw/store.tsv")"
}
is "the store: down, then up_begin before CUT_S3_UP runs and up after it; up again does nothing" \
    "$(store_with)" "down up down up_begin  |down up_begin up "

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
# cache_past_bound PAST from the PAST_FROMth read on. CLOCK says how the
# watch's time goes:
#   real    bash's SECONDS and a real sleep, as in a course;
#   writer  the same, but a sleep of the watch after which its next look
#           would count DOWN_S lasts until the writer has ended, 30 s at
#           most: the writer's DOWN_S deadline and the watch's DOWN_S for
#           the store's return fall on the same second, and which of them
#           a run saw first was the scheduler's choice. Every sleep before
#           that is a real one, so a store brought back before DOWN_S is
#           still seen, and none ends in the last 0.1 s of a second, so the
#           watch's next look counts the second the sleep counted. A
#           writer that has not ended 30 s on (one not given DOWN_S as its
#           deadline) still meets the store's return, before WORK_S;
#   fake    SECONDS a plain variable that only the watch's sleeps move on,
#           1 s each, and the writer's never: a writer can end only by its
#           files or by a hold, never by its deadline. Bash's SECONDS
#           counts whole seconds of the wall clock, so a deadline of 1 s
#           could fall a few ms after the writer started.
work_with() { # FAMILY HANG_FROM STALL_S WORK_S DOWN_S MORE_S PAST_FROM [GO_ON_UP: yes|no] [CLOCK: real|writer|fake]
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
        CH_STALL_S=$3; CH_WORK_S=$4; CH_DOWN_S=$5; CH_MORE_S=$6; CH_FILE_MB=1
        log() { :; }
        rig_error() { echo "rig_error $*" >> "$T/w/calls"; exit 2; }
        cache_verdict() { echo "verdict $1" >> "$T/w/calls"; }
        lim() { shift; "$@"; }
        zpool() { echo "zpool $1" >> "$T/w/zpool"; }
        ch_first_commit() { echo 3; }
        S3_DOWN="echo down >> '$T/w/calls'"; S3_UP="echo up >> '$T/w/calls'"
        [ "${8:-yes}" = no ] || S3_UP="$S3_UP; touch '$T/w/go'"
        eval "cp() {
            local n; n=\$(ls '$T/w/mnt' | wc -l)
            if [ \"\$n\" -ge $2 ]; then while [ ! -e '$T/w/go' ]; do command sleep 0.2; done; fi
            command cp \"\$@\"
        }"
        case ${9:-real} in
        real) ;;
        writer)
            sleep() { # t0 is ch_work's
                local i
                command sleep "$@"
                while [ "${EPOCHREALTIME#*[^0-9]}" -ge 900000 ]; do command sleep 0.02; done
                [ $((SECONDS - t0)) -ge "$CH_DOWN_S" ] || return 0
                for ((i = 0; i < 300; i++)); do kill -0 "$WRITER" 2>/dev/null || return 0; command sleep 0.1; done
            } ;;
        fake)
            unset SECONDS; SECONDS=1000
            sleep() { command sleep 0.05; SECONDS=$((SECONDS + 1)); } ;;
        esac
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
is "cfloor: the scrub, the store down, the writer until MORE_S past the fallback's entry, the store left down" \
    "$(work_with floor 99 5 60 99 1 3)" "down still-down rc 0 |rc=0 ended=yes first=3 past=yes "
is "... no sync in the writer, the scrub before the store goes" "$(tr '\n' ' ' < "$T/w/zpool")" "zpool scrub "
is "... the status read before the store goes (past_before), then after each file until the fallback, none after" \
    "$(wc -l < "$T/w/reads") $(awk -F'\t' '$1 == "past_before" { print $2 }' "$T/w/h/work.tsv")" "3 0"
is "... when it was first read in work.tsv" "$(awk -F'\t' '$1 == "past_ms" && $2 ~ /^[0-9]{13}$/' "$T/w/h/work.tsv" | wc -l)" 1
is "cfloor: a cache_past_bound already above 0 before the store goes is not the fallback's entry" \
    "$(work_with floor 99 5 60 2 1 1 yes writer)" "down still-down rc 0 |rc=0 ended=yes first=3 past=none "
is "... past_before says it" "$(awk -F'\t' '$1 == "past_before" { print $2 }' "$T/w/h/work.tsv")" 2
is "cfloor: a writer held while down is not a stall; the store back at DOWN_S lets it go" \
    "$(work_with floor 2 2 60 2 99 99)" "down up rc 0 |rc=0 ended=yes first=3 past=none "
is "cfloor: held still once the store is back: a verdict" \
    "$( (work_with floor 2 1 60 1 99 99 no fake) | sed 's/ up / UP /')" "down UP verdict workload rc 1 |rc=none ended=stall first=3 past=none "

# chold's writer and its watch (ch_work hold): the store down already
# (ch_hold), new files n1.. none written twice and no sync, the store
# brought back CH_HELD_S after the first status with a write held, at once
# at a state not serving, or CH_HOLD_WAIT_S on. The fake cp of the Kth
# file and after hangs until WORK/go exists; the fake status says
# cache_writes_held 2 from the HELD_FROMth read and state failed from the
# STATE_FROMth.
hwork_with() { # HELD_FROM STATE_FROM HELD_S WAIT_S HANG_FROM STALL_S WORK_S [GO_ON_UP: yes|no]
    rm -rf "${T:?}/hw"; mkdir -p "$T/hw/h" "$T/hw/mnt"
    cat > "$T/hw/st" <<EOF2
#!/bin/bash
echo x >> "$T/hw/reads"; n=\$(wc -l < "$T/hw/reads")
if [ "\$n" -ge $1 ]; then echo "cache_writes_held 2"; else echo "cache_writes_held 0"; fi
if [ "\$n" -ge $2 ]; then echo "state failed"; else echo "state serving"; fi
EOF2
    chmod +x "$T/hw/st"
    (
        src
        CDIR=$T/hw/h; WORK=$T/hw; MNT=$T/hw/mnt; POOL=p; NAME=chold; SKYZFSD=$T/hw/st; VOL=v; RUN=r
        CH_HELD_S=$3; CH_HOLD_WAIT_S=$4; CH_STALL_S=$6; CH_WORK_S=$7; CH_FILE_MB=1
        log() { :; }
        rig_error() { echo "rig_error $*" >> "$T/hw/calls"; exit 2; }
        cache_verdict() { echo "verdict $1" >> "$T/hw/calls"; }
        lim() { shift; "$@"; }
        zpool() { echo "zpool $1" >> "$T/hw/calls"; }
        ch_first_commit() { echo first >> "$T/hw/calls"; echo 9; }
        S3_IS_DOWN=1; S3_UP="echo up >> '$T/hw/calls'"
        [ "${8:-yes}" = no ] || S3_UP="$S3_UP; touch '$T/hw/go'"
        eval "cp() {
            local n; n=\$(ls '$T/hw/mnt' | wc -l)
            if [ \"\$n\" -ge $5 ]; then while [ ! -e '$T/hw/go' ]; do sleep 0.2; done; fi
            command cp \"\$@\"
        }"
        rc=0; ch_work hold $((6 << 20)) 3 || rc=$?
        [ -z "$WRITER" ] || { kill "$WRITER" 2>/dev/null; wait "$WRITER" 2>/dev/null; }
        [ -z "$S3_IS_DOWN" ] || echo still-down >> "$T/hw/calls"
        echo "rc $rc" >> "$T/hw/calls"
    ) > "$T/hw/out" 2>&1
    touch "$T/hw/go"
    printf '%s|%s\n' "$(tr '\n' ' ' < "$T/hw/calls" 2>/dev/null)" \
        "$(awk -F'\t' '$1 ~ /^(ended|rc|first)$/ { printf "%s=%s ", $1, $2 } $1 == "held_ms" { printf "held=%s ", ($2 == "none" ? "none" : ($2 ~ /^[0-9]{13}$/ ? "yes" : $2)) }' "$T/hw/h/work.tsv")"
}
is "chold: a write held, the store back CH_HELD_S on, the writer let go and ended; work.tsv says when it was held" \
    "$(hwork_with 2 999 0 99 1 5 60)" "up rc 0 |rc=0 ended=yes first=3 held=yes "
is "... new files, each written once, each digest kept" \
    "$(cut -f1,3 "$T/hw/h/files.tsv" | tr '\t\n' ': ')" "n1:1 n2:2 n3:3 n4:4 n5:5 n6:6 "
is "... and each digest is the file's" \
    "$(cd "$T/hw/mnt" && sha256sum n3 | cut -d' ' -f1)" "$(awk -F'\t' '$1 == "n3" { print $2 }' "$T/hw/h/files.tsv")"
is "... no sync, no scrub, no first commit of its own, the store not taken down here" \
    "$(grep -c 'zpool\|first\|down' "$T/hw/calls")" 0
is "... a writer that ended before any hold: the watch goes on, the store back CH_HELD_S after the hold" \
    "$(hwork_with 3 999 0 99 99 5 60)" "up rc 0 |rc=0 ended=yes first=3 held=yes "
is "... and none held: the store back CH_HOLD_WAIT_S on" \
    "$(hwork_with 999 999 99 1 99 5 60)" "up rc 0 |rc=0 ended=yes first=3 held=none "
is "... a write held is kept CH_HELD_S before the store comes back: not before the limit" \
    "$(hwork_with 2 999 99 99 1 5 3)" "verdict workload still-down rc 1 |rc=none ended=limit first=3 held=yes "
is "... a volume not serving: the store back at once, none held" \
    "$(hwork_with 999 2 99 99 1 5 60)" "up rc 0 |rc=0 ended=yes first=3 held=none "
is "... none held CH_HOLD_WAIT_S on: the store back" \
    "$(hwork_with 999 999 99 1 1 5 60)" "up rc 0 |rc=0 ended=yes first=3 held=none "
is "... a writer held with the store back: a verdict, lost.txt, and the course ends" \
    "$(hwork_with 2 999 0 99 1 1 60 no)" "up verdict workload rc 1 |rc=none ended=stall first=3 held=yes "
is "... lost.txt says why" "$(grep -c 'wrote nothing for 1 s with the store up' "$T/hw/h/lost.txt")" 1
is "... the writer's start in work.tsv" "$(awk -F'\t' '$1 == "start_ms" && $2 ~ /^[0-9]{13}$/' "$T/hw/h/work.tsv" | wc -l)" 1

# The return to the bound: a fake status with overshoot until the
# READS-UNTIL-ZEROth read, its used (image, copies, state) USED-MIB, the
# bound 100 MiB.
back_with() { # READS-UNTIL-ZERO BACK_S [USED-MIB] [HELD]
    rm -f "$T/reads"
    cat > "$T/st-skyzfsd" <<EOF2
#!/bin/bash
echo x >> "$T/reads"; n=\$(wc -l < "$T/reads")
if [ "\$n" -ge $1 ]; then echo "cache_overshoot 0"; else echo "cache_overshoot 4096"; fi
echo "cache_overshoot_max 4096"
echo "cache_writes_held ${4:-0}"
printf 'cache_used_image %s\ncache_used_copies 1048576\ncache_used_state 1048576\n' \$(( (${3:-90} - 2) << 20 ))
EOF2
    chmod +x "$T/st-skyzfsd"
    mkdir -p "$T/b"; rm -f "$T/b/back.tsv"; echo $((100 << 20)) > "$T/b/bound.txt"
    printf 'down\t1\nup\t%s\n' "$(( ${EPOCHREALTIME/[^0-9]/} / 1000 ))" > "$T/b/store.tsv"
    (src; CDIR=$T/b; SKYZFSD=$T/st-skyzfsd; VOL=v; RUN=r; CH_BACK_S=$2
     sleep() { SECONDS=$((SECONDS + 1)); }; ch_back)
    awk -F'\t' '$1 == "seconds" { s = ($2 == "none" ? "none" : "n") } $1 == "ms" { m = ($2 ~ /^[0-9]+$/ ? "ms" : $2) }
        $1 == "used" { u = $2 } $1 == "limit" { l = $2 } END { print s, m, u, l }' "$T/b/back.tsv"
}
is "the return to the bound: the ms from the store's return, its used" "$(back_with 3 100)" "n ms $((90 << 20)) 100"
is "... none where the overshoot stays" "$(back_with 999 3)" "none none $((90 << 20)) 3"
is "... none where used stays over the bound with no overshoot" "$(back_with 1 3 101)" "none none $((101 << 20)) 3"
is "... none where a write stays held" "$(back_with 1 3 90 1)" "none none $((90 << 20)) 3"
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
is "the course: the plant, the seed, the value lowered and read back, the metaslabs, the volume, serve's arguments, serve, the poll, the hold or the floor's work" \
    "$(order_of ch_course '^    (if \[ "\$kind" = plain|elif ch_plant_known|cache_seed|zfs_tune|cat "\$ZFS_PARAMS/\$UNDER_PARAM" > "\$CDIR/dirty.txt"|ch_tune_loaded|ch_create|\[ "\$family" = hold \] \|\| SERVE_ARGS|serve_start|import_pool|ch_poll_start|if \[ "\$family" = hold \]; then$|elif ! ch_work)')" \
    'if elif cache_seed zfs_tune cat ch_tune_loaded ch_create [ serve_start import_pool ch_poll_start if elif import_pool '
is "... chold: the hold with serve 2's plant, a course lost ends there; cfloor: its work, the same" \
    "$(body_of ch_course | grep -c '^        if ! ch_hold "\${CH_S2_PLANT\[@\]}"; then ch_lost; return 0; fi$')$(body_of ch_course | grep -c '^    elif ! ch_work floor 0; then$')" 11
is "cfloornf: the value put back after the create and before serve, read as serve finds it" \
    "$(order_of ch_course '^    (ch_create|if \[ "\$kind" = no-fallback \]|cat "\$ZFS_PARAMS/\$UNDER_PARAM" > "\$CDIR/dirty-serve.txt"|serve_start)')" \
    'ch_create if cat serve_start '
is "... from dirty-0.txt, the node's value before the course" \
    "$(body_of ch_course | grep -c 'cat "\$CDIR/dirty-0.txt" > "\$ZFS_PARAMS/\$UNDER_PARAM"')" 1
is "cfloor's bound is the least, chold's the least plus CH_EXTRA, two copies' terms unless given" \
    "$(body_of ch_course | grep -c '\[ "\$family" = floor \] || extra=\${CH_EXTRA:-\$((2 \* \$(ch_term \$((VDEV_MB << 20)))))}')$( (src; echo " ${CH_EXTRA:-unset}") )" "1 unset"
is "after the work: the store back, a status, sync, the return, zpool status, zed, export, import, read-back, scrub, status, export, drain, rest, the poll stopped" \
    "$(order_of ch_course '^    (ch_store up|ch_status|if ! ch_sync; then ch_lost; return 0; fi|ch_back|lim 60 zpool status|ch_zed|export_pool|import_pool|ch_read_back|lim 900 zpool scrub|drain end-drain.txt idle 1|ch_poll_stop)')" \
    "import_pool ch_status ch_store ch_status if ch_back lim ch_zed export_pool import_pool ch_read_back lim lim export_pool drain ch_status ch_poll_stop "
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
is "the seed is served with no plant, cfloor's serve 1 with it, chold's serve 1 with none (serve 2 has it)" \
    "$(body_of ch_course | grep -nE '^    (SERVE_ARGS=\(\)|cache_seed|\[ "\$family" = hold \] \|\| SERVE_ARGS=\("\$\{plant)' | cut -d: -f2 | sed 's/^ *//' | tr '\n' ' ')" \
    'SERVE_ARGS=() cache_seed SERVE_ARGS=() [ "$family" = hold ] || SERVE_ARGS=("${plant[@]}") '
is "cfloor: the first commit waited for, the scrub, past_before, the store down, then the writer; chold: none of these here" \
    "$(body_of ch_work | grep -nE '^ +(first=\$\(ch_first_commit\)|first=\$3; store=down|\[ "\$first" != none \] \|\| cache_verdict first_commit|rc=0; lim 900 zpool scrub|base=\$\(timeout|ch_store down|start_ms=|ch_writer)' | cut -d: -f2 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    'first=$3; first=$(ch_first_commit) [ rc=0; base=$(timeout ch_store start_ms=$(ch_now) ch_writer '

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
