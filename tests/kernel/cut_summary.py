#!/usr/bin/env python3
"""The cut rig's summary: OUT/recordings.tsv and each OUT/NAME/results.tsv as a table.

    cut_summary.py OUT IMAGE [TITLE]

TITLE is the heading's, "Cut rig (M2.T1)" by default; the node B rig
(M2.T2) gives its own.

A recording that was not checked (it ended in the rig's error before
its check) shows what recordings.tsv says of it and the verdicts its
course had recorded (NAME/verdicts.tsv or NAME/*/verdicts.tsv: PIN,
what), which made the recording end 1 and not 2 (the review of #220,
D2). Under the table, the exports that ZFS refused as busy, from each
NAME/export-busy.tsv (cut-record.sh's export_pool, which tries again):
how many, in which recordings, and whether one of them still ended the
recording (#222's S3).
"""
import glob
import json
import os
import sys


def cell(text):
    return text.replace('|', '/')[:400]


def course_verdicts(out, n):
    """The verdicts a recording's course recorded -> [(pin, what)]."""
    found = []
    paths = [os.path.join(out, n, 'verdicts.tsv')] + sorted(glob.glob(os.path.join(out, n, '*', 'verdicts.tsv')))
    for path in paths:
        if os.path.exists(path):
            for line in open(path, errors='replace'):
                f = line.rstrip('\n').split('\t', 1)
                if f[0]:
                    found.append((f[0], f[1] if len(f) > 1 else ''))
    return found


def busy_exports(out, names, said):
    """The line under the table on exports refused as busy."""
    refused, where, failed = 0, [], []
    for n in names:
        path = os.path.join(out, n, 'export-busy.tsv')
        k = sum(1 for line in open(path, errors='replace') if line.strip()) if os.path.exists(path) else 0
        if k:
            refused += k
            where.append(f'{n} ({k})')
        if any(m.startswith('zpool export') and 'busy refusal' in m for m in said.get(n, [])):
            failed.append(n)
    if not refused:
        return 'Busy exports: none.'
    end = (f'; still busy after every wait, the rig\'s error, in {", ".join(failed)}' if failed
           else ', each exported when tried again')
    return (f'Busy exports: {refused} refused tries in {", ".join(where)}{end}. '
            'What held the pool: NAME/export-busy.tsv.')


def main():
    out, image = sys.argv[1], sys.argv[2]
    title = sys.argv[3] if len(sys.argv) > 3 else 'Cut rig (M2.T1)'
    print(f'## {title}, {image}\n')
    zv = os.path.join(out, 'zfs-version.txt')
    if os.path.exists(zv):
        print(f"ZFS: {open(zv).read().strip().replace(chr(10), ', ')}; kernel {os.uname().release}\n")
    names = []
    said = {}
    rec = os.path.join(out, 'recordings.tsv')
    if os.path.exists(rec):
        for line in open(rec):
            f = line.rstrip('\n').split('\t')
            if f and f[0] not in names:
                names.append(f[0])
            if len(f) == 3 and f[1] == 'rig error':
                said.setdefault(f[0], []).append(f[2])
    print('| recording | line | verdict | detail |\n|---|---|---|---|')
    for n in names:
        res = os.path.join(out, n, 'results.tsv')
        if not os.path.exists(res):
            print(f'| {n} | | NOT CHECKED | {cell("; ".join(said.get(n, [])))} |')
            for pin, what in course_verdicts(out, n):
                print(f'| {n} | course_{pin} | FAILED | {cell(what)} |')
            continue
        chk = os.path.join(out, n, 'check.json')
        took = json.load(open(chk)).get('seconds') if os.path.exists(chk) else None
        for line in open(res):
            f = line.rstrip('\n').split('\t')
            if len(f) == 3:
                print(f"| {n} | {f[0]} | {f[1]} | {cell(f[2])} |")
        if took is not None:
            print(f'| {n} | seconds | INFO | {took} |')
    print(f'\n{busy_exports(out, names, said)}')


if __name__ == '__main__':
    main()
