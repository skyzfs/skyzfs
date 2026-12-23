#!/usr/bin/env bash
# The proofs of crates/skyzfs-proved (FIP-0001, docs/fip-0001-verus.md):
# get the pinned Verus release, and run it. The jobs `verify` and
# `proved-defects` of ci.yml run this, and so can you, on an amd64 Linux.
#
#   verus.sh get       download the release named in verus-pin.env, check
#                      its SHA-256 and that Z3, Rust and vstd are those
#                      of the pin
#   verus.sh verify    get, then prove the crate: nothing assumed
#                      (--no-cheating), code outside the verus! macro
#                      included, no function over 10 s
#   verus.sh defects [PATCH...]
#                      get, then for each patch in
#                      crates/skyzfs-proved/defects (or for those named)
#                      apply it, require that the proof of the function it
#                      names fails and that the test it names fails, and
#                      take it back
#
# A patch is a control only if the same edit in the right order, or with
# the right value, is still proved. Otherwise the proof fails because the
# edit took a step away from it, and says nothing of the defect. Whoever
# writes a patch tries that, and says in its head what was proved. The
# least edit is best: one line moved.
#
# VERUS_HOME: where the release is kept (default: target/verus in the
# tree). Exit 1: the proofs or a defect are not as they must be; exit 2:
# the release could not be had, or is not the pinned one.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
crate=$root/crates/skyzfs-proved
# shellcheck source=/dev/null  # the pin file
. "$crate/verus-pin.env"
home=${VERUS_HOME:-$root/target/verus}
verus=$home/$VERUS_VERSION/verus-x86-linux
tmp=$(mktemp -d)
applied=""

clean_up() {
    if [ -n "$applied" ]; then
        git -C "$root" apply -R "$applied"
    fi
    rm -rf "$tmp"
}
trap clean_up EXIT

error() {
    echo "verus.sh: $1" >&2
    exit 2
}

# Say that $1 is $3, as the pin has it, or stop.
must_be() {
    [ "$2" = "$3" ] || error "$1 is '$2', and the pin says '$3'"
}

get() {
    if [ ! -x "$verus/cargo-verus" ]; then
        curl --proto '=https' --proto-redir '=https' -fsSL --retry 3 \
            -o "$tmp/verus.zip" "$VERUS_URL" || error "no download of $VERUS_URL"
        echo "$VERUS_SHA256  $tmp/verus.zip" | sha256sum -c - >&2 \
            || error "the release's SHA-256 is not the pinned one"
        mkdir -p "$home"
        unzip -q "$tmp/verus.zip" -d "$tmp/verus"
        rm -rf "${home:?}/$VERUS_VERSION"
        mv "$tmp/verus" "$home/$VERUS_VERSION"
    fi
    rustup toolchain install "$VERUS_RUST" --profile minimal --no-self-update >&2 \
        || error "no Rust $VERUS_RUST"
    local said
    said=$(RUSTUP_TOOLCHAIN=$VERUS_RUST "$verus/verus" --version)
    must_be "Verus" "$(sed -n 's/^ *Version: //p' <<<"$said")" "$VERUS_VERSION"
    said=$("$verus/z3" --version)
    must_be "Z3" "$(sed -n 's/^Z3 version \([0-9.]*\).*/\1/p' <<<"$said")" "$VERUS_Z3"
    must_be "vstd in Cargo.toml" \
        "$(sed -n 's/^vstd = "=\(.*\)"$/\1/p' "$crate/Cargo.toml")" "$VERUS_VSTD"
    must_be "vstd in Cargo.lock" \
        "$(sed -n '/^name = "vstd"$/{n;s/^version = "\(.*\)"$/\1/p}' "$root/Cargo.lock")" "$VERUS_VSTD"
}

# Prove the crate; the verifier's report goes to $1. `focus` and not
# `verify`: `verify` gives vstd our options too, and vstd refuses
# --no-cheating.
prove() {
    # Cargo keeps a result only while no source has changed; what an
    # interrupted run left must not count.
    touch "$crate/src/lib.rs"
    (
        cd "$root"
        PATH=$verus:$PATH RUSTUP_TOOLCHAIN=$VERUS_RUST cargo verus focus --locked \
            --target-dir "$root/target/verus-build" -p skyzfs-proved -- \
            --no-cheating --no-external-by-default --time-expanded --output-json
    ) >"$1"
}

verify() {
    local status=0
    prove "$tmp/report" || status=$?
    python3 "$root/scripts/ci/verus_report.py" --max-seconds 10 "$tmp/report"
    [ "$status" -eq 0 ] || exit 1
}

# The value of header $1 of patch $2.
header() {
    local value
    value=$(sed -n "s/^$1: //p" "$2")
    [ -n "$value" ] || error "$2 has no line '$1: '"
    echo "$value"
}

defect() {
    local patch=$1 proof package test
    proof=$(header Proof "$patch") || exit 2
    package=$(header Package "$patch") || exit 2
    test=$(header Test "$patch") || exit 2
    echo "== $(basename "$patch")"
    git -C "$root" apply "$patch" || {
        echo "it no longer applies: write it again for the code as it is" >&2
        return 1
    }
    applied=$patch
    local ok=0
    prove "$tmp/report" 2>"$tmp/errors" || true
    if ! python3 "$root/scripts/ci/verus_report.py" --must-fail "$proof" "$tmp/report"; then
        cat "$tmp/errors"
        ok=1
    fi
    (cd "$root" && cargo test --locked -p "$package" --lib "$test" -- --exact) >"$tmp/test" 2>&1 || true
    if grep -qxF "test $test ... FAILED" "$tmp/test"; then
        echo "the test $test fails on it"
    else
        echo "the test $test does not fail on it" >&2
        tail -40 "$tmp/test" >&2
        ok=1
    fi
    git -C "$root" apply -R "$patch"
    applied=""
    return "$ok"
}

defects() {
    local status=0 patch
    [ $# -gt 0 ] || set -- "$crate"/defects/*.patch
    for patch; do
        [ -f "$patch" ] || error "no patch $patch"
        defect "$(realpath "$patch")" || status=1
    done
    exit "$status"
}

case ${1:-} in
get) get ;;
verify)
    get
    verify
    ;;
defects)
    shift
    get
    defects "$@"
    ;;
*) error "say get, verify or defects (see the head of this file)" ;;
esac
