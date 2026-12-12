#!/bin/bash
# Tests of tests/lib/skz-room.sh (M3.8): the floor from
# zfs_dirty_data_max, the size of a rig's file system, the check of the
# room before a serve, and that the three rigs that serve from a file
# system of their own use them. No kernel and no root: the parameter is
# a file of the test's, and the free space is the temporary directory's.
# Run: bash tests/lib/test_skz_room.sh
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
if ! T=$(mktemp -d) || [ -z "$T" ] || [ ! -d "$T" ]; then echo "no temporary directory"; exit 2; fi
trap 'rm -rf "${T:?}"' EXIT
SKZ_DIRTY_DATA_MAX_FILE=$T/zfs_dirty_data_max
# shellcheck source=tests/lib/skz-room.sh
. "$HERE/skz-room.sh"
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
has() { # name got part
    case $2 in *"$3"*) echo "ok   $1" ;; *) echo "FAIL $1: '$3' not in '$2'"; fails=$((fails + 1)) ;; esac
}
rc() { local r=0; "$@" > /dev/null || r=$?; echo "$r"; }

MiB=$((1 << 20))
# The parameter as a hosted runner of 16 GiB had it in run 48751762973:
# F = 5033164800 bytes, 1200 regions of 4 MiB.
RUNNER=1677721600

# --- zfs_dirty_data_max
is "the parameter absent: not readable" "$(rc skz_dirty_data_max)" 1
is "  no reserve" "$(skz_reserve)" 0
echo "$RUNNER" > "$SKZ_DIRTY_DATA_MAX_FILE"
is "the parameter as the module writes it" "$(skz_dirty_data_max)" "$RUNNER"
printf ' 4096 \n' > "$SKZ_DIRTY_DATA_MAX_FILE"
is "  blanks around it" "$(skz_dirty_data_max)" 4096
printf '007\n' > "$SKZ_DIRTY_DATA_MAX_FILE"
is "  leading zeros, not octal" "$(skz_dirty_data_max)" 7
for bad in "" "x" "-1" "1.5" "12 34" "1234567890123456789"; do
    printf '%s\n' "$bad" > "$SKZ_DIRTY_DATA_MAX_FILE"
    is "  '$bad': not readable" "$(rc skz_dirty_data_max)" 1
done
is "  no reserve then" "$(skz_reserve)" 0

# --- the floor: 3 x D, rounded up to whole 4 MiB regions
is "the floor of the runner's parameter" "$(skz_floor "$RUNNER")" 5033164800
is "the floor of 1 byte: one region" "$(skz_floor 1)" $((4 * MiB))
is "the floor of 0" "$(skz_floor 0)" 0
is "3 x D one byte under a region" "$(skz_floor 1398101)" $((4 * MiB))
is "3 x D past a region by 2" "$(skz_floor 1398102)" $((8 * MiB))
is "3 x D exactly 2 regions" "$(skz_floor $((8 * MiB / 3)))" $((8 * MiB))
is "the default cap, 4 GiB" "$(skz_floor $((4 << 30)))" $((12 << 30))

# --- the size of a rig's file system
rm -f "$SKZ_DIRTY_DATA_MAX_FILE"
is "no reserve: the size as before" "$(skz_room_mb 3072)" 3072
echo "$RUNNER" > "$SKZ_DIRTY_DATA_MAX_FILE"
is "the runner's: 3072 + 4800 + 512" "$(skz_room_mb 3072)" 8384
is "  1536 + 4800 + 512 (the power-cut rig)" "$(skz_room_mb 1536)" 6848
is "  no margin" "$(SKZ_ROOM_MARGIN_MB=0 skz_room_mb 1024)" 5824
echo 1 > "$SKZ_DIRTY_DATA_MAX_FILE"
is "a floor of one region: 4 MiB more and the margin" "$(skz_room_mb 100)" $((100 + 4 + 512))

# --- the judge, on figures
F=5033164800; SLACK=$((64 * MiB)); U=$((1 << 30))
is "free exactly F + unwritten + slack: room" "$(rc skz_room_judge $((F + U + SLACK)) "$U" "$RUNNER")" 0
skz_room_judge $((F + U + SLACK + 5)) "$U" "$RUNNER" || true
has "  says the reserve and how it came" "$SKZ_ROOM_LINE" "the reserve $F (3 x zfs_dirty_data_max $RUNNER, in 4 MiB regions)"
has "  and what is to spare" "$SKZ_ROOM_LINE" ": 5 to spare"
is "one byte less: no room" "$(rc skz_room_judge $((F + U + SLACK - 1)) "$U" "$RUNNER")" 1
skz_room_judge 3060000000 "$U" "$RUNNER" || true
has "  says NO ROOM" "$SKZ_ROOM_LINE" "NO ROOM for the reserve: the file system has 3060000000 bytes free"
has "  by how much" "$SKZ_ROOM_LINE" "short by $((F + U + SLACK - 3060000000))"
has "  and that it is the rig's" "$SKZ_ROOM_LINE" "the rig's own error, not a verdict"
is "the image's unwritten bytes count" "$(rc skz_room_judge $((F + SLACK)) "$U" "$RUNNER")" 1
is "  a written image needs only F and the slack" "$(rc skz_room_judge $((F + SLACK)) 0 "$RUNNER")" 0
is "no parameter: no reserve, room whatever the free space" "$(rc skz_room_judge 0 "$U" "")" 0
skz_room_judge 1000 "$U" "" || true
has "  says why" "$SKZ_ROOM_LINE" "none to keep, zfs_dirty_data_max cannot be read"
has "  and what holds then" "$SKZ_ROOM_LINE" "ENOSPC alone (M3.8 Q6)"

