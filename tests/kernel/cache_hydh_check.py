#!/usr/bin/env python3
"""The cache rig's course chydh (M3.7, a cut held across the promotion;
docs/skyzfs-m3-notes.md, "The cuts across the promotion"; the module docs
of crates/skyzfs-local/src/inplace/hydrate.rs, "The cuts across it"): the
defect #392 fixed. A `cache` volume's first cut, taken with blocks absent
and held while hydration ends, must be committed as the volume was at its
instant, whatever is written to a filled block after it and wherever the
daemon dies.

Usage: cache_hydh_check.py NAME DIR LOG BASE DEV_BYTES
       cache_hydh_check.py --pick HOLES DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for chydh. What the
course recorded is in DIR/h (cache-hydh-record.sh says each file); the
course's head and the base's line are cache_hydm_check.py's, an upload's
lines cache_hydu_check.py's. A file the course should have left and did
not is ERROR; a status key a pin reads that is not there is WAITING.

`--pick` is the course's choice of chunk T: of the chunks that lie whole
in a hole of the image (HOLES, cache_hyd_check.py --holes), the nearest
to the middle that holds no label, printed; exit 1 where there is none.

The lines (R = ext4_h, B the block of chunk T written after the cuts):
- hooks, ext4_base, R_round, R_planted, R_vbase, course_PIN, rig_error:
  as cache_hydu_check.py's.

The premises, each ERROR where the case was not reached, so that the
course cannot pass without it:
- R_held: serve 1's cuts were taken with blocks absent and are held:
  its status at rest says cut_state begun (so its first cut counts the
  whole volume), cuts at least 1, cuts_held at least 1, uploaded 0,
  cuts_abandoned 0, and fewer blocks present than the volume has.
- R_absent: chunk T, with B in it, lies whole in a hole of the image
  after serve 1 stopped, and head has data in every block of it: T was
  absent at the instant of each cut held.
- R_hydrated: in serve 2 every block came to be local with the same cuts
  held: cache_hydrated is the volume's blocks, cuts as at R_held,
  cuts_held at least 1, uploaded 0, cuts_abandoned 0. This is cuts_held
  above 0 at the promotion, or where it waits.
- R_written: the write of B was taken after that, reads back from the
  device, and no cut was taken, let go or uploaded since (cuts and
  cuts_held as at R_hydrated, uploaded 0). A write refused or not read
  back is FAILED.

The pins:
- R_filled: the walk filled chunk T with head's bytes (the device read
  before the write). FAILED otherwise.
- R_waits: the promotion waits while the cut is held: serve 2 said so
  (WAITS_LINE), its status says running, and the volume file is still a
  `cache` volume's, with its present.map, then and after the kill.
  FAILED where the volume was promoted with the cut held; ERROR where
  neither came (the walk's end was not reached). Not needed for the pins
  below, which hold what was committed.
- R_u1_cut: serve 3 took the held cuts' state up (cut_state taken_up)
  and uploaded: idle with no cut held, uploaded at least 1, none
  abandoned, node B's head moved from the phase's. FAILED otherwise.
  ERROR where the count of cuts moved since R_written: a cut taken after
  the write holds it by right.
- R_u1_nodeb: node B's image of that head is the volume as the device
  read before B was written, chunk for chunk, with the labels said and
  not judged (cache_hydu_check.py's R_U_nodeb). FAILED otherwise; where
  node B's chunk T is the device's after the write, it says so: the later
  write is in the commit, the defect.
- R_commits: in every commit from the phase's head (not included) to
  node B's head, chunk T is head's of the phase: the first, which was
  the whole cut, and each held with it. FAILED otherwise.
  R_u1_nodeb and R_commits are ERROR where a premise is not ok, and INFO,
  `not judged`, where R_u1_cut FAILED.
- R_u1_import: that image imports read-only and holds the nudge.
- R_promoted, R_file: with the cuts committed serve 3 is promoted
  (cache_hydrate) and the volume file says `complete`, with no
  present.map and no volume.new. FAILED otherwise.
- R_kept: the device read whole after the promotion is the one read
  before the write with B's written bytes in it. FAILED otherwise.
- R_u2_cut, R_u2_nodeb, R_u2_import: the next upload, by the promoted
  volume, as cache_hydu_check.py's: the later write is in it.

EXPECTED is each line's verdict on a working daemon
(test_cache_hydh_check.py holds a working course to it). The control is
the course on a daemon from before #392 (the workflow's daemon_ref,
10ce64b3fd89d36bcc9161c9070abf07357e30fa): R_waits, R_u1_nodeb and
R_commits FAILED, the premises ok.

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import hashlib
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_hyd_check as hc  # noqa: E402
import cache_hydm_check as mc  # noqa: E402
import cache_hydu_check as uc  # noqa: E402
import cache_kevict_check as kc  # noqa: E402

RigError = cc.RigError
Missing = hc.Missing
number = hc.number
CHUNK = hc.CHUNK
BLOCK = hc.BLOCK
BLOCKS = hc.BLOCKS

COURSES = {'chydh': 'held'}
# --- The daemon's words (#392). Fix them here and in
# cache-hydh-record.sh together. ---
WAITS_LINE = 'the promotion to complete waits for held cut'
PREMISES = ('held', 'absent', 'hydrated', 'filled', 'written')
EXPECTED = {
    'ext4_base': 'ok',
    **{f'ext4_h_{p}': 'ok' for p in ('planted', 'vbase', 'held', 'absent', 'hydrated', 'filled', 'waits', 'written',
                                     'u1_cut', 'u1_nodeb', 'commits', 'u1_import', 'promoted', 'file', 'kept',
                                     'u2_cut', 'u2_nodeb', 'u2_import')},
}


def sha(b):
    return hashlib.sha256(b).hexdigest()


def spans(text, what):
    """A --holes file -> [(start, end)] of its holes."""
    out = []
    for ln in text.splitlines():
        p = ln.split('\t')
        if p[0] != 'hole':
            continue
        if len(p) != 3 or not p[1].isdigit() or not p[2].isdigit():
            raise RigError(f'{what}: {ln!r}')
        out.append((int(p[1]), int(p[2])))
    return out


def in_hole(holes, i):
    return any(a <= i * CHUNK and (i + 1) * CHUNK <= b for a, b in holes)


def pick(text, size, what='HOLES'):
    """The chunk nearest the middle that lies whole in a hole and holds no
    label, or None."""
    holes, n = spans(text, what), size // CHUNK
    free = [i for i in range(n) if in_hole(holes, i) and not kc.holds_a_label(i, size)]
    return min(free, key=lambda i: (abs(i - n // 2), i), default=None)


def chunk_t(f, label):
    t = number(f.need(f'{label}-chunk.txt'))
    if t is None:
        raise Missing(f'{label}-chunk.txt names no chunk')
    return t


def the_write(f, label):
    """LABEL-writes.tsv, one write -> (block, rc)."""
    rows = [ln.split('\t') for ln in f.need(f'{label}-writes.tsv').splitlines()]
    if len(rows) != 1 or len(rows[0]) != 3 or not rows[0][0].isdigit() or rows[0][1] != 'filled':
        raise RigError(f'{label}-writes.tsv: not one write of a filled block: {rows[:3]!r}')
    b = int(rows[0][0])
    if b // BLOCKS != chunk_t(f, label):
        raise RigError(f'{label}-writes.tsv: block {b} is not in chunk {chunk_t(f, label)}')
    return b, rows[0][2]


def heads_chunk(f, t):
    """Chunk T of the phase's head: the course's copy, held against node
    B's image as read."""
    fn = f'ext4-base-chunk-{t}.bin'
    data = mc.chunk_of(f, fn, rc=False)
    if f.read('ext4-base').chunks.get(t, (None,))[0] != sha(data):
        raise Missing(f'{fn} is not chunk {t} of node B\'s image as read')
    return data


