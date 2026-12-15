#!/bin/bash
# Tests of the course cbar (cache-bar-record.sh): what it needs, the
# plant and the agent's `zpool` asked of their helps (a course that
# waits runs nothing), the writer until a write is held (and one never
# held), the person's scrub through the agent and its record, the
# rescue, the wait for the hold's end, the told and the untold scrub,
# the wait for the expiry, the order of the course's steps on which the
# check's windows rest, the words and figures shared with the check, and
# the wiring into cut-record.sh, cache_check.py and the workflow. No
# kernel, no daemon.
# Run: bash tests/kernel/test_cache_bar_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2317,SC2329
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/cache-bar-record.sh
EVICT=$HERE/cache-evict-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-cache-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed 's/^ *//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }
py() { python3 -I -c "import sys; sys.path.insert(0, sys.argv[1]); import cache_bar_check as b; print($1)" "$HERE"; }

T=$(mktemp -d)
trap 'rm -rf "${T:?}"' EXIT
printf '#!/bin/sh\necho "skyzfs-agent zpool   --volume VOL --run RUN --pool POOL -- COMMAND ARG..."\n' > "$T/agent"
chmod +x "$T/agent"

# The script sourced as cut-record.sh would, after cache-evict-record.sh.
src() {
    RECS=""; UPLOAD=1; EVICT_NAMED="cevict cevictne"; BAR_NAMED="cbar"; AGENT=$T/agent
    UNDER_OPT=--bound; UNDER_PARAM=zfs_dirty_data_max
    # shellcheck source=tests/kernel/cache-evict-record.sh
    . "$EVICT"
    # shellcheck source=tests/kernel/cache-bar-record.sh
    . "$SCRIPT"
}

# What it needs.
need() { # RECS UPLOAD AGENT -> the exit and the first line
    ( RECS=$1; UPLOAD=$2; EVICT_NAMED=""; BAR_NAMED="cbar"; AGENT=$3
      # shellcheck source=tests/kernel/cache-bar-record.sh
      . "$SCRIPT"; echo "sourced" ) 2>&1 | head -n 1
}
is "cbar needs the uploads" "$(need cbar 0 "$T/agent")" "cbar needs CUT_UPLOAD=1"
is "cbar needs the agent" "$(need cbar 1 "$T/none")" "cbar needs CUT_AGENT, the agent's binary (bins/skyzfs-agent)"
is "... and with both it is sourced" "$(need cbar 1 "$T/agent")" sourced
is "... a run without cbar needs neither" "$(need "cput" 0 "")" sourced

is "a key of a status, its first value" "$( (src; printf 'cache_scrub 1\ncache_scrub 0\ncache_scrubx 7\n' | bar_key cache_scrub) )" 1
is "... nothing where it has none" "$( (src; printf 'cache_passed 1\n' | bar_key cache_scrub) )" ""

# The agent's `zpool` asked of its help.
agent_with() { # HELP-TEXT -> known, unknown or rig_error
    (
        src
        CDIR=$T/a; mkdir -p "$CDIR"
        printf '#!/bin/sh\nprintf "%%s\\n" "%s"\nexit 2\n' "$1" > "$T/help-agent"; chmod +x "$T/help-agent"
        AGENT=$T/help-agent
        rig_error() { echo rig_error; exit 0; }
        if bar_agent_known; then echo known; else echo unknown; fi
    )
}
is "an agent whose help offers zpool" "$(agent_with 'skyzfs-agent zpool   --volume VOL --run RUN')" known
is "... one from before step 6" "$(agent_with 'skyzfs-agent run     --volume VOL')" unknown
is "... a help with no usage is the rig's" "$(agent_with 'no such program')" rig_error

