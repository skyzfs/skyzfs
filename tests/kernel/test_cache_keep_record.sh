#!/bin/bash
# Tests of the courses of `rebase --keep-local` (cache-keep-record.sh): the
# refusals at the start, the phases of the kill points, what the helps
# offer (features.txt), the commit object's key in a listing, the old
# base's delete against a fake bucket, the pass-through told on the
# volume's own socket, a passed read that filled a block, the dry run's
# figures, each kill row's steps in order, the kills and K2 in order, the
# course with and without the keep offered, the rig's error judged, and
# the wiring into cut-record.sh, the check and the workflow (the plan's
# jobs included). No kernel, no daemon.
# Run: bash tests/kernel/test_cache_keep_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-keep-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT
printf '#!/bin/sh\nexit 0\n' > "$T/agent"
chmod +x "$T/agent"
CK_NAMED="kkeep kkeep-blocks kkeep-kills kkeep-refuse kkeep-rule kkeep-cost"

# The script sourced as cut-record.sh would.
src() {
    RECS=""; UPLOAD=1; CKEEP_NAMED=$CK_NAMED; S3_DOWN=d; S3_UP=u; CUT_AGENT=$T/agent; WORK=$T/work
    # shellcheck source=tests/kernel/cache-keep-record.sh
    . "$SCRIPT"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
    lim() { shift; "$@"; }
}
started() { # RECS UPLOAD S3_DOWN CUT_AGENT
    (RECS=$1; UPLOAD=$2; CKEEP_NAMED=$CK_NAMED; S3_DOWN=$3; S3_UP=$3; CUT_AGENT=$4; WORK=$T/work
     # shellcheck source=tests/kernel/cache-keep-record.sh
     . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?"
}
for c in $CK_NAMED; do
    is "$c with no uploads is refused at the start" "$(started "$c" 0 d "$T/agent")" "rc 64"
done
is "... with no store commands" "$(started kkeep-rule 1 "" "$T/agent")" "rc 64"
is "... with no agent to read the help of" "$(started kkeep 1 d "$T/none") $(started kkeep-cost 1 d "")" "rc 64 rc 64"
is "... with all: it goes on" "$(started "kkeep kkeep-kills" 1 d "$T/agent")" "ran
rc 0"
is "another course is not refused" "$(started crebase 0 "" "")" "ran
rc 0"

# The phases, as the check's KILLS has them.
is "the phases of the points" \
    "$( (src; for p in $KP_KILLS fetch:2 batch:3 nowhere; do kp_phase "$p" || echo none; done | tr '\n' ' ') )" \
    "before_r3 before_r3 before_r3 before_r3 before_r3 r3_on r3_on r3_on done abort before_r3 before_r3 none "
is "the points, the plants and the offsets are the check's" \
    "$( (src; echo "$KP_KILLS|$KP_PLANTS|$KP_AT_H $KP_AT_BOTH $KP_AT_HOLE") )" \
    "$(python3 -I - "$HERE" <<'EOF'
import sys
sys.path.insert(0, sys.argv[1])
import cache_keep_check as ck
print(' '.join(p for p, _ in ck.KILLS) + '|' + ' '.join(n for v in ck.PLANTS.values() if v for n in v)
      + '|3145728 3407872 3670016')
EOF
)"
is "... each of the three in the boot area, a block apart at least" \
    "$( (src; for o in $KP_AT_H $KP_AT_BOTH $KP_AT_HOLE; do [ "$o" -ge $((512 << 10)) ] && [ $((o + 4096)) -le $((4 << 20)) ] && [ $((o % 4096)) = 0 ] && echo -n y; done) )" yyy

# kkeep-blocks' own blocks: in the middle of the volume, h_only and hole
# in one region of 4 MiB, both in another, none in region 0 or the last.
mkdir -p "$T/ba"
is "the blocks of a 512 MiB volume" "$( (src; CDIR=$T/ba; VDEV_MB=512; kp_blocks_at; echo "$KP_B_H $KP_B_BOTH $KP_B_HOLE") )" \
    "268435456 276824064 268959744"
is "... each in its region, past region 0 and before the last, for 512 MiB and 1 GiB" \
    "$( (src; CDIR=$T/ba; for mb in 512 1024; do VDEV_MB=$mb; kp_blocks_at
        r() { echo $(($1 >> 22)); }
        [ "$(r "$KP_B_H")" = "$(r "$KP_B_HOLE")" ] && [ "$(r "$KP_B_H")" != "$(r "$KP_B_BOTH")" ] \
            && [ "$(r "$KP_B_H")" -gt 0 ] && [ "$(r "$KP_B_BOTH")" -lt $(((mb >> 2) - 1)) ] && echo -n y; done) )" yy
is "... other courses read the boot area's" "$( (src; echo "$KP_B_H $KP_B_BOTH $KP_B_HOLE") )" "3145728 3407872 3670016"
rm -rf "${T:?}/bl"; mkdir -p "$T/bl"; head -c $((5 << 20)) /dev/urandom > "$T/bl/img"
( src; CDIR=$T/bl; KP_B_H=4096; KP_B_BOTH=$((1 << 20)); KP_B_HOLE=$((4 << 20)); kp_blocks "$T/bl/img" x )
is "the blocks read at the course's offsets" \
    "$(cut -f1,2 "$T/bl/x.tsv" | tr '\t\n' ': ')|$(sed -n 2p "$T/bl/x.tsv" | cut -f3)" \
    "h_only:4096 both:1048576 hole:4194304 |$(dd if="$T/bl/img" bs=4096 skip=256 count=1 status=none | sha256sum | cut -d' ' -f1)"
