#!/usr/bin/env bash
# The proofs of crates/skyzfs-proved (FIP-0001, docs/fip-0001-verus.md):
# get the pinned Verus release, and run it. The jobs `verify` and
# `proved-defects-shard` of ci.yml run this, and so can you, on an amd64
# Linux.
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
#                      apply it, require that the proof of each function it
#                      names fails, and of no other, and that each test it
#                      names fails, and take it back
#   verus.sh heads PATCH...
#                      check the patches' heads alone, with no verifier
#   verus.sh defects --shard K/N
#                      the same as `defects` for part K of N of the patches
#                      in the directory: of their names in byte order, the
#                      K-th and each N-th after it. Parts 1 to N hold each
#                      patch once. A part that does not exist, or that
#                      would hold no patch, is an error
#   verus.sh patches [--shard K/N]
#                      print the names of the patches that `defects` takes,
#                      with no verifier
#
# The head of a patch has a line `Proof: ` for each function whose proof
# fails, one line `Package: `, and a line `Test: ` for each test. Most name
# one function. A defect in the model, or in a constant, names each that
# rests on it: the code is proved to do what the model does. `Proof: none`
# is for a defect in code that has no theorem, and for nothing else: the
# patch may touch only the files in $unproved, and its tests alone must
# fail.
# `Test: none` is for a defect in the model of the cut state, in what its
# theorem takes for granted, or in what is stated of the cut state's code.
# None has code that runs, so no test can notice it: the patch may touch
# only one of $models, and the proof alone must fail.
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
# The files that a patch with no proof may touch. There are parts of
# src/state.rs and src/state/ that the verifier does not look at either,
# for now (TRUSTED.md): a defect there waits for the proof that is to
# notice it.
unproved="crates/skyzfs-proved/src/intent/format.rs"
# The files that are a model, or what is stated of it, and no code.
models="crates/skyzfs-proved/src/cuts/model.rs
crates/skyzfs-proved/src/cuts/spec.rs
crates/skyzfs-proved/src/state/spec.rs"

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

# The value of header $1 of patch $2, one line for each time it is there.
header() {
    local value
    value=$(sed -n "s/^$1: //p" "$2")
    [ -n "$value" ] || error "$2 has no line '$1: '"
    # A padded value would pass the checks below and be read as `none`.
    if grep -qE '^[[:space:]]|[[:space:]]$' <<<"$value"; then
        error "$2 has spaces around the value of '$1: '"
    fi
    echo "$value"
}

# Whether the proofs of $1, a function a line, fail and no other, or none is
# asked for.
proof_fails() {
    if [ "$1" = none ]; then
        echo "no proof is asked: $unproved has no theorem"
        return 0
    fi
    local function names=()
    while IFS= read -r function; do
        names+=(--must-fail "$function")
    done <<<"$1"
    prove "$tmp/report" 2>"$tmp/errors" || true
    python3 "$root/scripts/ci/verus_report.py" "${names[@]}" "$tmp/report" && return 0
    cat "$tmp/errors"
    return 1
}

# Read the head of patch $1 into proof, package, tests and touched, and
# stop where it asks for less than it may.
heads() {
    local patch=$1
    proof=$(header Proof "$patch") || exit 2
    package=$(header Package "$patch") || exit 2
    tests=$(header Test "$patch") || exit 2
    echo "== $(basename "$patch")"
    touched=$(git -C "$root" apply --numstat "$patch" | cut -f3 | sort -u)
    if [ "$proof" != none ] && grep -qx none <<<"$proof"; then
        error "$patch asks for no proof and for one"
    fi
    if [ "$proof" = none ] && [ "$touched" != "$unproved" ]; then
        error "$patch asks for no proof, and touches more than $unproved"
    fi
    if grep -qx none <<<"$tests" \
        && { [ "$tests" != none ] || [ "$(wc -l <<<"$touched")" -ne 1 ] \
            || ! grep -qxF "$touched" <<<"$models"; }; then
        error "$patch asks for no test, and touches more than one of:
$models"
    fi
    if [ "$proof $tests" = "none none" ]; then
        error "$patch asks for no proof and for no test"
    fi
}

defect() {
    local patch=$1 proof package tests test touched
    heads "$patch"
    git -C "$root" apply "$patch" || {
        echo "it no longer applies: write it again for the code as it is" >&2
        return 1
    }
    applied=$patch
    local ok=0
    proof_fails "$proof" || ok=1
    while IFS= read -r test; do
        if [ "$test" = none ]; then
            echo "no test is asked: $touched has no code that runs"
            continue
        fi
        (cd "$root" && cargo test --locked -p "$package" --lib "$test" -- --exact) >"$tmp/test" 2>&1 </dev/null || true
        if grep -qxF "test $test ... FAILED" "$tmp/test"; then
            echo "the test $test fails on it"
        else
            echo "the test $test does not fail on it" >&2
            tail -40 "$tmp/test" >&2
            ok=1
        fi
    done <<<"$tests"
    git -C "$root" apply -R "$patch"
    applied=""
    return "$ok"
}

# The names of the patches in the directory, a line each: all, or the part
# of them that $1 (K/N) says. Whoever calls this in $(...) must stop when it
# fails.
patches() {
    local all names part=1 of=1 i
    all=$(cd "$crate/defects" && printf '%s\n' *.patch | LC_ALL=C sort) \
        || error "no directory $crate/defects"
    [ "$all" != "*.patch" ] || error "no patch in $crate/defects"
    mapfile -t names <<<"$all"
    if [ $# -gt 0 ]; then
        [[ $1 =~ ^([1-9][0-9]{0,2})/([1-9][0-9]{0,2})$ ]] \
            || error "'$1' is not a part: say K/N, for example 1/4"
        part=${BASH_REMATCH[1]} of=${BASH_REMATCH[2]}
        [ "$part" -le "$of" ] || error "there is no part $part of $of"
        [ "$part" -le "${#names[@]}" ] \
            || error "part $1 would hold no patch: there are ${#names[@]}"
    fi
    for ((i = part - 1; i < ${#names[@]}; i += of)); do
        echo "${names[i]}"
    done
}

# Read the arguments `--shard K/N`, or none, and print the patches.
patches_asked() {
    case $#:${1:-} in
    0:) patches ;;
    2:--shard) patches "$2" ;;
    *) error "say --shard K/N, and name no patch beside it" ;;
    esac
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
    if [ "${1:-}" = --shard ]; then
        asked=$(patches_asked "$@") || exit 2
        mapfile -t names <<<"$asked"
        echo "part $2 of the patches: ${#names[@]} of them"
        set -- "${names[@]/#/$crate/defects/}"
    fi
    # Every named patch is there before the verifier is fetched, so a
    # mistyped argument, `PATCH --shard K/N` among them, costs nothing.
    for patch; do
        [ "$patch" != --shard ] || error "say --shard K/N, and name no patch beside it"
    done
    for patch; do
        [ -f "$patch" ] || error "no patch $patch"
    done
    get
    defects "$@"
    ;;
patches)
    shift
    patches_asked "$@"
    ;;
heads)
    # The checks of the patches' heads alone: no verifier is needed.
    shift
    for patch; do
        heads "$(realpath "$patch")"
    done
    ;;
*) error "say get, verify, defects, heads or patches (see the head of this file)" ;;
esac
