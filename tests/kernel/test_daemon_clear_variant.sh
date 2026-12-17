#!/bin/bash
# Tests of check d's clear variant (RIG_CLEAR_VARIANT, the daemon rig's
# input clear_variant): a measurement of the hang of `zpool clear` in
# pin_clear_resumes_on_returned_device, judged as always. With the
# default nothing changes: the syncer loop of fail_setup goes on through
# the clear. With no-sync-loop the loop alone is stopped before the clear
# (the reader and the writer go on), and the clear waits for the loop's
# last `zpool sync` to end. The rig's own functions and its own syncer
# line are cut from it and run against a made-up zpool; no kernel, no
# ZFS. Planted faults: a default that stops the loop, a stop that kills
# the writer too, a stop that leaves the loop's zpool sync running. And
# the artifacts' names, which end in -VARIANT when one is asked.
# Run: bash tests/kernel/test_daemon_clear_variant.sh
# shellcheck disable=SC2034,SC2329,SC2016  # SC2016: the patterns read the rig's own text
HERE=$(cd "$(dirname "$0")" && pwd)
RIG=$HERE/daemon-rig.sh
WF=$HERE/../../.github/workflows/skyzfs-daemon-rig.yml
# shellcheck source=tests/lib/lim.sh
. "$HERE/../lib/lim.sh"
if ! T=$(mktemp -d) || [ -z "$T" ] || [ ! -d "$T" ]; then echo "no temporary directory"; exit 2; fi
trap 'touch "$T/stop-all"; kill -9 $(jobs -p) 2>/dev/null; sleep 1.2; rm -rf "${T:?}"' EXIT
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
has() { # name got part
    case $2 in *"$3"*) echo "ok   $1" ;; *) echo "FAIL $1: '$3' not in '$2'"; fails=$((fails + 1)) ;; esac
}

# A made-up zpool: `zpool sync POOL` takes 0.6 s and leaves a tick.
mkdir -p "$T/bin"
cat > "$T/bin/zpool" <<'EOF'
#!/bin/bash
[ "$1" = sync ] || exit 1
sleep 0.6
echo tick >> "$T/ticks-$2"
EOF
chmod +x "$T/bin/zpool"
export T PATH="$T/bin:$PATH"

# The rig's functions, cut from RIGFILE, then the syncer line of
# fail_setup, the reader and the writer made up beside it. Prints, after
# clear_variant ran: the syncer's state, whether it ticked after, the
# reader's and the writer's state, any zpool sync left, and the rig's
# recorded lines.
run() { # RIGFILE VARIANT (its jobs' "Killed" lines go)
    (
        set -uo pipefail
        for f in rec now_ms clear_variant syncer_stop; do
            eval "$(sed -n "/^$f() .*}\$/{p;q}; /^$f() {/,/^}\$/p" "$1")"
            declare -F "$f" > /dev/null || { echo "no function $f"; exit 2; }
        done
        name=t pool=skzd-t
        WORK=$T/w-$BASHPID; OUT=$T/o-$BASHPID; mkdir -p "$WORK" "$OUT"; R=$OUT/results.tsv; : > "$R"
        : > "$T/ticks-$pool"
        line=$(sed -n '/^fail_setup() {/,/^}$/{/lim 30 zpool sync "\$pool"/p}' "$1")
        [ -n "$line" ] || { echo "no syncer line in fail_setup"; exit 2; }
        eval "$line"
        FS_SYNCER=$!
        ( while [ ! -e "$WORK/$name.stop" ]; do sleep 0.1; done ) & FS_READER=$!
        ( while [ ! -e "$WORK/$name.stop" ]; do sleep 0.1; done ) & FS_WRITER=$!
        sleep 2
        if [ -n "$2" ]; then RIG_CLEAR_VARIANT=$2; else unset RIG_CLEAR_VARIANT; fi
        clear_variant "$name" > /dev/null
        a=$(grep -c . "$T/ticks-$pool")
        left=$(pgrep -c -f "/zpool sync $pool\$")
        sleep 2
        b=$(grep -c . "$T/ticks-$pool")
        alive() { kill -0 "$1" 2>/dev/null && echo alive || echo gone; }
        echo "syncer $(alive "$FS_SYNCER") $([ "$b" -gt "$a" ] && echo ticking || echo still)" \
            "reader $(alive "$FS_READER") writer $(alive "$FS_WRITER") left $left" \
            "rec $(cut -f1 "$R" | tr '\n' ' ')"
        sed -n 's/^[^\t]*\t//p' "$R" > "$T/rec-detail"
        touch "$WORK/$name.stop"
        kill -9 "$FS_SYNCER" "$FS_READER" "$FS_WRITER" 2>/dev/null
        wait 2>/dev/null
    ) 2> /dev/null
}