is "the course sets them before the seed; the seed writes S1's block there too" \
    "$(grep -c '^    \[ "\$1" != kkeep-blocks \] || kp_blocks_at$' "$SCRIPT") $(grep -c '^        \[ "\$KP_B_H" = "\$KP_AT_H" \] || kp_raw "\$WORK/ckeep-h.blk" "\$KP_B_H"$' "$SCRIPT") $(grep -n -e '^    \[ "\$1" != kkeep-blocks \] || kp_blocks_at$' -e '^    kp_seed$' "$SCRIPT" | cut -d: -f2 | tr -d ' ' | tr '\n' ' ')" \
    '1 1 ["$1"!=kkeep-blocks]||kp_blocks_at kp_seed '
is "a blocks cycle commits a cut before node B's commits, at the course's blocks" \
    "$(sed -n '/^kp_blocks_cycle() {$/,/^}$/p' "$SCRIPT" | grep -oE 'rb_wait_at_least "\$\{p\}kb0-cut" uploaded 1|rb_move "\$\{p\}h[12]?" "\$KP_[A-Z_]+"|kp_raw [^ ]+ "\$KP_[A-Z_]+"' | tr '\n' '|')" \
    'rb_wait_at_least "${p}kb0-cut" uploaded 1|rb_move "${p}h1" "$KP_B_H"|rb_move "${p}h2" "$KP_B_BOTH"|rb_move "${p}h" "$KP_B_HOLE"|kp_raw "$WORK/ckeep-both.blk" "$KP_B_BOTH"|'
is "the bound: the least plus 16 MiB" "$( (src; echo $((KP_BOUND_EXTRA >> 20))) )" 16
is "kkeep-refuse: a fresh volume in the stop after the control, before ENOSPC's kill" \
    "$(sed -n '/^kp_kkeep_refuse() {$/,/^}$/p' "$SCRIPT" | grep -nE '^    (kp_volume kr2|kp_stop kr2-stop kr2-1|kp_run kr_enospc-kill .*)$|rb_refuse ctl-refuse ' | cut -d: -f2 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "rb_refuse kp_volume kp_stop kp_run "

# The agent: kkeep's keep goes through it where it offers --keep-local.
keeper_with() { # agent-offered
    rm -rf "${T:?}/kpr"; mkdir -p "$T/kpr/c" "$T/kpr/work"
    printf '%s agent:keep-local\n' "$1" > "$T/kpr/c/features.txt"
    printf '#!/bin/sh\necho "agent $*"\n' > "$T/kpr/agent"; printf '#!/bin/sh\necho "skyzfsd $*"\n' > "$T/kpr/skyzfsd"
    chmod +x "$T/kpr/agent" "$T/kpr/skyzfsd"
    ( src; CDIR=$T/kpr/c; CUT_AGENT=$T/kpr/agent; SKYZFSD=$T/kpr/skyzfsd; WORK=$T/kpr/work
      VOL=V; RUN=R; DEV=D; POOL=P; kp_keeper --onto hH --yes ) | sed "s|$T/kpr/||g"
}
is "kkeep's keep through the agent, its record in ckeep-agkk" "$(keeper_with offered)" \
    "agent rebase --volume V --run R --device D --pool P --dir work/ckeep-agkk --skyzfsd skyzfsd --keep-local --onto hH --yes"
is "... skyzfsd's own where the agent offers none" "$(keeper_with missing)" \
    "skyzfsd rebase --dir V --run-dir R --keep-local --pool-exported --onto hH --yes"
is "kkeep's dry run and keep are the keeper's" \
    "$(sed -n '/^kp_kkeep_cycle() {$/,/^}$/p;/^kp_kkeep() {$/,/^}$/p' "$SCRIPT" | grep -cE '^    rb_refuse kk_dry_run kp_keeper$|^    kp_run keep kp_keeper --onto "\$h" --yes$')" 2

# The agent's refusals: held (15), under way (1), then with the pool
# imported each check in the order 8, 6, 1, 14 shown before the next.
rm -rf "${T:?}/ar"; mkdir -p "$T/ar/c" "$T/ar/work"; : > "$T/ar/calls"
( src; CDIR=$T/ar/c; WORK=$T/ar/work
  c() { echo "$*" >> "$T/ar/calls"; }
  rb_refuse() { c "refuse $*"; [ "$1" != ka_order_held ] || c "lock $(cat "$CDIR/ka-lock-held.txt")"; }
  import_pool() { c import; }
  export_pool() { c export; }
  kp_agent_refusals hH )
is "the agent's refusals in order, the third record corrupt and its lock held" \
    "$(tr '\n' '|' < "$T/ar/calls")|$(cat "$T/ar/work/ckeep-ag3/record")" \
    "refuse ka_held kp_agent 1 --keep-local --onto hH --yes|refuse kr_under_way kp_agent 2 --keep-local --onto hH --yes|import|refuse kr_imported kp_agent 1 --keep-local --onto hH --yes|refuse ka_order_under_way kp_agent 2 --keep-local --onto hH --yes|refuse ka_order_corrupt kp_agent 3 --keep-local --onto hH --yes|refuse ka_order_held kp_agent 3 --keep-local --onto hH --yes|lock held|export||not a record"