# A course that waits: the plant or the agent's zpool not offered.
wait_with() { # PLANT-KNOWN(0|1) AGENT-KNOWN(0|1)
    rm -rf "${T:?}/c"; mkdir -p "$T/c"
    (
        src
        RDIR=$T/c; VDEV_MB=512; POOL=p
        log() { :; }
        eval "evict_plant_known() { return $((1 - $1)); }"
        eval "bar_agent_known() { return $((1 - $2)); }"
        cache_seed() { echo cache_seed >> "$T/c/calls"; }
        evict_volume() { echo evict_volume >> "$T/c/calls"; }
        bar_course
    )
    printf '%s|%s' "$(cat "$T/c/s/hooks.txt")" "$([ -e "$T/c/calls" ] && echo ran || echo nothing)"
}
is "no plant: hooks.txt says so and nothing runs" "$(wait_with 0 1)" "missing --plant no-evict|nothing"
is "no zpool in the agent: hooks.txt says so and nothing runs" "$(wait_with 1 0)" "missing skyzfs-agent zpool|nothing"

# The writer until a write is held: a fake status whose cache_writes_held
# is above 0 from its HELD_AT-th read (never with 0); cp and zpool stubbed.
hold_with() { # HELD_AT FILES_MAX
    rm -rf "${T:?}/h"; mkdir -p "$T/h/s" "$T/h/mnt"
    cat > "$T/h/skyzfsd" <<EOF
#!/bin/bash
echo x >> "$T/h/reads"; n=\$(wc -l < "$T/h/reads")
echo "state serving"
if [ $1 != 0 ] && [ "\$n" -ge $1 ]; then echo "cache_writes_held 2"; else echo "cache_writes_held 0"; fi
EOF
    chmod +x "$T/h/skyzfsd"
    (
        src
        CDIR=$T/h/s; WORK=$T/h; MNT=$T/h/mnt; POOL=p; SKYZFSD=$T/h/skyzfsd; VOL=v; RUN=r
        BAR_FILE_MB=1; BAR_PACE_S=0; BAR_FILES_MAX=$2; BAR_HOLD_S=30
        zpool() { :; }
        sleep() { command sleep 0.05; }
        rc=0; bar_hold || rc=$?
        touch "$WORK/writer.stop"; wait "$WRITER" 2>/dev/null
        echo "$rc" > "$T/h/rc"
    ) > "$T/h/out" 2>&1
    printf '%s|%s|%s' "$(cat "$T/h/rc")" \
        "$(awk -F'\t' '$1 == "ms" { print ($2 ~ /^[0-9]{13}$/ ? "N" : $2) }' "$T/h/s/hold.tsv")" \
        "$(awk -F'\t' '$1 == "held" { print $2 }' "$T/h/s/hold.tsv")"
}
is "a write held: hold.tsv says when, and how many" "$(hold_with 3 400)" "0|N|2"
is "... and the status that said it kept" "$(grep -c '^cache_writes_held 2$' "$T/h/s/status-hold.txt")" 1
is "... each file's digest kept, the files rewritten in turn" \
    "$(awk -F'\t' 'NR == 1 { print $1 ":" $3 }' "$T/h/s/files.tsv")" "b1:1"
is "a writer never held ends at its most files: hold.tsv says none" "$(hold_with 0 3)" "1|none|0"
is "... having written them" "$(wc -l < "$T/h/s/files.tsv" | tr -d ' ')" 3

# The person's scrub through the agent: its words and its record.
(
    src
    CDIR=$T/g; mkdir -p "$CDIR"; VOL=/v; RUN=/r; POOL=tank
    printf '#!/bin/sh\necho "$*" > "%s/args"\necho "skyzfs-agent: barred" >&2\nexit 13\n' "$T/g" > "$T/g/agent"
    chmod +x "$T/g/agent"; AGENT=$T/g/agent
    bar_agent_scrub refused
)
is "the person's scrub: the agent's zpool with the volume, the run, the pool and \`scrub POOL\`" \
    "$(cat "$T/g/args")" "zpool --volume /v --run /r --pool tank -- scrub tank"
is "... its exit, words and times kept" \
    "$(cat "$T/g/refused.rc") $(cat "$T/g/refused.err") $(awk -F'\t' '$1 ~ /_ms$/ && $2 ~ /^[0-9]{13}$/' "$T/g/refused.tsv" | wc -l)" \
    "13 skyzfs-agent: barred 2"
