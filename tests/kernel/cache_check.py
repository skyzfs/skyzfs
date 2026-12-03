#!/usr/bin/env python3
"""The cache rig's check (M3.1c, design §5.1's `cache` policy): one
course of tests/kernel/cache-record.sh.

Usage: cache_check.py NAME DIR LOG BASE DEV_BYTES

Called by cut-record.sh as the courses' CUT_CHECK. Environment, for
node B: SKZ_NODEB, SKZ_S3_ENDPOINT, SKZ_S3_BUCKET, AWS_ACCESS_KEY_ID,
AWS_SECRET_ACCESS_KEY.

What the course recorded is in DIR/c (cache-record.sh says each file).
The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv:

- reads_through_base: the seed's last snapshot's files, read through the
  cache volume, whose blocks are all absent at its start, are the seed's
  (the fetch from the base).
- create_base: the cache volume's base, as serve 1's `skyzfsd volume`
  says it, is the seed's head, and rig-base names it too.
- killed_at_point (not cnodesc): serve 2 ended with SIGKILL (137), by
  its hook at the course's point, or by the rig's kill -9 in ckill.
- head_at_kill: node B's head right after the kill, against serve 2's
  base B2 (its `skyzfsd volume`). put:1 and pending:1: head is B2, as
  no commit of serve 2's had landed. swap:1 and advance:1: head is a
  commit whose parent is B2, the first one serve 2 made. ckill: INFO.
- lineage: node B's log at the end reads from head down to the seed's
  head through each commit's parent, and holds the head of the kill:
  nothing of the volume's history was rewritten. At least one commit is
  above the seed's head.
- cut_not_uploaded_twice: the groups of the commits above the seed's
  head never go down, and at swap:1 and advance:1 the commit after the
  kill's head (where there is one) has a later group: the next instance
  found the cut committed and did not upload it again.
- base_is_head: serve 4, started after the end, says as its base the
  commit head names: the base advanced with the last commit and was
  synced.
- bases_advanced: serve 3's status counts at least one advance.
- delta_only: serve 3 uploaded at least one cut; with no whole one
  among them, its last rule is delta. A whole cut is allowed: on a
  cache volume the first cut of a cut state begun anew (a start with
  no intent map to trust, a mismatch) counts the whole volume and holds
  only its present blocks, uploaded as a delta onto the base
  (CutState's present_only, M3.1c; serve 1's first cut was one in run
  47160429413, 102 blocks).
- delta_bound: no absent block was uploaded. serve 3's upload_blocks is
  at most the 4 KiB blocks the cache volume's instances applied as
  writes (the request log, counted with repeats), plus, for each whole
  cut, the distinct blocks they read or wrote (the most a cut of the
  present blocks can hold). Where serve 3 counted a mismatch, INFO.
- at_rest: serve 3 at the end: upload_state idle, no cut held,
  upload_checked not no_descent, upload_eviction allowed.
- nodeb_head: node B imports head read-only and finds the snapshot cend
  with the files node A's cend held; every copy of every block passes.
- ctl_whole_base: node B on rig-base, the seed's head, must not find
  cend's files: CAUGHT, else FAILED (the check would pass a base read as
  head).
- cnodesc: nodesc_moved (node B's commit onto C's head landed),
  nodesc_state (the status says upload_state no_descent and
  upload_eviction stopped), nodesc_no_commit (head 20 s later is still
  node B's commit: C committed nothing onto a head that does not
  descend from its base).
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

The clone courses (clplain, clkill, clrefuse; clone-record.sh) are
handed to clone_check.py, which says their lines.

Exit 1: a line FAILED. Exit 2: a line ERROR (the rig's own), with none
FAILED. Exit 0 otherwise.
"""
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

COURSES = {'cput': 'put:1', 'cpend': 'pending:1', 'cswap': 'swap:1', 'cadv': 'advance:1', 'ckill': 'kill',
           'cnodesc': 'none'}
