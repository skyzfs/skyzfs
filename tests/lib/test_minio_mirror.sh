#!/bin/bash
# Tests of tests/lib/minio-mirror.sh, with no network and no registry: a
# stand-in `skopeo` first on PATH logs every call and serves manifests
# from files, one per reference, as a registry would; sha256sum is the
# real one, so every digest here is the hash of the bytes served.
# Run: bash tests/lib/test_minio_mirror.sh
HERE=$(cd "$(dirname "$0")" && pwd)
S=$HERE/minio-mirror.sh
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
fails=0
is() { if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi; }
has() { case $2 in *"$3"*) echo "ok   $1" ;; *) echo "FAIL $1: '$3' is not in '$2'"; fails=$((fails + 1)) ;; esac; }
hasnt() { case $2 in *"$3"*) echo "FAIL $1: '$3' is in '$2'"; fails=$((fails + 1)) ;; *) echo "ok   $1" ;; esac; }

COPY=ghcr.example/skyzfs/minio
HUB=hub.example/upstream/minio
TAG=RELEASE.2026-08-04T00-00-00Z
TOKEN=tok-$RANDOM-secret
key() { printf '%s' "$1" | tr '/:@' '___'; }
sha() { printf 'sha256:%s' "$(printf '%s' "$1" | sha256sum | cut -d' ' -f1)"; }

# The image: two images and two attestations under one index, and a
# config per architecture with labels.
mkdir "$T/fixture"
AMD='{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{"digest":"sha256:a1"}}'
ARM='{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{"digest":"sha256:a2"}}'
AT1='{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{"digest":"sha256:a3"}}'
AT2='{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{"digest":"sha256:a4"}}'
index() { # MANIFEST PLATFORM ...: an index of those
    local out='{"schemaVersion":2,"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[' sep=""
    while [ $# -gt 0 ]; do
        local m=$1 p=$2 os arch ann=""; shift 2
        os=${p%%/*}; arch=${p#*/}
        [ "$p" != unknown/unknown ] || ann=',"annotations":{"vnd.docker.reference.type":"attestation-manifest"}'
        out+="$sep{\"mediaType\":\"application/vnd.oci.image.manifest.v1+json\",\"digest\":\"$(sha "$m")\",\"size\":${#m},\"platform\":{\"architecture\":\"$arch\",\"os\":\"$os\"}$ann}"
        sep=,
    done
    printf '%s]}' "$out"
}
INDEX=$(index "$AMD" linux/amd64 "$ARM" linux/arm64 "$AT1" unknown/unknown "$AT2" unknown/unknown)
PIN=$(sha "$INDEX")
NOARM=$(index "$AMD" linux/amd64 "$AT1" unknown/unknown)
NOARM_PIN=$(sha "$NOARM")
MOVED=$(index "$ARM" linux/arm64 "$AMD" linux/amd64)
config() { printf '{"architecture":"%s","os":"linux","config":{"Labels":{"org.opencontainers.image.source":"https://example.invalid/fork","org.opencontainers.image.revision":"abc123","org.opencontainers.image.licenses":"AGPL-3.0","name":"base | micro"}},"history":[{"created":"2026-08-04T00:00:00Z","created_by":"COPY minio /usr/bin/"}],"rootfs":{"type":"layers","diff_ids":["sha256:1"]}}' "$1"; }

# The stand-in. A reference is a file in $REG named by key(REF); key(REF).err
# makes a read of it fail with that text. FAKE_ANON is what the copy's
# registry answers any read with no credentials (empty: it answers);
# FAKE_ANON_PULL the same for the image pull alone. FAKE_MANGLE (index or
# child) makes the push re-encode what it writes; FAKE_COPY_ERR fails it.
# FAKE_PULL_MANGLE changes the manifest of an anonymous pull.
mkdir "$T/bin" "$T/reg"
cat > "$T/bin/skopeo" << 'SKOPEO'
#!/bin/bash
echo "$*" >> "$CALLS"
key() { printf '%s' "$1" | tr '/:@' '___'; }
arch=""
while [[ ${1:-} == --override-* ]]; do [ "$1" != --override-arch ] || arch=$2; shift 2; done
cmd=${1:-}; shift
authfile=""; anon=no; prev=""
for a in "$@"; do
    case $prev in --authfile | --dest-authfile) authfile=$a ;; esac
    case $a in --no-creds | --src-no-creds) anon=yes ;; esac
    prev=$a