is "... under a limit" "$(body_of bar_agent_scrub | grep -c 'timeout "\$BAR_AGENT_S" "\$AGENT" zpool')" 1
is "the bar: the pool's scan before, the scrub, a status, the scan after" \
    "$(order_of bar_refuse '^    (bar_pool_status|bar_agent_scrub|evict_status)')" \
    "bar_pool_status bar_agent_scrub evict_status bar_pool_status "
is "the pool's status under lim, not timeout(1)" "$(body_of bar_pool_status | grep -c 'lim 60 zpool status -p "\$POOL"')" 1

# The rescue: the writer told to stop, serve 1 killed with -9, serve 2 with no plant.
is "the rescue stops the writer, kills serve with -9, then serve 2 with no plant" \
    "$(order_of bar_rescue '^    (touch "\$WORK/writer.stop"|kill -9|serve_end|SERVE_ARGS=\(\)|serve_start 2|printf)')" \
    "touch kill serve_end SERVE_ARGS=() serve_start printf "
(
    src
    CDIR=$T/r; mkdir -p "$CDIR"; WORK=$T/r; SERVE_PID=999999
    log() { :; }
    serve_end() { return 0; }
    serve_start() { SERVE_PID=4242; echo "serve_start $* [${SERVE_ARGS[*]}]" > "$T/r/calls"; }
    SERVE_ARGS=(--plant no-evict)
    bar_rescue
)
is "... serve 2's pid and when it came ready in work.tsv" \
    "$(awk -F'\t' '$1 == "serve2_pid" { p = $2 } $1 == "rescue_ms" && $2 ~ /^[0-9]{13}$/ { r = 1 } END { print p, r }' "$T/r/work.tsv") $(cat "$T/r/calls")" \
    "4242 1 serve_start 2 []"

# The writer awaited: one that ends, one that never does (a verdict, lost.txt).
end_with() { # SECONDS-THE-WRITER-TAKES WORK_S
    rm -rf "${T:?}/e"; mkdir -p "$T/e"
    (
        src
        CDIR=$T/e; BAR_WORK_S=$2
        cache_verdict() { echo "verdict $1" >> "$T/e/calls"; }
        sleep() { command sleep 0.05; }
        command sleep 0 &
        ( command sleep "$1" ) & WRITER=$!
        rc=0; bar_writer_end || rc=$?
        echo "rc $rc" >> "$T/e/calls"
        [ -z "$WRITER" ] || kill "$WRITER" 2>/dev/null
    )
    printf '%s|%s' "$(tr '\n' ' ' < "$T/e/calls")" "$(awk -F'\t' '$1 == "writer_rc" { print $2 }' "$T/e/work.tsv")"
}
is "a writer that ends: its status in work.tsv" "$(end_with 0 5)" "rc 0 |0"
is "a writer that never ends: a verdict and the course ends" "$(end_with 30 1)" "verdict workload rc 1 |none"
is "... lost.txt says why" "$(grep -c 'had not ended 1 s after serve 2' "$T/e/lost.txt")" 1

# The hold's end awaited.
lift_with() { # HELD-READS [the status of a held read: a key or none] [serve's pid, 77 by default]
    rm -rf "${T:?}/l"; mkdir -p "$T/l"
    local held='echo "pid 77"; echo "cache_writes_held 5"'
    [ "${2:-}" != none ] || held='exit 1'
    printf '#!/bin/bash\necho x >> %s/reads; n=$(wc -l < %s/reads)\nif [ "$n" -gt %s ]; then echo "pid 77"; echo "cache_writes_held 0"; else %s; fi\n' \
        "$T/l" "$T/l" "$1" "$held" > "$T/l/skyzfsd"
    chmod +x "$T/l/skyzfsd"
    ( src; CDIR=$T/l; SKYZFSD=$T/l/skyzfsd; VOL=v; RUN=r; BAR_LIFT_S=3; SERVE_PID=${3:-77}
      sleep() { SECONDS=$((SECONDS + 1)); }; bar_lifted )
    awk -F'\t' '$1 == "ms" { m = ($2 ~ /^[0-9]{13}$/ ? "N" : $2) } $1 == "answered" { a = $2 } $1 == "held" { h = $2 }
                $1 == "pid" { p = $2 } END { print m, a, "pid=" p, "held=" h }' "$T/l/lifted.tsv"
}
is "the hold's end: when a status says no write held" "$(lift_with 1)" "N 2 pid=77 held=0"
is "... none where it never does, with serve's answers and its last" "$(lift_with 99)" "none 3 pid=77 held=5"
is "... a status that could not be read is no end, and no answer" "$(lift_with 99 none)" "none 0 pid= held="
is "... a status of another pid saying no write held is no end" "$(lift_with 1 key 78)" "none 3 pid=77 held=0"

