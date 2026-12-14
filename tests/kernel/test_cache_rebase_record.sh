#!/bin/bash
# Tests of the course crebase and its control crebasec
# (cache-rebase-record.sh): the kinds, the refusals at the start, the wait
# for a status word against a fake skyzfsd, a refusal's reads of the
# volume's directory and its files, node B's guarded commit onto head,
# the present map's header read through the check, the image's allocated
# size, the plants read from the helps, the refusals of case B in order
# with the lock held by the rig during b_lock, the course's cases in order
# (and nothing run in the control), the rig's error judged, and the
# wiring into cut-record.sh, cache_check.py and the workflow. No kernel,
# no daemon.
# Run: bash tests/kernel/test_cache_rebase_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-rebase-record.sh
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

# The script sourced as cut-record.sh would.
src() {
    RECS=""; UPLOAD=1; CREBASE_NAMED="crebase crebasec"; S3_DOWN=d; S3_UP=u; CUT_AGENT=$T/agent; WORK=$T/work
    # shellcheck source=tests/kernel/cache-rebase-record.sh
    . "$SCRIPT"
    log() { :; }
    rig_error() { echo "rig_error: $*" >> "$T/rig-error.txt"; exit 2; }
    lim() { shift; "$@"; }
}
started() { # RECS UPLOAD S3_DOWN CUT_AGENT
    (RECS=$1; UPLOAD=$2; CREBASE_NAMED="crebase crebasec"; S3_DOWN=$3; S3_UP=$3; CUT_AGENT=$4; WORK=$T/work
     # shellcheck source=tests/kernel/cache-rebase-record.sh
     . "$SCRIPT" 2>/dev/null; echo ran); echo "rc $?"
}

is "the kinds" "$( (src; for c in crebase crebasec cstart; do rb_kind "$c" || echo none; done | tr '\n' ' ') )" \
    "plain planted none "
is "a course with no uploads is refused at the start" "$(started crebase 0 d "$T/agent")" "rc 64"
is "... the control too" "$(started crebasec 0 d "$T/agent")" "rc 64"
is "... one with no store commands" "$(started crebase 1 "" "$T/agent")" "rc 64"
is "... the control needs none" "$(started crebasec 1 "" "$T/agent")" "ran
rc 0"
is "... one with no agent, the control too" "$(started crebase 1 d "$T/none") $(started crebasec 1 d "")" "rc 64 rc 64"
is "another course is not refused" "$(started cstart 0 "" "")" "ran
rc 0"

# The wait for a status word, against a fake daemon whose status says
# `upload_state no_descent` from its Nth read on.
mkdir -p "$T/w"
cat > "$T/w/skyzfsd" <<EOF
#!/bin/bash
n=\$(cat "$T/w/n" 2>/dev/null || echo 0); n=\$((n + 1)); echo "\$n" > "$T/w/n"
if [ "\$n" -ge "\$(cat "$T/w/at")" ]; then echo "upload_state no_descent"; else echo "upload_state idle"; fi
echo "uploaded \$n"
EOF
chmod +x "$T/w/skyzfsd"
wait_with() { # at limit
    rm -f "$T/w/n"; echo "$1" > "$T/w/at"
    ( src; CDIR=$T/w; SKYZFSD=$T/w/skyzfsd; rb_wait x upload_state no_descent "$2" )
    echo "$(tr '\n' ' ' < "$T/w/x-wait.tsv")|$(head -n 1 "$T/w/x-status.txt")"
}
# SECONDS counts whole seconds: a first read that straddles one reads 1
# (run 49267396679), so the seconds are 0 or 1 and the reads one.
is "the wait: the word come at the first read, the seconds it took, the status kept" \
    "$(wait_with 1 10 | sed -E 's/^seconds	[01] /seconds	0-1 /')|reads $(cat "$T/w/n")" \
    "seconds	0-1 limit	10 |upload_state no_descent|reads 1"
is "the wait: the word not come in its limit, none, the last status kept" "$(wait_with 100000 1)" \
    "seconds	none limit	1 |upload_state idle"
rm -f "$T/w/n"; echo 100000 > "$T/w/at"
( src; CDIR=$T/w; SKYZFSD=$T/w/skyzfsd; rb_wait_at_least y uploaded 3 10 )
is "the wait for a count: met at the third read" "$(sed -n 's/^uploaded //p' "$T/w/y-status.txt")" 3

