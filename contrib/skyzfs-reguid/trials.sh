#!/bin/bash
# SPDX-License-Identifier: CDDL-1.0
#
# The userland trials of the M3.4 spike (M3 notes, N4): what skyzfs-reguid
# does to an original pool's other devices when it opens a copy of the
# pool's data device. Files stand in for devices; nothing here needs a
# kernel module.
#
#   contrib/skyzfs-reguid/trials.sh TOOL ZDB WORKDIR [CASE...]
#
# TOOL is the statically linked skyzfs-reguid (build.sh); TOOL-unguarded,
# beside it, is the same program without its resolver. ZDB is a zdb from
# the same OpenZFS tree. Needs root (mount namespaces), strace and
# unshare. Each case names the pool, the configuration the tool is
# given, the build and where it runs, and whether the original's files
# are expected to be touched (opened or changed):
#
#   case  pool                 configuration        build      runs in     touched
#   A     data, log            placeholders         unguarded  the host    yes
#   B     data, log            log leaf, other type unguarded  the host    yes
#   C     data, log            log leaf, its type   unguarded  the host    no
#   E     data, log, cache,    log leaf, its type   unguarded  the host    yes
#         spare
#   G     data, log, cache,    placeholders         guarded    the host    no
#         spare
#   N     data, log, cache,    placeholders         unguarded  a new root  no
#         spare
#   R     data, log, cache,    placeholders         guarded    a new root  no
#         spare
#
# "Placeholders": the label's top vdev and the "missing" placeholder for
# every other top-level vdev. "Log leaf": a leaf with the log's GUID and
# a path that cannot resolve, of the vdev type the pool gives the log
# ("its type", file here) or another (disk). "A new root": a private
# mount namespace and a tmpfs root holding the tool, its configuration,
# the clone as /dev/clone and /dev/random and /dev/urandom bound from
# the host; nothing of the original is in it. A, B and E are negative
# controls: they show that the trial sees an open of the original.
#
# One line per case: the case, the tool's exit, then each of the
# original's files with "untouched" or "CHANGED", the number of
# successful opens of it and the number of system calls that named it,
# then what zdb shows of the clone, then second_import_opens: the opens
# of the original's files by one more import of the finished clone
# (unguarded build, no isolation), which shows what the clone's own
# configuration still names. Exit 0 when every case came out as its row
# says, and wherever the tool succeeded the clone has the new GUID and
# its second import opens nothing of the original; 1 otherwise.

set -uo pipefail

