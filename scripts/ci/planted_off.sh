#!/usr/bin/env bash
# No program is built with the defects that the tests plant inside the cut
# state (crates/skyzfs-proved/src/state/planted.rs, FIP-0001): the feature
# `planted-defects` is off in every package's default build. The jobs
# `lint` of ci.yml and skyzfs-ci.yml run this; it asks Cargo and builds
# nothing.
#
# Two things are looked at, each a build that leaves out the
# dev-dependencies, which turn the feature on for the tests: the workspace
# as a whole, and the daemon alone. The control is the daemon that the
# rigs build (`--features test-hooks`): it must have the feature, or this
# script no longer sees it.
#
# Exit 1: a build has the feature, or the control has not. Exit 2: Cargo
# did not answer.
set -euo pipefail

cd "$(dirname "$0")/../.."

# The features of skyzfs-proved in the build that the arguments name, one
# line for each set of them.
features() {
    local tree
    tree=$(cargo tree --locked -e no-dev --prefix none -f '{p}|{f}' "$@") || exit 2
    sed -n 's/^skyzfs-proved v[^|]*|\([^ ]*\).*$/<\1>/p' <<<"$tree" | sort -u
}

planted() {
    grep -qE '[<,]planted-defects[,>]' <<<"$1"
}

status=0
for build in --workspace "-p skyzfsd"; do
    # shellcheck disable=SC2086  # two words
    had=$(features $build)
    if [ -z "$had" ]; then
        echo "planted_off.sh: skyzfs-proved is not in the build of $build" >&2
        status=1
    elif planted "$had"; then
        echo "planted_off.sh: the build of $build has skyzfs-proved with planted-defects: $had" >&2
        status=1
    else
        echo "$build: nothing planted"
    fi
done
had=$(features -p skyzfsd --features test-hooks)
if planted "$had"; then
    echo "-p skyzfsd --features test-hooks: planted, as the rigs need it"
else
    echo "planted_off.sh: the rigs' build of skyzfsd has no planted-defects: ${had:-no skyzfs-proved}" >&2
    status=1
fi
exit "$status"