# A refusal: the directory read twice and after, the command's line, its
# output and its status.
mkdir -p "$T/r/vol/sub" "$T/r/c"
echo a > "$T/r/vol/home.img"; echo b > "$T/r/vol/present.map"; echo c > "$T/r/vol/sub/x"
refuse() { ( src; CDIR=$T/r/c; VOL=$T/r/vol; RB_QUIET_S=0; rb_refuse "$@" ); }
quiet() { echo "said on out"; echo "refused here" >&2; return 5; }
touches() { echo z >> "$T/r/vol/present.map"; return 0; }
refuse q quiet --pool-exported
is "a refusal: its status, its words, its line" \
    "$(cat "$T/r/c/q.rc")|$(cat "$T/r/c/q.out")|$(cat "$T/r/c/q.err")|$(cat "$T/r/c/q.cmd")" \
    "5|said on out|refused here|quiet --pool-exported"
is "... the directory read three times, each file by name, alike" \
    "$(cut -d' ' -f3 "$T/r/c/q-pre0.sha256" | tr '\n' ' ')|$(cmp -s "$T/r/c/q-pre0.sha256" "$T/r/c/q-pre.sha256" && cmp -s "$T/r/c/q-pre.sha256" "$T/r/c/q-post.sha256" && echo same)" \
    "home.img present.map sub/x |same"
rm -f "$T/r/n"
settling() { n=$(cat "$T/r/n" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > "$T/r/n"; [ "$n" -gt 3 ] || echo "$n" >> "$T/r/vol/home.img"; }
( src; CDIR=$T/r/c; VOL=$T/r/vol; RB_QUIET_S=0; rb_hash() { settling; (cd "$VOL" && sha256sum home.img) > "$CDIR/$1.sha256"; }; rb_refuse s quiet )
is "... a directory still settling: read again until two reads agree (four before, one after)" \
    "$(cat "$T/r/n")|$(cmp -s "$T/r/c/s-pre0.sha256" "$T/r/c/s-pre.sha256" && echo same)" "5|same"
refuse t touches
is "... a command that writes a file: the read after differs in that file alone" \
    "$(diff "$T/r/c/t-pre.sha256" "$T/r/c/t-post.sha256" | grep -c '^[<>]')|$(diff "$T/r/c/t-pre.sha256" "$T/r/c/t-post.sha256" | grep -c 'present.map$')|$(cat "$T/r/c/t.rc")" \
    "2|2|0"
is "... the check reads the reads" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as cc; print(len(cc.read_sums(open(sys.argv[2]).read())))' "$HERE" "$T/r/c/t-post.sha256")" 3

# Node B's commit onto head, guarded by the row it read: taken again where
# the row moved, at most five times; a row with no cut is the rig's error.
move_with() { # moves-before-ok row-text
    rm -rf "${T:?}/m"; mkdir -p "$T/m"; : > "$T/rig-error.txt"; : > "$T/m/calls"
    ( src; CDIR=$T/m; acts=0
      nodeb() {
          echo "$*" >> "$T/m/calls"
          case $1 in
              row) printf '%s\n' "$ROW" ;;
              move-head) acts=$((acts + 1)); if [ "$acts" -gt "$MOVES" ]; then printf 'head\t%064d\n' 7; else echo "row	moved"; return 6; fi ;;
          esac
      }
      ROW=$2; MOVES=$1; rb_move x )
    echo "$(cat "$T/m/x-moved.rc" 2>/dev/null)|$(grep -c move-head "$T/m/calls")|$(head -c 9 "$T/rig-error.txt")"
}
ROW_OK=$(printf 'head\tabc\t3\nrow\t0a0b\t7\t42')
is "node B's commit at once" "$(move_with 0 "$ROW_OK")" "0|1|"
is "... on the row's cut, its group 1000 past the row's" "$(grep move-head "$T/m/calls")" \
    "move-head --at 0 --group 1042 --expect-row 0a0b:7:42"
