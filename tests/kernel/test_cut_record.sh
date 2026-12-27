#!/bin/bash
# Tests of cut-record.sh's handling of the holder's end, with stand-in
# holders: no kernel, ZFS or daemon. The recording runs under set -e, so a
# holder's status that is not taken with || ends the recording before the
# check, as the rig's error (the review of #113, D1).
# Run: bash tests/kernel/test_cut_record.sh
# The stand-in holders' scripts are single-quoted: they expand in their own shell.
# shellcheck disable=SC2016
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cut-record.sh
# The tests' own directory, for the uses below a subshell that sets HERE
# (phangup_with) in shellcheck's eyes (SC2031).
KDIR=$HERE
if ! T=$(mktemp -d) || [ -z "$T" ] || [ ! -d "$T" ]; then echo "no temporary directory"; exit 2; fi
trap 'rm -rf "$T"' EXIT
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}

# The functions as the script has them.
fn=$(sed -n '/^holder_ended() {$/,/^}$/p' "$SCRIPT")
is "holder_ended is in the script" "$([ -n "$fn" ] && echo yes)" yes
wrote=$(sed -n '/^holder_wrote_one() {$/,/^}$/p' "$SCRIPT")
is "holder_wrote_one is in the script" "$([ -n "$wrote" ] && echo yes)" yes
gone=$(sed -n '/^holder_gone() {$/,/^}$/p' "$SCRIPT")
is "holder_gone is in the script" "$([ -n "$gone" ] && echo yes)" yes
idle=$(sed -n '/^hold_idle() {$/,/^}$/p' "$SCRIPT")
is "hold_idle is in the script" "$([ -n "$idle" ] && echo yes)" yes

# One recording's end: a stand-in holder that writes LOG and ends with
# STATUS, then holder_ended under set -e as the recording calls it.
# -> "went on" when the recording reaches the check, else what ended it.
recording() { # status log
    # The names are the function's, which eval brings in.
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/r; NAME=rec; mkdir -p "$RDIR"; printf '%b' "$2" > "$RDIR/holder.log"
        log() { :; }
        rig_error() { echo "rig error: $*" > "$T/why"; exit 2; }
        eval "$fn"
        bash -c "exit $1" & HOLD_PID=$!
        holder_ended "at the stop"
        echo "went on" > "$T/why"
    )
    echo "$? $(cat "$T/why" 2>/dev/null)"
    rm -f "$T/why"
}

is "a holder that ends with 0" "$(recording 0 '1\tdrained: 2 cuts written\n')" "0 went on"
is "a holder that ends with its verdict goes on to the check" \
    "$(recording 1 '1\tVERDICT cut 1 is still being uploaded after its write was refused\n')" "0 went on"
is "1 without a VERDICT line is the rig's error" "$(recording 1 '1\tleft\n')" \
    "2 rig error: the holder ended with 1 at the stop: 1	left"
is "the holder's own error is the rig's error" "$(recording 2 '1\tERROR HolderError: x\n')" \
    "2 rig error: the holder ended with 2 at the stop: 1	ERROR HolderError: x"

# The wait for the holder's first cut, as rec_takeover and rec_failed call
# it: a stand-in holder that runs SCRIPT. -> "wrote one", "ended early"
# (the recording ends there and goes to the check), or what ended it.
first_cut() { # holder-script
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/w; NAME=rec; rm -rf "$RDIR"; mkdir -p "$RDIR"; : > "$RDIR/holder.log"
        log() { :; }
        rig_error() { echo "rig error: $*" > "$T/why"; exit 2; }
        eval "$fn"
        eval "$gone"
        eval "$wrote"
        RDIR=$RDIR bash -c "$1" & HOLD_PID=$!
        if holder_wrote_one; then echo "wrote one" > "$T/why"; else echo "ended early" > "$T/why"; fi
        [ -z "$HOLD_PID" ] || kill "$HOLD_PID" 2>/dev/null || true
    )
    echo "$? $(cat "$T/why" 2>/dev/null)"
    rm -f "$T/why"
}
is "a holder that wrote a cut" "$(first_cut 'printf "1\t5\titself\t2\t1\t2\n" > "$RDIR/held.tsv"; sleep 30')" "0 wrote one"
is "a verdict before the first cut ends the recording for the check" \
    "$(first_cut 'printf "1\tVERDICT cut 1 is still being uploaded\n" >> "$RDIR/holder.log"; exit 1')" "0 ended early"
is "a holder that ended with 0 before a cut is the rig's error" "$(first_cut 'exit 0')" \
    "2 rig error: the holder ended with 0 before it wrote a cut: "
is "a holder that ended with its error before a cut is the rig's error" \
    "$(first_cut 'printf "1\tERROR HolderError: x\n" >> "$RDIR/holder.log"; exit 2')" \
    "2 rig error: the holder ended with 2 before it wrote a cut: 1	ERROR HolderError: x"
is "the recordings end at a verdict before the first cut" \
    "$(grep -c '^    holder_wrote_one || { export_pool; return 0; }$' "$SCRIPT")" 2

# The wait for the holder to pause with nothing held, as rec_edges calls
# it: a stand-in holder that runs SCRIPT, with WORK/hold.pause the rig's
# ask. -> "idle", "ended early" (the recording ends there and goes to the
# check), or what ended it.
paused() { # holder-script
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/p; WORK=$T/pw; NAME=rec; POOL=p; rm -rf "$RDIR" "$WORK"; mkdir -p "$RDIR" "$WORK"
        : > "$RDIR/holder.log"
        log() { :; }
        z() { :; }
        rig_error() { echo "rig error: $*" > "$T/why"; exit 2; }
        eval "$fn"
        eval "$gone"
        eval "$idle"
        RDIR=$RDIR WORK=$WORK bash -c "$1" & HOLD_PID=$!
        if hold_idle; then echo "idle" > "$T/why"; else echo "ended early" > "$T/why"; fi
        [ -z "$HOLD_PID" ] || kill "$HOLD_PID" 2>/dev/null || true
    )
    echo "$? $(cat "$T/why" 2>/dev/null)"
    rm -f "$T/why"
}
is "a holder that paused with nothing held" \
    "$(paused 'until [ -e "$WORK/hold.pause" ]; do sleep 0.1; done; : > "$WORK/hold.pause.held"; sleep 30')" "0 idle"
is "a verdict while the holder is asked to pause ends the recording for the check" \
    "$(paused 'printf "1\tVERDICT cut 1 is still being uploaded\n" >> "$RDIR/holder.log"; exit 1')" "0 ended early"
is "a holder that ended with 0 while asked to pause is the rig's error" "$(paused 'exit 0')" \
    "2 rig error: the holder ended with 0 while it was asked to pause: "
is "a holder that ended with its error while asked to pause is the rig's error" \
    "$(paused 'printf "1\tERROR HolderError: x\n" >> "$RDIR/holder.log"; exit 2')" \
    "2 rig error: the holder ended with 2 while it was asked to pause: 1	ERROR HolderError: x"
is "edges ends at a verdict while the holder is asked to pause" \
    "$(grep -c '^    hold_idle || { export_pool; return 0; }$' "$SCRIPT")" 1
is "no wait for the holder without a look at whether it lives" \
    "$(grep -c 'kill -0 "$HOLD_PID" 2>/dev/null || { holder_gone "' "$SCRIPT")" 2

# Every wait for the holder takes its status with ||, outside cleanup
# (which runs with set +e): a bare one ends the recording at its status.
bare=$(awk '/^cleanup\(\) \{$/ { c = 1 } c && /^}$/ { c = 0; next } !c && /wait "\$HOLD_PID"/ && !/wait "\$HOLD_PID" 2>\/dev\/null \|\|/ { print NR": "$0 }' "$SCRIPT")
is "no bare wait for the holder" "$bare" ""
n=$(grep -c 'holder_ended "' "$SCRIPT")
is "the holder's leave, its stop and an early end all go through holder_ended" "$n" 3

# The daemon's start as unostore has it: PRE_SERVE pauses the watcher
# (WORK/watch.pause) and the watcher must start paused. A stand-in
# watcher says whether the pause was there when it started. -> "paused"
# or "not paused".
begin=$(sed -n '/^begin_daemon() {$/,/^}$/p' "$SCRIPT")
wstart=$(sed -n '/^watcher_start() {$/,/^}$/p' "$SCRIPT")
is "begin_daemon and watcher_start are in the script" "$([ -n "$begin" ] && [ -n "$wstart" ] && echo yes)" yes
started() { # pre-serve-body
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/s; WORK=$T/sw; HERE=$T/sh; RUN=$T/sr; VOL=$T/sv; NAME=rec
        rm -rf "$RDIR" "$WORK" "$HERE"; mkdir -p "$RDIR" "$WORK" "$HERE"
        printf 'import os, sys\nopen(sys.argv[1] + "/seen", "w").write("paused" if os.path.exists(os.environ["CUT_WATCH_PAUSE"]) else "not paused")\n' \
            > "$HERE/cut_watch.py"
        UPLOAD=1; HOLD=0; VDEV_MB=1; DEV=d; SKYZFSD=true; NODEB=true; S3_ENDPOINT=e; S3_BUCKET=b
        # As cut-record.sh sources it: `true help` offers no choice.
        # shellcheck source=tests/lib/skz-plain.sh
        . "$KDIR/../lib/skz-plain.sh"
        log() { :; }
        nodeb() { :; }
        serve_start() { :; }
        rig_error() { echo "rig error: $*" > "$T/why"; exit 2; }
        eval "pre() { $1; }"
        PRE_SERVE=pre
        touch "$WORK/watch.pause"     # a pause left by the recording before
        eval "$wstart"
        eval "$begin"
        begin_daemon
        wait "$WATCH_PID"
        cat "$RDIR/seen" > "$T/why"
    )
    echo "$? $(cat "$T/why" 2>/dev/null)"
    rm -f "$T/why"
}
is "a pause PRE_SERVE asked for holds past the watcher's start" "$(started 'touch "$WORK/watch.pause"')" "0 paused"
is "a pause left from the recording before does not" "$(started ':')" "0 not paused"

# The other writer's act (umoved, urow): a row that moved between the
# look and the act (node B's exit 6) means look again and act again, up
# to five times. A stand-in look writes a row whose number counts the
# looks, on group 40; the stand-in act ends with 6 where the row it was
# given is not the last look's, or until the number reaches MOVES+1, and
# ignores the row it was given where UNGUARDED is 1. Each call on a row
# that is not the last look's is a control. -> "acted on N after K
# agains, C controls on groups G, L logged", C counting the calls, G the
# groups they named, L the lines of guard-controls.txt; or what ended
# it.
oact=$(sed -n '/^other_act() {$/,/^}$/p' "$SCRIPT")
rcut=$(grep '^rowcut() ' "$SCRIPT")
rskey=$(grep '^skey() ' "$SCRIPT")
is "other_act and rowcut are in the script" "$([ -n "$oact" ] && [ -n "$rcut" ] && echo yes)" yes
acted() { # moves [unguarded]
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/a; NAME=rec; MOVES=$1; UNGUARDED=${2:-0}; rm -rf "$RDIR"; mkdir -p "$RDIR"; : > "$RDIR/looks"
        log() { :; }
        rig_error() { echo "rig error: $*" > "$T/why"; exit 2; }
        eval "$rcut"
        eval "$oact"
        before_other() { echo x >> "$RDIR/looks"; printf 'row\tab\t%s\t40\n' "$(wc -l < "$RDIR/looks")" > "$RDIR/$1-row.txt"; }
        act() {
            local cur
            cur=$(wc -l < "$RDIR/looks")
            { [ "$2" = "$cur" ] && [ "$3" = 40 ]; } || echo "$3" >> "$RDIR/control-calls"
            [ "$UNGUARDED" = 1 ] || { [ "$2" = "$cur" ] && [ "$3" = 40 ]; } || return 6
            [ "$cur" -gt "$MOVES" ] || return 6
            echo "$1 $2 $3" > "$RDIR/acted"
        }
        other_act step act
        echo "acted on $(cat "$RDIR/acted") after $(cat "$RDIR/acts-again.txt" 2>/dev/null | wc -l) agains," \
            "$(wc -l < "$RDIR/control-calls") controls on groups $(sort -u "$RDIR/control-calls" | paste -sd, -)," \
            "$(wc -l < "$RDIR/guard-controls.txt") logged" > "$T/why"
    )
    echo "$? $(cat "$T/why" 2>/dev/null)"
    rm -f "$T/why"
}
is "an act on the row as read" "$(acted 0)" "0 acted on ab 1 40 after 0 agains, 1 controls on groups 0, 1 logged"
is "a row that moved twice: the third look's row" "$(acted 2)" "0 acted on ab 3 40 after 2 agains, 3 controls on groups 0, 3 logged"
is "a row that moved five times is the rig's error" "$(acted 5)" \
    "2 rig error: node B's act at step found the row moved five times in a row"
is "an act that does not check the row it was given is the rig's error" "$(acted 0 1)" \
    "2 rig error: node B's act at step on the row ab:1:0, which it did not read, ended with 0, not 6: the guard is not wired"

# The look before the other writer's act: where the daemon cuts after
# the look, the watcher cannot fetch that cut under that head, and the
# look is taken again (run 44280164949, urow). A stand-in node B's row
# names cut L at look L, and its later read names cut L+1 while L is at
# most MOVES; the stand-in watcher fetches the cut a look names once L
# is past MOVES. The stand-in drain's status says cut group 39, one
# before the row's, at its first STALE looks (F1), then AFTER (40, the
# row's, unless given). -> "fetched
# N after K looks again, synced S", or what ended it.
bother=$(sed -n '/^before_other() {$/,/^}$/p' "$SCRIPT")
is "before_other is in the script" "$([ -n "$bother" ] && echo yes)" yes
looked() { # moves [pool imported: 1 or 0] [stale looks] [the status's group after them]
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/b; NAME=rec; POOL=p; MOVES=$1; UP=${2:-1}; STALE=${3:-0}; AFTER=${4:-40}; rm -rf "$RDIR"; mkdir -p "$RDIR"; : > "$RDIR/looks"
        log() { :; }
        sleep() { :; }
        rig_error() { echo "rig error: $*" > "$T/why"; exit 2; }
        zpool() { [ "$UP" = 1 ]; }
        z() { shift; echo x >> "$RDIR/syncs"; }
        drain() {
            echo x >> "$RDIR/drains"
            local cg=$AFTER
            [ "$(wc -l < "$RDIR/drains")" -gt "$STALE" ] || cg=39
            printf 'seconds 0\nupload_state idle\ncuts_held 0\ncut_group %s\n' "$cg" > "$RDIR/$1"
        }
        eval "$rcut"
        eval "$rskey"
        eval "$bother"
        nbrow() {
            local k
            case $1 in
            *-row.txt)
                echo x >> "$RDIR/looks"; k=$(wc -l < "$RDIR/looks")
                [ "$k" -le "$MOVES" ] || printf '%s\t40\tst\thd\n' "$k" >> "$RDIR/uploaded.tsv" ;;
            *) k=$(wc -l < "$RDIR/looks"); [ "$k" -gt "$MOVES" ] || k=$((k + 1)) ;;
            esac
            printf 'head\thd\t4\nrow\tst\t%s\t40\n' "$k" > "$RDIR/$1"
        }
        before_other step
        echo "fetched $(rowcut step-row.txt) after $(cat "$RDIR/looks-again.txt" 2>/dev/null | wc -l) looks again," \
            "synced $(cat "$RDIR/syncs" 2>/dev/null | wc -l)" > "$T/why"
    )
    echo "$? $(cat "$T/why" 2>/dev/null)"
    rm -f "$T/why"
}
is "a cut the watcher fetched" "$(looked 0)" "0 fetched st 1 40 after 0 looks again, synced 1"
is "a daemon that cut after two looks: the third look's cut" "$(looked 2)" "0 fetched st 3 40 after 2 looks again, synced 3"
is "a pool not imported is not synced" "$(looked 0 0)" "0 fetched st 1 40 after 0 looks again, synced 0"
is "a row that moved on five times is the rig's error" "$(looked 5)" \
    "2 rig error: the row or the status moved on after the look before step five times in a row"
is "a status one upload older than its row: the look again" "$(looked 0 1 1)" \
    "0 fetched st 2 40 after 1 looks again, synced 2"
is "a status ahead of its row (a cut held, or abandoned): the judge's, no look again" "$(looked 0 1 0 41)" \
    "0 fetched st 1 40 after 0 looks again, synced 1"
is "a status older than its row five times is the rig's error" "$(looked 0 1 5)" \
    "2 rig error: the row or the status moved on after the look before step five times in a row"

# bound's volume is written through at its create (--zero-fill), so that
# it has no holes and its first writes are copied; boundsparse's is not
# (M2.4e). The course's settings, as record() has them, then the create.
course=$(sed -n '/^record() {$/,/^}$/p' "$SCRIPT" | sed -n '/^    case \$1 in$/,/^    esac$/p')
is "record() sets the courses' settings: bound's, abound's and aboundd's (the agent rig's bound courses)" \
    "$(grep -c 'CREATE_ARGS' <<< "$course")" 3
args_for() { ( CREATE_ARGS=(); set -- "$1"; eval "$course"; echo "${CREATE_ARGS[*]}" ) 2>&1; }
is "bound: --zero-fill" "$(args_for bound)" "--zero-fill"
is "abound: --zero-fill" "$(args_for abound)" "--zero-fill"
is "aboundd: --zero-fill" "$(args_for aboundd)" "--zero-fill"
is "boundsparse: sparse" "$(args_for boundsparse)" ""
is "life: sparse" "$(args_for life)" ""
is "the create takes the course's arguments" \
    "$(grep -c '"$SKYZFSD" create --dir "$VOL" .*"${CREATE_ARGS\[@\]}"' "$SCRIPT")" 1
is "boundsparse is a course of the held cuts, and does what bound does" \
    "$(grep -cx 'HELD_ONLY="bound boundsparse edges takeover failed"' "$SCRIPT")$(grep -cx 'rec_boundsparse() { rec_bound; }' "$SCRIPT")" 11

# rec_bound reads the status once the ten writes are synced and while
# the holder is still paused, the first cut held (status-bound-held.txt,
# cut_copied_held in cut_daemon_check.py), and lets it go after.
rb=$(sed -n '/^rec_bound() {$/,/^}$/p' "$SCRIPT")
# shellcheck disable=SC2034,SC2317,SC2329  # the stubs and names are rec_bound's, run through eval
bound_trace() { (
    WORK=$(mktemp -d); MNT=/nonexistent; POOL=p
    create_pool() { echo "create paused=$([ -e "$WORK/hold.pause" ] && echo yes || echo no)"; }
    dd() { echo dd; }
    sleep() { echo "sleep $1"; }
    z() { echo "z $*"; }
    ustatus() { echo "status $1 paused=$([ -e "$WORK/hold.pause" ] && echo yes || echo no)"; }
    load() { echo "load $1"; }
    export_pool() { echo export; }
    eval "$rb"; rec_bound; rm -rf "${WORK:?}"
) 2>&1; }
is "rec_bound: paused before the create, the writes, a wait, then the status while paused, then the let-go" \
    "$(bound_trace | grep -c '^dd$') $(bound_trace | head -n 1) $(bound_trace | tail -n 5 | tr '\n' ';')" \
    "10 create paused=yes z 60 zpool sync p;sleep 0.3;status status-bound-held.txt paused=yes;load 2;export;"