is "kkeep-refuse: ag2's publish under way before the stop; the agent's refusals with the server live; the lock with none; the abort under way on this volume; ENOSPC's dry run before its kill" \
    "$(sed -n '/^kp_kkeep_refuse() {$/,/^}$/p' "$SCRIPT" | grep -oE '^ +(kp_publish 2|rb_move kr-h "|kp_stop kr-stop kr1|if kp_offered agent:keep-local; then kp_agent_refusals|kp_down kr1|rb_refuse kr_lock|kp_run kr_auw-kill|kp_run kr_abort_under_way kp_agent 2 --keep-local --abort --yes|kp_volume kr2|rb_refuse kr_enospc-dry|kp_run kr_enospc-kill)' | sed 's/^ *//' | tr '\n' '|')" \
    "kp_publish 2|rb_move kr-h \"|kp_stop kr-stop kr1|if kp_offered agent:keep-local; then kp_agent_refusals|kp_down kr1|rb_refuse kr_lock|kp_run kr_auw-kill|kp_run kr_abort_under_way kp_agent 2 --keep-local --abort --yes|kp_volume kr2|rb_refuse kr_enospc-dry|kp_run kr_enospc-kill|"
is "... the locks taken as a daemon and an agent take them, whether taken in kr- and ka-lock-held.txt" \
    "$(sed -n '/^kp_kkeep_refuse() {$/,/^}$/p;/^kp_agent_refusals() {$/,/^}$/p' "$SCRIPT" | grep -cE '^    if flock -x -n "\$fd"; then echo held > "\$CDIR/k[ra]-lock-held.txt"; else echo "not taken" > "\$CDIR/k[ra]-lock-held.txt"; fi$')" 2

# The rollback alone; in kkeep-blocks the row then names head (run
# 49300997915: after the rollback the row named the commit from before
# it, and every cut of the fresh volume read head_moved).
rm -rf "${T:?}/rl"; mkdir -p "$T/rl/c"; : > "$T/rl/calls"; : > "$T/rig-error.txt"
( src; CDIR=$T/rl/c; CACHE_FOREIGN_STATE=5a5a
  eval "$(grep '^rb_rowcut() ' "$HERE/cache-rebase-record.sh")"
  rb_nb() { echo "nb $*" >> "$T/rl/calls"; printf 'head\thR\t9\nrow\tst\t4\t50\n' > "$CDIR/$1"; }
  rb_move() { echo "move $*" >> "$T/rl/calls"; }
  kp_rollback s1; kp_row_head s1-row ) 2>/dev/null
is "the rollback to kp-s1, then the row set to name head, guarded by the row read" "$(tr '\n' '|' < "$T/rl/calls")" \
    "nb s1-rolled.txt rollback --snapshot kp-s1|nb s1-row-row.txt row|nb s1-row-set.txt set-row --row 5a5a:1:1050 --expect-row st:4:50|"
( src; CDIR=$T/rl/c
  eval "$(grep '^rb_rowcut() ' "$HERE/cache-rebase-record.sh")"
  rb_nb() { printf 'row\tnone\n' > "$CDIR/$1"; }
  kp_row_head s1-row ) 2>/dev/null
is "... a row with no cut: the rig's error" "$(head -c 9 "$T/rig-error.txt")" rig_error
is "kkeep-blocks' cycles after the first: the rollback, then the row; kkeep's: the rollback alone" \
    "$(sed -n '/^kp_blocks_cycle() {$/,/^}$/p' "$SCRIPT" | grep -cE '^        kp_rollback "\$\{p\}s1"$|^        kp_row_head "\$\{p\}s1-row"$') $(grep -c 'kp_row_head' "$SCRIPT")" "2 2"

# kkeep's first upload seen alone: the store down from the import to the
# export, then up, then the wait (runs 49314467810 and 49323605367: two
# uploads at the first read; 49326180470: a raw write makes no cut).
is "kkeep's first upload: the read, the store down, the import to the export, the store up, the wait" \
    "$(sed -n '/^kp_kkeep_cycle() {$/,/^}$/p' "$SCRIPT" | sed -n '/^    rb_serve kk2$/,/^    drain kk-rest.txt idle 1$/p' | grep -oE '^    (rb_read kk-read|under_store (down|up)|import_pool|lim 900 zpool scrub|rb_write kk-d 4|export_pool|rb_wait_at_least kk-first uploaded 1 "\$KP_FIRST_S")' | sed 's/^    //' | tr '\n' '|')" \
    'rb_read kk-read|under_store down|import_pool|lim 900 zpool scrub|rb_write kk-d 4|export_pool|under_store up|rb_wait_at_least kk-first uploaded 1 "$KP_FIRST_S"|'

# What the helps offer.
feat_with() { # skyzfsd-help agent-help [skyzfsd-rc]
    rm -rf "${T:?}/f"; mkdir -p "$T/f"; : > "$T/rig-error.txt"
    printf '#!/bin/sh\ncat %s\nexit %s\n' "$T/f/sh" "${3:-0}" > "$T/f/skyzfsd"; printf '%s\n' "$1" > "$T/f/sh"
    printf '#!/bin/sh\ncat %s\n' "$T/f/ah" > "$T/f/agent"; printf '%s\n' "$2" > "$T/f/ah"
    chmod +x "$T/f/skyzfsd" "$T/f/agent"
    ( src; CDIR=$T/f; SKYZFSD=$T/f/skyzfsd; CUT_AGENT=$T/f/agent; kp_features )
    echo "$(grep '^offered' "$T/f/features.txt" 2>/dev/null | cut -d' ' -f2 | tr '\n' ' ')|$(head -c 9 "$T/rig-error.txt")"
}
SKZ_285='usage: skyzfsd rebase --dir D --run-dir R (--discard-local | --keep-local) --pool-exported [--onto H --yes]
       skyzfsd rebase --dir D --run-dir R --keep-local --abort --yes
         [--kill-at-rebase record|begun|fetch:N|firm|batch:N|copies|token|rebased|removed|abort]
         [--plant keep-base-early|keep-evict-early|keep-copies-first|keep-no-slot-check|keep-no-refusal]'
