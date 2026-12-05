#!/bin/bash
# Tests of the clone courses (clone-record.sh): clone_run and
# clone_start_down against a fake skyzfsd, the entry checks, the order
# of each course's steps, on which clone_check.py's premises rest, and
# the wiring into cut-record.sh. No kernel, no daemon.
# Run: bash tests/kernel/test_clone_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
# shellcheck source=tests/kernel/clone-record.sh
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/clone-record.sh
CUT=$HERE/cut-record.sh
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT

# The fake skyzfsd: `help` prints a clone usage (with --kill-at where
# FAKE_HOOK is 1), `clone` records its arguments, makes DIR with the file
# clone where FAKE_RC is 0 and ends FAKE_RC; `serve` acts FAKE_SERVE.
cat > "$T/skyzfsd" <<'EOF'
#!/bin/bash
case $1 in
    help)
        echo "usage:"
        case ${FAKE_HELP:-} in
            # A help with no clone command at all.
            noclone) ;;
            # One that names clone, but not in a block the rig reads.
            odd) echo "usage: skyzfsd clone --dir DIR" ;;
            *) echo "  skyzfsd clone --dir DIR --endpoint URL --bucket B --volume NAME --from SOURCE --snapshot T" ;;
        esac
        echo "  skyzfsd serve --dir DIR"
        echo ""
        # As skyzfsd lists them (cli.rs HOOKS_USAGE): serve's hooks
        # name --kill-at-upload, which is not clone's --kill-at.
        echo "test hooks of this build (feature test-hooks):"
        [ "${FAKE_HOOK:-0}" = 0 ] || echo "  skyzfsd clone  ... [--kill-at pin|superblock|record]"
        echo "  skyzfsd serve  ... [--hold-one-request SECONDS:read|write:OFFSET]"
        echo "                 [--kill-at-upload put:N|swap:N]"
        # A help that prints its usage and then fails (#225's review).
        exit "${FAKE_HELP_RC:-0}"
        ;;
    clone)
        shift
        printf '%s\n' "$*" >> "$FAKE_T/clone-calls"
        dir=""
        while [ $# -gt 0 ]; do [ "$1" != --dir ] || dir=$2; shift; done
        [ -z "${FAKE_ADD:-}" ] || { mkdir -p "$dir"; echo x > "$dir/$FAKE_ADD"; }
        [ -z "${FAKE_REWRITE:-}" ] || echo "$FAKE_REWRITE" > "$dir/clone"
        if [ "${FAKE_RC:-0}" = 0 ]; then mkdir -p "$dir"; echo "skyzfs-clone 1" > "$dir/clone"; echo "cloned $dir (made)"; fi
        [ "${FAKE_RC:-0}" = 0 ] || echo "not cloned" >&2
        exit "${FAKE_RC:-0}"
        ;;
    serve)
        case $FAKE_SERVE in
            rings) echo "skyzfsd: the start could not read 4 of the labels' 4 uberblock rings" >&2
                   echo "ready /dev/ublkb7"; exec sleep 1000 ;;
            rings-only) echo "skyzfsd: the start could not read 4 of the labels' 4 uberblock rings" >&2
                   exec sleep 1000 ;;
            late-rings) echo "ready /dev/ublkb7"; sleep 0.3
                   echo "skyzfsd: the start could not read 1 of the labels' 4 uberblock rings" >&2; exec sleep 1000 ;;
            ready) echo "ready /dev/ublkb7"; exec sleep 1000 ;;
            ended) echo "skyzfsd: no" >&2; exit 1 ;;
            none) exec sleep 1000 ;;
        esac
        ;;
    detach) exit 0 ;;
esac
EOF
chmod +x "$T/skyzfsd"

in_course() { # body -> runs it with clone-record.sh sourced and the fake
    (
        set -euo pipefail
        RECS=""; CLONE_NAMED=""; UPLOAD=1; S3_DOWN=""; S3_UP=""
        . "$SCRIPT"
        eval "$(sed -n '/^serve_end() {$/,/^}$/p' "$CUT")"
        RDIR=$T/r; CDIR=$T/r/k; WORK=$T/w; NAME=t; RUN=$T/run; SKYZFSD=$T/skyzfsd
        S3_ENDPOINT=http://s3; S3_BUCKET=b; CLONE_WAIT_S=2
        export FAKE_T=$T
        log() { :; }
        rig_error() { echo "rig_error $*"; exit 2; }
        sleep() { command sleep "$(awk -v s="$1" 'BEGIN { print (s > 0.3 ? 0.3 : s) }')"; }
        eval "$1"
    )
}
reset() { rm -rf "${T:?}/r" "$T/w" "$T/clone-calls"; mkdir -p "$T/r/k" "$T/w"; }