is "... the head it made, as the check reads it" "$(cut -f1 "$T/m/x-moved.txt")" head
is "... the row moved four times: taken again" "$(move_with 4 "$ROW_OK")" "0|5|"
is "... five times: the rig's error" "$(move_with 5 "$ROW_OK")" "6|5|rig_error"
is "... a row with no cut: the rig's error" "$(move_with 0 "$(printf 'head\tabc\t3\nrow\tnone')")" "|0|rig_error"
nb_with() { # rc
    rm -rf "${T:?}/n"; mkdir -p "$T/n"; : > "$T/rig-error.txt"
    ( src; CDIR=$T/n; nodeb() { echo said; return "$RC"; }; RC=$1; rb_nb x.txt log; echo "$?" > "$T/n/returned" )
    echo "$(cat "$T/n/x.txt.rc")$(cat "$T/n/returned" 2>/dev/null)|$(head -c 9 "$T/rig-error.txt")"
}
is "node B's 0, 3, 4 and 6 are answers, kept and returned; 2 is the rig's error" \
    "$(nb_with 0) $(nb_with 3) $(nb_with 4) $(nb_with 6) $(nb_with 2)" "00| 33| 44| 66| 2|rig_error"

# The present map's header read through the check.
mkdir -p "$T/h/vol" "$T/h/c"
python3 -I - "$HERE" "$T/h/vol/present.map" <<'EOF'
import struct, sys
sys.path.insert(0, sys.argv[1])
import cache_rebase_check as rc
def page(seq, version, mark):
    p = bytearray(4096)
    struct.pack_into('<QQ', p, 0, 0, seq)
    p[16:24] = b'SKZPRSNT'
    struct.pack_into('<I', p, 24, version)
    p[80] = 1
    p[88:120] = bytes(range(32))
    if version == 4:
        p[83] = mark
        p[168:200] = bytes(range(32))
    struct.pack_into('<I', p, 4092, rc.crc32c(bytes(p[:4092])))
    return bytes(p)
open(sys.argv[2], 'wb').write(page(4, 4, 2) + page(3, 3, 0) + page(2, 3, 0) + bytes(8192))
EOF
( src; CDIR=$T/h/c; VOL=$T/h/vol; rb_header x )
is "the header: the newest copy's version, mark and base" \
    "$(sed -n 's/^version //p; s/^mark //p; s/^base //p' "$T/h/c/header-x.tsv" | tr '\n' ' ')" \
    "4 rebased 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f "
rm "$T/h/vol/present.map"
( src; CDIR=$T/h/c; VOL=$T/h/vol; rb_header y; echo "rc $?" > "$T/h/rc" )
is "... no map: an error line, and the course goes on" "$(cut -d' ' -f1 "$T/h/c/header-y.tsv")|$(cat "$T/h/rc")" "error|rc 0"

# The image's allocated size and length.
mkdir -p "$T/a/vol" "$T/a/c"
truncate -s 64M "$T/a/vol/home.img"
( src; CDIR=$T/a/c; VOL=$T/a/vol; rb_alloc x )
is "a sparse image: nothing allocated, its length, a file system named" \
    "$(sed -n 's/^allocated\t//p; s/^length\t//p' "$T/a/c/alloc-x.tsv" | tr '\n' ' ')|$(sed -n 's/^fstype\t//p' "$T/a/c/alloc-x.tsv" | grep -c .)" \
    "0 67108864 |1"

# The loop file systems' size: past the daemon's reserve (3 x
# zfs_dirty_data_max in 4 MiB regions), four times the volume and the
# margin; a parameter that cannot be read is the rig's error.
size_with() { # dirty
    rm -rf "${T:?}/z"; mkdir -p "$T/z"; : > "$T/rig-error.txt"
    [ -z "$1" ] || echo "$1" > "$T/z/dirty"
    ( src; CDIR=$T/z; VDEV_MB=512; RB_DIRTY_PARAM=$T/z/dirty; rb_fs_size )
    echo "$(cut -f2 "$T/z/fs-size.tsv" 2>/dev/null | tr '\n' ' ')|$(head -c 9 "$T/rig-error.txt")"
}
is "the size: the reserve of the runner's 1646960640 bytes (4712 MiB), 4 x 512 MiB, 1024 MiB" \
    "$(size_with 1646960640)" "1646960640 4712 7784 |"
is "... the reserve rounded up to whole 4 MiB regions: one region, and one byte past it two" "$(size_with 1398101 | cut -d" " -f2) $(size_with 1398102 | cut -d" " -f2)" "4 8"
is "... no parameter: the rig's error" "$(size_with "" | cut -d'|' -f2)" rig_error
is "... the run that failed under the reserve (2048 MiB) is below it" \
    "$([ "$(size_with 1646960640 | cut -d' ' -f3)" -gt $((4940890112 >> 20)) ] && echo past)" past