is "#285's help: the keep, the abort, each point and each plant; the agent's none" \
    "$(feat_with "$SKZ_285" 'usage: skyzfs-agent rebase --discard-local')" \
    "skyzfsd:keep-local abort kill:record kill:begun kill:fetch kill:firm kill:batch kill:copies kill:token kill:rebased kill:removed kill:abort plant:keep-base-early plant:keep-evict-early plant:keep-copies-first plant:keep-no-refusal |"
is "... an agent that offers --keep-local" \
    "$(feat_with "$SKZ_285" 'usage: skyzfs-agent rebase (--discard-local | --keep-local)' | cut -d' ' -f1-2)" \
    "skyzfsd:keep-local agent:keep-local"
is "... an --abort that is the discard's alone: no abort" \
    "$(feat_with 'usage: skyzfsd rebase --dir D --keep-local --pool-exported
       skyzfsd rebase --dir D --discard-local --abort --yes' 'usage: skyzfs-agent')" "skyzfsd:keep-local |"
is "a daemon from before #285: nothing" \
    "$(feat_with 'usage: skyzfsd rebase --discard-local [--kill-at-rebase record|begun|token|slots|map|punch|removed] [--plant rebase-no-punch]' 'usage: skyzfs-agent')" \
    "kill:record kill:begun kill:token kill:removed |"
is "... a name that is only a part of one is not offered" \
    "$(feat_with 'usage: skyzfsd rebase --keep-local [--kill-at-rebase recordx|xbegun] [--plant keep-base-early-x|no-keep-evict-early]' 'usage: skyzfs-agent')" \
    "skyzfsd:keep-local |"
is "... a help that ends nonzero, or with no usage: the rig's error" \
    "$(feat_with "$SKZ_285" 'usage: skyzfs-agent' 1 | cut -d'|' -f2) $(feat_with "$SKZ_285" 'nothing' | cut -d'|' -f2)" \
    "rig_error rig_error"

# The commit object's key in MinIO's data directory listing.
B=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
printf 'cut/.minio.sys/x\ncut/vol/commit/%s0/xl.meta\ncut/vol/commit/%s/xl.meta\ncut/vol/refs/head/xl.meta\n' "${B:1}" "$B" > "$T/list1"
printf 'cut/vol/commit/%s\n' "$B" > "$T/list2"
printf 'other/vol/commit/%s/\n' "$B" > "$T/list3"
key() { ( src; S3_BUCKET="cut"; kp_commit_key "$1" "$B" ); }
is "the key: under the bucket, without xl.meta, the whole name alone" "$(key "$T/list1")" "vol/commit/$B"
is "... a plain object" "$(key "$T/list2")" "vol/commit/$B"
is "... none in the listing: nothing" "$(key "$T/list3" | grep -c .)" 0

# The old base deleted: the delete, then a read that must be 404.
rm_with() { # code-after listing
    rm -rf "${T:?}/d"; mkdir -p "$T/d"; : > "$T/d/calls"
    ( src; CDIR=$T/d; S3_BUCKET="cut"; S3_ENDPOINT=http://s3; S3_LIST="cat $2"; CODE=$1
      AWS_ACCESS_KEY_ID=ak; AWS_SECRET_ACCESS_KEY=sk
      curl() { echo "curl $*" >> "$T/d/calls"; [[ " $* " == *" -X DELETE "* ]] || printf '%s' "$CODE"; }
      kp_rm_base x "$B" )
    echo "$(cat "$T/d/x.rc")|$(cat "$T/d/x-key.txt")|$(grep -c 'DELETE --aws-sigv4 aws:amz:us-east-1:s3 --user ak:sk http://s3/cut/vol/commit/' "$T/d/calls")"
}
is "the old base deleted and gone: 0, its key, one signed delete" "$(rm_with 404 "$T/list1")" "0|vol/commit/$B|1"
is "... still there: 4" "$(rm_with 200 "$T/list1" | cut -d'|' -f1)" 4
is "... not in the listing: 3, nothing deleted" "$(rm_with 404 "$T/list3")" "3|none|0"

# The pass-through told on the volume's own socket, the answer kept.
mkdir -p "$T/t/h" "$T/t/c" "$T/t/vol" "$T/t/run"
cat > "$T/t/h/publish_agent.py" <<EOF
import sys
open('$T/t/args', 'w').write(' '.join(sys.argv[1:]) + '\n' + sys.stdin.read())
print('skyzfs-control 2\n' + open('$T/t/answer').read())
EOF
tell_with() { # yes|no answer
    printf '%s' "$2" > "$T/t/answer"; : > "$T/rig-error.txt"
    ( src; HERE=$T/t/h; CDIR=$T/t/c; VOL=$T/t/vol; RUN=$T/t/run; kp_tell "$1" lab )
    echo "$(head -c 9 "$T/rig-error.txt")|$(tail -n 1 "$T/t/c/lab-tell.txt")"
}
is "told yes, echoed: kept" "$(tell_with yes 'scrub running=yes')" "|scrub running=yes"
is "... on the socket of the volume's directory, by device and inode" "$(head -n 1 "$T/t/args")" \
    "raw $T/t/run/v-$(printf '%x' "$(stat -c %d "$T/t/vol")")-$(printf '%x' "$(stat -c %i "$T/t/vol")")/control $T/t/c/agent.tsv lab"
is "... the greeting, then the word" "$(tail -n 2 "$T/t/args" | tr '\n' '|')" "skyzfs-control ?|scrub running=yes|"
is "told no, answered otherwise: the rig's error" "$(tell_with no 'refused unknown' | cut -d'|' -f1)" rig_error