# The scrubs: told through the agent, untold issued directly; each awaited.
is "the told scrub goes through the agent, the untold one straight to zpool" \
    "$(body_of bar_scrub | grep -cE '^        (bar_agent_scrub "scrub-\$kind"|lim "\$BAR_AGENT_S" zpool scrub "\$POOL" .*)$')" 2
is "... each awaited with zpool wait -t scrub under a limit, and its status" \
    "$(order_of bar_scrub '^    (evict_status|if|lim "\$BAR_SCRUB_S" zpool wait -t scrub|printf|bar_pool_status)')" \
    "evict_status if lim printf bar_pool_status "
(
    src
    CDIR=$T/s; mkdir -p "$CDIR"; POOL=tank
    evict_status() { :; }
    lim() { shift; echo "$*" >> "$T/s/calls"; }
    bar_pool_status() { :; }
    bar_scrub untold
)
is "... the untold scrub's commands" "$(tr '\n' '|' < "$T/s/calls")" "zpool scrub tank|zpool wait -t scrub tank|"
is "... and its record" "$(cut -f1 "$T/s/scrub-untold.tsv" | tr '\n' ' ')" "rc start_ms end_ms wait_rc scrubbed_ms "

# The wait for the expiry: until 90 s + the status's lag + slack after
# the tell's end, then until cache_scrub reads 0. The clock is a stub
# that moves on 1 s a look.
(
    src
    CDIR=$T/x; mkdir -p "$CDIR"; VOL=v; RUN=r
    printf 'start_ms\t1000000\nend_ms\t1000300\n' > "$CDIR/scrub-told.tsv"
    echo 1000300 > "$T/x/now"
    evict_now() { local n; n=$(cat "$T/x/now"); echo "$n"; }
    sleep() { echo $(($(cat "$T/x/now") + 1000)) > "$T/x/now"; SECONDS=$((SECONDS + 1)); }
    printf '#!/bin/sh\necho "cache_scrub 0"\n' > "$T/x/skyzfsd"; chmod +x "$T/x/skyzfsd"; SKYZFSD=$T/x/skyzfsd
    evict_status() { echo "$1" > "$T/x/status-label"; }
    bar_expire
)
is "the expiry looked for from 90 s + 20 s + 5 s after the tell's end" \
    "$(awk -F'\t' '$1 == "ms" { print $2 - 1000300 }' "$T/x/expire.tsv") $(awk -F'\t' '$1 == "cache_scrub" { print $2 }' "$T/x/expire.tsv")" \
    "115000 0"
is "... then a status" "$(cat "$T/x/status-label")" expired

# The course's order.
is "the course: the hooks, the seed, the value lowered and read back, the volume with the plant, the poll, the first commit" \
    "$(order_of bar_course '^    (if ! evict_plant_known|if ! bar_agent_known|cache_seed|zfs_tune|SERVE_ARGS=\("\$EVICT_PLANT_OPT"|evict_volume|evict_poll_start|evict_first_commit)')" \
    'if if cache_seed zfs_tune SERVE_ARGS=("$EVICT_PLANT_OPT" evict_volume evict_poll_start evict_first_commit '
