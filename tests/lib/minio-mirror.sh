#!/usr/bin/env bash
# The mirror of the MinIO image: copy the pinned image to our own
# registry, byte for byte, and check the copy
# (docs/skyzfs-ci-minio-mirror-plan.md, sections 2 and 4). Run by
# .github/workflows/skyzfs-minio-mirror.yml, by dispatch only.
#
#   bash tests/lib/minio-mirror.sh copy   the job that pushes (amd64)
#   bash tests/lib/minio-mirror.sh pull   one job per architecture, with
#                                         no credentials of any kind
#
# tests/lib/minio-image.env names the image: the copy, Docker Hub's
# name, the release tag and the index digest (the pin). skopeo alone
# copies and checks, so nothing is copied by one tool and checked by
# another. Every check hashes the bytes the registry gives
# (`skopeo inspect --raw`) with sha256sum and holds them against a
# digest; a check that cannot be read fails.
#
# copy:
#   - `skopeo --version` first. With no skopeo it installs it with apt,
#     after tests/lib/apt-fallback.sh; when that fails it stops before
#     copying anything (exit 2).
#   - Logs in to the copy's registry with GITHUB_TOKEN (given as
#     MINIO_MIRROR_TOKEN, read from standard input, never on a command
#     line, and out of the environment before skopeo is installed)
#     into an auth file of its own, used for the push and for the
#     checks (c) and (d) (the package may not be public yet), then
#     deleted. Docker Hub is read with no credentials.
#   - (b) The copy is tagged with the release tag, so that no cleanup
#     of untagged versions removes it. A release tag is never moved:
#     when the copy's tag already names another digest, or cannot be
#     read for another reason than its absence (manifest unknown, name
#     unknown, not found), it stops (exit 1); when it names the pin
#     nothing is copied again and the checks run.
#   - (a) `skopeo copy --all --preserve-digests` from
#     docker.io/...@PIN, never from the tag: every instance,
#     attestations included, and skopeo fails rather than re-encode.
#   - (c) sha256sum of `skopeo inspect --raw` of the copy's tag is the
#     pin; the index must name linux/amd64 and linux/arm64.
#   - (d) each manifest the index names, read from the copy by its
#     digest, hashes to that digest.
#   - Then, for people, nothing judged: the image's labels and the
#     config's history for linux/amd64 and linux/arm64, and what the
#     release tag names at Docker Hub now (a notice when it moved; the
#     pin is not changed by it).
#   Exit 0: the copy is pushed and (c) and (d) pass. 1: the copy failed
#   or a check did not hold. 2: stopped before copying (no skopeo, no
#   token, the login refused). 64: a setting that is not well formed.
#
# pull (e): with no login and `--no-creds`, it reads the copy's index
# by the pin and hashes it, then pulls this machine's instance
# (`skopeo copy ... dir:`) and hashes its manifest against the digest
# the index gives for linux/ARCH. Exit 0 when both hold. When the
# registry refuses the anonymous read of the index (denied,
# unauthorized, 401, 403) the package is not public yet: making it public is a step of the
# organization's owner that no workflow can take, so the job says
# VISIBILITY PENDING in its summary and a warning, and exits 0: the
# copy was pushed and checked by the job copy. Visibility is the
# whole package's, so a refusal after the index was read (a blob, a
# local "permission denied") is a failure. Any other failure (a
# digest that does not hold, an architecture the index lacks, a
# registry error, a name that does not resolve) is exit 1; no skopeo,
# exit 2; a bad setting, 64.
#
# Moving the pin: dispatch the workflow with the new digest and its new
# release tag (both, or neither), then a pull request changes the pin
# file.
#
# Settings (the test is tests/lib/test_minio_mirror.sh):
#   MINIO_IMAGE_ENV        the pin file (default: minio-image.env beside this)
#   MINIO_IMAGE_COPY, MINIO_IMAGE_HUB, MINIO_IMAGE_DIGEST, MINIO_IMAGE_TAG
#                          override the pin file's values when not empty
#   MINIO_MIRROR_DRIFT_TAG the tag asked about at Docker Hub (default:
#                          the release tag)
#   MINIO_MIRROR_USER, MINIO_MIRROR_TOKEN
#                          the copy's login (copy only)
#   MINIO_MIRROR_ARCH      the architecture pulled (pull; default: this
#                          machine's)
#   MINIO_MIRROR_INSTALL   the command that installs skopeo (default:
#                          apt-fallback.sh, then apt-get)
set -uo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
MINIO_IMAGE_ENV=${MINIO_IMAGE_ENV:-$HERE/minio-image.env}
INSTALL_DEFAULT="bash '$HERE/apt-fallback.sh' && sudo apt-get update -q && sudo apt-get install -y --no-install-recommends skopeo"