# status_until reads the status again, with nothing done to the pool,
# until a count the daemon posts on its own shows (run 45529175986: the
# peer refused, and control_peer 0 in the status read right after it).
su_fn=$(sed -n '/^status_until() {$/,/^}$/p' "$SCRIPT")
is "status_until is in the script" "$([ -n "$su_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # the stubs and names are status_until's, run through eval
until_trace() { ( # the count each look reads, the limit
    RDIR=$(mktemp -d); NAME=pchannel; looks=0
    read -r -a counts <<< "$1"
    ustatus() { echo "control_peer ${counts[$looks]}" > "$RDIR/$1"; looks=$((looks + 1)); }
    skey() { sed -n "s/^$2 //p" "$RDIR/$1" | head -n 1; }
    sleep() { :; }
    log() { echo "log $*"; }
    eval "$su_fn"
    status_until s.txt control_peer 1 "$2"; rc=$?
    echo "$rc looks=$looks file=$(cat "$RDIR/s.txt")"; rm -rf "${RDIR:?}"
) 2>&1; }
is "status_until: the count shows at the third look" "$(until_trace "0 0 1 1" 10)" "0 looks=3 file=control_peer 1"
is "status_until: a count already there is one look" "$(until_trace "2" 10)" "0 looks=1 file=control_peer 2"
is "status_until: a count that never shows is 1, said, after the last look" \
    "$(until_trace "0 0" 0)" "log pchannel: the status's control_peer was 0, not at least 1, 0 s on
1 looks=1 file=control_peer 0"
is "pchannel waits for the peer's count before it reads the channel's status" \
    "$(sed -n '/^rec_pchannel() {$/,/^}$/p' "$SCRIPT" | grep -A3 '^    ppeer$' | grep -c '^    status_until channel-status.txt control_peer 1 10 || true$')" 1

# row_past reads node B's row until it names a cut counted after C of
# group G or later (the premises of prewind and pkill, #139's B2 and B3),
# nudging the pool between looks only when asked to.
rp_fn=$(sed -n '/^row_past() {$/,/^}$/p' "$SCRIPT")
is "row_past is in the script" "$([ -n "$rp_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # the stubs and names are row_past's, run through eval
rowpast_trace() { ( # the rows each look reads ("N G" or "-"), C, G, the limit, nudge
    RDIR=$(mktemp -d); NAME=course; MNT=$RDIR; POOL=p; looks=0
    read -r -a rows <<< "$1"
    nbrow() { local r=${rows[$looks]}; looks=$((looks + 1)); [ "$r" = - ] && : > "$RDIR/$1" ||
        printf 'row\tS\t%s\t%s\n' "${r%,*}" "${r#*,}" > "$RDIR/$1"; }
    rowcut() { awk -F '\t' '$1 == "row" && NF == 4 { print $2, $3, $4 }' "$RDIR/$1"; }
    dd() { echo dd; }
    z() { echo "z $*"; }
    sleep() { :; }
    log() { echo "log $*"; }
    eval "$rp_fn"
    row_past r.txt "$2" "$3" "$4" ${5:+"$5"}; rc=$?
    echo "$rc looks=$looks"; rm -rf "${RDIR:?}"
) 2>&1; }
is "row_past: the third row is past C and G" "$(rowpast_trace "7,50 8,49 8,50" 7 50 10)" "0 looks=3"
is "row_past: nudges between looks when asked, not after the last" \
    "$(rowpast_trace "7,50 8,50" 7 50 10 nudge)" "dd
z 60 zpool sync p
0 looks=2"
is "row_past: a cut at C is not past it, and the limit is 1, said" \
    "$(rowpast_trace "7,60" 7 50 0)" "log course: node B's row names cut 7 of group 60 (S), not one after 7 of group 50 or later, 0 s on
1 looks=1"
is "row_past: no row at all is said as none" \
    "$(rowpast_trace "-" 7 50 0)" "log course: node B's row names cut none of group none, not one after 7 of group 50 or later, 0 s on
1 looks=1"

# end_row reads node B's row at a course's end once the uploader is at
# rest, until two reads agree (run 45690023761, uv1: a read across a
# commit named the head of one and the row of the other).
er_fn=$(sed -n '/^end_row() {$/,/^}$/p' "$SCRIPT")
is "end_row is in the script" "$([ -n "$er_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # the stubs are end_row's, run through eval
endrow_trace() { ( # the reads, each "HEAD:COMMIT:EXPIRY"
    RDIR=$(mktemp -d); looks=0
    read -r -a reads <<< "$1"
    drain() { echo "drain $1"; }
    nbrow() { local r=${reads[$looks]}; looks=$((looks + 1)); IFS=: read -r h c e <<< "$r"
        printf 'head\t%s\t3\nrow\tS\t8\t14\nrow_commit\t%s\nlease\tme\t1\t%s\n' "$h" "$c" "$e" > "$RDIR/$1"; }
    sleep() { :; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$er_fn"
    end_row; rc=$?
    echo "$rc looks=$looks head=$(awk -F '\t' '$1 == "head" { print $2 }' "$RDIR/end-row.txt") reads=$(grep -c '^read ' "$RDIR/end-rows.txt")"
    rm -rf "${RDIR:?}"
) 2>&1; }
is "end_row: a torn first read, then two that agree: drained first, the last kept" \
    "$(endrow_trace "a:b:1 b:b:2 b:b:3")" "drain end-drain.txt
0 looks=3 head=b reads=3"
is "end_row: the lease's expiry is not compared" "$(endrow_trace "b:b:1 b:b:2")" "drain end-drain.txt
0 looks=2 head=b reads=2"
is "end_row: ten reads that never agree are the rig's error" \
    "$(endrow_trace "a:a:1 b:b:1 a:a:1 b:b:1 a:a:1 b:b:1 a:a:1 b:b:1 a:a:1 b:b:1")" "drain end-drain.txt
rig_error node B's row at the end did not read the same twice in a row in ten reads (end-rows.txt)"
for c in umoved urow uv1 uv1moved ulost; do
    is "$c: ends with end_row after the export" "$(sed -n "/^rec_$c() {\$/,/^}\$/p" "$SCRIPT" | grep -E '^    (export_pool|end_row|nbrow end-row)' | tail -n 2 | tr -d ' ' | tr '\n' ' ')" "export_pool end_row "
done
is "no course reads the end row but through end_row" "$(grep -c 'nbrow end-row.txt' "$SCRIPT")" 1

# asked waits for the agent's publish of T to have its answer.
ak_fn=$(sed -n '/^asked() {$/,/^}$/p' "$SCRIPT")
is "asked is in the script" "$([ -n "$ak_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
asked_trace() { ( # agent.tsv's text, T
    RDIR=$(mktemp -d); printf '%b' "$1" > "$RDIR/agent.tsv"
    sleep() { :; }
    eval "$ak_fn"
    asked "$2" 0; echo "rc=$?"; rm -rf "${RDIR:?}"
) 2>&1; }
is "asked: an answered publish of r1" "$(asked_trace '1\t2\tpublish --name r1 --attachment a\t0\taccepted\n' r1)" "rc=0"
is "asked: a publish of r1 with no answer yet" "$(asked_trace '1\t2\tpublish --name r1 --attachment a\t0\t\n' r1)" "rc=1"
is "asked: another name's, or r1's look, is not it" \
    "$(asked_trace '1\t2\tpublish --name r12 --a\t0\taccepted\n1\t2\tprogress --name r1\t0\tpending\n' r1)" "rc=1"

# panew asks T anew with a count read now, and T's last G and manifest.
pn_fn=$(sed -n '/^panew() {$/,/^}$/p;/^preq() /p' "$SCRIPT")
is "panew is in the script" "$([ -n "$pn_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
panew_trace() { ( # the cuts answer, record or not
    RDIR=$(mktemp -d)
    printf 'r1\t50\taa\tbb\t7\t/m\t48\n' > "$RDIR/published.tsv"
    pagent() { echo "$1 $*" >> "$RDIR/calls"; [ "$2" = cuts ] && echo "$CUTS"; return 0; }
    pask() { echo "pask $*"; }
    rig_error() { echo "rig_error $*"; exit 2; }
    CUTS=$1
    eval "$pn_fn"
    panew r1-anew r1 "$2"
    tail -n 1 "$RDIR/published.tsv"; rm -rf "${RDIR:?}"
) 2>&1; }
A32=$(printf 'a%.0s' $(seq 32)); S32=$(printf 'b%.0s' $(seq 32))
is "panew: asked with the count read now, G and the manifest of the last request, and recorded" \
    "$(panew_trace "cuts attachment=$A32 state=$S32 count=19 group=33 opens=itself" record)" \
    "pask r1-anew publish r1 $A32 $S32 19 50 /m
r1	50	$A32	$S32	19	/m	48"
is "panew: not recorded without record" \
    "$(panew_trace "cuts attachment=$A32 state=$S32 count=19 group=33 opens=itself" '')" \
    "pask r1-anew publish r1 $A32 $S32 19 50 /m
r1	50	aa	bb	7	/m	48"
is "panew: a cuts answer with no state is the rig's error" \
    "$(panew_trace "cuts attachment=$A32 state=none count=0 group=none opens=none" record)" \
    "rig_error a cuts answer the rig cannot read: cuts attachment=$A32 state=none count=0 group=none opens=none"

# pland asks anew, and once more after `refused rewound` alone: a second
# refusal is the publish's end.
pl_fn=$(sed -n '/^pland() {$/,/^}$/p;/^pend() /p' "$SCRIPT")
is "pland is in the script" "$([ -n "$pl_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
pland_trace() { ( # what each ask and wait answers in turn, a word each
    RDIR=$(mktemp -d); NAME=course
    # shellcheck disable=SC2086  # one answer a word
    printf '%s\n' $1 > "$RDIR/answers"
    next() { local a; a=$(head -n 1 "$RDIR/answers"); sed -i 1d "$RDIR/answers"; echo "${a//_/ }"; }
    panew() { echo "panew $*" >> "$RDIR/calls"; pend "$1" "$(next)"; }
    pwait() { echo "pwait $*" >> "$RDIR/calls"; pend "$1" "$(next)"; }
    log() { :; }
    eval "$pl_fn"
    printf 'before\tx\n' > "$RDIR/ends.tsv"
    pland tk tk 600 record
    pend after y
    cat "$RDIR/calls" "$RDIR/ends.tsv"; rm -rf "${RDIR:?}"
) 2>&1; }
PL_ONCE='panew tk-anew tk record
pwait tk-end tk 600 sync'
is "pland: published at the first ask, none marked" \
    "$(pland_trace "accepted done_commit=1")" "$PL_ONCE
before	x
tk-marked	none
tk-anew	accepted
tk-end	done commit=1
after	y"
is "pland: a mark ends the first, asked anew once more" \
    "$(pland_trace "accepted refused_rewound_a_rewind accepted done_commit=1")" "$PL_ONCE
$PL_ONCE
before	x
tk-marked	refused rewound a rewind
tk-anew	accepted
tk-end	done commit=1
after	y"
is "pland: a mark between the count read and the ask counts as the one" \
    "$(pland_trace "refused_rewound_x accepted done_commit=1")" "panew tk-anew tk record
$PL_ONCE
before	x
tk-marked	refused rewound x
tk-anew	accepted
tk-end	done commit=1
after	y"
is "pland: a second refusal is the end, not asked again" \
    "$(pland_trace "accepted refused_rewound_x accepted refused_rewound_y accepted done")" "$PL_ONCE
$PL_ONCE
before	x
tk-marked	refused rewound x
tk-anew	accepted
tk-end	refused rewound y
after	y"
is "pland: another refusal is the end at once" \
    "$(pland_trace "accepted refused_taken accepted done")" "$PL_ONCE
before	x
tk-marked	none
tk-anew	accepted
tk-end	refused taken
after	y"

# past_top syncs a group at a time until the newest cut opens as itself.
pt_fn=$(sed -n '/^past_top() {$/,/^}$/p' "$SCRIPT")
is "past_top is in the script" "$([ -n "$pt_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
past_top_trace() { ( # the opens of each cuts answer in turn, the limit
    RDIR=$(mktemp -d); MNT=$RDIR; NAME=course
    # shellcheck disable=SC2086  # one answer a word
    printf '%s\n' $1 > "$RDIR/opens"
    pagent() { local o; o=$(head -n 1 "$RDIR/opens"); sed -i 1d "$RDIR/opens"; echo "cuts count=1 opens=${o/:/ }"; }
    z() { echo sync >> "$RDIR/syncs"; }
    dd() { :; }; sleep() { :; }
    log() { echo "log $*"; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$pt_fn"
    past_top "$2"; echo "rc=$? syncs=$(wc -l < "$RDIR/syncs" 2>/dev/null || echo 0)"; rm -rf "${RDIR:?}"
) 2>&1; }
is "past_top: rewind, rewind, itself: two syncs, then done" \
    "$(past_top_trace "rewind rewind itself" 60)" "log course: the newest cut opens as itself: cuts count=1 opens=itself
rc=0 syncs=2"
is "past_top: a limit passed with no cut opening as itself is the rig's error" \
    "$(past_top_trace "rewind rewind" 0)" "rig_error no cut opened as itself 0 s on: cuts count=1 opens=rewind"
# Protocol 3 (M2.7b-1): the answer ends with rewound=R.
is "past_top: protocol 3's rewind, then itself with rewound=: one sync, then done" \
    "$(past_top_trace "rewind:rewound=95 itself:rewound=95" 60)" \
    "log course: the newest cut opens as itself: cuts count=1 opens=itself rewound=95
rc=0 syncs=1"
is "past_top: protocol 3's rewind alone is never itself" \
    "$(past_top_trace "rewind:rewound=95" 0)" "rig_error no cut opened as itself 0 s on: cuts count=1 opens=rewind rewound=95"
# With above, a cut that opens as itself counts only with C above R
# (run 49938682463, ptrimkd: count 54, rewound=54).
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
pt_above_trace() { ( # the answers' count:rewound in turn, the limit
    RDIR=$(mktemp -d); MNT=$RDIR; NAME=course
    # shellcheck disable=SC2086  # one answer a word
    printf '%s\n' $1 > "$RDIR/a"
    pagent() { local o; o=$(head -n 1 "$RDIR/a"); sed -i 1d "$RDIR/a"; echo "cuts count=${o%:*} group=7 opens=itself rewound=${o#*:}"; }
    z() { echo sync >> "$RDIR/syncs"; }
    dd() { :; }; sleep() { :; }
    log() { echo "log $*"; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$pt_fn"
    past_top "$2" above; echo "rc=$? syncs=$(wc -l < "$RDIR/syncs" 2>/dev/null || echo 0)"; rm -rf "${RDIR:?}"
) 2>&1; }
is "past_top above: itself at C = R twice, then C above R: two syncs" \
    "$(pt_above_trace "54:54 55:55 56:55" 60)" "log course: the newest cut opens as itself: cuts count=56 group=7 opens=itself rewound=55
rc=0 syncs=2"
is "past_top above: C never above R is the rig's error" \
    "$(pt_above_trace "54:54" 0)" "rig_error no cut opened as itself 0 s on: cuts count=54 group=7 opens=itself rewound=54"
is "past_top without above: itself at C = R is done" \
    "$(past_top_trace "rewind:rewound=1 itself:rewound=1" 60)" "log course: the newest cut opens as itself: cuts count=1 opens=itself rewound=1
rc=0 syncs=1"
is "past_top: opens=itselfx is not itself" \
    "$(past_top_trace "itselfx" 0)" "rig_error no cut opened as itself 0 s on: cuts count=1 opens=itselfx"

# The order the premises need (#139's B2 and B3).
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
is "prewind: asks (refused rewound), brings the store back, waits for the rewind cut's commit, passes the abandoned top, then asks anew" \
    "$(order_of rec_prewind '^    (pflow|asked|bash -c "\$S3_UP"|row_past|rm -f "\$WORK/watch.pause"|past_top|panew|pwait)')" \
    "pflow bash row_past rm past_top panew pwait "
is "pkill: tk asked again as it was, then anew with a count read then" \
    "$(order_of rec_pkill '^    (pask tk-after|pagain|pland tk tk 600 record$)')" \
    "pask pagain pland "
is "prewind: the agent does not sync groups itself" \
    "$(sed -n '/^rec_prewind() {$/,/^}$/p' "$SCRIPT" | grep -c 'pflow r1 .*--sync')" 0
is "pkill: withdraws, waits for a commit past tw's G, reads the status, then asks tk and kills" \
    "$(order_of rec_pkill '^    (pask tw-withdraw|row_past|ustatus|pflow tk|kill_serve)')" \
    "pask row_past ustatus pflow kill_serve "
is "pchannel: records the socket's mode before the rig widens it" \
    "$(sed -n '/^ppeer() {$/,/^}$/p' "$SCRIPT" | grep -nE '^    (stat -c %a "\$sock"|chmod 0666)' | cut -d: -f2 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "stat chmod "

is "prewind: reads the abandoned top after the export and before the rewind" \
    "$(order_of rec_prewind '^    (export_pool|out=\$\(pagent ask cuts|echo "\$top"|import_pool -T)')" \
    "export_pool out=\$(pagent echo import_pool export_pool "
top_line=$(sed -n '/^rec_prewind() {$/,/^}$/p' "$SCRIPT" | grep -m1 '^    top=')
is "prewind's top line is in the script" "$([ -n "$top_line" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2154  # out and top are the top line's, run through eval
is "prewind's top is the group of the cuts answer" \
    "$(out='cuts attachment=a state=b count=19 group=43 opens=itself'; eval "$top_line"; echo "$top")" 43
# shellcheck disable=SC2034,SC2154  # out and top are the top line's, run through eval
is "prewind's top before any cut is empty (the rig's error)" \
    "$(out='cuts attachment=a state=b count=0 group=none opens=none'; eval "$top_line"; echo "[$top]")" "[]"

# rec_pkillat's steps, and which requests asked anew are the ones judged
# (#140's review, N5): r1, tk and m1 by the request asked anew, p1 by its
# first, since the publish found was made for it.
pk_fn=$(sed -n '/^rec_pkillat() {$/,/^}$/p' "$SCRIPT")
is "pkillat: after the take-over, asks how T stands, asks again, then anew, waits, and looks at p1" \
    "$(grep -nE '^ +(pask "\$t-after"|pagain "\$t-again"|if \[ "\$t" = p1 \]|pland "\$t" "\$t" 600|pask "\$t-look" look|else)' <<< "$pk_fn" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "pask pagain if pland pask else pland "
is "pkillat: p1 asked anew is not recorded, the others are" \
    "$(sed -n '/^    if \[ "\$t" = p1 \]; then$/,/^    fi$/p' <<< "$pk_fn" | grep -E '^ +pland ' | sed 's/^ *//')" \
    'pland "$t" "$t" 600
pland "$t" "$t" 600 record'
is "every panew and pland of the script, with its arguments" \
    "$(grep -E '^ +(panew|pland) ' "$SCRIPT" | sed 's/^ *//')" \
    'panew "$1-anew" "$2" "${4:-}"
panew r1-anew r1 record
pland tk tk 600 record
pland "$t" "$t" 600
pland "$t" "$t" 600 record'
is "pkillat: asking again records nothing (the take-over's request is refused)" \
    "$(grep -cE '^ +pagain (tk-again|"\$t-again") .* record$' "$SCRIPT")" 0

# prewindf: f1 pends, then the pool is exported, its newest root block
# zeroed and imported with -F or else -FX; f1's end is read after that, with the
# pool synced between looks (the lead's addition to M2.6a's rig).
is "prewindf: f1 pends, export, the root block zeroed, import -F (or -FX), then f1's end" \
    "$(order_of rec_prewindf '^    (pflow f1|export_pool|zero_newest_root|import_rewind_f|import_pool|pwait f1-end)')" \
    "pflow export_pool zero_newest_root import_rewind_f pwait export_pool "
is "prewindf: f1 is asked with G far above, so that it waits, and lives 900 s (its premise's expiry)" \
    "$(sed -n '/^rec_prewindf() {$/,/^}$/p' "$SCRIPT" | grep -c '^    pflow f1 f1 --group-plus 1000000 --expiry-s 900 ')" 1
# The workflow runs every publish course by default (#141's review).
WF=${SCRIPT%/*}/../../.github/workflows/skyzfs-publish-rig.yml
is "the publish rig's default courses are the script's publish courses" \
    "$(sed -n 's/.*\${COURSES:-\([a-z ]*\)}.*/\1/p' "$WF")" \
    "$(sed -n 's/^PUBLISH_NAMED="\(.*\)"$/\1/p' "$SCRIPT")"
is "prewindf: f1's end is read with the pool synced between looks" \
    "$(sed -n '/^rec_prewindf() {$/,/^}$/p' "$SCRIPT" | grep -c '^    pwait f1-end f1 [0-9]* sync$')" 1
is "rewindf zeroes the root block and imports as prewindf does" \
    "$(order_of rec_rewindf '^    (export_pool|zero_newest_root|import_rewind_f|committed)')" \
    "export_pool zero_newest_root import_rewind_f committed export_pool "
ir_fn=$(sed -n '/^import_rewind_f() {$/,/^}$/p' "$SCRIPT")
is "import_rewind_f tries -F, then -FX, and says which imported" \
    "$(grep -cE '^    for opt in -F -FX; do$|^    echo "imported with \$how" >> "\$RDIR/rewind-f.txt"$' <<< "$ir_fn")" 2
# prewindc (#141's review, S1): prewindf's control, with nothing zeroed
# and a plain import; c1 is read after a minute of syncs, withdrawn and
# looked at.
is "prewindc: c1 pends, export, a plain import, then c1's end, withdrawal and look" \
    "$(order_of rec_prewindc '^    (pflow c1|export_pool|zero_newest_root|import_rewind_f|import_pool|pwait c1-end|pask c1-withdraw|pask c1-look)')" \
    "pflow export_pool import_pool pwait pask pask export_pool "
is "prewindc: c1 is asked as f1 is, and read with the pool synced between looks" \
    "$(sed -n '/^rec_prewindc() {$/,/^}$/p' "$SCRIPT" | grep -cE '^    pflow c1 c1 --group-plus 1000000 --expiry-s 900 |^    pwait c1-end c1 60 sync$|^    pask c1-withdraw withdraw c1$|^    pask c1-look look c1$')" 4
is "prewindc is a publish course by name" \
    "$(grep -c '^PUBLISH_NAMED=".* prewindc .*"$' "$SCRIPT")" 1
# Looks at names that must be absent: f1 once ended, tw once withdrawn
# and a cut past its G committed.
is "prewindf: f1 is looked at after its end" \
    "$(order_of rec_prewindf '^    (pwait f1-end|pask f1-look look f1$|load 1$)')" "pwait pask load "
is "pkill: tw is looked at after its status, before tk is asked" \
    "$(order_of rec_pkill '^    (ustatus tw-status.txt|pask tw-look look tw$|pflow tk)')" "ustatus pask pflow "
is "prewindf is a publish course by name" \
    "$(grep -c '^PUBLISH_NAMED=".* prewindf .*"$' "$SCRIPT")" 1

# look (M2.6a): at t1 after it was done, at t5 after it expired and at t3,
# never asked validly; at r1 with the store down, before it comes back.
is "pplain: looks at t1 once done, at t5 once expired, and at t3" \
    "$(order_of rec_pplain '^    (pwait t1-again-end|pask t1-look look t1$|pflow t5|pask t5-look look t5$|pask t3-look look t3$)')" \
    "pwait pask pflow pask pask "
is "prewind: looks at r1 with the store down, before it comes back" \
    "$(order_of rec_prewind '^    (bash -c "\$S3_DOWN"|pflow r1|pask r1-look look r1$|bash -c "\$S3_UP")')" \
    "bash pflow pask bash "

# passist (M2.T5's stage 0): an idle pool, a1 carried only by the assist,
# then a minute of assists for a2, which nothing carries, between two
# statuses and before the kstat is kept; then a2 withdrawn and looked at.
is "passist: idle, a1 assisted, idle, a2 assisted between statuses, the kstat kept, then a2 withdrawn and looked at" \
    "$(order_of rec_passist '^    (create_pool|load|pidle|pflow|ustatus|cat "/proc/spl/kstat/zfs/\$POOL/txgs"|pask|export_pool)')" \
    "create_pool load pidle pflow pidle ustatus pflow ustatus cat pask pask export_pool "
is "passist: a1 five groups ahead and a2 far ahead, both assisted" \
    "$(sed -n '/^rec_passist() {$/,/^}$/p' "$SCRIPT" | grep -cE '^    pflow a1 a1 --group-plus 5 --assist |^    pflow a2 a2 --group-plus 1000000 --expiry-s 900 --assist |^    pask a2-withdraw withdraw a2$|^    pask a2-look look a2$|^    cat "/proc/spl/kstat/zfs/\$POOL/txgs" > "\$RDIR/a2-txgs.txt"$')" 5
is "passist is a publish course by name" \
    "$(grep -cE '^PUBLISH_NAMED=".* passist( .*)?"$' "$SCRIPT")" 1

# pretire and pkillret (M2.7b-1): retire a published snapshot, and the
# daemon killed once a retire's transaction landed.
is "pretire and pkillret are publish courses by name" \
    "$(grep -cE '^PUBLISH_NAMED=".* pretire pkillret"$' "$SCRIPT")" 1
is "pkillret serves with the kill after the first retire" \
    "$(grep -c '^        pkillret) SERVE_ARGS=(--kill-at-upload retire:1) ;;$' "$SCRIPT")" 1
steps_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -E "$2" | sed 's/^ *//; s/ *\\$//'; }
is "pretire: e1 and e2 published; e1 retired with e2's commit, looked at, progress, retired, looked at, progress of e1 and e2, listed, retired again; e9; e3 pending, retired, withdrawn" \
    "$(steps_of rec_pretire '^    (pflow|pask|nodeb)')" \
    'pflow e1 e1 --sync --limit-s 300
pflow e2 e2 --sync --limit-s 300
pask e1-other retire e1 "$(pcommit e2)"
pask e1-kept look e1
pask e1-progress progress e1
pask e1-retire retire e1 "$(pcommit e1)"
pask e1-look look e1
pask e1-progress-after progress e1
pask e2-progress progress e2
nodeb refs > "$RDIR/refs-after.txt" 2> "$RDIR/refs-after.err"
pask e1-again retire e1 "$(pcommit e1)"
pask e9 retire e9 "$(pcommit e1)"
pflow e3 e3 --group-plus 1000000 --expiry-s 900 --limit-s 3
pask e3-retire retire e3 "$(pcommit e1)"
pask e3-withdraw withdraw e3'
is "pkillret: k1 published, node B before, retired (the daemon dies), node B between, the take-over, retired again, looked at" \
    "$(steps_of rec_pkillret '^    (pflow|h=|out=|pend|serve_end|printf|nodeb|SERVE_ARGS|serve_start|pask)')" \
    'pflow k1 k1 --sync --limit-s 300
h=$(pcommit k1)
nodeb snap-row --snapshot k1 > "$RDIR/k1-before.txt" 2> "$RDIR/k1-before.err"
out=$(pagent ask retire k1 "$h" 2>> "$RDIR/agent.err") || rc=$?
pend k1-retire "${out:-none (exit $rc)}"
serve_end 5 || rig_error "the daemon'"'"'s pid went away and serve_end did not see it end"
printf '"'"'killed_rc\t%s\n'"'"' "$SERVE_RC" > "$RDIR/kill.tsv"
nodeb snap-row --snapshot k1 > "$RDIR/k1-between.txt" 2> "$RDIR/k1-between.err"
SERVE_ARGS=()
serve_start 2
pask k1-again retire k1 "$h"
pask k1-look look k1'
pc_fn=$(sed -n '/^pcommit() {$/,/^}$/p' "$SCRIPT")
is "pcommit is in the script" "$([ -n "$pc_fn" ] && echo yes)" yes
# shellcheck disable=SC2034  # RDIR is pcommit's, run through eval
pcommit_of() { ( # ends.tsv's text, the label
    RDIR=$(mktemp -d)
    printf '%b' "$1" > "$RDIR/ends.tsv"
    eval "$pc_fn"
    pcommit "$2"; rm -rf "${RDIR:?}"
) 2>&1; }
h1=$(printf 'a%.0s' $(seq 1 64)); h2=$(printf 'b%.0s' $(seq 1 64)); z=$(printf '0%.0s' $(seq 1 64))
is "pcommit: the commit of the label's done" "$(pcommit_of "e1\tdone commit=$h1\ne2\tdone commit=$h2\n" e2)" "$h2"
is "pcommit: the label's last line" "$(pcommit_of "e1\tdone commit=$h1\ne1\tdone commit=$h2\n" e1)" "$h2"
is "pcommit: an end that is not done is 64 zeros" "$(pcommit_of "e1\tpending after 3\n" e1)" "$z"
is "pcommit: no such label is 64 zeros" "$(pcommit_of "e1\tdone commit=$h1\n" e2)" "$z"
is "pcommit: a commit not of 64 hex digits is 64 zeros" "$(pcommit_of "e1\tdone commit=${h1}a\n" e1)" "$z"
is "pcommit: a label that ends like another is not it" "$(pcommit_of "xe1\tdone commit=$h1\n" e1)" "$z"
pidle_fn=$(sed -n '/^pidle() {$/,/^}$/p' "$SCRIPT")
is "pidle counts only the groups that wrote (ZFS 2.4 commits empty ones), and an empty kstat is the rig's error" \
    "$(grep -cE "\\\$3 == \"C\" .*\\\$6 \+ 0 > 0|rig_error \"no group that wrote in" <<< "$pidle_fn")" 2

# pidle's wait (#145's review, G3: plants S2 and S3), on a stand-in kstat
# and a stand-in sleep that moves the clock on at once. The clock is
# bash's SECONDS unset, so a plain variable that only the stand-in moves:
# set, SECONDS also counts the wall clock's seconds, and a second that
# turns during the run adds one (the next look's B2: 3 to 8 runs in 100
# answered off by one). A pidle that never sleeps would then loop for
# ever, so the run is a bash of its own under a limit. -> "idle after N s,
# K sleeps", "error after N s, K sleeps", "no end in 20 s" for the
# limit's 124, or "ended with N" for any other failure of the inner bash
# (#145's third look, N2: a pidle the sed did not find read as a
# time-out).
pidle_body='
    unset SECONDS
    mkdir -p "$T/kstat/p"
    printf "txg birth state ndirty nread nwritten reads writes\n40 1 C 0 0 4096 0 0\n41 1 C 0 0 0 0 0\n" \
        > "$T/kstat/p/txgs"
    g=42 slept=0
    sleep() {
        SECONDS=$((SECONDS + $1)) slept=$((slept + 1))
        if [ "$GROW" ]; then echo "$g 1 C 0 0 512 0 0" >> "$T/kstat/p/txgs"; g=$((g + 1)); fi
    }
    log() { :; }
    rig_error() { echo "error after $SECONDS s, $slept sleeps"; exit 0; }
    POOL=p NAME=t
    eval "${PIDLE_FN//\/proc\/spl\/kstat\/zfs/$T/kstat}"
    SECONDS=0
    pidle "$1" || exit $?
    echo "idle after $SECONDS s, $slept sleeps"'
pidle_run() { # LIMIT [grow]: with grow, a group that wrote at every sleep
    rm -rf "${T:?}/kstat"
    local rc=0
    T=$T PIDLE_FN=$pidle_fn GROW=${2:-} timeout 20 bash -c "$pidle_body" pidle_run "$1" || rc=$?
    case $rc in 0) ;; 124) echo "no end in 20 s" ;; *) echo "ended with $rc" ;; esac
}
is "pidle: a pool whose newest group that wrote stays put is idle after 12 s, not before" "$(pidle_run 120)" "idle after 12 s, 12 sleeps"
is "pidle: a pool that writes a group every second is the rig's error at its limit" "$(pidle_run 30 grow)" \
    "error after 30 s, 30 sleeps"
