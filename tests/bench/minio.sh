#!/usr/bin/env bash
# MinIO on the runner for the benchmark's uploads (TB_SKZ_UPLOAD, M2.4c).
#
#   tests/bench/minio.sh up DIR BUCKET    start it on DIR, make BUCKET
#   tests/bench/minio.sh usage DIR BUCKET one line: MiB on DIR, objects
#                                         in BUCKET, uploads not finished
#   tests/bench/minio.sh down DIR         stop it and delete DIR (named
#                                         minio-data, or exit 64)
#   tests/bench/minio.sh pause|unpause    freeze it or let it go on: a
#                                         request in between waits, and
#                                         the daemon's own limits end it
#                                         (TB_SKZ_UPLOAD_FROM_LOAD)
#   tests/bench/minio.sh delay MS         every packet MinIO sends waits
#                                         MS ms, 0 to 999 (0: none),
#                                         M3's store at a distance (N1,
#                                         below)
#   tests/bench/minio.sh probe BUCKET N   time N GETs of each kind, one
#                                         line each, for
#                                         store_delay_check.py
#
# The delay is netem on the container's own interface, in its network
# namespace: everything MinIO answers waits MS, on a new connection and
# on a kept one, a PUT's answer as a GET's, and nothing else on the
# runner waits (postgres, the daemon's device, a server on the host).
# The daemon's client and MinIO are not changed and nothing sits in the
# data path. It is a round trip of MS: TCP's slow start pays it more
# than once on a large object (4 MiB: about 100 ms at 10 ms), as from a
# store MS away. One way it is not such a store: docker's port proxy
# accepts a new connection at once (connect about 0.1 ms) and opens its
# own to MinIO, which pays the delay, so a new connection's first byte
# comes about 2 x MS after the request; the total is a store's, the
# split between connect and first byte is not. The delay is fixed, with
# no jitter. A kernel with no netem is exit 64, MinIO not running exit
# 2. skyzfs-store-delay.yml holds a GET's time against the delay.
#
# The data is on DIR, a directory of the runner, so that what a row
# left there is measured from outside the container and is gone with
# DIR. Each row's volume is a new one, and an upload that is abandoned
# before its commit leaves what it had PUT: the workflow records each
# upload row's usage and starts MinIO anew after it, or the rows fill
# the disk (run 44325181328: rows 7 to 9 refused for want of space).
# The keys are MinIO's local defaults, not secrets. The image is the one
# pinned by digest in tests/lib/minio-image.env, as in the rigs: `up`
# first runs tests/lib/minio-image.sh, which pulls it (our copy on
# ghcr.io, else Docker Hub) and tags it skyzfs-minio:pinned, or finds it
# present and says so in one line. The bucket is made with curl's SigV4,
# so nothing else is built. Exit 2 when the image cannot be got, MinIO
# does not come up or the bucket is refused.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
IMAGE=skyzfs-minio:pinned
ENDPOINT=http://127.0.0.1:9000

up() { # dir bucket
    local dir=$1 bucket=$2 code rc=0
    bash "$HERE/../lib/minio-image.sh" || rc=$?
    [ "$rc" = 0 ] || { echo "the MinIO image could not be got (minio-image.sh: exit $rc)" >&2; exit 2; }
    sudo mkdir -p "$dir"
    docker run -d --name minio -p 9000:9000 -v "$dir:/data" \
        -e MINIO_ROOT_USER=minioadmin -e MINIO_ROOT_PASSWORD=minioadmin \
        "$IMAGE" server /data > /dev/null
    for _ in $(seq 1 60); do
        if curl -sf "$ENDPOINT/minio/health/live"; then
            code=$(curl -s -o /dev/stderr -w '%{http_code}' -X PUT --user minioadmin:minioadmin \
                --aws-sigv4 "aws:amz:us-east-1:s3" "$ENDPOINT/$bucket")
            [ "$code" = 200 ] || { echo "making the bucket $bucket answered $code" >&2; exit 2; }
            return 0
        fi
        sleep 1
    done
    echo "MinIO did not answer in 60 s" >&2
    docker logs minio 2>&1 | tail -n 20 >&2
    exit 2
}

S3=(--user minioadmin:minioadmin --aws-sigv4 "aws:amz:us-east-1:s3")

# The container's network namespace, through its process; exit 2 when
# MinIO is not running (not a kernel without netem).
in_minio() {
    local pid
    pid=$(docker inspect -f '{{.State.Pid}}' minio 2> /dev/null) || pid=""
    [[ $pid =~ ^[1-9][0-9]*$ ]] || { echo "MinIO is not running (container pid '$pid')" >&2; exit 2; }
    sudo nsenter -t "$pid" -n "$@"
}

