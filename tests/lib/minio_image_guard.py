#!/usr/bin/env python3
"""Every job takes the MinIO image by its pin (tests/lib/minio-image.env),
through tests/lib/minio-image.sh, and none pulls it by its upstream name.

On 2026-12-16 Docker Hub's token service failed every job that pulled
MinIO by tag (docs/skyzfs-ci-minio-mirror-plan.md). Since then the image
is pinned by digest in one file, and every `docker run` of MinIO uses
the local tag the script makes. This guard reads every file git tracks
under .github/ and tests/ and fails (exit 1, one line per finding:
FILE:LINE: what) where one names an upstream MinIO image, so that a site
added later, or a comment that points people at the tag, cannot bring
the pull by name back unseen. The pin file is the one exception.

Usage: minio_image_guard.py [FILE...]
  With no FILE: the files git lists under .github/ and tests/, run from
  the repository's root. Exit 0 clean, 1 findings, 2 the guard's own
  error.

It is a plain search of the bytes, case-sensitive, comments included:
a name in a comment is a finding too. The names are spelt in parts
here, so that this file and its test do not name them.
"""
import os
import subprocess
import sys

# The upstream names: the community fork the pin is copied from, and the
# original, which left Docker Hub in 2026-09.
NAMES = tuple('/'.join(p) for p in (('pgsty', 'minio'), ('minio', 'minio')))
# The one file that names the upstream image: the pin.
PIN_FILE = 'tests/lib/minio-image.env'
ROOTS = ('.github', 'tests')


def check_bytes(data):
    """[(line, name)] of every upstream name in DATA."""
    found = []
    for n, line in enumerate(data.split(b'\n'), 1):
        for name in NAMES:
            if name.encode() in line:
                found.append((n, name))
    return found


def default_files():
    out = subprocess.run(['git', 'ls-files', '-z', '--', *ROOTS],
                         capture_output=True, check=True).stdout.decode('utf-8', 'surrogateescape')
    return [f for f in out.split('\0') if f and f != PIN_FILE]


def main(argv):
    try:
        files = argv or default_files()
    except (OSError, subprocess.CalledProcessError) as e:
        print(f'minio_image_guard: cannot list the files: {e}', file=sys.stderr)
        return 2
    bad = 0
    for f in files:
        if os.path.normpath(f) == PIN_FILE:
            continue
        try:
            with open(f, 'rb') as fh:
                data = fh.read()
        except OSError as e:
            print(f'minio_image_guard: {f}: {e}', file=sys.stderr)
            return 2
        for n, name in check_bytes(data):
            print(f'{f}:{n}: names {name}; take the image through tests/lib/minio-image.sh '
                  f'(the pin is in {PIN_FILE}) and run skyzfs-minio:pinned')
            bad += 1
    if bad:
        print(f'minio_image_guard: {bad} line(s) name an upstream MinIO image outside {PIN_FILE}',
              file=sys.stderr)
        return 1
    print(f'minio_image_guard: {len(files)} files, none names an upstream MinIO image outside {PIN_FILE}')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