is "then the hold and the bar, the rescue, the writer, sync, the hold's end, the told scrub, the expiry, the read-back, the control, the export" \
    "$(order_of bar_course '^    (if bar_hold|bar_rescue|if ! bar_writer_end|lim 600 zpool sync|bar_lifted|bar_scrub|bar_expire|bar_read_back|export_pool|drain|evict_status rest|evict_poll_stop)')" \
    "if bar_rescue if lim bar_lifted bar_scrub bar_expire bar_read_back bar_scrub export_pool drain evict_status evict_poll_stop "
is "the bar only where a write was held" "$(body_of bar_course | grep -c '^    if bar_hold; then bar_refuse; fi$')" 1
is "the told scrub before the untold" "$(body_of bar_course | grep -oE 'bar_scrub (un)?told' | tr '\n' ' ')" "bar_scrub told bar_scrub untold "
is "the poller keeps the course's keys" "$(body_of bar_course | grep -c '^    EVICT_KEYS=\$BAR_KEYS$')" 1
is "the seed is served with no plant, the volume with it" \
    "$(body_of bar_course | grep -nE '^    (SERVE_ARGS=|cache_seed)' | cut -d: -f2 | sed 's/^ *//' | tr '\n' ' ')" \
    'SERVE_ARGS=() cache_seed SERVE_ARGS=("$EVICT_PLANT_OPT" "$BAR_PLANT") '
is "a writer never ended ends the course with the pool left" \
    "$(body_of bar_course | grep -c 'if ! bar_writer_end; then bar_lost; return 0; fi')" 1

# The words and figures the check shares.
is "the plant is the check's" "$( (src; echo "$BAR_PLANT") )" "$(py b.PLANT)"
is "the agent's usage is the check's" "$( (src; echo "${BAR_AGENT_USAGE% }") )" "$(py b.AGENT_USAGE)"
is "the expiry is the check's" "$( (src; echo "$BAR_EXPIRES_MS") )" "$(py b.EXPIRES_MS)"
is "the status's lag is the check's" "$( (src; echo $((BAR_LAG_S * 1000))) )" "$(py b.LAG_MS)"
is "the agent's limit is the check's" "$( (src; echo "$BAR_AGENT_S") )" "$(py b.AGENT_LIMIT_S)"
is "the poll has every key the check reads" \
    "$( (src; for k in state pid status_version cache_writes_held cache_filled cache_scrub cache_passed cache_scrub_expired; do
           [[ " $BAR_KEYS " == *" $k "* ]] && printf 1 || printf 0; done) )" 11111111

# Wiring.
is "cut-record.sh knows the course by name, with the uploads, not in ALL" \
    "$(grep -c '^BAR_NAMED="cbar"$' "$CUT")$(grep -c 'KNOWN="\$ALL .* \$BAR_NAMED[ \"]' "$CUT")$(grep -cE '^ALL=.*cbar' "$CUT")" 110
is "cut-record.sh sources the course after cache-kevict-record.sh" \
    "$(grep -nE '^\. "\$HERE/cache-(kevict|bar)-record.sh"$' "$CUT" | cut -d'"' -f2 | tr '\n' ' ')" \
    '$HERE/cache-kevict-record.sh $HERE/cache-bar-record.sh '
is "cache_check.py hands it to its check" \
    "$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import cache_check as c, cache_bar_check as b; print(c.BAR_COURSES == b.COURSES)' "$HERE")" True
is "the check's course is the script's" "$( (src; echo "$BAR_NAMED") )" "$(py '" ".join(b.COURSES)')"
is "the workflow runs both tests" \
    "$(grep -c 'python3 tests/kernel/test_cache_bar_check.py -v' "$WF")$(grep -c 'bash tests/kernel/test_cache_bar_record.sh' "$WF")" 11
is "the workflow names it by name and not in its default list" \
    "$(grep -c 'Empty: the thirteen. By name: [a-z -]*cbar[a-z -]*"$' "$WF")$(grep 'RECORDINGS:-' "$WF" | grep -c cbar)" 10
is "the workflow hands the courses the agent" "$(grep -c 'CUT_AGENT="\$SKYZFS_AGENT"' "$WF")" 1

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
