#!/usr/bin/env python3
"""The cache rig's course crebase and its control crebasec (M3.8 Q8, the
operator exit of the stop; docs/skyzfs-m3-notes.md, "M3.8 Q8: the
operator exit of the stop", "What the rigs must pin", and the review of
#268, comment 7660552242): `skyzfsd rebase --discard-local` and
`skyzfs-agent rebase` on a real `cache` volume, cases A to D.

Usage: cache_rebase_check.py NAME DIR LOG BASE DEV_BYTES
       cache_rebase_check.py --header PRESENT_MAP OUT

Called by cache_check.py (the cache rig's CUT_CHECK) for crebase and
crebasec. What the course recorded is in DIR/r (cache-rebase-record.sh
says each file). The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv.
A file the course should have left and did not is ERROR (the rig's: the
case was not reached), never a pass; FAILED is a verdict on the daemon
or the agent; a control line is CAUGHT only by its own rule.

`--header` is the course's reader of the present map's header (page 0,
the newest whole copy of three; crates/skyzfs-local present.rs's table):
`KEY VALUE` lines, version, mark (none, begun, rebased), base, pending
(yes or no), approved_head, approved_row (none, or STATE:NUMBER:GROUP),
approved_commit and approved_token (each none where not named), versions (of
every copy that carries the magic), then the slots (each from its page's
newest whole copy): slots (the table's size), slots_used and
present_blocks (firm or tentative), or slots_error WHY; or one line `error
WHY`.

The refusals (REFUSALS: the exit wanted and the words its standard
error or output must hold; the agent's refusals before `skyzfsd` must
not print `skyzfsd rebase exited`): each is ok only with every file of
the volume's directory the same, by name and SHA-256, before and after
(L-pre.sha256, L-post.sha256). A directory that changed between the two
reads before (L-pre0, L-pre) was not at rest: ERROR, not reached.

The pins (EXPECTED, in order; each a function below):
- premises, ERROR where they do not hold: fs (ext4 and XFS under the
  volume, their size against the reserve in fs-size.tsv), rest_1 (C at
  rest, head its base), ag1_enrolled (the agent's first publish ended 0,
  enrolled the pool's GUIDs and left none under way: the agent's cases
  in AG1, case (a) among them, are not reached without it),
  ag2_under_way (a publish
  left under way), a_moved (node B's commit landed), cb_rolled,
  cc_rebased, ce_killed, cd_ready, bz_detach (the device deleted and
  still held open), bz_suspended (the pool's kstat said SUSPENDED).
- A: a_stop (no_descent, eviction stopped, a cut held), a_why (the
  reason names head and the base, 16 hex digits each; the base is the
  commit of the row the guarded commit held to), a_text (the
  status's text names `skyzfsd rebase`).
- B: the refusals of REFUSALS, and b_dry_run (head as node B read it,
  the base, the held copies' bytes above 0, the approve line).
- C (a) and (b), with X ca or cb: X_rebased (exit 0, `rebased onto H`;
  (a) through the agent, exit 0 from `skyzfsd`'s 0), X_dropped (no
  rebase.record, no copies.img), X_header_rebased (version 4, rebased,
  approved head H, base H, no pending cut, the approved row node B's row
  as read before the discard, cut, commit and token: X-approved-row.txt), X_punched (the image's
  allocated bytes at most NEAR_ZERO after, at least BEFORE_MIN before, on
  the file system X names), X_used_zero (at the start, before any write:
  no cut held, and every present block one this serve fetched since its
  start, cache_present_blocks = cache_filled, with cache_used_image N3's
  count of them: between the larger of their bytes and 256 KiB per slot
  used, and the most the count gives these blocks in these slots (the
  blocks packed 256 to a chunk: full chunks at 1 MiB, one with the rest
  at its bytes or 256 KiB, the others at 256 KiB; more blocks than 256
  per slot is FAILED). The notes say cache_used is 0; it is not on
  a kernel, as udev's probe reads the device as it is added and each
  block it reads is fetched from the base (640 blocks in run 49071575213),
  so the pin holds that nothing present is of the dropped history.
  ERROR where a write came first), X_reads_head (every chunk of the
  device as node B reads head), ctl_X_local (the device as it was in the
  stop differs from head: CAUGHT, so X_reads_head can tell the dropped
  history from head), X_first_whole (the first upload: whole, no
  mismatch), X_parent (a commit whose parent is H), X_row (the row names
  head, with C's own state and token), X_advanced (at rest: a base
  advanced, eviction allowed), X_header_v3 (version 3, no mark, base the
  head).
- C (c): cc_stops_again (head moved between the approval and the start:
  no_descent, "no cut held", nothing uploaded), cc_lease (the dry run's
  lease line is node B's, with a lease held).
- C (e): ce_header_pending (the mark kept with the pending cut),
  b_nostop_pending (12), ce_advance (the start's advance: a base advanced,
  eviction allowed), ce_header_v3 (version 3, no mark, base node B's
  head after serve 8, which may commit cuts of its own after the
  advance: e-end-row.txt).
- C (d): cd_head_moved (head_moved, nothing uploaded), cd_head_kept
  (head is still the approved head, 20 s on).
- D, for each kill point P of KILLS (R1 record, R2 begun, R3 token, R4
  slots then map, R5 punch, R6 removed): dk_P_killed (ERROR where the
  volume before was not in the stop with blocks present and its image
  allocated, or the hook did not kill the rebase: the point not reached;
  FAILED where it died at another step), dk_P_state (what the steps up to
  P write and nothing else: the record, the header's mark, base and
  approved head and row, the start token, copies.img, the slots, the
  image and its length, each file of the directory against its read
  before), before R6
  dk_P_start (13, the directory unchanged, no device added; and at begun
  dk_begun_header, the record set aside: 13 by the header alone),
  dk_P_onto (another --onto: 2, unchanged), dk_P_rerun (exit 0, `rebased
  onto H`, the header version 4 rebased onto H with node B's row, every
  slot empty, the image punched to its length, a start token that is not
  the one before the kill, no record, no copies), then dk_P_again
  (12, unchanged). After the re-run of START_AFTER: dk_used_zero,
  dk_reads_head, ctl_dk_local (the device in the stop before that kill
  differs from head) and dk_first_whole, as C's.
- the end: bz_zpool (INFO: what zpool list, status -P and status -P -g
  said of the pool over the deleted device), b_deleted, b_no_flag,
  b_agent_guid, b_agent_suspended (INFO beside it: whether the agent
  read the pools or passed its limit).
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.
- rig_error: the course's own error (rig-error.txt), ERROR.

The control (crebasec) runs nothing: no daemon or agent offers a plant
for the rebase (CONTROLS: what each planned plant must be caught by).
ctl_rebase is WAITING while none is offered (plant.txt), and ERROR
where one is: the course must then run it. The faults the controls are
for are planted in the tests of this check instead
(test_cache_rebase_check.py), case D's among them. Not pinned here at
all: a token not compared (no row of the course has the approved cut and
commit with another token), the slots not rewritten on a re-run under a
header already marked rebased (a kill leaves no such header over slots
that are not empty: the daemon's unit test pins it), and the directory
sync R1 repeats before R2 (only a power cut shows it).

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import os
import re
import struct
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_kevict_check as kc  # noqa: E402

RigError = cc.RigError

COURSES = {'crebase': 'plain', 'crebasec': 'planted'}
HEX64 = re.compile(r'[0-9a-f]{64}')
MIB = 1 << 20
BLOCK = 4096
# bound.rs's CHUNK_COUNTED: the least a chunk with a slot counts in N3's count of the image.
CHUNK_COUNTED = 256 << 10
# present.rs's CHUNK_BLOCKS: the blocks of a chunk, the most a slot holds present.
CHUNK_BLOCKS = 256
# The image's allocated bytes after the punch, at most; before, at least.
NEAR_ZERO = MIB
BEFORE_MIN = 4 * MIB
# cache-record.sh's CACHE_FOREIGN_STATE and cache-rebase-record.sh's
# RB_FOREIGN_TOKEN: node B's row of a second instance's swap.
FOREIGN_STATE = '5a' * 16
FOREIGN_TOKEN = 'a5' * 16
ALT_POOL = 'skzrb'
POOL = 'skzcut'
# The status's text of the stop (crates/skyzfs-ublk status.rs).
STOP_TEXT = 'skyzfsd rebase'
NO_CUT_WHY = 'no cut held'
HOOK_LINE = 'skyzfsd: test hook --kill-at-upload: killed'
AGENT_RAN = 'skyzfsd rebase exited'

# label -> (exit wanted, words its stderr or stdout must hold, whether
# skyzfsd may have been run by the agent: None for skyzfsd's own).
REFUSALS = {
    'b_not_cache': (2, 'not a cache volume', None),
    'b_nostop_base': (12, 'nothing to rebase', None),
    'b_serving': (5, 'a daemon holds this volume', None),
    'b_agent_held': (15, 'skyzfsd rebase exited with status 5 (agent exit 15)', True),
    'b_agent_under_way': (1, 'publishes under way', False),
    'b_agent_imported': (14, f"the volume's pool is imported: pool {POOL} ", False),
    'b_waiting': (5, 'waits for a server', None),
    'b_lock': (5, 'a daemon holds this volume', None),
    'b_onto': (2, 'not the --onto given', None),
    'b_dry_run': (2, 'a dry run: nothing was changed', None),
    'b_unreadable': (2, "head's row cannot be read", None),
    'b_nostop_pending': (12, 'nothing to rebase', None),
    'b_deleted': (5, 'deleted, and held open', None),
    'b_no_flag': (2, '--pool-exported: required', None),
    'b_agent_guid': (14, f'pool {ALT_POOL} ', False),
    'b_agent_suspended': (14, "skyzfs-agent: rebase: the ", False),
}

# --- D: the kills. ---
# The points of `skyzfsd rebase --kill-at-rebase` (cache-rebase-record.sh's
# RB_KILLS), in the order the discard reaches them, and the step of the
# spec each ends: R4 is two points, its slot pages (slots) and then its
# header (map).
KILLS = ('record', 'begun', 'token', 'slots', 'map', 'punch', 'removed')
SPEC_STEP = {'record': 'R1', 'begun': 'R2', 'token': 'R3', 'slots': "R4's slot pages", 'map': "R4's header",
             'punch': 'R5', 'removed': 'R6'}
# The point after whose converged re-run the course starts C (serve 20).
START_AFTER = 'slots'
KILL_HOOK = re.compile(r'test hook --kill-at-rebase: killed (\S+)')
START_WORDS = 'its record, rebase.record, is in the directory'
BEGUN_WORDS = "the present map's header is marked begun"
for _p in KILLS:
    if _p != 'removed':
        REFUSALS[f'dk_{_p}_start'] = (13, START_WORDS, None)
        REFUSALS[f'dk_{_p}_onto'] = (2, 'has begun and not ended: run it again with --onto', None)
    REFUSALS[f'dk_{_p}_again'] = (12, 'nothing to rebase', None)
REFUSALS['dk_begun_header'] = (13, BEGUN_WORDS, None)
# The starts that must refuse, and touch no device.
STARTS = tuple(k for k in REFUSALS if k.startswith('dk_') and REFUSALS[k][0] == 13)


def kill_keys(p):
    """The pins of the kill at P, in the course's order."""
    keys = [f'dk_{p}_killed', f'dk_{p}_state']
    if p != 'removed':
        keys.append(f'dk_{p}_start')
        if p == 'begun':
            keys.append('dk_begun_header')
        keys += [f'dk_{p}_onto', f'dk_{p}_rerun']
    keys.append(f'dk_{p}_again')
    if p == START_AFTER:
        keys += ['dk_used_zero', 'dk_reads_head', 'ctl_dk_local', 'dk_first_whole']
    return keys


