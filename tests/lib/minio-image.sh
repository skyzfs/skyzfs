#!/usr/bin/env bash
# Before a job starts MinIO: get the pinned MinIO image, by digest, from
# our copy on ghcr.io, else from Docker Hub, and tag it skyzfs-minio:pinned,
# the name every `docker run` of MinIO uses.
#
#   bash tests/lib/minio-image.sh
#
# On 2026-12-16 Docker Hub's token service failed and every job that
# pulled MinIO by tag failed with it (docs/skyzfs-ci-minio-mirror-plan.md).
# tests/lib/minio-image.env names the image: the copy, Docker Hub's name,
# the release tag (for people; never pulled) and the index digest. Every
# pull here is NAME@DIGEST, so Docker refuses bytes that are not the pin,
# and the same pin is the same image from either registry.
#
# What it does, in the manner of tests/lib/apt-fallback.sh:
# - If the local tag's RepoDigests already hold the pin, it pulls
#   nothing and says one line in the log ("present, nothing pulled").
#   The local tag alone is never trusted.
# - Else it pulls the copy, cut at MINIO_IMAGE_PULL_S (120 s). When the
#   copy answers it says one line in the log and nothing in the job's
#   summary.
# - When the copy fails, it pulls Docker Hub by the same digest, and on
#   success says so in the log, the job's summary and a notice: our copy
#   failed (gone, private, or ghcr.io down), which wants a look.
# - When neither gives the image, it tries each once more after
#   MINIO_IMAGE_RETRY_S (30 s), then sorts the errors: "manifest unknown"
#   or "not found" from both is "the pin is in neither registry"; a
#   pulled image whose RepoDigests lack the pin is "not the pinned
#   image"; anything else (auth, 429, 5xx, a name that does not resolve,
#   a timeout) is "a registry outage, not the change under test". Exit 2
#   either way, with each registry's first error line.
# - Exit 64: a pin that is not sha256: and 64 hex digits, or a setting
#   that is empty.
#
# It never runs `docker login`, never changes the daemon's configuration,
# never pulls by tag and never pushes. It adds one local tag, on a
# self-hosted runner too. An image that is pulled and then fails to serve
# is not hidden: the `docker run` and its health wait come after.
#
# Settings, for the test (tests/lib/test_minio_image.sh) and the canary:
#   MINIO_IMAGE_ENV      the pin file (default: minio-image.env beside this)
#   MINIO_IMAGE_COPY, MINIO_IMAGE_HUB, MINIO_IMAGE_DIGEST, MINIO_IMAGE_LOCAL
#                        override the pin file's values
#   MINIO_IMAGE_PULL_S   the limit on one pull, in seconds (120)
#   MINIO_IMAGE_RETRY_S  the wait before the second round, in seconds (30)
set -uo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
MINIO_IMAGE_ENV=${MINIO_IMAGE_ENV:-$HERE/minio-image.env}
PULL_S=${MINIO_IMAGE_PULL_S:-120}
RETRY_S=${MINIO_IMAGE_RETRY_S:-30}

