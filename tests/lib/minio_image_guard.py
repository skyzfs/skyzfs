#!/usr/bin/env python3
"""MinIO is run only as skyzfs-minio:pinned, the local tag that
tests/lib/minio-image.sh puts on the pinned image, and no file names an
upstream MinIO image but the pin (tests/lib/minio-image.env).

On 2026-12-16 Docker Hub's token service failed every job that pulled
MinIO by tag (docs/skyzfs-ci-minio-mirror-plan.md). Since then the image
is pinned by digest in one file and got by one script, and every
`docker run` of MinIO uses the local tag the script makes. This guard
reads every file git tracks, but the exclusions below, and fails (exit
1, one line per finding: FILE:LINE: what) on:

1. A name of an upstream MinIO image (the fork the pin is copied from,
   the original, and Bitnami's): a plain search of the bytes,
   case-sensitive, comments included, so that a comment that points
   people at a tag is caught too.
2. A `docker run` or `docker create` (also `docker container ...`) of
   MinIO whose image is not skyzfs-minio:pinned. A run is MinIO's when a
   word of it names MinIO in any case (`--name minio`, `MINIO_ROOT_USER`,
   the image) or its image is a variable that the same file sets to a
   name of MinIO. Its image is the first word after the options; the
   options are read as docker reads them, and an option the guard does
   not know is taken to have a value, so that a misread run fails
   rather than passes. The image passes when it is the pinned tag
   itself, or exactly "$VAR" or "${VAR}" where every setting of VAR in
   the same file (`VAR=...`, with export, local, readonly or declare,
   or a YAML `VAR: ...`) is the pinned tag. Any other image built from
   a variable, an expression or a command is a finding.
3. A YAML `image:` or a Dockerfile `FROM` whose value names MinIO in any
   case and is not the pinned tag (a service container, a base image).

What it does not see (its limits): a run spelt other than `docker
run|create` on one line (with backslash continuations), such as a run
from Python's subprocess or a YAML folded block; a run whose words do
not name MinIO and whose image comes from a variable set in another
file or in the environment; a pull by `docker pull`, `skopeo` or an
action, which only rule 1 sees (the script's own pull is by the copy's
and Docker Hub's names from the pin file, by digest). Comment lines
(starting with # or //) hold no runs; rule 1 still reads them.

Not read, and why (EXCLUDED_FILES and EXCLUDED_DIRS):
  tests/lib/minio-image.env   the pin: it names Docker Hub's image
  NOTICE                      names the image it gives notice of
  docs/                       prose may name the image; the manual
                              recipe in docs/manual-testing.md stays
  this guard and its test     they plant the names they look for

Usage: minio_image_guard.py [FILE...]
  With no FILE: the files git lists, run from the repository's root,
  but the exclusions. A FILE given is read whatever its path. Exit 0
  clean, 1 findings, 2 the guard's own error.

The upstream names are spelt in parts here, so that the guard and its
test can be read by other searches without naming them.
"""
import os
import re
import shlex
import subprocess
import sys

# The upstream names: the community fork the pin is copied from, the
# original, which left Docker Hub in 2026-09, and Bitnami's.
NAMES = tuple('/'.join(p) for p in (('pgsty', 'minio'), ('minio', 'minio'), ('bitnami', 'minio')))
PINNED = 'skyzfs-minio:pinned'
# The one file that names the upstream image: the pin.
PIN_FILE = 'tests/lib/minio-image.env'
EXCLUDED_FILES = (PIN_FILE, 'NOTICE', 'tests/lib/minio_image_guard.py', 'tests/lib/test_minio_image_guard.py')
EXCLUDED_DIRS = ('docs/',)

RUN = re.compile(r'(?<![\w-])docker\s+(?:container\s+)?(?:run|create)(?=\s|$)')
# A command ends at a separator; quotes are left to shlex.
END = re.compile(r'&&|\|\||[;|)`]')
IMAGE_KEY = re.compile(r'^\s*(?:-\s*)?image:\s*["\']?([^\s"\'#]+)')
FROM = re.compile(r'^\s*FROM\s+(?:--platform=\S+\s+)?(\S+)', re.IGNORECASE)
VAR = re.compile(r'^\$(?:([A-Za-z_][A-Za-z0-9_]*)|\{([A-Za-z_][A-Za-z0-9_]*)\})$')

# docker run's options that take no value; every other long option
# takes one (unless given as --opt=value).
BOOL_LONG = frozenset((
    'detach', 'interactive', 'tty', 'rm', 'init', 'privileged', 'read-only', 'publish-all', 'quiet',
    'no-healthcheck', 'oom-kill-disable', 'sig-proxy', 'disable-content-trust', 'help', 'use-api-socket'))
# Short options that take a value; the others (d, i, t, P, q) do not.
VALUE_SHORT = frozenset('acehlmpuvw')


def is_minio(word):
    return 'minio' in word.lower()


