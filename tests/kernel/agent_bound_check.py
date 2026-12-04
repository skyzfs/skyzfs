#!/usr/bin/env python3
"""The agent rig's check of its bound courses (parts b and bd; M2's exit,
gap (2): an abandoned cut, and node B's import of the cut committed
after it). tests/kernel/bound-record.sh says what each course does and
what it leaves in DIR/b: abound, the volume's seed abandoned and the
first cut after it uploaded whole; aboundd, a delta on a committed base
abandoned and the cut after it, which takes its map, uploaded as a delta
on the same base.

Usage (agent_check.py hands a bound recording on to it):
  agent_bound_check.py NAME DIR DEV_BYTES

DEV_BYTES is the volume's size (cut-record.sh's CUT_CHECK argument).

Environment: as nodeb_check.py's. The volume in object storage is
`cut-NAME`. Each line of results.tsv is KEY, VERDICT, [what it rests
on] and the detail, as agent_check.py's. Exit 1 when the course itself
saw the daemon or the agent fail (course_PIN) or one of pin_published,
pin_nodeb and pin_no_mismatch FAILED (FREE_PINS: they judge what was
published whatever the set-up was); else 2 when a premise does not hold
(the course did not make what it names, and the other pins rest on
nothing); else 1 when a line is FAILED (a verdict against the daemon or
the agent, or a control missed, against the rig's check), even beside
the rig's own error; else 2 for the rig's own error; else 0.

Node B judges every image in userland first (nodeb_check's
userland_first): zdb, which can be killed, before the kernel's import,
and an image zdb finds damaged is never imported. A kernel step that
does not end is the stage's failure; the controls after it are not
tried (ERROR), as the pool may be parked in the kernel.

Both courses:
- course_PIN (server): what the course saw the agent or the daemon do
  wrong (DIR/b/verdicts.tsv: a publish that failed or did not end, one
  that left node B no snap/T, a daemon that did not stop 0 on SIGTERM).
- premise_abandoned (rig): before the thaw the status counts a cut
  abandoned at the bound since the freeze, and no more cuts uploaded
  than before it.
- premise_seen (rig): from the thaw on, the last status read before the
  first commit (status-frozen.txt where the first read already counts
  it) names the cut under way (`upload_cut`): U, the cut the first
  commit is of. A run with no commit after the thaw has no premise to
  hold here: pin_published says what failed.
- pin_published (server): the status named T published within 900 s
  of the thaw, the publish ended 0, and node B has snap/T.
- pin_first_after (server): snap/T's row names U, and its group is at
  or past T's createtxg.
- pin_held (server): U is not newer than the newest cut before the thaw
  (`cuts` in status-frozen.txt): the cut that took the abandoned one's
  map, held at the abandonment, and not a cut made after the thaw (a
  daemon that drops the map at the bound and then gives up its cuts at
  a mismatch commits a later cut).
- pin_no_mismatch (server): `upload_mismatches` and
  `upload_abandoned_at_mismatch` do not change from before the freeze to
  the first commit: the uploader never found its row at odds with a cut,
  as it does when the abandoned map does not reach the cut after it.
- pin_nodeb (kernel and server): node B, which has only the bucket,
  checks every copy of every block the pool reaches with zdb, imports
  snap/T read-only, finds pool@T, mounts it and compares T's files with
  node A's digests (nodeb_check.py's stages).
- ctl_digest: node B on snap/T with one of T's digests changed must fail
  at its files: the comparison is live. Missed, or caught at another
  stage, is a verdict against the rig's check (exit 1).
- obs_bound (INFO): the 32 MiB files written until the abandonment, the
  copies' bytes in the read after it (the abandoned cut's copies are
  let go with it: what is left is the cut that waits) and the bound, and
  the seconds from the thaw until the status named T published.

abound:
- premise_first_cut (rig): with the lease held, before the freeze, the
  daemon had counted no cut and uploaded none: the seed is the volume's
  first cut, and the first commit is the one after the thaw.
- pin_whole (server): the first commit went up whole (`upload_rule` whole,
  `uploaded_whole` 1, in the first read that counts a cut uploaded): the
  seed was never committed, so the cut after it holds the whole volume.
  Where that read already counts two commits, only `uploaded_whole` at
  least 1 is judged, and the line says so.
- obs_read_whole (INFO): the first commit's blocks (`upload_blocks`,
  with `upload_zero_blocks`) against the volume's. A whole cut reads
  every block whatever its maps, so this is what pin_whole implies, not
  a sign that the seed's map reached the cut after it: pin_held and
  pin_no_mismatch are (review of #201, B3).

aboundd (the delta; K0 the base, C1 the cut abandoned, U as above):
- premise_base (rig): before the freeze the uploader was idle with no cut
  held, node B's row named K0 before and after the base's get, the last
  cut in the request log before the freeze is K0, and the base image is
  the volume's size.
- premise_one_group (rig): C1, the first cut after K0, comes after the
  freeze and before the status read after it, and its map (the blocks
  the request log writes between K0's cut and C1's) holds at least A's
  blocks: A went in one group, so the copies that pass the bound are
  C1's. Where it fails, the line gives the dmu_tx counters that moved.
- obs_dmu_tx (INFO): the kstat /proc/spl/kstat/zfs/dmu_tx before the
  kept files and after A's sync: the transactions assigned, and the
  counters of a wait for a later group that moved (dmu_tx_quota is the
  space reservation, which bound-record.sh lifts with
  spa_asize_inflation 1 for A's write; dmu_tx_dirty_* the dirty data).
- pin_delta (server): no cut went up whole from the base to the first
  commit (`uploaded_whole` unchanged), and the rule the read names is
  delta (the first commit's, or the last's where the read counts more
  than one): U went up onto K0's row.
- pin_carried (server): the blocks the first commit put (`upload_blocks`
  and `upload_zero_blocks`, less the base's) are at least those the
  request log changes between K0's cut and U's: C1's blocks, which only
  the map U took from it names, among them. Where the read counts more
  than one commit, the sum is judged, and the line says so.
- pin_handover (server): snap/T differs from the base in every one of
  the blocks only C1's map named (those of A and of the kept files, of
  random data, that no later write changed until U). A snap/T with the
  base's content in all of them is what a map dropped at the
  abandonment leaves (second look at #201, B8), and in some of them
  what a map handed over in part leaves (third look, N4). Where it holds
  the base's content in all of them, the control is not built (INFO),
  as snap/T already is the image it would make.
- ctl_handover: snap/T's image (from node B) with K0's content put back
  in the blocks C1's map names and no later write changed (C1's own,
  which U holds only through the handed map), put by the stand-in as
  `cut-NAME-handover` and its snap/T judged by node B with zdb first
  (userland_first; an image zdb finds damaged is never imported). It
  must fail at the import, the snapshot, the mount, the files or the
  copies; caught at the refs or the content is the rig's error (the
  stand-in's put went wrong). Missed is a verdict against the rig's
  check (exit 1); where the later writes changed every block of C1's
  map, no block tells a handed map from a dropped one: not built
  (ERROR).
- obs_handover (INFO): C1's blocks, those of them no later write
  changed, and those whose content the control changes.
"""
import os
import re
import shutil
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cut_daemon_check  # noqa: E402
import nodeb_check  # noqa: E402
import publish_check  # noqa: E402
from cut_check import RigError  # noqa: E402

