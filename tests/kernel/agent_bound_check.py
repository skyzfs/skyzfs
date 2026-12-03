#!/usr/bin/env python3
"""The agent rig's check of its bound course (abound, part b; M2's exit,
gap (2): an abandoned cut, and node B's import of the cut committed
after it). tests/kernel/bound-record.sh, rec_abound, says what the course
does and what it leaves in DIR/b.

Usage (agent_check.py hands an abound recording on to it):
  agent_bound_check.py NAME DIR DEV_BYTES

DEV_BYTES is the volume's size (cut-record.sh's CUT_CHECK argument).

Environment: as nodeb_check.py's. The volume in object storage is
`cut-NAME`. Each line of results.tsv is KEY, VERDICT, [what it rests
on] and the detail, as agent_check.py's. Exit 1 is a verdict against the
daemon or the agent, 2 the rig's own error (a premise that does not
hold: the course did not make what it names), 0 neither.

- course_PIN (server): what the course saw the agent or the daemon do
  wrong (DIR/b/verdicts.tsv: a publish that failed or did not end, one
  that left node B no snap/T, a daemon that did not stop 0 on SIGTERM).
- premise_first_cut (rig): with the lease held, before the freeze, the
  daemon had counted no cut and uploaded none: the seed is the volume's
  first cut, and the first commit is the one after the thaw.
- premise_abandoned (rig): before the thaw the status counts a cut
  abandoned at the bound and none uploaded.
- premise_seen (rig): from the thaw on, the last status read with
  nothing uploaded names the cut under way (`upload_cut`): the cut the
  first commit is of, U. A read that saw nothing under way before the
  first commit leaves U unknown.
- pin_published (server): the status named T published within 900 s
  of the thaw, the publish ended 0, and node B has snap/T.
- pin_first_after (server): snap/T's row names U, the first cut this
  volume committed, which is after the abandonment, and its group is at
  or past T's createtxg.
- pin_whole (server): the first commit went up whole (`upload_rule` whole,
  `uploaded_whole` 1, in the first read that counts a cut uploaded): the
  seed was never committed, so the cut after it holds the whole volume.
  Where that read already counts two commits, only `uploaded_whole` at
  least 1 is judged, and the line says so.
- pin_carried (server): the seed's blocks reach the bucket by the cut
  after it: the first commit's blocks (`upload_blocks`, with
  `upload_zero_blocks`) are every block of the volume (DEV_BYTES /
  BLOCK), not only those written after the seed. The volume has no
  holes, so a whole cut reads each block. Node B's import and every-copy
  check (pin_nodeb) then show those blocks are the right ones: the
  blocks the pool's create wrote, which no later write touched, are on
  node B only through the seed's map that the cut after it took.
- pin_nodeb (kernel and server): node B, which has only the bucket,
  imports snap/T read-only, finds pool@T, mounts it, compares T's files
  with node A's digests and checks every copy of every block the pool
  reaches (nodeb_check.py's stages).
- ctl_digest: node B on snap/T with one of T's digests changed must fail
  at its files: the comparison is live. Missed, or caught at another
  stage, is a verdict against the rig's check (exit 1).
- obs_bound (INFO): the 32 MiB files written until the abandonment, the
  copies' bytes in the read after it (the abandoned seed's copies are let
  go with it: what is left is the cut that waits) and the bound, and the
  seconds from the thaw until the status named T published.
"""
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import nodeb_check  # noqa: E402
import publish_check  # noqa: E402
from cut_check import RigError  # noqa: E402

COURSES = ('abound',)
# The store's block (crates/skyzfs-blk BLOCK_SIZE), the unit of `upload_blocks`.
BLOCK = 4096


def flat(text):
    return ' '.join(str(text).split())


def read_status(text):
    """`skyzfsd status`'s lines -> {key: value} (the first word, then the rest)."""
    out = {}
    for ln in text.splitlines():
        k, _, v = ln.partition(' ')
        if k and k not in out:
            out[k] = v.strip()
    return out


def read_after_thaw(text):
    """after-thaw.tsv -> [(seconds, {key: value})], in order."""
    rows = []
    for ln in text.splitlines():
        if not ln:
            continue
        f = ln.split('\t')
        if not f[0].isdigit():
            raise RigError(f'after-thaw.tsv: a line that does not begin with its seconds: {ln!r}')
        keys = {}
        for kv in f[1:]:
            k, eq, v = kv.partition('=')
            if not eq:
                raise RigError(f'after-thaw.tsv: not KEY=VALUE: {kv!r}')
            keys[k] = v
        rows.append((int(f[0]), keys))
    return rows


def num(d, k):
    """d[k] as a number, or None where it is not one."""
    v = d.get(k, '')
    return int(v) if re.fullmatch(r'[0-9]+', v) else None


