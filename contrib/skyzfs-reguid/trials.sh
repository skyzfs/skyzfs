#!/bin/bash
# SPDX-License-Identifier: CDDL-1.0
#
# The userland trials of the M3.4 spike (M3 notes, N4): what skyzfs-reguid
# does to an original pool's other devices when it opens a copy of the
# pool's data device. Files stand in for the original's devices except
# in cases P and I, where loop devices do; the clone is always a loop
# device, since the tool takes the clone's device number and refuses
# anything that is not that block device. No ZFS kernel module is used.
#
#   contrib/skyzfs-reguid/trials.sh TOOL ZDB WORKDIR [CASE...]
#
# TOOL is the statically linked skyzfs-reguid (build.sh); TOOL-unguarded,
# beside it, is the same program without its resolver, and TOOL-trials
# the build with the subcommands that make the original pools and the
# configurations (the production build has run alone). ZDB is a zdb from
# the same OpenZFS tree. Needs root (mount namespaces, loop devices),
# losetup, strace and unshare. Each case names the original pool, the
# configuration the tool is given, the build, where it runs, whether
# the tool is to succeed, and whether the original's devices are
# expected to be touched (opened or changed):
#
#   case  original pool             configuration    build      runs in     tool     touched
#   A     data, log                 placeholders     unguarded  the host    -        yes
#   E     data, log, cache, spare   placeholders     unguarded  the host    -        yes
#   G     data, log, cache, spare   placeholders     guarded    the host    ok       no
#   N     data, log, cache, spare   placeholders     unguarded  a new root  ok       no
#   R     data, log, cache, spare   placeholders     guarded    a new root  ok       no
#   P     the same, loop devices    placeholders     guarded    a new root  ok       no
#   I     the same, loop devices    names the        guarded    the host    refused  no
#                                   original's data
#   M     data, a removed log,      placeholders     guarded    the host    ok       no
#         a mirrored log
#   L     data, log, cache, spare   placeholders and guarded    the host    refused  no
#                                   a leaf naming
#                                   the original's log
#   O     data, log, cache, spare;  placeholders     guarded    the host    refused  no
#         the clone a copy of the
#         log device
#   X     data, log, cache, spare   placeholders     guarded    the host    refused  no
#                                   (the clone held
#                                   exclusively)
#
# "Placeholders": the label's top vdev, its path the clone's, and the
# "missing" placeholder for every other top-level vdev, with empty
# "spares" and "l2cache" arrays under the root: what the agent writes.
# "A new root": a private mount namespace and a tmpfs root holding the
# tool, its configuration, the clone's device node as /dev/clone and
# /dev/random and /dev/urandom bound from the host; nothing of the
# original is in it. A and E are negative controls: they show that the
# trial sees an open of the original (E: of its cache and spare too).
# G is the resolver alone (design 5.4: the case every change of the
# pinned release and the arm64 build must pass), N the namespace alone,
# R both, P both in the production form, where the original's devices
# are block devices of type disk. I is the identity control: the
# configuration's leaf is the original's data device and the tool is
# given the clone's device number; it must refuse before spa_import,
# having opened nothing. M has a hole before the log, which is a
# mirror. L's configuration also names a leaf with the log's id, GUID
# and type, and a path that resolves on the host (the original's log);
# the tool admits one leaf only and refuses it before spa_import. O's
# clone is a copy of the original's log device, not its data device, so
# the configuration's one leaf is a log (is_log set): the tool refuses
# it before spa_import. X is G with the clone held by an exclusive open
# of another process, as a pool the kernel has imported holds it: the
# resolver's own open, with O_EXCL, fails with EBUSY, so the import
# fails having read nothing, and neither the original nor the clone
# changes.
#
# First a line "args exit=0": device numbers and GUIDs that do not parse
# (a sign, a space, 0x, a number past 2^32 - 1 in MAJOR:MINOR or past
# 2^64 - 1 in a GUID) are refused with exit 2, the largest that do parse
# go on to the configuration, and a GUID with leading zeros is read as
# decimal. It needs no root.
#
# Then one line per case: the case, the tool's exit, then each of the
# original's devices with "untouched" or "CHANGED", the number of
# successful opens of it and the number of system calls that named it,
# then what zdb shows of the clone, then second_import_opens: the opens
# of the original's devices by one more import of the finished clone
# (unguarded build, no isolation), which shows what the clone's own
# configuration still names. Exit 0 when every case came out as its row
# says, and wherever the tool is to succeed it did, the clone has the
# new GUID, the tool read its log, cache and spare lists back empty,
# and its second import opens nothing of the original; 1 otherwise.

set -uo pipefail