# clone_run.
reset
in_course 'clone_run a v1 "$WORK/d" --manifest-out "$CDIR/m"' > "$T/out" 2>&1
is "clone_run: ends 0, says what DIR holds, keeps the file clone" \
    "$(cat "$T/r/k/clone-a.rc")|$(tr '\n' ' ' < "$T/r/k/clone-a.dir")|$(cat "$T/r/k/record-a.txt")" "0|clone |skyzfs-clone 1"
is "clone_run: the arguments, ct of cut-NAME with the options given" \
    "$(cat "$T/clone-calls")" \
    "--dir $T/w/d --endpoint http://s3 --bucket b --volume v1 --from cut-t --snapshot ct --run-dir $T/run --manifest-out $T/r/k/m"
is "clone_run: the args file names the volume first" "$(head -n 1 "$T/r/k/clone-a.args")" v1
reset
FAKE_RC=1 in_course 'CLONE_SNAP=ct2 clone_run b v2 "$WORK/e"' > "$T/out" 2>&1
is "clone_run of another snapshot, refused: 1, the directory absent, no record, the error kept" \
    "$(cat "$T/r/k/clone-b.rc")|$(cat "$T/r/k/clone-b.dir")|$([ -e "$T/r/k/record-b.txt" ] && echo rec)|$(cat "$T/r/k/clone-b.err")|$(grep -o -- '--snapshot [a-z0-9]*' "$T/clone-calls")" \
    "1|absent||not cloned|--snapshot ct2"
is "clone_run refused does not end the course" "$(cat "$T/out")" ""

# clone_usage and the hook.
is "clone_usage: the clone block alone" \
    "$(in_course 'clone_usage' | tr '\n' '|')" \
    "  skyzfsd clone --dir DIR --endpoint URL --bucket B --volume NAME --from SOURCE --snapshot T|"
is "clone_usage: --kill-at seen where the daemon has it, in the hooks' list" \
    "$(FAKE_HOOK=1 in_course 'clone_usage' | grep -cE -- '--kill-at( |$)')" 1
is "clone_usage: serve's --kill-at-upload is not taken" \
    "$(in_course 'clone_usage' | grep -c -- 'kill-at')" 0
is "clone_usage: the hooks' clone line, and no other command's" \
    "$(FAKE_HOOK=1 in_course 'clone_usage' | tr '\n' '|')" \
    "  skyzfsd clone --dir DIR --endpoint URL --bucket B --volume NAME --from SOURCE --snapshot T|  skyzfsd clone  ... [--kill-at pin|superblock|record]|"

reset
is "clone_begin: no clone command -> 1, and clone-cmd.txt no" \
    "$( { FAKE_HELP=noclone in_course 'clone_begin && echo began || echo none'; cat "$T/r/k/clone-cmd.txt"; } | tr '\n' ' ')" "none no "
# A help that fails, or names a clone the rig cannot read, is the rig's
# error and never a course that waits (the next look at #219, S3).
reset
is "clone_begin: a help that fails is the rig's error, and no clone-cmd.txt" \
    "$(in_course 'SKYZFSD=false; clone_begin; echo began' | sed 's/ended 1.*/ended 1/')|$([ -e "$T/r/k/clone-cmd.txt" ] && echo file)" \
    "rig_error skyzfsd help ended 1|"
reset
is "clone_begin: a help that prints the clone block and fails is the rig's error, and no clone-cmd.txt" \
    "$(FAKE_HELP_RC=1 in_course 'clone_begin; echo began' | head -n 1 | sed 's/ended 1.*/ended 1/')|$([ -e "$T/r/k/clone-cmd.txt" ] && echo file)" \
    "rig_error skyzfsd help ended 1|"
is "clone_begin: help is asked once" \
    "$(sed -n '/^clone_begin() {$/,/^}$/p' "$SCRIPT" | grep -cE '"\$SKYZFSD" help|clone_usage')" 1
reset
is "clone_begin: a help with clone where the rig cannot read it is the rig's error" \
    "$(FAKE_HELP=odd in_course 'clone_begin; echo began' | cut -c1-60)|$([ -e "$T/r/k/clone-cmd.txt" ] && echo file)" \
    "rig_error skyzfsd's help names a clone command, but not in a|"