# A serve that starts under a hold is the rig's error; one with none goes on.
serve_with() { # cache_hold
    rm -rf "${T:?}/s"; mkdir -p "$T/s/c"; : > "$T/rig-error.txt"
    ( src; RDIR=$T/s; CDIR=$T/s/c; SERVE_LOG=$T/s/serve.log
      echo "skyzfsd: the image's file system has 1 bytes free, under the reserve of 2 bytes" > "$SERVE_LOG"
      serve_start() { printf 'state serving\ncache_hold %s\n' "$HOLD" > "$RDIR/status-start-$1.txt"; }
      HOLD=$1; rb_serve 3; echo went-on > "$T/s/on" )
    echo "$(cat "$T/s/on" 2>/dev/null)|$(cut -c1-62 "$T/rig-error.txt")|$(grep -c . "$T/s/c/status-start-3.txt")"
}
is "a start with no hold goes on, its status kept" "$(serve_with none)" "went-on||2"
is "... under the free-space hold: the rig's error, with the daemon's words" "$(serve_with free_space)" \
    "|rig_error: serve 3 started with cache_hold free_space: skyzfsd|2"
is "every serve of the course is started so (serves 3 and 5 by rb_after's)" \
    "$(grep -cE '^    serve_start ' "$SCRIPT") $(grep -cE '^    rb_serve ' "$SCRIPT")" "1 10"

# The armed serve after a discard: read whole with the store up, then the
# store down, the pool imported, written and exported, the store back.
rm -rf "${T:?}/k9"; mkdir -p "$T/k9/c"; : > "$T/k9/calls"
( src; CDIR=$T/k9/c; RB_KILL_S=1; SERVE_PID=999999999; SERVE_LOG=$T/k9/serve.log; : > "$SERVE_LOG"; POOL=skzcut
  c() { echo "$*" >> "$T/k9/calls"; }
  rb_read() { c "read $1"; echo 0 > "$CDIR/$1.rc"; }
  under_store() { c "store $1"; }
  import_pool() { c import; }
  export_pool() { c export; }
  rb_write() { c "write $1"; }
  z() { shift; c "$*"; }
  serve_end() { SERVE_RC=137; }
  rb_swap_kill e 7 )
is "the armed serve: the whole read before the store goes down, the import after" "$(tr '\n' '|' < "$T/k9/calls")" \
    "read e-warm|store down|import|write e-1|zpool sync skzcut|export|store up|"
is "... its status and how it ended kept" "$(tr '\t\n' ': ' < "$T/k9/c/e-kill.tsv")" "status:137 how:hook "

# The plants, from each binary's help.
plants_with() { # skyzfsd-help agent-help
    rm -rf "${T:?}/p"; mkdir -p "$T/p"; : > "$T/rig-error.txt"
    printf '#!/bin/sh\nprintf "%%s\\n" "%s"\n' "$1" > "$T/p/skyzfsd"; printf '#!/bin/sh\nprintf "%%s\\n" "%s"\n' "$2" > "$T/p/agent"
    chmod +x "$T/p/skyzfsd" "$T/p/agent"
    ( src; CDIR=$T/p; SKYZFSD=$T/p/skyzfsd; CUT_AGENT=$T/p/agent; rb_plants )
    echo "$(cat "$T/p/plant.txt" 2>/dev/null | tr '\n' ' ')|$(head -c 9 "$T/rig-error.txt")"
}
# Case D's, none offered by a binary either.
NEW_MISSING=" missing rebase-open-ignores-record missing rebase-open-ignores-begun missing rebase-no-new-token missing rebase-header-before-slots missing rebase-punch-before-map missing rebase-record-head-not-compared"
OLD_SKZ='usage: skyzfsd serve [--plant hold-error|no-fallback|no-evict|no-wake|no-start-check|punch-first]'
is "this package's binaries offer no plant for the rebase" \
    "$(plants_with "$OLD_SKZ" 'usage: skyzfs-agent rebase')" \
    "missing rebase-no-punch missing rebase-keep-mark missing rebase-pass-held$NEW_MISSING |"