# The diagnosis itself (N2): a pidle that is not there ends 127, not 124.
is "pidle_run says how the inner bash ended" "$(pidle_fn='' pidle_run 120 2> /dev/null)" "ended with 127"

# Protocol 3 or 2 (M2.7b-1): pchannel learns the daemon's version from
# the greeting it answers `version` with, and sends the others in it.
ch_fn=$(sed -n '/^channel_hello() {$/,/^}$/p' "$SCRIPT")
is "channel_hello is in the script" "$([ -n "$ch_fn" ] && echo yes)" yes
ch_of() { ( # the greeting file's text, or "-" for no file
    eval "$ch_fn"
    d=$(mktemp -d)
    [ "$1" = - ] || printf '%b' "$1" > "$d/g.txt"
    channel_hello "$d/g.txt"; rm -rf "${d:?}"
) 2>&1; }
is "channel_hello: version 3" "$(ch_of 'skyzfs-control 3\n')" "skyzfs-control 3"
is "channel_hello: version 2" "$(ch_of 'skyzfs-control 2\n')" "skyzfs-control 2"
is "channel_hello: version 4" "$(ch_of 'skyzfs-control 4\n')" "skyzfs-control 4"
is "channel_hello: another version offers" "$(ch_of 'skyzfs-control 5\n')" "skyzfs-control ?"
is "channel_hello: a version 3 with more after it offers" "$(ch_of 'skyzfs-control 30\n')" "skyzfs-control ?"
is "channel_hello: an empty file offers" "$(ch_of '')" "skyzfs-control ?"
is "channel_hello: no file offers" "$(ch_of -)" "skyzfs-control ?"
is "channel_hello: only the first line is read" "$(ch_of 'skyzfs-control 9\nskyzfs-control 3\n')" "skyzfs-control ?"
praw_fn=$(sed -n '/^praw() {$/,/^}$/p' "$SCRIPT")
# shellcheck disable=SC2034,SC2317,SC2329  # the stubs and names are praw's, run through eval
praw_args() { ( # what praw hands publish_agent.py, with and without a greeting file
    HERE=/h; RUN=/r; RDIR=$(mktemp -d)
    python3() { shift; echo "args: $*" >&2; cat > /dev/null; }
    pend() { :; }; rig_error() { echo "error $*"; }
    eval "$praw_fn"
    { praw "$@" 2>&1; cat "$RDIR/agent.err"; } | sed "s|$RDIR|RDIR|g"; rm -rf "${RDIR:?}"
) }
is "praw: no greeting file, no fourth argument" "$(praw_args cuts 'x\n')" "args: /h/publish_agent.py raw /r RDIR/agent.tsv cuts"
is "praw: the greeting file is the fourth argument" "$(praw_args version 'x\n' /g/greeting.txt)" \
    "args: /h/publish_agent.py raw /r RDIR/agent.tsv version /g/greeting.txt"
is "pchannel learns the greeting from version, before the others" \
    "$(sed -n '/^rec_pchannel() {$/,/^}$/p' "$SCRIPT" | grep -E '^    (praw|phangup|PCHANNEL_HELLO=|ppeer)' | sed 's/ *$//')" \
    "    praw version 'skyzfs-control 9\\ncuts\\n' \"\$RDIR/channel-greeting.txt\"
    PCHANNEL_HELLO=\$(channel_hello \"\$RDIR/channel-greeting.txt\")
    praw malformed \"\$PCHANNEL_HELLO\\ncuts extra=1\\n\"
    praw name \"\$PCHANNEL_HELLO\\nprogress name=a/b\\n\"
    phangup hungup \"\$PCHANNEL_HELLO\\ncuts\\n\"
    praw cuts \"\$PCHANNEL_HELLO\\ncuts\\n\"
    ppeer"
phangup_fn=$(sed -n '/^phangup() {$/,/^}$/p' "$SCRIPT")
# shellcheck disable=SC2034,SC2317,SC2329  # the stubs and names are phangup's, run through eval
phangup_with() { ( # what phangup hands publish_agent.py, and what it makes of the exit $1
    HERE=/h; RUN=/r; RDIR=$(mktemp -d); stub_rc=$1; shift
    python3() { shift; echo "args: $*" >&2; cat > /dev/null; echo 'hung up'; return "$stub_rc"; }
    pend() { echo "pend $1 $2"; }; rig_error() { echo "error $*"; }
    eval "$phangup_fn"
    { phangup "$@" 2>&1; cat "$RDIR/agent.err"; } | sed "s|$RDIR|RDIR|g"; rm -rf "${RDIR:?}"
) }
is "phangup: its arguments, and the answer pended" "$(phangup_with 0 hungup 'x\n')" \
    "pend hungup hung up
args: /h/publish_agent.py hangup /r RDIR/agent.tsv hungup"
is "phangup: an exit of 1 is the rig's error, not an answer" "$(phangup_with 1 hungup 'x\n' | head -n 1)" \
    "error the hang-up hungup ended 1: args: /h/publish_agent.py hangup /r RDIR/agent.tsv hungup"
is "the peer sends in the learned greeting" \
    "$(sed -n '/^ppeer() {$/,/^}$/p' "$SCRIPT" | grep -c "printf '%s\\\\ncuts\\\\n' \"\$PCHANNEL_HELLO\"")" 1