# The pins of crebase, in order, and the verdict each must read.
EXPECTED = (
    ('fs', 'ok'), ('b_not_cache', 'ok'), ('rest_1', 'ok'), ('ag1_enrolled', 'ok'), ('ag2_under_way', 'ok'),
    ('b_nostop_base', 'ok'), ('a_moved', 'ok'), ('a_stop', 'ok'), ('a_why', 'ok'), ('a_text', 'ok'),
    ('b_serving', 'ok'), ('b_agent_held', 'ok'), ('b_agent_under_way', 'ok'), ('b_agent_imported', 'ok'),
    ('b_waiting', 'ok'), ('b_lock', 'ok'), ('b_onto', 'ok'), ('b_dry_run', 'ok'), ('b_unreadable', 'ok'),
) + tuple((f'ctl_c{x}_local', 'CAUGHT') if p == 'local' else (f'c{x}_{p}', 'ok') for x in 'ab' for p in (
    'rebased', 'dropped', 'header_rebased', 'punched', 'used_zero', 'reads_head', 'local', 'first_whole',
    'parent', 'row', 'advanced', 'header_v3')) + (
    ('cb_rolled', 'ok'), ('cc_rebased', 'ok'), ('cc_stops_again', 'ok'), ('cc_lease', 'ok'), ('ce_killed', 'ok'),
    ('ce_header_pending', 'ok'), ('b_nostop_pending', 'ok'), ('ce_advance', 'ok'), ('ce_header_v3', 'ok'),
) + tuple((k, 'CAUGHT' if k.startswith('ctl_') else 'ok') for p in KILLS for k in kill_keys(p)) + (
    ('cd_ready', 'ok'), ('cd_head_moved', 'ok'), ('cd_head_kept', 'ok'), ('bz_detach', 'ok'), ('bz_zpool', 'INFO'),
    ('b_deleted', 'ok'), ('b_no_flag', 'ok'), ('b_agent_guid', 'ok'), ('bz_suspended', 'ok'),
    ('b_agent_suspended', 'ok'), ('bz_suspended_read', 'INFO'),
)
# The controls planned (cache-rebase-record.sh's RB_PLANNED): plant ->
# the pins that must each catch it. None is offered by a daemon or an
# agent of this package.
CONTROLS = {
    'rebase-no-punch': ('ca_punched', 'cb_punched'),
    'rebase-keep-mark': ('ca_header_v3', 'cb_header_v3', 'ce_header_v3'),
    'rebase-pass-held': ('b_agent_held',),
    # Case D's, each a defect the daemon's own tests plant
    # (skyzfs-local's RebaseMutants, skyzfsd's rebase Mutants), none
    # offered as a --plant by a binary.
    'rebase-open-ignores-record': tuple(f'dk_{p}_start' for p in KILLS if p != 'removed'),
    'rebase-open-ignores-begun': ('dk_begun_header',),
    'rebase-no-new-token': tuple(f'dk_{p}_state' for p in KILLS[KILLS.index('token'):]),
    'rebase-header-before-slots': ('dk_slots_state',),
    'rebase-punch-before-map': tuple(f'dk_{p}_state' for p in KILLS[KILLS.index('begun'):KILLS.index('punch')]),
    'rebase-record-head-not-compared': tuple(f'dk_{p}_onto' for p in KILLS if p != 'removed'),
}
CTL_KEY = 'ctl_rebase'


# --- The present map's header (crates/skyzfs-local inplace/present.rs). ---

PAGE = 4096
COPIES = 3
SUM_AT = PAGE - 4
MAGIC = b'SKZPRSNT'
MARKS = {0: 'none', 1: 'begun', 2: 'rebased'}


def _crc32c_table():
    t = []
    for i in range(256):
        c = i
        for _ in range(8):
            c = (c >> 1) ^ 0x82F63B78 if c & 1 else c >> 1
        t.append(c)
    return t


_CRC = _crc32c_table()


def crc32c(data):
    c = 0xFFFFFFFF
    for b in data:
        c = _CRC[(c ^ b) & 0xFF] ^ (c >> 8)
    return c ^ 0xFFFFFFFF


def read_header(raw):
    """The present map's bytes -> {key: value} of its header's newest whole copy."""
    if len(raw) < COPIES * PAGE:
        raise ValueError(f'{len(raw)} bytes, fewer than the header\'s {COPIES} copies')
    best, versions = None, []
    for c in range(COPIES):
        page = raw[c * PAGE:(c + 1) * PAGE]
        if page[16:24] == MAGIC:
            versions.append(struct.unpack_from('<I', page, 24)[0])
        if crc32c(page[:SUM_AT]) != struct.unpack_from('<I', page, SUM_AT)[0]:
            continue
        number, seq = struct.unpack_from('<QQ', page, 0)
        if number != 0:
            continue
        if best is None or seq > best[0]:
            best = (seq, page)
    if best is None:
        raise ValueError('no whole copy of the header')
    seq, h = best
    if h[16:24] != MAGIC:
        raise ValueError('the header has no magic')
    version = struct.unpack_from('<I', h, 24)[0]
    mark = MARKS.get(h[83], f'unknown {h[83]}') if version == 4 else 'none'
    out = {
        'version': str(version),
        'seq': str(seq),
        'mark': mark,
        'base': h[88:120].hex() if h[80] == 1 else 'none',
        'pending': 'yes' if h[81] == 1 else 'no',
        'approved_head': h[168:200].hex() if version == 4 else 'none',
        'approved_row': 'none',
        'approved_commit': 'none',
        'approved_token': 'none',
        'versions': ','.join(str(v) for v in versions) or 'none',
    }
    if version == 4 and h[84] == 1:
        n, g = struct.unpack_from('<QQ', h, 216)
        out['approved_row'] = f'{h[200:216].hex()}:{n}:{g}'
        if h[85] == 1:
            out['approved_commit'] = h[232:264].hex()
        if h[86] == 1:
            out['approved_token'] = h[264:280].hex()
    return out


SLOT_BYTES = 80
BODY_AT = 16
SLOTS_PER_PAGE = (SUM_AT - BODY_AT) // SLOT_BYTES
FREE = (1 << 64) - 1


def newest(raw, p):
    """Logical page P's newest whole copy in the map's bytes, or None."""
    best = None
    for c in range(COPIES):
        at = (p * COPIES + c) * PAGE
        page = raw[at:at + PAGE]
        if len(page) < PAGE or crc32c(page[:SUM_AT]) != struct.unpack_from('<I', page, SUM_AT)[0]:
            continue
        number, seq = struct.unpack_from('<QQ', page, 0)
        if number == p and (best is None or seq > best[0]):
            best = (seq, page)
    return None if best is None else best[1]


