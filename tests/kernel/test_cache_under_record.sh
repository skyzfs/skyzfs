#!/bin/bash
# Tests of the course cunder (cache-under-record.sh): its runs of create
# and clone against a fake skyzfsd and a fake bucket, judged by the check
# (cache_under_check.py) as the rig would; a fake that accepts a bound
# under the floor, one that writes to the bucket as it refuses, one with
# no --bound at all, and a start that ends after the raise, each caught;
# the order of the course's steps, on which the check's premises rest;
# and the wiring into cut-record.sh and cache_check.py. No kernel, no
# daemon.
# Run: bash tests/kernel/test_cache_under_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-under-record.sh
CUT=$HERE/cut-record.sh
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

SIZE=$((512 << 20))
D=$((16 << 20))
F=$((48 << 20))
C=$((256 << 20))
S=$(((3 << 20) + 12345))
M=$((F + C + S + (1 << 20)))

# A fake skyzfsd: create and clone refuse a bound under M with the note's
# words and exit 2, and make DIR (and an entry in the fake bucket) at M
# or more. FAKE=accepts makes under M too; FAKE=spills refuses but puts
# an object in the bucket first; FAKE=nobound knows no --bound (a usage
# error, exit 2). serve says ready on a fake device unless FAKE_SERVE=end.
cat > "$T/skyzfsd" <<'EOF'
#!/bin/bash
cmd=$1; shift
bound=""; dir=""; vol=""
while [ $# -gt 0 ]; do
    case $1 in
    --bound) [ "$FAKE" != nobound ] || { echo "skyzfsd $cmd: unknown option --bound" >&2; exit 2; }; bound=$2; shift ;;
    --dir) dir=$2; shift ;;
    --volume) vol=$2; shift ;;
    esac
    shift
done
case $cmd in
create|clone)
    if [ "$bound" -lt "$FAKE_M" ] && [ "$FAKE" != accepts ]; then
        [ "$FAKE" != spills ] || echo "b/$vol/spilled-$bound/xl.meta" >> "$FAKE_BUCKET"
        printf '%s\n' "skyzfsd $cmd: --bound $bound is under the least this node allows, $FAKE_M bytes:" \
            "the floor $FAKE_F (3 x zfs_dirty_data_max $FAKE_D, in 4 MiB regions), the copies' bound $FAKE_C," \
            "the state $FAKE_S and the labels 1048576. Give --bound $FAKE_M or more, or lower" \
            "zfs_dirty_data_max on this node. Nothing was made." >&2
        exit 2
    fi
    mkdir -p "$dir"; echo x > "$dir/volume"
    echo "b/$vol-$cmd-$bound/xl.meta" >> "$FAKE_BUCKET"
    echo "${cmd}d $vol" ;;
serve)
    [ "$FAKE_SERVE" != end ] || { echo "skyzfsd serve: refused" >&2; exit 4; }
    echo "serving device 7 (taken over)" >&2
    echo "ready $FAKE_DEV"
    exec sleep 1000 ;;
status) printf 'cut_state x\ncache_under_floor %s\n' "$FAKE_UNDER" ;;
esac
EOF
chmod +x "$T/skyzfsd"
export FAKE_M=$M FAKE_F=$F FAKE_D=$D FAKE_C=$C FAKE_S=$S FAKE_BUCKET=$T/bucket FAKE_DEV=$T/dev FAKE_UNDER=1