tool=$1 zdb=$2 work=$3
shift 3
cases=("$@")
[ ${#cases[@]} -eq 0 ] && cases=(A B C E G N R)

new_guid=4242424242424
status=0

trial() {
	local case=$1 dir="$work/$1" aux=() orig=(data log)
	rm -rf "$dir"
	mkdir -p "$dir/orig" "$dir/clone"
	truncate -s 256M "$dir/orig/data"
	truncate -s 128M "$dir/orig/log"
	local bin="$tool-unguarded"
	case $case in G | R) bin=$tool ;; esac
	if [[ $case =~ ^[EGNR]$ ]]; then
		truncate -s 128M "$dir/orig/cache" "$dir/orig/spare"
		aux=("$dir/orig/cache" "$dir/orig/spare")
		orig+=(cache spare)
	fi
	"$tool" create origp "$dir/orig/data" "$dir/orig/log" "${aux[@]}" \
		>"$dir/create.txt" 2>&1 || {
		echo "$case create failed"
		cat "$dir/create.txt"
		return 1
	}
	local pg lg
	pg=$(grep -o 'pool_guid=[0-9]*' "$dir/create.txt" | cut -d= -f2)
	lg=$(awk -F'\t' '$5=="log=1"{print $4}' "$dir/create.txt" | cut -d= -f2)
	cp --sparse=always "$dir/orig/data" "$dir/clone/data"
	(cd "$dir/orig" && sha256sum "${orig[@]}") >"$dir/sums"

	local leaf=() path="$dir/clone/data"
	case $case in
	B) leaf=("1:$lg:disk:/nonexistent/skyzfs-log") ;;
	C | E) leaf=("1:$lg:file:/nonexistent/skyzfs-log") ;;
	N | R) path=/dev/clone ;;
	esac
	"$tool" config "$dir/clone/data" "$dir/clone/config" "$path" \
		"${leaf[@]}" >"$dir/config.txt" 2>&1 || {
		echo "$case config failed"
		cat "$dir/config.txt"
		return 1
	}

	local rc
	if [ "$case" = N ] || [ "$case" = R ]; then
		local root="$dir/root"
		mkdir -p "$root"
		# shellcheck disable=SC2016 # the script expands its own arguments
		unshare -m --propagation private sh -c '
			set -e
			root=$1 dir=$2 tool=$3
			mount -t tmpfs none "$root"
			mkdir "$root/dev"
			cp "$tool" "$root/reguid"
			cp "$dir/clone/config" "$root/config"
			touch "$root/dev/clone" "$root/dev/random" "$root/dev/urandom"
			mount --bind "$dir/clone/data" "$root/dev/clone"
			mount --bind /dev/random "$root/dev/random"
			mount --bind /dev/urandom "$root/dev/urandom"
			shift 3
			exec strace -f -ff -o "$dir/strace" chroot "$root" /reguid run /config "$@"
		' sh "$root" "$dir" "$bin" "$pg" "$new_guid" clonep >"$dir/run.txt" 2>&1
		rc=$?
	else
		strace -f -ff -o "$dir/strace" "$bin" run "$dir/clone/config" \
			"$pg" "$new_guid" clonep >"$dir/run.txt" 2>&1
		rc=$?
	fi

	local line="$case exit=$rc" touched=0 f opens named
	for f in "${orig[@]}"; do
		# strace -ff writes one file per process, so no call is split.
		opens=$(cat "$dir"/strace.* | grep -E "^(openat|open|creat)\\(.*\"$dir/orig/$f\"" |
			grep -cv '= -1 ')
		named=$(cat "$dir"/strace.* | grep -c "\"$dir/orig/$f\"")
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
	# unguarded build and no isolation, and count the original's files
	# it opens. A list of cache or spare devices left in the clone's MOS
	# is opened here; this is what a later import by the kernel would do.
	local again=-
	if [ "$rc" = 0 ]; then
		"$tool" config "$dir/clone/data" "$dir/clone/config2" "$dir/clone/data" \
			>"$dir/config2.txt" 2>&1 &&
			strace -f -ff -o "$dir/again" "$tool-unguarded" run "$dir/clone/config2" \
				"$new_guid" 5151515151 cloneagain >"$dir/again.txt" 2>&1
		again=$(cat "$dir"/again.* | grep -E "^(openat|open|creat)\\(.*\"$dir/orig/" |
			grep -cv '= -1 ')
	fi
	line+=" second_import_opens=$again"
	echo "$line"

	local want_touch=0
	case $case in A | B | E) want_touch=1 ;; esac
	if [ "$touched" != "$want_touch" ]; then
		echo "  $case: expected touched=$want_touch, got $touched" >&2
		return 1
	fi
	if [ "$want_touch" = 0 ] && { [ "$rc" != 0 ] || [[ $shown != clone_guid=$new_guid* ]]; }; then
		echo "  $case: expected the tool to succeed and the clone to carry $new_guid" >&2
		sed 's/^/    /' "$dir/run.txt" >&2
		return 1
	fi
	if [ "$rc" = 0 ] && [ "$again" != 0 ]; then
		echo "  $case: the finished clone still names the original's devices" >&2
		return 1
	fi
	return 0
}

mkdir -p "$work"
for c in "${cases[@]}"; do
	trial "$c" || status=1
done
exit $status