def read_slots(raw):
    """The map's bytes -> {slots, slots_used, present_blocks}: the table's
    size (the header's bytes 56..64), the slots that name a chunk and the
    blocks they mark present (firm or tentative), each slot read from its
    page's newest whole copy (present.rs: slot = chunk, 4 words firm, 4
    tentative, flags)."""
    h = newest(raw, 0)
    if h is None:
        raise ValueError('no whole copy of the header')
    slots = struct.unpack_from('<Q', h, 56)[0]
    used = present = 0
    for i in range(slots):
        p = i // SLOTS_PER_PAGE + 1
        page = newest(raw, p)
        if page is None:
            raise ValueError(f'no whole copy of page {p}')
        at = BODY_AT + (i % SLOTS_PER_PAGE) * SLOT_BYTES
        chunk = struct.unpack_from('<Q', page, at)[0]
        words = struct.unpack_from('<8Q', page, at + 8)
        if chunk == FREE:
            if any(words):
                raise ValueError(f'free slot {i} has marks')
            continue
        used += 1
        present += sum(bin(a | b).count('1') for a, b in zip(words[:4], words[4:]))
    return {'slots': str(slots), 'slots_used': str(used), 'present_blocks': str(present)}


def read_map(raw):
    """read_header's lines and read_slots's, or slots_error WHY where the slots do not read."""
    out = read_header(raw)
    try:
        out.update(read_slots(raw))
    except ValueError as e:
        out['slots_error'] = cc.flat(e)
    return out


def header_main(path, out):
    try:
        with open(path, 'rb') as fh:
            text = ''.join(f'{k} {v}\n' for k, v in read_map(fh.read()).items())
    except (OSError, ValueError) as e:
        text = f'error {cc.flat(e)}\n'
    with open(out, 'w') as fh:
        fh.write(text)
    return 0


# --- The course's files. ---

class Facts:
    """What the course left in DIR/r, each file read when asked; None where it is missing."""

    def __init__(self, rdir, size):
        self.cdir = os.path.join(rdir, 'r')
        self.size = size

    def text(self, fn):
        return cc.text(self.cdir, fn, must=False)

    def status(self, fn):
        t = self.text(fn)
        return None if t is None else cc.read_status(t)

    def table(self, fn):
        t = self.text(fn)
        if t is None:
            return None
        return dict((p + [''])[:2] for p in (ln.split('\t', 1) for ln in t.splitlines()) if p[0])

    def rc(self, fn):
        t = self.text(fn)
        return None if t is None else t.strip()

    def read(self, label):
        t = self.text(f'{label}.tsv')
        return None if t is None else kc.Read(t, f'{label}.tsv')

    def sums(self, label):
        t = self.text(f'{label}.sha256')
        if t is None:
            return None
        if 'rb_hash failed' in t:
            raise RigError(f'{label}.sha256: the directory could not be read')
        return cc.read_sums(t)

    def head(self, fn):
        """Head's commit in node B's row or act in FN, or None."""
        t = self.text(fn)
        if t is None:
            return None
        for ln in t.splitlines():
            f = ln.split('\t')
            if f[0] == 'head' and len(f) >= 2 and HEX64.fullmatch(f[1]):
                return f[1]
        return None

    def row(self, fn):
        """node B's row in FN -> {head, state, number, group, commit, token, lease}, or None."""
        t = self.text(fn)
        if t is None:
            return None
        out = {}
        for ln in t.splitlines():
            f = ln.split('\t')
            if f[0] == 'head' and len(f) >= 2:
                out['head'] = f[1]
            elif f[0] == 'row' and len(f) == 4:
                out['state'], out['number'], out['group'] = f[1], f[2], f[3]
            elif f[0] == 'row' and len(f) >= 2:
                out['state'] = f[1]
            elif f[0] == 'row_commit' and len(f) == 2:
                out['commit'] = f[1]
            elif f[0] == 'row_token' and len(f) == 2:
                out['token'] = f[1]
            elif f[0] == 'lease':
                out['lease'] = ' '.join(f[1:])
        return out

    def header(self, label):
        return self.status(f'header-{label}.tsv')


def said(st, *keys):
    return ', '.join(f'{k} {st.get(k, "missing")}' for k in keys)


def number(v):
    v = (v or '').strip()
    return int(v) if v.isdigit() else None


def waited(f, label):
    """LABEL-wait.tsv -> (seconds or None, limit, the last status) or None where missing. A match the course
    found after its limit (a status read begun in time, or a nudge's sync, can end past it) reads as not come."""
    w, st = f.table(f'{label}-wait.tsv'), f.status(f'{label}-status.txt')
    if w is None or 'seconds' not in w or st is None:
        return None
    s, limit = number(w.get('seconds')), number(w.get('limit'))
    if s is not None and limit is not None and s > limit:
        s = None
    return s, w.get('limit', '?'), st


def guarded_base(f):
    """C's base at the stop: the commit a-row.txt's row names (its head where the row names none), or None."""
    r = f.row('a-row.txt')
    if r is None:
        return None
    commit = r.get('commit')
    if commit and HEX64.fullmatch(commit):
        return commit
    head = r.get('head')
    return head if head and HEX64.fullmatch(head) else None


# --- The refusals. ---

def judge_refusal(f, label, premise=None, table=None):
    """A refusal of REFUSALS (or TABLE, of the same form) -> its line.
    PREMISE: a line of the state the refusal needs; where it is not ok, the
    refusal is not reached."""
    want, words, ran = (REFUSALS if table is None else table)[label]
    if premise is not None and premise[1] not in ('ok', 'INFO'):
        return label, 'ERROR', f'not reached: {premise[0]} reads {premise[1]}'
    rc = f.rc(f'{label}.rc')
    if rc is None:
        return label, 'ERROR', f'no {label}.rc: not reached'
    pre0, pre, post = (f.sums(f'{label}-{k}') for k in ('pre0', 'pre', 'post'))
    if None in (pre0, pre, post):
        return label, 'ERROR', f'{label}: the directory\'s reads before and after are not all there'
    err, out = f.text(f'{label}.err'), f.text(f'{label}.out')
    if err is None or out is None:
        return label, 'ERROR', f'no {label}.err or {label}.out'
    wrong = []
    if rc != str(want):
        wrong.append(f'exit {rc}, not {want}' + (' (not ended in its limit)' if rc == '124' else ''))
    if words not in err and words not in out:
        wrong.append(f'no `{words}` in what it said')
    if ran is False and AGENT_RAN in err:
        wrong.append('the agent ran skyzfsd rebase')
    if ran is True and AGENT_RAN not in err:
        wrong.append('the agent did not run skyzfsd rebase')
    said_ = cc.flat(err.strip().splitlines()[-1] if err.strip() else out.strip()[-200:])
    if wrong:
        return label, 'FAILED', f'{"; ".join(wrong)}: {said_}'
    if pre0 != pre:
        moving = sorted(k for k in set(pre0) | set(pre) if pre0.get(k) != pre.get(k))
        return label, 'ERROR', (f'the directory was not at rest before the refusal ({" ".join(moving)} changed '
                                'between the two reads): not reached')
    changed = sorted(k for k in set(pre) | set(post) if pre.get(k) != post.get(k))
    if changed:
        return label, 'FAILED', f'exit {rc}, but the directory changed: {" ".join(changed)}: {said_}'
    return label, 'ok', f'exit {rc}, the directory unchanged ({len(post)} files): {said_}'


def dry_run_said(text):
    out = {}
    for ln in (text or '').splitlines():
        k, _, v = ln.partition(' ')
        if k and k not in out:
            out[k] = v
    return out


def judge_dry_run(f, moved, base):
    line = judge_refusal(f, 'b_dry_run')
    if line[1] != 'ok':
        return line
    if base is None:
        return 'b_dry_run', 'ERROR', 'C\'s base at the stop is not known (no a-row.txt): not reached'
    d = dry_run_said(f.text('b_dry_run.out'))
    wrong = []
    if moved is not None and d.get('head') != moved:
        wrong.append(f'head {d.get("head", "missing")}, not node B\'s {moved}')
    if d.get('base') != base:
        wrong.append(f'base {d.get("base", "missing")}, not C\'s {base or "?"}')
    held = number(d.get('held_copies_bytes'))
    if not held:
        wrong.append(f'held_copies_bytes {d.get("held_copies_bytes", "missing")}: a cut is held')
    if '--onto' not in d.get('approve', '') or '--yes' not in d.get('approve', ''):
        wrong.append('no approve line with --onto and --yes')
    if wrong:
        return 'b_dry_run', 'FAILED', '; '.join(wrong)
    return 'b_dry_run', 'ok', (f'{line[2]}; head {d["head"][:16]}, base {d["base"][:16]}, held_copies_bytes {held}, '
                               f'present_bytes {d.get("present_bytes", "?")}')


# --- The premises. ---

