#!/bin/bash
# SPDX-License-Identifier: CDDL-1.0
#
# Builds skyzfs-reguid as one statically linked executable against
# libzpool from a pinned OpenZFS release (design M3 notes, N4).
#
#   contrib/skyzfs-reguid/build.sh [WORKDIR]
#
# WORKDIR (default: ./skyzfs-reguid-build) receives the tarball, the
# OpenZFS tree and the executable WORKDIR/skyzfs-reguid (the subcommand
# run alone, with its resolver), and beside it
# WORKDIR/skyzfs-reguid-unguarded, the same program without its
# resolver, for the negative controls of trials.sh only,
# WORKDIR/skyzfs-reguid-trials, the subcommands trials.sh and the codec's
# tests make pools and configurations with, and WORKDIR/zdb from the
# same release, which trials.sh reads the clones with. Needs a C
# toolchain, autotools' runtime (no autoreconf: the release tarball is
# configured as shipped) and the static archives of libblkid, libuuid,
# libtirpc, zlib and libcrypto (Ubuntu: libblkid-dev uuid-dev
# libtirpc-dev zlib1g-dev libssl-dev).
#
# libudev has no static archive on Ubuntu, so the tree is built without
# udev: configure finds libudev through pkg-config whatever its cache
# variables say, so HAVE_LIBUDEV is taken out of zfs_config.h and
# LIBUDEV_LIBS out of the Makefile after configure. Without udev,
# libzutil's device-path lookups fall back to the paths it is given,
# which is all this tool uses: it opens the clone by the path in its
# configuration file.

set -euo pipefail

ZFS_VERSION=2.4.1
ZFS_SHA256=c17b69770f0023154f578eb8c7536a70f07d6a3bb0bd38f04fa0e8811c3c1390
ZFS_URL="https://github.com/openzfs/zfs/releases/download/zfs-${ZFS_VERSION}/zfs-${ZFS_VERSION}.tar.gz"

here=$(cd "$(dirname "$0")" && pwd)
work=$(mkdir -p "${1:-skyzfs-reguid-build}" && cd "${1:-skyzfs-reguid-build}" && pwd)
tarball="$work/zfs-${ZFS_VERSION}.tar.gz"
tree="$work/zfs-${ZFS_VERSION}"
jobs=$(nproc 2>/dev/null || echo 2)

if [ ! -f "$tarball" ]; then
	curl -fsSL --retry 4 -o "$tarball.part" "$ZFS_URL"
	mv "$tarball.part" "$tarball"
fi
echo "$ZFS_SHA256  $tarball" | sha256sum -c -

if [ ! -f "$tree/.skyzfs-configured" ]; then
	rm -rf "$tree"
	tar -C "$work" -xzf "$tarball"
	(
		cd "$tree"
		./configure --with-config=user --enable-static --disable-shared \
			--disable-pyzfs --disable-sysvinit --disable-systemd \
			>"$work/configure.log" 2>&1
		sed -i \
			-e 's|^#define HAVE_LIBUDEV 1$|/* #undef HAVE_LIBUDEV */|' \
			-e 's|^#define HAVE_UDEV_DEVICE_GET_IS_INITIALIZED 1$|/* #undef HAVE_UDEV_DEVICE_GET_IS_INITIALIZED */|' \
			zfs_config.h
		sed -i -e 's|^LIBUDEV_LIBS = .*|LIBUDEV_LIBS = |' \
			-e 's|^LIBUDEV_PC = .*|LIBUDEV_PC = |' Makefile
		if grep -q '^#define HAVE_LIBUDEV' zfs_config.h; then
			echo "build.sh: udev is still configured" >&2
			exit 1
		fi
	)
	touch "$tree/.skyzfs-configured"
fi