# A course that failed its volume (afail): no daemon stopped at the end,
# and the cleanup does not export a pool that may be suspended with no
# device under it.
endfn=$(sed -n '/^end() {$/,/^}$/p' "$SCRIPT")
is "end is in the script" "$([ -n "$endfn" ] && echo yes)" yes
ends() { # DAEMON_GONE -> what end did
    # shellcheck disable=SC2034,SC2329
    (
        SERVER=daemon NAME=e OUT=$T/e RDIR=$T/e WORK=$T/e CHECK=none DAEMON_GONE=$1 WORST=0
        rm -rf "$OUT"; mkdir -p "$OUT"; : > "$RDIR/requests.tsv"
        log() { :; }; end_daemon() { printf 'end_daemon '; }
        eval "$endfn"
        end
        cut -f2 "$OUT/recordings.tsv"
    )
}
is "end with the volume failed: no stop" "$(ends 1)" "recorded"
is "end with a daemon: stopped" "$(ends '')" "end_daemon recorded"
cleanfn=$(sed -n '/^cleanup() {$/,/^}$/p' "$SCRIPT")
is "cleanup is in the script" "$([ -n "$cleanfn" ] && echo yes)" yes
cleans() { # POOL_LOST -> what lim was asked
    # shellcheck disable=SC2034,SC2329
    (
        POOL=p POOL_LOST=$1 SERVER=daemon VOL=$T/cv RUN=$T/cr SKYZFSD=skz LW=lw LOWER=lo LOWER_UP="" MH_SAVED=""
        NOFLUSH=$T/none STRAY="" HOLD_PID="" WATCH_PID="" WRITER="" AGENT_PID="" S3_IS_DOWN="" SERVE_PID=""
        ON_RIG_ERROR="" VLOOP="" LLOOP="" MLOOP="" SLOOP=""
        mkdir -p "$VOL"; : > "$T/lims"
        lim() { shift; echo "$*" >> "$T/lims"; }
        dmsetup() { :; }; losetup() { :; }
        eval "$cleanfn"
        cleanup
    )
    tr '\n' ';' < "$T/lims"
}
is "cleanup with the pool lost: no export" "$(cleans 1)" "skz detach --dir $T/cv --run-dir $T/cr;"
is "cleanup: the export" "$(cleans '')" "zpool export -f p;skz detach --dir $T/cv --run-dir $T/cr;"
# watcher_stop: the watcher's end kept. 0 is nothing; 1 with a VERDICT
# line goes to the check; any other end is the rig's error (B1 of #180's
# review: afail's end stops the watcher with it).
stopfn=$(sed -n '/^watcher_stop() {$/,/^}$/p' "$SCRIPT")
is "watcher_stop is in the script" "$([ -n "$stopfn" ] && echo yes)" yes
wstops() { # EXIT LOG_LINE -> what watcher_stop did
    # shellcheck disable=SC2034,SC2329
    (
        WORK=$T/ws RDIR=$T/ws NAME=w; rm -rf "$WORK"; mkdir -p "$WORK"
        printf '1.0\t%s\n' "$2" > "$RDIR/watch.log"
        log() { printf 'log;'; }; rig_error() { printf 'rig_error %s;' "$1"; }
        bash -c "while [ ! -e '$WORK/watch.stop' ]; do sleep 0.05; done; exit $1" & WATCH_PID=$!
        eval "$stopfn"
        watcher_stop
        echo "[$WATCH_PID]"
    )
}
is "watcher_stop: ended 0" "$(wstops 0 stopped)" "[]"
is "watcher_stop: a verdict goes to the check" "$(wstops 1 'VERDICT node B could not read cut 3')" "log;[]"
is "watcher_stop: 1 with no verdict is the rig's error" "$(wstops 1 stopped)" \
    "rig_error the watcher ended with 1: 1.0	stopped;[]"
is "watcher_stop: 2 is the rig's error" "$(wstops 2 'ERROR the last look')" \
    "rig_error the watcher ended with 2: 1.0	ERROR the last look;[]"

# export_pool: an export refused as busy is tried again after each wait
# of EXPORT_WAITS, with what held the pool recorded each time; any other
# failure, or busy after the last wait, is the rig's error at once. A
# stand-in lim fails the first K exports with SAID.
expfn=$(sed -n '/^export_pool() {$/,/^}$/p; /^export_retry() {$/,/^}$/p' "$SCRIPT")
heldfn=$(sed -n '/^export_held() {$/,/^}$/p' "$SCRIPT")
mountsfn=$(sed -n '/^pool_mounts() {$/,/^}$/p' "$SCRIPT")
is "export_pool is in the script" "$(grep -c '^export_\(pool\|retry\)() {$' <<< "$expfn") $([ -n "$heldfn" ] && echo yes)" "2 yes"
is "export_pool: the waits" "$(grep -c '^EXPORT_WAITS="1 2 4 8"$' "$SCRIPT")" 1
exports() { # STATUS:SAID... (one per failed try, the last try exports) -> the calls, then the error or "done"
    # The names are the function's, which eval brings in.
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/x; rm -rf "$RDIR"; mkdir -p "$RDIR"; POOL=p; EXPORT_WAITS="1 2 4 8"
        printf '%s\n' "$@" > "$RDIR/tries"
        session_end() { echo -n "end;"; }
        lim() {
            local one
            echo -n "lim $*;" >&3
            one=$(head -n 1 "$RDIR/tries"); sed -i 1d "$RDIR/tries"
            [ -n "$one" ] || return 0
            echo "${one#*:}" >&2; return "${one%%:*}"
        }
        sleep() { echo -n "sleep $1;" >&3; }
        export_held() { echo -n "held $1 $2;" >&3; }
        rig_error() { echo -n "rig_error $*" >&3; exit 2; }
        eval "$expfn"
        { export_pool 2> "$RDIR/said"; echo -n 'done' >&3; } 3>&1
    )
}
exports_said() { # as exports -> what export_pool wrote to stderr
    exports "$@" > /dev/null
    cat "$T/x/said"
}
B="1:cannot export 'p': pool is busy"
E="lim 120 env LC_ALL=C zpool export p;"
is "export_pool: exported at once" "$(exports)" "end;${E}done"
is "export_pool: busy once, then exported" "$(exports "$B")" "end;${E}held 1 1;sleep 1;${E}done"
is "export_pool: busy at every try" "$(exports "$B" "$B" "$B" "$B" "$B")" \
    "end;${E}held 1 1;sleep 1;${E}held 2 2;sleep 2;${E}held 3 4;sleep 4;${E}held 4 8;sleep 8;${E}held 5 -;rig_error zpool export p failed (status 1, still busy after 5 refusals)"
is "export_pool: any other failure is the rig's at once" "$(exports "1:cannot export 'p': no such pool")" \
    "end;${E}rig_error zpool export p failed (status 1)"
is "export_pool: a time limit is the rig's at once" "$(exports "124:")" \
    "end;${E}rig_error zpool export p failed (status 124)"
is "export_pool: busy, then another failure" "$(exports "$B" "1:cannot export 'p': I/O error")" \
    "end;${E}held 1 1;sleep 1;${E}rig_error zpool export p failed (status 1, after one busy refusal and then another failure)"
# "still busy" only where the last try was refused (the review of #226, D3).
is "export_pool: busy twice, then a time limit" "$(exports "$B" "$B" "124:")" \
    "end;${E}held 1 1;sleep 1;${E}held 2 2;sleep 2;${E}rig_error zpool export p failed (status 124, after 2 busy refusals and then another failure)"
is "export_pool: busy, another failure, busy is not tried again" "$(exports "$B" "1:cannot export 'p': I/O error" "$B")" \
    "end;${E}held 1 1;sleep 1;${E}rig_error zpool export p failed (status 1, after one busy refusal and then another failure)"
# Only the export's own refusal is tried again (the review of #222, S1).
is "export_pool: an unmount's busy is the rig's at once" \
    "$(exports "1:cannot unmount '/p': pool or dataset is busy")" \
    "end;${E}rig_error zpool export p failed (status 1)"
is "export_pool: another pool's busy is the rig's at once" "$(exports "1:cannot export 'q': pool is busy")" \
    "end;${E}rig_error zpool export p failed (status 1)"
# pool_mounts: the pool's datasets and its snapshots (the clone kill
# course's mounted .zfs/snapshot/ct), not another pool's.
printf '%s\n' 'skzcut /skzcut zfs rw 0 0' 'skzcut/fs /skzcut/fs zfs rw 0 0' \
    'skzcut@ct /skzcut/.zfs/snapshot/ct zfs ro 0 0' 'skzcutx /skzcutx zfs rw 0 0' 'skzcutx@ct /x zfs ro 0 0' \
    '/dev/sda1 / ext4 rw 0 0' > "$T/mounts"
is "pool_mounts: the pool's and its snapshots'" "$(POOL=skzcut; eval "$mountsfn"; pool_mounts "$T/mounts" | tr '\n' ' ')" \
    "/skzcut /skzcut/fs /skzcut/.zfs/snapshot/ct "
# export_held: one line per refusal, with none where nothing is mounted
# (no pool of this name is), and the log line.
# shellcheck disable=SC2034,SC2329
held=$(
    set -euo pipefail
    RDIR=$T/h; mkdir -p "$RDIR"; POOL=skz-no-such-pool-$$; SESSION=3; NAME=rec
    log() { echo "log $*"; }
    lim() { shift; "$@"; }
    eval "$heldfn"; eval "$mountsfn"
    EXPORT_TRY_AT=1700.25 EXPORT_RETURNED_AT=1700.5 export_held 2 4 | sed 's/; ZFS commands: .*//'
    EXPORT_TRY_AT='' EXPORT_RETURNED_AT='' export_held 5 - | sed 's/; ZFS commands: .*//'
    cut -f1-5,7,8 "$RDIR/export-busy.tsv"
    awk -F '\t' '{ print NF }' "$RDIR/export-busy.tsv"
)
# N8 of #226's review: a tab in a ZFS command's arguments is not a field.
# shellcheck disable=SC2034,SC2329
tabbed=$(
    set -euo pipefail
    RDIR=$T/ht; mkdir -p "$RDIR"; POOL=skz-no-such-pool-$$; SESSION=3; NAME=rec
    log() { :; }
    lim() { shift; "$@"; }
    ps() { printf '  42  7 zpool zpool export\tskzcut\n'; }
    eval "$heldfn"; eval "$mountsfn"
    EXPORT_TRY_AT=1.0 EXPORT_RETURNED_AT=2.0 export_held 1 1
    awk -F '\t' '{ print NF "|" $6 "|" $8 }' "$RDIR/export-busy.tsv"
)
is "export_held: a tab in a command's arguments is a space" "$tabbed" "8| 42 7 zpool zpool export skzcut |2.0"
# The try's start (Codex on f4ed019) and its return (Codex on 5ff5d74)
# are the last two fields, - where unknown; the last refusal has no wait
# after it.
is "export_held: the line and the log" "$held" \
    "log rec: export of skz-no-such-pool-$$ busy (try 2), again in 4 s; mounts: none; open in them: none
log rec: export of skz-no-such-pool-$$ busy (try 5), no try after it; mounts: none; open in them: none
3	2	4	none	none	1700.25	1700.5
3	5	-	none	none	-	-
8
8"

# export_held with the real lim.sh and stand-in programs on PATH, since
# fuser runs in a shell of its own (the review of #220, D3): mountpoint
# ends 0 for the mount points under $T/hm/m*, 32 for $T/hm/plain and 1
# for any other path; fuser writes its PIDs to stdout and the rest to
# stderr, as psmisc does, and ends FUSER_RC; ps prints PS_OUT and ends
# PS_RC. LIMITS names the programs whose lim reaches its limit (124, with
# what they had written). -> the line's fields 5 and 6, then the
# programs lim ran.
mkdir -p "$T/hm/bin" "$T/hm/m1" "$T/hm/plain"
cat > "$T/hm/bin/mountpoint" <<'SH'
#!/bin/bash
case $2 in */hm/m*) exit 0 ;; */hm/plain) exit 32 ;; *) exit 1 ;; esac
SH
cat > "$T/hm/bin/fuser" <<'SH'
#!/bin/bash
printf '%s\n' "                     USER        PID ACCESS COMMAND" >&2
printf '%s:' "$2" >&2
printf '%s\n' "               root     kernel mount $2" >&2
printf '%s' "                     root     " >&2
printf ' %s' 4242
printf '%s\n' " ..c.. zfs" >&2
exit "${FUSER_RC:-0}"
SH
cat > "$T/hm/bin/ps" <<'SH'
#!/bin/bash
printf '%s' "${PS_OUT:-}"
exit "${PS_RC:-0}"
SH
chmod +x "$T/hm/bin/mountpoint" "$T/hm/bin/fuser" "$T/hm/bin/ps"
held_real() { # MOUNT... (env FUSER_RC, PS_OUT, PS_RC, LIMITS)
    # shellcheck disable=SC2034,SC2329
    (
        set -euo pipefail
        RDIR=$T/hr; rm -rf "$RDIR"; mkdir -p "$RDIR"; POOL=p; SESSION=2; NAME=rec
        PATH=$T/hm/bin:$PATH
        export FUSER_RC PS_OUT PS_RC
        log() { :; }
        # shellcheck source=tests/lib/lim.sh
        . "$KDIR/../lib/lim.sh"
        eval "$(declare -f lim | sed '1s/^lim /lim_real /')"
        lim() {
            local p=$2
            [ "$p" != bash ] || p='fuser'
            echo "$p" >> "$RDIR/lims"
            # At the limit, lim passes on what the program had written.
            case " ${LIMITS:-} " in *" $p "*) "${@:2}" 2>/dev/null || true; return 124 ;; esac
            lim_real "$@"
        }
        eval "$heldfn"
        # The stand-in pool_mounts gives the MOUNTs, whatever it is asked.
        eval "pool_mounts() { printf '%s\n' $(printf '%q ' "$@"); }"
        export_held 1 1
        echo returned
        cut -f5,6 "$RDIR/export-busy.tsv"
        sort -u "$RDIR/lims" | tr '\n' ' '
    )
}
PSL=$(printf '%s\n' " 4242 7 zfs zfs list -t snapshot" " 4300 9 bash bash -c sleep" " 4301 2 zpool zpool sync p")
is "export_held: fuser's PIDs kept, a plain directory and a gone path not handed to fuser, the ZFS commands" \
    "$(PS_OUT=$PSL held_real "$T/hm/m1" "$T/hm/plain" "$T/hm/gone")" \
    "returned
$T/hm/m1: $T/hm/m1: root kernel mount $T/hm/m1 root 4242 ..c.. zfs ; $T/hm/plain: not mounted; $T/hm/gone: gone; 	 4242 7 zfs zfs list -t snapshot 4301 2 zpool zpool sync p 
fuser mountpoint ps "
# fuser and ps that fail (fuser ends 1 when nothing has the mount open)
# do not end it under set -e (the review of #222, D1).
is "export_held: fuser and ps that fail do not end it" \
    "$(FUSER_RC=1 PS_RC=1 held_real "$T/hm/m1")" \
    "returned
$T/hm/m1: $T/hm/m1: root kernel mount $T/hm/m1 root 4242 ..c.. zfs ; 	none
fuser mountpoint ps "
# A limit reached is written as such (#222's N6), with what came before it.
is "export_held: a limit at mountpoint, fuser or ps is written" \
    "$(LIMITS="mountpoint" PS_OUT=$PSL held_real "$T/hm/m1" | sed -n 2p)|$(LIMITS="fuser ps" PS_OUT=$PSL held_real "$T/hm/m1" | sed -n 2p)" \
    "$T/hm/m1: limit; 	 4242 7 zfs zfs list -t snapshot 4301 2 zpool zpool sync p |$T/hm/m1: $T/hm/m1: root kernel mount $T/hm/m1 root 4242 ..c.. zfs limit; 	 4242 7 zfs zfs list -t snapshot 4301 2 zpool zpool sync p limit"
# Under the real lim, fuser in two streams loses its PIDs (D3): the
# stand-in shows it, so the test above would see the old call.
# shellcheck source=tests/lib/lim.sh
is "the stand-in fuser loses its PIDs in two streams under lim" \
    "$( . "$KDIR/../lib/lim.sh"; lim 30 "$T/hm/bin/fuser" -vm /x 2>&1 | tail -n +2 | tr -s ' \n' ' ')" \
    "/x: root kernel mount /x root ..c.. zfs "

# zpool's own words reach the log at each try (S4).
is "export_pool: zpool's refusal is in the log" "$(exports_said "$B")" "cannot export 'p': pool is busy"

# The busy course (by name only): its check and its hook, on files as
# the course leaves them.
bcheck=$(sed -n '/^busy_mark() {$/,/^}$/p; /^busy_check() {$/,/^}$/p' "$SCRIPT")
bfail=$(sed -n '/^busy_failed() {$/,/^}$/p' "$SCRIPT")
is "busy_check and busy_failed are in the script" "$([ -n "$bcheck" ] && [ -n "$bfail" ] && echo yes)" yes
# DIR REFUSED HELD RELEASED EXPORTED [RELEASING]: busy_check's status
# and lines (RELEASING is RELEASED less 0.1 unless given). The rows'
# tries began at BUSY_AT (one time per row), else at 100.5, 101.0, ...,
# and returned at BUSY_BACK (one per row), else 0.25 s after they began.
# EXPORTED is when the successful try returned; it began at
# BUSY_EXPORT_AT, else 0.25 s before. BUSY_EXPORTED replaces the whole
# file busy-exported.
busy_case() {
    local d=$T/busy/$1 k t b
    rm -rf "$d"; mkdir -p "$d"
    # shellcheck disable=SC2206  # the times are words
    local at=(${BUSY_AT:-})
    # shellcheck disable=SC2206  # the times are words
    local back=(${BUSY_BACK:-})
    for k in $(seq 1 "$2"); do
        t=${at[$((k - 1))]:-$(awk -v k="$k" 'BEGIN { printf "%.1f", 100 + k / 2 }')}
        b=${back[$((k - 1))]:-$(awk -v t="$t" 'BEGIN { if (t ~ /^[0-9.]+$/) printf "%.2f", t + 0.25; else print "-" }')}
        printf '1\t%s\t1\tmounts\tusers\tprocs\t%s\t%s\n' "$k" "$t" "$b" >> "$d/export-busy.tsv"
    done
    [ "$3" = - ] || echo "$3" > "$d/busy-held"
    [ "$4" = - ] || echo "$4" > "$d/busy-released"
    if [ -n "${BUSY_EXPORTED+x}" ]; then printf '%s' "$BUSY_EXPORTED" > "$d/busy-exported"
    elif [ "$5" != - ]; then
        printf '%s\t%s\n' "${BUSY_EXPORT_AT:-$(awk -v e="$5" 'BEGIN { printf "%.2f", e - 0.25 }')}" "$5" > "$d/busy-exported"
    fi
    if [ -n "${6:-}" ]; then [ "$6" = - ] || echo "$6" > "$d/busy-releasing"
    elif [ "$4" != - ]; then awk -v r="$4" 'BEGIN { printf "%.1f\n", r - 0.1 }' > "$d/busy-releasing"; fi
    (
        eval "$bcheck"
        rc=0; busy_check busy "$d" rec - 0 || rc=$?
        echo "$rc|$(cut -f1,2 "$d/results.tsv" | tr '\t\n' ': ')"
    )
}
is "busy_check: refused, exported after the holder let go" "$(busy_case a 3 100.0 106.0 107.2)" \
    "0|busy_refused:PASS busy_after_release:PASS busy_record:INFO "
# S1 of #226's review: busy_check ends 0 or 2, never 1.
is "busy_check: no refusal is the rig's error, and the retry is NA" "$(busy_case b 0 100.0 106.0 106.1)" \
    "2|busy_refused:ERROR busy_after_release:NA busy_record:INFO "