def first_commit(rows):
    """(U, the read that first counts a cut uploaded, its index) from the
    reads after the thaw: U is the cut the last read with nothing
    uploaded names under way (None where that read names none, or where
    the first read already counts one); (None, None, None) where no read
    counts a cut uploaded."""
    for i, (_s, keys) in enumerate(rows):
        n = num(keys, 'uploaded')
        if n is not None and n >= 1:
            if i == 0:
                return None, keys, i
            prev = rows[i - 1][1]
            u = num(prev, 'upload_cut')
            return (u if u and num(prev, 'uploaded') == 0 else None), keys, i
    return None, None, None


def judge_premises(leased, frozen):
    """(premise_first_cut's faults, premise_abandoned's faults)."""
    first = []
    if leased.get('lease') != 'held':
        first.append(f"the lease is {leased.get('lease', 'not said')}, not held")
    if num(leased, 'cuts') != 0:
        first.append(f"the daemon had counted {leased.get('cuts', 'no number of')} cuts before the pool")
    if num(leased, 'uploaded') != 0:
        first.append(f"the daemon had uploaded {leased.get('uploaded', 'no number of')} cuts before the pool")
    ab = []
    a = num(frozen, 'cuts_abandoned')
    if a is None or a < 1:
        ab.append(f"no cut abandoned before the thaw (cuts_abandoned {frozen.get('cuts_abandoned', 'not said')})")
    if num(frozen, 'uploaded') != 0:
        ab.append(f"{frozen.get('uploaded', 'no number of')} cuts uploaded with the store frozen")
    return first, ab


def judge_whole(keys):
    """(pin_whole's faults, a note) from the first read that counts a cut uploaded."""
    up = num(keys, 'uploaded')
    whole = num(keys, 'uploaded_whole')
    if up == 1:
        bad = []
        if keys.get('upload_rule') != 'whole':
            bad.append(f"the first commit went up by rule {keys.get('upload_rule', 'not said')}, not whole")
        if whole != 1:
            bad.append(f"uploaded_whole is {keys.get('uploaded_whole', 'not said')} after the first commit, not 1")
        return bad, 'the first commit went up whole'
    if whole is None or whole < 1:
        return [f'{up} commits in the first read and none whole'], ''
    return [], f'{up} commits in the first read that counts one (only uploaded_whole judged): {whole} whole'


def judge_carried(keys, dev_bytes):
    """pin_carried's faults, and what it saw, from the first read that
    counts a cut uploaded."""
    want = dev_bytes // BLOCK
    up, b, z = num(keys, 'uploaded'), num(keys, 'upload_blocks'), num(keys, 'upload_zero_blocks')
    if b is None or z is None:
        return [f"the read does not say upload_blocks and upload_zero_blocks ({keys.get('upload_blocks')!r}, "
                f"{keys.get('upload_zero_blocks')!r})"], ''
    seen = f'{b} blocks and {z} zero blocks in {up} commit(s), of a volume of {want}'
    if up == 1 and b + z < want:
        return [f'the first commit put {seen}: not the whole volume, so the seed\'s blocks were not carried'], seen
    if up == 1 and b + z > want:
        return [f'the first commit put {seen}: more than the volume holds'], seen
    if up != 1 and b + z < want:
        return [f'{seen}: fewer than the volume\'s'], seen
    return [], seen + (' (more than one commit in the read: at least the volume judged)' if up != 1 else '')


def judge_row(got, u, txg):
    """pin_first_after's faults from snap-row's reading, U and T's createtxg."""
    row = got.get('row')
    if not isinstance(row, dict):
        return [f"node B finds no row of snap/T ({'unreadable' if row == 'unreadable' else 'none'})"]
    bad = []
    if row['number'] != u:
        bad.append(f"snap/T's row names cut {row['number']}, not {u}, the first cut committed after the abandonment")
    if row['group'] < txg:
        bad.append(f"the row's cut is of group {row['group']}, below T's createtxg {txg}")
    return bad


def changed_digest(want):
    """want with its first file's digest changed (the control)."""
    if not want:
        raise RigError('T lists no file')
    k = sorted(want)[0]
    d = want[k]
    return {**want, k: ('0' if d[0] != '0' else '1') + d[1:]}


class Judge:
    def __init__(self, name):
        self.name = name
        self.lines = []
        self.rc = 0

    def put(self, key, verdict, rests, detail):
        self.lines.append(f'{key}\t{verdict}\t{flat(f"[{rests}] {detail}")}')
        print(f'{self.name}: {key}: {verdict}: [{rests}] {flat(detail)}', flush=True)

    def holds(self, key, bad, rests, good):
        if bad:
            self.rc = max(self.rc, 1)
            self.put(key, 'FAILED', rests, '; '.join(bad))
        else:
            self.put(key, 'ok', rests, good)
        return not bad

    def premise(self, key, bad, good):
        if bad:
            self.rc = max(self.rc, 2)
            self.put(key, 'ERROR', 'rig', '; '.join(bad))
        else:
            self.put(key, 'ok', 'rig', good)
        return not bad