# A read passed through: the figures; one that filled a block is the rig's error.
passed_with() { # filled-before filled-after read-rc
    rm -rf "${T:?}/p"; mkdir -p "$T/p"; : > "$T/rig-error.txt"; : > "$T/p/calls"
    ( src; CDIR=$T/p; KP_TELL_S=1000; F0=$1; F1=$2; RC=$3
      kp_tell() { echo "tell $1" >> "$T/p/calls"; }
      rb_status() { echo "status $1" >> "$T/p/calls"
          case $1 in *-pre) printf 'cache_filled %s\ncache_passed 0\n' "$F0" ;; *) printf 'cache_filled %s\ncache_passed 9\n' "$F1" ;; esac > "$CDIR/$1.txt"; }
      rb_read() { echo "read $1" >> "$T/p/calls"; echo "$RC" > "$CDIR/$1.rc"; }
      kp_read_passed x )
    echo "$(tr '\n' '|' < "$T/p/calls")$(tr '\t\n' ': ' < "$T/p/x-passed.tsv")|$(head -c 9 "$T/rig-error.txt")"
}
is "a passed read: the status, yes, the read, no, the status; its figures" "$(passed_with 5 5 0)" \
    "status x-pass-pre|tell yes|read x|tell no|status x-pass-post|filled_before:5 filled_after:5 passed_before:0 passed_after:9 |"
is "... one that filled a block: the rig's error" "$(passed_with 5 6 0 | cut -d'|' -f7)" rig_error
is "... a read that failed: the rig's error" "$(passed_with 5 5 1 | cut -d'|' -f7)" rig_error
is "... the background's tells take no rig error and leave nothing behind" \
    "$(sed -n '/^kp_read_passed() {$/,/^}$/p' "$SCRIPT" | grep -cE '^    \( exec > /dev/null 2>&1; while sleep "\$KP_TELL_S"; do kp_send yes "\$label-again" \|\| true; done \) &$|^    pkill -P "\$teller" 2>/dev/null \|\| true$')" 2

# The dry run's figures, in Q8's `key value` lines.
mkdir -p "$T/n"
printf 'head %s\nabsent_bytes 4096\nfree_needed_bytes 123456\nfree_found_bytes unknown\n' "$B" > "$T/n/d.out"
printf 'head: %s\nfree_needed_bytes: 123456\n' "$B" > "$T/n/e.out"
is "the dry run's need and head" "$( (src; CDIR=$T/n; echo "$(kp_needed d) $(kp_dry_head d)") )" "123456 $B"
is "... in another form: none" "$( (src; CDIR=$T/n; echo "$(kp_needed e)|$(kp_dry_head e)") )" "|"

# The filler: what it leaves.
mkdir -p "$T/fl/c" "$T/fl/fs"
( src; CDIR=$T/fl/c; KP_FS=$T/fl/fs; F=1000000
  kp_free() { if [ -e "$KP_FS/filler" ]; then echo $((F - $(stat -c %s "$KP_FS/filler"))); else echo "$F"; fi; }
  fallocate() { echo "$2" >> "$T/fl/calls"; truncate -s "$2" "$3"; }
  kp_fill a 300000; cp "$CDIR/a-fs.tsv" "$T/fl/a"; kp_fill b 2000000; cp "$CDIR/b-fs.tsv" "$T/fl/b"; kp_unfill
  [ -e "$KP_FS/filler" ] && echo left > "$T/fl/left" )
is "the filler leaves what was asked; more than is free: none; then removed" \
    "$(tr '\t\n' ': ' < "$T/fl/a")|$(tr '\t\n' ': ' < "$T/fl/b")|$(cat "$T/fl/left" 2>/dev/null)|$(tr '\n' ' ' < "$T/fl/calls")" \
    "free:300000 wanted:300000 |free:1000000 wanted:2000000 ||700000 "

# A kill row's steps, in order, against fakes.
row_with() { # point [abort-rc rerun-rc]
    rm -rf "${T:?}/k"; mkdir -p "$T/k/c"; : > "$T/k/calls"; : > "$T/rig-error.txt"
    ( src; CDIR=$T/k/c; AB=${2:-0}; RR=${3:-0}
      c() { echo "$*" >> "$T/k/calls"; }
      kp_kill_ready() { c "ready $1"; KP_H=hH; }
      kp_run() { c "run $*"; local rc=0; case $1 in *-pre|*_kill) rc=137 ;; *_abort) rc=$AB ;; *_rerun) rc=$RR ;; esac; echo "$rc" > "$CDIR/$1.rc"; }
      rb_refuse() { c "refuse $*"; echo "$RR" > "$CDIR/$1.rc"; }
      rb_start_13() { c "start $1"; }
      rb_files() { c "files $1"; }
      kp_aborted() { c "aborted $1"; }
      rb_serve() { c "serve $1"; }
      rb_read() { c "read $1"; }
      kp_down() { c "down $1"; }
      kp_kill_row "$1" )
    tr '\n' '|' < "$T/k/calls"
}
is "before R3 (fetch:1): the stop, the kill, a start, the abort; a fresh volume in the stop killed, another head refused, the re-run, its read" \
    "$(row_with fetch:1)" \
    "ready kx_fetch_1|run kx_fetch_1_kill kp_skz --onto hH --yes --kill-at-rebase fetch:1|start kx_fetch_1_start|aborted kx_fetch_1|ready kx_fetch_1-r|run kx_fetch_1_kill2 kp_skz --onto hH --yes --kill-at-rebase fetch:1|files kx_fetch_1-resume|refuse kx_fetch_1_other_onto kp_skz --onto $(printf 'a%.0s' {1..64}) --yes|run kx_fetch_1_rerun kp_skz --onto hH --yes|serve kx_fetch_1-3|read kx_fetch_1-read|down kx_fetch_1-3|"