is "busy_check: no refusal says how long the export took" "$(busy_case b 0 100.0 106.0 106.5 >/dev/null; sed -n 2p "$T/busy/b/results.tsv")" \
    "busy_after_release	NA	no refusal, so no retry: the export ended 6.5 s after the hold and 0.5 s after the release"
is "busy_check: exported after refusals while still held is the rig's error" "$(busy_case c 1 100.0 106.0 103.0)" \
    "2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO "
# Without the hold's marks no refusal is shown to be the handler's.
is "busy_check: no time is the rig's error" \
    "$(busy_case d 2 100.0 - 107.0)|$(busy_case e 2 100.0 106.0 -)|$(busy_case e2 2 - 106.0 107.0)|$(busy_case e3 2 100.0 106.0 107.0 -)" \
    "2|busy_refused:ERROR busy_after_release:ERROR busy_record:INFO |2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO |2|busy_refused:ERROR busy_after_release:ERROR busy_record:INFO |2|busy_refused:ERROR busy_after_release:ERROR busy_record:INFO "
# S2: an export between the clear's two marks is neither.
is "busy_check: exported while the handler was being cleared is the rig's error" \
    "$(busy_case g 2 100.0 106.0 105.5 105.0)" "2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO "
is "busy_check: the line says between the marks" "$(busy_case g 2 100.0 106.0 105.5 105.0 >/dev/null; sed -n 2p "$T/busy/g/results.tsv" | cut -f3)" \
    "exported by a try begun 0.8 s before the clear returned and returned after its first mark: neither before nor after, the rig's error"
# D10 of #226's review (Codex on f5a21bc): only a try begun at or after
# the clear returned shows the retry; one begun before it that returned
# after the clear's first mark is neither, and "before the clear" is
# judged by the try's return.
is "busy_check: a successful try begun before the clear returned is the rig's error, whenever it returned" \
    "$(BUSY_EXPORT_AT=105.8 busy_case q 2 100.0 106.0 107.0)|$(BUSY_EXPORT_AT=104.0 busy_case q2 2 100.0 106.0 109.0)" \
    "2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO |2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO "
# The review of #226, N11: which of the two errors each is.
is "busy_check: begun before the clear and returned after its first mark is neither; returned before it is before" \
    "$(BUSY_EXPORT_AT=104.0 busy_case q3 2 100.0 106.0 109.0 >/dev/null; sed -n 2p "$T/busy/q3/results.tsv" | cut -f3 | cut -c1-39)|$(BUSY_EXPORT_AT=104.0 busy_case q4 2 100.0 106.0 105.0 >/dev/null; sed -n 2p "$T/busy/q4/results.tsv" | cut -f3 | cut -c1-12)" \
    "exported by a try begun 2.0 s before th|exported 0.9"
# N10: a clear's mark that is not a number is no time, not a PASS.
# 1e2 is a number to awk (100) and would pass as a clear before the try.
# D12 (the review of #226; Codex on 249c994): the holder's marks out of
# order show no order. Codex's case: a clear begun at 105.0 whose return
# reads 102.5, and an export from 103.0 to 104.0 that would otherwise pass.
is "busy_check: the holder's marks out of order are the rig's error" \
    "$(BUSY_AT=101.0 BUSY_BACK=102.0 BUSY_EXPORT_AT=103.0 busy_case o1 1 100.0 102.5 104.0 105.0)|$(busy_case o2 2 105.95 106.0 107.2 105.9 >/dev/null; sed -n 2p "$T/busy/o2/results.tsv" | cut -f1-3 | cut -c1-60)" \
    "2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO |busy_after_release	ERROR	the holder's marks are out of order"
is "busy_check: an empty or non-numeric busy-released is no time" \
    "$(busy_case x 2 100.0 '' 107.2 106.0 >/dev/null; sed -n 2p "$T/busy/x/results.tsv" | cut -f1-3 | cut -c1-34)|$(busy_case x2 2 100.0 1e2 107.2 106.0 >/dev/null; sed -n 2p "$T/busy/x2/results.tsv" | cut -f1-3 | cut -c1-34)" \
    "busy_after_release	ERROR	no time (|busy_after_release	ERROR	no time ("
is "busy_check: a successful try begun as the clear returned passes, and says when it began and returned" \
    "$(BUSY_EXPORT_AT=106.0 busy_case r 2 100.0 106.0 107.0 >/dev/null; sed -n 2p "$T/busy/r/results.tsv")" \
    "busy_after_release	PASS	exported by a try begun 0.0 s after the holder let go, which returned 1.0 s after it"
is "busy_check: a successful try that returned before the clear's first mark is exported before it" \
    "$(BUSY_EXPORT_AT=103.0 busy_case s 2 100.0 106.0 104.0 >/dev/null; sed -n 2p "$T/busy/s/results.tsv" | cut -f2,3 | cut -c1-51)" \
    "ERROR	exported 1.9 s before the handler was cleared"
is "busy_check: busy-exported without both times, or not numbers, is no time" \
    "$(BUSY_EXPORTED=$'107.0\n' busy_case t 2 100.0 106.0 -)|$(BUSY_EXPORTED=$'x\t107.0\n' busy_case t2 2 100.0 106.0 -)|$(BUSY_EXPORTED=$'106.5\t107.0\n106.6\t107.1\n' busy_case t3 2 100.0 106.0 -)" \
    "2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO |2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO |2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO "
is "busy_check: 1 refused try" "$(busy_case h 1 100.0 106.0 107.0 >/dev/null; sed -n 1p "$T/busy/h/results.tsv" | cut -f3)" \
    "1 of 1 refused try begun and refused while the fault handler was in place"
is "busy_check: the record's first line, tabs as spaces" "$(busy_case f 2 1 2 3 >/dev/null; sed -n 3p "$T/busy/f/results.tsv")" \
    "busy_record	INFO	1 1 1 mounts users procs 100.5 100.75"
# Codex on f4ed019: refusals of tries that began after the clear's first
# mark, or before the hold, or at no known time, do not show the handler
# holding the pool. The clear began at 105.9 here.
is "busy_check: refused only after the clear began is the rig's error" \
    "$(BUSY_AT="108.0 108.0" busy_case i 2 100.0 106.0 108.5)" "2|busy_refused:ERROR busy_after_release:PASS busy_record:INFO "
is "busy_check: a try begun at the clear's first mark, before the hold, or at no known time is not counted" \
    "$(BUSY_AT="105.9 99.9 -" busy_case j 3 100.0 106.0 108.5)" "2|busy_refused:ERROR busy_after_release:PASS busy_record:INFO "
is "busy_check: counts the tries begun while the handler was in place" \
    "$(BUSY_AT="100.0 105.8 108.0" BUSY_BACK="100.5 105.85 108.5" busy_case k 3 100.0 106.0 108.5 >/dev/null; sed -n 1p "$T/busy/k/results.tsv")" \
    "busy_refused	PASS	2 of 3 refused tries begun and refused while the fault handler was in place"
is "busy_check: the line says why no refusal counts" \
    "$(BUSY_AT="108.0" busy_case l 1 100.0 106.0 108.5 >/dev/null; sed -n 1p "$T/busy/l/results.tsv" | cut -f3)" \
    "1 refused, none begun and refused while the fault handler was in place (held 100.0, releasing 105.9): the refusals are not shown to be the handler's, the rig's error"
# Codex on 5ff5d74: a try begun while held whose refusal returned at or
# after the clear's first mark, or at no known time, may have met the
# export ioctl after the clear: its refusal is not counted. Codex's case:
# begun at 105.0, the clear from 105.5 to 106.0, refused at 107.0.
is "busy_check: a refusal that returned after the clear began is not counted" \
    "$(BUSY_AT="105.0" BUSY_BACK="107.0" busy_case m 1 100.0 106.0 108.5 105.5)" \
    "2|busy_refused:ERROR busy_after_release:PASS busy_record:INFO "
is "busy_check: one returned at the clear's first mark, or at no known time, is not counted" \
    "$(BUSY_AT="101.0 102.0" BUSY_BACK="105.9 -" busy_case n 2 100.0 106.0 108.5)" \
    "2|busy_refused:ERROR busy_after_release:PASS busy_record:INFO "
is "busy_check: a row from before the return was kept is not counted" \
    "$(busy_case o 1 100.0 106.0 108.5 >/dev/null; printf '1\t1\t1\tm\tu\tp\t101.0\n' > "$T/busy/o/export-busy.tsv"
       (eval "$bcheck"; rc=0; busy_check busy "$T/busy/o" rec - 0 || rc=$?; echo "$rc|$(cut -f1,2 "$T/busy/o/results.tsv" | tr '\t\n' ': ')"))" \
    "2|busy_refused:ERROR busy_after_release:PASS busy_record:INFO "
is "busy_check: counts a refusal begun and returned inside the hold beside one that spans the clear" \
    "$(BUSY_AT="101.0 105.0" BUSY_BACK="101.5 107.0" busy_case p 2 100.0 106.0 108.5 105.5 >/dev/null; sed -n 1p "$T/busy/p/results.tsv")" \
    "busy_refused	PASS	1 of 2 refused tries begun and refused while the fault handler was in place"
# Astra on 5b1341d: the times come from date, and a clock stepped back can
# put a try's return before its start. Such a successful try shows no
# order, and such a refusal is not counted inside the hold.
is "busy_check: a successful try that returned before it began is the rig's error" \
    "$(BUSY_EXPORT_AT=107.0 busy_case u 2 100.0 106.0 104.0)|$(sed -n 2p "$T/busy/u/results.tsv" | cut -f3 | cut -c1-55)" \
    "2|busy_refused:PASS busy_after_release:ERROR busy_record:INFO |the successful try returned before it began (begun 107."
is "busy_check: a refusal that returned before it began is not inside the hold" \
    "$(BUSY_AT="107.0 102.0" BUSY_BACK="101.0 102.5" busy_case v 2 100.0 106.0 108.5 >/dev/null; sed -n 1p "$T/busy/v/results.tsv")" \
    "busy_refused	PASS	1 of 2 refused tries begun and refused while the fault handler was in place"
is "busy_check: refusals that all returned before they began are the rig's error" \
    "$(BUSY_AT="107.0" BUSY_BACK="101.0" busy_case w 1 100.0 106.0 108.5)" \
    "2|busy_refused:ERROR busy_after_release:PASS busy_record:INFO "
# MESSAGE RELEASED [TRY_AT [RETURNED_AT [RELEASING]]]: busy_failed's
# status and verdict; the hold was marked at BUSY_HELD (100.0; - for no
# mark), the clear began at RELEASING (105.9) and returned at 106.0, the
# last try began at TRY_AT (107.0 by default) and returned at
# RETURNED_AT (108.0).
busy_hook() {
    local d=$T/busy/h
    rm -rf "$d"; mkdir -p "$d"
    [ "${BUSY_HELD-100.0}" = - ] || echo "${BUSY_HELD-100.0}" > "$d/busy-held"
    [ "$2" = - ] || echo 106.0 > "$d/busy-released"
    [ "$2" = - ] || [ "${5-105.9}" = - ] || echo "${5-105.9}" > "$d/busy-releasing"
    (
        # shellcheck disable=SC2034 # read by the eval'd function
        # The last try's return (the review of #226, N9): set as
        # export_pool leaves it, after the clear, so that a rule that read
        # it in place of the try's start would pass a try begun before.
        POOL=skzcut RDIR=$d EXPORT_TRY_AT=${3-107.0} EXPORT_RETURNED_AT=${4-108.0}
        eval "$bfail"
        rc=0; busy_failed "$1" || rc=$?
        echo "$rc|$(cut -f1 "$d/verdicts.tsv" 2>/dev/null)"
    )
}
is "busy_failed: still refused after the holder let go is a verdict" \
    "$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes)" "1|busy_exported"
is "busy_failed: refused while still held, another failure, another pool: the rig's error" \
    "$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" -)/$(busy_hook "zpool export skzcut failed (status 124)" yes)/$(busy_hook "zpool export other failed (status 1, still busy after 5 refusals)" yes)" \
    "2|/2|/2|"
# D6 (Codex on f0915e3): a last try that began before the clear
# returned may have been refused by the handler: the rig's error. So is
# one whose start is not known.
is "busy_failed: a last try begun before the clear returned, or at an unknown time: the rig's error" \
    "$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 105.9)/$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 106.0)/$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes '')" \
    "2|/2|/2|"
# D11 (the review of #226): a last try that returned before it began, or
# at no known time, shows no order: the rig's error, as in busy_check.
is "busy_failed: a last try that returned before it began, or at no known time: the rig's error" \
    "$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 107.0 106.5)/$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 107.0 '')/$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 107.0 107.0)" \
    "2|/2|/1|busy_exported"
# D12 (the review of #226; Codex on 249c994): a clear marked as returned
# before it began, or with no mark of its start, shows no order.
is "busy_failed: a clear that returned before it began, or with no start: the rig's error" \
    "$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 107.0 108.0 106.5)/$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 107.0 108.0 -)/$(busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes 107.0 108.0 106.0)" \
    "2|/2|/1|busy_exported"
# Astra on 98a6aa3: a hold marked after the clear began (109.0, after the
# whole last try), with no mark, or not a number shows no order: the rig's
# error, as busy_check makes it. A hold marked as the clear began is in
# order: the control, a verdict.
is "busy_failed: a hold marked after the clear began, with no mark or not a number: the rig's error" \
    "$(BUSY_HELD=109.0 busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes)/$(BUSY_HELD=- busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes)/$(BUSY_HELD=x busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes)/$(BUSY_HELD=105.9 busy_hook "zpool export skzcut failed (status 1, still busy after 5 refusals)" yes)" \
    "2|/2|/2|/1|busy_exported"
# A clear's time that is not a number, all else as a verdict needs (N12).
busy_hook_x() {
    local d=$T/busy/h
    rm -rf "$d"; mkdir -p "$d"
    echo 100.0 > "$d/busy-held"
    echo x > "$d/busy-released"
    echo 105.9 > "$d/busy-releasing"
    (
        # shellcheck disable=SC2034 # read by the eval'd function
        POOL=skzcut RDIR=$d EXPORT_TRY_AT=107.0 EXPORT_RETURNED_AT=108.0
        eval "$bfail"
        rc=0; busy_failed "$1" || rc=$?
        echo "$rc"
    )
}
is "busy_failed: a clear's time that is not a number: the rig's error" \
    "$(busy_hook_x "zpool export skzcut failed (status 1, still busy after 5 refusals)")" 2
is "export_pool: each try's start before the try, and its return right after it" \
    "$(sed -n '/^export_retry() {$/,/^}$/p' "$SCRIPT" | grep -oE '^        (EXPORT_(TRY|RETURNED)_AT=\$\(date \+%s\.%N\)|lim 120 env LC_ALL=C zpool export)' | sed 's/^ *//; s/[=( ].*//' | tr '\n' ' ')" \
    "EXPORT_TRY_AT lim EXPORT_RETURNED_AT "
is "export_pool: nothing between the try and its return's time" \
    "$(sed -n '/^export_retry() {$/,/^}$/p' "$SCRIPT" | grep -v '^ *#' | grep -A1 'lim 120 env LC_ALL=C zpool export' | tail -n 1 | sed 's/^ *//; s/=.*//')" \
    "EXPORT_RETURNED_AT"
# D3: a refusal and then another failure is not the retry's verdict.
is "busy_failed: refused and then another failure is the rig's error" \
    "$(busy_hook "zpool export skzcut failed (status 124, after 4 busy refusals and then another failure)" yes)" "2|"
# By name only: in KNOWN with and without uploads, never in ALL; its own check.
is "busy: by name only, with its own check" \
    "$(grep -c '^BUSY_NAMED="busy"$' "$SCRIPT") $(grep -c '^KNOWN="\$ALL \$BUSY_NAMED"$' "$SCRIPT") $(grep -c 'CTAGS_NAMED \$BUSY_NAMED"; }$' "$SCRIPT") $(grep -cE '^ALL=.*busy' "$SCRIPT") $(grep -c '^        busy) \[ "\$CHECK" = none \] || CHECK=busy_check ;;$' "$SCRIPT")" \
    "1 1 1 0 1"
# Codex on f5a21bc and D10: the successful try's start and return as
# export_pool sampled them, not a clock read after it, are what
# busy_check holds against the release.
is "rec_busy: busy-exported is the successful try's start and return, right after export_pool" \
    "$(steps_of rec_busy '^    (export_pool|ON_RIG_ERROR=""|printf|date)' | tr '\n' ';')" \
    'export_pool;ON_RIG_ERROR="";printf '"'"'%s\t%s\n'"'"' "$EXPORT_TRY_AT" "$EXPORT_RETURNED_AT" > "$RDIR/busy-exported";'
is "rec_busy: holds, then exports under the hook, then waits for the holder" \
    "$(steps_of rec_busy '^    (ON_RIG_ERROR|export_pool|wait|BUSY_PID=)' | tr '\n' ';')" \
    'BUSY_PID=$!;ON_RIG_ERROR=busy_failed;export_pool;ON_RIG_ERROR="";wait "$BUSY_PID" || rig_error "zinject did not clear its fault handler: $(tail -c 300 "$RDIR/busy-inject.txt" | tr '"'"'\n'"'"' '"'"' '"'"')";BUSY_PID="";'
# The holder: a handler on the pool's device, held, then its own id
# cleared, with a mark on each side of the clear (the review of #226,
# S2); a zvol held open does not make the export refuse (run
# 47292557258). Run with zinject, date and sleep as fakes.
bhold=$(sed -n '/^busy_hold() {$/,/^}$/p' "$SCRIPT")
is "busy_hold is in the script, rec_busy runs it in the background" \
    "$([ -n "$bhold" ] && echo yes) $(steps_of rec_busy '^    busy_hold &$' | wc -l)" "yes 1"
# SAID [CLEAR_RC]: busy_hold's status, then what it did, in order.
holds() {
    local d=$T/busy/hold
    rm -rf "$d"; mkdir -p "$d"
    (
        # shellcheck disable=SC2034 # read by the eval'd function
        POOL=skzcut DEV=/dev/x RDIR=$d BUSY_HOLD_S=6
        # shellcheck disable=SC2329 # the fakes are called by the eval'd function
        lim() {
            shift
            echo "$*" >> "$d/steps"
            if [ "$2" = -c ]; then echo cleared; return "${CLEAR_RC:-0}"; fi
            printf '%s' "$SAID"
        }
        # The marks there are, the one being written included.
        # shellcheck disable=SC2329
        date() {
            local m k=0
            for m in busy-held busy-releasing busy-released; do [ ! -e "$d/$m" ] || k=$((k + 1)); done
            echo "date > $k" >> "$d/steps"; echo 1.0
        }
        # shellcheck disable=SC2329
        sleep() { echo "sleep $1" >> "$d/steps"; }
        SAID=$1 CLEAR_RC=${2:-0}
        eval "$bhold"
        rc=0; busy_hold || rc=$?
        echo "$rc|$(tr '\n' ';' < "$d/steps")|$(cd "$d" && for m in busy-*; do [ ! -e "$m" ] || printf '%s ' "$m"; done)"
    )
}
ADDED='Added handler 7 with the following properties:
  pool: skzcut