tool=$1 zdb=$2 work=$3
shift 3
cases=("$@")
[ ${#cases[@]} -eq 0 ] && cases=(A E G N R P I M L O X)

new_guid=4242424242424
status=0
loops=()

detach() {
	local l
	for l in "${loops[@]}"; do
		losetup -d "$l" 2>/dev/null
	done
	loops=()
}
trap detach EXIT

# Attach FILE to a free loop device and print the device's path.
attach() {
	losetup -f --show "$1"
}

devno() {
	stat -L -c '%Hr:%Lr' "$1"
}

trial() {
	local case=$1 dir="$work/$1"
	rm -rf "$dir"
	mkdir -p "$dir/orig" "$dir/clone"

	local names=(data log cache spare)
	case $case in
	A) names=(data log) ;;
	M) names=(data oldlog loga logb) ;;
	esac
	local f
	for f in "${names[@]}"; do
		if [ "$f" = data ]; then
			truncate -s 256M "$dir/orig/$f"
		else
			truncate -s 128M "$dir/orig/$f"
		fi
	done
	# Where the original's devices are opened from: the files, or loop
	# devices over them (P and I).
	local -A dev=()
	for f in "${names[@]}"; do
		dev[$f]="$dir/orig/$f"
		if [[ $case =~ ^[PI]$ ]]; then
			dev[$f]=$(attach "$dir/orig/$f") || {
				echo "$case losetup failed"
				return 1
			}
			loops+=("${dev[$f]}")
		fi
	done

	local made
	if [ "$case" = M ]; then
		"$tool-trials" create-mirror origp "${dev[data]}" "${dev[oldlog]}" \
			"${dev[loga]}" "${dev[logb]}" >"$dir/create.txt" 2>&1
	else
		local devs=()
		for f in "${names[@]}"; do devs+=("${dev[$f]}"); done
		"$tool-trials" create origp "${devs[@]}" >"$dir/create.txt" 2>&1
	fi
	made=$?
	if [ "$made" != 0 ]; then
		echo "$case create failed (status $made)"
		cat "$dir/create.txt"
		# What the devices were, and the create again under strace, so
		# that a failure on a runner says where it stopped.
		local d
		for d in "${dev[@]}"; do
			if [ -b "$d" ]; then
				echo "$case device $d $(blockdev --getsz --getss --getpbsz --getiomin "$d" 2>&1 | tr '\n' ' ')"
			fi
		done
		if [ "$case" != M ]; then
			strace -f -o "$dir/create.strace" "$tool-trials" create origp "${devs[@]}" \
				>"$dir/create2.txt" 2>&1
			echo "$case create under strace: status $?"
			cat "$dir/create2.txt"
			# The devices' calls, the calls that failed and where the
			# abort was raised; not the threads' deaths that follow it.
			grep -E '/dev/|ioctl|= -1 E|tgkill|SIGABRT|^[0-9]+ +write\(2,' "$dir/create.strace" |
				grep -v 'killed by SIGABRT' | tail -n 150
		fi
		return 1
	fi
	local pg lg
	pg=$(grep -o 'pool_guid=[0-9]*' "$dir/create.txt" | cut -d= -f2)
	lg=$(awk -F'\t' '$5=="log=1"{print $4}' "$dir/create.txt" | head -1 | cut -d= -f2)
	local copied=data
	[ "$case" = O ] && copied=log
	cp --sparse=always "$dir/orig/$copied" "$dir/clone/data"
	(cd "$dir/orig" && sha256sum "${names[@]}") >"$dir/sums"

	local clone devclone
	clone=$(attach "$dir/clone/data") || {
		echo "$case losetup failed"
		return 1
	}
	loops+=("$clone")
	devclone=$(devno "$clone")

	local leaf=() path=$clone
	case $case in
	N | R | P) path=/dev/clone ;;
	I) path=${dev[data]} ;;
	L) leaf=("1:$lg:file:${dev[log]}") ;;
	esac
	"$tool-trials" config "$clone" "$dir/clone/config" "$path" \
		"${leaf[@]}" >"$dir/config.txt" 2>&1 || {
		echo "$case config failed"
		cat "$dir/config.txt"
		return 1
	}

	local bin="$tool-unguarded"
	case $case in G | R | P | I | M | L | O | X) bin=$tool ;; esac
	local rc
	if [[ $case =~ ^[NRP]$ ]]; then
		local root="$dir/root"
		mkdir -p "$root"
		# shellcheck disable=SC2016 # the script expands its own arguments
		unshare -m --propagation private sh -c '
			set -e
			root=$1 dir=$2 tool=$3 clone=$4
			mount -t tmpfs none "$root"
			mkdir "$root/dev"
			cp "$tool" "$root/reguid"
			cp "$dir/clone/config" "$root/config"
			touch "$root/dev/clone" "$root/dev/random" "$root/dev/urandom"
			mount --bind "$clone" "$root/dev/clone"
			mount --bind /dev/random "$root/dev/random"
			mount --bind /dev/urandom "$root/dev/urandom"
			shift 4
			exec strace -f -ff -o "$dir/strace" chroot "$root" /reguid run /config "$@"
		' sh "$root" "$dir" "$bin" "$clone" "$devclone" "$pg" "$new_guid" clonep \
			>"$dir/run.txt" 2>&1
		rc=$?
	else
		local holder='' before=''
		if [ "$case" = X ]; then
			before=$(sha256sum <"$dir/clone/data")
			# shellcheck disable=SC2016 # python's own string
			python3 -c 'import os, sys, time