is "... a daemon that offers one: offered" \
    "$(plants_with 'usage: skyzfsd serve [--plant no-wake|rebase-no-punch]' 'usage: skyzfs-agent rebase [--plant rebase-pass-held]')" \
    "offered rebase-no-punch missing rebase-keep-mark offered rebase-pass-held$NEW_MISSING |"
is "... a name that is only a part of one is not offered" \
    "$(plants_with 'usage: skyzfsd serve [--plant rebase-no-punch-x]' 'usage: skyzfs-agent')" \
    "missing rebase-no-punch missing rebase-keep-mark missing rebase-pass-held$NEW_MISSING |"
is "... a help with no usage is the rig's error" "$(plants_with 'nothing' 'usage: skyzfs-agent' | cut -d'|' -f2)" rig_error

# The refusals of case B, in order, against fakes; the lock held by the
# rig while b_lock runs, and let go after.
rm -rf "${T:?}/b"; mkdir -p "$T/b/c" "$T/b/vol"; : > "$T/b/vol/lock"; : > "$T/b/calls"
( src; CDIR=$T/b/c; VOL=$T/b/vol; RDIR=$T/b
  c() { echo "$*" >> "$T/b/calls"; }
  rb_refuse() {
      if [ "$1" = b_lock ]; then
          if flock -x -n "$VOL/lock" true; then c "refuse b_lock (lock free)"; else c "refuse b_lock (lock held)"; fi
      else c "refuse $*"; fi
  }
  rb_read() { c "read $1"; }
  rb_status() { c "status $1"; }
  import_pool() { c import; }
  export_pool() { c export; }
  cache_stop() { c "stop $1"; }
  rb_detach() { c "detach $1"; }
  rb_nb() { c "nb $1 $2"; case $1 in b-dry-row.txt) printf 'head\tabc\t3\nrow\t0a0b\t7\t42\n' > "$CDIR/$1" ;; esac; }
  printf 'head\t%s\n' hA > "$CDIR/a-moved.txt"; printf 'head\t%s\t3\n' hB > "$CDIR/rest-1-row.txt"
  rb_head() { cut -f2 "$CDIR/$1" | head -n 1; }
  rb_refusals )
is "case B: each refusal in its state, in order" "$(tr '\n' '|' < "$T/b/calls")" \
    "export|read a-stop-read|status status-a-stop|refuse b_serving rb_skz --pool-exported|refuse b_agent_held rb_agent 1|refuse b_agent_under_way rb_agent 2|import|refuse b_agent_imported rb_agent 1|export|stop 2|refuse b_waiting rb_skz --pool-exported|detach 2|refuse b_lock (lock held)|refuse b_onto rb_skz --pool-exported --onto hB --yes|refuse b_dry_run rb_skz --pool-exported|nb b-dry-row.txt row|nb b-unreadable-set.txt set-row|refuse b_unreadable rb_skz --pool-exported --onto hA --yes|"
is "... the lock taken, and let go after" \
    "$(cat "$T/b/c/b-lock-held.txt")|$(flock -x -n "$T/b/vol/lock" true && echo free)" "held|free"

# The course's cases in order, and nothing run in the control.
course_with() { # course
    rm -rf "${T:?}/k"; mkdir -p "$T/k"; : > "$T/k/calls"
    ( src; RDIR=$T/k; VDEV_MB=512
      c() { echo "$*" >> "$T/k/calls"; }
      rb_plants() { c plants; echo "missing rebase-no-punch" > "$CDIR/plant.txt"; }
      for f in rb_fs_up rb_not_cache cache_seed rb_begin rb_stop rb_refusals rb_case_a rb_case_b rb_case_c rb_case_e \
          rb_case_kills rb_case_d rb_end; do eval "$f() { c $f; }"; done
      "rec_$1"; echo "rc $?" >> "$T/k/calls" )
}
course_with crebase
is "crebase: the plants read, then 0, 1, A, B, C (a) (b) (c) (e), D, C (d) and the end, in order" "$(tr '\n' '|' < "$T/k/calls")" \
    "plants|rb_fs_up|rb_not_cache|cache_seed|rb_begin|rb_stop|rb_refusals|rb_case_a|rb_case_b|rb_case_c|rb_case_e|rb_case_kills|rb_case_d|rb_end|rc 0|"