def judge_fs(f):
    got = {}
    for fs in ('ext4', 'xfs'):
        t = f.text(f'fs-{fs}.txt')
        got[fs] = (t or '').split()[0] if (t or '').split() else None
    if got != {'ext4': 'ext4', 'xfs': 'xfs'}:
        return 'fs', 'ERROR', f'the file systems are {got}, not ext4 and xfs'
    size = f.table('fs-size.tsv')
    if size is None or number(size.get('fs_mb')) is None:
        return 'fs', 'ERROR', 'no fs-size.tsv: the loop file systems\' size against the reserve is not known'
    return 'fs', 'ok', (f'the volume\'s directory on ext4, then on XFS, each {size["fs_mb"]} MiB (the reserve '
                        f'{size.get("reserve_mb")} MiB, zfs_dirty_data_max {size.get("dirty_data_max")})')


def judge_rest(f):
    st, row, hd = f.status('rest-1.txt'), f.row('rest-1-row.txt'), f.header('rest-1')
    if st is None or row is None or hd is None:
        return 'rest_1', 'ERROR', 'no rest-1.txt, rest-1-row.txt or header-rest-1.tsv'
    if st.get('upload_state') != 'idle' or st.get('cuts_held') != '0' or number(st.get('uploaded')) in (None, 0):
        what = said(st, 'upload_state', 'cuts_held', 'uploaded')
        return 'rest_1', 'ERROR', f'C was not at rest with a cut uploaded: {what}'
    if row.get('head') != hd.get('base'):
        return 'rest_1', 'ERROR', f'head {row.get("head")} is not the base {hd.get("base")}: 12 is not reached'
    return 'rest_1', 'ok', f'C at rest, head {row["head"][:16]} its base'


def judge_enrolled(f):
    rc, rec = f.rc('ag1-publish.rc'), f.text('ag1-record.txt') or ''
    m = re.search(r'^enrolled (\S+) pool_guid=(\d+) leaf_guid=(\d+)$', rec, re.M)
    if rc != '0' or not m:
        return 'ag1_enrolled', 'ERROR', (f'the agent\'s first publish ended {rc}, record: '
                                         f'{cc.flat(rec)[:300]}: its GUIDs are not known, or a publish is '
                                         'under way in AG1 and every agent case after it is refused for that')
    under = re.findall(r'^publish (\S+) ', rec, re.M)
    if under:
        return 'ag1_enrolled', 'ERROR', (f'a publish is under way in AG1 ({" ".join(under)}): the agent\'s cases '
                                         'with AG1 would be refused for that')
    return 'ag1_enrolled', 'ok', f'enrolled {m.group(1)} pool_guid={m.group(2)} leaf_guid={m.group(3)}'


def enrolled_guid(f):
    m = re.search(r'^enrolled \S+ pool_guid=(\d+) ', f.text('ag1-record.txt') or '', re.M)
    return m.group(1) if m else None


def judge_under_way(f):
    rec = f.text('ag2-record.txt') or ''
    names = re.findall(r'^publish (\S+) ', rec, re.M)
    if f.rc('ag2-publish.rc') is None:
        return 'ag2_under_way', 'ERROR', 'no ag2-publish.rc: the publish was not run'
    if not names:
        return 'ag2_under_way', 'ERROR', (f'no publish under way in AG2 (its publish ended {f.rc("ag2-publish.rc")}): '
                                          f'{cc.flat(rec)[:200]}')
    return 'ag2_under_way', 'ok', f'under way: {" ".join(names)} (the publish ended {f.rc("ag2-publish.rc")})'


def judge_moved(f, label, key, was):
    rc, h = f.rc(f'{label}-moved.rc'), f.head(f'{label}-moved.txt')
    if was is None:
        return key, 'ERROR', f'no {label}-row.txt: node B\'s row before the commit ({label}) is not known'
    if rc != '0' or h is None or h == was:
        return key, 'ERROR', f'node B\'s commit ({label}) ended {rc}, head {h}: head was not moved'
    return key, 'ok', f'node B committed {h[:16]} onto head'


# --- A: the stop. ---

def judge_stop(f, moved, base):
    w = waited(f, 'a')
    if w is None:
        lines = [('a_stop', 'ERROR', 'no a-wait.tsv: not reached')]
        return lines + [(k, 'ERROR', 'no a-wait.tsv: not reached') for k in ('a_why', 'a_text')]
    s, limit, st = w
    what = said(st, 'upload_state', 'upload_eviction', 'cuts_held', 'upload_why')
    if s is None:
        stop = ('a_stop', 'FAILED', f'no no_descent in {limit} s after node B\'s commit: {what}')
    elif st.get('upload_eviction') != 'stopped' or number(st.get('cuts_held')) in (None, 0):
        stop = ('a_stop', 'FAILED', f'no_descent {s} s on, but eviction not stopped or no cut held: {what}')
    else:
        stop = ('a_stop', 'ok', f'no_descent {s} s on: {what}')
    why = st.get('upload_why', '')
    if moved is None or base is None:
        why_line = ('a_why', 'ERROR', 'head or the base not known')
    elif f'head {moved[:16]} not from base {base[:16]}' in why:
        why_line = ('a_why', 'ok', why)
    else:
        why_line = ('a_why', 'FAILED', f'the reason does not name head {moved[:16]} and base {base[:16]}: {why}')
    text = st.get('upload', '')
    if STOP_TEXT in text:
        text_line = ('a_text', 'ok', text)
    else:
        text_line = ('a_text', 'FAILED', f'the status\'s text does not name `{STOP_TEXT}`: {text or "missing"}')
    return [stop, why_line, text_line]


# --- C: a discard and the start after it. ---

def judge_rebased(f, x, label, h, agent):
    key = f'c{x}_rebased'
    rc = f.rc(f'{label}.rc')
    if rc is None or h is None:
        return key, 'ERROR', f'no {label}.rc or no approved head: not reached'
    out, err = f.text(f'{label}.out'), f.text(f'{label}.err')
    if out is None or err is None:
        return key, 'ERROR', f'no {label}.out or {label}.err'
    wrong = []
    if rc != '0':
        wrong.append(f'exit {rc}')
    if f'rebased onto {h}' not in out:
        wrong.append(f'no `rebased onto {h[:16]}...`')
    if agent and 'skyzfsd rebase exited with status 0 (agent exit 0)' not in err:
        wrong.append('the agent did not say skyzfsd\'s 0')
    if wrong:
        return key, 'FAILED', f'{"; ".join(wrong)}: {cc.flat(err)[-300:]}'
    return key, 'ok', cc.flat(out)


def judge_dropped(f, x):
    key = f'c{x}_dropped'
    t = f.text(f'files-{x}-after.txt')
    if t is None:
        return key, 'ERROR', f'no files-{x}-after.txt'
    names = set(t.split())
    left = sorted(names & {'rebase.record', 'rebase.record.new', 'copies.img'})
    if left:
        return key, 'FAILED', f'left after the discard: {" ".join(left)}'
    return key, 'ok', f'no record, no held copies: {" ".join(sorted(names))}'


def judge_header(f, label, key, want):
    """header-LABEL.tsv against WANT {key: value}."""
    hd = f.header(label)
    if hd is None:
        return key, 'ERROR', f'no header-{label}.tsv'
    if 'error' in hd:
        return key, 'FAILED', f'the present map does not read: {hd["error"]}'
    wrong = [f'{k} {hd.get(k, "missing")}, not {v}' for k, v in want.items() if hd.get(k) != v]
    if wrong:
        return key, 'FAILED', '; '.join(wrong)
    return key, 'ok', said(hd, 'version', 'mark', 'base', 'pending', 'approved_head', 'approved_row', 'versions')


def judge_punched(f, x, fs):
    key = f'c{x}_punched'
    before, after = f.table(f'alloc-{x}-before.tsv'), f.table(f'alloc-{x}-after.tsv')
    if before is None or after is None:
        return key, 'ERROR', f'no alloc-{x}-before.tsv or alloc-{x}-after.tsv'
    if after.get('fstype') != fs:
        return key, 'ERROR', f'the image is on {after.get("fstype") or "?"}, not {fs}'
    b, a = number(before.get('allocated')), number(after.get('allocated'))
    if b is None or a is None:
        return key, 'ERROR', f'allocated {before.get("allocated")} before, {after.get("allocated")} after'
    if b < BEFORE_MIN:
        return key, 'ERROR', f'{b} bytes allocated before the discard, under {BEFORE_MIN}: nothing to punch'
    if a > NEAR_ZERO:
        return key, 'FAILED', f'{a} bytes allocated after the discard on {fs} (before: {b}), over {NEAR_ZERO}'
    return key, 'ok', f'on {fs}: {b} bytes allocated before, {a} after, length {after.get("length")}'