say() { # to the log and to the job's summary
    echo "$*"
    [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n\n' "$*" >> "$GITHUB_STEP_SUMMARY"
}
summary() { # to the job's summary only (tables)
    [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n' "$*" >> "$GITHUB_STEP_SUMMARY"
}
annotate() { # LEVEL TITLE TEXT
    [ -z "${GITHUB_ACTIONS:-}" ] || echo "::$1 title=$2::$3"
}

# load: the pin file and its overrides; 64 when one is not well formed.
load() {
    local copy=${MINIO_IMAGE_COPY:-} hub=${MINIO_IMAGE_HUB:-} digest=${MINIO_IMAGE_DIGEST:-} tag=${MINIO_IMAGE_TAG:-}
    if [ ! -r "$MINIO_IMAGE_ENV" ]; then
        echo "minio-mirror: cannot read the pin file $MINIO_IMAGE_ENV" >&2
        return 64
    fi
    # shellcheck source=/dev/null  # the pin file (tests/lib/minio-image.env)
    . "$MINIO_IMAGE_ENV"
    local file_digest=${MINIO_IMAGE_DIGEST:-} file_tag=${MINIO_IMAGE_TAG:-}
    COPY=${copy:-${MINIO_IMAGE_COPY:-}}
    HUB=${hub:-${MINIO_IMAGE_HUB:-}}
    PIN=${digest:-$file_digest}
    TAG=${tag:-$file_tag}
    DRIFT_TAG=${MINIO_MIRROR_DRIFT_TAG:-$TAG}
    if ! [[ $PIN =~ ^sha256:[0-9a-f]{64}$ ]]; then
        echo "minio-mirror: the pin is not sha256: and 64 hex digits: '$PIN'" >&2
        return 64
    fi
    local t
    for t in "$TAG" "$DRIFT_TAG"; do
        if ! [[ $t =~ ^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$ ]]; then
            echo "minio-mirror: not a tag: '$t'" >&2
            return 64
        fi
    done
    for t in "$COPY" "$HUB"; do
        if ! [[ $t =~ ^[a-z0-9][a-z0-9.-]*(/[a-z0-9][a-z0-9._-]*)+$ ]]; then
            echo "minio-mirror: not an image name with its registry: '$t'" >&2
            return 64
        fi
    done
    if [ "$PIN" != "$file_digest" ] && [ "$TAG" = "$file_tag" ]; then
        echo "minio-mirror: a new digest ($PIN) needs its own release tag; the tag $TAG names $file_digest" >&2
        return 64
    fi
    REGISTRY=${COPY%%/*}
    return 0
}

# need_skopeo WHAT: skopeo is here, or is installed; 2 when it is not.
need_skopeo() {
    local v rc=0
    if v=$(skopeo --version 2>&1); then
        echo "minio-mirror: $v"
        return 0
    fi
    echo "minio-mirror: no skopeo on this machine ($v); installing it"
    bash -c "${MINIO_MIRROR_INSTALL:-$INSTALL_DEFAULT}" || rc=$?
    if [ "$rc" = 0 ] && v=$(skopeo --version 2>&1); then
        echo "minio-mirror: $v (installed)"
        return 0
    fi
    say "**MinIO mirror: stopped before $1 anything.** skopeo is not on this machine and could not be installed (install exit $rc; ${v:-no output}). Nothing was copied or pulled (exit 2)."
    annotate error "MinIO mirror" "no skopeo; stopped before $1 anything"
    return 2
}

first_error() { # FILE: the line that says why
    local line
    line=$(grep -m1 -iE 'error|denied|unauthori|forbidden|not found|unknown|toomanyrequests|timeout|refused|no such host' "$1")
    [ -n "$line" ] || line=$(grep -v '^[[:space:]]*$' "$1" | tail -n 1)
    [ -n "$line" ] || line="no output"
    printf '%s' "$line"
}

hash_of() { printf 'sha256:%s' "$(sha256sum < "$1" | cut -d' ' -f1)"; }

# raw REF OUT [OPTION...]: `skopeo inspect --raw` of REF into OUT; on
# failure WHY is the first error line and $W/err the whole error.
raw() {
    local ref=$1 out=$2; shift 2
    if ! skopeo inspect --raw "$@" "docker://$ref" > "$out" 2> "$W/err"; then
        sed 's/^/  /' "$W/err"
        WHY=$(first_error "$W/err")
        return 1
    fi
    return 0
}

# children INDEX: one line per manifest the index names, "DIGEST
# OS/ARCH[/VARIANT] KIND", KIND "image" or the reference type of an
# attestation. Exit 3 when INDEX is not an index.
children() {
    python3 - "$1" << 'PY'
import json, sys
try:
    with open(sys.argv[1], 'rb') as fh:
        d = json.load(fh)
except ValueError:
    sys.exit(3)
if not isinstance(d, dict) or not isinstance(d.get('manifests'), list) or not d['manifests']:
    sys.exit(3)
for m in d['manifests']:
    p = m.get('platform') or {}
    plat = f"{p.get('os', '?')}/{p.get('architecture', '?')}" + (f"/{p['variant']}" if p.get('variant') else '')
    kind = (m.get('annotations') or {}).get('vnd.docker.reference.type', 'image').replace(' ', '_')
    print(m.get('digest', '?'), plat, kind or 'image')
PY
}

# for_arch LIST ARCH: the digest of the linux/ARCH image in LIST.
for_arch() {
    awk -v a="linux/$2" '$3 == "image" && ($2 == a || index($2, a "/") == 1) { print $1; exit }' "$1"
}

# described CONFIG ARCH: the labels and the history of a config, as
# markdown, for people; nothing is judged.
described() {
    python3 - "$1" "$2" << 'PY'
import json, sys
def cell(v):
    return str(v).replace('\\', '\\\\').replace('|', '\\|').replace('`', "'").replace('\n', ' ')[:300]
with open(sys.argv[1], 'rb') as fh:
    c = json.load(fh)
labels = (c.get('config') or {}).get('Labels') or {}
print(f'#### linux/{sys.argv[2]}: the image\'s labels')
print()
print('| label | value |')
print('|---|---|')
first = ('org.opencontainers.image.source', 'org.opencontainers.image.revision', 'org.opencontainers.image.licenses')
for k in first:
    print(f'| {cell(k)} | {cell(labels[k]) if k in labels else "(absent)"} |')
for k in sorted(labels):
    if k not in first:
        print(f'| {cell(k)} | {cell(labels[k])} |')
hist = c.get('history') or []
diff_ids = (c.get('rootfs') or {}).get('diff_ids') or []
print()
print(f'#### linux/{sys.argv[2]}: the config\'s history ({len(hist)} steps, {len(diff_ids)} layers)')
print()
print('| created | layer | created by |')
print('|---|---|---|')
for h in hist:
    print(f'| {cell(h.get("created", ""))} | {"no" if h.get("empty_layer") else "yes"} | {cell(h.get("created_by", ""))} |')
PY
}

cmd_copy() {
    local rc token=${MINIO_MIRROR_TOKEN:-}
    # The token leaves the environment before anything else runs (the
    # install of skopeo included); only the login reads it.
    unset MINIO_MIRROR_TOKEN
    load || return
    need_skopeo copying || return
    if [ -z "$token" ] || [ -z "${MINIO_MIRROR_USER:-}" ]; then
        say "**MinIO mirror: stopped before copying anything.** No token or user to log in to $REGISTRY with (MINIO_MIRROR_TOKEN, MINIO_MIRROR_USER). Nothing was copied (exit 2)."
        return 2
    fi
    local auth=$W/auth.json src="$HUB@$PIN" dst="$COPY:$TAG" copied=no d
    if ! printf '%s' "$token" | skopeo login --authfile "$auth" --username "$MINIO_MIRROR_USER" --password-stdin "$REGISTRY" > "$W/login" 2>&1; then
        say "**MinIO mirror: stopped before copying anything.** The login to $REGISTRY was refused ($(first_error "$W/login")). Nothing was copied (exit 2)."
        annotate error "MinIO mirror" "the login to $REGISTRY was refused"
        return 2
    fi
    token=""
    summary "### MinIO mirror: $COPY:$TAG"
    summary ""
    summary "Pin \`$PIN\` (tests/lib/minio-image.env unless the dispatch gave another)."
    summary ""

    # (b) a release tag is never moved.
    if raw "$dst" "$W/before" --authfile "$auth"; then
        d=$(hash_of "$W/before")
        if [ "$d" != "$PIN" ]; then
            say "**MinIO mirror: not copied.** The copy's tag $dst already names $d, not the pin $PIN. A release tag is never moved; a new pin comes with its own release tag (exit 1)."
            annotate error "MinIO mirror" "$dst names $d, not the pin"
            return 1
        fi
        echo "minio-mirror: $dst already names the pin; not copied again, checked"
        copied="already there"
    elif absent "$W/err"; then
        echo "minio-mirror: $dst is not there yet ($WHY)"
    else
        say "**MinIO mirror: not copied.** What $dst names could not be read ($WHY), and a release tag is never moved, so nothing is copied on an error that does not say the tag is absent (exit 1)."
        annotate error "MinIO mirror" "what $dst names could not be read; not copied"
        return 1
    fi
    # (a) the copy, from the digest, every instance, byte for byte.
    if [ "$copied" = no ]; then
        echo "minio-mirror: copying docker://$src to docker://$dst"
        if ! skopeo copy --all --preserve-digests --src-no-creds --dest-authfile "$auth" \
            "docker://$src" "docker://$dst" > "$W/copy" 2>&1; then
            sed 's/^/  /' "$W/copy"
            say "**MinIO mirror: the copy failed.** skopeo copy --all --preserve-digests docker://$src docker://$dst: $(first_error "$W/copy") (exit 1)."
            annotate error "MinIO mirror" "the copy failed"
            return 1
        fi
        copied=yes
    fi
    # (c) the copy's index is the pin.
    if ! raw "$dst" "$W/index" --authfile "$auth"; then
        say "**MinIO mirror: check (c) failed.** The copy's index could not be read back ($WHY) (exit 1)."
        annotate error "MinIO mirror" "check (c): the index could not be read"
        return 1
    fi
    d=$(hash_of "$W/index")
    if [ "$d" != "$PIN" ]; then
        say "**MinIO mirror: check (c) failed.** The copy's index hashes to $d, not the pin $PIN: its bytes are not Docker Hub's (exit 1)."
        annotate error "MinIO mirror" "check (c): the index is not the pin"
        return 1
    fi
    rc=0; children "$W/index" > "$W/children" || rc=$?
    if [ "$rc" != 0 ]; then
        say "**MinIO mirror: check (c) failed.** The pin's bytes are not an index of manifests (exit 1)."
        return 1
    fi
    local a
    for a in amd64 arm64; do
        if [ -z "$(for_arch "$W/children" "$a")" ]; then
            say "**MinIO mirror: check (c) failed.** The index names no linux/$a image; the arm64 and amd64 rigs need both (exit 1)."
            return 1
        fi
    done
    # (d) every manifest the index names.
    local child plat kind n=0 bad=0 rows=""
    while read -r child plat kind; do
        n=$((n + 1))
        if ! [[ $child =~ ^sha256:[0-9a-f]{64}$ ]]; then
            rows+="| $plat | $kind | \`$child\` | not a digest |"$'\n'; bad=$((bad + 1)); continue
        fi
        if ! raw "$COPY@$child" "$W/child" --authfile "$auth"; then
            rows+="| $plat | $kind | \`$child\` | not read: $WHY |"$'\n'; bad=$((bad + 1)); continue
        fi
        d=$(hash_of "$W/child")
        if [ "$d" = "$child" ]; then
            rows+="| $plat | $kind | \`$child\` | holds |"$'\n'
        else
            rows+="| $plat | $kind | \`$child\` | hashes to \`$d\` |"$'\n'; bad=$((bad + 1))
        fi
    done < "$W/children"
    summary "| check | result |"
    summary "|---|---|"
    summary "| (a) copy from \`$HUB@$PIN\` (--all --preserve-digests) | $copied |"
    summary "| (b) release tag \`$TAG\` | names the pin |"
    summary "| (c) the copy's index hashes to the pin | holds |"
    summary "| (d) the manifests the index names | $((n - bad)) of $n hold |"
    summary ""
    summary "| platform | kind | digest | (d) |"
    summary "|---|---|---|---|"
    summary "${rows%$'\n'}"
    summary ""
    printf '%s' "$rows"
    if [ "$bad" != 0 ]; then
        say "**MinIO mirror: check (d) failed.** $bad of $n manifests the index names do not hold in the copy (exit 1)."
        annotate error "MinIO mirror" "check (d): $bad of $n manifests do not hold"
        return 1
    fi

    # For people: the labels and the history, and the tag at Docker Hub.
    for a in amd64 arm64; do
        if skopeo --override-os linux --override-arch "$a" inspect --config --authfile "$auth" "docker://$COPY@$PIN" > "$W/config.$a" 2> "$W/err" \
            && described "$W/config.$a" "$a" > "$W/labels.$a" 2> "$W/err"; then
            cat "$W/labels.$a"
            summary "$(cat "$W/labels.$a")"
            summary ""
        else
            say "The labels of linux/$a could not be read ($(first_error "$W/err")); nothing is judged by them."
        fi
    done
    if raw "$HUB:$DRIFT_TAG" "$W/drift" --no-creds; then
        d=$(hash_of "$W/drift")
        if [ "$d" = "$PIN" ]; then
            say "Docker Hub: $HUB:$DRIFT_TAG names the pin $PIN, as when it was pinned."
        else
            say "**Docker Hub: the tag moved.** $HUB:$DRIFT_TAG names $d now, not the pin $PIN. Nothing in CI changes (every pull is by the pin); a pull request that moves the pin is a decision of its own."
            annotate notice "MinIO tag moved" "$HUB:$DRIFT_TAG names $d now, not the pin"
        fi
    else
        say "Docker Hub: what $HUB:$DRIFT_TAG names now could not be read ($WHY); nothing is judged by it."
    fi
    say "**MinIO mirror: the copy is pushed and checked.** $dst names $PIN, its index and its $n manifests hash to their digests. The anonymous pulls (e) are the jobs that follow."
    return 0
}

# absent FILE: whether an error says the reference is not in the registry.
absent() {
    grep -qiE 'manifest unknown|name unknown|not found' "$1"
}

# denied FILE: whether an error says the anonymous read was refused.
denied() {
    grep -qiE 'denied|unauthori[sz]ed|authentication required|forbidden|(^|[^0-9])40[13]([^0-9]|$)' "$1"
}

pull_failed() { # CHECK WHY: the verdict of a failed anonymous read
    # Visibility is the whole package's: only a refusal of the first read,
    # the index, says it is not public. After the index was read with no
    # login, a refusal (a blob refused, a local "permission denied") is a
    # failure like any other.
    if [ "$1" = "the index" ] && denied "$W/err"; then
        say "**VISIBILITY PENDING: the package is not public yet: the org owner must make $COPY public.** An anonymous read on linux/$ARCH was refused at $1 ($2). The copy itself was pushed and checked by the job copy; dispatch this workflow again once the package is public (exit 0)."
        annotate warning "VISIBILITY PENDING" "the package is not public yet: the org owner must make $COPY public"
        return 0
    fi
    say "**MinIO mirror: the anonymous pull on linux/$ARCH failed** at $1: $2 (exit 1)."
    annotate error "MinIO mirror" "the anonymous pull on linux/$ARCH failed at $1"
    return 1
}

cmd_pull() {
    load || return
    case ${MINIO_MIRROR_ARCH:-$(uname -m)} in
        x86_64 | amd64) ARCH=amd64 ;;
        aarch64 | arm64) ARCH=arm64 ;;
        *)
            echo "minio-mirror: an architecture the image does not have: ${MINIO_MIRROR_ARCH:-$(uname -m)}" >&2
            return 64
            ;;
    esac
    need_skopeo pulling || return
    local d child
    # (e) with no credentials of any kind: the index, then this machine's image.
    if ! raw "$COPY@$PIN" "$W/index" --no-creds; then
        pull_failed "the index" "$WHY"
        return
    fi
    d=$(hash_of "$W/index")
    if [ "$d" != "$PIN" ]; then
        say "**MinIO mirror: the anonymous pull on linux/$ARCH failed.** The index read with no login hashes to $d, not the pin $PIN (exit 1)."
        return 1
    fi
    if ! children "$W/index" > "$W/children" || [ -z "$(for_arch "$W/children" "$ARCH")" ]; then
        say "**MinIO mirror: the anonymous pull on linux/$ARCH failed.** The index names no linux/$ARCH image (exit 1)."
        return 1
    fi
    child=$(for_arch "$W/children" "$ARCH")
    if ! skopeo --override-os linux --override-arch "$ARCH" copy --src-no-creds \
        "docker://$COPY@$PIN" "dir:$W/image" > "$W/out" 2> "$W/err"; then
        sed 's/^/  /' "$W/err"
        pull_failed "the image" "$(first_error "$W/err")"
        return
    fi
    if [ ! -f "$W/image/manifest.json" ]; then
        say "**MinIO mirror: the anonymous pull on linux/$ARCH failed.** skopeo wrote no manifest (exit 1)."
        return 1
    fi
    d=$(hash_of "$W/image/manifest.json")
    if [ "$d" != "$child" ]; then
        say "**MinIO mirror: the anonymous pull on linux/$ARCH failed.** The image pulled hashes to $d, not $child, the index's linux/$ARCH (exit 1)."
        return 1
    fi
    say "**MinIO mirror: the anonymous pull on linux/$ARCH holds.** $COPY@$PIN read with no login; its linux/$ARCH image $child pulled and hashed (exit 0)."
    return 0
}

main() {
    case ${1:-} in
        copy | pull) ;;
        *)
            echo "usage: minio-mirror.sh copy|pull" >&2
            return 64
            ;;
    esac
    W=$(mktemp -d) || return 2
    trap 'rm -rf "$W"' EXIT
    "cmd_$1"
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