delay() { # ms
    local ms=$1 qd
    # Under a second: tc shows 1000 ms and more in seconds.
    [[ $ms =~ ^(0|[1-9][0-9]{0,2})$ ]] || { echo "minio.sh delay takes whole milliseconds, 0 to 999, not: $ms" >&2; exit 64; }
    in_minio true
    if [ "$ms" = 0 ]; then
        in_minio tc qdisc del dev eth0 root 2> /dev/null || true
    else
        sudo modprobe sch_netem 2> /dev/null || true
        # limit: packets held at once; netem's 1000 would drop a fast
        # GET's packets at a few ms.
        in_minio tc qdisc replace dev eth0 root netem delay "${ms}ms" limit 100000 ||
            { echo "netem could not be set on MinIO's interface (no sch_netem in this kernel?)" >&2; exit 64; }
    fi
    qd=$(in_minio tc qdisc show dev eth0)
    echo "minio_qdisc $qd"
    if [ "$ms" = 0 ]; then
        ! grep -q netem <<< "$qd" || { echo "the delay is still on MinIO's interface" >&2; exit 2; }
    else
        grep -Eq "netem .*delay ${ms}(\.0)?ms( |\$)" <<< "$qd" ||
            { echo "MinIO's interface does not show a delay of ${ms}ms" >&2; exit 2; }
    fi
}

# The probe's files and the host's server, removed when the script ends
# (globals: the trap runs after probe has returned).
PROBE_TMP=""; PROBE_PID=""
probe_end() {
    if [ -n "$PROBE_PID" ]; then
        kill "$PROBE_PID" 2> /dev/null || true
        wait "$PROBE_PID" 2> /dev/null || true # its port is free when probe returns
    fi
    [ -z "$PROBE_TMP" ] || rm -rf -- "${PROBE_TMP:?}"
}

probe() { # bucket n
    # One line per transfer: KIND connect pretransfer starttransfer
    # total (s), bytes, http code, connections opened. KIND: small (4
    # KiB, a new connection each), small-reuse (one connection for all
    # N), large (4 MiB, new connections), host (4 KiB from a server on
    # the host, not through MinIO: what must not wait).
    local bucket=$1 n=$2 o code
    local w='%{time_connect} %{time_pretransfer} %{time_starttransfer} %{time_total} %{size_download} %{http_code} %{num_connects}\n'
    local url=$ENDPOINT/$bucket/delay-probe
    [[ $n =~ ^[1-9][0-9]*$ ]] || { echo "minio.sh probe takes a count, not: $n" >&2; exit 64; }
    PROBE_TMP=$(mktemp -d)
    PROBE_PID=""
    # Whatever ends the probe (set -e on a curl that fails), the files
    # and the host's server go with it.
    trap probe_end EXIT
    head -c 4096 /dev/urandom > "$PROBE_TMP/small"
    head -c $((4 << 20)) /dev/urandom > "$PROBE_TMP/large"
    for o in small large; do
        code=$(curl -s -o /dev/null -w '%{http_code}' -T "$PROBE_TMP/$o" "${S3[@]}" "$url-$o")
        [ "$code" = 200 ] || { echo "putting the probe's $o object answered $code" >&2; exit 2; }
    done
    for _ in $(seq 1 "$n"); do curl -s -o /dev/null "${S3[@]}" -w "small $w" "$url-small"; done
    local reuse=()
    for _ in $(seq 1 "$n"); do reuse+=(-o /dev/null "$url-small"); done
    curl -s "${S3[@]}" -w "small-reuse $w" "${reuse[@]}"
    for _ in $(seq 1 "$n"); do curl -s -o /dev/null "${S3[@]}" -w "large $w" "$url-large"; done
    python3 -I -m http.server 9099 --bind 127.0.0.1 --directory "$PROBE_TMP" > /dev/null 2>&1 &
    PROBE_PID=$!
    for _ in $(seq 1 50); do
        kill -0 "$PROBE_PID" 2> /dev/null || { echo "the host's server on port 9099 did not start" >&2; exit 2; }
        curl -sf -o /dev/null http://127.0.0.1:9099/small && break
        sleep 0.2
    done
    for _ in $(seq 1 "$n"); do curl -s -o /dev/null -w "host $w" http://127.0.0.1:9099/small; done
}

usage() { # dir bucket
    local dir=$1 bucket=$2 mib objects pending
    mib=$(sudo du -sm "$dir" | cut -f1)
    objects=$(sudo find "$dir/$bucket" -name xl.meta 2> /dev/null | wc -l)
    pending=$(sudo find "$dir/.minio.sys/multipart" -mindepth 2 -maxdepth 2 -type d 2> /dev/null | wc -l)
    echo "minio_mib $mib objects $objects unfinished_uploads $pending"
}

down() { # dir
    # Deleted as root: only a directory named minio-data, as the
    # workflow names it, so that a wrong argument deletes nothing else.
    [ "$(basename -- "${1:?}")" = minio-data ] || { echo "minio.sh down deletes only a directory named minio-data, not: $1" >&2; exit 64; }
    # A row that ended with MinIO frozen (TB_SKZ_UPLOAD_FROM_LOAD) left it
    # paused, which some versions of docker will not remove.
    docker unpause minio > /dev/null 2>&1 || true
    docker rm -f minio > /dev/null 2>&1 || true
    sudo rm -rf -- "${1:?}"
}

case "${1:-}" in
    up) up "${2:?dir}" "${3:?bucket}" ;;
    pause | unpause) docker "$1" minio > /dev/null ;;
    usage) usage "${2:?dir}" "${3:?bucket}" ;;
    down) down "${2:?dir}" ;;
    delay) delay "${2:?milliseconds}" ;;
    probe) probe "${2:?bucket}" "${3:?count}" ;;
    *) echo "usage: $0 up DIR BUCKET | usage DIR BUCKET | down DIR | pause | unpause | delay MS | probe BUCKET N" >&2; exit 64 ;;
esac