# clone-record.sh's courses, which clone_check.py judges (main hands them over).
CLONE_COURSES = ('clplain', 'clkill', 'clrefuse')
# The points at which no commit of serve 2's has landed, and those at
# which its first has.
BEFORE_COMMIT = ('put:1', 'pending:1')
AFTER_COMMIT = ('swap:1', 'advance:1')
HEX64 = re.compile(r'[0-9a-f]{64}')
BLOCK = 4096
SECTOR = 512


class RigError(Exception):
    pass


def flat(text):
    return ' '.join(str(text).split())


class Report:
    """The check's lines and its exit: 1 when a line is FAILED, else 2
    when one is ERROR, else 0."""

    def __init__(self, name):
        self.name, self.lines, self.failed, self.error = name, [], False, False

    def put(self, key, verdict, detail):
        self.failed |= verdict == 'FAILED'
        self.error |= verdict == 'ERROR'
        self.lines.append(f'{key}\t{verdict}\t{flat(detail)}')
        print(f'{self.name}: {key}: {verdict}: {flat(detail)}', flush=True)

    @property
    def rc(self):
        return 1 if self.failed else 2 if self.error else 0


def read_head(text):
    """node B's row -> head's commit (hex), or None for `head none`."""
    for ln in text.splitlines():
        f = ln.split('\t')
        if f[0] == 'head' and len(f) >= 2:
            if f[1] == 'none':
                return None
            if HEX64.fullmatch(f[1]):
                return f[1]
            raise RigError(f'a head line that is not a commit: {ln!r}')
    raise RigError('no head line in the row')


def read_log(text):
    """node B's log -> [{'commit', 'parent', 'group', 'epoch'}] from head down."""
    out = []
    for ln in text.splitlines():
        f = ln.split('\t')
        if f == ['commit', 'none']:
            continue
        if len(f) != 5 or f[0] != 'commit' or not HEX64.fullmatch(f[1]) \
                or not (f[2] == 'none' or HEX64.fullmatch(f[2])) \
                or not (f[3] == 'none' or f[3].isdigit()) or not f[4].isdigit():
            raise RigError(f'a log line that is not node B\'s: {ln!r}')
        out.append({'commit': f[1], 'parent': None if f[2] == 'none' else f[2],
                    'group': None if f[3] == 'none' else int(f[3]), 'epoch': int(f[4])})
    for a, b in zip(out, out[1:]):
        if a['parent'] != b['commit']:
            raise RigError(f'node B\'s log is not a chain at {a["commit"][:12]}')
    return out


def read_volume(text):
    """`skyzfsd volume`'s line -> the base (hex), or None for one that began empty."""
    m = re.search(r'(?:^|\s)base=(\S+)', text)
    if not m:
        raise RigError(f'no base= in skyzfsd volume\'s answer: {flat(text)[:200]!r}')
    v = m.group(1)
    if HEX64.fullmatch(v):
        return v
    if v in ('none', '-', ''):
        return None
    raise RigError(f'a base that is not a commit: {v!r}')


def read_copied(text):
    """copy-ref's line -> the commit it copied."""
    for ln in text.splitlines():
        f = ln.split('\t')
        if len(f) == 5 and f[:2] == ['ref', 'copied'] and HEX64.fullmatch(f[4]):
            return f[4]
    raise RigError(f'copy-ref said no copy: {flat(text)[:200]!r}')


def read_status(text):
    """A status file (with drain's first line `seconds N`, or not) -> {key: value}."""
    out = {}
    for ln in text.splitlines():
        k, _, v = ln.partition(' ')
        if k and k not in out:
            out[k] = v.strip()
    return out


def read_kill(text):
    """kill.tsv -> (point, exit status, how)."""
    f = text.strip().split('\t')
    if len(f) != 3:
        raise RigError(f'kill.tsv: not point, status, how: {text.strip()!r}')
    return f[0], f[1], f[2]