fd = os.open(sys.argv[1], os.O_RDONLY | os.O_EXCL)
print("held", flush=True)
time.sleep(600)' "$clone" >"$dir/hold.txt" 2>&1 &
			holder=$!
			for _ in $(seq 100); do
				grep -q '^held$' "$dir/hold.txt" && break
				sleep 0.1
			done
			if ! grep -q '^held$' "$dir/hold.txt"; then
				echo "$case the clone could not be held exclusively"
				cat "$dir/hold.txt"
				kill "$holder" 2>/dev/null
				return 1
			fi
		fi
		strace -f -ff -o "$dir/strace" "$bin" run "$dir/clone/config" \
			"$devclone" "$pg" "$new_guid" clonep >"$dir/run.txt" 2>&1
		rc=$?
		if [ -n "$holder" ]; then
			kill "$holder" 2>/dev/null
			wait "$holder" 2>/dev/null
			if [ "$(sha256sum <"$dir/clone/data")" != "$before" ]; then
				echo "  $case: the clone changed although the tool could not open it" >&2
				return 1
			fi
		fi
	fi

	local line="$case exit=$rc" touched=0 opens named
	for f in "${names[@]}"; do
		# strace -ff writes one file per process, so no call is split.
		opens=$(cat "$dir"/strace.* | grep -E "^(openat|open|creat)\\(.*\"${dev[$f]}\"" |
			grep -cv '= -1 ')
		named=$(cat "$dir"/strace.* | grep -c "\"${dev[$f]}\"")
		if (cd "$dir/orig" && grep " $f\$" "$dir/sums" | sha256sum -c --quiet - >/dev/null 2>&1); then
			line+=" $f=untouched/opened:$opens/named:$named"
		else
			line+=" $f=CHANGED/opened:$opens/named:$named"
			touched=1
		fi
		[ "$opens" -gt 0 ] && touched=1
	done
	local shown
	shown=$("$zdb" -e -p "$dir/clone" -C clonep 2>/dev/null |
		awk '/pool_guid:/{g=$2} /is_hole: 1/{h++} END{printf "clone_guid=%s holes=%d", g, h}')
	line+=" $shown"

	# What the finished clone still names: import it once more, with the
	# unguarded build and no isolation, and count the original's devices
	# it opens. A list of cache or spare devices left in the clone's MOS
	# is opened here; this is what a later import by the kernel would do.
	# The count stands only if that import ran to its end (exit 0 and
	# its lists read back): an import that failed early opens nothing
	# and would read as a clean 0. Otherwise it reads "failed:STATUS".
	local again=- again_rc=0
	if [ "$rc" = 0 ]; then
		{ "$tool-trials" config "$clone" "$dir/clone/config2" "$clone" \
			>"$dir/config2.txt" 2>&1 &&
			strace -f -ff -o "$dir/again" "$tool-unguarded" run "$dir/clone/config2" \
				"$devclone" "$new_guid" 5151515151 cloneagain >"$dir/again.txt" 2>&1; } ||
			again_rc=$?
		if [ "$again_rc" != 0 ] ||
			! grep -q $'^lists\tok\tlog=0\tcache=0\tspare=0$' "$dir/again.txt"; then
			again="failed:$again_rc"
		else
			again=0
			for f in "${names[@]}"; do
				again=$((again + $(cat "$dir"/again.* |
					grep -E "^(openat|open|creat)\\(.*\"${dev[$f]}\"" | grep -cv '= -1 ')))
			done
		fi
	fi
	line+=" second_import_opens=$again"
	echo "$line"

	local want_touch=0 want_ok=1
	case $case in
	A | E) want_touch=1 want_ok=- ;;
	I | L | O | X) want_ok=0 ;;
	esac
	if [ "$touched" != "$want_touch" ]; then
		echo "  $case: expected touched=$want_touch, got $touched" >&2
		sed 's/^/    /' "$dir/run.txt" >&2
		return 1
	fi
	if [ "$want_ok" = 1 ] && { [ "$rc" != 0 ] || [[ $shown != clone_guid=$new_guid* ]] ||
		! grep -q $'^lists\tok\tlog=0\tcache=0\tspare=0$' "$dir/run.txt"; }; then
		echo "  $case: expected the tool to succeed, read its lists back empty and the clone to carry $new_guid" >&2
		sed 's/^/    /' "$dir/run.txt" >&2
		return 1
	fi
	if [ "$want_ok" = 0 ]; then
		local why=$'^identity\tfailed\t'
		[ "$case" = L ] && why=$'^config\tfailed\tnot one leaf$'
		[ "$case" = O ] && why=$'^config\tfailed\tthe leaf is a log device$'
		# X reaches spa_import, and the resolver refuses its opens of the
		# clone (libzpool may try more than once): every line of the
		# resolver is that refusal, and the import fails.
		local early=$'^(resolver|import)\t'
		if [ "$case" = X ]; then
			why=$'^resolver\trefused\t'"$clone"$'\topen: Device or resource busy$'
			early=$'^import\tok'
			if grep $'^resolver\t' "$dir/run.txt" | grep -qv "$why" ||
				! grep -q $'^import\tfailed' "$dir/run.txt"; then
				early=.
			fi
		fi
		if [ "$rc" != 1 ] || ! grep -q "$why" "$dir/run.txt" ||
			grep -qE "$early" "$dir/run.txt"; then
			echo "  $case: expected a refusal before spa_import (X: of the resolver's open, and the import failed)" >&2
			sed 's/^/    /' "$dir/run.txt" >&2
			return 1
		fi
	fi
	if [ "$case" = M ] && [[ $shown != *holes=2 ]]; then
		echo "  M: expected two holes in the clone (the removed log and the mirror)" >&2
		return 1
	fi
	if [ "$rc" = 0 ] && [ "$again" != 0 ]; then
		if [[ $again == failed:* ]]; then
			echo "  $case: the second import of the finished clone did not run to its end ($again)" >&2
			sed 's/^/    /' "$dir/config2.txt" "$dir/again.txt" >&2
		else
			echo "  $case: the finished clone still names the original's devices" >&2
		fi
		return 1
	fi
	return 0
}