# FAKE [FAKE_SERVE]: the runs of UNDER_CASES against the fake into
# $T/r/u, then the check's lines for them (KEY VERDICT, one a line, in
# $T/r/lines) and its starts (start-K.txt).
run_course() {
    rm -rf "${T:?}/r" "$T/w"; mkdir -p "$T/r/u" "$T/w"
    : > "$T/bucket"
    (
        set -euo pipefail
        RECS=""; UPLOAD=1
        # shellcheck source=tests/lib/lim.sh
        . "$HERE/../lib/lim.sh"
        # shellcheck source=tests/kernel/cache-under-record.sh
        . "$SCRIPT"
        eval "$(sed -n '/^serve_end() {$/,/^}$/p' "$CUT")"
        export FAKE=$1 FAKE_SERVE=${2:-}
        RDIR=$T/r; CDIR=$T/r/u; WORK=$T/w; VOL=$T/w/vol; RUN=$T/w/run; NAME=cunder
        SKYZFSD=$T/skyzfsd; VDEV_MB=512; CLONE_T=ct; S3_ENDPOINT=e; S3_BUCKET=b
        CACHE_CREATE=(--cache-of-head); S3_LIST="cat $T/bucket"; UNDER_READY_S=2
        log() { :; }
        rig_error() { echo "rig_error: $*" >> "$T/r/rig-error.txt"; exit 2; }
        nodeb() { printf 'pin\tnone\n'; }
        : > "$T/dev"
        echo "$SIZE" > "$CDIR/size.txt"
        echo "$D" > "$CDIR/dirty-low.txt"
        under_runs
        # A block device is what serve's ready names; a file stands in.
        under_serve_test() {
            sed -e 's/\[ -b "\$DEV" \]/[ -e "$DEV" ]/' -e 's|\\/dev\\/ublkb\[0-9\]\*|[^ ]*|' <<< "$(declare -f under_serve)"
        }
        eval "$(under_serve_test)"
        if [ "$(cat "$CDIR/run-crat.rc" 2>/dev/null)" = 0 ]; then
            under_serve 2 || true
            [ -z "$SERVE_PID" ] || { kill "$SERVE_PID"; wait "$SERVE_PID" 2>/dev/null || true; }
        fi
    ) > "$T/r/out" 2>&1
    echo $? > "$T/r/rc"
    python3 -I - "$HERE" "$T/r/u" "$SIZE" "$D" > "$T/r/lines" 2>&1 <<'EOF'
import sys
sys.path.insert(0, sys.argv[1])
import cache_under_check as uc
runs = {label: uc.run_facts(sys.argv[2], label) for label in uc.CASES}
for key, verdict, _ in uc.judge_runs(runs, int(sys.argv[3]), int(sys.argv[4])):
    print(key, verdict)
EOF
}
verdict() { awk -v k="$1" '$1 == k { print $2 }' "$T/r/lines"; }
not_ok() { awk '$2 != "ok" { printf "%s=%s ", $1, $2 }' "$T/r/lines"; }

run_course good
is "a daemon as the note says: the course ends 0" "$(cat "$T/r/rc")" 0
is "a daemon as the note says: every line of the runs ok" "$(not_ok)" ""
is "the runs: probes at 4096, M - 1 refused, M made, for each command" \
    "$(for c in crprobe clprobe clunder clat crunder crat; do sed -n 2p "$T/r/u/run-$c.args"; done | tr '\n' ' ')" \
    "4096 4096 $((M - 1)) $M $((M - 1)) $M "
is "the create at the least is the volume served, the others' directories removed" \
    "$(sed -n 3p "$T/r/u/run-crat.args")|$(find "$T/w" -maxdepth 1 -name 'u-*' | wc -l)" "$T/w/vol|0"
is "the clones are named apart" "$(grep -o 'clu-cl[a-z]*-cunder' "$T/bucket" | sort -u | tr '\n' ' ')" \
    "clu-clat-cunder "
is "serve 2 came ready and its status has the key" \
    "$(cat "$T/r/u/start-2.txt")|$(grep -c '^cache_under_floor 1$' "$T/r/u/status-2.txt")" "ready|1"

run_course accepts
is "a daemon that accepts a bound under the floor: each refusal FAILED" \
    "$(verdict refused_crprobe) $(verdict refused_clprobe)" "FAILED FAILED"
is "... and what it made is caught as left behind" \
    "$(verdict nothing_made_crprobe) $(verdict nothing_made_clprobe)" "FAILED FAILED"