def judge_used_zero(f, x, key=None):
    key = key or f'c{x}_used_zero'
    st = f.status(f'{x}-start.txt')
    if st is None:
        return key, 'ERROR', f'no {x}-start.txt'
    keys = ('cuts_held', 'writes', 'cache_used_image', 'cache_present_blocks', 'cache_filled', 'cache_slots_used',
            'cache_fetches')
    what = said(st, *keys)
    if st.get('writes') != '0':
        return key, 'ERROR', f'a write before the first status: what is present cannot be told from it: {what}'
    present, filled, used, slots = (number(st.get(k)) for k in
                                    ('cache_present_blocks', 'cache_filled', 'cache_used_image', 'cache_slots_used'))
    if slots is None:
        return key, 'ERROR', f'no cache_slots_used in the status: {what}'
    if st.get('cuts_held') != '0' or present is None or present != filled:
        return key, 'FAILED', f'at the start after the discard, something present was not fetched since: {what}'
    # N3's count (present.rs slot_count): each chunk with a slot counts
    # max(its present blocks x BLOCK, CHUNK_COUNTED), and a slot holds at
    # most CHUNK_BLOCKS present. The least is the larger of the present
    # bytes and CHUNK_COUNTED per slot. The sum of a convex term is at its
    # most with the blocks packed into as few chunks as can hold them: full
    # chunks, one with the rest, the others empty at CHUNK_COUNTED each.
    if present > slots * CHUNK_BLOCKS:
        return key, 'FAILED', (f'{present} present blocks do not fit in {slots} chunks of {CHUNK_BLOCKS} '
                               f'blocks: {what}')
    full, rest = divmod(present, CHUNK_BLOCKS)
    least = CHUNK_COUNTED // BLOCK
    low = max(present * BLOCK, slots * CHUNK_COUNTED)
    high = (slots * least + full * (CHUNK_BLOCKS - least) + max(0, rest - least)) * BLOCK
    if used is None or not low <= used <= high:
        return key, 'FAILED', (f'cache_used_image {st.get("cache_used_image")} is not the count of {present} '
                               f'present blocks in {slots} chunks ({low} to {high}): {what}')
    return key, 'ok', f'nothing present but what this serve fetched (udev\'s probe, at most): {what}'


def whole_read(f, label, key, what, fails):
    """LABEL.tsv read whole -> (the read, None) or (None, a line); FAILS: a
    read not whole is FAILED (the device's), else ERROR (the rig's)."""
    r, rc = f.read(label), f.rc(f'{label}.rc')
    if r is None or rc is None:
        return None, (key, 'ERROR', f'no {label}.tsv or {label}.rc')
    if rc != '0' or not r.whole(f.size):
        return None, (key, 'FAILED' if fails else 'ERROR',
                      f'{what} ended {rc}: {r.bytes} of {f.size} bytes, {r.status}')
    return r, None


def differ(a, b):
    def sha(r, i):
        return r.chunks.get(i, (None,))[0]
    return sorted(i for i in set(a.chunks) | set(b.chunks) if sha(a, i) != sha(b, i))


def judge_reads_head(f, x, key=None):
    key = key or f'c{x}_reads_head'
    head, bad = whole_read(f, f'{x}-head', key, 'node B\'s read of head', False)
    if bad:
        return bad
    dev, bad = whole_read(f, f'{x}-read', key, 'the device\'s whole read', True)
    if bad:
        return bad
    d = differ(dev, head)
    if d:
        return key, 'FAILED', (f'{len(d)} of {len(head.chunks)} chunks differ from head\'s content, the first '
                               f'{" ".join(map(str, d[:8]))}')
    return key, 'ok', f'every one of {len(head.chunks)} chunks as node B reads head'


def judge_local(f, x, key=None, stop=None):
    key = key or f'ctl_c{x}_local'
    head, bad = whole_read(f, f'{x}-head', key, 'node B\'s read of head', False)
    if bad:
        return key, 'ERROR', bad[2]
    stop, bad = whole_read(f, stop or f'{x}-stop-read', key, 'the device\'s read in the stop', False)
    if bad:
        return key, 'ERROR', bad[2]
    d = differ(stop, head)
    if not d:
        return key, 'FAILED', 'the device in the stop read as head: the pin cannot tell the dropped history from head'
    return key, 'CAUGHT', f'{len(d)} chunks of the device in the stop differ from head'


def judge_first_whole(f, x, key=None):
    key = key or f'c{x}_first_whole'
    w = waited(f, f'{x}-first')
    if w is None:
        return key, 'ERROR', f'no {x}-first-wait.tsv'
    s, limit, st = w
    what = said(st, 'uploaded', 'uploaded_whole', 'upload_rule', 'upload_mismatches', 'upload_checked',
                'upload_state', 'upload_why')
    if s is None:
        return key, 'FAILED', f'no cut uploaded in {limit} s after the import: {what}'
    if number(st.get('uploaded_whole')) in (None, 0) or st.get('upload_mismatches') != '0':
        return key, 'FAILED', f'the first upload: {what}'
    return key, 'ok', f'{s} s after the import: {what}'


def judge_parent(f, x, h):
    key = f'c{x}_parent'
    t, rc = f.text(f'{x}-log.txt'), f.rc(f'{x}-log.txt.rc')
    if t is None or rc is None or h is None:
        return key, 'ERROR', f'no {x}-log.txt, its .rc or no approved head'
    if rc == '4':
        return key, 'FAILED', f'node B could not read a commit of head\'s log: {cc.flat(t)[-200:]}'
    try:
        log = cc.read_log(t)
    except RigError as e:
        return key, 'ERROR', f'{x}-log.txt: {e}'
    kids = [c for c in log if c['parent'] == h]
    if not kids:
        return key, 'FAILED', f'no commit of head\'s log has {h[:16]} as its parent ({len(log)} commits)'
    return key, 'ok', f'{kids[0]["commit"][:16]} committed onto {h[:16]}, head {log[0]["commit"][:16]}'


def judge_row(f, x):
    key = f'c{x}_row'
    r = f.row(f'{x}-end-row.txt')
    if r is None:
        return key, 'ERROR', f'no {x}-end-row.txt'
    wrong = []
    if r.get('commit') != r.get('head'):
        wrong.append(f'row_commit {r.get("commit")} is not head {r.get("head")}')
    if r.get('state') in (None, 'none', FOREIGN_STATE) or (r.get('state') or '').startswith('unreadable'):
        wrong.append(f'the row names state {r.get("state")}, not C\'s')
    if r.get('token') in (None, 'none', FOREIGN_TOKEN):
        wrong.append(f'row_token {r.get("token")}')
    if wrong:
        return key, 'FAILED', '; '.join(wrong)
    return key, 'ok', f'row {r["state"]} {r.get("number")} {r.get("group")} on head {r["head"][:16]}, its token'


def judge_advanced(f, x):
    key = f'c{x}_advanced'
    st = f.status(f'{x}-end.txt')
    if st is None:
        return key, 'ERROR', f'no {x}-end.txt'
    keys = ('upload_state', 'cuts_held', 'upload_bases_advanced', 'upload_eviction', 'upload_mismatches')
    if (st.get('upload_state') != 'idle' or st.get('cuts_held') != '0'
            or number(st.get('upload_bases_advanced')) in (None, 0) or st.get('upload_eviction') != 'allowed'
            or st.get('upload_mismatches') != '0'):
        return key, 'FAILED', f'at rest after the first cuts: {said(st, *keys)}'
    return key, 'ok', said(st, *keys)


def approved_row_said(r):
    """node B's row as read before the discard -> the header's approved row fields it must equal."""
    state = r.get('state')
    if state in (None, 'none'):
        return {'approved_row': 'none', 'approved_commit': 'none', 'approved_token': 'none'}
    return {'approved_row': f'{state}:{r.get("number")}:{r.get("group")}',
            'approved_commit': r.get('commit', 'none'), 'approved_token': r.get('token', 'none')}


def case_keys(x):
    return [k for k, _ in EXPECTED if (k.startswith(f'c{x}_') or k == f'ctl_c{x}_local') and k != 'cb_rolled']


def case_lines(f, x, h, fs, agent):
    if h is None:
        return not_reached(case_keys(x), 'the approved head is not known')
    label = 'a_rebase' if x == 'a' else 'b_rebase'
    end_head = (f.row(f'{x}-end-row.txt') or {}).get('head', '?')
    approved = f.row(f'{x}-approved-row.txt')
    if approved is None:
        rebased = (f'c{x}_header_rebased', 'ERROR', f'no {x}-approved-row.txt: the row approved is not known')
    else:
        rebased = judge_header(f, f'{x}-after', f'c{x}_header_rebased',
                               {'version': '4', 'mark': 'rebased', 'approved_head': h, 'base': h, 'pending': 'no',
                                **approved_row_said(approved)})
    return [
        judge_rebased(f, x, label, h, agent),
        judge_dropped(f, x),
        rebased,
        judge_punched(f, x, fs),
        judge_used_zero(f, x),
        judge_reads_head(f, x),
        judge_local(f, x),
        judge_first_whole(f, x),
        judge_parent(f, x, h),
        judge_row(f, x),
        judge_advanced(f, x),
        judge_header(f, f'{x}-end', f'c{x}_header_v3',
                     {'version': '3', 'mark': 'none', 'base': end_head, 'pending': 'no'}),
    ]


def not_reached(keys, why):
    return [(k, 'ERROR', f'not reached: {why}') for k in keys]


def judge_rolled(f, label, key, want):
    rc, h = f.rc(f'{label}.rc'), f.head(label)
    if rc != '0' or h is None or (want is not None and h != want):
        return key, 'ERROR', f'node B\'s rollback ended {rc}, head {h}, not {want}'
    return key, 'ok', f'head rolled back to {h[:16]}'


# --- C (c), (e), (d). ---