is "... its kind, its size and its hooks" \
    "$(cat "$T/k/r/kind.txt" "$T/k/r/size.txt" | tr '\n' ' ')$(grep -cE '^    ON_DAEMON_WRONG=cache_verdict$|^    ON_RIG_ERROR=rb_judged$' "$SCRIPT")" \
    "plain 536870912 2"
course_with crebasec
is "crebasec: the plants read, nothing run" "$(tr '\n' '|' < "$T/k/calls")|$(cat "$T/k/r/kind.txt")" "plants|rc 0||planted"
is "the courses by name" "$(grep -cE '^rec_crebase\(\) \{ rb_course crebase; \}$|^rec_crebasec\(\) \{ rb_course crebasec; \}$' "$SCRIPT")" 2

# The rig's error in a case: kept, the check run on what was done, its
# line in recordings.tsv; the recording's status 1 where the check found a
# verdict, else 2.
judged_with() { # check-rc
    rm -rf "${T:?}/j"; mkdir -p "$T/j/r"
    printf '#!/bin/sh\necho "$@" > %s\nexit %s\n' "$T/j/args" "$1" > "$T/j/check"; chmod +x "$T/j/check"
    ( src; NAME=crebase; RDIR=$T/j; CDIR=$T/j/r; OUT=$T/j; VDEV_MB=8; CHECK=$T/j/check; rb_judged "serve 3 did not start"; echo "rc $?" > "$T/j/rc" )
    echo "$(cat "$T/j/r/rig-error.txt")|$(cat "$T/j/args")|$(cat "$T/j/recordings.tsv" | tr '\t' ' ')|$(cat "$T/j/rc")"
}
is "a rig error with no verdict found: 2" "$(judged_with 2)" \
    "serve 3 did not start|crebase $T/j - - 8388608|crebase checked exit 2|rc 2"
is "... with one: 1" "$(judged_with 1 | cut -d'|' -f4)" "rc 1"
is "... the check's 0 is still the rig's error" "$(judged_with 0 | cut -d'|' -f4)" "rc 2"

is "the first publish's limit is 900 s, its timeout 300 s past it; AG2's stays short" \
    "$(sed -n 's/^RB_PUBLISH_S=//p' "$SCRIPT") $(grep -c '^    rb_publish 1 "\$RB_PUBLISH_S"$' "$SCRIPT") $(grep -c 'timeout \$((\$2 + 300)) "\$AGENT" publish' "$SCRIPT") $(grep -c '^    rb_publish 2 "\$RB_UNDER_WAY_S"$' "$SCRIPT")" \
    '${CUT_RB_PUBLISH_S:-900} 1 1 1'
is "case (e): node B's head read after serve 8, which may cut after its advance" \
    "$(sed -n '/^rb_case_e() {$/,/^}$/p' "$SCRIPT" | grep -nE '^    (cache_stop 8|rb_nb e-end-row.txt row|rb_header e-end)$' | cut -d: -f2 | tr '\n' '|')" \
    "    cache_stop 8|    rb_nb e-end-row.txt row|    rb_header e-end|"

# What the course leaves for the check: the end row and the reads named as
# the check reads them.
is "the end row and log of a discard's after-part" \
    "$(grep -cE '^    rb_nb "\$label-end-row.txt" row$|^    rb_nb "\$label-log.txt" log \|\| true$' "$SCRIPT")" 2
is "the first upload waited for after the writes" \
    "$(sed -n '/^rb_after() {$/,/^}$/p' "$SCRIPT" | grep -nE 'rb_write|rb_wait_at_least' | cut -d: -f2 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "rb_write rb_wait_at_least "
is "the pool over the deleted device read with lim only, its outputs in files" \
    "$(sed -n '/^rb_end() {$/,/^}$/p' "$SCRIPT" | grep -E 'zpool (list|status|reopen)|/state' | grep -vc '^ *\(lim \|st=\$(lim \)')" 0
# Case D against fakes: a start that must refuse, run in the foreground
# with serve_start's options, the devices read before and after it.
rm -rf "${T:?}/d"; mkdir -p "$T/d/c" "$T/d/vol"
printf '#!/bin/sh\necho "$*" > %s\necho "skyzfsd: a rebase of the volume has begun" >&2\nexit 13\n' "$T/d/args" > "$T/d/skyzfsd"
chmod +x "$T/d/skyzfsd"
( src; CDIR=$T/d/c; VOL=$T/d/vol; RUN=$T/d/run; SKYZFSD=$T/d/skyzfsd; HOLD=1; SERVE_ARGS=(--lease-ttl-s 300)
  rb_start_refused dk_x_start 2>/dev/null; echo "rc $?" > "$T/d/rc" )