done
serve() { # REF: its bytes, or a registry's error
    local k; k=$(key "$1")
    if [ -f "$REG/$k.err" ]; then cat "$REG/$k.err" >&2; exit 1; fi
    if [ -f "$REG/$k" ]; then cat "$REG/$k"; return 0; fi
    echo "time=x level=fatal msg=\"Error parsing image name: reading manifest in $1: manifest unknown\"" >&2; exit 1
}
case $cmd in
    --version) echo "skopeo version 1.13.3"; exit 0 ;;
    login)
        pw=$(cat)
        if [ -n "${FAKE_LOGIN_FAIL:-}" ]; then echo "Error: logging into \"${*: -1}\": invalid username/password" >&2; exit 1; fi
        [ "$pw" = "$FAKE_TOKEN" ] && echo "login-ok" >> "$CALLS"
        echo '{"auths":{}}' > "$authfile"; echo "Login Succeeded!"; exit 0 ;;
    inspect)
        ref=${*: -1}; ref=${ref#docker://}
        name=${ref%%@*}; name=${name%:*}
        if [ "$anon" = yes ] && [ "$name" = "$FAKE_COPY" ] && [ -n "${FAKE_ANON:-}" ]; then echo "$FAKE_ANON" >&2; exit 1; fi
        if [ "$anon" = no ] && [ ! -f "$authfile" ]; then echo "inspect with no credentials named" >&2; exit 99; fi
        case " $* " in
            *" --raw "*) serve "$ref"; exit 0 ;;
            *" --config "*) [ -f "$REG/$(key "$ref").config.$arch" ] || { echo "no config" >&2; exit 1; }; cat "$REG/$(key "$ref").config.$arch"; exit 0 ;;
            *) echo "stand-in: inspect without --raw or --config" >&2; exit 98 ;;
        esac ;;
    copy)
        src=${*: -2:1}; dst=${*: -1}; src=${src#docker://}
        case $dst in
            dir:*)
                [ "$anon" = yes ] || { echo "a pull with credentials" >&2; exit 99; }
                if [ -n "${FAKE_ANON:-}${FAKE_ANON_PULL:-}" ]; then echo "${FAKE_ANON_PULL:-$FAKE_ANON}" >&2; exit 1; fi
                d=$(cat "$REG/arch.$arch" 2> /dev/null) || { echo "no image for $arch" >&2; exit 1; }
                mkdir -p "${dst#dir:}"; serve "${src%@*}@$d" > "${dst#dir:}/manifest.json"
                [ -z "${FAKE_PULL_MANGLE:-}" ] || echo " " >> "${dst#dir:}/manifest.json"
                exit 0 ;;
            docker://*)
                dst=${dst#docker://}
                if [ -n "${FAKE_COPY_ERR:-}" ]; then echo "$FAKE_COPY_ERR" >&2; exit 1; fi
                serve "$src" > /dev/null
                sk=$(key "${src%@*}")_; dk=$(key "${dst%:*}")_
                for f in "$REG/$sk"*; do b=${f##*/}; cp "$f" "$REG/$dk${b#"$sk"}"; done
                cp "$REG/$(key "$src")" "$REG/$(key "$dst")"
                case ${FAKE_MANGLE:-} in
                    index) python3 -c 'import json,sys; p=sys.argv[1]; d=json.load(open(p)); open(p,"w").write(json.dumps(d, indent=1))' "$REG/$(key "$dst")" ;;
                    child) echo " " >> "$REG/${dk}sha256_$ARCH_AMD" ;;
                esac
                exit 0 ;;
        esac ;;
esac
echo "stand-in: unexpected call: skopeo $*" >&2
exit 98
SKOPEO
chmod +x "$T/bin/skopeo"