# The arguments, before any case: a device number or GUID that does not
# parse is a usage error (exit 2), refused before the configuration is
# read; one that parses goes on to it (here, a configuration that is not
# there: exit 1). sscanf's %u read 4294967303:4 as 7:4, and strtoull
# reads -1 as 2^64 - 1.
args() {
	local want=$1 rc out
	shift
	out=$("$tool" run "$work/no-such-config" "$@" clone 2>&1)
	rc=$?
	if [ "$rc" != "$want" ]; then
		echo "  args: run CONFIG $* gave exit $rc, not $want: $out" >&2
		return 1
	fi
}
args_status=0
for bad in -1:4 4294967303:4 7:4294967296 7:-1 +7:4 " 7:4" "7: 4" 7:4x 7 :4 7: 0x7:4 ""; do
	args 2 "$bad" 1 2 || args_status=1
done
for bad in -1 " 1" +1 1x 0x1 18446744073709551616 ""; do
	args 2 7:4 "$bad" 2 || args_status=1
	args 2 7:4 1 "$bad" || args_status=1
done
args 1 4294967295:4294967295 1 2 || args_status=1
args 1 7:4 1 18446744073709551615 || args_status=1
# The values read, with a configuration that is there (the codec's
# golden of the recorded pool slog): a GUID is decimal, so a leading zero
# is not octal. EXPECTED shows in the refusal of a pool GUID that is not
# the one expected; NEW_POOL_GUID is the pool's own, zero-padded, and is
# refused as such.
golden=$(cd "$(dirname "$0")/../../crates/skyzfs-nvlist/golden" && pwd)/config-slog-placeholders.nv
value() {
	local want=$1 line=$2 rc out
	shift 2
	out=$("$tool" run "$golden" "$@" clone 2>&1)
	rc=$?
	if [ "$rc" != "$want" ] || [[ $out != *"$line"* ]]; then
		echo "  args: run GOLDEN $* gave exit $rc (not $want, or without '$line'): $out" >&2
		return 1
	fi
}
pool=$("$tool" run "$golden" 7:4 1 2 clone 2>&1 | sed -n 's/^config\tfailed\tpool_guid=\([0-9]*\), expected 1$/\1/p')
if [ -z "$pool" ]; then
	echo "  args: the golden configuration's pool GUID was not read" >&2
	args_status=1
else
	value 1 $'config\tfailed\tpool_guid='"$pool, expected 10" 7:4 010 2 || args_status=1
	value 1 $'config\tfailed\tpool_guid='"$pool, expected 8" 7:4 0008 2 || args_status=1
	value 1 $'config\tfailed\tthe new pool GUID is the pool\'s own' 7:4 "$pool" "00$pool" || args_status=1
fi
echo "args exit=$args_status"
[ "$args_status" = 0 ] || status=1

mkdir -p "$work"
for c in "${cases[@]}"; do
	trial "$c" || status=1
	detach
done
exit $status