is "clone_begin: a clone command -> 0, clone-cmd.txt yes, hooks set" \
    "$( { in_course 'clone_begin && echo "$ON_DAEMON_WRONG $ON_RIG_ERROR"'; cat "$T/r/k/clone-cmd.txt"; } | tr '\n' ' ')" \
    "cache_verdict cache_judged yes "
# WAITING only for a daemon built from daemon_ref (the review of #219, D2).
reset
is "clone_begin: may-wait.txt yes only with CUT_CLONE_MAY_WAIT=1" \
    "$(in_course 'clone_begin' >/dev/null; cat "$T/r/k/may-wait.txt")|$(CUT_CLONE_MAY_WAIT=1 in_course 'clone_begin' >/dev/null; cat "$T/r/k/may-wait.txt")|$(CUT_CLONE_MAY_WAIT=yes in_course 'SKYZFSD=false; clone_begin' >/dev/null; cat "$T/r/k/may-wait.txt")" \
    "no|yes|no"

# clone_start_down, each way a start can go.
for scen in rings rings-only late-rings ready ended none; do
    reset
    FAKE_SERVE=$scen in_course 'VOL=$WORK/v; clone_start_down x; echo "dev=$DEV"; clone_stop_down x' > "$T/out" 2>&1
    case $scen in
        # The line before ready: the device may not be read yet.
        rings) want="rings|$(grep '^dev=' "$T/out")" ;;
        # The line and never ready (S6 of the review of #219).
        rings-only) want="rings|dev=" ;;
        late-rings) want="rings|dev=/dev/ublkb7" ;;
        ready) want="ready|dev=/dev/ublkb7" ;;
        ended) want="ended|dev=" ;;
        none) want="none|dev=" ;;
    esac
    is "clone_start_down, a serve that is $scen" "$(cat "$T/r/k/start-x.txt")|$(grep '^dev=' "$T/out")" "$want"
done
is "clone_start_down: the serve has the request log of its own" \
    "$(body_of clone_start_down | grep -c -- '--request-log "\$RDIR/requests-\$k.tsv"')" 1

# The entry checks.
entry() { (RECS=$1; CLONE_NAMED="clplain clkill clrefuse"; UPLOAD=$2; S3_DOWN=$3; S3_UP=$4; . "$SCRIPT") > /dev/null 2>&1; echo $?; }
is "a clone course without the uploads is refused (64)" "$(entry clkill 0 x y)" 64
is "clplain without CUT_S3_DOWN or CUT_S3_UP is refused (64)" "$(entry clplain 1 "" y)|$(entry clplain 1 x "")" "64|64"
is "clkill and clrefuse need no store hooks" "$(entry clkill 1 "" "")|$(entry clrefuse 1 "" "")" "0|0"

# The order of the steps.
is "the seed: pool, files, ct published, export, row, watcher stopped, ct's row and manifest, source id, stop, detach" \
    "$(order_of clone_seed '^    (create_pool|load|pflow|export_pool|end_row|watcher_stop|nodeb|cache_stop|timeout 60)')" \
    "create_pool load pflow load export_pool end_row watcher_stop nodeb nodeb cache_stop timeout "
is "the seed with refuse: ct2 and the empty ct0 published before the last round" \
    "$(body_of clone_seed | sed -n '/= refuse/,/^    fi/p' | grep -oE '(pflow|clone_publish_empty) "\$CLONE_T[0-9]"' | tr '\n' ' ')" \
    'pflow "$CLONE_T2" clone_publish_empty "$CLONE_T0" '
is "the seed's request log, instances and serve log moved apart" \
    "$(body_of clone_seed | grep -cE '^    mv "\$RDIR/(requests.tsv|instances.tsv|serve.log)" ')" 3
is "clplain: control and clone made, rig-first, freeze, the control's start and stop, the clone's start, thaw, import, read" \
    "$(order_of rec_clplain '^    (timeout 90|clone_run plain|nodeb copy-ref|freeze|clone_start_down|clone_stop_down|thaw|import_pool|clone_read_ct)')" \
    "timeout clone_run nodeb freeze clone_start_down clone_stop_down clone_start_down thaw import_pool clone_read_ct "
is "clplain: the control is a cache volume of the source's head" \
    "$(body_of rec_clplain | grep -c -- '--volume "cut-\$NAME" "\${CACHE_CREATE\[@\]}"')" 1
is "clplain: written over, clend, export, drain, row, facts, stop, served clone refused, serve 2, its base, source row" \
    "$(order_of rec_clplain '^    (dd|z 60 zfs snapshot|export_pool|drain|nodeb row|clone_facts end|cache_stop|clone_run served|serve_start|cache_volume|nbrow)')" \
    "dd z export_pool drain nodeb clone_facts cache_stop clone_run serve_start cache_volume nbrow "