def logical_lines(text):
    """(line number, text) of each line with its backslash continuations
    joined, comment lines (# or //) left out."""
    out, buf, start = [], [], None
    for n, line in enumerate(text.split('\n'), 1):
        if not buf and line.lstrip().startswith(('#', '//')):
            continue
        if start is None:
            start = n
        if line.endswith('\\'):
            buf.append(line[:-1])
            continue
        buf.append(line)
        out.append((start, ' '.join(buf)))
        buf, start = [], None
    if buf:
        out.append((start, ' '.join(buf)))
    return out


def words(command):
    try:
        return shlex.split(command, comments=False)
    except ValueError:
        return command.split()


def image_of(args):
    """The image operand of a docker run's arguments, or None."""
    i = 0
    while i < len(args):
        a = args[i]
        if a == '--':
            return args[i + 1] if i + 1 < len(args) else None
        if a.startswith('--'):
            if '=' not in a and a[2:] not in BOOL_LONG:
                i += 1
        elif a.startswith('-') and len(a) > 1:
            for j, c in enumerate(a[1:], 1):
                if c in VALUE_SHORT:
                    if j == len(a) - 1:
                        i += 1
                    break
        else:
            return a
        i += 1
    return None


def settings(text):
    """{VAR: [values]} of every VAR=value and YAML `VAR: value` in TEXT."""
    out = {}
    for m in re.finditer(r'(?:^|[\s;(])(?:(?:export|local|readonly|declare(?:\s+-\w+)*)\s+)?'
                         r'([A-Za-z_][A-Za-z0-9_]*)=("[^"\n]*"|\'[^\'\n]*\'|[^\s;)]*)', text, re.MULTILINE):
        out.setdefault(m.group(1), []).append(m.group(2).strip('"\''))
    for m in re.finditer(r'^\s+([A-Za-z_][A-Za-z0-9_]*):[ \t]*("[^"\n]*"|\'[^\'\n]*\'|[^\s#]+)[ \t]*$', text, re.MULTILINE):
        out.setdefault(m.group(1), []).append(m.group(2).strip('"\''))
    return out


def check_run(args, sets):
    """What is wrong with a docker run's arguments, or None."""
    image = image_of(args)
    name = None
    if image is not None:
        m = VAR.match(image)
        name = m and (m.group(1) or m.group(2))
    values = sets.get(name, []) if name else []
    minio = any(is_minio(a) for a in args) or any(is_minio(v) for v in values)
    if not minio:
        return None
    if image is None:
        return 'a docker run of MinIO names no image'
    if image == PINNED:
        return None
    if name and values and all(v == PINNED for v in values):
        return None
    if name:
        return (f'a docker run of MinIO runs {image}, which this file does not set to {PINNED} '
                f'alone ({", ".join(values) or "not set here"})')
    return f'a docker run of MinIO runs {image}, not {PINNED}'


def check_bytes(data):
    """[(line, what)] of every finding in DATA."""
    text = data.decode('utf-8', 'replace')
    found = []
    for n, line in enumerate(text.split('\n'), 1):
        for name in NAMES:
            if name in line:
                found.append((n, f'names {name}'))
    sets = None
    for n, line in logical_lines(text):
        for rule in (IMAGE_KEY, FROM):
            m = rule.match(line)
            if m and is_minio(m.group(1)) and m.group(1) != PINNED:
                found.append((n, f'an image of MinIO that is not {PINNED}: {m.group(1)}'))
        for m in RUN.finditer(line):
            rest = line[m.end():]
            cut = END.search(rest)
            if cut:
                rest = rest[:cut.start()]
            if sets is None:
                sets = settings(text)
            what = check_run(words(rest), sets)
            if what:
                found.append((n, what))
    return found


def excluded(path):
    p = os.path.normpath(path)
    return p in EXCLUDED_FILES or p.startswith(EXCLUDED_DIRS)


def default_files():
    out = subprocess.run(['git', 'ls-files', '-z'], capture_output=True, check=True).stdout.decode('utf-8', 'surrogateescape')
    return [f for f in out.split('\0') if f and not excluded(f) and not os.path.islink(f)]


def main(argv):
    try:
        files = argv or default_files()
    except (OSError, subprocess.CalledProcessError) as e:
        print(f'minio_image_guard: cannot list the files: {e}', file=sys.stderr)
        return 2
    bad = 0
    for f in files:
        try:
            with open(f, 'rb') as fh:
                data = fh.read()
        except OSError as e:
            print(f'minio_image_guard: {f}: {e}', file=sys.stderr)
            return 2
        for n, what in check_bytes(data):
            print(f'{f}:{n}: {what}; take the image through tests/lib/minio-image.sh '
                  f'(the pin is in {PIN_FILE}) and run {PINNED}')
            bad += 1
    if bad:
        print(f'minio_image_guard: {bad} finding(s); MinIO runs only as {PINNED}, and only the pin, '
              f'NOTICE and docs/ name an upstream MinIO image', file=sys.stderr)
        return 1
    print(f'minio_image_guard: {len(files)} files, MinIO runs only as {PINNED} '
          f'and none names an upstream MinIO image')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
