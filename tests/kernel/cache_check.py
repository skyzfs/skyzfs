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
  its hook at the course's point, or by the rig's kill -9 in ckill; at
  a hook, serve 2's log has the hook's own line for the point, and at
  advance:1 the commit it names is the head at the kill.
- head_at_kill: node B's head right after the kill, against serve 2's
  base B2 (its `skyzfsd volume`). put:1 and pending:1: head is B2, as
  no commit of serve 2's had landed. swap:1 and advance:1: head is a
  commit whose parent is B2, the first one serve 2 made. ckill: INFO
  (the rig's kill lands anywhere).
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
  written. Serve 4 follows a SIGTERM stop and the kills keep the page
  cache, so no course here shows that the advance was synced: #207's
  power-cut tests show that.
- bases_advanced: serve 3's status counts at least one advance.
- start_found (the review of #211, B1): what serve 3 found at its start,
  from its status at the end (upload_bases_advanced A, uploaded U,
  upload_found_committed F). put:1 and pending:1: A = U, F = 0 (the cut
  is uploaded again). swap:1: A = U + 1, F = 1 (the pending record
  names the commit, and the start's check advances the base), or
  A = U + 1, F = 0 only by M4.2's start rule: serve 3's start fired
  (discard_start_whole at least 1), abandoned the held cuts
  (cuts_abandoned above 0) and lost nothing (upload_mismatches,
  upload_cuts_lost and upload_committed_gone each said and 0). A kill
  between an applied uberblock and its flush makes the start abandon
  every held cut and the next cut whole (docs/skyzfs-m4-discard-plan.md,
  "A rewind makes the next cut whole": "It also fires at ordinary
  stops"; docs/skyzfs-m4-notes.md, M4.2 as built, "Limits, stated");
  with no cut held, the start's check advances the base from the
  pending commit and finds nothing. It depends on where the kill lands,
  not on the load. The line says which path the start took.
  advance:1: A = U, F = 1 (the advanced base was written: the start
  opens on it), or A = U, F = 0 only by M4.2's start rule, under the
  same guard as swap:1's (the held cuts were abandoned, so nothing is
  left to find committed; #313's run 49850167459, cadv). ckill: one of those three, (A - U, F) in {(0, 0),
  (1, 1), (0, 1)}, as the rig's kill lands before a swap, between a swap
  and its advance, or after the advance (the review of #211, N6). A
  daemon that answered the advance without writing it reads as swap:1
  at advance:1.
- zero_blocks: serve 1 at rest and serve 3 at the end uploaded no block
  as a hole's zeros (upload_zero_blocks 0): a cache volume's absent
  blocks are holes of its image, and a cut that counted them would send
  zeros over the base without moving upload_blocks.
- delta_bound_serve1: serve 1's first cut is whole, of a volume created
  with every block absent, so it holds serve 1's writes only, and its
  delta cuts hold blocks written (fills enter no cut): serve 1's
  upload_blocks is at most the blocks its instance (instances.tsv's
  first line) applied as writes, whether or not it made a whole cut.
- handover: serve 1 came to rest before its stop (kill-pre-drain.txt:
  upload_state idle, no cut held, and cut_group at pool_group, the
  pool's last group that wrote, what cache_rest waits for): the
  premise of the kill's expectations. FAILED otherwise: with no writer
  and a local object store, a serve 1 that does not come to rest is
  more likely the daemon than the rig (the review of #211, N1). ERROR
  where the request log has a cut of serve 1's of a later group: the
  status was from before it, so serve 2 may have found it held, and
  its hook fires on it as serve 2 starts (run 51317144922). ERROR too
  where the log's last cut of serve 1's is older than cut_group, or
  there is none: such a log cannot rule out a later one. The
  lines that rest on it (RESTS_ON_HANDOVER) then read INFO, so that no
  verdict rests on a kill that may not have landed where the course
  believes.
- delta_only: serve 3 uploaded at least one cut; with no whole one
  among them, its last rule is delta. A whole cut is allowed: on a
  cache volume the first cut of a cut state begun anew (a start with
  no intent map to trust, a mismatch) counts the whole volume and holds
  only its present blocks, uploaded as a delta onto the base
  (CutState's present_only, M3.1c; serve 1's first cut was one in run
  47160429413, 102 blocks).
- delta_bound: a gross leak of absent blocks into serve 3's uploads.
  serve 3's upload_blocks is at most the 4 KiB blocks the cache
  volume's instances after serve 1 applied as writes (the request log,
  counted with repeats; serve 1 came to rest before its stop, so its
  writes are not uploaded again), plus, for each whole cut, the
  distinct blocks any instance read or wrote. That term is a rough one:
  a read that misses fills its whole read-ahead window, which it does
  not count; no course has made serve 3 cut whole yet. Serve 2's and
  serve 4's writes count too, while only serve 3's uploads are judged,
  so the line catches a gross leak (every block, every absent one), not
  a few thousand blocks. Where serve 3 counted a mismatch, INFO.
- at_rest: serve 3 at the end: upload_state idle, no cut held,
  upload_checked not no_descent, upload_eviction allowed.
- kill_row_v3, end_row_v3: the row at the kill (kill-row.txt: serve 1's
  last at put:1 and pending:1, serve 2's first at swap:1 and advance:1,
  one of serve 2's in ckill; the course waits for serve 1's upload
  before the kill) and at the end (end-row.txt, serve 3's last) are of
  version 3 and name a
  token, as a cache volume's head swap writes it (#212; #218's review,
  S4 and S5). As nodesc_row_v3: FAILED for `row_token none`, ERROR for
  no row_token line or a malformed one; a row whose head is still the
  seed's is ERROR where course_uploads says C uploaded nothing, and
  FAILED where it does not (the status counted an upload whose commit
  is not head). The token counts only on head's row (#220's review,
  P2): `head none` is FAILED; `row_token none` is FAILED before the
  commit is looked at (version 1, `row none` and an unreadable row all
  print it, with row_commit none; #220's third look, D1); a row with no
  row_commit line of 64 hex digits is otherwise ERROR; a row_commit
  other than head is FAILED, since no commit can land between node B's
  reads of head and the row: at the kill serve 2 has ended, and at the
  end serve 3 is at rest (pool exported, uploader drained) and end_row
  reads until two reads agree. nodesc_row_v3 is read while C still
  serves, so there another commit is ERROR (no evidence), not FAILED.
- nodeb_head: node B imports head read-only and finds the snapshot cend
  with the files node A's cend held; every copy of every block passes.
- ctl_whole_base: node B on rig-base, the seed's head, must not find
  cend's files: CAUGHT, else FAILED (the check would pass a base read as
  head).
- cnodesc: nodesc_moved (node B's commit onto C's head landed, and
  node B's row then names it: the withdrawn walk from the row's commit
  would descend, exact descent must not; ERROR where either did not),
  nodesc_state (the status says upload_state no_descent and
  upload_eviction stopped; INFO where node B moved no head, as nothing
  was put before the volume to refuse), nodesc_no_commit (head 20 s later is still
  node B's commit: C committed nothing onto a head that does not
  descend from its base), nodesc_row_v3 (the row node B read before its
  commit, C's own, is of version 3 and names a token, as a cache
  volume's head swap writes it since #212: FAILED for `row_token none`,
  which here is version 1 or 2 (node B prints it for both), since a row
  that names no cut (`row none`, an unreadable row) ends the course before node B's
  commit with the verdict course_nodesc_row and that row in
  nodesc-row.txt (#220's review, D2); ERROR where node B printed no row_token line or one that is not 32 hex
  digits, and where that row is still the seed's while course_uploads
  says C committed nothing; FAILED where it is still the seed's and
  course_uploads does not say so), ctl_row_v2 (the seed's row, an
  ordinary volume's upload, must read `row_token none`: CAUGHT, so the
  check is seen to tell a version 2 row from a version 3 one on rows the
  daemon wrote; FAILED where it names a token; ERROR with no row_token
  line, and where the seed's row names no cut and commit: `row none`,
  an unreadable row or one of version 1 is not an ordinary volume's
  upload, and reads `row_token none` all the same).
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

The clone courses (clplain, clkill, clrefuse; clone-record.sh) are
handed to clone_check.py, which says their lines, cunder
(cache-under-record.sh, M3.8) to cache_under_check.py, and cfull, cfullb
and cfullu (cache-full-record.sh, M3.8 step 3) to cache_full_check.py,
and cevict and cevictne (cache-evict-record.sh, M3.8) to
cache_evict_check.py, chold, choldhe, choldnw, cfloor and cfloornf
(cache-hold-record.sh, M3.8) to cache_hold_check.py, ckevict
(cache-kevict-record.sh, M3.8) to cache_kevict_check.py, chtags and chtagsc
(cache-tags-record.sh, M3.8) to cache_tags_check.py, cbar
(cache-bar-record.sh, M3.8 steps 6 and 6b) to cache_bar_check.py, and cstart
and cstartc (cache-start-record.sh, M3.8, #267) to cache_start_check.py,
and crebase and crebasec (cache-rebase-record.sh, M3.8 Q8) to
cache_rebase_check.py, and chyd, chydk and chydc (cache-hyd-record.sh,
M3.7) to cache_hyd_check.py, and chydm, chydl, chydu and chydh
(cache-hydm-record.sh, cache-hydl-record.sh, cache-hydu-record.sh,
cache-hydh-record.sh, M3.7) to cache_hydm_check.py, cache_hydl_check.py,
cache_hydu_check.py and cache_hydh_check.py, and
kkeep, kkeep-blocks, kkeep-kills, kkeep-refuse, kkeep-rule and kkeep-cost
(M3.10, `rebase --keep-local`, cache-keep-record.sh) to
cache_keep_check.py.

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
# cache-under-record.sh's course (M3.8), which cache_under_check.py judges.
UNDER_COURSES = ('cunder',)
# cache-full-record.sh's courses (M3.8 step 3), which cache_full_check.py judges.
FULL_COURSES = ('cfull', 'cfullb', 'cfullu')
# cache-evict-record.sh's course and its control (M3.8), which cache_evict_check.py judges.
EVICT_COURSES = ('cevict', 'cevictne')
# cache-hold-record.sh's courses and controls (M3.8), which cache_hold_check.py judges.
HOLD_COURSES = ('chold', 'choldhe', 'choldnw', 'cfloor', 'cfloornf')
# cache-kevict-record.sh's course (M3.8), which cache_kevict_check.py judges.
KEVICT_COURSES = ('ckevict',)
# cache-tags-record.sh's course and control (M3.8), which cache_tags_check.py judges.
TAGS_COURSES = ('chtags', 'chtagsc')
# cache-bar-record.sh's course (M3.8 steps 6 and 6b), which cache_bar_check.py judges.
BAR_COURSES = ('cbar',)
# cache-start-record.sh's course and control (M3.8, #267), which cache_start_check.py judges.
START_COURSES = ('cstart', 'cstartc')
# cache-rebase-record.sh's course and control (M3.8 Q8), which cache_rebase_check.py judges.
REBASE_COURSES = ('crebase', 'crebasec')
# The courses of `rebase --keep-local` (M3.10), which cache_keep_check.py judges.
KEEP_COURSES = ('kkeep', 'kkeep-blocks', 'kkeep-kills', 'kkeep-refuse', 'kkeep-rule', 'kkeep-cost')
# cache-hyd-record.sh's courses and controls (M3.7), which cache_hyd_check.py judges.
HYD_COURSES = ('chyd', 'chydk', 'chydc')
# The courses of M3.7's second rig package, each with its own check.
HYDB_CHECKS = {'chydm': 'cache_hydm_check', 'chydl': 'cache_hydl_check', 'chydu': 'cache_hydu_check',
               'chydh': 'cache_hydh_check'}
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


def start_plant_said(text):
    """start-plant.txt (cache-record.sh's cache_start_plant) -> how a
    course's restart with no cut was served, for a pin's detail."""
    t = (text or '').strip()
    if t == 'no-start-check':
        return 'restart under --plant no-start-check (the state before the start check, #267)'
    if t == 'not offered':
        return 'restart with no start-check plant: this daemon offers none (from before #267, no start check)'
    return f'start-plant.txt {"missing" if text is None else repr(t)}'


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


def _committed(text, dev_bytes):
    """The request log -> (op, first block, last block, pid) of each
    request the cache volume's instances answered (its `commit` line,
    which names the request's sectors; an `applied` line names none, only
    its recv's tag). A range that leaves the volume is the rig's error:
    a line torn by a kill and joined to the next instance's start reads
    as one (the review of #211, D2)."""
    out = []
    for k, ln in enumerate(text.splitlines()):
        f = ln.split('\t')
        if len(f) < 8 or f[2] != 'commit' or f[4] == 'flush':
            continue
        if not (f[5].isdigit() and f[6].isdigit()):
            raise RigError(f'request log line {k + 1}: a {f[4]} commit whose sector and count are not numbers: '
                           f'{ln[:120]!r}')
        lo, cnt = int(f[5]) * SECTOR, int(f[6]) * SECTOR
        if lo + cnt > dev_bytes:
            raise RigError(f'request log line {k + 1}: a {f[4]} commit of {cnt} bytes at {lo}, past the volume\'s '
                           f'{dev_bytes} (a line torn by a kill?): {ln[:120]!r}')
        if cnt:
            out.append((f[4], lo // BLOCK, (lo + cnt - 1) // BLOCK, f[1]))
    return out


def applied_write_blocks(text, dev_bytes, pid=None):
    """The request log -> the 4 KiB blocks of the writes, write-zeroes
    and discards its instances answered (only PID's, where given),
    counted with repeats: the bound on what delta cuts of those writes
    can hold."""
    return sum(hi - lo + 1 for op, lo, hi, p in _committed(text, dev_bytes)
               if op in ('write', 'write_zeroes', 'discard') and pid in (None, p))


def touched_blocks(text, dev_bytes):
    """The request log -> the distinct 4 KiB blocks its instances
    answered a read or a write of. Not every block that can be present:
    a read that misses fills its whole read-ahead window, which the log
    does not name."""
    seen = set()
    for op, lo, hi, _pid in _committed(text, dev_bytes):
        # _committed refuses such a range already; a set of every block
        # of a torn line's range would end the job for memory, not as
        # the rig's error (N4 of the review of #211).
        if (hi + 1) * BLOCK > dev_bytes:
            raise RigError(f'a {op} of blocks {lo} to {hi}, past the volume\'s {dev_bytes} bytes')
        seen.update(range(lo, hi + 1))
    return len(seen)


def last_cut_group(text, pid):
    """The request log -> the group of PID's last cut line, or None."""
    last = None
    for k, ln in enumerate(text.splitlines()):
        f = ln.split('\t')
        if len(f) < 3 or f[1] != pid or f[2] != 'cut':
            continue
        if len(f) != 8 or not f[7].isdigit():
            raise RigError(f'request log line {k + 1}: a cut line with no group: {ln[:120]!r}')
        last = int(f[7])
    return last


def first_instance(text):
    """instances.tsv -> the pid of its first line (serve 1)."""
    for ln in text.splitlines():
        f = ln.split('\t')
        if f[0].isdigit():
            return f[0]
        raise RigError(f'instances.tsv: a first line with no pid: {ln!r}')
    raise RigError('instances.tsv is empty')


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
    said = ''
    kh = f['kill_head']
    if ok and point in HOOK_LINES:
        # The hook's own line (S1 of #211's review): a SIGKILL from
        # elsewhere, or a hook at another point, does not say it.
        m = HOOK_LINES[point].search(f.get('serve2_log', ''))
        if not m:
            ok, said = False, f'; serve 2\'s log has no line of the hook at {point}'
        elif point == 'advance:1' and not (kh or '').startswith(m.group(1)):
            ok, said = False, f'; the hook\'s advance names {short(m.group(1))}, head at the kill {short(kh)}'
        else:
            said = f'; its log: {flat(m.group(0))[:90]}'
    out.append(('killed_at_point', 'ok' if ok else 'FAILED',
                f'serve 2 ended {rc} ({how}) at {point}' + ('' if rc == '137' and how == want_how
                                                             else f'; wanted 137 ({want_how})') + said))
    b2 = f['vol2']
    by = {c['commit']: c for c in f['kill_log']}
    if f.get('vol2_said') is not None:
        out.append(('head_at_kill', 'ERROR', f'serve 2 said no base, so the head at the kill has nothing to be held '
                                             f'against: {f["vol2_said"]}'))
    elif point in BEFORE_COMMIT:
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
    out.append(judge_start_found(point, st))
    out.append(judge_zero_blocks(f.get('pre_drain', {}), st))
    out.append(judge_serve1(f))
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
        after = f['written'] - f['written_1']
        bound = after + (whole or 0) * f['touched']
        ok = blocks <= bound
        out.append(('delta_bound', 'ok' if ok else 'FAILED',
                    f'{blocks} blocks uploaded by serve 3 in {up} cuts ({whole} whole), at most {bound}: '
                    f'{after} 4 KiB blocks applied as writes on the cache volume after serve 1 '
                    f'({f["written"]} in all, less serve 1\'s {f["written_1"]}), and {f["touched"]} '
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
    for key, what, row in (('kill_row_v3', 'the row at the kill', f['kill_row']),
                           ('end_row_v3', 'the row at the end', f['end_row'])):
        out.append(judge_row_v3(key, what, row_token(row), read_head(row), f['seed_head'],
                                f.get('uploads_said', False), read_row_commit(row)))
    out.append(('at_rest', 'FAILED' if bad else 'ok',
                '; '.join(bad) if bad else 'idle, nothing held, eviction allowed, upload_checked '
                f'{st.get("upload_checked")}'))
    return out


# The hook's line in serve 2's log at each point it fires (kill.rs); at
# the advance it names the commit, which must be the head at the kill.
HOOK_LINES = {'put:1': re.compile(r'after segment PUT 1 landed'),
              'pending:1': re.compile(r'after pending record 1 \(cut '),
              'swap:1': re.compile(r'after the swap of commit 1 \(group'),
              'advance:1': re.compile(r'after base advance 1 \(to ([0-9a-f]{12,64})\) was synced')}
# What serve 3 finds at its start, by point: upload_bases_advanced less
# uploaded, and upload_found_committed (B1 of #211's review).
# The rig's kill (ckill) lands before a swap, between a swap and its
# advance, or after the advance: one of the three (N6 of the review).
START_FOUND = {'put:1': {(0, 0)}, 'pending:1': {(0, 0)}, 'swap:1': {(1, 1)}, 'advance:1': {(0, 1)},
               'kill': {(0, 0), (1, 1), (0, 1)}}
# A deliberate loosening, at swap:1 and advance:1 alone: (1, 0) at swap:1
# and (0, 0) at advance:1 when serve 3's start fired M4.2's start rule and
# nothing was lost. After a kill between an applied uberblock and its
# flush, the start abandons every held cut, the one under upload included,
# and makes the next cut whole (docs/skyzfs-m4-discard-plan.md, "A rewind
# makes the next cut whole": "It also fires at ordinary stops";
# docs/skyzfs-m4-notes.md, M4.2 as built, "Limits, stated";
# discard_start_whole counts it). With no cut held, nothing is left to
# find committed, so found_committed stays 0. At swap:1 the start's check
# finds head at the pending cut's commit and advances the base (advanced
# less uploaded 1); at advance:1 the advance was written before the kill
# and nothing is left to advance (0). It depends on where the kill lands,
# not on the load: #313's run 49762921584 (attempt 1, cswap on
# ubuntu-26.04) found (1, 0) with discard_start_whole 1, cuts_abandoned 2
# and every loss counter 0, and its rerun (1, 1) with both 0; #313's run
# 49850167459 (head bf29dda4, cadv on the arm image) found (0, 0) with
# discard_start_whole 1, cuts_abandoned 2 (cuts_held 2 at serve 3's start)
# and every loss counter 0. The guard is the same at both points.
ABANDONED_AT = {'swap:1': (1, 0), 'advance:1': (0, 0)}
NO_LOSS = ('upload_mismatches', 'upload_cuts_lost', 'upload_committed_gone')


def abandoned_path(st):
    """serve 3's status -> (whether the start rule's path holds, its words)."""
    fired, ab = num(st, 'discard_start_whole'), num(st, 'cuts_abandoned')
    loss = {k: num(st, k) for k in NO_LOSS}
    ok = (fired is not None and fired >= 1 and ab is not None and ab > 0
          and all(v == 0 for v in loss.values()))
    words = (f'discard_start_whole {st.get("discard_start_whole", "(not said)")}, '
             f'cuts_abandoned {st.get("cuts_abandoned", "(not said)")}, '
             + ', '.join(f'{k} {st.get(k, "(not said)")}' for k in NO_LOSS))
    return ok, words


def judge_start_found(point, st):
    adv, up, found = num(st, 'upload_bases_advanced'), num(st, 'uploaded'), num(st, 'upload_found_committed')
    seen = f'bases_advanced {adv}, uploaded {up}, found_committed {found}'
    if point not in START_FOUND:
        return 'start_found', 'INFO', seen
    if None in (adv, up, found):
        return 'start_found', 'FAILED', f'serve 3\'s status does not say: {seen}'
    want = START_FOUND[point]
    pair = (adv - up, found)
    ok = pair in want
    path = ' (found the commit through the pending record)' if ok and pair == (1, 1) else ''
    if not ok and ABANDONED_AT.get(point) == pair:
        ok, words = abandoned_path(st)
        path = (f' (the start rule\'s path: serve 3\'s start abandoned the held cuts and made the next cut whole, '
                f'M4.2, docs/skyzfs-m4-discard-plan.md; {words})' if ok else f' (not the start rule\'s path: {words})')
    return ('start_found', 'ok' if ok else 'FAILED',
            f'{seen}: advanced less uploaded {adv - up}, found {found}' + path
            + ('' if ok else f'; at {point} the start must find one of {sorted(want)}'
               + (f', or {ABANDONED_AT[point]} when the start rule fired and nothing was lost' if point in ABANDONED_AT
                  else '')
               + (' (the advance was not written: the start recovered through the pending record)'
                  if point == 'advance:1' and (adv - up, found) == (1, 1) else '')))


def judge_zero_blocks(pre, st):
    """upload_zero_blocks of serve 1 at rest and serve 3 at the end: 0."""
    got = {'serve 1': pre.get('upload_zero_blocks'), 'serve 3': st.get('upload_zero_blocks')}
    bad = [f'{k} {v}' for k, v in got.items() if v not in (None, '0')]
    if bad:
        return 'zero_blocks', 'FAILED', f'{"; ".join(bad)} blocks uploaded as a hole\'s zeros: absent blocks went up'
    if None in got.values():
        return 'zero_blocks', 'INFO', f'not said by {[k for k, v in got.items() if v is None]} (a daemon from ' \
            'before upload_zero_blocks)'
    return 'zero_blocks', 'ok', 'serve 1 and serve 3 uploaded no block as a hole\'s zeros'


def judge_serve1(f):
    """delta_bound_serve1: serve 1's cuts, its whole one included, hold
    serve 1's writes only."""
    pre = f.get('pre_drain', {})
    blocks, whole = num(pre, 'upload_blocks'), num(pre, 'uploaded_whole')
    if blocks is None or whole is None:
        return 'delta_bound_serve1', 'ERROR', 'serve 1\'s status at rest says no upload_blocks or uploaded_whole'
    ok = blocks <= f['written_1']
    return ('delta_bound_serve1', 'ok' if ok else 'FAILED',
            f'serve 1 uploaded {blocks} blocks ({whole} whole), at most the {f["written_1"]} it applied as writes'
            + ('' if ok else ': more, so blocks absent at the volume\'s creation went up'))


def judge_handover(pre, last_cut):
    """The premise of the kill: serve 1 at rest before its stop, as
    cache_rest waited for it (upload_state idle, no cut held, cut_group
    at the pool's last group that wrote), and no cut of serve 1's after
    that (LAST_CUT, the group of its last cut in the request log)."""
    idle = pre.get('upload_state') == 'idle' and pre.get('cuts_held') == '0'
    cut, pool = num(pre, 'cut_group'), num(pre, 'pool_group')
    seen = (f'serve 1 before its stop: {pre.get("upload_state")}, {pre.get("cuts_held")} held, after '
            f'{pre.get("seconds")} s, its last cut of group {pre.get("cut_group")}, the pool\'s last group '
            f'{pre.get("pool_group")}')
    rests = ', and the lines that rest on the kill landing where the course believes read INFO'
    if not idle:
        return 'handover', 'FAILED', f'{seen}: serve 1 did not come to rest{rests}'
    if pool is None:
        return 'handover', 'ERROR', f'{seen}: the recording does not say which group the status must count{rests}'
    if cut is None or cut < pool:
        return 'handover', 'FAILED', f'{seen}: serve 1 did not cut the pool\'s last group, or did not say so{rests}'
    if last_cut is None:
        return 'handover', 'ERROR', f'{seen}: the request log has no cut of serve 1\'s{rests}'
    if last_cut > cut:
        return 'handover', 'ERROR', (f'{seen}: the request log has a cut of serve 1\'s of group {last_cut} after that, '
                                     f'which serve 2 may have found held{rests}')
    if last_cut < cut:
        return 'handover', 'ERROR', (f'{seen}: the request log\'s last cut of serve 1\'s is of group {last_cut}, so it '
                                     f'stops too early to show whether a later one was held{rests}')
    return 'handover', 'ok', seen


# The lines whose expectations rest on serve 1 at rest before its stop:
# with its cuts still to upload, serve 2's start can make an advance the
# hook counts, and serve 3 can upload serve 1's writes (N1 of the
# review of #211).
RESTS_ON_HANDOVER = ('killed_at_point', 'head_at_kill', 'cut_not_uploaded_twice', 'start_found', 'delta_bound')


def rest_on_handover(handover, lines):
    """A course's lines, with those that rest on the handover INFO where
    it does not read ok (an ERROR, the rig's own, stays)."""
    if handover[1] == 'ok':
        return lines
    why = 'handover failed' if handover[1] == 'FAILED' else 'handover not shown'
    return [(k, 'INFO', f'{v}, not judged ({why}): {d}')
            if k in RESTS_ON_HANDOVER and v != 'ERROR' else (k, v, d) for k, v, d in lines]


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
    if not m:
        out.append(('nodesc_moved', 'ERROR', 'node B\'s move-head said no head'))
    elif f.get('row_commit') != m:
        out.append(('nodesc_moved', 'ERROR', f'node B\'s commit {short(m)}, but its row then names '
                    f'{short(f.get("row_commit"))}: the course does not tell exact descent from the walk'))
    else:
        out.append(('nodesc_moved', 'ok', f'node B\'s commit {short(m)}, and its row names it'))
    # C still serves (idle) when node B reads this row.
    out.append(judge_row_v3('nodesc_row_v3', 'C\'s row before node B\'s commit', f.get('c_row_token', 'missing'),
                            f.get('c_row_head'), f['seed_head'], f.get('uploads_said', False),
                            f.get('c_row_commit', 'missing'), at_rest=False))
    seed_tok = f.get('seed_row_token', 'missing')
    if seed_tok == 'none' and not f.get('seed_row_cut'):
        out.append(('ctl_row_v2', 'ERROR', 'the seed\'s row names no cut and commit (row none, unreadable, or of '
                                           'version 1): not an ordinary volume\'s upload to read the version of'))
    elif seed_tok == 'none':
        out.append(('ctl_row_v2', 'CAUGHT', 'the seed\'s row, an ordinary volume\'s upload, reads row_token none'))
    elif re.fullmatch(r'[0-9a-f]{32}', seed_tok):
        out.append(('ctl_row_v2', 'FAILED', f'the seed\'s row names token {seed_tok}: an ordinary volume\'s row of '
                    'version 3, and the check is not seen to tell the versions apart'))
    else:
        out.append(('ctl_row_v2', 'ERROR', 'the seed\'s row: ' + token_said(seed_tok)))
    st = f['state']
    bad = []
    if not m:
        out.append(('nodesc_state', 'INFO', f'node B moved no head, so nothing was refused: upload_state '
                                            f'{st.get("upload_state")}, upload_eviction {st.get("upload_eviction")}'))
    elif st.get('upload_state') != 'no_descent':
        bad.append(f'upload_state {st.get("upload_state")}')
    if m and st.get('upload_eviction') != 'stopped':
        bad.append(f'upload_eviction {st.get("upload_eviction")}')
    if m:
        out.append(('nodesc_state', 'FAILED' if bad else 'ok',
                    '; '.join(bad) + ', not no_descent and stopped' if bad else
                    f'no_descent, eviction stopped, upload_checked {st.get("upload_checked")}'))
    if m is None:
        out.append(('nodesc_no_commit', 'ERROR', f'head 20 s on {short(f["after_head"])}, and node B made no commit '
                                                 'to hold it against'))
    else:
        ok = f['after_head'] == m
        out.append(('nodesc_no_commit', 'ok' if ok else 'FAILED',
                    f'head 20 s on {short(f["after_head"])}, node B\'s commit {short(m)}'
                    + ('' if ok else ': the cache volume committed onto a head not of its base')))
    return out


def judge_row_v3(key, what, tok, head, seed_head, uploads_said, commit='missing', at_rest=True):
    """A row of the cache volume's that must be of version 3: (key,
    verdict, detail). WHAT names the row; TOK its row_token (row_token());
    HEAD its head; COMMIT the row's own commit (read_row_commit());
    UPLOADS_SAID whether the course recorded the verdict `uploads` (C
    uploaded nothing). The token counts only for a row that is head's:
    a head was read and the row names it (#220's review, P2). AT_REST
    says that no serve could commit between node B's reads of the row
    and of head; where one could, a row of another commit is not
    evidence either way."""
    if head is not None and head == seed_head:
        if uploads_said:
            return key, 'ERROR', (f'{what} is still the seed\'s, head {short(seed_head)}: C committed nothing, '
                                  'course_uploads says so, and no row of C\'s is there to judge')
        return key, 'FAILED', (f'{what} is still the seed\'s, head {short(seed_head)}, though the course saw C '
                               'upload: an upload counted whose commit is not head')
    if head is None:
        return key, 'FAILED', f'{what}: node B read head none on a volume the seed had committed to'
    if tok == 'none':
        # Version 1, `row none` and an unreadable row all print
        # row_token none (and row_commit none): a row that is not of
        # version 3 is a verdict, whatever its commit (#220's third
        # look, D1).
        return key, 'FAILED', f'{what} names no token: not of version 3, as a cache volume\'s head swap writes it'
    if commit == 'missing':
        return key, 'ERROR', f'{what} has no row_commit line of 64 hex digits: a node B from before row version 2?'
    if commit != head:
        why = (f'{what} names commit {short(commit)}, but head is {short(head)}')
        if at_rest:
            return key, 'FAILED', why + ': with nothing serving, the row is not head\'s'
        return key, 'ERROR', why + ': a serve could have committed between the two reads, so no evidence'
    if re.fullmatch(r'[0-9a-f]{32}', tok):
        return key, 'ok', f'{what} is of version 3, token {tok}, and names head {short(head)}'
    return key, 'ERROR', token_said(tok)


def read_row_commit(text):
    """node B's row -> its row_commit (64 hex digits), or 'missing'."""
    for ln in text.splitlines():
        p = ln.split('\t')
        if p[0] == 'row_commit' and len(p) == 2 and HEX64.fullmatch(p[1]):
            return p[1]
    return 'missing'


def row_names_cut(text):
    """node B's row -> whether it names a cut (a `row STATE NUMBER GROUP`
    line) and a commit (`row_commit` of 64 hex digits)."""
    cut = commit = False
    for ln in text.splitlines():
        p = ln.split('\t')
        if p[0] == 'row' and len(p) == 4 and p[2].isdigit():
            cut = True
        elif p[0] == 'row_commit' and len(p) == 2 and HEX64.fullmatch(p[1]):
            commit = True
    return cut and commit


def token_said(tok):
    """The detail for a row_token line that is missing or malformed."""
    if tok == 'missing':
        return 'node B\'s row has no row_token line: a node B from before row version 3?'
    return f'node B\'s row_token line is not 32 hex digits or none: {tok!r}'


def row_token(text):
    """node B's row -> its row_token: 32 hex digits, 'none', 'missing'
    when there is no such line, or the line's text when it has more
    than one field after the key."""
    for ln in text.splitlines():
        p = ln.split('\t')
        if p[0] == 'row_token':
            return p[1] if len(p) == 2 else '\t'.join(p[1:])
    return 'missing'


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
    said = {pin for pin, _ in read_verdicts(text(cdir, 'verdicts.tsv', must=False) or '')}
    return {'seed_head': read_head(text(cdir, 'seed-row.txt')), 'uploads_said': 'uploads' in said,
            'base_ref': read_copied(text(cdir, 'base-ref.txt')),
            'vol1': read_volume(text(cdir, 'volume-1.txt')),
            'seed_sums': read_sums(text(rdir, f'snap-{snap}.sha256')),
            'read_sums': None if read is None or text(cdir, 'seed-read.err', must=False) else read_sums(read)}


def soft_volume(cdir, fn):
    """A `skyzfsd volume` answer that may be missing (serve 2's, which a
    hook can kill first) -> (base, None), or (None, what was said)."""
    t = text(cdir, fn, must=False)
    try:
        return read_volume(t or ''), None
    except RigError as e:
        return None, str(e)


def kill_facts(rdir, cdir, name, dev_bytes):
    """A kill course's facts, read from DIR and DIR/c."""
    f = start_facts(rdir, cdir)
    vol2, vol2_said = soft_volume(cdir, 'volume-2.txt')
    reqs = text(rdir, 'requests.tsv')
    serve1 = first_instance(text(rdir, 'instances.tsv'))
    f.update(point=COURSES[name], vol2=vol2, vol2_said=vol2_said,
             vol4=read_volume(text(cdir, 'volume-4.txt')), kill=read_kill(text(cdir, 'kill.tsv')),
             kill_head=read_head(text(cdir, 'kill-row.txt')), kill_log=read_log(text(cdir, 'kill-log.txt')),
             kill_row=text(cdir, 'kill-row.txt'), end_row=text(cdir, 'end-row.txt'),
             end_log=read_log(text(cdir, 'end-log.txt')),
             end_log_rc=text(cdir, 'end-log.txt.rc').strip(),
             end=read_status(text(cdir, 'end-status.txt')),
             pre_drain=read_status(text(cdir, 'kill-pre-drain.txt')),
             serve2_log=text(cdir, 'serve-2.log'),
             written=applied_write_blocks(reqs, dev_bytes),
             written_1=applied_write_blocks(reqs, dev_bytes, serve1),
             last_cut_1=last_cut_group(reqs, serve1),
             touched=touched_blocks(reqs, dev_bytes))
    return f


def nodesc_facts(rdir, cdir):
    f = start_facts(rdir, cdir)
    moved = row_commit = None
    row = text(cdir, 'nodesc-row.txt')
    seed_row = text(cdir, 'seed-row.txt')
    for ln in text(cdir, 'moved.txt').splitlines():
        p = ln.split('\t')
        if p[0] == 'head' and len(p) == 2 and HEX64.fullmatch(p[1]):
            moved = p[1]
    for ln in (text(cdir, 'rowset.txt', must=False) or '').splitlines():
        p = ln.split('\t')
        if p[0] == 'row_commit' and len(p) == 2 and HEX64.fullmatch(p[1]):
            row_commit = p[1]
    f.update(moved=moved, row_commit=row_commit, c_row_token=row_token(row), c_row_head=read_head(row),
             c_row_commit=read_row_commit(row),
             seed_row_token=row_token(seed_row), seed_row_cut=row_names_cut(seed_row),
             state=read_status(text(cdir, 'nodesc-status.txt')), after_head=read_head(text(cdir, 'row-after.txt')))
    return f


def judge(name, rdir, dev_bytes, rep, node_b):
    """One course's lines into REP. node_b(rdir) -> an object with
    nodeb_check.NodeB's verify (a stub in the tests)."""
    cdir = os.path.join(rdir, 'c')
    if name not in COURSES:
        raise RigError(f'not a cache course: {name}')
    for pin, why in read_verdicts(text(cdir, 'verdicts.tsv', must=False) or ''):
        rep.put(f'course_{pin}', 'FAILED', why)
    if name == 'cnodesc':
        for line in judge_nodesc(nodesc_facts(rdir, cdir)):
            rep.put(*line)
        return
    f = kill_facts(rdir, cdir, name, dev_bytes)
    handover = judge_handover(f['pre_drain'], f['last_cut_1'])
    rep.put(*handover)
    for line in rest_on_handover(handover, judge_course(f)):
        rep.put(*line)
    import nodeb_check
    node = node_b(rdir)
    want = read_sums(text(cdir, 'cend.sha256'))
    seen = node.verify(f'cut-{name}', 'head', 'cend', want, damaged=False, userland_first=True)
    whole = all(seen.ok(s) for s in nodeb_check.STAGES)
    rep.put('nodeb_head', 'ok' if whole else 'FAILED', seen.text())
    if seen.hung:
        raise RigError(f'node B\'s {seen.hung} on head did not end: the control is not run on this machine')
    seen = node.verify(f'cut-{name}', 'rig-base', 'cend', want, damaged=False, userland_first=True)
    verdict, d = judge_control(seen.failed(), seen.ok('import'), seen.ok('copies'))
    rep.put('ctl_whole_base', verdict, f'{d}: {seen.text()}')


def real_node_b(rdir):
    import nodeb_check
    return nodeb_check.NodeB(rdir, None)


def main(node_b=real_node_b):
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    if sys.argv[1] in CLONE_COURSES:
        # The clone courses (M3.2) run under this rig as well: their check.
        import clone_check
        return clone_check.main()
    if sys.argv[1] in UNDER_COURSES:
        # The bound under the floor (M3.8): its check.
        import cache_under_check
        return cache_under_check.main()
    if sys.argv[1] in FULL_COURSES:
        # A file system filled to the brim (M3.8 step 3): its check.
        import cache_full_check
        return cache_full_check.main()
    if sys.argv[1] in EVICT_COURSES:
        # Eviction within the bound (M3.8): its check.
        import cache_evict_check
        return cache_evict_check.main()
    if sys.argv[1] in HOLD_COURSES:
        # The bound's hold and the floor (M3.8): their check.
        import cache_hold_check
        return cache_hold_check.main()
    if sys.argv[1] in KEVICT_COURSES:
        # A restart in the middle of an eviction (M3.8): its check.
        import cache_kevict_check
        return cache_kevict_check.main()
    if sys.argv[1] in TAGS_COURSES:
        # Writes held beyond the tag depth (M3.8): their check.
        import cache_tags_check
        return cache_tags_check.main()
    if sys.argv[1] in BAR_COURSES:
        # The bar during a hold and the scrub's pass-through (M3.8 steps 6 and 6b): its check.
        import cache_bar_check
        return cache_bar_check.main()
    if sys.argv[1] in START_COURSES:
        # A restart with no cut held and its start check (M3.8, #267): their check.
        import cache_start_check
        return cache_start_check.main()
    if sys.argv[1] in REBASE_COURSES:
        # The operator's exit of the stop (M3.8 Q8): its check.
        import cache_rebase_check
        return cache_rebase_check.main()
    if sys.argv[1] in KEEP_COURSES:
        # rebase --keep-local (M3.10): their check.
        import cache_keep_check
        return cache_keep_check.main()
    if sys.argv[1] in HYD_COURSES:
        # Hydration and promotion of a cache volume (M3.7): their check.
        import cache_hyd_check
        return cache_hyd_check.main()
    if sys.argv[1] in HYDB_CHECKS:
        # Storage out of reach mid-walk, the foreground during it, an
        # upload across the promotion, and a cut held across it (M3.7):
        # their checks.
        import importlib
        return importlib.import_module(HYDB_CHECKS[sys.argv[1]]).main()
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = Report(name)
    try:
        if not sys.argv[5].isdigit():
            raise RigError(f'DEV_BYTES is not a number: {sys.argv[5]!r}')
        judge(name, rdir, int(sys.argv[5]), rep, node_b)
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