is "... and with no words the runs at the least are not made" \
    "$(cat "$T/r/u/run-crunder.skipped" "$T/r/u/run-crat.skipped" | wc -l)|$(verdict made_crat)" "2|INFO"

run_course spills
is "a refusal that writes to the bucket first: nothing_made FAILED, the words ok" \
    "$(verdict nothing_made_crunder) $(verdict refused_crunder) $(verdict least_crunder)" "FAILED ok ok"

run_course nobound
is "a daemon with no --bound: its usage error, exit 2 with nothing made, is not taken for the refusal" \
    "$(verdict refused_crprobe) $(verdict refused_clprobe) $(verdict nothing_made_crprobe)" "FAILED FAILED ok"

run_course good end
is "a start refused after the raise: start-2 says how it ended" "$(cat "$T/r/u/start-2.txt")" "ended 4"

# The bucket with no CUT_S3_LIST: 127, which the check reads as the rig's.
(
    RECS=""; UPLOAD=1
    # shellcheck source=tests/kernel/cache-under-record.sh
    . "$SCRIPT"
    CDIR=$T; S3_LIST=""
    under_bucket nolist.txt
)
is "no CUT_S3_LIST: the listing's status 127" "$(cat "$T/nolist.txt.rc")" 127

# The course's order.
is "the course: the seed, the value lowered and read back, the runs, then a serve of its own" \
    "$(order_of rec_cunder '^    (under_dirty dirty-(0|low)|clone_seed|zfs_tune|under_runs|DAEMON_GONE=1)')" \
    "under_dirty clone_seed zfs_tune under_dirty under_runs DAEMON_GONE=1 "
is "the raise between serve 1's stop and serve 2's start, read back before it" \
    "$(order_of rec_cunder '^    (if ! under_serve 1|cache_stop 1|zfs_untune|under_dirty dirty-raised|under_serve 2)')" \
    "if cache_stop zfs_untune under_dirty under_serve "
is "after serve 2: the pool, the work, the status, zpool status, export, drain" \
    "$(order_of rec_cunder '^    (import_pool|under_work|timeout 30|lim 60 zpool status|export_pool|drain)')" \
    "import_pool under_work timeout lim export_pool drain "
is "the work writes UNDER_WRITE_FACTOR times the bound served" \
    "$(body_of rec_cunder | grep -c 'under_work \$((least \* UNDER_WRITE_FACTOR))')" 1
is "a writer past its limit is a verdict, and the course ends there" \
    "$(body_of under_work | grep -c 'cache_verdict workload')" 1
is "every run keeps the directory, the bucket and the pins on both sides" \
    "$(order_of under_run '^    (under_ls|under_bucket|under_pins|case|echo)')" \
    "under_ls under_bucket under_pins case echo under_ls under_bucket under_pins "

# Wiring.
is "cut-record.sh knows cunder by name, with the uploads" \
    "$(grep -c '^UNDER_NAMED="cunder"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$UNDER_NAMED[ \"]' "$CUT")" 11
is "cut-record.sh sources the course" "$(grep -c '^\. "\$HERE/cache-under-record.sh"$' "$CUT")" 1
is "cache_check.py hands cunder to its check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c; print(c.UNDER_COURSES)' "$HERE")" \
    "('cunder',)"
# shellcheck source=tests/kernel/cache-under-record.sh
cases=$( (RECS=""; UPLOAD=1; . "$SCRIPT"; echo "$UNDER_CASES") )
is "the course's runs are the check's table, in its order" "$cases" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_under_check as u; print(" ".join(f"{k}:{c}:{r}" for k, (c, r, _) in u.CASES.items()))' "$HERE")"
is "the rig's workflow lists the bucket for the course" \
    "$(grep -c 'CUT_S3_LIST=' "$HERE/../../.github/workflows/skyzfs-cache-rig.yml")" 1

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