is "clkill: made, removed, the same command into another directory, its facts, then the hook" \
    "$(order_of rec_clkill '^    (clone_run|rm -rf|clone_facts|if grep)')" \
    "rm clone_run rm clone_run clone_facts if "
is "clkill: each step killed, its facts, then the same command again, then its facts, then a third run" \
    "$(body_of rec_clkill | sed -n '/for s in \$CLONE_STEPS/,/done/p' | grep -oE '(clone_run "\$s(-kill|-again)?"|clone_facts "\$s(-kill)?"|--kill-at "\$s")' | tr '\n' ' ')" \
    'clone_run "$s-kill" --kill-at "$s" clone_facts "$s-kill" clone_run "$s" clone_facts "$s" clone_run "$s-again" '
# The third run (#225's review, S4): at record alone, and only after a
# re-run that ended 0.
is "clkill: the third run is at record, after a re-run that ended 0" \
    "$(body_of rec_clkill | grep -c '\[ "\$s" != record \] || \[ "\$(cat "\$CDIR/clone-\$s.rc")" != 0 \] || clone_run "\$s-again" "\$v" "\$d"$')" 1
is "clkill: the kill writes --manifest-out to a file of its own, the re-run to another" \
    "$(body_of rec_clkill | grep -oE -- '--manifest-out "\$CDIR/man-\$s(-kill)?\.out"' | tr '\n' ' ')" \
    '--manifest-out "$CDIR/man-$s-kill.out" --manifest-out "$CDIR/man-$s.out" '
# Nothing between the kill and the re-run touches the kill's directory:
# the re-run must find what the kill left (S6 of the review of #219).
is "clkill: no line between the kill and the re-run but node B's facts" \
    "$(body_of rec_clkill | sed -n '/clone_run "\$s-kill"/,/clone_run "\$s" /p' | sed '1d;$d' | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "clone_facts "
# The hook's test in rec_clkill takes clone's --kill-at, never serve's
# --kill-at-upload (S6 of the review of #219).
pat=$(body_of rec_clkill | sed -n "s/.*grep -qE -- '\([^']*\)'.*/\1/p")
is "clkill: the hook is --kill-at, not --kill-at-upload" \
    "$(printf '  skyzfsd clone  ... [--kill-at-upload put:N]\n' | grep -cE -- "$pat")|$(printf '  skyzfsd clone  ... [--kill-at pin|volume]\n' | grep -cE -- "$pat")" \
    "0|1"
# A clone the course needs and that failed is a verdict first, then the
# rig's error (the review of #219, D1): cache_judged then ends it 1.
# Each such verdict is followed at once by the rig's error (rec_clrefuse
# has two: manback failed, and manback left no file remote, #225's
# review S5; and one more, a file remote dother took away, N3).
for c in "rec_clplain clone_made 1" "rec_clkill again_found 1" "rec_clrefuse ctl_manifest_back 2" \
    "rec_clrefuse here_dother 1"; do
    read -r fn pin n <<< "$c"
    is "$fn: a failed clone is the verdict $pin before the rig's error" \
        "$(body_of "$fn" | awk -v p="cache_verdict $pin " 'index($0, p) { v++; getline; if ($0 ~ /^ *rig_error "/) r++ } END { print v "|" r }')" \
        "$n|$n"