'
is "busy_hold: adds, marks held, sleeps, marks releasing, clears its own id, marks released" "$(holds "$ADDED")" \
    '0|zinject -d /dev/x -D 1:16 skzcut;date > 1;sleep 6;date > 2;zinject -c 7;date > 3;|busy-held busy-inject.txt busy-released busy-releasing '
is "busy_hold: no handler id is 5, with no mark" "$(holds 'something else')" \
    '5|zinject -d /dev/x -D 1:16 skzcut;|busy-inject.txt '
is "busy_hold: a failed clear is 4, with no released mark" "$(holds "$ADDED" 1)" \
    '4|zinject -d /dev/x -D 1:16 skzcut;date > 1;sleep 6;date > 2;zinject -c 7;|busy-held busy-inject.txt busy-releasing '
# S6 of #226's next look: the hold outlasts the first wait and ends
# within the waits' sum, so the export is refused at least once and
# exported before the retry gives up; the export waits for the hold.
hold=$(sed -n 's/^BUSY_HOLD_S=\([0-9][0-9]*\)$/\1/p' "$SCRIPT")
waits=$(sed -n 's/^EXPORT_WAITS="\([0-9 ]*\)"$/\1/p' "$SCRIPT")
is "busy: the hold lies between the first wait and the waits' sum" \
    "$(read -ra w <<< "$waits"; s=0; for x in "${w[@]}"; do s=$((s + x)); done
       [ -n "$hold" ] && [ "${#w[@]}" -ge 2 ] && [ "$hold" -gt "${w[0]}" ] && [ "$hold" -lt "$s" ] && echo yes)" yes
is "rec_busy: waits for the hold, then the rig's error without it, before the export" \
    "$(steps_of rec_busy '^    (for k in|\[ -s "\$RDIR/busy-held" \] \|\||export_pool)' | sed 's/:.*//' | tr '\n' ';')" \
    'for k in $(seq 1 60); do [ ! -s "$RDIR/busy-held" ] || break; sleep 0.5; done;[ -s "$RDIR/busy-held" ] || rig_error "the holder did not mark a fault handler in place within 30 s (zinject added none, or gave no id);export_pool;'
is "rec_busy: no zvol" "$(steps_of rec_busy 'zvol|-V ' | wc -l)" 0
is "cleanup kills the busy holder and clears the handlers" \
    "$(sed -n '/^cleanup() {$/,/^}$/p' "$SCRIPT" | grep -c 'kill "\$BUSY_PID".*zinject -c all .*|| true; }$')" 1
# D4: each recording's end goes to recordings.tsv, after its status is
# final (a command's failure made 2) and before WORST takes it.
is "the main loop writes each recording's exit" \
    "$(grep -B1 -A1 '^    printf '"'"'%s\\texit\\t%s\\n'"'"' "\$r" "\$rc" >> "\$OUT/recordings.tsv"$' "$SCRIPT" | sed 's/^ *//' | grep -v '^#')" \
    'printf '"'"'%s\texit\t%s\n'"'"' "$r" "$rc" >> "$OUT/recordings.tsv"
WORST=$(( rc > WORST ? rc : WORST ))'
# S3: busy with no zinject is a missing feature (64), before any pool.
is "busy needs zinject at the entry" \
    "$(grep -c '^if \[\[ " \$RECS " == \*" busy "\* \]\] && ! command -v zinject > /dev/null; then$' "$SCRIPT") $(grep -c 'echo "busy needs zinject (Ubuntu.s package zfs-test)" >&2; exit 64$' "$SCRIPT")" "1 1"
is "the workflow installs zinject for busy alone" \
    "$(grep -c '^          \*" busy "\*)$' "$KDIR/../../.github/workflows/skyzfs-cut-rig.yml") $(grep -c 'apt-get install -y --no-install-recommends zfs-test ' "$KDIR/../../.github/workflows/skyzfs-cut-rig.yml")" "1 1"


# The take-over's kill waits for a quiet pool (M4.2's start rule abandons
# the held cuts after a kill between an applied uberblock and its flush).
fn=$(sed -n '/^txg_state() {/,/}$/p' "$SCRIPT")
T=$(mktemp -d)
# Real lines: the tail of takeover/txgs-1.txt from run 49836437796
# (ubuntu-26.04-arm), with its one header line. Its O row reads ndirty 0,
# as every O row the rig has kept.
cat > "$T/real" <<'KSTAT'
txg      birth            state ndirty       nread        nwritten     reads    writes   otime        qtime        wtime        stime       
208      191214742296     C     1872896      0            1548288      0        54       3076054344   1488         13152        65607472    
209      194290796640     C     0            0            0            0        0        65638848     2480         12392        46632       
210      194356435488     C     0            0            0            0        0        70664        976          9528         36848       
211      194356506152     O     0            0            0            0        0        0            0            0            0           
KSTAT
as() { sed "s/^\\($1 *[0-9]* *\\)C /\\1$2 /" "$T/real" > "$T/$3"; }
as 210 S sync; as 210 Q quiescing; as 210 W waiting
# Only the header and two rows: a reader that skips two header lines
# would miss the syncing group.
sed -n '1p; 4,5p' "$T/sync" > "$T/short"
is "txg_state: a real kstat, every group committed but the open one" "$(eval "$fn"; txg_state "$T/real")" "211 quiet"
is "txg_state: a group syncing" "$(eval "$fn"; txg_state "$T/sync")" "211 busy"
is "txg_state: a group quiescing" "$(eval "$fn"; txg_state "$T/quiescing")" "211 busy"
is "txg_state: a group waiting to sync" "$(eval "$fn"; txg_state "$T/waiting")" "211 busy"
is "txg_state: the first row after the one header line counts" "$(eval "$fn"; txg_state "$T/short")" "211 busy"
# pool_quiet with sleep replaced: each call counts and may change the kstat.
quiet_run() { # FILE STEP -> "STATUS SLEEPS"; STEP FILE is copied over FILE at the first sleep
    (
        eval "$(sed -n '/^txg_state() {/,/}$/p' "$SCRIPT")"
        eval "$(sed -n '/^pool_quiet() {$/,/^}$/p' "$SCRIPT")"
        n=0 step=$2
        # shellcheck disable=SC2317,SC2329  # called by pool_quiet, eval'd above
        sleep() { n=$((n + 1)); [ "$n" = 1 ] && [ -n "$step" ] && cp "$step" "$T/now"; [ "$n" -gt 200 ] && { echo "unbounded"; exit 0; }; :; }
        cp "$1" "$T/now"
        pool_quiet "$T/now"; echo "$? $n"
    )
}
cp "$T/real" "$T/next"; printf '%s\n' '212      194356506999     O     0            0            0            0        0        0            0            0            0' >> "$T/next"
sed -i 's/^\(211 *[0-9]* *\)O /\1C /' "$T/next"
is "pool_quiet: quiet and unchanged at once" "$(quiet_run "$T/real" "")" "0 1"
is "pool_quiet: a new newest group in the second is read again" "$(quiet_run "$T/real" "$T/next")" "0 2"
is "pool_quiet: syncing, then committed" "$(quiet_run "$T/sync" "$T/real")" "0 2"
is "pool_quiet: never quiet ends at 60 reads with status 1" "$(quiet_run "$T/sync" "")" "1 60"
# A kstat with its header and no group (Codex on #320): no group seen is
# not quiet, so two such reads never let the kill go.
head -n 1 "$T/real" > "$T/empty"
is "txg_state: a header and no group is not quiet" "$(eval "$(sed -n '/^txg_state() {/,/}$/p' "$SCRIPT")"; txg_state "$T/empty")" "none busy"
is "pool_quiet: a kstat with no group is never quiet" "$(quiet_run "$T/empty" "")" "1 60"
# The other readers of the kstat take its rows by group number too: with
# one header line, NR > 2 skipped the oldest group (the review of #320).
fn=$(sed -n '/^committed() { .* }$/p' "$SCRIPT")
is "committed: every committed group of a real kstat, the oldest included" \
    "$(eval "$fn"; committed "$T/real" | tr '\n' ' ')" "208 209 210 "
fn=$(sed -n '/^groups_written() { .* }$/p' "$SCRIPT")
is "groups_written: the committed groups that wrote, the oldest included" \
    "$(eval "$fn"; groups_written "$T/real" | tr '\n' ' ')" "208 "
fn=$(sed -n '/^open_txg() {$/,/^}$/p' "$KDIR/bound-record.sh")
sed -n '1p; 5p' "$T/real" > "$T/open-only"
is "open_txg: the open group of a kstat whose only row it is" "$(eval "$fn"; open_txg "$T/open-only")" "211"
is "open_txg: a real kstat" "$(eval "$fn"; open_txg "$T/real")" "211"
is "open_txg: none in a header alone" "$(eval "$fn"; open_txg "$T/empty"; echo "status $?")" "status 1"
# The sweep courses (sweep-record.sh, the sweep rig): only they serve with
# --sweep (docs/skyzfs-sweep-courses-plan.md §1: every existing course's
# table was fixed on a daemon that never deletes).
SWEEP=$KDIR/sweep-record.sh
is "srestart, splain, skillput and senc are the sweep courses by name, known where the daemon uploads" \
    "$(grep -c '^SWEEP_NAMED="srestart splain skillput senc"$' "$SCRIPT")$(grep -c 'KNOWN="\$ALL \$UPLOAD_NAMED \$PUBLISH_NAMED \$SWEEP_NAMED .*"; }$' "$SCRIPT")" 11
is "cut-record.sh sources sweep-record.sh" "$(grep -c '^\. "\$HERE/sweep-record.sh"$' "$SCRIPT")" 1
# Every line of the rig's scripts that names --sweep, by file and the
# function it is in.
sweep_users() {
    local f
    for f in "$KDIR"/*.sh; do
        [[ ${f##*/} != test_* ]] || continue
        awk -v f="${f##*/}" '/^[a-z_0-9]+\(\) *\{/ { fn = $1 } /^}/ { fn = "" }
            /--sweep([ )"]|$)/ && !/^ *#/ { print f ":" (fn == "" ? "top" : fn) }' "$f"
    done | sort -u | tr '\n' ' '
}
is "only the s* courses of sweep-record.sh put --sweep on a serve" "$(sweep_users)" \
    "sweep-record.sh:rec_skillput() sweep-record.sh:rec_srestart() sweep-record.sh:sw_pre_splain() "
is "record() gives no course --sweep" \
    "$(sed -n '/^record() {$/,/^}$/p' "$SCRIPT" | grep -c -e '--sweep')" 0
is "srestart: the proxy before the create, and nothing else from record()" \
    "$(grep -cx '        srestart) PRE_CREATE=sweep_proxy_start ;;' "$SCRIPT")" 1
is "splain: its PRE_CREATE, and nothing else from record()" \
    "$(grep -cx '        splain) PRE_CREATE=sw_pre_splain ;;' "$SCRIPT")" 1
is "splain's PRE_CREATE: the proxy, then its one serve with --sweep and no sweep but the one asked" \
    "$(sed -n '/^sw_pre_splain() {$/,/^}$/p' "$SWEEP" | sed '1d; $d; s/^ *//' | tr '\n' '|')" \
    'sweep_proxy_start|SERVE_ARGS=(--sweep --sweep-first-s 86400)|'
is "skillput: its PRE_CREATE, and nothing else from record()" \
    "$(grep -cx '        skillput) PRE_CREATE=sw_pre_skillput ;;' "$SCRIPT")" 1
is "skillput's PRE_CREATE: the proxy, then instance 1 without --sweep, killed after its fifth segment PUT (ukillput's)" \
    "$(sed -n '/^sw_pre_skillput() {$/,/^}$/p' "$SWEEP" | sed '1d; $d; s/^ *//' | tr '\n' '|')" \
    'sweep_proxy_start|SERVE_ARGS=(--kill-at-upload put:5)|'
is "ukillput's kill point is skillput's" \
    "$(grep -cx '        ukillput) SERVE_ARGS=(--kill-at-upload put:5) ;;' "$SCRIPT")" 1
is "skillput: writer, the hook's kill, instance 2 with --sweep taking over, writer stopped, t2 published, export, rest, the quiet wait, one forced sweep, the refs, instance 2 stopped, detached, the proxy stopped, the store at rest" \
    "$(sed -n '/^rec_skillput() {$/,/^}$/p' "$SWEEP" | grep -oE '^    (create_pool|WRITER=\$!|serve_end 5|printf .killed_rc|sw_now > "\$RDIR/serve2-begin-ns.txt"|SERVE_ARGS=\(--sweep --sweep-first-s 86400\)|serve_start 2|touch "\$WORK/writer.stop"|wait "\$WRITER"|drain [a-z-]+\.txt|pflow t2 t2 --sync --limit-s 300|export_pool|end_row|watcher_stop|sw_quiet_wait|sw_sweep 1|sw_refs [a-z-]+\.txt|sw_stop 2|timeout 60 "\$SKYZFSD" detach|DAEMON_GONE=1|sweep_proxy_stop|nodeb objects|sw_fsck fsck( --exact)?|sw_fsck fsck-exact --exact)' \
        | sed 's/^ *//' | tr '\n' '|')" \
    'create_pool|WRITER=$!|serve_end 5|printf '"'"'killed_rc|sw_now > "$RDIR/serve2-begin-ns.txt"|SERVE_ARGS=(--sweep --sweep-first-s 86400)|serve_start 2|touch "$WORK/writer.stop"|wait "$WRITER"|drain takeover-drain.txt|pflow t2 t2 --sync --limit-s 300|export_pool|end_row|watcher_stop|sw_quiet_wait|sw_sweep 1|sw_refs refs-after-sweep.txt|sw_stop 2|timeout 60 "$SKYZFSD" detach|DAEMON_GONE=1|sweep_proxy_stop|nodeb objects|sw_refs refs-rest.txt|sw_fsck fsck|sw_fsck fsck-exact --exact|'
is "splain: load, t1 and t2 published, their rows, t1 retired, export, rest, the quiet wait, one forced sweep, the refs, the serve stopped, detached, the proxy stopped, the store at rest" \
    "$(sed -n '/^rec_splain() {$/,/^}$/p' "$SWEEP" | grep -oE '^    (create_pool|load 1|pflow t[12] t[12] --sync --limit-s 300|sw_snap_row t[12]|pask t1-retire retire t1 "\$\(pcommit t1\)"|export_pool|end_row|watcher_stop|sw_quiet_wait|sw_sweep 1|sw_refs [a-z-]+\.txt|sw_stop 1|timeout 60 "\$SKYZFSD" detach|DAEMON_GONE=1|sweep_proxy_stop|nodeb objects|sw_fsck fsck( --exact)?|sw_fsck fsck-exact --exact)' \
        | sed 's/^ *//' | tr '\n' '|')" \
    'create_pool|load 1|pflow t1 t1 --sync --limit-s 300|pflow t2 t2 --sync --limit-s 300|sw_snap_row t1|sw_snap_row t2|pask t1-retire retire t1 "$(pcommit t1)"|export_pool|end_row|watcher_stop|sw_quiet_wait|sw_sweep 1|sw_refs refs-after-sweep.txt|sw_stop 1|timeout 60 "$SKYZFSD" detach|DAEMON_GONE=1|sweep_proxy_stop|nodeb objects|sw_refs refs-rest.txt|sw_fsck fsck|sw_fsck fsck-exact --exact|'
is "splain takes senc's maps for senc alone, at rest and before the quiet wait" \
    "$(sed -n '/^rec_splain() {$/,/^}$/p' "$SWEEP" | grep -oE '^    (watcher_stop|\[ "\$NAME" != senc \] \|\| sw_senc_maps|: > "\$RDIR/sweep-tries.tsv"|sw_quiet_wait)$' | sed 's/^ *//' | tr '\n' '|')" \
    'watcher_stop|[ "$NAME" != senc ] || sw_senc_maps|: > "$RDIR/sweep-tries.tsv"|sw_quiet_wait|'
is "senc: its PRE_CREATE, and nothing else from record()" \
    "$(grep -cx '        senc) PRE_CREATE=sw_pre_senc ;;' "$SCRIPT")" 1
is "senc is splain's course" "$(grep -cx 'rec_senc() { rec_splain; }' "$SWEEP")" 1
# sw_pre_senc run, with the proxy's start a stand-in that says what node B
# would be given then.
fn=$(sed -n '/^sw_pre_splain() {$/,/^}$/p; /^sw_pre_senc() {$/,/^}$/p' "$SWEEP")
# shellcheck disable=SC2329  # called by the function under test
sc_out=$(
    WORK=$T; unset SKZ_NODEB_PASSPHRASE_FILE; CREATE_ARGS=(); SERVE_ARGS=(); umask 022
    rig_error() { echo "rig error: $*"; exit 2; }
    sweep_proxy_start() { echo "proxy ${SKZ_NODEB_PASSPHRASE_FILE:-plain}"; }
    eval "$fn"; sw_pre_senc
    echo "create ${CREATE_ARGS[*]}"; echo "serve ${SERVE_ARGS[*]}"
    echo "node B $(bash -c 'echo "$SKZ_NODEB_PASSPHRASE_FILE"')"
    echo "mode $(stat -c %a "$T/senc.pass") bytes $(wc -c < "$T/senc.pass") lines $(wc -l < "$T/senc.pass")"
    cp "$T/senc.pass" "$T/senc.first"; sw_pre_senc > /dev/null
    cmp -s "$T/senc.pass" "$T/senc.first" && echo same || echo anew
)
is "senc's PRE_CREATE: splain's with node B still plain (no volume yet), then one passphrase file of mode 0600, written anew, for the create, the serve and node B, and no floor slots" \
    "$(printf '%s' "$sc_out" | tr '\n' '|')" \
    "proxy plain|create --passphrase-file $T/senc.pass --no-recovery-key|serve --sweep --sweep-first-s 86400 --passphrase-file $T/senc.pass|node B $T/senc.pass|mode 600 bytes 44 lines 0|anew"
is "cut-record.sh takes no passphrase file from its caller" \
    "$(grep -cx 'unset SKZ_NODEB_PASSPHRASE_FILE' "$SCRIPT")" 1