COURSES = ('abound', 'aboundd')
# The store's block (crates/skyzfs-blk BLOCK_SIZE), the unit of `upload_blocks`.
BLOCK = 4096
# Where node B's control is caught (nodeb_check's stages past the get).
CTL_STAGES = ('import', 'snapshot', 'mount', 'files', 'copies')
MISMATCH_KEYS = ('upload_mismatches', 'upload_abandoned_at_mismatch')
# Pins that hold for any publish, whatever the course set up: a premise
# that fails does not make them rest on nothing (second look at #201,
# D11). The others (GATED_PINS) rest on the set-up. Judge.holds refuses
# a key in neither table (review of #205, R1): a new pin is classified
# on purpose, whatever its spelling.
FREE_PINS = ('pin_published', 'pin_nodeb', 'pin_no_mismatch')
GATED_PINS = ('pin_first_after', 'pin_held', 'pin_whole', 'pin_delta', 'pin_carried', 'pin_handover',
              'ctl_digest', 'ctl_handover')
# The dmu_tx kstat's counters of a transaction that waited for a later
# group (dmu_tx_assign's ERESTART causes), read around A's write.
DMU_TX = '/proc/spl/kstat/zfs/dmu_tx'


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


def first_commit(rows, frozen=None, before=0):
    """(U, the read that first counts more than BEFORE cuts uploaded, its
    index) from the reads after the thaw: U is the cut the read before it
    names under way, where that read counts BEFORE uploaded (status-frozen,
    FROZEN, before the first read); None where it names none. (None, None,
    None) where no read counts a commit."""
    for i, (_s, keys) in enumerate(rows):
        n = num(keys, 'uploaded')
        if n is not None and n > before:
            prev = rows[i - 1][1] if i else (frozen or {})
            u = num(prev, 'upload_cut')
            return (u if u and num(prev, 'uploaded') == before else None), keys, i
    return None, None, None