is "the start that must refuse: its options, its status, the devices before and after" \
    "$(cat "$T/d/args")|$(cat "$T/d/rc")|$(find "$T/d/c" -type f -printf '%f\n' | LC_ALL=C sort | tr '\n' ' ')" \
    "serve --dir $T/d/vol --run-dir $T/d/run --hold-cuts --lease-ttl-s 300 --request-log $T/d/c/dk_x_start-requests.tsv|rc 13|dk_x_start-dev-post.txt dk_x_start-dev-pre.txt "
start13_with() { # rc
    rm -rf "${T:?}/d13"; mkdir -p "$T/d13/c"; : > "$T/d13/calls"
    ( src; CDIR=$T/d13/c
      rb_refuse() { echo "$*" >> "$T/d13/calls"; echo "$RC" > "$CDIR/$1.rc"; }
      rb_detach() { echo "detach $*" >> "$T/d13/calls"; }
      RC=$1; rb_start_13 dk_y_start )
    tr '\n' '|' < "$T/d13/calls"
}
is "... refused with 13: nothing detached" "$(start13_with 13)" "dk_y_start rb_start_refused dk_y_start|"
is "... one that served: its device detached, the course goes on" "$(start13_with 137)" \
    "dk_y_start rb_start_refused dk_y_start|detach dk_y_start held|"
# The steps of a kill point, in order, against fakes.
kill_with() { # point
    rm -rf "${T:?}/ka"; mkdir -p "$T/ka/c" "$T/ka/vol" "$T/work"; : > "$T/ka/calls"
    echo rec > "$T/ka/vol/rebase.record"
    ( src; CDIR=$T/ka/c; VOL=$T/ka/vol
      c() { echo "$*" >> "$T/ka/calls"; }
      rb_refuse() { c "refuse $*"; [ "$1" != dk_begun_header ] || c "record there: $(find "$VOL" -name rebase.record | grep -c .)"; }
      rb_start_13() { rb_refuse "$1" rb_start_refused "$1"; }
      rb_header() { c "header $1"; }
      rb_alloc() { c "alloc $1"; }
      rb_files() { c "files $1"; }
      rb_head() { case $1 in *-moved.txt) echo hP ;; *-row.txt) echo hB ;; esac; }
      rb_kill_at "$1" )
    tr '\n' '|' < "$T/ka/calls"
    echo
    echo "$(cat "$T/ka/c/dk_begun_header-aside.txt" 2>/dev/null)$(find "$T/ka/vol" -type f -printf '%f\n')"
}
is "the kill at begun: the kill, a start, a start with the record set aside and put back, another --onto, the re-run, 12" \
    "$(kill_with begun)" \
    "refuse dk_begun_kill rb_skz --pool-exported --onto hP --yes --kill-at-rebase begun|header dk_begun-kill|alloc dk_begun-kill|refuse dk_begun_start rb_start_refused dk_begun_start|refuse dk_begun_header rb_start_refused dk_begun_header|record there: 0|refuse dk_begun_onto rb_skz --pool-exported --onto hB --yes|refuse dk_begun_rerun rb_skz --pool-exported --onto hP --yes|header dk_begun-end|alloc dk_begun-end|files dk_begun-end|refuse dk_begun_again rb_skz --pool-exported --onto hP --yes|
movedrebase.record"
is "the kill at removed: the kill, what it left, then 12 at once" \
    "$(kill_with removed | head -n 1)" \
    "refuse dk_removed_kill rb_skz --pool-exported --onto hP --yes --kill-at-rebase removed|header dk_removed-kill|alloc dk_removed-kill|refuse dk_removed_again rb_skz --pool-exported --onto hP --yes|"
is "the kill at token: no start with the record set aside" \
    "$(kill_with token | head -n 1 | grep -c dk_begun_header)" 0