# put REF BYTES: the stand-in registry holds BYTES at REF.
put() { printf '%s' "$2" > "$T/reg/$(key "$1")"; }
# upstream [INDEX]: Docker Hub holds the image (INDEX, default the whole
# one) at its digest, its manifests and configs, and the release tag.
upstream() {
    local ix=${1:-$INDEX} p m
    rm -rf "$T/reg"; mkdir "$T/reg"
    p=$(sha "$ix")
    put "$HUB@$p" "$ix"; put "$HUB:$TAG" "$ix"
    for m in "$AMD" "$ARM" "$AT1" "$AT2"; do put "$HUB@$(sha "$m")" "$m"; done
    config amd64 > "$T/reg/$(key "$HUB@$p").config.amd64"
    config arm64 > "$T/reg/$(key "$HUB@$p").config.arm64"
    sha "$AMD" > "$T/reg/arch.amd64"
    sha "$ARM" > "$T/reg/arch.arm64"
}
ARCH_AMD=$(sha "$AMD"); ARCH_AMD=${ARCH_AMD#sha256:}

# A PATH with no skopeo: the tools the scripts use, and BIN first.
mkdir "$T/bare"
for t in bash sh env cat sed grep head tail tr cut mktemp rm ln mkdir mv cp ls python3 sha256sum uname \
    date getent awk sort uniq wc dirname basename readlink id chmod touch tee find xargs dpkg timeout sleep; do
    for d in /usr/local/bin /usr/bin /bin; do
        if [ -x "$d/$t" ]; then ln -sf "$d/$t" "$T/bare/$t"; break; fi
    done
done

# The stand-in's pin file, in the form of tests/lib/minio-image.env.
printf 'MINIO_IMAGE_COPY=%s\nMINIO_IMAGE_HUB=%s\nMINIO_IMAGE_TAG=%s\nMINIO_IMAGE_DIGEST=%s\n' "$COPY" "$HUB" "$TAG" "$PIN" > "$T/test.env"

run() { # copy|pull [NAME=VALUE...]: RC, OUT, SUMMARY and CALLS are set
    local what=$1; shift
    : > "$T/summary"; : > "$T/calls"
    OUT=$(env PATH="$T/bin:$PATH" CALLS="$T/calls" REG="$T/reg" FAKE_COPY="$COPY" FAKE_TOKEN="$TOKEN" ARCH_AMD="$ARCH_AMD" \
        GITHUB_STEP_SUMMARY="$T/summary" GITHUB_ACTIONS="" MINIO_IMAGE_ENV="$T/test.env" \
        MINIO_MIRROR_USER=bot MINIO_MIRROR_TOKEN="$TOKEN" \
        "$@" bash "$S" "$what" 2>&1); RC=$?
    SUMMARY=$(cat "$T/summary")
    CALLS=$(cat "$T/calls")
}
copies() { grep '^copy ' "$T/calls"; }
# What every copy run must hold: the token never on a command line, a
# login only from standard input, every copy from the digest and with
# --all --preserve-digests, Docker Hub read with no credentials, and the
# tag at Docker Hub read only by the drift report.
copy_rules() {
    hasnt "$1: the token is on no command line" "$CALLS$OUT$SUMMARY" "$TOKEN"
    is "$1: every login reads the password from standard input" "$(grep '^login ' "$T/calls" | grep -cv -- '--password-stdin')" 0
    is "$1: every copy is --all --preserve-digests from the digest" \
        "$(copies | grep -cv -- "^copy --all --preserve-digests --src-no-creds --dest-authfile [^ ]* docker://$HUB@$PIN docker://$COPY:$TAG\$")" 0
    is "$1: Docker Hub is read with no credentials" "$(grep "docker://$HUB" "$T/calls" | grep -cv -- '-no-creds')" 0
    is "$1: the tag at Docker Hub is only asked about" "$(grep "docker://$HUB:" "$T/calls" | grep -cv '^inspect --raw --no-creds ')" 0
}

upstream; run copy GITHUB_ACTIONS=true
is "copy: exit 0" "$RC" 0
is "copy: one copy" "$(copies | wc -l)" 1
has "copy: logged in" "$CALLS" "login-ok"
has "copy: (c) and (d) are in the summary" "$SUMMARY" "| (d) the manifests the index names | 4 of 4 hold |"
has "copy: the attestations are checked too" "$SUMMARY" "| unknown/unknown | attestation-manifest |"
has "copy: says it is pushed and checked" "$SUMMARY" "the copy is pushed and checked"
has "copy: the source label" "$SUMMARY" "| org.opencontainers.image.source | https://example.invalid/fork |"
has "copy: the revision label, arm64 too" "$SUMMARY" "linux/arm64: the image's labels"
has "copy: a label's | is escaped" "$SUMMARY" 'base \| micro'
has "copy: the history" "$SUMMARY" "| COPY minio /usr/bin/ |"
has "copy: the tag at Docker Hub names the pin" "$SUMMARY" "names the pin $PIN, as when it was pinned"
is "copy: the copy's tag names the pin" "$(sha "$(cat "$T/reg/$(key "$COPY:$TAG")")")" "$PIN"
copy_rules "copy"

upstream; put "$HUB:$TAG" "$MOVED"; run copy GITHUB_ACTIONS=true
is "the tag moved: exit 0" "$RC" 0
has "the tag moved: says so" "$SUMMARY" "the tag moved.** $HUB:$TAG names $(sha "$MOVED") now"
has "the tag moved: a notice" "$OUT" "::notice title=MinIO tag moved::"
copy_rules "the tag moved"

upstream; run copy MINIO_MIRROR_DRIFT_TAG=latest
is "another tag asked about: exit 0" "$RC" 0
has "another tag asked about: could not be read, not judged" "$SUMMARY" "what $HUB:latest names now could not be read"

upstream; run copy FAKE_MANGLE=index GITHUB_ACTIONS=true
is "the index re-encoded: exit 1" "$RC" 1
has "the index re-encoded: check (c)" "$SUMMARY" "check (c) failed.** The copy's index hashes to"
has "the index re-encoded: an error annotation" "$OUT" "::error title=MinIO mirror::check (c)"
hasnt "the index re-encoded: not called pushed" "$SUMMARY" "pushed and checked"
copy_rules "the index re-encoded"

upstream; run copy FAKE_MANGLE=child
is "a manifest re-encoded: exit 1" "$RC" 1
has "a manifest re-encoded: check (d)" "$SUMMARY" "check (d) failed.** 1 of 4"
has "a manifest re-encoded: the table says which" "$SUMMARY" "| linux/amd64 | image | \`sha256:$ARCH_AMD\` | hashes to"
copy_rules "a manifest re-encoded"

upstream; run copy FAKE_COPY_ERR="time=x level=fatal msg=\"copying system image: writing manifest: denied\""
is "the copy refused: exit 1" "$RC" 1
has "the copy refused: says so" "$SUMMARY" "the copy failed.**"
has "the copy refused: with the error" "$SUMMARY" "writing manifest: denied"

upstream; put "$COPY:$TAG" "$MOVED"; run copy
is "the copy's tag names another digest: exit 1" "$RC" 1
is "the copy's tag names another digest: nothing copied" "$(copies | wc -l)" 0
has "the copy's tag names another digest: never moved" "$SUMMARY" "A release tag is never moved"

# A read of the copy's tag that fails for another reason than an absent
# tag stops the copy: a release tag is never moved on a passing error.
for text in "Error: reading manifest $TAG in $COPY: received unexpected HTTP status: 502 Bad Gateway" \
    "Error: pinging container registry ghcr.example: net/http: TLS handshake timeout"; do
    upstream; printf '%s\n' "$text" > "$T/reg/$(key "$COPY:$TAG").err"; run copy GITHUB_ACTIONS=true
    is "the copy's tag not read ('$text'): exit 1" "$RC" 1
    is "the copy's tag not read: nothing copied" "$(copies | wc -l)" 0
    has "the copy's tag not read: says so" "$SUMMARY" "not copied.** What $COPY:$TAG names could not be read"
    has "the copy's tag not read: an error annotation" "$OUT" "::error title=MinIO mirror::"
done
for text in "Error: reading manifest $TAG in $COPY: manifest unknown" \
    "Error: initializing source docker://$COPY:$TAG: reading manifest $TAG in $COPY: name unknown: repository name not known to registry"; do
    upstream; printf '%s\n' "$text" > "$T/reg/$(key "$COPY:$TAG").err"; run copy
    is "the copy's tag absent ('$text'): copied" "$(copies | wc -l)" 1
done

upstream; run copy > /dev/null; run copy
is "the copy is there already: exit 0" "$RC" 0
is "the copy is there already: not copied again" "$(copies | wc -l)" 0
has "the copy is there already: checked" "$SUMMARY" "| (a) copy from \`$HUB@$PIN\` (--all --preserve-digests) | already there |"

upstream "$NOARM"; run copy MINIO_IMAGE_DIGEST="$NOARM_PIN" MINIO_IMAGE_TAG=RELEASE.noarm
is "an index with no arm64: exit 1" "$RC" 1
has "an index with no arm64: says so" "$SUMMARY" "names no linux/arm64 image"

upstream; run copy FAKE_LOGIN_FAIL=1
is "the login refused: exit 2" "$RC" 2
is "the login refused: nothing copied" "$(copies | wc -l)" 0
has "the login refused: stopped before copying" "$SUMMARY" "stopped before copying anything"
hasnt "the login refused: the token is on no command line" "$CALLS$OUT" "$TOKEN"

upstream; run copy MINIO_MIRROR_TOKEN=
is "no token: exit 2" "$RC" 2
is "no token: only skopeo --version" "$CALLS" "--version"

for bad in "sha256:abc" "${PIN^^}" "$PIN "; do
    upstream; run copy MINIO_IMAGE_DIGEST="$bad"
    is "a malformed pin '$bad': exit 64" "$RC" 64
    is "a malformed pin '$bad': no skopeo call" "$CALLS" ""
done
upstream; run copy MINIO_IMAGE_TAG='a b'
is "a malformed tag: exit 64" "$RC" 64
# A new digest under the pin file's tag would move a release tag.
grep -v '^MINIO_IMAGE_TAG=' "$T/test.env" > "$T/notag.env"
upstream; run copy MINIO_IMAGE_ENV="$T/notag.env"
is "no tag at all: exit 64" "$RC" 64
upstream; run copy MINIO_IMAGE_DIGEST="$(sha other)"
is "a new digest with the old tag: exit 64" "$RC" 64
upstream; run copy MINIO_IMAGE_DIGEST="$(sha other)" MINIO_IMAGE_TAG="$TAG"
is "a new digest with the old tag named again: exit 64" "$RC" 64
has "a new digest with the old tag: says why" "$OUT" "needs its own release tag"
upstream; run copy MINIO_IMAGE_ENV="$T/absent.env"
is "no pin file: exit 64" "$RC" 64
upstream; run neither
is "no subcommand: exit 64" "$RC" 64

# With no skopeo on the machine: it is installed, or nothing is copied.
upstream; run copy PATH="$T/bare" MINIO_MIRROR_INSTALL='exit 1'
is "no skopeo, the install fails: exit 2" "$RC" 2
is "no skopeo, the install fails: skopeo never ran" "$CALLS" ""
has "no skopeo, the install fails: stopped before copying" "$SUMMARY" "stopped before copying anything.** skopeo is not on this machine"
upstream; run copy PATH="$T/bare" MINIO_MIRROR_INSTALL='true'
is "no skopeo, the install does not give it: exit 2" "$RC" 2
upstream; run copy PATH="$T/bare" MINIO_MIRROR_INSTALL="env > '$T/install.env'; ln -s '$T/bin/skopeo' '$T/bare/skopeo'"
is "no skopeo, installed: exit 0" "$RC" 0
# (FAKE_TOKEN is the stand-in's own copy, to check the login.)
is "no skopeo, installed: the installer is not given the token" "$(grep -v '^FAKE_TOKEN=' "$T/install.env" | grep -c -- "$TOKEN")" 0
has "no skopeo, installed: says so" "$OUT" "(installed)"
is "no skopeo, installed: copied" "$(copies | wc -l)" 1
rm -f "$T/bare/skopeo"
# The default install: apt-fallback.sh, then apt-get (a stand-in sudo
# that refuses; apt-fallback.sh changes nothing on a runner that is not
# github-hosted).
cat > "$T/bare/sudo" << 'SUDO'
#!/bin/bash
echo "sudo $*" >> "$CALLS"
echo "sudo: refused"
exit 1
SUDO
chmod +x "$T/bare/sudo"
upstream; run copy PATH="$T/bare" RUNNER_ENVIRONMENT=self-hosted
is "no skopeo, the default install: exit 2" "$RC" 2
has "no skopeo, the default install: apt-fallback.sh ran" "$OUT" "apt-fallback: this runner is self-hosted"
is "no skopeo, the default install: then apt-get, nothing else" "$CALLS" "sudo apt-get update -q"
upstream; run pull PATH="$T/bare" MINIO_MIRROR_INSTALL='exit 1' MINIO_MIRROR_ARCH=arm64
is "no skopeo, pull: exit 2" "$RC" 2
has "no skopeo, pull: stopped before pulling" "$SUMMARY" "stopped before pulling anything"
rm -f "$T/bare/sudo"

# (e) the anonymous pulls. The copy is made first.
pull_rules() {
    is "$1: no login" "$(grep -c '^login ' "$T/calls")" 0
    is "$1: no credentials named" "$(grep -c -- 'authfile' "$T/calls")" 0
    is "$1: every read with --no-creds" "$(grep -E '(^| )(inspect|copy) ' "$T/calls" | grep -cv -- '-no-creds')" 0
    is "$1: every read by the pin" "$(grep -E '(^| )(inspect|copy) ' "$T/calls" | grep -cv "docker://$COPY@$PIN")" 0
}
made() { upstream; run copy > /dev/null; }
for a in amd64 arm64; do
    made; run pull MINIO_MIRROR_ARCH=$a
    is "pull $a: exit 0" "$RC" 0
    has "pull $a: holds" "$SUMMARY" "the anonymous pull on linux/$a holds"
    has "pull $a: this architecture's image" "$CALLS" "--override-os linux --override-arch $a copy --src-no-creds docker://$COPY@$PIN dir:"
    pull_rules "pull $a"
done
made; run pull MINIO_MIRROR_ARCH=aarch64
has "pull: aarch64 is arm64" "$SUMMARY" "linux/arm64 holds"

for text in "time=x level=fatal msg=\"Error parsing image name: reading manifest $PIN in $COPY: denied\"" \
    "Error: initializing source: unauthorized: authentication required" \
    "reading manifest: StatusCode: 403, forbidden"; do
    made; run pull MINIO_MIRROR_ARCH=arm64 FAKE_ANON="$text" GITHUB_ACTIONS=true
    is "a private package ('$text'): exit 0" "$RC" 0
    has "a private package: VISIBILITY PENDING" "$SUMMARY" "**VISIBILITY PENDING: the package is not public yet: the org owner must make $COPY public.**"
    has "a private package: a warning" "$OUT" "::warning title=VISIBILITY PENDING::"
    hasnt "a private package: not called a hold" "$SUMMARY" "holds"
    has "a private package: refused at the index" "$SUMMARY" "was refused at the index"
    is "a private package: no image pull after it" "$(grep -c '^--override-os linux --override-arch arm64 copy ' "$T/calls")" 0
    pull_rules "a private package"
done
# Once the index has been read with no login the package is public, so a
# refusal while the image is pulled (a blob refused, a local "permission
# denied") is a failure, not a visibility still pending.
for text in "Error: copying system image: reading blob sha256:00: denied" \
    "Error: writing blob: open /tmp/x/image/00: permission denied" \
    "Error: reading blob sha256:00: StatusCode: 403, forbidden"; do
    made; run pull MINIO_MIRROR_ARCH=amd64 FAKE_ANON_PULL="$text" GITHUB_ACTIONS=true
    is "the image pull alone refused ('$text'): exit 1" "$RC" 1
    hasnt "the image pull alone refused: not VISIBILITY PENDING" "$SUMMARY" "VISIBILITY"
    has "the image pull alone refused: failed at the image" "$SUMMARY" "failed** at the image"
    has "the image pull alone refused: an error annotation" "$OUT" "::error title=MinIO mirror::"
done

for text in "Error: reading manifest: received unexpected HTTP status: 500 Internal Server Error" \
    "Error: pinging container registry ghcr.example: dial tcp: lookup ghcr.example: no such host" \
    "Error: reading manifest $PIN in $COPY: manifest unknown"; do
    made; run pull MINIO_MIRROR_ARCH=amd64 FAKE_ANON="$text" GITHUB_ACTIONS=true
    is "another failure ('$text'): exit 1" "$RC" 1
    hasnt "another failure: not VISIBILITY PENDING" "$SUMMARY" "VISIBILITY"
    has "another failure: an error annotation" "$OUT" "::error title=MinIO mirror::"
done
upstream; run pull MINIO_MIRROR_ARCH=amd64
is "no copy at all: exit 1" "$RC" 1
hasnt "no copy at all: not VISIBILITY PENDING" "$SUMMARY" "VISIBILITY"

made; run pull MINIO_MIRROR_ARCH=amd64 FAKE_PULL_MANGLE=1
is "the pulled image is not the index's: exit 1" "$RC" 1
has "the pulled image is not the index's: says so" "$SUMMARY" "the index's linux/amd64"

made; put "$COPY@$PIN" "$MOVED"; run pull MINIO_MIRROR_ARCH=amd64
is "the copy serves other bytes at the pin: exit 1" "$RC" 1
has "the copy serves other bytes at the pin: says so" "$SUMMARY" "hashes to $(sha "$MOVED"), not the pin"

upstream "$NOARM"; run copy MINIO_IMAGE_DIGEST="$NOARM_PIN" MINIO_IMAGE_TAG=RELEASE.noarm > /dev/null
put "$COPY@$NOARM_PIN" "$NOARM"
run pull MINIO_MIRROR_ARCH=arm64 MINIO_IMAGE_DIGEST="$NOARM_PIN" MINIO_IMAGE_TAG=RELEASE.noarm
is "an index with no arm64, pull arm64: exit 1" "$RC" 1
has "an index with no arm64, pull arm64: says so" "$SUMMARY" "names no linux/arm64 image"

made; run pull MINIO_MIRROR_ARCH=riscv64
is "an architecture the image lacks: exit 64" "$RC" 64

# The pin file as committed: the copy goes from Docker Hub's name, by
# the file's digest, to the copy on ghcr.io under the file's release tag.
# shellcheck source=/dev/null  # the pin file
read -r FILE_COPY FILE_HUB FILE_PIN FILE_TAG < <(. "$HERE/minio-image.env"; echo "$MINIO_IMAGE_COPY $MINIO_IMAGE_HUB $MINIO_IMAGE_DIGEST $MINIO_IMAGE_TAG")
is "the pin file: the copy is on ghcr.io" "${FILE_COPY%%/*}" ghcr.io
rm -rf "$T/reg"; mkdir "$T/reg"; put "$FILE_HUB@$FILE_PIN" "$INDEX"
: > "$T/calls"; : > "$T/summary"
OUT=$(env PATH="$T/bin:$PATH" CALLS="$T/calls" REG="$T/reg" FAKE_COPY="$FILE_COPY" FAKE_TOKEN="$TOKEN" \
    GITHUB_STEP_SUMMARY="$T/summary" MINIO_MIRROR_USER=bot MINIO_MIRROR_TOKEN="$TOKEN" bash "$S" copy 2>&1); RC=$?
is "the pin file: the copy from the file's digest to the file's tag" "$(copies | sed 's/--dest-authfile [^ ]*/--dest-authfile F/')" \
    "copy --all --preserve-digests --src-no-creds --dest-authfile F docker://$FILE_HUB@$FILE_PIN docker://$FILE_COPY:$FILE_TAG"
has "the pin file: logged in to ghcr.io" "$(grep '^login ' "$T/calls")" " ghcr.io"
# The stand-in's bytes are not the real index, so (c) must not hold.
is "the pin file: bytes that are not the pin fail (c)" "$RC" 1

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
