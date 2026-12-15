# shellcheck shell=bash
# The room a rig gives a volume's reserve (M3.8). Sourced by
# tests/kernel/replay-rig.sh, tests/kernel/hole-rig.sh and
# tests/kernel/powercut-rig.sh, which serve a volume from a file system
# of their own, made small on purpose.
#
# Since M3.8 step 3 the daemon holds a write that allocates (on a
# `complete` volume, a write into a range of the image that is not data
# yet) while the file system's free bytes (`f_bavail` of `fstatfs`) are
# under the reserve, and the reserve is the floor F for both policies
# (M3 notes, "M3.8: design note", item 1 point 5, and Q2):
# F = 3 x zfs_dirty_data_max, rounded up to whole 4 MiB regions. Where
# zfs_dirty_data_max cannot be read (ZFS not loaded), a `complete`
# volume has no reserve and ENOSPC alone holds (Q6). zfs_dirty_data_max
# is 10 % of RAM by default, about 1.6 GiB on a hosted runner, so F is
# about 5 GB there: more than a rig's file system of a few GiB has free,
# and a pool on such a volume waits for room that never comes.
#
# The rigs that do not test the floor give it room: their file system is
# made larger by F and a margin (skz_room_mb), and before anything is
# served they check that the free space, less what the image can still
# allocate, is at least F and a slack (skz_room_check). A shortfall is
# then the rig's own error with a line that says so, and not a pool that
# hangs for 300 s.
#
# skz_dirty_data_max: prints zfs_dirty_data_max in bytes; status 1 and
#   nothing printed where it cannot be read.
# skz_floor D: prints F for zfs_dirty_data_max D.
# skz_reserve: prints the reserve a `complete` volume has now: F, or 0
#   where zfs_dirty_data_max cannot be read.
# skz_room_mb BASE_MB: prints the size in MiB of a rig's file system that
#   had BASE_MB before M3.8: BASE_MB, plus F in MiB and SKZ_ROOM_MARGIN_MB
#   where there is a reserve.
# skz_room_judge FREE UNWRITTEN DIRTY: the check on figures. DIRTY is
#   empty where zfs_dirty_data_max cannot be read. Sets SKZ_ROOM_LINE;
#   status 0 when there is room, 1 when there is not.
# skz_room_check DIR IMAGE: the check on DIR's file system for a volume
#   whose image is IMAGE (a missing image counts as wholly written).
#   Sets SKZ_ROOM_LINE; status 0 room, 1 no room, 2 a figure could not
#   be read (the line says which).

SKZ_DIRTY_DATA_MAX_FILE=${SKZ_DIRTY_DATA_MAX_FILE:-/sys/module/zfs/parameters/zfs_dirty_data_max}
SKZ_FLOOR_MULTIPLE=3
SKZ_FLOOR_REGION=$((4 << 20))
# Added to a file system's size above F: the volume's state files, the
# file system's own metadata and log, and what other files of the rig
# take there.
SKZ_ROOM_MARGIN_MB=${SKZ_ROOM_MARGIN_MB:-512}
# Required above F and the image's unwritten bytes at the check: the
# state files and the file system's metadata, which the image's figures
# do not count.
SKZ_ROOM_SLACK_MB=${SKZ_ROOM_SLACK_MB:-64}

skz_dirty_data_max() {
    local raw v="" extra=""
    [ -r "$SKZ_DIRTY_DATA_MAX_FILE" ] || return 1
    raw=$(head -c 64 "$SKZ_DIRTY_DATA_MAX_FILE" 2>/dev/null) || return 1
    read -r v extra <<< "$raw" || true
    [ -z "$extra" ] && [[ $v =~ ^[0-9]{1,18}$ ]] || return 1
    echo "$((10#$v))"
}

skz_floor() {
    local d=$1 r=$SKZ_FLOOR_REGION
    echo $(( (d * SKZ_FLOOR_MULTIPLE + r - 1) / r * r ))
}

skz_reserve() {
    local d
    if d=$(skz_dirty_data_max); then skz_floor "$d"; else echo 0; fi
}

skz_room_mb() {
    local base=$1 f
    f=$(skz_reserve)
    if [ "$f" = 0 ]; then echo "$base"; return 0; fi
    echo $(( base + (f + (1 << 20) - 1) / (1 << 20) + SKZ_ROOM_MARGIN_MB ))
}

# shellcheck disable=SC2034  # SKZ_ROOM_LINE is read by the callers
skz_room_judge() {
    local free=$1 unwritten=$2 dirty=$3 f need slack=$((SKZ_ROOM_SLACK_MB << 20))
    if [ -z "$dirty" ]; then
        SKZ_ROOM_LINE="room for the reserve: none to keep, zfs_dirty_data_max cannot be read ($SKZ_DIRTY_DATA_MAX_FILE; ZFS not loaded), so the daemon holds on ENOSPC alone (M3.8 Q6); the file system has $free bytes free, $unwritten of them for the image's unwritten bytes"
        return 0
    fi
    f=$(skz_floor "$dirty")
    need=$((f + unwritten + slack))
    if [ "$free" -ge "$need" ]; then
        SKZ_ROOM_LINE="room for the reserve: the file system has $free bytes free, at least the reserve $f (3 x zfs_dirty_data_max $dirty, in 4 MiB regions), the image's $unwritten unwritten bytes and $slack bytes of slack ($need): $((free - need)) to spare"
        return 0
    fi
    SKZ_ROOM_LINE="NO ROOM for the reserve: the file system has $free bytes free, under the reserve $f (3 x zfs_dirty_data_max $dirty, in 4 MiB regions), the image's $unwritten unwritten bytes and $slack bytes of slack ($need), short by $((need - free)); the daemon would hold the writes that allocate (M3.8 Q2) and the pool would wait for room. The rig's file system is too small for this node: the rig's own error, not a verdict"
    return 1
}

# shellcheck disable=SC2034  # SKZ_ROOM_LINE is read by the callers
skz_room_check() {
    local dir=$1 image=$2 st avail frsize size blocks unit unwritten=0 dirty=""
    if ! st=$(stat -f -c '%a %S' -- "$dir" 2>&1) || ! read -r avail frsize <<< "$st" \
        || ! [[ $avail =~ ^[0-9]+$ && $frsize =~ ^[0-9]+$ ]]; then
        SKZ_ROOM_LINE="room for the reserve: the free space of $dir could not be read: $st"
        return 2
    fi
    if [ -e "$image" ]; then
        if ! st=$(stat -c '%s %b %B' -- "$image" 2>&1) || ! read -r size blocks unit <<< "$st" \
            || ! [[ $size =~ ^[0-9]+$ && $blocks =~ ^[0-9]+$ && $unit =~ ^[0-9]+$ ]]; then
            SKZ_ROOM_LINE="room for the reserve: the size of $image could not be read: $st"
            return 2
        fi
        [ $((blocks * unit)) -ge "$size" ] || unwritten=$((size - blocks * unit))
    fi
    dirty=$(skz_dirty_data_max) || dirty=""
    skz_room_judge $((avail * frsize)) "$unwritten" "$dirty"
}