def judge_premises(leased, frozen):
    """(premise_first_cut's faults, premise_abandoned's faults) of abound."""
    first = []
    if leased.get('lease') != 'held':
        first.append(f"the lease is {leased.get('lease', 'not said')}, not held")
    if num(leased, 'cuts') != 0:
        first.append(f"the daemon had counted {leased.get('cuts', 'no number of')} cuts before the pool")
    if num(leased, 'uploaded') != 0:
        first.append(f"the daemon had uploaded {leased.get('uploaded', 'no number of')} cuts before the pool")
    return first, judge_abandoned(frozen, 0, 0)


def judge_abandoned(frozen, abandoned0, uploaded0):
    """premise_abandoned's faults: a cut abandoned since the freeze, none uploaded."""
    ab = []
    a = num(frozen, 'cuts_abandoned')
    if a is None or a <= abandoned0:
        ab.append(f"no cut abandoned before the thaw (cuts_abandoned {frozen.get('cuts_abandoned', 'not said')}, "
                  f'{abandoned0} before the freeze)')
    if num(frozen, 'uploaded') != uploaded0:
        ab.append(f"{frozen.get('uploaded', 'no number of')} cuts uploaded with the store frozen, {uploaded0} before")
    return ab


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


def read_whole(keys, dev_bytes):
    """obs_read_whole's text: the first commit's blocks against the volume's."""
    want = dev_bytes // BLOCK
    up, b, z = num(keys, 'uploaded'), num(keys, 'upload_blocks'), num(keys, 'upload_zero_blocks')
    if b is None or z is None:
        return f"the read does not say upload_blocks and upload_zero_blocks ({keys.get('upload_blocks')!r}, " \
               f"{keys.get('upload_zero_blocks')!r})"
    return (f'{b} blocks and {z} zero blocks in {up} commit(s), of a volume of {want}: '
            + ('every block' if b + z == want else 'not every block' if up == 1 else 'more than one commit')
            + '; a whole cut reads every block whatever its maps (pin_whole), so this does not show the handover')


def judge_held(u, frozen):
    """pin_held's faults: U no newer than the newest cut before the thaw."""
    c = num(frozen, 'cuts')
    if c is None:
        return [f"status-frozen.txt does not say cuts ({frozen.get('cuts')!r})"]
    if u > c:
        return [f'the first commit is of cut {u}, newer than the {c} cuts counted before the thaw: a cut made after '
                'the thaw, not the one that took the abandoned map']
    return []


def judge_no_mismatch(ref, reads):
    """pin_no_mismatch's faults: the mismatch counts of every read in READS
    ([(what, {key: value})]) are REF's."""
    bad = []
    for k in MISMATCH_KEYS:
        r = num(ref, k)
        if r is None:
            raise RigError(f'the status before the freeze does not say {k} ({ref.get(k)!r})')
        for what, d in reads:
            v = num(d, k)
            if v is None:
                raise RigError(f'{what} does not say {k} ({d.get(k)!r})')
            if v != r:
                bad.append(f'{k} {v} in {what}, {r} before the freeze')
                break
    return bad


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


def judge_delta(keys, base):
    """pin_delta's faults and a note, from the first read that counts a
    commit after the base's status BASE."""
    w0, w = num(base, 'uploaded_whole'), num(keys, 'uploaded_whole')
    up = (num(keys, 'uploaded') or 0) - (num(base, 'uploaded') or 0)
    bad = []
    if w0 is None or w is None:
        bad.append(f"uploaded_whole not said ({base.get('uploaded_whole')!r} at the base, "
                   f"{keys.get('uploaded_whole')!r} at the first commit)")
    elif w != w0:
        bad.append(f'{w - w0} cut(s) went up whole between the base and the first commit')
    if keys.get('upload_rule') != 'delta':
        # With more than one commit in the read, upload_rule names the
        # last: delta too, where uploaded_whole did not move (the review
        # of #206, S3).
        bad.append(f"the {'first' if up == 1 else 'last'} commit went up by rule "
                   f"{keys.get('upload_rule', 'not said')}, not delta")
    note = 'the first commit went up as a delta onto the base' if up == 1 else \
        f'{up} commits in the first read that counts one; uploaded_whole unchanged across it and the last by rule ' \
        'delta, so each went up as a delta'
    return bad, note