def judge_c(f):
    c1, c2 = f.head('c1-moved.txt'), f.head('c2-moved.txt')
    pre = 'cc_rebased'
    if f.rc('c1-moved.rc') != '0' or f.rc('c2-moved.rc') != '0' or not c1 or not c2 or c1 == c2:
        lines = [(pre, 'ERROR', f'node B\'s two commits: {f.rc("c1-moved.rc")} {f.rc("c2-moved.rc")}')]
    elif f.rc('c_rebase.rc') != '0' or f'rebased onto {c1}' not in (f.text('c_rebase.out') or ''):
        lines = [(pre, 'ERROR', f'the rebase onto {c1[:16]} ended {f.rc("c_rebase.rc")}: '
                                f'{cc.flat(f.text("c_rebase.err") or "")[-200:]}')]
    else:
        lines = [(pre, 'ok', f'rebased onto {c1[:16]}, then head moved to {c2[:16]}')]
    if lines[0][1] != 'ok':
        return lines + not_reached(('cc_stops_again', 'cc_lease'), pre)
    w = waited(f, 'c')
    if w is None:
        lines.append(('cc_stops_again', 'ERROR', 'no c-wait.tsv'))
    else:
        s, limit, st = w
        what = said(st, 'upload_state', 'upload_eviction', 'uploaded', 'upload_why')
        why = st.get('upload_why', '')
        if s is None:
            lines.append(('cc_stops_again', 'FAILED', f'no no_descent in {limit} s: {what}'))
        elif (st.get('upload_eviction') != 'stopped' or st.get('uploaded') != '0' or not why.startswith(NO_CUT_WHY)
              or f'head {c2[:16]}' not in why):
            lines.append(('cc_stops_again', 'FAILED', f'no_descent {s} s on, but: {what}'))
        else:
            lines.append(('cc_stops_again', 'ok', f'no_descent {s} s on: {what}'))
    lines.append(judge_lease(f))
    return lines


def judge_lease(f):
    key = 'cc_lease'
    rc, r = f.rc('c_dry.rc'), f.row('c-lease-row.txt')
    if rc is None or r is None:
        return key, 'ERROR', 'no c_dry.rc or c-lease-row.txt'
    nb = r.get('lease', 'none')
    if nb == 'none':
        return key, 'ERROR', 'node B reads no lease after the kill: the case is not reached'
    holder, epoch, expires = (nb.split(' ') + ['', '', ''])[:3]
    d = dry_run_said(f.text('c_dry.out')).get('lease', 'missing')
    want = f'holder={holder} epoch={epoch} expires_unix_ms={expires}'
    if rc != '2' or d != want:
        return key, 'FAILED', f'the dry run (exit {rc}) says lease {d}; node B: {want}'
    return key, 'ok', f'lease {d}, as node B reads it'


def judge_e(f):
    c2 = f.head('c2-moved.txt')
    k = f.table('e-kill.tsv') or {}
    log = f.text('serve-7.log') or ''
    lg = None
    try:
        t = f.text('e-log.txt')
        lg = cc.read_log(t) if t is not None else None
    except RigError:
        lg = None
    ce1 = f.head('e-row.txt')
    if f.rc('c_rebase2.rc') != '0':
        pre = ('ce_killed', 'ERROR', f'the rebase onto head after (c) ended {f.rc("c_rebase2.rc")}')
    elif k.get('status') != '137' or k.get('how') != 'hook' or HOOK_LINE not in log:
        pre = ('ce_killed', 'ERROR', f'serve 7 was not killed by its hook at swap:1: {k}')
    elif not lg or lg[0]['commit'] != ce1 or lg[0]['parent'] != c2:
        pre = ('ce_killed', 'ERROR', f'head {ce1} after the kill is not a commit onto {c2}')
    else:
        pre = ('ce_killed', 'ok', f'serve 7 killed at swap:1, head {ce1[:16]} onto {c2[:16]}')
    if pre[1] != 'ok':
        return [pre] + not_reached(('ce_header_pending', 'b_nostop_pending', 'ce_advance', 'ce_header_v3'), 'ce_killed')
    lines = [pre,
             judge_header(f, 'e-before', 'ce_header_pending',
                          {'version': '4', 'mark': 'rebased', 'pending': 'yes', 'approved_head': c2, 'base': c2}),
             judge_refusal(f, 'b_nostop_pending')]
    w = waited(f, 'e')
    if w is None:
        lines.append(('ce_advance', 'ERROR', 'no e-wait.tsv'))
    else:
        s, limit, st = w
        what = said(st, 'upload_bases_advanced', 'upload_eviction', 'upload_found_committed', 'upload_state')
        if s is None or st.get('upload_eviction') != 'allowed':
            lines.append(('ce_advance', 'FAILED', f'no base advanced and eviction allowed in {limit} s: {what}'))
        else:
            lines.append(('ce_advance', 'ok', f'{s} s on: {what}'))
    end = f.head('e-end-row.txt')
    if end is None:
        lines.append(('ce_header_v3', 'ERROR', 'no e-end-row.txt: head after serve 8 is not known'))
    else:
        lines.append(judge_header(f, 'e-end', 'ce_header_v3',
                                  {'version': '3', 'mark': 'none', 'base': end, 'pending': 'no'}))
    return lines


def judge_d(f):
    d1 = f.head('d1-moved.txt')
    k = f.table('d-kill.tsv') or {}
    rolled = f.head('d-rolled.txt')
    if f.rc('d1-moved.rc') != '0' or f.rc('d_rebase.rc') != '0' or f.rc('d-snap.txt.rc') != '0':
        pre = ('cd_ready', 'ERROR', (f'node B\'s commit {f.rc("d1-moved.rc")}, the rebase {f.rc("d_rebase.rc")}, '
                                     f'the snapshot ref {f.rc("d-snap.txt.rc")}'))
    elif k.get('status') != '137' or k.get('how') != 'hook' or HOOK_LINE not in (f.text('serve-9.log') or ''):
        pre = ('cd_ready', 'ERROR', f'serve 9 was not killed by its hook at swap:1: {k}')
    elif f.rc('d-rolled.txt.rc') != '0' or rolled != d1 or f.head('d-killed-row.txt') in (None, d1):
        pre = ('cd_ready', 'ERROR', (f'head was not moved by the kill and rolled back to {d1}: after the kill '
                                     f'{f.head("d-killed-row.txt")}, after the rollback {rolled}'))
    else:
        pre = ('cd_ready', 'ok', f'serve 9 killed at swap:1, head rolled back to the approved {d1[:16]}')
    if pre[1] != 'ok':
        return [pre] + not_reached(('cd_head_moved', 'cd_head_kept'), 'cd_ready')
    lines = [pre]
    w = waited(f, 'd')
    if w is None:
        lines.append(('cd_head_moved', 'ERROR', 'no d-wait.tsv'))
    else:
        s, limit, st = w
        what = said(st, 'upload_checked', 'uploaded', 'upload_mismatches', 'upload_found_committed', 'upload_state')
        if s is None or st.get('uploaded') != '0':
            lines.append(('cd_head_moved', 'FAILED', f'no head_moved with nothing uploaded in {limit} s: {what}'))
        else:
            lines.append(('cd_head_moved', 'ok', f'{s} s on: {what}'))
    st, after = f.status('d-end-status.txt'), f.head('d-row-after.txt')
    if st is None or after is None:
        lines.append(('cd_head_kept', 'ERROR', 'no d-end-status.txt or d-row-after.txt'))
    elif after != d1 or st.get('uploaded') != '0':
        lines.append(('cd_head_kept', 'FAILED', f'head {after}, not the approved {d1}: {said(st, "uploaded")}'))
    else:
        lines.append(('cd_head_kept', 'ok', f'head still {d1[:16]}, {said(st, "uploaded", "upload_checked")}'))
    return lines


# --- D: a kill at each step, then a start, a re-run, another --onto. ---

def kill_premise(f, p):
    """The volume before the kill at P (node B's commit landed, the map not
    marked begun and blocks present, the image allocated) -> an ERROR line
    of dk_P_killed, or None where it holds. The map may still be marked
    rebased: the serve in the stop before the kill advances no base, so the
    mark the last point's re-run left stays (run 49088469044)."""
    key, lab = f'dk_{p}_killed', f'dk_{p}'
    moved = judge_moved(f, lab, key, f.head(f'{lab}-row.txt'))
    if moved[1] != 'ok':
        return moved
    hd, alloc = f.header(f'{lab}-pre'), f.table(f'alloc-{lab}-pre.tsv')
    if hd is None or alloc is None:
        return key, 'ERROR', f'no header-{lab}-pre.tsv or alloc-{lab}-pre.tsv'
    a = number(alloc.get('allocated'))
    if (hd.get('mark') not in ('none', 'rebased') or number(hd.get('present_blocks')) in (None, 0)
            or a is None or a < BEFORE_MIN):
        return key, 'ERROR', (f'the volume before the kill is not one with blocks present and its image allocated '
                              f'({said(hd, "version", "mark", "present_blocks", "slots_error")}, allocated '
                              f'{alloc.get("allocated")}): the kill at {p} is not reached')
    return None