# nodeb() with a stand-in for node B: --plain unless the course set a
# passphrase file, and then that and no --plain.
cat > "$T/nb" <<'NB'
#!/bin/sh
echo "$*"
NB
chmod +x "$T/nb"
nodeb_args() { (
    NODEB=$T/nb; S3_ENDPOINT=E; S3_BUCKET=B; NAME=x; SKZ_NODEB_PASSPHRASE_FILE=$1
    eval "$(sed -n '/^nodeb() {$/,/^}$/p' "$SCRIPT")"; nodeb refs --more
); }
is "nodeb: a plain volume" "$(nodeb_args "")" "refs --plain --endpoint E --bucket B --volume cut-x --more"
is "nodeb: an encrypted volume" "$(nodeb_args /p)" "refs --passphrase-file /p --endpoint E --bucket B --volume cut-x --more"
# sw_senc_maps with stand-ins for node B: map's exit, then the log's exit
# and rows.
# shellcheck disable=SC2034,SC2329  # read and called by the function under test
senc_maps_of() { (
    RDIR=$T/maps-$1; NAME=x; NODEB=$T/nbr; S3_ENDPOINT=E; S3_BUCKET=B
    rm -rf "$RDIR"; mkdir -p "$RDIR"
    printf '#!/bin/sh\necho "the volume is encrypted: $*" >&2; exit 2\n' > "$T/nbr"; chmod +x "$T/nbr"
    rig_error() { echo "rig error: $*"; exit 2; }
    nodeb() {
        case $1 in
            log) printf '%b' "$FAKE_ROWS"; return "$FAKE_LOG" ;;
            map) echo "map of $3"; [ "$3" = c1 ] || return "$FAKE_MAP" ;;
        esac
    }
    set -e
    FAKE_MAP=$1; FAKE_LOG=${2:-0}; FAKE_ROWS=${3-'commit\tc2\tc1\t9\t1\ncommit\tc1\tnone\tnone\t1\n'}
    sw_refs() { echo "refs" > "$RDIR/$1"; }
    eval "$(sed -n '/^sw_senc_maps() {$/,/^}$/p' "$SWEEP")"; sw_senc_maps < /dev/null
    [ "$(cat "$RDIR/refs-maps.txt")" = refs ] || echo "no refs-maps.txt"
    [ "$FAKE_LOG" = 0 ] || { echo "log $(cat "$RDIR/maps-log.rc"), $(find "$RDIR/maps" -name '*.rc' | wc -l) maps"; exit 0; }
    echo "$(cat "$RDIR/maps/c2.tsv") $(cat "$RDIR/maps/c2.rc"), $(cat "$RDIR/maps/c1.tsv") $(cat "$RDIR/maps/c1.rc"), plain $(cat "$RDIR/plain-read.rc") $(cat "$RDIR/plain-read.txt")"
); }
said='the volume is encrypted: clone-of --plain --endpoint E --bucket B --volume cut-x'
is "sw_senc_maps: each commit of head's chain mapped, and node B's plain read refused" \
    "$(senc_maps_of 0)" "map of c2 0, map of c1 0, plain 2 $said"
is "sw_senc_maps: a map that ended 3 or 4 is the judge's to read" \
    "$(senc_maps_of 4)" "map of c2 4, map of c1 0, plain 2 $said"
is "sw_senc_maps: node B's own error at a map is the rig's" \
    "$(senc_maps_of 2)" "rig error: node B map of c2 ended with 2: "
is "sw_senc_maps: a log that ended 4 is the judge's to read, the commits before the break mapped" \
    "$(senc_maps_of 0 4 'commit\tc2\tc1\t9\t1\n')" "log 4, 1 maps"
is "sw_senc_maps: a log that ended 4 at head is the judge's too" "$(senc_maps_of 0 4 '')" "log 4, 0 maps"
is "sw_senc_maps: node B's own error at the log is the rig's" \
    "$(senc_maps_of 0 2)" "rig error: node B log ended with 2: "
is "sw_senc_maps: a log that names no commit and ended 0 is the rig's error" \
    "$(senc_maps_of 0 0 'commit\tnone\n')" "rig error: node B's log names no commit"