# --- the check, on the temporary directory's file system
read -r avail frsize <<< "$(stat -f -c '%a %S' "$T")"
FREE=$((avail * frsize))
echo 1 > "$SKZ_DIRTY_DATA_MAX_FILE"
if [ "$FREE" -gt $((256 * MiB)) ]; then
    is "a small reserve, no image: room" "$(rc skz_room_check "$T" "$T/none.img")" 0
    skz_room_check "$T" "$T/none.img" || true
    has "  no image counts nothing unwritten" "$SKZ_ROOM_LINE" "the image's 0 unwritten bytes"
    truncate -s 64M "$T/home.img"
    skz_room_check "$T" "$T/home.img" || true
    read -r size blocks unit <<< "$(stat -c '%s %b %B' "$T/home.img")"
    has "a sparse image: its unwritten bytes counted" "$SKZ_ROOM_LINE" "the image's $((size - blocks * unit)) unwritten bytes"
    is "  more than none" "$([ $((size - blocks * unit)) -gt 0 ] && echo yes)" yes
else
    echo "skip the check's room cases: only $FREE bytes free in $T"
fi
echo 100000000000000000 > "$SKZ_DIRTY_DATA_MAX_FILE"
is "a reserve no file system has: no room" "$(rc skz_room_check "$T" "$T/home.img")" 1
skz_room_check "$T" "$T/home.img" || true
has "  NO ROOM" "$SKZ_ROOM_LINE" "NO ROOM for the reserve"
rm -f "$SKZ_DIRTY_DATA_MAX_FILE"
is "no parameter: room" "$(rc skz_room_check "$T" "$T/home.img")" 0
is "a directory that is not there: the figure is not read" "$(rc skz_room_check "$T/gone" "$T/home.img")" 2
skz_room_check "$T/gone" "$T/home.img" || true
has "  says which" "$SKZ_ROOM_LINE" "the free space of $T/gone could not be read"

# --- the rigs that serve from a file system of their own use it
for r in replay-rig.sh powercut-rig.sh hole-rig.sh; do
    text=$(cat "$ROOT/tests/kernel/$r")
    # shellcheck disable=SC2016  # the scripts' own text
    has "$r sources the helper" "$text" '. "$HERE/../lib/skz-room.sh"'
    # shellcheck disable=SC2016  # the scripts' own text
    has "  sizes its lower disk with it" "$text" 'LOWER_MB=$(skz_room_mb '
    # shellcheck disable=SC2016  # the scripts' own text
    has "  checks the room on the volume's file system" "$text" 'skz_room_check "$'
done
# shellcheck disable=SC2016  # the scripts' own text
has "the replay rig: no room is its own error" "$(cat "$ROOT/tests/kernel/replay-rig.sh")" '[ "$rrc" = 0 ] || rig_error "$ROOM_LINE"'
# shellcheck disable=SC2016  # the scripts' own text
has "the power-cut rig: no room is its own error" "$(cat "$ROOT/tests/kernel/powercut-rig.sh")" '[ "$rrc" = 0 ] || rig_error "$ROOM_LINE"'
# shellcheck disable=SC2016  # the scripts' own text
has "the hole rig: no room is the course's error" "$(cat "$ROOT/tests/kernel/hole-rig.sh")" 'course_json "$fs" "$kind" error "$SKZ_ROOM_LINE"'
# The line is in each summary.
# shellcheck disable=SC2016  # the scripts' own text
has "the replay rig's summary has the line" "$(cat "$ROOT/tests/kernel/replay-rig.sh")" '"$ROOM_LINE" >> "$OUT/replay-summary.md"'
# shellcheck disable=SC2016  # the scripts' own text
has "the power-cut rig's summary has the line" "$(cat "$ROOT/tests/kernel/powercut-rig.sh")" '"$ROOM_LINE" >> "$OUT/summary.md"'
# shellcheck disable=SC2016  # the scripts' own text
has "the hole rig's summary has the lines" "$(cat "$ROOT/tests/kernel/hole-rig.sh")" 'cat "$OUT/hole-room.md"; } >> "$OUT/hole-summary.md"'

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