def judge_killed(f, p):
    key, label = f'dk_{p}_killed', f'dk_{p}_kill'
    bad = kill_premise(f, p)
    if bad:
        return bad
    rc, err, out = f.rc(f'{label}.rc'), f.text(f'{label}.err'), f.text(f'{label}.out')
    pre0, pre, post = (f.sums(f'{label}-{k}') for k in ('pre0', 'pre', 'post'))
    if rc is None or err is None or out is None or None in (pre0, pre, post):
        return key, 'ERROR', f'no {label}.rc, .err, .out or the directory\'s reads: not reached'
    if pre0 != pre:
        return key, 'ERROR', f'the directory was not at rest before the kill at {p}: not reached'
    m = KILL_HOOK.search(err)
    said_ = cc.flat(err.strip().splitlines()[-1] if err.strip() else out.strip()[-200:])
    if m is None:
        return key, 'ERROR', f'the hook did not kill the rebase at {p} (exit {rc}): the point is not reached: {said_}'
    if m.group(1) != p or rc != '137':
        return key, 'FAILED', f'asked to die at {p}, the rebase said it was killed {m.group(1)}, exit {rc}: {said_}'
    return key, 'ok', f'killed at {p} ({SPEC_STEP[p]}), exit 137: {m.group(0)}'


def judge_kill_state(f, p, approved, killed):
    """What the kill at P left, against what the steps up to P write
    (inplace/rebase.rs): the record from R1 to R6, the header begun from
    R2 and rebased onto the approved head from R4's header, a new start
    token and no copies from R3, every slot empty from R4's slot pages,
    the image punched from R5 and of the volume's length throughout; no
    other file changed."""
    key, lab = f'dk_{p}_state', f'dk_{p}'
    if killed[1] != 'ok':
        return key, 'ERROR', f'not reached: {killed[0]} reads {killed[1]}'
    pre_hd, hd = f.header(f'{lab}-pre'), f.header(f'{lab}-kill')
    alloc, ar = f.table(f'alloc-{lab}-kill.tsv'), f.row(f'{lab}-approved-row.txt')
    s0, s1 = f.sums(f'{lab}_kill-pre'), f.sums(f'{lab}_kill-post')
    if hd is None or alloc is None or ar is None:
        return key, 'ERROR', f'no header-{lab}-kill.tsv, alloc-{lab}-kill.tsv or {lab}-approved-row.txt'
    if 'error' in hd or 'slots_error' in hd:
        return key, 'FAILED', f'the present map does not read after the kill: {hd.get("error") or hd["slots_error"]}'
    i = KILLS.index
    at = i(p)
    wrong = []
    mark = 'none' if at < i('begun') else 'begun' if at < i('map') else 'rebased'
    if mark == 'none':
        # R1 writes no map: the header as it was, a rebased mark included.
        kept = ('version', 'mark', 'base', 'pending', 'approved_head', 'approved_row', 'approved_commit',
                'approved_token')
        want = {k: pre_hd.get(k) for k in kept}
    else:
        want = {'version': '4', 'mark': mark, 'base': pre_hd.get('base') if at < i('map') else approved,
                'approved_head': approved, **approved_row_said(ar)}
    if at >= i('map'):
        want['pending'] = 'no'
    if at < i('slots'):
        want['present_blocks'] = pre_hd.get('present_blocks')
    else:
        want.update({'present_blocks': '0', 'slots_used': '0'})
    wrong += [f'{k} {hd.get(k, "missing")}, not {v}' for k, v in want.items() if hd.get(k) != v]
    if ('rebase.record' in s1) != (at < i('removed')):
        wrong.append('rebase.record ' + ('there' if 'rebase.record' in s1 else 'not there'))
    if 'rebase.record.new' in s1:
        wrong.append('rebase.record.new left')
    if at < i('token'):
        if s1.get('volume.start') != s0.get('volume.start'):
            wrong.append('a new start token before R3')
        if s1.get('copies.img') != s0.get('copies.img'):
            wrong.append('copies.img changed before R3')
    else:
        if 'volume.start' not in s1 or s1.get('volume.start') == s0.get('volume.start'):
            wrong.append('no new start token')
        if 'copies.img' in s1:
            wrong.append('copies.img left')
    if number(alloc.get('length')) != f.size:
        wrong.append(f'the image\'s length {alloc.get("length")}, not {f.size}')
    a = number(alloc.get('allocated'))
    if at < i('punch'):
        if s1.get('home.img') != s0.get('home.img') or a is None or a < BEFORE_MIN:
            wrong.append(f'the image changed before R5 (allocated {alloc.get("allocated")})')
    elif a is None or a > NEAR_ZERO:
        wrong.append(f'the image not punched: {alloc.get("allocated")} bytes allocated')
    may = {'rebase.record'} | ({'present.map'} if at >= i('begun') else set())
    may |= {'volume.start', 'copies.img'} if at >= i('token') else set()
    may |= {'home.img'} if at >= i('punch') else set()
    other = sorted(k for k in set(s0) | set(s1) if s0.get(k) != s1.get(k) and k not in may)
    if other:
        wrong.append(f'changed, which no step up to {p} writes: {" ".join(other)}')
    if wrong:
        return key, 'FAILED', f'after the kill at {p} ({SPEC_STEP[p]}): {"; ".join(wrong)}'
    return key, 'ok', (f'as {SPEC_STEP[p]} leaves it: {said(hd, "version", "mark", "present_blocks", "slots_used")}, '
                       f'record {"there" if "rebase.record" in s1 else "removed"}, allocated {a} of length {f.size}')


def judge_start(f, label, premise, table=None):
    """A start that must refuse with 13: judge_refusal's (of TABLE where
    given), and no device added."""
    line = judge_refusal(f, label, premise, table)
    if line[1] != 'ok':
        return line
    pre, post = f.text(f'{label}-dev-pre.txt'), f.text(f'{label}-dev-post.txt')
    if pre is None or post is None:
        return label, 'ERROR', f'no {label}-dev-pre.txt or {label}-dev-post.txt: the devices are not known'
    new = sorted(set(post.split()) - set(pre.split()))
    if new:
        return label, 'FAILED', f'exit 13, but a device was added: {" ".join(new)}'
    if 'volume.start' not in f.sums(f'{label}-post'):
        return label, 'ERROR', 'no volume.start in the directory: the start token cannot be told unwritten'
    return label, 'ok', f'{line[2]}; no device added, volume.start as it was'


def judge_rerun(f, p, approved, killed):
    key = label = f'dk_{p}_rerun'
    lab = f'dk_{p}'
    if killed[1] != 'ok':
        return key, 'ERROR', f'not reached: {killed[0]} reads {killed[1]}'
    rc, out, err = f.rc(f'{label}.rc'), f.text(f'{label}.out'), f.text(f'{label}.err')
    hd, alloc, files = f.header(f'{lab}-end'), f.table(f'alloc-{lab}-end.tsv'), f.text(f'files-{lab}-end.txt')
    ar = f.row(f'{lab}-approved-row.txt')
    k0 = f.sums(f'{lab}_kill-pre')
    pre0, pre, post = (f.sums(f'{label}-{k}') for k in ('pre0', 'pre', 'post'))
    if None in (rc, out, err, hd, alloc, files, ar, k0, pre0, pre, post):
        return key, 'ERROR', (f'no {label}.rc, .out, .err, header-{lab}-end.tsv, alloc-{lab}-end.tsv, '
                              f'files-{lab}-end.txt or the directory\'s reads around the kill and the re-run')
    if pre0 != pre:
        return key, 'ERROR', f'the directory was not at rest before the re-run after the kill at {p}: not reached'
    wrong = []
    if rc != '0':
        wrong.append(f'exit {rc}')
    if f'rebased onto {approved}' not in out:
        wrong.append(f'no `rebased onto {approved[:16]}...`')
    want = {'version': '4', 'mark': 'rebased', 'base': approved, 'approved_head': approved, 'pending': 'no',
            'present_blocks': '0', 'slots_used': '0', **approved_row_said(ar)}
    wrong += [f'{k} {hd.get(k, "missing")}, not {v}' for k, v in want.items() if hd.get(k) != v]
    a = number(alloc.get('allocated'))
    if a is None or a > NEAR_ZERO:
        wrong.append(f'{alloc.get("allocated")} bytes allocated, over {NEAR_ZERO}')
    if number(alloc.get('length')) != f.size:
        wrong.append(f'the image\'s length {alloc.get("length")}, not {f.size}')
    # R3 ends the held cuts' state: whether the kill came before it or not,
    # the volume after the re-run has a start token the one before the kill
    # was not.
    if 'volume.start' not in post:
        wrong.append('no start token')
    elif post['volume.start'] == k0.get('volume.start'):
        wrong.append('no new start token: volume.start as it was before the kill')
    left = sorted(set(files.split()) & {'rebase.record', 'rebase.record.new', 'copies.img'})
    if left:
        wrong.append(f'left: {" ".join(left)}')
    if wrong:
        return key, 'FAILED', f'the re-run after the kill at {p}: {"; ".join(wrong)}: {cc.flat(err)[-300:]}'
    return key, 'ok', (f'exit 0, {said(hd, "mark", "present_blocks")}, allocated {a} of length {f.size}, a new '
                       f'start token: {cc.flat(out)}')