for p in record begun firm batch:1; do
    is "... $p too: a fresh volume, killed at its point before the re-run" "$(row_with "$p" | cut -d'|' -f5,6,7)" \
        "ready kx_${p//:/_}-r|run kx_${p//:/_}_kill2 kp_skz --onto hH --yes --kill-at-rebase $p|files kx_${p//:/_}-resume"
done
is "R3 on (token): the abort refused, the re-run" "$(row_with token)" \
    "ready kx_token|run kx_token_kill kp_skz --onto hH --yes --kill-at-rebase token|start kx_token_start|refuse kx_token_abort kp_abort|run kx_token_rerun kp_skz --onto hH --yes|serve kx_token-3|read kx_token-read|down kx_token-3|"
is "done (removed): no start, the re-run a refusal with 12, then the read" "$(row_with removed 0 12)" \
    "ready kx_removed|run kx_removed_kill kp_skz --onto hH --yes --kill-at-rebase removed|refuse kx_removed_rerun kp_skz --onto hH --yes|serve kx_removed-3|read kx_removed-read|down kx_removed-3|"
is "the abort's point: a keep killed at begun, the abort killed, a start, the abort; no re-run" "$(row_with abort)" \
    "ready kx_abort|run kx_abort-pre kp_skz --onto hH --yes --kill-at-rebase begun|run kx_abort_kill kp_abort --kill-at-rebase abort|start kx_abort_start|aborted kx_abort|"
is "a re-run that did not end 0 or 12: no serve" "$(row_with firm 0 17 | grep -c serve)" 0
is "the points run kept" "$(row_with copies >/dev/null; cat "$T/k/c/kills.txt")" copies

# The keep killed at begun before the abort's point must end 137.
( src; CDIR=$T/k/c; echo 0 > "$CDIR/x.rc"; kp_rc_is x 137 ) 2>/dev/null
is "a status not the one wanted: the rig's error" "$(head -c 9 "$T/rig-error.txt")" rig_error

# The aborted row: the serve and the copy-out only after an abort that ended 0.
ab_with() { # abort-rc
    rm -rf "${T:?}/a"; mkdir -p "$T/a/c" "$T/a/mnt" "$T/work"; : > "$T/a/calls"; echo data > "$T/a/mnt/f"
    ( src; CDIR=$T/a/c; MNT=$T/a/mnt; RC=$1
      c() { echo "$*" >> "$T/a/calls"; }
      kp_run() { c "run $*"; echo "$RC" > "$CDIR/$1.rc"; }
      kp_header() { c "header $1"; }
      rb_files() { c "files $1"; }
      rb_serve() { c "serve $1"; }
      rb_wait() { c "wait $1 $2 $3"; }
      import_pool() { c "import $*"; }
      export_pool() { c export; }
      kp_down() { c "down $1"; }
      kp_aborted kx_x )
    tr '\n' '|' < "$T/a/calls"
}
is "the abort, its header and files, a serve that stops, the copy-out from a read-only import" "$(ab_with 0)" \
    "run kx_x_abort kp_abort|header kx_x-abort|files kx_x-abort|serve kx_x-2|wait kx_x-abort upload_state no_descent|import -o readonly=on|export|down kx_x-2|"
is "... the copy-out's files" "$(cut -d' ' -f3 "$T/a/c/kx_x-copyout.sha256")|$(cat "$T/a/c/kx_x-copyout.rc")" "f|0"
is "an abort that failed: nothing served" "$(ab_with 2)" "run kx_x_abort kp_abort|header kx_x-abort|files kx_x-abort|"

# The kills in order, each only where its point is offered; K2 and its
# control last.
kills_with() { # features
    rm -rf "${T:?}/ks"; mkdir -p "$T/ks/c"; : > "$T/ks/calls"
    printf '%s\n' "$@" > "$T/ks/c/features.txt"
    ( src; CDIR=$T/ks/c
      kp_kill_row() { echo "row $1" >> "$T/ks/calls"; }
      kp_k2() { echo "k2 $*" >> "$T/ks/calls"; }
      kp_kkeep_kills )
    tr '\n' '|' < "$T/ks/calls"
}
ALL_KILLS=()
for w in record begun fetch firm batch copies token rebased removed abort; do ALL_KILLS+=("offered kill:$w"); done
is "every point offered: each row in the keep's order, then K2 and its control" \
    "$(kills_with "${ALL_KILLS[@]}" 'offered plant:keep-copies-first' | tr ' ' '_')" \
    "row_record|row_begun|row_fetch:1|row_firm|row_batch:1|row_copies|row_token|row_rebased|row_removed|row_abort|k2_|k2_ctl-copies-first-_keep-copies-first|"
is "... fetch not offered: no K2; the control not offered: none" \
    "$(kills_with 'offered kill:record' 'missing kill:fetch' 'offered plant:keep-copies-first') $(kills_with 'offered kill:fetch' 'missing plant:keep-copies-first')" \
    "row record| row fetch:1|k2 |"

# K2: the base deleted is the one the stop's header names, between the
# kill and the re-run.
rm -rf "${T:?}/k2"; mkdir -p "$T/k2/c"; : > "$T/k2/calls"; : > "$T/rig-error.txt"
( src; CDIR=$T/k2/c
  c() { echo "$*" >> "$T/k2/calls"; }
  kp_volume() { c "volume $1"; }
  rb_move() { c "move $1 $2"; printf 'head\thK\n' > "$CDIR/$1-moved.txt"; }
  rb_head() { cut -f2 "$CDIR/$1"; }
  kp_stop() { c "stop $1 $2"; }
  kp_down() { c "down $1"; }
  kp_header() { c "header $1"; printf 'version 4\nbase %s\n' "$B" > "$CDIR/header-$1.tsv"; }
  kp_run() { c "run $*"; }
  kp_rm_base() { c "rm $*"; }
  rb_files() { c "files $1"; }
  kp_k2 ctl-copies-first- keep-copies-first )