(
	cd "$tree"
	make -j"$jobs" lib >"$work/make.log" 2>&1
	# zdb from the same release, for trials.sh (not linked statically).
	make -j"$jobs" zdb >>"$work/make.log" 2>&1
	cp zdb "$work/zdb"
	# skyzfs-reguid: the resolver and run alone, the production form.
	# skyzfs-reguid-unguarded: run without the resolver, for the trials'
	# negative controls. skyzfs-reguid-trials: the trials' subcommands
	# (create, create-mirror, config, golden, repack), without the
	# resolver, since create opens the original's devices.
	# The tool is compiled with the tree's own debug flags (configure
	# writes them into the Makefile: --enable-debug or not), since a
	# header's structures and inlines may differ between a debug and a
	# release build and the tool shares them with libzpool.
	dbg_cpp=$(sed -n 's/^DEBUG_CPPFLAGS = //p' Makefile)
	dbg_c=$(sed -n 's/^DEBUG_CFLAGS = //p' Makefile)
	if [ -z "$dbg_cpp" ]; then
		echo "build.sh: no DEBUG_CPPFLAGS in the tree's Makefile" >&2
		exit 1
	fi
	read -r -a debug <<<"$dbg_cpp $dbg_c"
	for variant in guarded unguarded trials; do
		case $variant in
		guarded) define=() out="$work/skyzfs-reguid" ;;
		unguarded)
			define=(-DSKYZFS_REGUID_UNGUARDED)
			out="$work/skyzfs-reguid-unguarded"
			;;
		trials)
			define=(-DSKYZFS_REGUID_UNGUARDED -DSKYZFS_REGUID_TRIALS)
			out="$work/skyzfs-reguid-trials"
			;;
		esac
		gcc -DHAVE_CONFIG_H -I. -include ./zfs_config.h -I./include \
			-I./module/icp/include -I./lib/libspl/include \
			-I./lib/libspl/include/os/linux \
			-D_GNU_SOURCE -D_REENTRANT -D_FILE_OFFSET_BITS=64 \
			-D_LARGEFILE64_SOURCE -DTEXT_DOMAIN='"zfs-linux-user"' \
			"${debug[@]}" "${define[@]}" \
			-std=gnu99 -Wall -Wextra -Werror -Wno-sign-compare \
			-Wno-missing-field-initializers -Wno-unused-parameter \
			-fno-strict-aliasing -g -O2 \
			-c -o "$out.o" "$here/skyzfs-reguid.c"
		./libtool --tag=CC --silent --mode=link gcc -g -O2 -all-static \
			-Wl,--wrap=zfs_file_open \
			-o "$out" "$out.o" \
			libzpool.la libzfs_core.la libnvpair.la 2>"$work/link.log" || {
			cat "$work/link.log" >&2
			exit 1
		}
	done
)

for out in "$work/skyzfs-reguid" "$work/skyzfs-reguid-unguarded" \
	"$work/skyzfs-reguid-trials"; do
	if ! file "$out" | grep -q 'statically linked'; then
		echo "build.sh: $out is not statically linked" >&2
		exit 1
	fi
done

# The production build, the only one the agent runs, and the unguarded
# negative control have the subcommand run alone (design section 5.4):
# each subcommand of the trials build, given as many arguments as it
# takes, must be refused by name in both (status 2, the usage, nothing
# made), and taken by the trials build, which shows that the check would
# see one (golden, which makes a file and opens no device). So the split
# cannot rot unseen: a subcommand that reaches skyzfs-reguid fails the
# build. The other way round, the trials build, which has no resolver,
# must refuse run.
check=$(mktemp -d)
trap 'rm -rf "$check"' EXIT
for out in "$work/skyzfs-reguid" "$work/skyzfs-reguid-unguarded"; do
	for args in "create p $check/d $check/l" \
		"create-mirror p $check/d $check/o $check/a $check/b" \
		"config $check/d $check/out $check/leaf" \
		"golden $check/out" "repack $check/in $check/out"; do
		rc=0
		# shellcheck disable=SC2086 # the words of args are the arguments
		"$out" $args >"$check/stdout" 2>"$check/stderr" || rc=$?
		if [ "$rc" != 2 ] || ! grep -q '^usage: skyzfs-reguid run ' "$check/stderr" ||
			grep -q 'create\|config\|golden\|repack' "$check/stderr" ||
			[ -s "$check/stdout" ] || [ -e "$check/out" ]; then
			echo "build.sh: $out takes '${args%% *}' (status $rc): only run belongs in it" >&2
			exit 1
		fi
	done
done
if ! "$work/skyzfs-reguid-trials" golden "$check/out" >"$check/stdout" 2>&1 ||
	! [ -s "$check/out" ]; then
	echo "build.sh: skyzfs-reguid-trials does not take golden; the check above sees nothing" >&2
	cat "$check/stdout" >&2
	exit 1
fi
rm -f "$check/out"
rc=0
"$work/skyzfs-reguid-trials" run "$check/conf" 1:1 1 2 clone \
	>"$check/stdout" 2>"$check/stderr" || rc=$?
if [ "$rc" != 2 ] || ! grep -q '^usage: skyzfs-reguid create ' "$check/stderr" ||
	grep -q 'run' "$check/stderr" || [ -s "$check/stdout" ]; then
	echo "build.sh: skyzfs-reguid-trials takes 'run' (status $rc): it has no resolver" >&2
	exit 1
fi
echo "$work/skyzfs-reguid"