def read_sums(text):
    out = {}
    for ln in text.splitlines():
        m = re.fullmatch(r'([0-9a-f]{64}) [ *](.+)', ln)
        if not m:
            raise RigError(f"a checksum line that is not sha256sum's: {ln!r}")
        out[m.group(2)] = m.group(1)
    return out


def read_verdicts(text):
    return [(p[0], p[1] if len(p) > 1 else '') for p in (ln.split('\t', 1) for ln in text.splitlines()) if p[0]]


def _committed(text):
    """The request log -> (op, first block, last block) of each request
    the cache volume's instances answered (its `commit` line, which
    names the request's sectors; an `applied` line names none, only its
    recv's tag)."""
    out = []
    for k, ln in enumerate(text.splitlines()):
        f = ln.split('\t')
        if len(f) < 8 or f[2] != 'commit' or f[4] == 'flush':
            continue
        if not (f[5].isdigit() and f[6].isdigit()):
            raise RigError(f'request log line {k + 1}: a {f[4]} commit whose sector and count are not numbers: '
                           f'{ln[:120]!r}')
        lo, cnt = int(f[5]) * SECTOR, int(f[6]) * SECTOR
        if cnt:
            out.append((f[4], lo // BLOCK, (lo + cnt - 1) // BLOCK))
    return out


def applied_write_blocks(text):
    """The request log -> the 4 KiB blocks of the writes, write-zeroes
    and discards its instances answered, counted with repeats: the bound
    on what delta cuts of those writes can hold."""
    return sum(hi - lo + 1 for op, lo, hi in _committed(text) if op in ('write', 'write_zeroes', 'discard'))


def touched_blocks(text):
    """The request log -> the distinct 4 KiB blocks its instances
    answered a read or a write of: every block that can be present on
    the cache volume, so the most one cut of its present blocks can
    hold."""
    seen = set()
    for _op, lo, hi in _committed(text):
        seen.update(range(lo, hi + 1))
    return len(seen)


def num(st, key):
    v = st.get(key, '')
    return int(v) if v.isdigit() else None


def compare_sums(want, got):
    missing = sorted(set(want) - set(got))
    extra = sorted(set(got) - set(want))
    differ = sorted(k for k in set(want) & set(got) if want[k] != got[k])
    if missing or extra or differ:
        return False, (f'{len(want)} files in the seed; through the cache volume {len(missing)} missing '
                       f'{missing[:3]}, {len(extra)} extra {extra[:3]}, {len(differ)} differ {differ[:3]}')
    return True, f'{len(got)} files, each as the seed held it'


def judge_course(f):
    """The facts of a kill course -> [(key, verdict, detail)]. f holds:
    point, seed_head, base_ref, vol1, vol2, vol4 (bases), kill (point,
    rc, how), kill_head, kill_log, end_log, end_log_rc, end (status),
    written (applied write blocks), seed_sums, read_sums (or None)."""
    out = []
    out += judge_start(f)
    point, rc, how = f['kill']
    if point != f['point']:
        raise RigError(f'kill.tsv names {point}, the course {f["point"]}')
    want_how = 'rig' if point == 'kill' else 'hook'
    ok = rc == '137' and how == want_how
    out.append(('killed_at_point', 'ok' if ok else 'FAILED',
                f'serve 2 ended {rc} ({how}) at {point}' + ('' if ok else f'; wanted 137 ({want_how})')))
    b2 = f['vol2']
    kh = f['kill_head']
    by = {c['commit']: c for c in f['kill_log']}
    if point in BEFORE_COMMIT:
        ok = kh == b2
        out.append(('head_at_kill', 'ok' if ok else 'FAILED',
                    f'head {short(kh)} at the kill, serve 2\'s base {short(b2)}'
                    + ('' if ok else ': a commit landed before the point, or head moved')))
    elif point in AFTER_COMMIT:
        parent = by.get(kh, {}).get('parent') if kh else None
        ok = kh is not None and kh != b2 and parent == b2
        out.append(('head_at_kill', 'ok' if ok else 'FAILED',
                    f'head {short(kh)} at the kill, its parent {short(parent)}, serve 2\'s base {short(b2)}'
                    + ('' if ok else ': not the first commit made onto the base')))
    else:
        out.append(('head_at_kill', 'INFO', f'head {short(kh)} at the kill, serve 2\'s base {short(b2)}'))
    out += judge_lineage(f, point)
    end_head = f['end_log'][0]['commit'] if f['end_log'] else None
    ok = f['vol4'] is not None and f['vol4'] == end_head
    out.append(('base_is_head', 'ok' if ok else 'FAILED',
                f'serve 4\'s base {short(f["vol4"])}, head {short(end_head)}'))
    st = f['end']
    adv = num(st, 'upload_bases_advanced')
    out.append(('bases_advanced', 'ok' if adv and adv >= 1 else 'FAILED',
                f'serve 3 advanced the base {st.get("upload_bases_advanced", "(not said)")} times'))
    up, whole, rule = num(st, 'uploaded'), num(st, 'uploaded_whole'), st.get('upload_rule')
    ok = bool(up) and whole is not None and (whole > 0 or rule == 'delta')
    out.append(('delta_only', 'ok' if ok else 'FAILED',
                f'serve 3 uploaded {st.get("uploaded")}, {st.get("uploaded_whole")} whole, last rule {rule}'))
    blocks, mism = num(st, 'upload_blocks'), num(st, 'upload_mismatches')
    if blocks is None:
        out.append(('delta_bound', 'ERROR', 'serve 3\'s status has no upload_blocks'))
    elif mism:
        out.append(('delta_bound', 'INFO', f'{blocks} blocks uploaded after {mism} mismatches (a mismatch\'s delta '
                    f'holds every present block, fetched ones too); {f["written"]} blocks written'))
    else:
        bound = f['written'] + (whole or 0) * f['touched']
        ok = blocks <= bound
        out.append(('delta_bound', 'ok' if ok else 'FAILED',
                    f'{blocks} blocks uploaded by serve 3 in {up} cuts ({whole} whole), at most {bound}: '
                    f'{f["written"]} 4 KiB blocks applied as writes on the cache volume, and {f["touched"]} '
                    'read or written for each whole cut' + ('' if ok else ': more, so absent blocks went up')))
    bad = []
    if st.get('upload_state') != 'idle':
        bad.append(f'upload_state {st.get("upload_state")}')
    if st.get('cuts_held') != '0':
        bad.append(f'cuts_held {st.get("cuts_held")}')
    if st.get('upload_checked') == 'no_descent':
        bad.append('upload_checked no_descent')
    if st.get('upload_eviction') != 'allowed':
        bad.append(f'upload_eviction {st.get("upload_eviction")}')
    out.append(('at_rest', 'FAILED' if bad else 'ok',
                '; '.join(bad) if bad else 'idle, nothing held, eviction allowed, upload_checked '
                f'{st.get("upload_checked")}'))
    return out


def judge_start(f):
    """The lines both kinds of course have: the fetch through the base, and the base."""
    out = []
    if f['read_sums'] is None:
        out.append(('reads_through_base', 'FAILED', 'the seed\'s files could not be read through the cache volume'))
    else:
        ok, d = compare_sums(f['seed_sums'], f['read_sums'])
        out.append(('reads_through_base', 'ok' if ok else 'FAILED', d))
    ok = f['vol1'] is not None and f['vol1'] == f['seed_head'] == f['base_ref']
    out.append(('create_base', 'ok' if ok else 'FAILED',
                f'serve 1\'s base {short(f["vol1"])}, the seed\'s head {short(f["seed_head"])}, rig-base '
                f'{short(f["base_ref"])}'))
    return out


def judge_lineage(f, point):
    out = []
    log = f['end_log']
    names = [c['commit'] for c in log]
    bad = []
    if f['end_log_rc'] != '0':
        bad.append(f'node B could not read the whole log (exit {f["end_log_rc"]})')
    if f['seed_head'] not in names:
        bad.append(f'the seed\'s head {short(f["seed_head"])} is not below head')
        above = log
    else:
        above = log[:names.index(f['seed_head'])]
        if not above:
            bad.append('no commit above the seed\'s head')
    if f['kill_head'] is not None and f['kill_head'] not in names:
        bad.append(f'the head at the kill {short(f["kill_head"])} is not below head')
    out.append(('lineage', 'FAILED' if bad else 'ok',
                '; '.join(bad) if bad else f'{len(above)} commits above the seed\'s head, the kill\'s head among '
                'them or the base'))
    bad = []
    groups = [c['group'] for c in reversed(above)]
    if any(g is None for g in groups):
        bad.append('a commit of the cache volume\'s with no group')
    else:
        for a, b in zip(groups, groups[1:]):
            if b < a:
                bad.append(f'group {b} after {a}')
                break
    if point in AFTER_COMMIT and f['kill_head'] in names:
        k = names.index(f['kill_head'])
        if k > 0 and log[k - 1]['group'] is not None and log[k]['group'] is not None \
                and log[k - 1]['group'] <= log[k]['group']:
            bad.append(f'the commit after the kill\'s head has group {log[k - 1]["group"]}, the kill\'s head '
                       f'{log[k]["group"]}: the cut committed before the kill went up again')
    out.append(('cut_not_uploaded_twice', 'FAILED' if bad else 'ok',
                '; '.join(bad) if bad else f'groups {groups[:1] + ["..."] + groups[-1:] if len(groups) > 2 else groups}'
                ' never go down'))
    return out


def judge_nodesc(f):
    """cnodesc's facts -> lines. f: the start's facts, moved (node B's
    commit), state (the status after), after_head."""
    out = judge_start(f)
    m = f['moved']
    out.append(('nodesc_moved', 'ok' if m else 'ERROR', f'node B\'s commit {short(m)}' if m else
                'node B\'s move-head said no head'))
    st = f['state']
    bad = []
    if st.get('upload_state') != 'no_descent':
        bad.append(f'upload_state {st.get("upload_state")}')
    if st.get('upload_eviction') != 'stopped':
        bad.append(f'upload_eviction {st.get("upload_eviction")}')
    out.append(('nodesc_state', 'FAILED' if bad else 'ok',
                '; '.join(bad) + ', not no_descent and stopped' if bad else
                f'no_descent, eviction stopped, upload_checked {st.get("upload_checked")}'))
    ok = m is not None and f['after_head'] == m
    out.append(('nodesc_no_commit', 'ok' if ok else 'FAILED',
                f'head 20 s on {short(f["after_head"])}, node B\'s commit {short(m)}'
                + ('' if ok else ': the cache volume committed onto a head not of its base')))
    return out


def judge_control(failed, imported, copies):
    """ctl_whole_base: node B on rig-base, the seed's head, a whole pool
    without cend. CAUGHT where it fails at the snapshot, with the import
    and every copy passing (the base is a whole pool, so that what tells
    it from head is cend alone); else FAILED."""
    if failed == 'snapshot' and imported and copies:
        return 'CAUGHT', 'node B on rig-base imports a whole pool with no cend'
    if failed is None:
        return 'FAILED', ('node B on rig-base, the seed\'s head, passed every stage: the check cannot tell the base '
                          'from head')
    return 'FAILED', (f'node B on rig-base failed at {failed}' + ('' if imported else ', and did not import')
                      + ('' if copies else ', and a copy failed') + ': the seed is not a whole pool without cend')


def short(h):
    return h[:12] if h else 'none'


def text(cdir, fn, must=True):
    p = os.path.join(cdir, fn)
    if not os.path.exists(p):
        if must:
            raise RigError(f'no {fn}')
        return None
    with open(p, errors='replace') as fh:
        return fh.read()


def start_facts(rdir, cdir):
    snap = text(cdir, 'seed-snap.txt').strip()
    read = text(cdir, 'seed-read.sha256', must=False)
    return {'seed_head': read_head(text(cdir, 'seed-row.txt')),
            'base_ref': read_copied(text(cdir, 'base-ref.txt')),
            'vol1': read_volume(text(cdir, 'volume-1.txt')),
            'seed_sums': read_sums(text(rdir, f'snap-{snap}.sha256')),
            'read_sums': None if read is None or text(cdir, 'seed-read.err', must=False) else read_sums(read)}


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    if sys.argv[1] in CLONE_COURSES:
        # The clone courses (M3.2) run under this rig as well: their check.
        import clone_check
        return clone_check.main()
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    cdir = os.path.join(rdir, 'c')
    t0 = time.monotonic()
    rep = Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a cache course: {name}')
        for pin, why in read_verdicts(text(cdir, 'verdicts.tsv', must=False) or ''):
            rep.put(f'course_{pin}', 'FAILED', why)
        f = start_facts(rdir, cdir)
        if name == 'cnodesc':
            moved = None
            for ln in text(cdir, 'moved.txt').splitlines():
                p = ln.split('\t')
                if p[0] == 'head' and len(p) == 2 and HEX64.fullmatch(p[1]):
                    moved = p[1]
            f.update(moved=moved, state=read_status(text(cdir, 'nodesc-status.txt')),
                     after_head=read_head(text(cdir, 'row-after.txt')))
            for line in judge_nodesc(f):
                rep.put(*line)
        else:
            f.update(point=COURSES[name], vol2=read_volume(text(cdir, 'volume-2.txt')),
                     vol4=read_volume(text(cdir, 'volume-4.txt')), kill=read_kill(text(cdir, 'kill.tsv')),
                     kill_head=read_head(text(cdir, 'kill-row.txt')), kill_log=read_log(text(cdir, 'kill-log.txt')),
                     end_log=read_log(text(cdir, 'end-log.txt')),
                     end_log_rc=text(cdir, 'end-log.txt.rc').strip(),
                     end=read_status(text(cdir, 'end-status.txt')),
                     written=applied_write_blocks(text(rdir, 'requests.tsv')),
                     touched=touched_blocks(text(rdir, 'requests.tsv')))
            for line in judge_course(f):
                rep.put(*line)
            import nodeb_check
            node = nodeb_check.NodeB(rdir, None)
            want = read_sums(text(cdir, 'cend.sha256'))
            seen = node.verify(f'cut-{name}', 'head', 'cend', want, damaged=False, userland_first=True)
            whole = all(seen.ok(s) for s in nodeb_check.STAGES)
            rep.put('nodeb_head', 'ok' if whole else 'FAILED', seen.text())
            if seen.hung:
                raise RigError(f'node B\'s {seen.hung} on head did not end: the control is not run on this machine')
            seen = node.verify(f'cut-{name}', 'rig-base', 'cend', want, damaged=False, userland_first=True)
            verdict, d = judge_control(seen.failed(), seen.ok('import'), seen.ok('copies'))
            rep.put('ctl_whole_base', verdict, f'{d}: {seen.text()}')
    except RigError as e:
        rep.put('rig_error', 'ERROR', str(e))
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        rep.put('rig_error', 'ERROR', f'{type(e).__name__}: {e}')
    rep.put('time', 'INFO', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as fh:
        fh.write(''.join(ln + '\n' for ln in rep.lines))
    return rep.rc


if __name__ == '__main__':
    sys.exit(main())