is "K2 on demand: the kill at fetch:1, the stop's base deleted, the re-run, with the plant" "$(tr '\n' '|' < "$T/k2/calls")" \
    "volume ctl-copies-first-k2|move ctl-copies-first-k2-h $((3 << 20))|stop ctl-copies-first-k2-stop ctl-copies-first-k2-1|down ctl-copies-first-k2-1|header ctl-copies-first-k2-stop|run ctl-copies-first-k2_kill kp_skz --onto hK --yes --kill-at-rebase fetch:1 --plant keep-copies-first|rm ctl-copies-first-k2-removed $B|run ctl-copies-first-k2_rerun kp_skz --onto hK --yes --plant keep-copies-first|files ctl-copies-first-k2|header ctl-copies-first-k2|"

# The volumes' file system: crebase's size with the reserve and two
# volumes more, for the keep's need (the volume, its copies' bound, the
# reserve twice).
rm -rf "${T:?}/fs"; mkdir -p "$T/fs"
( src; CDIR=$T/fs; VDEV_MB=1024
  rb_fs_size() { printf 'dirty_data_max\t1646960640\nreserve_mb\t4712\nfs_mb\t9832\n' > "$CDIR/fs-size.tsv"; }
  kp_fs_down() { :; }
  truncate() { echo "$2" > "$T/fs/size"; }
  losetup() { return 1; }
  rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; return 1; }
  kp_fs_up 2>/dev/null )
is "the file system for 1 GiB: 9832 + 4712 + 2048 + 1024 MiB, past run 49260636389's need of 11374678016 bytes" \
    "$(cat "$T/fs/size")|$([ $(( $(sed 's/M$//' "$T/fs/size") << 20 )) -gt $((11374678016 + (1024 << 20) * 4)) ] && echo past)" "17616M|past"
is "kkeep-cost's 8 GiB file system sized by the seed's VDEV_MB" \
    "$(sed -n '/^kp_kkeep_cost() {$/,/^}$/p' "$SCRIPT" | grep -cE '^            kp_fs_up$')" 1

is "the volumes' ext4 keeps no blocks for root, which the daemon is" \
    "$(sed -n '/^kp_fs_up() {$/,/^}$/p' "$SCRIPT" | grep -c '^    mkfs.ext4 -q -F -m 0 "\$loop" ')" 1

# The course: the keep not offered: nothing run; offered: the file
# system, the seed, the course, the end.
course_with() { # course keep-offered
    rm -rf "${T:?}/c"; mkdir -p "$T/c"; : > "$T/c/calls"
    ( src; RDIR=$T/c; VDEV_MB=256; OFF=$2
      c() { echo "$*" >> "$T/c/calls"; }
      kp_features() { c features; echo "$OFF skyzfsd:keep-local" > "$CDIR/features.txt"; }
      for f in kp_fs_up kp_seed kp_kkeep kp_kkeep_blocks kp_kkeep_kills kp_kkeep_refuse kp_kkeep_rule kp_kkeep_cost kp_end; do
          eval "$f() { c $f; }"; done
      "rec_$1"; echo "rc $?" >> "$T/c/calls" )
    tr '\n' '|' < "$T/c/calls"
}
is "kkeep-kills, the keep offered: in order" "$(course_with kkeep-kills offered)" \
    "features|kp_fs_up|kp_seed|kp_kkeep_kills|kp_end|rc 0|"
is "... its course, its size, its hooks" \
    "$(cat "$T/c/k/course.txt" "$T/c/k/size.txt" | tr '\n' ' ')$(grep -cE '^    ON_DAEMON_WRONG=cache_verdict$|^    ON_RIG_ERROR=kp_judged$' "$SCRIPT")" \
    "kkeep-kills 268435456 2"
is "the keep not offered: the helps read, nothing run" "$(course_with kkeep missing)" "features|rc 0|"
for c in $CK_NAMED; do
    is "rec_$c runs its own" "$(course_with "$c" offered | cut -d'|' -f4)" "kp_$(echo "$c" | tr '-' '_')"
done

# The rig's error: kept, the check run on what was done, with the first
# seed's name in kkeep-cost; 1 where the check found a verdict, else 2.
judged_with() { # check-rc
    rm -rf "${T:?}/j"; mkdir -p "$T/j/k"
    printf '#!/bin/sh\necho "$@" > %s\nexit %s\n' "$T/j/args" "$1" > "$T/j/check"; chmod +x "$T/j/check"
    ( src; NAME=kkeep-cost-8g; KP_NAME=kkeep-cost; RDIR=$T/j; CDIR=$T/j/k; OUT=$T/j; VDEV_MB=8; CHECK=$T/j/check
      kp_judged "serve 3 did not start"; echo "rc $?" > "$T/j/rc" )
    echo "$(cat "$T/j/k/rig-error.txt")|$(cat "$T/j/args")|$(tr '\t' ' ' < "$T/j/recordings.tsv")|$(cat "$T/j/rc")"
}
is "a rig error with no verdict found: 2, under the course's name" "$(judged_with 2)" \
    "serve 3 did not start|kkeep-cost $T/j - - 8388608|kkeep-cost checked exit 2|rc 2"
is "... with one: 1; the check's 0: still 2" "$(judged_with 1 | cut -d'|' -f4) $(judged_with 0 | cut -d'|' -f4)" "rc 1 rc 2"

# The course's texts the check relies on.
is "the cost stops at a fixed 120 s, the second seed is 8 GiB" \
    "$(sed -n 's/^KP_COST_STOP_S=//p; s/^KP_COST_8G_MB=//p' "$SCRIPT" | tr '\n' ' ')" "120 8192 "
