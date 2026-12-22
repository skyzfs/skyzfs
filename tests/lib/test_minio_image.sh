#!/bin/bash
# Tests of tests/lib/minio-image.sh, with no network and no docker: a
# stand-in `docker` first on PATH logs every call and answers `pull`,
# `image inspect` and `tag` from a scenario.
# Run: bash tests/lib/test_minio_image.sh
HERE=$(cd "$(dirname "$0")" && pwd)
S=$HERE/minio-image.sh
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
fails=0
is() { if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi; }
has() { case $2 in *"$3"*) echo "ok   $1" ;; *) echo "FAIL $1: '$3' is not in '$2'"; fails=$((fails + 1)) ;; esac; }
hasnt() { case $2 in *"$3"*) echo "FAIL $1: '$3' is in '$2'"; fails=$((fails + 1)) ;; *) echo "ok   $1" ;; esac; }

PIN=sha256:$(printf 'b%.0s' $(seq 64))
OTHER=sha256:$(printf '0%.0s' $(seq 64))
COPY=ghcr.example/skyzfs/minio
HUB=hub.example/upstream/minio
LOCAL=skyzfs-minio:pinned
# What the registries said on 2026-12-16 (the plan's first lines).
AUTH_TEXT='docker: Error response from daemon: failed to resolve reference: failed to authorize: failed to fetch oauth token: unexpected status: 401 Unauthorized: authentication required - incorrect username or password'

# The stand-in. COPY_DO and HUB_DO are what each pull of that name does,
# one word per pull in order, the last word for every pull after:
# ok, auth, unknown, denied, mismatch, hang. A local image is a file in
# $STATE holding its RepoDigests, one per line.
mkdir "$T/bin" "$T/state"
cat > "$T/bin/docker" <<'DOCKER'
#!/bin/bash
echo "$*" >> "$CALLS"
key() { printf '%s' "$1" | tr '/:@' '___'; }
case "$1 ${2:-}" in
    "pull "*)
        ref=$2; name=${ref%@*}; dig=${ref#*@}
        [ "$name" = "$FAKE_COPY" ] && who=COPY || who=HUB
        n=$(cat "$STATE/n.$who" 2> /dev/null || echo 0); n=$((n + 1)); echo "$n" > "$STATE/n.$who"
        do_var=${who}_DO; read -r -a acts <<< "${!do_var}"
        if [ "$n" -le "${#acts[@]}" ]; then act=${acts[$((n - 1))]}; else act=${acts[-1]}; fi
        case $act in
            ok) echo "$name@$dig" > "$STATE/$(key "$ref")"; echo "Status: Downloaded newer image for $ref"; exit 0 ;;
            mismatch) echo "$name@$OTHER" > "$STATE/$(key "$ref")"; echo "Status: Downloaded newer image for $ref"; exit 0 ;;
            auth) echo "$AUTH_TEXT" >&2; exit 1 ;;
            unknown) echo "Error response from daemon: manifest for $ref not found: manifest unknown: manifest unknown" >&2; exit 1 ;;
            denied) echo "Error response from daemon: Head \"https://$name/manifests/$dig\": denied" >&2; exit 1 ;;
            hang) sleep 5; exit 0 ;;
        esac
        echo "stand-in: no act '$act'" >&2; exit 97 ;;
    "image inspect")
        ref=${*: -1}
        if [ -f "$STATE/$(key "$ref")" ]; then cat "$STATE/$(key "$ref")"; exit 0; fi
        echo "Error: No such image: $ref" >&2; exit 1 ;;
    "tag "*)
        [ -f "$STATE/$(key "$2")" ] || { echo "Error: No such image: $2" >&2; exit 1; }
        cp "$STATE/$(key "$2")" "$STATE/$(key "$3")"; exit 0 ;;
esac
echo "stand-in: unexpected call: docker $*" >&2
exit 98
DOCKER
chmod +x "$T/bin/docker"