DEFAULT="syncer alive ticking reader alive writer alive left 1 rec "
DEFAULT0="syncer alive ticking reader alive writer alive left 0 rec "
default_ok() { case $1 in "$DEFAULT"|"$DEFAULT0") echo as-always ;; *) echo "changed: $1" ;; esac; }
is "the default: the syncer goes on through the clear, nothing recorded" "$(default_ok "$(run "$RIG" "")")" as-always
got=$(run "$RIG" no-sync-loop)
is "no-sync-loop: the loop alone is stopped and no zpool sync of it is left" "$got" \
    "syncer gone still reader alive writer alive left 0 rec t_clear_variant "
has "... and it says so, with how long the stop took" "$(cat "$T/rec-detail")" "no-sync-loop: the syncer loop of fail_setup stopped"

# Planted: a default that stops the loop.
sed '/^clear_variant() {/,/^}$/s/^        no-sync-loop)/        ""|no-sync-loop)/' "$RIG" > "$T/rig-default-stops.sh"
is "planted: the plant took" "$(grep -c '^        ""|no-sync-loop)' "$T/rig-default-stops.sh")" 1
is "planted: a default that stops the loop is caught" \
    "$(default_ok "$(run "$T/rig-default-stops.sh" "")" | cut -d: -f1)" changed
# Planted: the stop kills the writer too.
sed '/^syncer_stop() {/,/^}$/s/kill -9 "\$FS_SYNCER"/kill -9 "$FS_SYNCER" "$FS_WRITER"/' "$RIG" > "$T/rig-writer.sh"
is "planted: the plant took" "$(grep -c 'kill -9 "\$FS_SYNCER" "\$FS_WRITER"' "$T/rig-writer.sh")" 1
is "planted: a stop that kills the writer is caught" \
    "$([ "$(run "$T/rig-writer.sh" no-sync-loop | cut -d' ' -f1-8)" = "syncer gone still reader alive writer alive" ] && echo missed || echo caught)" caught
# Planted: the stop does not wait for the loop's last zpool sync.
sed '/^syncer_stop() {/,/^}$/s/^    while /    while false \&\& /' "$RIG" > "$T/rig-nowait.sh"
is "planted: the plant took" "$(grep -c '^    while false && ' "$T/rig-nowait.sh")" 1
caught=missed
for i in 1 2 3 4 5; do
    case $(run "$T/rig-nowait.sh" no-sync-loop) in *" left 0 "*) ;; *) caught=caught; break ;; esac
done
is "planted: a stop that leaves the loop's zpool sync running is caught (in five tries)" "$caught" caught

# The rig takes only these values, before anything runs.
check=$(sed -n '/^case \${RIG_CLEAR_VARIANT:-} in /p' "$RIG")
for v in "" no-sync-loop sync-loop none; do
    rc=$( (RIG_CLEAR_VARIANT=$v; eval "$check") > /dev/null 2>&1; echo $?)
    printf '%s=%s ' "${v:-empty}" "$rc"