say() { # to the log and to the job's summary
    echo "$*"
    [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n\n' "$*" >> "$GITHUB_STEP_SUMMARY"
}

# holds_pin REF: whether REF is a local image whose RepoDigests hold the
# pin (any name: the digest is the content's).
holds_pin() {
    local d
    while read -r d; do
        [ "${d##*@}" = "$MINIO_IMAGE_DIGEST" ] && return 0
    done < <(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$1" 2> /dev/null)
    return 1
}

# first_error FILE RC: the line of a failed pull's output that says why.
first_error() {
    local line
    line=$(grep -m1 -iE 'error|denied|unauthori|forbidden|not found|unknown|toomanyrequests|timeout|refused|no such host' "$1")
    [ -n "$line" ] || line=$(grep -v '^[[:space:]]*$' "$1" | tail -n 1)
    [ -n "$line" ] || line="exit $2 with no output"
    printf '%s' "$line"
}

# pull NAME: pull NAME@DIGEST and tag it; on failure set WHY (the first
# error line) and KIND (missing, mismatch or outage).
pull() {
    local ref=$1@$MINIO_IMAGE_DIGEST out rc=0
    out=$(mktemp) || { WHY="no temporary file"; KIND=outage; return 1; }
    timeout "$PULL_S" docker pull "$ref" > "$out" 2>&1 || rc=$?
    if [ "$rc" != 0 ]; then
        sed 's/^/  /' "$out"
        if [ "$rc" = 124 ]; then WHY="no answer in ${PULL_S} s"; else WHY=$(first_error "$out" "$rc"); fi
        if grep -qiE 'manifest unknown|not found' "$out"; then KIND=missing; else KIND=outage; fi
        rm -f "$out"
        return 1
    fi
    rm -f "$out"
    if ! holds_pin "$ref"; then
        WHY="pulled, but its RepoDigests do not hold $MINIO_IMAGE_DIGEST; not tagged"
        KIND=mismatch
        return 1
    fi
    if ! docker tag "$ref" "$MINIO_IMAGE_LOCAL" || ! holds_pin "$MINIO_IMAGE_LOCAL"; then
        WHY="pulled, but $MINIO_IMAGE_LOCAL could not be tagged to it"
        KIND=outage
        return 1
    fi
    return 0
}

main() {
    local copy hub digest local_ round why_copy="" why_hub="" kind_copy="" kind_hub=""
    copy=${MINIO_IMAGE_COPY:-}; hub=${MINIO_IMAGE_HUB:-}; digest=${MINIO_IMAGE_DIGEST:-}; local_=${MINIO_IMAGE_LOCAL:-}
    if [ ! -r "$MINIO_IMAGE_ENV" ]; then
        echo "minio-image: cannot read the pin file $MINIO_IMAGE_ENV" >&2
        return 64
    fi
    # shellcheck source=/dev/null  # the pin file (tests/lib/minio-image.env)
    . "$MINIO_IMAGE_ENV"
    MINIO_IMAGE_COPY=${copy:-${MINIO_IMAGE_COPY:-}}
    MINIO_IMAGE_HUB=${hub:-${MINIO_IMAGE_HUB:-}}
    MINIO_IMAGE_DIGEST=${digest:-${MINIO_IMAGE_DIGEST:-}}
    MINIO_IMAGE_LOCAL=${local_:-${MINIO_IMAGE_LOCAL:-}}
    if ! [[ $MINIO_IMAGE_DIGEST =~ ^sha256:[0-9a-f]{64}$ ]]; then
        echo "minio-image: the pin is not sha256: and 64 hex digits: '$MINIO_IMAGE_DIGEST'" >&2
        return 64
    fi
    if [ -z "$MINIO_IMAGE_COPY" ] || [ -z "$MINIO_IMAGE_HUB" ] || [ -z "$MINIO_IMAGE_LOCAL" ]; then
        echo "minio-image: a name is empty (copy '$MINIO_IMAGE_COPY', Docker Hub '$MINIO_IMAGE_HUB', local '$MINIO_IMAGE_LOCAL')" >&2
        return 64
    fi
    if ! command -v docker > /dev/null; then
        say "**MinIO image:** there is no docker on this machine; MinIO cannot be started."
        return 2
    fi
    if holds_pin "$MINIO_IMAGE_LOCAL"; then
        echo "minio-image: $MINIO_IMAGE_DIGEST present, nothing pulled"
        return 0
    fi
    for round in 1 2; do
        if [ "$round" = 2 ]; then
            echo "minio-image: neither registry gave the image; trying each once more in ${RETRY_S} s"
            sleep "$RETRY_S"
        fi
        if pull "$MINIO_IMAGE_COPY"; then
            echo "minio-image: $MINIO_IMAGE_COPY@$MINIO_IMAGE_DIGEST pulled from ${MINIO_IMAGE_COPY%%/*} (the copy) and tagged $MINIO_IMAGE_LOCAL"
            return 0
        fi
        why_copy=$WHY; kind_copy=$KIND
        echo "minio-image: the copy $MINIO_IMAGE_COPY@$MINIO_IMAGE_DIGEST could not be pulled: $why_copy"
        if pull "$MINIO_IMAGE_HUB"; then
            say "**MinIO image: Docker Hub is in use.** $MINIO_IMAGE_COPY@$MINIO_IMAGE_DIGEST could not be pulled ($why_copy), so this job runs the same image, by the same digest, from $MINIO_IMAGE_HUB (tagged $MINIO_IMAGE_LOCAL)."
            [ -z "${GITHUB_ACTIONS:-}" ] || echo "::notice title=MinIO image::the copy could not be pulled ($why_copy); the same digest came from $MINIO_IMAGE_HUB"
            return 0
        fi
        why_hub=$WHY; kind_hub=$KIND
        echo "minio-image: $MINIO_IMAGE_HUB@$MINIO_IMAGE_DIGEST could not be pulled: $why_hub"
    done
    local what
    if [ "$kind_copy" = missing ] && [ "$kind_hub" = missing ]; then
        what="the pin is in neither registry (in a pull request that moves the pin, that pull request's own error)"
    elif [ "$kind_copy" = mismatch ] || [ "$kind_hub" = mismatch ]; then
        what="a registry gave an image that is not the pinned one, and it was not used"
    else
        what="a registry outage, not the change under test"
    fi
    say "**MinIO image: not got, $what.** $MINIO_IMAGE_DIGEST, tried twice from each registry. $MINIO_IMAGE_COPY: $why_copy. $MINIO_IMAGE_HUB: $why_hub. MinIO cannot be started (exit 2)."
    [ -z "${GITHUB_ACTIONS:-}" ] || echo "::error title=MinIO image::not got, $what"
    return 2
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