# Every point in turn, each on C in the stop again; serve 20 after the
# slots' re-run where it ended 0.
kills_with() { # rerun-rc
    rm -rf "${T:?}/ks"; mkdir -p "$T/ks/c"; : > "$T/ks/calls"
    ( src; CDIR=$T/ks/c
      c() { echo "$*" >> "$T/ks/calls"; }
      rb_kill_ready() { c "ready $1 $2"; }
      rb_kill_at() { c "kill $1"; echo "$RC" > "$CDIR/dk_$1_rerun.rc"; }
      rb_after() { c "after $1 $2"; }
      RC=$1; rb_case_kills )
    tr '\n' '|' < "$T/ks/calls"
}
is "case D: each point on serves 11 to 17, serve 20 after the slots' re-run" "$(kills_with 0)" \
    "ready record 11|kill record|ready begun 12|kill begun|ready token 13|kill token|ready slots 14|kill slots|after dk 20|ready map 15|kill map|ready punch 16|kill punch|ready removed 17|kill removed|"
is "... no start where that re-run did not end 0" "$(kills_with 1 | grep -c after)" 0
ready_with() { # point
    rm -rf "${T:?}/kr"; mkdir -p "$T/kr/c"; : > "$T/kr/calls"
    ( src; CDIR=$T/kr/c; SERVE_LOG=$T/kr/serve.log
      c() { echo "$*" >> "$T/kr/calls"; }
      rb_move() { c "move $*"; }
      rb_serve() { c "serve $1 ${SERVE_ARGS[*]}"; }
      rb_read() { c "read $1"; echo 0 > "$CDIR/$1.rc"; }
      cache_stop() { c "stop $1"; }
      rb_detach() { c "detach $1"; }
      rb_header() { c "header $1"; }
      rb_alloc() { c "alloc $1"; }
      rb_nb() { c "nb $1 $2"; }
      rb_kill_ready "$1" 14 )
    tr '\n' '|' < "$T/kr/calls"
}
is "a point's stop: node B's commit, the serve, the whole read, the stop, the detach, what the kill starts from" \
    "$(ready_with map)" \
    "move dk_map 0|serve 14 --lease-ttl-s 300|read dk_map-warm|stop 14|detach 14|header dk_map-pre|alloc dk_map-pre|nb dk_map-approved-row.txt row|"
is "... before the start, node B's commit writes its own block" "$(ready_with slots | cut -d'|' -f1)" "move dk_slots 4096"
is "the slots read through the check" "$(sed -n 's/^slots_used //p; s/^present_blocks //p' "$T/h/c/header-x.tsv" | tr '\n' ' ')" "0 0 "

is "the check's figures are the course's" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_rebase_check as c; print(c.ALT_POOL, c.FOREIGN_TOKEN)' "$HERE")" \
    "$(sed -n 's/^RB_ALT_POOL=//p' "$SCRIPT") $(sed -n 's/^RB_FOREIGN_TOKEN=//p' "$SCRIPT")"

# The wiring.
is "cut-record.sh names them by name only, knows them with the uploads and sources the file after cstart's" \
    "$(grep -c '^CREBASE_NAMED="crebase crebasec"$' "$CUT") $(grep -c 'KNOWN="\$ALL .* \$CREBASE_NAMED[ \"]' "$CUT") $(grep -cE '^ALL=.*crebase' "$CUT") $(grep -n -e '^\. "\$HERE/cache-start-record.sh"$' -e '^\. "\$HERE/cache-rebase-record.sh"$' "$CUT" | cut -d: -f2 | tr '\n' ' ')" \
    '1 1 0 . "$HERE/cache-start-record.sh" . "$HERE/cache-rebase-record.sh" '
is "cache_check.py hands them to their check" \
    "$(grep -c "^REBASE_COURSES = ('crebase', 'crebasec')$" "$HERE/cache_check.py") $(grep -c '^        import cache_rebase_check$' "$HERE/cache_check.py")" "1 1"
is "the workflow runs the tests, says them by name only, not in its default list, installs xfsprogs" \
    "$(grep -c 'run: python3 tests/kernel/test_cache_rebase_check.py -v$' "$WF") $(grep -c 'run: bash tests/kernel/test_cache_rebase_record.sh$' "$WF") $(grep -c 'By name: [a-z -]*crebasec crebase [a-z -]*"$' "$WF") $(grep -E 'RECORDINGS:-' "$WF" | grep -c crebase) $(grep -c 'apt-get install .* xfsprogs ' "$WF")" \
    "1 1 1 0 1"

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