done > "$T/values"
is "the rig takes an empty variant and no-sync-loop, and refuses others with 64" "$(cat "$T/values")" \
    "empty=0 no-sync-loop=0 sync-loop=64 none=64 "

# The wiring: the call comes right before d.1's clear and nowhere else;
# d.3's clear is as it was.
is "check d calls it on the line before d.1's zpool clear" \
    "$(sed -n '/^check_d() {/,/^}$/p' "$RIG" | grep -B1 'lim 120 zpool clear skzd-d1 ' | head -n 1 | sed 's/^ *//')" "clear_variant d1"
is "... once in the rig" "$(grep -c 'clear_variant d1$' "$RIG") $(grep -cE '^ *clear_variant ' "$RIG")" "1 1"
is "d.3 has no variant" "$(sed -n '/^check_d_shorter() {/,/^}$/p' "$RIG" | grep -c 'clear_variant\|syncer_stop')" 0
is "the rig records a variant only when one is asked" \
    "$(grep -c '^\[ -z "\${RIG_CLEAR_VARIANT:-}" \] || rec clear_variant ' "$RIG")" 1

# The workflow: the input, passed only when not none, and said in the summary.
is "the workflow has the input, none by default" \
    "$(sed -n '/^      clear_variant:$/,/^        default:/p' "$WF" | grep -cE '^        type: choice$|^        options: \[none, no-sync-loop\]$|^        default: none$')" 3
is "... takes it for the rig" "$(grep -c "^          CLEAR_VARIANT: \${{ inputs.clear_variant || 'none' }}$" "$WF")" 1
is "... hands it to the rig only when it is not none" \
    "$(grep -c '^            \[ "\$CLEAR_VARIANT" = none \] || printf '"'"'export RIG_CLEAR_VARIANT=%q\\n'"'"' "\$CLEAR_VARIANT"$' "$WF")" 1
is "... and says in the summary which one ran" "$(grep -c "^          echo \"Check d's zpool clear: variant \\\\\`\$CLEAR_VARIANT\\\\\`" "$WF")" 1
is "... and runs this test" "$(grep -c '^      - run: bash tests/kernel/test_daemon_clear_variant.sh$' "$WF")" 1

# The artifact's name: the step's own lines, run with the matrix's values
# and the input; -VARIANT only when the input is not none, so that a run
# of the variant is not read as a plain run of the same image and server.
artifact_name() { # IMAGE SERVER VARIANT -> the step's name output
    local step out=$T/gh-output
    step=$(sed -n '/^      - name: Artifact name$/,/^      - /p' "$WF" | sed -n '/^        run: |$/,$p' | sed '1d; $d; s/^          //')
    [ -n "$step" ] || { echo "no step Artifact name"; return; }
    : > "$out"
    (IMAGE=$1 SERVER=$2 VARIANT=$3 GITHUB_OUTPUT=$out; eval "$step")
    tr '\n' ' ' < "$out"
}
is "the artifact's name: as always with no variant" "$(artifact_name ubuntu-26.04 daemon none)" \
    "name=daemon-rig-ubuntu-26.04-daemon "
is "... the variant after it when one is asked" "$(artifact_name ubuntu-26.04-arm stand-in no-sync-loop)" \
    "name=daemon-rig-ubuntu-26.04-arm-stand-in-no-sync-loop "
is "... the step reads the matrix and the input, none by default" \
    "$(sed -n '/^      - name: Artifact name$/,/^      - /p' "$WF" | grep -cE '^        id: artifact$|^          IMAGE: \$\{\{ matrix.image \}\}$|^          SERVER: \$\{\{ matrix.server \}\}$|^          VARIANT: \$\{\{ inputs.clear_variant \|\| '"'none'"' \}\}$')" 4
is "... and both uploads take it, and no other name" \
    "$(grep -c '^          name: \${{ steps.artifact.outputs.name }}$' "$WF") $(grep -c '^          name: daemon-rig-' "$WF")" "2 0"

echo
if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
