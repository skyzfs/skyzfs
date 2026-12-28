#!/bin/bash
# Load the ZFS kernel module a job is about, and write down which one is
# really loaded (OUT/module.tsv: key, tab, value).
#
#   zfs-module.sh BUILD OUT WORK
#
# BUILD is "ubuntu" (the module of the runner's own kernel packages) or
# a name in the table below: OpenZFS's release tarball, its checksum
# pinned, built for the running kernel. 2.4.5-unfixed is 2.4.5 with
# the one block of openzfs/zfs#19815 put back as it was, so that the fix
# is all that differs from 2.4.5. Only the module is built. The
# commands stay Ubuntu's in every build, so that the module is all that
# differs. Modules in the tree cannot be taken for the built ones:
# they are unloaded, the built files are loaded by path, and the
# source version the kernel shows is compared with the built file's.
#
# Exit 2 when the module that is loaded is not the one asked for, or
# its source is not of the kind the name promises.
set -u
BUILD=${1:?build}; OUT=${2:?output directory}; WORK=${3:?work directory}
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=tests/lib/net-try.sh
. "$HERE/../lib/net-try.sh"
mkdir -p "$OUT" "$WORK" || exit 2
OUT=$(cd "$OUT" && pwd); WORK=$(cd "$WORK" && pwd)
rec() { printf '%s\t%s\n' "$1" "$2" | tee -a "$OUT/module.tsv"; }
die() { rec error "$1"; echo "::error::$1"; exit 2; }
case $BUILD in
    ubuntu) VERSION="" SHA="" ;;
    2.4.4) VERSION=2.4.4 SHA=8be81dedc0c0ec38728248151a33b8cbc78b042bc27a913279009bd735faa6149ad5b4a2db5811d25f4a03820dd398e14f59a4aec07f6bd4bc39405190c4e4ad ;;
    2.4.5|2.4.5-unfixed) VERSION=2.4.5 SHA=d21eb5e33d9cdba18a2d26d4e0ee885faa95ac2f55a6d550ee9ca9050a64ef841e1e6c2b0cdd42beccb629e4fb2dfbdfe4322261741c8837a2e77cde2569ad1b ;;
    *) echo "no such build: $BUILD"; exit 64 ;;
esac
rec build "$BUILD"
rec kernel "$(uname -r)"
net_try sh -c 'apt-get update && apt-get install -y --no-install-recommends zfsutils-linux dmsetup kmod' > "$OUT/apt.log" 2>&1 || die "packages: $(net_why "$OUT/apt.log")"
# zed acts on a failed device by itself; the trials are about the clear.
systemctl stop zfs-zed 2>/dev/null
modprobe zfs || die "Ubuntu's module does not load"
ubuntu_src=$(cat /sys/module/zfs/srcversion)
rec ubuntu_module_version "$(cat /sys/module/zfs/version)"
rec ubuntu_module_srcversion "$ubuntu_src"
if [ "$BUILD" != ubuntu ]; then
    net_try apt-get install -y --no-install-recommends build-essential autoconf automake libtool gawk bc flex bison libelf-dev libssl-dev dwarves "linux-headers-$(uname -r)" >> "$OUT/apt.log" 2>&1 || die "packages for the build: $(net_why "$OUT/apt.log")"
    tarball=$WORK/zfs-$VERSION.tar.gz
    net_try curl -fsSL --max-time 300 -o "$tarball" "https://github.com/openzfs/zfs/releases/download/zfs-$VERSION/zfs-$VERSION.tar.gz" || die "the release tarball could not be downloaded"
    got=$(sha512sum "$tarball" | cut -d' ' -f1)
    rec tarball_sha512 "$got"
    [ "$got" = "$SHA" ] || die "the tarball's checksum is $got"
    mkdir -p "$WORK/src" || die "no directory for the source"
    tar xzf "$tarball" -C "$WORK/src" || die "the tarball does not unpack"
    src=$WORK/src/zfs-$VERSION
    if [ "$BUILD" = 2.4.5-unfixed ]; then
        python3 -I "$HERE/clear_trigger_check.py" undo "$src/module/zfs/txg.c" || die "the fix could not be taken out of the source"
    fi
    awk '/^txg_sync_thread\(/ { p = 1 } p { print } p && /^}/ { exit }' "$src/module/zfs/txg.c" > "$OUT/txg_sync_thread.c"
    rec source_when_suspended "$(python3 -I "$HERE/clear_trigger_check.py" source "$src/module/zfs/txg.c")"
    ( cd "$src" && ./configure --with-config=kernel ) > "$OUT/configure.log" 2>&1 || die "configure failed: $(tail -n 1 "$OUT/configure.log")"
    make -C "$src" -j"$(nproc)" > "$OUT/make.log" 2>&1 || die "make failed: $(grep -m 1 -iE 'error' "$OUT/make.log")"
    zfs_ko=$src/module/zfs.ko spl_ko=$src/module/spl.ko
    [ -s "$zfs_ko" ] && [ -s "$spl_ko" ] || die "the build made no zfs.ko and spl.ko"
    rec built_module_version "$(modinfo -F version "$zfs_ko")"
    rec built_module_srcversion "$(modinfo -F srcversion "$zfs_ko")"
    modprobe -r zfs spl || die "Ubuntu's module does not unload"
    [ ! -e /sys/module/zfs ] && [ ! -e /sys/module/spl ] || die "Ubuntu's module is still loaded"
    # What modprobe would have loaded with them.
    # shellcheck disable=SC2046
    for m in $(modinfo -F depends "$spl_ko" | tr ',' ' ') $(modinfo -F depends "$zfs_ko" | tr ',' ' '); do
        [ "$m" = spl ] || modprobe "$m" || die "$m does not load"
    done
    insmod "$spl_ko" || die "the built spl.ko does not load"
    insmod "$zfs_ko" || die "the built zfs.ko does not load: $(dmesg | tail -n 1)"
    udevadm settle -t 30
fi
rec loaded_module_version "$(cat /sys/module/zfs/version)"
rec loaded_module_srcversion "$(cat /sys/module/zfs/srcversion)"
python3 -I "$HERE/clear_trigger_check.py" module "$OUT/module.tsv" || die "the loaded module is not the one asked for"