is "the no-space filler leaves half the dry run's need, ENOSPC's its own" \
    "$(grep -cE '^    kp_fill kr_no_space \$\(\(needed / 2\)\)$|^    kp_fill kr_enospc \$\(\(KP_ENOSPC_LEFT_MB << 20\)\)$' "$SCRIPT")" 2
is "the old base's 17 is kkeep-refuse's last refusal" \
    "$(sed -n '/^kp_kkeep_refuse() {$/,/^}$/p' "$SCRIPT" | grep -E '^    rb_refuse ' | tail -n 1 | cut -d' ' -f6)" kr_old_base
is "kkeep-refuse's refusals in the check's table" \
    "$(sed -n '/^kp_kkeep_refuse() {$/,/^}$/p' "$SCRIPT" | grep -oE 'rb_refuse kr_[a-z_]+ ' | cut -d' ' -f2 | LC_ALL=C sort | tr '\n' ' ')" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_keep_check as c; print(" ".join(sorted(k for k in c.REFUSALS if k not in c.AGENT_GATED)), end=" ")' "$HERE")"
is "every keep is skyzfsd's with the pool exported" "$(grep -c '^kp_skz() { "\$SKYZFSD" rebase --dir "\$VOL" --run-dir "\$RUN" --keep-local --pool-exported "\$@"; }$' "$SCRIPT")" 1

# The wiring.
is "cut-record.sh names them by name only, knows them, sources the file after crebase's" \
    "$(grep -c "^CKEEP_NAMED=\"$CK_NAMED\"\$" "$CUT") $(grep -c 'KNOWN="\$ALL .* \$CREBASE_NAMED \$CKEEP_NAMED[ \"]' "$CUT") $(grep -cE '^ALL=.*kkeep' "$CUT") $(grep -n -e '^\. "\$HERE/cache-rebase-record.sh"$' -e '^\. "\$HERE/cache-keep-record.sh"$' "$CUT" | cut -d: -f2 | tr '\n' ' ')" \
    '1 1 0 . "$HERE/cache-rebase-record.sh" . "$HERE/cache-keep-record.sh" '
is "... the kills' and the cost's volumes" \
    "$(grep -cE '^        kkeep-kills\) VDEV_MB=\$KP_KILLS_MB ;;$|^        kkeep-cost\) VDEV_MB=\$KP_COST_1G_MB ;;$' "$CUT")" 2
is "cache_check.py hands them to their check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c; print(" ".join(c.KEEP_COURSES))' "$HERE")" "$CK_NAMED"
# The input's description names them by name (test_cache_full_record.sh
# holds that it names every course of the rig), not in its default list.
is "the workflow runs the tests, names them in its header and in the input's description, not in its default list" \
    "$(grep -c 'run: python3 tests/kernel/test_cache_keep_check.py -v$' "$WF") $(grep -c 'run: bash tests/kernel/test_cache_keep_record.sh$' "$WF") $(grep -c "^# The courses kkeep, kkeep-blocks, kkeep-kills, kkeep-refuse, kkeep-rule\$" "$WF")$(grep -c "By name: [a-z -]* $CK_NAMED " <(grep 'description: "courses' "$WF"))$(grep -E 'RECORDINGS:-' "$WF" | grep -c kkeep)" \
    "1 1 110"

# The plan's jobs, by the workflow's own step.
cat > "$T/jobs.py" <<'EOF'
import json, sys
print(' '.join(':'.join((j['image'], j['set'], j['recs'].replace(' ', ','), str(j['minutes'])))
               for j in json.load(sys.stdin)))
EOF
plan_with() { # recordings images
    local script
    script=$(sed -n '/^      - id: plan$/,/^  record:$/p' "$WF" | sed -n '/^        run: |$/,$p' | sed '1d; /^  record:$/d; s/^          //')
    own=$(sed -n "s/^          KEEP_OWN_JOB: '\(.*\)'\$/\1/p" "$WF")
    : > "$T/out"
    IMAGES=$2 EVENT=workflow_dispatch RECORDINGS=$1 KEEP_OWN_JOB=$own GITHUB_OUTPUT=$T/out bash -c "$script" > /dev/null 2>&1
    sed -n 's/^jobs=//p' "$T/out" | python3 -I "$T/jobs.py"
}
is "the plan: the default list, one job an image" "$(plan_with "" '["ubuntu-26.04","ubuntu-26.04-arm"]')" \
    "ubuntu-26.04:main::120 ubuntu-26.04-arm:main::120"
is "... the keep's courses: the kills and the cost each in a job of its own, 60 minutes" \
    "$(plan_with "kkeep kkeep-kills kkeep-refuse kkeep-cost" '["ubuntu-26.04"]')" \
    "ubuntu-26.04:main:kkeep,kkeep-refuse:120 ubuntu-26.04:kkeep-kills:kkeep-kills:60 ubuntu-26.04:kkeep-cost:kkeep-cost:60"
is "... the kills alone: no main job" "$(plan_with "kkeep-kills" '["ubuntu-26.04"]')" "ubuntu-26.04:kkeep-kills:kkeep-kills:60"
is "the job's limit, its recordings and its artifact by the plan" \
    "$(grep -cE '^    timeout-minutes: \$\{\{ matrix.minutes \}\}$|^          RECORDINGS: \$\{\{ matrix.recs \}\}$|^        include: \$\{\{ fromJSON\(needs.plan.outputs.jobs\) \}\}$|name: cache-rig-\$\{\{ matrix.image \}\}\$\{\{ matrix.set != .main. && format\(.-\{0\}., matrix.set\) \|\| .. \}\}$' "$WF")" 4

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