def changed(records, lo, hi):
    """The blocks the records with index in (LO, HI] change: writes and
    write-zeroes (a discard changes no content in the store)."""
    out = set()
    for r in records[lo + 1:hi + 1]:
        f = r['flags']
        if r['bytes'] and (f == [] or 'discard' in f):
            out.update(range(r['offset'] // BLOCK, (r['offset'] + r['bytes'] - 1) // BLOCK + 1))
    return out


def read_log(rdir):
    """DIR/requests.tsv and DIR/marks.tsv -> (records, {cut number: dcut},
    {mark: record index}) of the one instance the course serves."""
    with open(os.path.join(rdir, 'requests.tsv'), errors='replace') as f:
        inst = cut_daemon_check.parse_log(f.read())
    if len(inst) != 1:
        raise RigError(f'the request log has {len(inst)} instances of the daemon, not 1')
    with open(os.path.join(rdir, 'marks.tsv'), errors='replace') as f:
        marks = cut_daemon_check.read_marks(f.read())
    records, dcuts = cut_daemon_check.records_of(cut_daemon_check.log_lines(inst), marks)
    cuts = {}
    for c in dcuts:
        if not c['number'].isdigit():
            raise RigError(f"request log line {c['line']}: a cut whose number is {c['number']!r}")
        cuts[int(c['number'])] = c
    at = {r['mark']: r['i'] for r in records if 'mark' in r['flags']}
    return records, cuts, at


def read_turn(text):
    """b/txg-turn.txt -> (the pool's open group when zfs_txg_timeout was
    raised, the one open after the zpool sync that follows: A's)."""
    f = text.split()
    if len(f) != 2 or not all(x.isdigit() for x in f) or int(f[1]) <= int(f[0]):
        raise RigError(f'b/txg-turn.txt is not the open group before and after the sync: {text!r}')
    return int(f[0]), int(f[1])


def handover_blocks(records, cuts, at, k0, u):
    """(premise_base's and premise_one_group's faults, C1's blocks, those of
    them no later write changed until U's cut, all blocks changed from K0's
    cut to U's). With U None (no commit seen), the last two are empty."""
    base_f, one_f, none = [], [], (set(), set(), set())
    for m in ('boundd-base', 'freeze-b', 'boundd-held'):
        if m not in at:
            raise RigError(f'marks.tsv has no mark {m}')
    if k0 not in cuts:
        base_f.append(f"the request log has no cut {k0}, the one head's row names")
        return (base_f, one_f) + none
    before = [n for n, c in cuts.items() if c['prefix'] < at['boundd-base']]
    if max(before, default=None) != k0:
        base_f.append(f"the last cut before the freeze is {max(before, default='none')}, not {k0}, the one head's "
                      'row names')
    c1 = cuts.get(k0 + 1)
    if c1 is None:
        one_f.append(f'the request log has no cut after {k0}')
        return (base_f, one_f) + none
    if not at['freeze-b'] < c1['prefix'] < at['boundd-held']:
        one_f.append(f'cut {k0 + 1} is not between the freeze and the read after A')
    m1 = changed(records, cuts[k0]['prefix'], c1['prefix'])
    if u is None:
        return base_f, one_f, m1, set(), set()
    if u not in cuts:
        raise RigError(f'the request log has no cut {u}, the first committed after the thaw')
    later = changed(records, c1['prefix'], cuts[u]['prefix'])
    return base_f, one_f, m1, m1 - later, m1 | later


def read_row_text(text, what):
    """node B's `row` -> (head, (state, number, group)), or RigError."""
    got = cut_daemon_check.read_row(text, what)
    if got['cut'] is None or got['head'] is None:
        raise RigError(f'{what}: no head or no row: {flat(text)[:200]}')
    return got['head'], got['cut']


def put_back(image, base, blocks):
    """IMAGE with BASE's content in BLOCKS; (the count of blocks it changed,
    the blocks that already held the base's content, in order)."""
    n, same = 0, []
    with open(image, 'r+b') as dst, open(base, 'rb') as src:
        for b in sorted(blocks):
            src.seek(b * BLOCK)
            old = src.read(BLOCK)
            dst.seek(b * BLOCK)
            cur = dst.read(BLOCK)
            if len(old) != BLOCK or len(cur) != BLOCK:
                raise RigError(f'block {b} is past the end of the base or the image')
            if old != cur:
                dst.seek(b * BLOCK)
                dst.write(old)
                n += 1
            else:
                same.append(b)
    return n, same


def last_writes(records, lo, hi, blocks):
    """{block: the size in bytes of the last record in (LO, HI] that
    changed it}, for each of BLOCKS that one changed."""
    want, out = set(blocks), {}
    for r in records[lo + 1:hi + 1]:
        f = r['flags']
        if r['bytes'] and (f == [] or 'discard' in f):
            for b in range(r['offset'] // BLOCK, (r['offset'] + r['bytes'] - 1) // BLOCK + 1):
                if b in want:
                    out[b] = r['bytes']
    return out


def equal_said(same, records, lo, hi, most=5):
    """The first MOST blocks of SAME, each with the size of the write in
    C1 (records (LO, HI]) that last wrote it: a lone metadata block told
    from a lost range. The blocks asked of last_writes and those said are
    one slice (the review of #206, nit)."""
    first = same[:most]
    sizes = last_writes(records, lo, hi, first)
    said = ', '.join(f'{b} ({sizes[b]} B write)' if b in sizes else f'{b} (no write of C1 found)'
                     for b in first)
    return f"; the first equal: {said}{', ...' if len(same) > most else ''}"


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
        self.failed = False
        self.error = False
        self.premise_failed = False
        # A verdict the course itself saw (course_PIN), and a pin that holds
        # for any publish whatever the set-up (FREE_PINS), rest on no premise.
        self.course_failed = False
        self.free_failed = False

    @property
    def rc(self):
        if self.course_failed or self.free_failed:
            return 1
        if self.premise_failed:
            return 2
        return 1 if self.failed else 2 if self.error else 0

    def put(self, key, verdict, rests, detail):
        self.lines.append(f'{key}\t{verdict}\t{flat(f"[{rests}] {detail}")}')
        print(f'{self.name}: {key}: {verdict}: [{rests}] {flat(detail)}', flush=True)

    def holds(self, key, bad, rests, good):
        if key not in FREE_PINS and key not in GATED_PINS and not key.startswith('course_'):
            raise ValueError(f'{key}: in neither FREE_PINS nor GATED_PINS')
        if bad:
            self.failed = True
            if key in FREE_PINS:
                self.free_failed = True
            self.put(key, 'FAILED', rests, '; '.join(bad))
        else:
            self.put(key, 'ok', rests, good)
        return not bad

    def premise(self, key, bad, good):
        if bad:
            self.premise_failed = True
            self.put(key, 'ERROR', 'rig', '; '.join(bad))
        else:
            self.put(key, 'ok', 'rig', good)
        return not bad

    def rig_error(self, text):
        self.error = True
        self.put('rig_error', 'ERROR', 'rig', text)


class Course:
    """A course's files in DIR/b."""

    def __init__(self, rdir):
        self.rdir = rdir
        self.cdir = os.path.join(rdir, 'b')

    def text(self, path, need=True):
        p = os.path.join(self.cdir, path)
        if not os.path.exists(p):
            if need:
                raise RigError(f'no b/{path}')
            return ''
        with open(p, errors='replace') as f:
            return f.read()

    def status(self, path):
        return read_status(self.text(path))


def course_verdicts(c, j):
    for ln in c.text('verdicts.tsv', need=False).splitlines():
        pin, _, what = ln.partition('\t')
        if not re.fullmatch(r'[a-z][a-z_]*', pin) or not what:
            raise RigError(f'b/verdicts.tsv: not PIN, what: {ln!r}')
        j.holds(f'course_{pin}', [what], 'server', '')
        j.course_failed = True


def snapshot_of(c):
    """(T, its createtxg)."""
    t = c.text('name.txt').strip()
    if not re.fullmatch(r'[A-Za-z0-9_.:-]+', t):
        raise RigError(f'b/name.txt does not name a snapshot: {t!r}')
    pub = [ln.split('\t') for ln in c.text(os.path.join('..', 'published.tsv')).splitlines() if ln]
    mine = [f for f in pub if len(f) == 5 and f[0] == 'b' and f[1] == t and f[2].isdigit()]
    if not mine:
        raise RigError(f'published.tsv has no line of {t} with its createtxg')
    return t, int(mine[0][2])


def obs_bound(c, j, rows, t):
    writes = c.text('writes.txt', need=False).strip()
    last = read_status(c.text(f'status-write-{writes}.txt', need=False)) if writes.isdigit() else {}
    named = bool(rows) and rows[-1][1].get('publish_last') == t
    j.put('obs_bound', 'INFO', 'server',
          f"{writes or 'no'} files of 32 MiB written until the abandonment; copies {last.get('cut_copied_bytes', '?')} "
          f"bytes held after it (the abandoned cut's let go with it), the bound {last.get('cut_bound_bytes', '?')}; "
          + (f'T named published {rows[-1][0]} s after the thaw' if named else 'T not named published'))
    return named


def seen_premise(j, u, keys):
    """premise_seen (D5 of #201's review: with no commit after the thaw
    there is nothing to name U by, and pin_published says why)."""
    if keys is None:
        j.put('premise_seen', 'INFO', 'rig', 'no read after the thaw counts a commit: no U to name')
        return False
    return j.premise('premise_seen', [] if u else
                     ['the reads after the thaw saw no cut under way before the first commit'],
                     f'cut {u} under way before the first commit')


def published_pin(c, j, named, t):
    prc = c.text('publish.rc', need=False).strip()
    got = publish_check.read_snap_row(c.text('snaprow.txt')) if os.path.exists(os.path.join(c.cdir, 'snaprow.txt')) \
        else {'ref': None, 'row': None}
    bad = []
    if not named:
        bad.append('the status did not name T published within 900 s of the thaw')
    if prc != '0':
        bad.append(f'the publish ended {prc or "with no status"}')
    if got['ref'] is None:
        bad.append('node B has no snap/T')
    return j.holds('pin_published', bad, 'server', f'snap/{t} published after the thaw'), got


def read_kstat(text):
    """A kstat file (two header lines, then `name type value`) -> {name: int}."""
    out = {}
    for ln in text.splitlines()[2:]:
        f = ln.split()
        if len(f) == 3 and f[2].isdigit():
            out[f[0]] = int(f[2])
    return out


def dmu_tx_delta(before, after):
    """The dmu_tx kstat's counters that moved during A's write: which
    limit made a write wait for a later group (dmu_tx_quota: the space
    reservation, spa_asize_inflation's; dmu_tx_dirty_*: the dirty data
    limits; dmu_tx_memory_*: the ARC)."""
    b, a = read_kstat(before), read_kstat(after)
    if not b or not a:
        return 'not recorded'
    moved = [f'{k} +{a[k] - b[k]}' for k in sorted(a) if k in b and a[k] != b[k] and k != 'dmu_tx_assigned']
    return (f"{a.get('dmu_tx_assigned', 0) - b.get('dmu_tx_assigned', 0)} transactions assigned; "
            + (', '.join(moved) if moved else 'no wait counted'))


def nodeb_pins(c, j, nb, vol, t):
    """pin_nodeb and ctl_digest; T's digests."""
    want = nodeb_check.read_sums(c.text(os.path.join('..', f'snap-{t}.sha256')))
    if not want:
        raise RigError(f'snap-{t}.sha256 lists no file')
    # zdb before the kernel, as for the control (review of #201, B9): a
    # damaged published cut is node B's failure and is never imported.
    s = nb.verify(vol, f'snap/{t}', t, want, damaged=False, userland_first=True)
    failed = s.failed()
    j.holds('pin_nodeb', [f'node B failed at {failed}: {s.text()}'] if failed else [], 'kernel and server', s.text())
    if s.hung:
        j.error = True
        j.put('ctl_digest', 'ERROR', 'rig', f"not tried: node B's {s.hung} did not end on snap/{t}")
        return want, s.hung
    ctl = nb.verify(vol, f'snap/{t}', t, changed_digest(want), damaged=False, userland_first=True)
    st = ctl.failed()
    j.holds('ctl_digest', [] if st == 'files' else [f"{'missed' if st is None else 'caught at ' + st}: {ctl.text()}"],
            'shows that the check works', 'caught at files')
    return want, None


def judge_abound(name, c, dev_bytes, j):
    course_verdicts(c, j)
    t, txg = snapshot_of(c)
    leased, frozen = c.status('status-leased.txt'), c.status('status-frozen.txt')
    first, ab = judge_premises(leased, frozen)
    j.premise('premise_first_cut', first, 'the lease held, no cut counted and none uploaded before the pool')
    j.premise('premise_abandoned', ab,
              f"{frozen.get('cuts_abandoned')} cut(s) abandoned at the bound before the thaw, none uploaded")
    rows = read_after_thaw(c.text('after-thaw.tsv'))
    named = obs_bound(c, j, rows, t)
    u, keys, i = first_commit(rows, frozen, 0)
    seen = seen_premise(j, u, keys)
    ok, got = published_pin(c, j, named, t)
    if not ok:
        return
    if seen:
        j.holds('pin_first_after', judge_row(got, u, txg), 'server',
                f"snap/{t} names cut {u} of group {got['row']['group']} (createtxg {txg}), the first committed, "
                'after the abandonment')
        j.holds('pin_held', judge_held(u, frozen), 'server',
                f"cut {u}, held before the thaw ({frozen.get('cuts')} cuts counted then)")
    if keys is not None:
        j.holds('pin_no_mismatch', judge_no_mismatch(leased, [('status-frozen.txt', frozen)] + [
            (f'the read {s} s after the thaw', d) for s, d in rows[:i + 1]]), 'server',
            'no mismatch from the lease to the first commit')
        wb, note = judge_whole(keys)
        j.holds('pin_whole', wb, 'server', note)
        j.put('obs_read_whole', 'INFO', 'server', read_whole(keys, dev_bytes))
    nodeb_pins(c, j, nodeb_check.NodeB(c.rdir, None), f'cut-{name}', t)


def judge_aboundd(name, c, dev_bytes, j):
    course_verdicts(c, j)
    t, txg = snapshot_of(c)
    base, frozen = c.status('status-base.txt'), c.status('status-frozen.txt')
    head1, row1 = read_row_text(c.text('row-base.txt'), 'b/row-base.txt')
    head2, row2 = read_row_text(c.text('row-base2.txt'), 'b/row-base2.txt')
    k0 = row1[1]
    image = c.text('base-image.txt').strip()
    rows = read_after_thaw(c.text('after-thaw.tsv'))
    up0 = num(base, 'uploaded')
    u, keys, i = first_commit(rows, frozen, up0 if up0 is not None else 0)
    records, cuts, at = read_log(c.rdir)
    base_f, one_f, m1, only1, upto_u = handover_blocks(records, cuts, at, k0, u if keys is not None else None)
    if base.get('upload_state') != 'idle' or num(base, 'cuts_held') != 0 or not up0:
        base_f.append(f"the uploader was {base.get('upload_state')} with {base.get('cuts_held')} cuts held and "
                      f"{base.get('uploaded')} uploaded before the freeze")
    if (head1, row1) != (head2, row2):
        base_f.append(f"node B's row moved during the base's get: {row1} under head {head1[:12]}, then {row2} under "
                      f'{head2[:12]}')
    if not (os.path.isfile(image) and os.path.getsize(image) == dev_bytes):
        base_f.append(f'the base image {image!r} is not a file of {dev_bytes} bytes')
    j.premise('premise_base', base_f, f'cut {k0} committed and idle before the freeze, its content read')
    fill = c.text('fill.txt').split()
    if len(fill) != 3 or not all(x.isdigit() for x in fill):
        raise RigError(f'b/fill.txt is not the available bytes, the filler and A in MiB: {fill!r}')
    a_blocks = int(fill[2]) << 20 >> 12
    tx = dmu_tx_delta(c.text('dmu_tx-before.txt', need=False), c.text('dmu_tx-after.txt', need=False))
    # A went in the group the sync left open (review of #215, S2), and C1,
    # once there is one, names at least A's blocks: an empty map is a cut
    # with nothing written in it, before A's.
    g0, g1 = read_turn(c.text('txg-turn.txt'))
    c1 = cuts.get(k0 + 1)
    if c1 is not None and str(c1['txg']) != str(g1):
        one_f.append(f"cut {k0 + 1} is of group {c1['txg']}, not {g1}, the one the sync left open for A "
                     f'(open before the sync: {g0})')
    if c1 is not None and not m1:
        one_f.append(f'cut {k0 + 1} names no block: a cut with nothing written in it came before A\'s')
    elif c1 is not None and len(m1) < a_blocks:
        one_f.append(f'cut {k0 + 1} names {len(m1)} blocks, fewer than A\'s {a_blocks}: A went in more than one group '
                     f'(dmu_tx during A: {tx})')
    j.premise('premise_one_group', one_f,
              f'cut {k0 + 1} after the freeze, of group {g1} (the sync after the raise turned group {g0} to {g1}), '
              f'{len(m1)} blocks in its map (A {a_blocks})')
    j.put('obs_dmu_tx', 'INFO', 'kernel', f'during A\'s write: {tx}')
    j.premise('premise_abandoned', judge_abandoned(frozen, num(base, 'cuts_abandoned') or 0, up0),
              f"{frozen.get('cuts_abandoned')} cut(s) abandoned at the bound in all, "
              f"{base.get('cuts_abandoned')} before the freeze; none uploaded while frozen")
    named = obs_bound(c, j, rows, t)
    seen = seen_premise(j, u, keys)
    ok, got = published_pin(c, j, named, t)
    if not ok:
        return
    if seen:
        bad = judge_row(got, u, txg)
        if u <= k0 + 1:
            bad.append(f'the first commit is of cut {u}: not after {k0 + 1}, the cut abandoned')
        j.holds('pin_first_after', bad, 'server',
                f"snap/{t} names cut {u} of group {got['row']['group']} (createtxg {txg}), the first committed, "
                f'after {k0 + 1}, the cut abandoned')
        j.holds('pin_held', judge_held(u, frozen), 'server',
                f"cut {u}, held before the thaw ({frozen.get('cuts')} cuts counted then)")
    if keys is not None:
        j.holds('pin_no_mismatch', judge_no_mismatch(base, [('status-frozen.txt', frozen)] + [
            (f'the read {s} s after the thaw', d) for s, d in rows[:i + 1]]), 'server',
            'no mismatch from the base to the first commit')
        db, note = judge_delta(keys, base)
        j.holds('pin_delta', db, 'server', note)
        if seen:
            put = sum((num(keys, k) or 0) - (num(base, k) or 0) for k in ('upload_blocks', 'upload_zero_blocks'))
            many = (num(keys, 'uploaded') or 0) - up0 > 1
            j.holds('pin_carried', [f'the first commit put {put} blocks, fewer than the {len(upto_u)} the request log '
                                    f'changes from cut {k0} to cut {u}'] if put < len(upto_u) else [], 'server',
                    f'{put} blocks put, {len(upto_u)} changed from cut {k0} to cut {u}, {len(only1)} of them only '
                    f'in cut {k0 + 1}' + (' (more than one commit in the read: the sum judged)' if many else ''))
    nb = nodeb_check.NodeB(c.rdir, None)
    want, hung = nodeb_pins(c, j, nb, f'cut-{name}', t)
    if not seen:
        return
    if hung:
        j.error = True
        j.put('ctl_handover', 'ERROR', 'rig', f"not tried: node B's {hung} did not end on snap/{t}")
        return
    ctl = os.path.join(os.path.dirname(image), f'{name}-handover.img')
    try:
        rc, out = nb.tool_run(['get', '--volume', f'cut-{name}', '--ref', f'snap/{t}', '--out', ctl])
        if rc:
            raise RigError(f'skyzfs-nodeb get snap/{t}: exit {rc}: {out.strip()[-300:]}')
        n, same = put_back(ctl, image, only1)
        j.put('obs_handover', 'INFO', 'server',
              f'cut {k0 + 1} named {len(m1)} blocks, {len(only1)} of them changed by no later write until cut {u}; '
              f'the control puts back the base\'s content in {n} that differ')
        if not only1:
            j.error = True
            j.put('ctl_handover', 'ERROR', 'rig',
                  f'not built: no block of cut {k0 + 1}\'s map was left unchanged by the later writes')
            return
        # Blocks of A and of the kept files, random data: a snap/T that
        # holds the base's content in every one of them is what a map
        # dropped at the abandonment leaves (second look at #201, B8).
        # Every one of them, not one: a map handed over in part loses
        # blocks too (third look at #201, N4).
        eq = '' if n == len(only1) else \
            equal_said(same, records, cuts[k0]['prefix'], cuts[k0 + 1]['prefix'])
        j.holds('pin_handover', [] if n == len(only1) else [
            f'snap/{t} holds the base\'s content in every one of the {len(only1)} blocks only cut {k0 + 1}\'s '
            f'map named: that map did not reach cut {u}{eq}' if not n else
            f'snap/{t} holds the base\'s content in {len(only1) - n} of the {len(only1)} blocks only cut '
            f'{k0 + 1}\'s map named: part of that map did not reach cut {u}{eq}'], 'server',
            f'snap/{t} differs from the base in {n} of the {len(only1)} blocks only cut {k0 + 1}\'s map named')
        if not n:
            j.put('ctl_handover', 'INFO', 'rig', 'not built: snap/T is already what it would make (pin_handover)')
            return
        nb.put(f'cut-{name}-handover', ctl, t)
    finally:
        if os.path.exists(ctl):
            os.unlink(ctl)
    s = nb.verify(f'cut-{name}-handover', f'snap/{t}', t, want, damaged=True, userland_first=True)
    st = s.failed()
    if st is not None and st not in CTL_STAGES:
        raise RigError(f'the handover control failed at {st}, before node B judged it: {s.text()}')
    j.holds('ctl_handover', [] if st else [f'missed: {s.text()}'], 'shows that the check works',
            f'caught at {st}: {s.text()}')


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if len(argv) != 3 or not argv[2].isdigit():
        sys.exit(__doc__)
    name, rdir, dev_bytes = argv[0], argv[1], int(argv[2])
    t0 = time.monotonic()
    j = Judge(name)
    try:
        if name == 'abound':
            judge_abound(name, Course(rdir), dev_bytes, j)
        elif name == 'aboundd':
            judge_aboundd(name, Course(rdir), dev_bytes, j)
        else:
            raise RigError(f'not a bound course: {name}')
    except RigError as e:
        j.rig_error(str(e))
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        j.rig_error(f'{type(e).__name__}: {e}')
    j.put('time', 'INFO', 'rig', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as f:
        f.write(''.join(ln + '\n' for ln in j.lines))
    # Node B's images are not the artifact's (agent_check.py's main does
    # the same for the other courses).
    img = os.path.join(rdir, 'nodeb', 'img')
    if os.path.isdir(img):
        shutil.rmtree(img)
    return j.rc


if __name__ == '__main__':
    sys.exit(main())