def judge_course(name, rdir, dev_bytes, j):
    cdir = os.path.join(rdir, 'b')

    def text_of(path, need=True):
        p = os.path.join(cdir, path)
        if not os.path.exists(p):
            if need:
                raise RigError(f'no b/{path}')
            return ''
        with open(p, errors='replace') as f:
            return f.read()

    for ln in text_of('verdicts.tsv', need=False).splitlines():
        pin, _, what = ln.partition('\t')
        if not re.fullmatch(r'[a-z][a-z_]*', pin) or not what:
            raise RigError(f'b/verdicts.tsv: not PIN, what: {ln!r}')
        j.holds(f'course_{pin}', [what], 'server', '')
    t = text_of('name.txt').strip()
    if not re.fullmatch(r'[A-Za-z0-9_.:-]+', t):
        raise RigError(f'b/name.txt does not name a snapshot: {t!r}')
    pub = [ln.split('\t') for ln in text_of(os.path.join('..', 'published.tsv')).splitlines() if ln]
    mine = [f for f in pub if len(f) == 5 and f[0] == 'b' and f[1] == t and f[2].isdigit()]
    if not mine:
        raise RigError(f'published.tsv has no line of {t} with its createtxg')
    txg = int(mine[0][2])

    leased = read_status(text_of('status-leased.txt'))
    frozen = read_status(text_of('status-frozen.txt'))
    first, ab = judge_premises(leased, frozen)
    j.premise('premise_first_cut', first, 'the lease held, no cut counted and none uploaded before the pool')
    j.premise('premise_abandoned', ab,
              f"{frozen.get('cuts_abandoned')} cut(s) abandoned at the bound before the thaw, none uploaded")
    writes = text_of('writes.txt', need=False).strip()
    last = read_status(text_of(f'status-write-{writes}.txt', need=False)) if writes.isdigit() else {}
    rows = read_after_thaw(text_of('after-thaw.tsv'))
    named = bool(rows) and rows[-1][1].get('publish_last') == t
    u, keys, _i = first_commit(rows)
    j.put('obs_bound', 'INFO', 'server',
          f"{writes or 'no'} files of 32 MiB written until the abandonment; copies {last.get('cut_copied_bytes', '?')} "
          f"bytes held after it (the seed's let go with it), the bound {last.get('cut_bound_bytes', '?')}; "
          + (f'T named published {rows[-1][0]} s after the thaw' if named else 'T not named published'))
    seen = j.premise('premise_seen', [] if u else
                     ['no read after the thaw counts a cut uploaded' if keys is None else
                      'the reads after the thaw saw no cut under way before the first commit'],
                     f'cut {u} under way before the first commit')

    prc = text_of('publish.rc', need=False).strip()
    got = publish_check.read_snap_row(text_of('snaprow.txt')) if os.path.exists(os.path.join(cdir, 'snaprow.txt')) \
        else {'ref': None, 'row': None}
    bad = []
    if not named:
        bad.append('the status did not name T published within 900 s of the thaw')
    if prc != '0':
        bad.append(f'the publish ended {prc or "with no status"}')
    if got['ref'] is None:
        bad.append('node B has no snap/T')
    if not j.holds('pin_published', bad, 'server', f'snap/{t} published after the thaw'):
        return
    if seen:
        j.holds('pin_first_after', judge_row(got, u, txg), 'server',
                f"snap/{t} names cut {u} of group {got['row']['group']} (createtxg {txg}), the first committed, "
                'after the abandonment')
    if keys is not None:
        wb, note = judge_whole(keys)
        j.holds('pin_whole', wb, 'server', note)
        cb, seen_c = judge_carried(keys, dev_bytes)
        j.holds('pin_carried', cb, 'server', seen_c)

    want = nodeb_check.read_sums(text_of(os.path.join('..', f'snap-{t}.sha256')))
    if not want:
        raise RigError(f'snap-{t}.sha256 lists no file')
    nb = nodeb_check.NodeB(rdir, None)
    vol = f'cut-{name}'
    s = nb.verify(vol, f'snap/{t}', t, want, damaged=False)
    failed = s.failed()
    j.holds('pin_nodeb', [f'node B failed at {failed}: {s.text()}'] if failed else [], 'kernel and server', s.text())
    c = nb.verify(vol, f'snap/{t}', t, changed_digest(want), damaged=False)
    st = c.failed()
    j.holds('ctl_digest', [] if st == 'files' else [f"{'missed' if st is None else 'caught at ' + st}: {c.text()}"],
            'shows that the check works', 'caught at files')


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if len(argv) != 3 or not argv[2].isdigit():
        sys.exit(__doc__)
    name, rdir, dev_bytes = argv[0], argv[1], int(argv[2])
    t0 = time.monotonic()
    j = Judge(name)
    try:
        if name not in COURSES:
            raise RigError(f'not the bound course: {name}')
        judge_course(name, rdir, dev_bytes, j)
    except RigError as e:
        j.rc = 2
        j.put('rig_error', 'ERROR', 'rig', str(e))
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        j.rc = 2
        j.put('rig_error', 'ERROR', 'rig', f'{type(e).__name__}: {e}')
    j.put('time', 'INFO', 'rig', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as f:
        f.write(''.join(ln + '\n' for ln in j.lines))
    return j.rc


if __name__ == '__main__':
    sys.exit(main())