done
# The same, run: every clone the fake is asked for fails, and each course
# ends as the rig's error with its verdict already in verdicts.tsv.
for c in "rec_clplain clone_made" "rec_clkill again_found" "rec_clrefuse ctl_manifest_back"; do
    read -r fn pin <<< "$c"
    reset
    FAKE_RC=1 in_course "
        eval \"\$(sed -n '/^cache_verdict() {\$/,/^}\$/p' \"\$HERE/cache-record.sh\")\"
        VDEV_MB=1; CACHE_CREATE=()
        clone_seed() { echo m > \"\$CDIR/manifest-ct.bucket\"; }
        nodeb() { :; }
        $fn; echo ended" > "$T/out" 2>&1
    is "$fn run with clones that fail: $pin, then the rig's error" \
        "$(cut -f1 "$T/r/k/verdicts.tsv" | tr '\n' ' ')|$(sed -n 's/^rig_error \(the [a-z ]*\),.*/\1/p' "$T/out")" \
        "$pin |$(body_of "$fn" | sed -n "/cache_verdict $pin/{n;s/.*rig_error \"\(the [a-z ]*\),.*/\1/p;}")"
done
is "the steps of --kill-at, in clone's order" "$( (RECS=""; UPLOAD=1; . "$SCRIPT"; echo "$CLONE_STEPS") )" \
    "pin superblock clone-base commit head manifest record volume"
is "clrefuse: each spoiled manifest put before its clone, the good one put back before manback" \
    "$(order_of rec_clrefuse '^    (nodeb put-manifest|clone_run (manlen|manhash|manback))')" \
    "nodeb clone_run nodeb clone_run nodeb clone_run "
# The refusals before placing (M3.2f): manback judged first, since
# dother is refused into its directory; the 128K pool made before the
# write unit's refusal and destroyed before the same command into a good
# directory (#219's review, N9 and S1).
# dremote and dnoplace (#221) after dother: both need manback's
# directory as it was made.
is "clrefuse: manback judged, then dother, dremote, the record of dnoplace, dnoplace, dcreate, dstray, the pool, wunit, the pool destroyed, wunitok" \
    "$(order_of rec_clrefuse '^    (    )?(clone_run (manback|dremotectl)|if \[ "\$\(cat "\$CDIR/clone-manback.rc"\)"|clone_refused_here|S3_ENDPOINT=\$ep clone_run dremote |clone_noplace_record|clone_wunit_pool|z 120 zpool destroy|clone_run wunitok)' | sed 's/if /judged /')" \
    "clone_run judged clone_refused_here S3_ENDPOINT=\$ep clone_run clone_noplace_record clone_refused_here clone_refused_here clone_refused_here clone_wunit_pool clone_refused_here z clone_run "
is "clrefuse: the refusals' labels, in order" \
    "$(body_of rec_clrefuse | grep -oE 'clone_refused_here [a-z]+' | sed 's/.* //' | tr '\n' ' ')" \
    "dother dnoplace dcreate dstray wunit "
is "clrefuse: dother into manback's directory, wunit and wunitok under one volume name" \
    "$(body_of rec_clrefuse | grep -cE 'clone_refused_here dother "clr-do-\$NAME" "\$WORK/k-r-mb"$|clone_refused_here wunit "clr-wu-\$NAME"|clone_run wunitok "clr-wu-\$NAME"')" 3
is "clrefuse: dremote asks manback's clone in manback's directory under another endpoint name, with --manifest-out, node B's facts before and after, then the control" \
    "$(body_of rec_clrefuse | grep -E 'clone_facts dremote|clone_run dremote|remote-dremote|record-dremote|man-dremote' | sed -E 's/^ +//; s/ \|\|.*//; s/ 2>.*//')" \
    "cp \"\$WORK/k-r-mb/remote\" \"\$CDIR/remote-dremote.before\"
rm -f \"\$CDIR/record-dremote.before\" \"\$CDIR/man-dremote.out\" \"\$CDIR/man-dremotectl.out\" \\
[ ! -f \"\$WORK/k-r-mb/clone\" ]
clone_facts dremote-0 \"clr-mb-\$NAME\"
S3_ENDPOINT=\$ep clone_run dremote \"clr-mb-\$NAME\" \"\$WORK/k-r-mb\" --manifest-out \"\$CDIR/man-dremote.out\"
cp \"\$WORK/k-r-mb/remote\" \"\$CDIR/remote-dremote.after\"
clone_facts dremote \"clr-mb-\$NAME\"
clone_run dremotectl \"clr-mb-\$NAME\" \"\$WORK/k-r-mb\" --manifest-out \"\$CDIR/man-dremotectl.out\""
is "clrefuse: dremote keeps manback's record before its run" \
    "$(body_of rec_clrefuse | grep -c 'cp "\$WORK/k-r-mb/clone" "\$CDIR/record-dremote.before"$')" 1
# The endpoint (#225's review, S1; Astra on a2bea50): the same store
# under another name. 127.0.0.1 as localhost and back; any other host as
# its first IPv4 address (getent faked); nothing where there is none.
other_ep() { # endpoint [getent's output] -> clone_other_endpoint's
    in_course "
    # shellcheck disable=SC2329
    getent() { [ \"\$1 \$2\" = 'ahostsv4 minio' ] || [ \"\$1 \$2\" = 'ahostsv4 10.1.2.3' ] || return 2; printf '%s' '$2'; }
    clone_other_endpoint '$1'; echo ."
}
is "clone_other_endpoint: 127.0.0.1 as localhost, the port and path kept" \
    "$(other_ep http://127.0.0.1:9000/p | tr '\n' ' ')" "http://localhost:9000/p . "
is "clone_other_endpoint: localhost as 127.0.0.1" "$(other_ep https://localhost:9000 | tr '\n' ' ')" \
    "https://127.0.0.1:9000 . "
is "clone_other_endpoint: another host as its first IPv4 address" \
    "$(other_ep http://minio:9000 '10.1.2.3       STREAM minio
10.1.2.3       DGRAM
10.9.9.9       STREAM
' | tr '\n' ' ')" "http://10.1.2.3:9000 . "
is "clone_other_endpoint: a host with no address: nothing" "$(other_ep http://minio:9000 '' | tr '\n' ' ')" ". "
is "clone_other_endpoint: a host that does not resolve: nothing" "$(other_ep http://nowhere:9000 | tr '\n' ' ')" ". "
is "clone_other_endpoint: an address that is its own: nothing" \
    "$(other_ep http://10.1.2.3:9000 '10.1.2.3 STREAM 10.1.2.3' | tr '\n' ' ')" ". "
is "clone_other_endpoint: no scheme: nothing, though the host has an address" \
    "$(other_ep minio:9000 '10.1.2.3 STREAM minio' | tr '\n' ' ')" ". "
# The pair's block, run: the endpoint asked under its other name, the
# control under the course's own, each with --manifest-out of its own.
dremote_block() { body_of rec_clrefuse | sed -n '/^    ep=\$(clone_other_endpoint/,/^    fi$/p'; }
is "clrefuse: the pair's block is found" "$(dremote_block | sed -n '1p;$p' | tr '\n' '|')" \
    '    ep=$(clone_other_endpoint "$S3_ENDPOINT")|    fi|'
reset
rm -f "$T/nodeb-calls"
mkdir -p "$T/w/k-r-mb"
printf 'skyzfs-remote 1\n' > "$T/w/k-r-mb/remote"
in_course "
    # shellcheck disable=SC2329
    clone_facts() { :; }
    # shellcheck disable=SC2329
    nodeb() { echo \"\$S3_ENDPOINT \$*\" >> \"\$FAKE_T/nodeb-calls\"; [ -e \"\$FAKE_T/clone-calls\" ] && echo late >> \"\$FAKE_T/nodeb-calls\"; printf 'volume\\tV\\n'; }
    S3_ENDPOINT=http://127.0.0.1:9000
    $(dremote_block)" > "$T/out" 2>&1
# The other name must reach the same bucket (#225's review, N2; Astra on
# 5a8295c): node B's clone-of through it, before the pair, kept with its
# status for the check.
is "clrefuse: node B's clone-of of manback's clone through the other name, before the pair, kept with its status" \
    "$(cat "$T/nodeb-calls")|$(cat "$T/r/k/of-dremote-ep.txt")|$(cat "$T/r/k/of-dremote-ep.rc")" \
    "http://localhost:9000 clone-of --volume clr-mb-t|volume	V|0"
is "clrefuse: dremote asks the course's endpoint as localhost, and the control the course's own" \
    "$(grep -oE -- '--endpoint [^ ]+|--manifest-out [^ ]+' "$T/clone-calls" | sed "s|$T/r/k/||" | tr '\n' ' ')" \
    "--endpoint http://localhost:9000 --manifest-out man-dremote.out --endpoint http://127.0.0.1:9000 --manifest-out man-dremotectl.out "
is "clrefuse: with another name, no dremote.skipped" "$([ -e "$T/r/k/dremote.skipped" ] && echo there)" ""
# A clone-of through the other name that fails: its status is kept, and
# the pair still runs (the check reads both lines as the rig's error).
reset
mkdir -p "$T/w/k-r-mb"
printf 'skyzfs-remote 1\n' > "$T/w/k-r-mb/remote"
in_course "
    # shellcheck disable=SC2329
    clone_facts() { :; }
    # shellcheck disable=SC2329
    nodeb() { echo refused; return 3; }
    S3_ENDPOINT=http://127.0.0.1:9000
    $(dremote_block)
    echo went on" > "$T/out" 2>&1
is "clrefuse: a clone-of through the other name that fails: its status kept, the pair run, the course goes on" \
    "$(cat "$T/r/k/of-dremote-ep.rc")|$(cat "$T/r/k/of-dremote-ep.txt")|$(grep -c -- '--manifest-out' "$T/clone-calls")|$(tail -n 1 "$T/out")" \
    "3|refused|2|went on"
# With no other name: neither runs, dremote.skipped says why, the course
# goes on, and a dremote.skipped of an earlier run is taken away first.
reset
mkdir -p "$T/w/k-r-mb"
printf 'skyzfs-remote 1\n' > "$T/w/k-r-mb/remote"
in_course "
    # shellcheck disable=SC2329
    clone_facts() { echo facts; }
    # shellcheck disable=SC2329
    getent() { return 2; }
    S3_ENDPOINT=http://minio:9000
    $(dremote_block)
    echo went on" > "$T/out" 2>&1
is "clrefuse: no other name: neither runs, dremote.skipped says why, and the course goes on" \
    "$([ -e "$T/clone-calls" ] && echo ran)|$(cat "$T/r/k/dremote.skipped")|$(tr '\n' ' ' < "$T/out")" \
    "|no other name for the course's endpoint http://minio:9000|went on "
reset
mkdir -p "$T/w/k-r-mb"
printf 'skyzfs-remote 1\n' > "$T/w/k-r-mb/remote"
echo old > "$T/r/k/dremote.skipped"
in_course "
    # shellcheck disable=SC2329
    clone_facts() { :; }
    S3_ENDPOINT=http://localhost:9000
    $(dremote_block)" > "$T/out" 2>&1
is "clrefuse: an earlier dremote.skipped is taken away" "$([ -e "$T/r/k/dremote.skipped" ] && echo there)" ""
# manback's file remote is looked for before dother, and laid on manback;
# one missing at the pair's block was taken away by dother, and is
# dother's verdict (#225's review, N3).
is "clrefuse: the remote check, manback's before dother, dother's before the pair's block" \
    "$(order_of rec_clrefuse '^    (if \[ ! -f "\$WORK/k-r-mb/remote" \]|clone_refused_here dother|ep=\$\(clone_other_endpoint)' | tr '\n' ' ')" \
    "if clone_refused_here if ep=\$(clone_other_endpoint "
is "clrefuse: a remote missing before dother is manback's, after it dother's" \
    "$(body_of rec_clrefuse | grep -oE 'cache_verdict (ctl_manifest_back|here_dother) "[^"]*remote[^"]*"' | sed -E 's/cache_verdict ([a-z_]+) .*/\1/' | tr '\n' ' ')" \
    "ctl_manifest_back here_dother "
is "clrefuse: dnoplace's record is manback's, in a directory of its own, under dnoplace's name" \
    "$(body_of rec_clrefuse | grep -cE 'clone_noplace_record "clr-np-\$NAME" "\$WORK/k-r-mb/clone" "\$WORK/k-r-np"$|clone_refused_here dnoplace "clr-np-\$NAME" "\$WORK/k-r-np"$')" 2
# clone_noplace_record, run: the name and its id replaced, the rest kept;
# no id from node B is the rig's error.
reset
printf 'skyzfs-clone 1\nvolume clr-mb-x\nvolume-id 01ARZ3NDEKTSV4RRFFQ69G5FAV\nsource cut-x\nsnapshot ct\n' > "$T/rec"
in_course "
    nodeb() { [ \"\$1 \$2 \$3\" = 'clone-of --volume clr-np-x' ] && printf 'volume\t01BX5ZZKBKACTAV9WEVGEMMVRZ\nsuperblock\tnone\n'; }
    clone_noplace_record clr-np-x \"$T/rec\" \"$T/np\"; echo ended" > "$T/out" 2>&1
is "clone_noplace_record: the record with the name and node B's id of it" "$(cat "$T/np/clone" 2>&1)" \
    "$(printf 'skyzfs-clone 1\nvolume clr-np-x\nvolume-id 01BX5ZZKBKACTAV9WEVGEMMVRZ\nsource cut-x\nsnapshot ct')"
in_course "
    nodeb() { printf 'volume\tnot-an-id\n'; }
    clone_noplace_record clr-np-x \"$T/rec\" \"$T/np\"; echo ended" > "$T/out" 2>&1
is "clone_noplace_record: no id from node B is the rig's error" "$(grep -c 'rig_error node B gave no volume id of clr-np-x' "$T/out")|$(grep -c ended "$T/out")" "1|0"
# A node B that fails reaches the same message, not set -e (#225's review, S5).
in_course "
    nodeb() { echo 'no such volume' >&2; return 1; }
    clone_noplace_record clr-np-x \"$T/rec\" \"$T/np\"; echo ended" > "$T/out" 2>&1
is "clone_noplace_record: a node B that fails is the rig's error with its message" \
    "$(grep -c 'rig_error node B gave no volume id of clr-np-x: *no such volume' "$T/out")|$(grep -c ended "$T/out")" "1|0"

# clone_refused_here, run (#225's review, S3, R6 and R7): the listing is
# taken before the run, node B's facts after it, and a record the
# directory held is kept before and copied after.
reset
mkdir -p "$T/w/h"; echo rec1 > "$T/w/h/clone"
FAKE_RC=1 FAKE_ADD=new FAKE_REWRITE=rec2 in_course '
    nodeb() { [ "$1" != log ] || { echo "commit	none"; return 0; }; echo "$1 $*"; }
    clone_refused_here dx vx "$WORK/h"' > "$T/out" 2>&1
is "clone_refused_here: the listing before, without what the run added; the one after, with it" \
    "$(tr '\n' ' ' < "$T/r/k/clone-dx.before")|$(tr '\n' ' ' < "$T/r/k/clone-dx.dir")" "clone |clone new "
is "clone_refused_here: the record before the run, and the one it left" \
    "$(cat "$T/r/k/record-dx.before")|$(cat "$T/r/k/record-dx.txt")" "rec1|rec2"
is "clone_refused_here: node B's facts after the run" \
    "$(cut -d' ' -f1 "$T/r/k/of-dx.txt")|$(cat "$T/r/k/log-dx.rc")|$(cut -d' ' -f1 "$T/r/k/pins-dx.txt")" "clone-of|0|pins"
reset
FAKE_RC=1 in_course '
    nodeb() { [ "$1" != log ] || { echo "commit	none"; return 0; }; echo "$1"; }
    echo stale > "$CDIR/record-dy.before"
    clone_refused_here dy vy "$WORK/none"' > "$T/out" 2>&1
is "clone_refused_here: no directory, no record: absent, and no record kept from before" \
    "$(cat "$T/r/k/clone-dy.before")|$([ -e "$T/r/k/record-dy.before" ] && echo stale)" "absent|"
# clone_wunit_pool marks the pool up, so a course that ends with it
# destroys it (R9).
reset
is "clone_wunit_pool: WUNIT_UP set once the pool is made" \
    "$(in_course 'z() { :; }; stat() { echo 131072; }; clone_wunit_pool; echo "up=$WUNIT_UP"; cat "$CDIR/wunit-bsize.txt"' | tr '\n' ' ')" \
    "up=1 131072 "
is "the recorder destroys the 128K pool if a course ends with it" \
    "$(grep -c 'WUNIT_UP:-}" \] || lim 60 zpool destroy -f "\$WUNIT_POOL"' "$CUT")" 1
is "clrefuse: the empty ct0 refused as clr-e0, made as clr-e with --without-manifest" \
    "$(body_of rec_clrefuse | grep -cE 'clone_run empty "clr-e0-\$NAME"|clone_run emptyok "clr-e-\$NAME" .* --without-manifest')" 2
is "clrefuse: othersnap asks ct2 under the name of ct's clone made first" \
    "$(body_of rec_clrefuse | grep -cE 'clone_run first "clr-a-\$NAME"|CLONE_SNAP=\$CLONE_T2 clone_run othersnap "clr-a-\$NAME"')" 2

# The wiring.
is "cut-record.sh names the clone courses" "$(sed -n 's/^CLONE_NAMED="\(.*\)"$/\1/p' "$CUT")" "clplain clkill clrefuse"
is "cut-record.sh knows them with the uploads" "$(grep -c '^\[ "\$UPLOAD" != 1 \] || .*KNOWN=.* \$CLONE_NAMED\( \$[A-Z_]*\)*"; }$' "$CUT")" 1
is "cut-record.sh sources clone-record.sh after cache-record.sh" \
    "$(grep -nE '^\. "\$HERE/(cache|clone)-record.sh"$' "$CUT" | cut -d: -f2 | tr '\n' ' ')" \
    '. "$HERE/cache-record.sh" . "$HERE/clone-record.sh" '
is "clone_check.py and cache_check.py name the same courses" \
    "$(python3 -I -c "import sys; sys.path.insert(0, '$HERE'); import cache_check, clone_check; print(cache_check.CLONE_COURSES == clone_check.COURSES == tuple('$(sed -n 's/^CLONE_NAMED="\(.*\)"$/\1/p' "$CUT")'.split()))")" True

# A course's CDIR is set by clone_begin: no line of a course reads it
# before (run 47180755813: clrefuse read /manifest-ct.bucket).
for f in rec_clplain rec_clkill rec_clrefuse; do
    printf '%s=%s ' "$f" "$(body_of "$f" | sed -n '2,/clone_begin/p' | grep -c 'CDIR')"
done > "$T/cdir-early"
is "no course reads CDIR before clone_begin sets it" "$(cat "$T/cdir-early")" "rec_clplain=0 rec_clkill=0 rec_clrefuse=0 "

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