def judge_kills(f):
    lines = []
    for p in KILLS:
        approved = f.head(f'dk_{p}-moved.txt')
        killed = judge_killed(f, p)
        lines += [killed, judge_kill_state(f, p, approved, killed)]
        if p != 'removed':
            lines.append(judge_start(f, f'dk_{p}_start', killed))
            if p == 'begun':
                aside = (f.text('dk_begun_header-aside.txt') or '').strip()
                pre = f.sums('dk_begun_header-pre')
                if aside != 'moved' or (pre is not None and 'rebase.record' in pre):
                    lines.append(('dk_begun_header', 'ERROR', f'the record was not set aside ({aside or "no word"}): '
                                                              'not reached'))
                else:
                    lines.append(judge_start(f, 'dk_begun_header', killed))
            lines.append(judge_refusal(f, f'dk_{p}_onto', killed))
            rerun = judge_rerun(f, p, approved, killed)
            lines += [rerun, judge_refusal(f, f'dk_{p}_again', rerun)]
        else:
            lines.append(judge_refusal(f, 'dk_removed_again', first_bad(killed, lines[-1])))
        if p == START_AFTER:
            rerun = next(x for x in lines if x[0] == f'dk_{p}_rerun')
            keys = ('dk_used_zero', 'dk_reads_head', 'ctl_dk_local', 'dk_first_whole')
            if rerun[1] != 'ok':
                lines += not_reached(keys, f'dk_{p}_rerun')
            else:
                lines += [judge_used_zero(f, 'dk', 'dk_used_zero'), judge_reads_head(f, 'dk', 'dk_reads_head'),
                          judge_local(f, 'dk', 'ctl_dk_local', f'dk_{p}-warm'),
                          judge_first_whole(f, 'dk', 'dk_first_whole')]
    return lines


# --- The end: the pool over a deleted device. ---

def first_bad(*lines):
    """The first premise line that is not ok (or INFO), else the first: a refusal's premises in one."""
    return next((x for x in lines if x[1] not in ('ok', 'INFO')), lines[0])


def judge_end(f, ag1):
    rc = f.rc('detach-10.rc')
    if rc == '6':
        detach = ('bz_detach', 'ok', 'detach 6: the device deleted and still held open by the pool')
    else:
        detach = ('bz_detach', 'ERROR', f'detach ended {rc}, not 6: the device is not held open by the pool')
    lines = [detach]
    parts, missing = [], []
    for fn in ('z-list.txt', 'z-status-P.txt', 'z-status-Pg.txt'):
        t = f.text(fn)
        if t is None:
            missing.append(fn)
        parts.append(f'{fn}: {cc.flat(t)[:600] if t is not None else "missing"}')
    lines.append(('bz_zpool', 'ERROR' if missing else 'INFO', '; '.join(parts)))
    lines.append(judge_refusal(f, 'b_deleted', detach))
    lines.append(judge_refusal(f, 'b_no_flag', detach))
    guid = judge_refusal(f, 'b_agent_guid', first_bad(detach, ag1))
    g = enrolled_guid(f)
    if guid[1] == 'ok' and g is None:
        guid = ('b_agent_guid', 'ERROR', 'the enrolled pool GUID is not known (ag1_enrolled): not reached')
    elif guid[1] == 'ok' and f'it has the enrolled pool GUID {g}' not in (f.text('b_agent_guid.err') or ''):
        guid = ('b_agent_guid', 'FAILED', f'the agent did not match pool {ALT_POOL} by the enrolled pool GUID {g}: '
                                          f'{cc.flat(f.text("b_agent_guid.err") or "")[-300:]}')
    lines.append(guid)
    state = (f.text('z-state.txt') or '').strip()
    if state == 'SUSPENDED':
        susp = ('bz_suspended', 'ok', 'the pool\'s kstat says SUSPENDED')
    else:
        susp = ('bz_suspended', 'ERROR', f'the pool\'s kstat says {state or "nothing"}, not SUSPENDED')
    lines.append(susp)
    lines.append(judge_refusal(f, 'b_agent_suspended', first_bad(susp, ag1)))
    err = f.text('b_agent_suspended.err') or ''
    how = ('a read failed or passed its limit' if 'could not be read' in err
           else 'the pools were read' if 'is imported' in err else 'neither said')
    lines.append(('bz_suspended_read', 'INFO', f'{how}: {cc.flat(err)[-300:]}'))
    return lines


# --- The course. ---

def judge_pins(f):
    lines = [judge_fs(f), judge_refusal(f, 'b_not_cache'), judge_rest(f), judge_enrolled(f), judge_under_way(f)]
    rest = lines[2]
    lines.append(judge_refusal(f, 'b_nostop_base', rest))
    # C's base at the stop: the commit of the row the guarded commit read
    # last (a-row.txt), not head at rest (serve 2's import may commit a cut
    # first), and not that file's head line: `nodeb row` reads head and the
    # row in two requests, and C may commit between them. The move held to
    # that row, so C's last committed cut, and its base, is the row's commit.
    base = guarded_base(f)
    moved_line = judge_moved(f, 'a', 'a_moved', base)
    lines.append(moved_line)
    moved = f.head('a-moved.txt') if moved_line[1] == 'ok' else None
    lines += judge_stop(f, moved, base)
    stop = next(x for x in lines if x[0] == 'a_stop')
    ag1 = lines[3]
    lines.append(judge_refusal(f, 'b_serving', stop))
    lines.append(judge_refusal(f, 'b_agent_held', first_bad(stop, ag1)))
    lines.append(judge_refusal(f, 'b_agent_under_way', next(x for x in lines if x[0] == 'ag2_under_way')))
    lines.append(judge_refusal(f, 'b_agent_imported', first_bad(stop, ag1)))
    lines.append(judge_refusal(f, 'b_waiting', stop))
    held = (f.text('b-lock-held.txt') or '').strip()
    lines.append(judge_refusal(f, 'b_lock', ('b_lock_taken', 'ok' if held == 'held' else 'ERROR')))
    lines.append(judge_refusal(f, 'b_onto', stop))
    lines.append(judge_dry_run(f, moved, base))
    unread = 'ok' if f.rc('b-unreadable-set.txt.rc') == '0' else 'ERROR'
    lines.append(judge_refusal(f, 'b_unreadable', ('b_unreadable_set', unread)))
    if ag1[1] == 'ok':
        lines += case_lines(f, 'a', moved, 'ext4', True)
    else:
        lines += not_reached(case_keys('a'), 'ag1_enrolled (the agent\'s discard runs in AG1)')
    rolled = judge_rolled(f, 'b-rolled.txt', 'cb_rolled', None)
    if rolled[1] == 'ok':
        lines += case_lines(f, 'b', f.head('b-rolled.txt'), 'xfs', False)
    else:
        lines += not_reached(case_keys('b'), 'cb_rolled')
    lines.append(rolled)
    lines += judge_c(f)
    lines += judge_e(f)
    lines += judge_kills(f)
    lines += judge_d(f)
    lines += judge_end(f, ag1)
    return lines


def judge_control(f, rep):
    t = f.text('plant.txt')
    if t is None:
        raise RigError('no plant.txt')
    offered = [ln.split(' ', 1)[1] for ln in t.splitlines() if ln.startswith('offered ')]
    missing = [ln.split(' ', 1)[1] for ln in t.splitlines() if ln.startswith('missing ')]
    if set(offered) | set(missing) != set(CONTROLS):
        raise RigError(f'plant.txt names {sorted(set(offered) | set(missing))}, not {sorted(CONTROLS)}')
    if offered:
        rep.put(CTL_KEY, 'ERROR', (f'offered: {" ".join(offered)}, and this course does not run a plant yet: '
                                   'the rig must run it against its pins'))
        return
    rep.put(CTL_KEY, 'WAITING', ('no skyzfsd or skyzfs-agent offers a plant for the rebase (missing: '
                                 f'{" ".join(missing)}); its faults are planted in this check\'s tests'))


def judge(name, rdir, size, rep):
    kind = COURSES[name]
    f = Facts(rdir, size)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/r: the course left nothing')
    k = (f.text('kind.txt') or '').strip()
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    if kind == 'planted':
        judge_control(f, rep)
        return
    lines = judge_pins(f)
    want = [k for k, _ in EXPECTED]
    got = [k for k, _, _ in lines]
    if sorted(got) != sorted(want):
        raise RigError(f'the check\'s lines are not EXPECTED\'s: {sorted(set(got) ^ set(want))}')
    order = {k: i for i, k in enumerate(want)}
    for line in sorted(lines, key=lambda x: order[x[0]]):
        rep.put(*line)
    for p, what in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        rep.put(f'course_{p}', 'FAILED', what)
    err = f.text('rig-error.txt')
    if err is not None:
        rep.put('rig_error', 'ERROR', err.strip())


def main():
    if len(sys.argv) == 4 and sys.argv[1] == '--header':
        return header_main(sys.argv[2], sys.argv[3])
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-rebase-record.sh: {name}')
        if not sys.argv[5].isdigit():
            raise RigError(f'DEV_BYTES is not a number: {sys.argv[5]!r}')
        judge(name, rdir, int(sys.argv[5]), rep)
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