run() { # COPY_DO HUB_DO [NAME=VALUE...]: RC, OUT, SUMMARY and CALLS are set
    local c=$1 h=$2; shift 2
    : > "$T/summary"; : > "$T/calls"
    OUT=$(env PATH="$T/bin:$PATH" CALLS="$T/calls" STATE="$T/state" FAKE_COPY="$COPY" OTHER="$OTHER" AUTH_TEXT="$AUTH_TEXT" \
        COPY_DO="$c" HUB_DO="$h" GITHUB_STEP_SUMMARY="$T/summary" GITHUB_ACTIONS="" \
        MINIO_IMAGE_COPY="$COPY" MINIO_IMAGE_HUB="$HUB" MINIO_IMAGE_DIGEST="$PIN" MINIO_IMAGE_RETRY_S=0 \
        "$@" bash "$S" 2>&1); RC=$?
    SUMMARY=$(cat "$T/summary")
    CALLS=$(cat "$T/calls")
    PULLS=$(sed -n 's/^pull //p' "$T/calls" | paste -sd ' ' -)
}
fresh() { rm -f "$T/state"/*; }
local_digests() { cat "$T/state/$(printf '%s' "$LOCAL" | tr '/:@' '___')" 2> /dev/null; }
# What every case must hold: the copy asked first, no login, no push, no
# pull by tag.
rules() {
    local first
    first=$(sed -n 's/^pull //p' "$T/calls" | head -n 1)
    [ -z "$first" ] || is "$1: the copy is asked first" "$first" "$COPY@$PIN"
    hasnt "$1: no login" "$CALLS" "login"
    hasnt "$1: no push" "$CALLS" "push"
    is "$1: every pull is by the pin" "$(sed -n 's/^pull //p' "$T/calls" | grep -cv "@$PIN\$")" 0
}

fresh; run ok ok
is "the copy answers: exit 0" "$RC" 0
is "the copy answers: one pull, the copy's" "$PULLS" "$COPY@$PIN"
is "the copy answers: nothing in the summary" "$SUMMARY" ""
has "the copy answers: the log names the registry that served" "$OUT" "pulled from ghcr.example (the copy)"
is "the copy answers: the local tag holds the pin" "$(local_digests)" "$COPY@$PIN"
rules "the copy answers"

fresh; run auth ok GITHUB_ACTIONS=true
is "the copy fails as on 2026-12-16: exit 0" "$RC" 0
is "the copy fails: Docker Hub pulled after it, by the same digest" "$PULLS" "$COPY@$PIN $HUB@$PIN"
has "the copy fails: the summary says Docker Hub is in use" "$SUMMARY" "Docker Hub is in use"
has "the copy fails: and names Docker Hub's image" "$SUMMARY" "from $HUB"
has "the copy fails: and gives the copy's error" "$SUMMARY" "failed to authorize"
has "the copy fails: a notice" "$OUT" "::notice title=MinIO image::"
is "the copy fails: the local tag holds the pin, from Docker Hub" "$(local_digests)" "$HUB@$PIN"
rules "the copy fails"

fresh; run auth auth
is "both fail with auth errors: exit 2" "$RC" 2
is "both fail: each tried once more, the copy first each time" "$PULLS" "$COPY@$PIN $HUB@$PIN $COPY@$PIN $HUB@$PIN"
has "both fail: a registry outage" "$SUMMARY" "a registry outage, not the change under test"
has "both fail: the log says so too" "$OUT" "a registry outage"
has "both fail: each registry's error" "$SUMMARY" "$HUB: docker: Error response from daemon: failed to resolve reference: failed to authorize"
is "both fail: nothing tagged" "$(local_digests)" ""
hasnt "both fail: no tag" "$CALLS" "tag "
rules "both fail"

fresh; run unknown unknown
is "the pin in neither: exit 2" "$RC" 2
has "the pin in neither: says so" "$SUMMARY" "the pin is in neither registry"
is "the pin in neither: nothing tagged" "$(local_digests)" ""
rules "the pin in neither"

fresh; run unknown denied
is "one missing, one denied: exit 2" "$RC" 2
has "one missing, one denied: an outage" "$SUMMARY" "a registry outage"
hasnt "one missing, one denied: not 'in neither'" "$SUMMARY" "in neither"
rules "one of each"

fresh; run "auth ok" auth
is "the copy answers the second time: exit 0" "$RC" 0
is "the copy answers the second time: copy, hub, copy" "$PULLS" "$COPY@$PIN $HUB@$PIN $COPY@$PIN"
is "the copy answers the second time: nothing in the summary" "$SUMMARY" ""
rules "the copy the second time"

fresh; echo "$COPY@$PIN" > "$T/state/$(printf '%s' "$LOCAL" | tr '/:@' '___')"
run ok ok
is "already present: exit 0" "$RC" 0
is "already present: no pull" "$PULLS" ""
has "already present: one line says so" "$OUT" "$PIN present, nothing pulled"
is "already present: nothing in the summary" "$SUMMARY" ""
hasnt "already present: no tag" "$CALLS" "tag "

# A local tag on some other image (a `FROM scratch` has no RepoDigests,
# or digests of another image): the tag is not trusted.
for stale in "" "$COPY@$OTHER"; do
    fresh; printf '%s' "$stale" > "$T/state/$(printf '%s' "$LOCAL" | tr '/:@' '___')"
    run ok ok
    is "a stale local tag ('$stale'): exit 0" "$RC" 0
    is "a stale local tag ('$stale'): pulled" "$PULLS" "$COPY@$PIN"
    is "a stale local tag ('$stale'): tagged anew" "$(local_digests)" "$COPY@$PIN"
done

# A pull that succeeds but whose RepoDigests lack the pin is refused:
# not tagged, the next source tried.
fresh; run mismatch ok
is "the copy's digest mismatches: exit 0" "$RC" 0
is "the copy's digest mismatches: Docker Hub tried" "$PULLS" "$COPY@$PIN $HUB@$PIN"
is "the copy's digest mismatches: only Docker Hub's is tagged" "$(grep '^tag ' "$T/calls")" "tag $HUB@$PIN $LOCAL"
has "the copy's digest mismatches: the log says so" "$OUT" "do not hold $PIN"
fresh; run mismatch mismatch
is "both digests mismatch: exit 2" "$RC" 2
hasnt "both digests mismatch: nothing tagged" "$CALLS" "tag "
has "both digests mismatch: says so" "$SUMMARY" "not the pinned one"
is "both digests mismatch: no local tag" "$(local_digests)" ""
rules "both mismatch"

fresh; run hang ok MINIO_IMAGE_PULL_S=1
is "the copy hangs: exit 0" "$RC" 0
has "the copy hangs: cut at the limit" "$SUMMARY" "no answer in 1 s"
is "the copy hangs: Docker Hub used" "$(local_digests)" "$HUB@$PIN"

for bad in "sha256:abc" "${PIN^^}" "md5:$(printf 'b%.0s' $(seq 64))" "$PIN "; do
    fresh; run ok ok MINIO_IMAGE_DIGEST="$bad"
    is "a malformed pin '$bad': exit 64" "$RC" 64
    is "a malformed pin '$bad': no docker call" "$CALLS" ""
done

fresh; run ok ok MINIO_IMAGE_ENV="$T/absent.env"
is "no pin file: exit 64" "$RC" 64

# The pin file as committed: the copy on ghcr.io is asked first, by the
# file's digest, and Docker Hub's name is the file's.
# shellcheck source=/dev/null  # the pin file
read -r FILE_COPY FILE_HUB FILE_PIN < <(. "$HERE/minio-image.env"; echo "$MINIO_IMAGE_COPY $MINIO_IMAGE_HUB $MINIO_IMAGE_DIGEST")
is "the pin file: the copy is on ghcr.io" "${FILE_COPY%%/*}" ghcr.io
is "the pin file: Docker Hub's name is on docker.io" "${FILE_HUB%%/*}" docker.io
has "the pin file: a well-formed digest" "$([[ $FILE_PIN =~ ^sha256:[0-9a-f]{64}$ ]] && echo yes)" yes
fresh; : > "$T/calls"; : > "$T/summary"
OUT=$(env PATH="$T/bin:$PATH" CALLS="$T/calls" STATE="$T/state" FAKE_COPY="$FILE_COPY" OTHER="$OTHER" AUTH_TEXT="$AUTH_TEXT" \
    COPY_DO=auth HUB_DO=ok GITHUB_STEP_SUMMARY="$T/summary" MINIO_IMAGE_RETRY_S=0 bash "$S" 2>&1); RC=$?
is "the pin file: exit 0" "$RC" 0
is "the pin file: the copy, then Docker Hub, by the file's digest" "$(sed -n 's/^pull //p' "$T/calls" | paste -sd ' ' -)" "$FILE_COPY@$FILE_PIN $FILE_HUB@$FILE_PIN"
is "the pin file: tagged skyzfs-minio:pinned" "$(grep '^tag ' "$T/calls")" "tag $FILE_HUB@$FILE_PIN skyzfs-minio:pinned"

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