is "sw_sweep: the reader rows, the status, the listing before, the ask, the status until a sweep ended, the listing after" \
    "$(sed -n '/^sw_sweep() {$/,/^}$/p' "$SWEEP" | grep -oE '^    (nodeb [a-z]+( --prefix [^ ]+)? > "\$RDIR/[^"]*"|ustatus "[^"]*"|ask=\$\(sw_now\))|^        ustatus "[^"]*"' \
        | sed 's/^ *//' | tr '\n' '|')" \
    'nodeb rows --prefix skyzfs/reader/ > "$RDIR/sweep-$k-readers.txt"|ustatus "sweep-$k-before.txt"|nodeb objects > "$RDIR/sweep-$k-objects-before.tsv"|ask=$(sw_now)|ustatus "sweep-$k-status.txt"|nodeb objects > "$RDIR/sweep-$k-objects.tsv"|'
bd=$(sed -n '/^begin_daemon() {$/,/^}$/p' "$SCRIPT")
is "begin_daemon: the bucket, the course's PRE_CREATE, then the create with DAEMON_ENDPOINT where set" \
    "$(grep -oE '^        nodeb bucket|^        \[ -z "\$\{PRE_CREATE:-\}" \] \|\| "\$PRE_CREATE"$|--endpoint "\$\{DAEMON_ENDPOINT:-\$S3_ENDPOINT\}"|"\$SKYZFSD" create' <<< "$bd" | sed 's/^ *//' | tr '\n' '|')" \
    'nodeb bucket|[ -z "${PRE_CREATE:-}" ] || "$PRE_CREATE"|--endpoint "${DAEMON_ENDPOINT:-$S3_ENDPOINT}"|"$SKYZFSD" create|'
is "srestart: load, export, rest, instance 1 stopped, instance 2 with --sweep, the tries, head, instance 2 stopped, detached, the proxy stopped, the store at rest" \
    "$(sed -n '/^rec_srestart() {$/,/^}$/p' "$SWEEP" | grep -oE '^    (create_pool|    load 1|    drain "load-\$k-drain.txt"|export_pool|end_row|watcher_stop|sw_stop [12]|sw_now > "\$RDIR/serve2-begin-ns.txt"|SERVE_ARGS=\(--sweep --sweep-first-s 86400\)|serve_start 2|    sw_quiet_wait|    sw_sweep "\$k" \|\| break|nbrow row-after-sweep.txt|timeout 60 "\$SKYZFSD" detach|DAEMON_GONE=1|sweep_proxy_stop|sw_at_rest)' \
        | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "create_pool load drain export_pool end_row watcher_stop sw_stop sw_now SERVE_ARGS=(--sweep serve_start sw_quiet_wait sw_sweep nbrow sw_stop timeout DAEMON_GONE=1 sweep_proxy_stop sw_at_rest "
is "srestart: at most three tries of the quiet premise's wait and a forced sweep, 35 s each" \
    "$(grep -cE '^SW_QUIET_S=35$|^SW_TRIES=3$' "$SWEEP")$(grep -c -e '"\$SKYZFSD" sweep --dir "\$VOL" --run-dir "\$RUN" --force' "$SWEEP")" 21
is "sw_at_rest: objects, fsck --exact, fsck, the reader rows, head, the plant, fsck --exact again" \
    "$(sed -n '/^sw_at_rest() {$/,/^}$/p' "$SWEEP" | grep -oE '^    (nodeb [a-z]+|sw_fsck [a-z-]+( --exact)?|nbrow|sw_plant)' | sed 's/^ *//' | tr '\n' '|')" \
    'nodeb objects|sw_fsck fsck-exact --exact|sw_fsck fsck|nodeb rows|nbrow|sw_plant|sw_fsck fsck-exact-planted --exact|'
is "sw_plant: straight to MinIO, the keys from a config on a pipe, not the command line" \
    "$(sed -n '/^sw_plant() {$/,/^}$/p' "$SWEEP" | grep -cE '\-K <\(printf .user = |"\$\{S3_ENDPOINT%/\}/\$S3_BUCKET/\$key"')" 2
fn=$(sed -n '/^sw_ended() {$/,/^}$/p' "$SWEEP")
is "sw_ended is in sweep-record.sh" "$([ -n "$fn" ] && echo yes)" yes
# shellcheck disable=SC2034  # RDIR is sw_ended's, run through eval
sw_ended_of() { (
    RDIR=$T; printf '%b' "$1" > "$T/st"
    eval "$fn"; sw_ended st
); }
is "sw_ended: the four ended counts summed, not sweeps begun" \
    "$(sw_ended_of 'sweeps 9\nsweeps_done 2\nsweeps_given_up 1\nsweeps_refused 0\nsweeps_failed 4\nsweeps_given_up_in_a_row 7\n')" 7
is "sw_ended: nothing where a count is missing" \
    "$(sw_ended_of 'sweeps 9\nsweeps_done 2\nsweeps_given_up 1\nsweeps_refused 0\n')" ""
rm -rf "$T"
fn=$(sed -n '/^rec_takeover() {$/,/^}$/p' "$SCRIPT")
is "takeover: writer stopped, waited, synced and quiet before the kill" \
    "$(printf '%s\n' "$fn" | grep -e 'touch "\$WORK/writer.stop"' -e 'wait "\$w" ||' -e '^    z 60 zpool sync "\$POOL"$' \
    -e '^    pool_quiet "/proc/spl/kstat/zfs/\$POOL/txgs" || rig_error' -e '^    kill_serve$' -e '^    serve_start 2$' \
    -e '^    timeout 30 "\$SKYZFSD" status --dir "\$VOL" --run-dir "\$RUN" > "\$RDIR/status-take-over-before.txt"' \
    | head -7 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "touch wait z pool_quiet timeout kill_serve serve_start "
is "takeover: no writer runs across the take-over" \
    "$(printf '%s\n' "$fn" | awk '/^    kill_serve$/ { k = 1 } k && /writer/ { n++ } END { print n + 0 }' | head -1)" "0"

# ptrim (M4.T0) and its controls: a trim, then -T before it, then a
# publish node B imports. Phase a commits the trim's holes before the
# rewind, phase b holds its discards through it with the store down; each
# control is its own serve with its plant.
is "ptrim and its controls are publish courses by name, before pretire" \
    "$(grep -cE '^PUBLISH_NAMED=".* passist ptrim ptrimnw ptrimkd plist plistnc pback pbacknc pretire pkillret"$' "$SCRIPT")" 1
is "the trim courses serve with a long lease, the controls each with its plant" \
    "$(grep -cE '^        (ptrim\) SERVE_ARGS=\(--lease-ttl-s 900\)|ptrimnw\) SERVE_ARGS=\(--lease-ttl-s 900 --plant rewind-not-whole\)|ptrimkd\) SERVE_ARGS=\(--lease-ttl-s 900 --plant rewind-keeps-d\)) ;;$' "$SCRIPT")" 3
is "ptrim: both phases; ptrimnw phase a; ptrimkd phase b; autotrim on with a batch of one group" \
    "$(for c in rec_ptrim rec_ptrimnw rec_ptrimkd; do order_of "$c" '^    (zfs_tune|create_pool|ptrim_hole|ptrim_stall|export_pool|zfs_untune)'; echo "|"; done | tr -d '\n')" \
    "zfs_tune create_pool ptrim_hole ptrim_stall export_pool zfs_untune |zfs_tune create_pool ptrim_hole export_pool zfs_untune |zfs_tune create_pool ptrim_stall export_pool zfs_untune |"
is "the trim courses' pool and tunable" \
    "$(sed -n '/^rec_ptrim\(nw\|kd\)\?() {$/,/^}$/p' "$SCRIPT" | grep -cE '^    (zfs_tune zfs_trim_txg_batch 1|create_pool -o autotrim=on)$')" 6
is "ptrim_hole: written, freed and trimmed, autotrim off, the hole's commit awaited, clear of T's slot, the ring, the status, the discards as before the ask, the rewind, q1" \
    "$(order_of ptrim_hole '^    (ptrim_write|ptrim_free|ptrim_rest|ptrim_clear|out=|c=|row_past|ptrim_ring|ustatus|\[\[ \$now|ptrim_rewind|ptrim_publish)')" \
    "ptrim_write ptrim_free ptrim_rest ptrim_clear out=\$(pagent c=\$(sed row_past ptrim_clear ptrim_ring ustatus [[ ptrim_rewind ptrim_publish "
# ptrim_hole waits for the row past C + 1, C the count at the ask after
# the trim (run 50150417168: the trim's cut was C + 2, and a row past C
# named C + 1), and a row not there by the bound is the rig's error,
# named, with what the last look read.
ph_fn=$(sed -n '/^ptrim_hole() {$/,/^}$/p' "$SCRIPT")
is "ptrim_hole's commit awaited past the cut count after the trim and one, 180 s, nudged" \
    "$(grep -c '^    row_past a-holed-row.txt \$((c + 1)) 0 180 nudge a \\$' <<< "$ph_fn")" 1
# shellcheck disable=SC2034,SC2317,SC2329  # the stubs and names are ptrim_hole's, run through eval
ptrim_hole_trace() { ( # FN COUNT ROWS [REST EXPORT]: ptrim_hole (FN) with the ask's count, the rows each look reads ("N"), and discard_ops in its two statuses
    RDIR=$(mktemp -d); NAME=ptrimnw; MNT=$RDIR; POOL=p; looks=0
    read -r -a rows <<< "$3"
    ptrim_write() { :; }; ptrim_free() { :; }; ptrim_clear() { :; }; ptrim_ring() { echo ring; }
    rest=${4:-15}; export_ops=${5-15}
    ptrim_rest() { echo "discard_ops $rest" > "$RDIR/a-rest-status.txt"; }
    ustatus() { echo "discard_ops $export_ops" > "$RDIR/$1"; }
    skey() { sed -n "s/^$2 //p" "$RDIR/$1" | head -n 1; }
    ptrim_rewind() { :; }; ptrim_publish() { :; }
    eval "pagent() { echo 'cuts count=$2 group=40 head=x'; }"
    # Each look moves the clock 60 s: the third is the last in 180 s.
    SECONDS=0
    nbrow() { local i=$looks; [ "$i" -lt "${#rows[@]}" ] || i=$((${#rows[@]} - 1)); looks=$((looks + 1))
        SECONDS=$((looks * 60)); printf 'row\tS\t%s\t40\n' "${rows[$i]}" > "$RDIR/$1"; }
    rowcut() { awk -F '\t' '$1 == "row" && NF == 4 { print $2, $3, $4 }' "$RDIR/$1"; }
    dd() { :; }; z() { :; }; sleep() { :; }; log() { :; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$rp_fn"
    eval "$1"
    ptrim_hole; echo "rc $? looks=$looks"; rm -rf "${RDIR:?}"
) 2>&1; }
is "ptrim_hole: a row past C alone (the trim's cut C + 2) is waited past" \
    "$(ptrim_hole_trace "$ph_fn" 9 "10 10 11")" "ring
rc 0 looks=3"
is "ptrim_hole: a row never past C + 1 by the bound is the rig's error, named, with the last look" \
    "$(ptrim_hole_trace "$ph_fn" 9 "10")" \
    "rig_error premise_q1_hole_committed: node B's row did not pass cut 10 (the count at the ask after a's trim, 9, and one) in 180 s: node B's row names cut 10 of group 40 (S), not one after 10 of group 0 or later, 180 s on"
# A discard between the ask and the export: autotrim is off, so none may
# come, and one that does is the rig's error before the rewind (in run
# 51231539479, with autotrim on, it moved the trim's cut to the export's).
is "ptrim_hole: a discard after the ask is the rig's error, named" \
    "$(ptrim_hole_trace "$ph_fn" 9 "11" 15 20)" "ring
rig_error premise_q1_hole_committed: discard_ops 20 at the export and 15 before the ask: a discard after the cut node B's row was awaited to, with autotrim off"
is "ptrim_hole: a status with no discard_ops at the export is the rig's error" \
    "$(ptrim_hole_trace "$ph_fn" 9 "11" 15 "" | grep -c '^rig_error premise_q1_hole_committed: discard_ops none at the export')" 1
ph_blind=$(printf '%s\n' "$ph_fn" | sed 's/^    \[\[ \$now .*\\$/    true \\/')
is "planted: a discard after the ask not looked for is caught" \
    "$(grep -c '^    true \\$' <<< "$ph_blind") $(ptrim_hole_trace "$ph_blind" 9 "11" 15 20 | grep -c '^rig_error')" "1 0"
# The planted faults: the old wait (past C), and the bound's passing
# swallowed. Each is caught by the two tests above.
ph_old=$(printf '%s\n' "$ph_fn" | sed 's/^    row_past a-holed-row.txt \$((c + 1)) 0 180 nudge a \\$/    row_past a-holed-row.txt "$c" 0 180 nudge a \\/')
is "planted: a wait past C alone is caught" \
    "$(grep -c 'row_past a-holed-row.txt "\$c"' <<< "$ph_old") $([ "$(ptrim_hole_trace "$ph_old" 9 "10 10 11")" = "ring
rc 0 looks=3" ] && echo missed || echo caught)" "1 caught"
ph_true=$(printf '%s\n' "$ph_fn" | sed 's/^        || rig_error "premise_q1_hole_committed: node B.*$/        || true/')
is "planted: the bound's passing swallowed is caught" \
    "$(grep -c '^        || true$' <<< "$ph_true") $(ptrim_hole_trace "$ph_true" 9 "10" | grep -c '^rig_error premise_q1_hole_committed')" "1 0"
is "ptrim_stall: the store down before the files, held through the import and up to the top, then back, then q2" \
    "$(order_of ptrim_stall '^    (touch|bash -c|mark|ustatus|ptrim_write|ptrim_free|ptrim_clear|ptrim_ring|ptrim_rewind|ptrim_climb|rm -f|ptrim_publish)')" \
    "touch bash mark ustatus ptrim_write ptrim_free ptrim_clear ptrim_clear ptrim_ring ustatus ptrim_rewind ptrim_climb ustatus mark bash rm ptrim_publish "
is "ptrim_stall's marks around the outage" "$(steps_of ptrim_stall '^    mark ' | tr '\n' ' ')" "mark b-down mark b-up "
is "ptrim_stall's statuses: at the stop, at the export, at the abandoned top" \
    "$(steps_of ptrim_stall '^    ustatus ')" 'ustatus b-down-status.txt
ustatus b-status.txt
ustatus b-rewound-status.txt'
is "ptrim_rewind: exports, reads the top, marks, imports at T" \
    "$(order_of ptrim_rewind '^    (export_pool|out=|top=|echo|mark|import_pool)')" \
    "export_pool out=\$(pagent top=\$(sed echo mark import_pool "
is "ptrim_publish: up to the top a group at a time, past it, then the publish with a sync at each look, then uploaded_whole" \
    "$(steps_of ptrim_publish '^    (ptrim_climb|past_top|pflow|status_until)')" 'ptrim_climb "$1"
past_top 600 above
pflow "$2" "$2" --sync --limit-s 900
status_until "$1-after-status.txt" uploaded_whole $((w + 1)) 30 || true'
is "ptrim_write marks around the files and their sync" \
    "$(order_of ptrim_write '^    (mark|rfiles|z 60)')" "mark rfiles z mark "
is "ptrim_free: the status, marked, deleted, groups until the discards, marked" \
    "$(order_of ptrim_free '^    (ustatus|mark|rm|for|echo|z )')" "ustatus mark rm for echo mark "
is "ptrim_free: no manual trim (it writes a group a metaslab, run 49938682463)" \
    "$(sed -n '/^PTRIM_MB=/,/^rec_ptrimkd() {$/p' "$SCRIPT" | grep -cE '^ +(z [0-9]+ )?zpool trim')" 0
# ptrim_climb: a property set at a time until the newest group that wrote
# is the abandoned top.
pc_fn=$(sed -n '/^ptrim_climb() {$/,/^}$/p' "$SCRIPT")
is "ptrim_climb is in the script" "$([ -n "$pc_fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
climb_trace() { ( # the group the import left ("" for none), the top, what a set adds
    RDIR=$(mktemp -d); POOL=p
    echo "$1" > "$RDIR/g"; echo "$2" > "$RDIR/b-top.txt"; step=$3
    groups_written() { cat "$RDIR/g"; }
    z() { echo "$*" >> "$RDIR/sets"; echo $(($(cat "$RDIR/g") + step)) > "$RDIR/g"; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$pc_fn"
    ptrim_climb b; echo "rc=$? at $(cat "$RDIR/g")"; cat "$RDIR/sets" 2>/dev/null; rm -rf "${RDIR:?}"
) 2>&1; }
is "ptrim_climb: three groups below the top, three sets" "$(climb_trace 52 55 1)" "rc=0 at 55
60 zfs set skz:climb=1 p
60 zfs set skz:climb=2 p
60 zfs set skz:climb=3 p"
is "ptrim_climb: at the top, or above it, nothing" "$(climb_trace 55 55 1) $(climb_trace 60 55 1)" "rc=0 at 55 rc=0 at 60"
is "ptrim_climb: no group that wrote yet counts as below" "$(climb_trace "" 1 1 | head -n 1)" "rc=0 at 1"
is "ptrim_climb: at the top with the 200th set, not one set later" \
    "$(climb_trace 13 213 1 | sed -n '1p;$p') $(climb_trace 13 214 1)" "rc=0 at 213
60 zfs set skz:climb=200 p rig_error the pool is at group 213 after 200 groups, below the abandoned top 214"
is "ptrim_climb: a pool that does not move is the rig's error" "$(climb_trace 11 55 0)" \
    "rig_error the pool is at group 11 after 200 groups, below the abandoned top 55"
is "PTRIM_NUDGES is 20: the walk's 16 metaslabs, its last wait, and the defer's; PTRIM_KICKS 5, a metaslab's" \
    "$(grep -cE '^(PTRIM_NUDGES=20|PTRIM_KICKS=5)$' "$SCRIPT")" 2
# ptrim_free: a nudge at a time until discard_blocks has grown by the
# files' blocks, at most PTRIM_NUDGES nudges.
ff=$(sed -n '/^ptrim_free() {$/,/^}$/p' "$SCRIPT")
is "ptrim_free is in the script" "$([ -n "$ff" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
free_trace() { ( # discard_blocks of each status in turn [PTRIM_KICKS]
    RDIR=$(mktemp -d); MNT=$RDIR; POOL=p; PTRIM_MB=8; PTRIM_NUDGES=4; PTRIM_KICKS=${2:-1}
    ptrim_clear() { :; }
    # shellcheck disable=SC2086  # one value a word
    printf '%s\n' $1 > "$RDIR/d"
    ustatus() { echo "discard_blocks $(head -n 1 "$RDIR/d")" > "$RDIR/$1"; sed -i 1d "$RDIR/d"; }
    skey() { sed -n "s/^$2 //p" "$RDIR/$1" | head -n 1; }
    mark() { echo "mark $1" >> "$RDIR/trace"; }
    z() { echo "sync" >> "$RDIR/trace"; }
    dd() { :; }; sleep() { :; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$ff"
    ptrim_free a; echo "rc=$? nudges=$(cat "$RDIR/a-trim-nudges.txt") $(tr '\n' ' ' < "$RDIR/trace")"; rm -rf "${RDIR:?}"
) 2>&1; }
is "ptrim_free: the files' 2048 blocks discarded at the third group" \
    "$(free_trace "100 100 1000 2148")" "rc=0 nudges=3 mark a-freed sync sync sync mark a-trimmed "
is "ptrim_free: one block short after the last group is the rig's error" \
    "$(free_trace "100 100 1000 2000 2147")" \
    "rig_error discard_blocks 2147, not 2148 (100 and a's 2048 blocks), 4 nudges after a's files were deleted: autotrim did not discard them"
is "ptrim_free: a nudge is a write's sync and four of the idle pool" \
    "$(free_trace "100 100 2148" 5)" "rc=0 nudges=2 mark a-freed sync sync sync sync sync sync sync sync sync sync mark a-trimmed "
is "ptrim_free: a status with no discard_blocks before the frees is the rig's error" \
    "$(free_trace "x")" "rig_error no discard_blocks in a-free-status.txt"
# The walk of vdev_autotrim_thread, a group a kick: every metaslab has
# frees to trim, each takes five kicks before the next, and the files are
# in the one the walk has just left, the sixteenth from it (run
# 51277771319). A sync gives KICKS kicks: three groups a sync there, one
# when the thread wakes too late for the groups that write nothing. The
# discards show in the status of the next nudge at the latest.
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
walk_trace() { ( # FN KICKS: ptrim_free (FN) on that walk
    RDIR=$(mktemp -d); MNT=$RDIR; POOL=p; PTRIM_MB=8; kicks=0; seen=100; per=$2
    eval "$(grep -E '^PTRIM_(NUDGES|KICKS)=' "$SCRIPT")"
    ptrim_clear() { :; }; mark() { :; }; dd() { :; }; sleep() { :; }
    z() { kicks=$((kicks + per)); }
    eval "$1"
    ustatus() { echo "discard_blocks $seen" > "$RDIR/$1"; if [ "$kicks" -ge 80 ]; then seen=2148; fi; }
    skey() { sed -n "s/^$2 //p" "$RDIR/$1" | head -n 1; }
    rig_error() { echo "rig_error $*"; exit 2; }
    ptrim_free a; echo "rc=$? nudges=$(cat "$RDIR/a-trim-nudges.txt")"; rm -rf "${RDIR:?}"
) 2>&1; }
is "ptrim_free: the files in the metaslab the walk has just left are discarded within the bound, at one kick a sync" \
    "$(walk_trace "$ff" 1)" "rc=0 nudges=17"
is "ptrim_free: and at three kicks a sync" "$(walk_trace "$ff" 3)" "rc=0 nudges=7"
ff_old=$(printf '%s\n' "$ff" | sed '/^        for _i in /,/^        done$/d')
is "planted: a nudge of one sync, as in run 51277771319, does not get there" \
    "$(grep -c 'zpool sync' <<< "$ff_old") $(walk_trace "$ff_old" 3 | cut -d, -f1)" "1 rig_error discard_blocks 100"
is "ptrim_free: each write kept out of T's slot" \
    "$(sed -n '/^        ptrim_clear "\$1" 28$/{n;p}' <<< "$ff" | grep -c '^        dd ')" 1
# ptrim_rest: autotrim off, then discard_ops the same at two looks.
fr=$(sed -n '/^ptrim_rest() {$/,/^}$/p' "$SCRIPT")
is "ptrim_rest is in the script" "$([ -n "$fr" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
rest_trace() { ( # discard_ops of each status in turn, the last again and again
    RDIR=$(mktemp -d); POOL=p; looks=0; read -r -a ops <<< "$1"
    ustatus() { local i=$looks; [ "$i" -lt "${#ops[@]}" ] || i=$((${#ops[@]} - 1)); looks=$((looks + 1))
        [ "${ops[$i]}" = up ] && ops[i]=$looks && ops+=(up)
        echo "discard_ops ${ops[$i]}" > "$RDIR/$1"; }
    skey() { sed -n "s/^$2 //p" "$RDIR/$1" | head -n 1; }
    ptrim_clear() { echo "clear $2"; }; z() { shift; echo "$*"; }; sleep() { :; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$fr"
    ptrim_rest a; echo "rc=$? looks=$looks $(cat "$RDIR/a-rest-status.txt")"; rm -rf "${RDIR:?}"
) 2>&1; }
is "ptrim_rest: autotrim off clear of T's slot, then the discards in flight waited out" \
    "$(rest_trace "15 17 20 20 21")" "clear 28
zpool set autotrim=off p
rc=0 looks=4 discard_ops 20"
is "ptrim_rest: discards that go on are the rig's error" "$(rest_trace "up" | tail -n 1)" \
    "rig_error discard_ops 20 in a-rest-status.txt, not the same at two looks in 20 with autotrim off: discards still come"
is "ptrim_rest: a status with no discard_ops, twice, is not rest" \
    "$(rest_trace "none" | tail -n 1 | cut -d, -f1)" "rig_error discard_ops none in a-rest-status.txt"
# ptrim_clear: the idle pool synced until the open group is 1 to MAX past
# T modulo 32, so that a write or an export is not at T + 32k.
fc=$(sed -n '/^ptrim_clear() {$/,/^}$/p' "$SCRIPT")
is "ptrim_clear is in the script" "$([ -n "$fc" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
clear_trace() { ( # T OPEN MAX [STEP]: the open group after it, and the syncs
    RDIR=$(mktemp -d); POOL=p; echo "$1" > "$RDIR/a-txg"; g=$2; step=${4:-3}; n_z=0
    group_open() { echo "$g"; }
    z() { n_z=$((n_z + 1)); g=$((g + step)); }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$fc"
    ptrim_clear a "$3"; echo "rc=$? open=$g syncs=$n_z"; rm -rf "${RDIR:?}"
) 2>&1; }
is "ptrim_clear: an open group with room is left alone" "$(clear_trace 9 12 28)" "rc=0 open=12 syncs=0"
is "ptrim_clear: a write about to be at T + 32 is moved past it" "$(clear_trace 9 41 28)" "rc=0 open=44 syncs=1"
is "ptrim_clear: 29 to 31 past T is too near for a write" "$(clear_trace 9 38 28)" "rc=0 open=44 syncs=2"
is "ptrim_clear: an export 16 groups before T + 32 is moved past it" "$(clear_trace 9 25 8)" "rc=0 open=43 syncs=6"
is "ptrim_clear: and past T + 64" "$(clear_trace 54 118 8)" "rc=0 open=121 syncs=1"
is "ptrim_clear: every start gets clear in 16 syncs" \
    "$(for o in $(seq 10 41); do clear_trace 9 "$o" 8; done | grep -c '^rc=0')" 32
is "ptrim_clear: a pool whose groups do not move is the rig's error" "$(clear_trace 9 41 8 0)" \
    "rig_error the open group 41 is not 1 to 8 past group 9 modulo 32 after 16 syncs of an idle pool"
is "ptrim_clear: no kstat is the rig's error" "$(clear_trace 9 "" 8)" "rig_error no group in the pool's txgs kstat (T 9)"
is "the exports are kept clear of T's slot, and the write before phase b's" \
    "$(steps_of ptrim_hole '^    ptrim_clear' | tail -n 1) $(steps_of ptrim_stall '^    ptrim_clear' | tr '\n' ' ')" \
    "ptrim_clear a 8 ptrim_clear b 28 ptrim_clear b 8 "
# A row that comes late: ptrim_hole with the real row_past, ptrim_clear
# and ptrim_ring, on a pool that takes three groups a sync, the first of
# them written where there was a write (#383's review). T is 9 and the open
# group 43 at the ask; the row passes at the twelfth look, after eleven
# nudges, and the eleventh would write at 73, T + 64.
frg=$(sed -n '/^ptrim_ring() {$/,/^}$/p' "$SCRIPT")
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
late_trace() { ( # FN: ptrim_hole (FN), the groups that wrote, the last three
    RDIR=$(mktemp -d); NAME=ptrimnw; MNT=$RDIR; POOL=p; looks=0; open=43; dirty=""; wrote=(9)
    ptrim_write() { echo 9 > "$RDIR/a-txg"; }; ptrim_free() { :; }
    ptrim_rest() { echo "discard_ops 15" > "$RDIR/a-rest-status.txt"; }
    ptrim_rewind() { :; }; ptrim_publish() { :; }
    ustatus() { echo "discard_ops 15" > "$RDIR/$1"; }
    skey() { sed -n "s/^$2 //p" "$RDIR/$1" | head -n 1; }
    pagent() { echo 'cuts count=9 group=40 head=x'; }
    nbrow() { looks=$((looks + 1)); printf 'row\tS\t%s\t40\n' "$((looks < 12 ? 10 : 11))" > "$RDIR/$1"; }
    rowcut() { awk -F '\t' '$1 == "row" && NF == 4 { print $2, $3, $4 }' "$RDIR/$1"; }
    group_open() { echo "$open"; }; groups_written() { printf '%s\n' "${wrote[@]}"; }
    dd() { dirty=1; }; z() { [ -z "$dirty" ] || wrote+=("$open"); dirty=""; open=$((open + 3)); }
    sleep() { :; }; log() { :; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$rp_fn"; eval "$fc"; eval "$frg"; eval "$1"
    ptrim_hole; echo "rc=$? looks=$looks writes=$((${#wrote[@]} - 1)) last=${wrote[*]: -3}"; rm -rf "${RDIR:?}"
) 2>&1; }
is "ptrim_hole: a row that comes late, each nudge kept out of T's slot" \
    "$(late_trace "$ph_fn")" "rc=0 looks=12 writes=11 last=67 76 79"
is "planted: the room taken once, before the wait, is caught" \
    "$(late_trace "$(printf '%s\n' "$ph_fn" | sed 's/ 0 180 nudge a \\$/ 0 180 nudge \\/')")" \
    "rig_error groups that wrote into the slot of group 9's uberblock (txg mod 32): 73: -T 9 would load an older one"
# plist and pback (design §5.2, "An import that goes back is known by what
# it reads"), and their controls.
is "plist: a publish waits, back by one group after a listing, its end with no sync, l2, a whole cut" \
    "$(order_of rec_plist '^    (create_pool|pflow|back_rewind list|EXPORT_FLAGS=\(\)|pwait l1-end l1 60$|status_until|export_pool)')" \
    "create_pool pflow back_rewind EXPORT_FLAGS=() pwait pflow status_until export_pool "
is "pback: the snapshot before the files, back by one group between the files and their trim" \
    "$(order_of rec_pback '^    (zfs_tune|create_pool|pflow|ptrim_hole pback_down$|EXPORT_FLAGS=\(\)|export_pool|zfs_untune)') $(order_of ptrim_hole '^    (ptrim_write|\[ -z "\$\{1:-\}" \]|ptrim_free)')" \
    "zfs_tune create_pool pflow ptrim_hole EXPORT_FLAGS=() export_pool zfs_untune  ptrim_write [ ptrim_free "
is "pback: the pool goes back to the group that the rewind left" \
    "$(order_of pback_down '^    (back_rewind|pwait w1-end w1 60$|ustatus back-after-status.txt|cp "\$RDIR/back-top.txt" "\$RDIR/a-txg"$)')" \
    "back_rewind pwait ustatus cp "
is "plistnc and pbacknc: the same courses with the check off" \
    "$(grep -cE '^(rec_plistnc\(\) \{ rec_plist; \}|rec_pbacknc\(\) \{ rec_pback; \}|        plistnc\|pbacknc\) SERVE_ARGS=\(--plant no-import-check\) ;;)$' "$SCRIPT")" 3
br_fn=$(sed -n '/^back_rewind() {$/,/^}$/p; /^import_pool() {$/,/^}$/p' "$SCRIPT")
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
back_trace() { ( # LABELS [list]: back_rewind with what zdb -lu prints
    RDIR=$(mktemp -d); POOL=p; DEV=/d; NAME=x; SESSION=1; EXPORT_FLAGS=(); labels=$1; shift
    z() {
        shift
        case $1 in zdb) printf '%s' "$labels" ;; *) echo "$*" >&2 ;; esac
    }
    export_pool() { echo "export ${EXPORT_FLAGS[*]}"; }
    session_begin() { :; }; mark() { echo "mark $1"; }; log() { :; }; ustatus() { echo "status $1"; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$br_fn"
    back_rewind "$@"; echo "top $(cat "$RDIR/back-top.txt")"; rm -rf "${RDIR:?}"
) 2>&1; }
is "back_rewind: three groups, export -F, a listing, import -f -T the group before the newest" \
    "$(back_trace $'    txg = 40\n    txg = 42\n    txg = 41\n    txg: 7\n' list)" "zfs set skz:back=1 p
zfs set skz:back=2 p
zfs set skz:back=3 p
export -F
status back-status.txt
zpool import -d /d
mark back-rewind
zpool import -d /d -o cachefile=none -f -T 41 p
mark session-1-ready
top 42"
is "back_rewind: the group before the newest not in the labels is the rig's error" \
    "$(back_trace $'    txg = 40\n    txg = 42\n' | tail -n 1)" \
    "rig_error no uberblock of group 41 in the labels, the one before the newest, 42: the course goes back by one group"
is "back_rewind: labels with no uberblock are the rig's error" \
    "$(back_trace 'failed to read label 0' | tail -n 1)" \
    "rig_error no uberblock in the labels after the export: failed to read label 0"
is "group_open: the newest row, the open group" \
    "$(eval "$(grep '^group_open() ' "$SCRIPT")"; group_open <(printf '%s\n' '25 1 0x01 0 20 5 4992' 'txg birth state' '29 1 C 0 0 0' '30 2 O 0 0 0'))" 30
is "no trim course sweeps (sweeps are opt-in, #313)" \
    "$(sed -n '/^PTRIM_MB=/,/^rec_ptrimkd() {$/p' "$SCRIPT" | grep -c -- '--sweep')" 0
# ptrim_ring: a group that wrote at T + 32k is the rig's error: T's
# uberblock slot (txg mod 32 at ashift 12, vdev_uberblock_sync) is then
# overwritten, whatever the count of groups that wrote (#327's review).
fn=$(sed -n '/^ptrim_ring() {$/,/^}$/p' "$SCRIPT")
is "ptrim_ring is in the script" "$([ -n "$fn" ] && echo yes)" yes
# shellcheck disable=SC2034,SC2317,SC2329  # run through eval
ring_trace() { ( # T, the groups that wrote
    RDIR=$(mktemp -d); echo "$1" > "$RDIR/a-txg"; shift; GW=("$@")
    groups_written() { printf '%s\n' "${GW[@]}"; }
    rig_error() { echo "rig_error $*"; exit 2; }
    eval "$fn"
    ptrim_ring a; echo "rc=$? $(cat "$RDIR/a-groups-after.txt")"; rm -rf "${RDIR:?}"
) 2>&1; }
# shellcheck disable=SC2046  # one group a word
is "ptrim_ring: 31 groups after T, none at T+32: no error" "$(ring_trace 10 $(seq 5 41))" "rc=0 31"
is "ptrim_ring: three groups after T, the third at T+32, is the rig's error" "$(ring_trace 10 9 11 20 42)" \
    "rig_error groups that wrote into the slot of group 10's uberblock (txg mod 32): 42: -T 10 would load an older one"
# shellcheck disable=SC2046  # one group a word
is "ptrim_ring: groups at T+64 and T+96 are both named" "$(ring_trace 10 $(seq 11 3 50) 74 106)" \
    "rig_error groups that wrote into the slot of group 10's uberblock (txg mod 32): 74 106: -T 10 would load an older one"
is "ptrim_ring: T itself is not after T" "$(ring_trace 10 10 11)" "rc=0 1"
is "ptrim_rewind: zdb -lu reads the labels after the export, before the import" \
    "$(steps_of ptrim_rewind '^    (export_pool|z 60 zdb|import_pool)')" 'export_pool
z 60 zdb -lu "$DEV" > "$RDIR/$1-labels.txt"
import_pool -T "$t"'

[ "$fails" = 0 ] && echo "all passed"
exit $((fails > 0))