def with_write(f, label):
    """Chunk T of the device as it must read after the write: head's with
    B's written bytes in it."""
    b, _ = the_write(f, label)
    base = heads_chunk(f, b // BLOCKS)
    at = b % BLOCKS * BLOCK
    new = mc.written(f, label, b)
    if base[at:at + BLOCK] == new:
        raise Missing(f'block {b} was written with the bytes it had: the write shows nothing')
    return base[:at] + new + base[at + BLOCK:]


def counts(f, fn):
    """The figures of FN's status that say which cuts are held."""
    st = f.status(fn)
    return {k: hc.nkey(st, k, fn) for k in ('cuts', 'cuts_held', 'cuts_abandoned', 'uploaded')}


def still_held(c):
    """What keeps the figures C from cuts held and none gone, or None."""
    wrong = []
    if c['cuts'] < 1 or c['cuts_held'] < 1:
        wrong.append('no cut held')
    if c['uploaded'] or c['cuts_abandoned']:
        wrong.append('a cut uploaded or abandoned')
    return ' and '.join(wrong) or None


def said_counts(c):
    return ', '.join(f'{k} {v}' for k, v in c.items())


# --- The premises. ---

def judge_held(f, label, size):
    fn = f'{label}-held.txt'
    c, st = counts(f, fn), f.status(fn)
    state = hc.key(st, 'cut_state', fn)
    present, blocks = hc.nkey(st, 'cache_present_blocks', fn), size // BLOCK
    said = f'{said_counts(c)}, cut_state {state}, {present} of {blocks} blocks present'
    wrong = [w for w in (still_held(c), None if state == 'begun' else 'the state was not begun by serve 1',
                         None if present < blocks else 'no block was absent') if w]
    if wrong:
        raise Missing(f'{"; ".join(wrong)}: no cut held that was taken with blocks absent, the case was not reached '
                      f'({said})')
    return 'ok', f'serve 1 at rest: {said} (upload_state {st.get("upload_state", "missing")})'


def judge_absent(f, label, base):
    t = chunk_t(f, label)
    fn = f'{label}-holes.tsv'
    if not in_hole(spans(f.need(fn), fn), t):
        raise Missing(f'chunk {t} does not lie whole in a hole of the image: it is not known to be absent at the cuts')
    if t not in base.chunks or base.chunks[t][1]:
        raise Missing(f'chunk {t} of head has blocks that read zeros: a hole there does not show it absent')
    heads_chunk(f, t)
    return 'ok', f'chunk {t}, of data in head, a hole of the image after the cuts were taken: absent at their instants'


def judge_hydrated(f, label, size):
    fn = f'{label}-hydrated.txt'
    c, st = counts(f, fn), f.status(fn)
    hyd, blocks = hc.nkey(st, 'cache_hydrated', fn), size // BLOCK
    at_rest = counts(f, f'{label}-held.txt')
    said = f'{hyd} of {blocks} blocks local, cache_hydrate {st.get("cache_hydrate", "missing")}, {said_counts(c)}'
    wrong = [w for w in (still_held(c), None if hyd == blocks else 'not every block came to be local',
                         None if c['cuts'] == at_rest['cuts'] else f'cuts was {at_rest["cuts"]} at serve 1\'s rest')
             if w]
    if wrong:
        raise Missing(f'{"; ".join(wrong)}: hydration did not end with the cuts of serve 1 held, the case was not '
                      f'reached ({said})')
    return 'ok', f'hydration ended with the cuts of serve 1 held: {said}'


def judge_filled(f, label, base, size):
    t = chunk_t(f, label)
    dev, why = hc.whole(f, f'{label}-u1-dev', size)
    if dev is None:
        return 'FAILED', f'the device before the write: {why}'
    if dev.chunks[t][0] != base.chunks[t][0]:
        return 'FAILED', f'chunk {t}, which the walk filled, is not head\'s before the write'
    return 'ok', f'chunk {t}, which the walk filled, is head\'s before the write'


def judge_written(f, label):
    b, rc = the_write(f, label)
    if rc != '0':
        return 'FAILED', f'the write of block {b} ended {rc}' + (' (not answered in 60 s)' if rc == '124' else '')
    got, why = mc.device_chunk(f, f'{label}-written-chunk.bin')
    if got is None:
        return 'FAILED', f'chunk {b // BLOCKS} after the write: {why}'
    if got != with_write(f, label):
        return 'FAILED', f'chunk {b // BLOCKS} after the write is not head\'s with block {b} as written'
    was, now = counts(f, f'{label}-hydrated.txt'), counts(f, f'{label}-written.txt')
    if now != was:
        raise Missing(f'the cuts moved between the end of hydration and the kill ({said_counts(was)}, then '
                      f'{said_counts(now)}): whether a held cut is older than the write is not known')
    return 'ok', (f'block {b} written after the cuts and read back; since then no cut taken or let go '
                  f'({said_counts(now)})')


# --- The pins. ---

def judge_waits(f, label):
    files = [(w, hc.vread(f, f'{label}-vfile-{w}.txt')) for w in ('hydrated', 'killed')]
    st = f.status(f'{label}-hydrated.txt')
    word = hc.key(st, 'cache_hydrate', f'{label}-hydrated.txt')
    held = st.get('cuts_held', 'missing')
    done = [w for w, v in files if v['policy'] == 'complete' or hc.PRESENT not in v['files']]
    if word == 'promoted' or done:
        where = f' (the volume file {" and ".join(done)})' if done else ''
        return 'FAILED', (f'promoted to complete with cuts_held {held}, a cut taken with blocks absent among them: '
                          f'cache_hydrate {word}{where}')
    odd = [f'{w}: {v["magic"]}, {v["policy"]}' for w, v in files if v['policy'] != 'cache']
    if odd:
        raise Missing(f'the volume file is not a cache volume\'s ({"; ".join(odd)})')
    if not f.log_has(f'{label}-s2.log', WAITS_LINE) or word != 'running':
        raise Missing(f'neither promoted nor said to wait for a held cut (cache_hydrate {word}; '
                      f'{f.need(f"{label}-decided.txt").strip()}): the walk\'s end was not reached')
    return 'ok', f'every block local, cuts_held {held}, and the promotion waits: the volume file still says cache'


def judge_u1_cut(f, label):
    fn = f'{label}-u1-drain.txt'
    c, d = counts(f, fn), f.status(fn)
    was = counts(f, f'{label}-written.txt')
    state = hc.key(f.status(f'{label}-s3-start.txt'), 'cut_state', f'{label}-s3-start.txt')
    before, head = hc.head_of(f, 'ext4'), cc.read_head(f.need(f'{label}-u1-row.txt'))
    said = (f'cut_state {state}, {said_counts(c)}, upload_state {d.get("upload_state", "missing")} after '
            f'{d.get("seconds", "?")} s, head {str(before)[:16]} to {str(head)[:16]}')
    wrong = []
    if state != 'taken_up':
        wrong.append('serve 3 did not take the held cuts\' state up')
    if d.get('upload_state') != 'idle' or c['cuts_held']:
        wrong.append('the uploader did not drain to idle with no cut held')
    if not c['uploaded']:
        wrong.append('no held cut was uploaded')
    if c['cuts_abandoned']:
        wrong.append('held cuts were abandoned')
    if head is None or head == before:
        wrong.append('node B\'s head did not move')
    if wrong:
        return 'FAILED', f'{"; ".join(wrong)}: {said}'
    if c['cuts'] != was['cuts']:
        raise Missing(f'a cut was taken after the write (cuts {was["cuts"]} before the kill, {c["cuts"]} at the '
                      f'drain): it holds the write by right ({said})')
    return 'ok', f'the cuts held at the kill are uploaded: {said}'


def rests(r):
    """A pin on what was committed: raised or returned where its case does
    not stand, else None."""
    bad = [p for p in PREMISES if r.verdict(p) != 'ok']
    if bad:
        raise Missing(f'{" ".join(f"{r.prefix}_{p}" for p in bad)} not ok: what the commit must hold is not known')
    v = r.verdict('u1_cut')
    if v == 'FAILED':
        return 'INFO', f'not judged: {r.prefix}_u1_cut FAILED'
    if v != 'ok':
        raise Missing(f'{r.prefix}_u1_cut not ok: which cut head holds is not known')
    return None


def judge_u1_nodeb(f, r, size):
    not_judged = rests(r)
    if not_judged:
        return not_judged
    label = r.label
    v, d = uc.judge_nodeb(f, label, 'u1', size, 'before the write')
    b, _ = the_write(f, label)
    if v == 'FAILED' and f.read(f'{label}-u1-nodeb').chunks[b // BLOCKS][0] == sha(with_write(f, label)):
        return v, (f'node B\'s head holds block {b} as written after the newest cut\'s instant: the later write was '
                   f'committed; {d}')
    return v, f'the volume before block {b} was written: {d}'


def judge_commits(f, r, base):
    not_judged = rests(r)
    if not_judged:
        return not_judged
    label = r.label
    log = cc.read_log(f.need(f'{label}-log.txt'))
    old, head = hc.head_of(f, 'ext4'), cc.read_head(f.need(f'{label}-u1-row.txt'))
    names = [c['commit'] for c in log]
    if old not in names or names[0] != head:
        raise Missing(f'node B\'s log ({len(names)} commits) does not go from its head to the phase\'s head')
    new = log[:names.index(old)]
    rows = [ln.split('\t') for ln in f.need(f'{label}-commits.tsv').splitlines()]
    if not new or rows != [[str(k + 1), c['commit']] for k, c in enumerate(new)]:
        raise Missing(f'{label}-commits.tsv is not the {len(new)} commits after the phase\'s head')
    b, _ = the_write(f, label)
    t, later, other = b // BLOCKS, [], []
    for k, c in enumerate(new, 1):
        got = sha(mc.chunk_of(f, f'{label}-commit-{k}.bin', rc=False))
        if got == base.chunks[t][0]:
            continue
        (later if got == sha(with_write(f, label)) else other).append(f'{c["commit"][:16]} (group {c["group"]})')
    if later or other:
        said = [f'{what}: {" ".join(x)}' for what, x in ((f'hold block {b} as written after their instant', later),
                                                         (f'chunk {t} is neither head\'s nor that', other)) if x]
        return 'FAILED', f'{len(later) + len(other)} of {len(new)} commits of held cuts: {"; ".join(said)}'
    groups = ' '.join(str(c['group']) for c in reversed(new))
    return 'ok', f'chunk {t} is as at the cuts\' instants in each of {len(new)} commits of held cuts (groups {groups})'


def judge_kept(f, label, size):
    b, _ = the_write(f, label)
    was, why = hc.whole(f, f'{label}-u1-dev', size)
    if was is None:
        raise Missing(f'the device before the write: {why}')
    want = hc.Expected({**was.chunks, b // BLOCKS: (sha(with_write(f, label)), 0)})
    now, why = hc.whole(f, f'{label}-read', size)
    if now is None:
        return 'FAILED', f'the device after the promotion: {why}'
    differ = hc.compare(want, now)[0]
    if differ:
        return 'FAILED', (f'{len(differ)} chunks of the device after the promotion are not what was there at the kill '
                          f'({" ".join(map(str, differ[:12]))}; block {b} was written in {b // BLOCKS})')
    return 'ok', f'the device after the promotion is what was there at the kill, block {b} as written'


def round_h(f, base, size):
    label = 'ext4-h'
    r = hc.Round(label)
    r.put('planted', lambda: hc.judge_planted(f, [f'{label}-s1.log', f'{label}-s2.log', f'{label}-s3.log'], None))
    r.put('vbase', lambda: hc.judge_vbase(f, label, 'ext4'))
    r.put('held', lambda: judge_held(f, label, size))
    r.put('absent', lambda: judge_absent(f, label, base))
    r.put('hydrated', lambda: judge_hydrated(f, label, size))
    r.put('filled', lambda: judge_filled(f, label, base, size))
    r.put('waits', lambda: judge_waits(f, label))
    r.put('written', lambda: judge_written(f, label))
    r.put('u1_cut', lambda: judge_u1_cut(f, label))
    r.put('u1_nodeb', lambda: judge_u1_nodeb(f, r, size))
    r.put('commits', lambda: judge_commits(f, r, base))
    r.put('u1_import', lambda: uc.judge_import(f, label, 'u1'))
    r.put('promoted', lambda: hc.judge_promoted(f, label, False))
    r.put('file', lambda: hc.judge_file(f, label))
    r.put('kept', lambda: judge_kept(f, label, size))
    r.put('u2_cut', lambda: uc.judge_cut(f, label, 'u2', cc.read_head(f.need(f'{label}-u1-row.txt'))))
    r.put('u2_nodeb', lambda: uc.judge_nodeb(f, label, 'u2', size))
    r.put('u2_import', lambda: uc.judge_import(f, label, 'u2'))
    return r


def judge(name, rdir, size, rep):
    f = hc.Facts(rdir)
    if not mc.course_head(f, COURSES[name], rep):
        return
    base = mc.phase_base(f, 'ext4', size, rep, {})
    if mc.round_ready(f, 'ext4-h', base, rep):
        mc.put_round(rep, round_h(f, base, size))
    mc.finish(f, rep)


def main(argv=None):
    argv = sys.argv if argv is None else argv
    if len(argv) == 4 and argv[1] == '--pick':
        with open(argv[2]) as fh:
            t = pick(fh.read(), int(argv[3]), argv[2])
        if t is None:
            return 1
        print(t)
        return 0
    return mc.main_of(COURSES, judge, __doc__, argv)


if __name__ == '__main__':
    sys.exit(main())
