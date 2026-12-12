#!/usr/bin/env python3
"""The cache rig's course cevict and its controls cevictne and cevictnw
(M3.8; docs/skyzfs-m3-notes.md, "M3.8: design note", item 1, points 2
to 4, item 6, step 4 as built in #248, and the rig plan, item 7):
eviction keeps a bounded `cache` volume within its bound while its
uploads commit, and every block reads back as written.

Usage: cache_evict_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for the three. What
the course recorded is in DIR/e (cache-evict-record.sh says each file).
The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. A file the
course should have left and did not is ERROR (the rig's), never a pass;
each pin reads its own field.

The share is the design note's: the bound less the copies' bound
(state::default_bound of the volume's size) and the state
(cache_used_state). Used is cache_used_image + cache_used_copies +
cache_used_state. The poll (poll.tsv) is a status every second from
serve 1's start to the end.

- start: status s0 says cache_volume 1, cache_bound the bound the volume
  was made with, cache_under_floor 0 (the bound is above the floor).
- workload: the writer wrote its bytes and ended 0 by itself, never held
  EVICT_STALL_S with nothing written (FAILED where it was, and the rig
  rescued it with a serve with no plant, or where it never ended).
- digests: every file the writer wrote reads back, after an export and
  an import, with the last digest it was written with; seed_digests: the
  seed's last snapshot's files as the seed wrote them (their blocks come
  through the base).
- scrub: `zpool scrub -w` ended 0 and repaired nothing with 0 errors
  (every block of the pool read); pool_clean and pool_clean_read: `zpool
  status -p` after the work's sync and after the scrub.
- used_bound: at every poll, used at or under the bound.
- overshoot_rest: cache_overshoot 0 at rest (end-status.txt and
  status-rest.txt).
- past_bound: cache_past_bound 0 at every poll and at rest: the fallback
  was never entered while the uploads commit.
- first_commit: before the writer, the volume's first commit cleared the
  since-cut regions a new state names (all of them) within EVICT_FIRST_S,
  MinIO up (work.tsv's first).
- since_cut: cache_since_cut at or under the share at every poll from the
  writer's start (work.tsv's start_ms; before it the new state names
  every region).
- held_by_bound: cache_writes_held_max above 0 (a write was held by the
  bound, and the workload line says it went on). ERROR where it is 0:
  the rig did not take the volume to its bound.
- hold_words: every poll's cache_hold is `none` or `bound`; `free_space`
  or `enospc` is FAILED (the file system has room: ERROR where a poll saw
  cache_fs_free under cache_reserve). hold_held: `none` exactly where
  cache_writes_held is 0.
- held_age: while writes are held, cache_held_oldest_ms is at most the
  time since the last poll that saw none held, plus AGE_SLACK_MS; 0
  where none is held.
- bound_brief: no poll shows cache_hold `bound` with cache_held_oldest_ms
  at HOLD_LIMIT_MS or more ("held only briefly, until a pass evicts").
  bound_seen (INFO): how often the poll saw the word, which a one-second
  poll catches only by chance.
- evicted, passes: cache_evicted above 0 and cache_passes at least 1 at
  rest. WAITING while no status of the course has the key (coding adds
  them); FAILED where the key is there and wrong.
- pass_90: once the image's used bytes reached 95 % of the share, a later
  poll saw them at or under 90 % (ERROR where they never reached 95 %:
  the rig did not take them there). pass_end_95: at rest, at or under 95
  % of the share.
- not_failed: no lost.txt, and every poll and status says serving.
- bound_terms (INFO): the bound, the least bound, the copies' term, the
  state at s0 and the share, the figures every other line rests on.
- figures (INFO): the most used, image, since-cut, overshoot, writes held.
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

The controls (cevictne: `serve --plant no-evict`, cevictnw: `--plant
no-wake`): the same pins are judged and each is written as INFO; the
line ctl_no_evict (ctl_no_wake) is CAUGHT where one of the pins EXPECTED
names for it is FAILED, FAILED where none is, ERROR where the rig did not
take the volume to its bound and nothing else caught it. WAITING where
the daemon's help offers no such plant (plant.txt `missing`).

WAITING: as cache_under_check.py's. A pin in the table reads WAITING only
while what it reads is not built (NOT_BUILT); built and wrong it is
FAILED; met it reads FAILED, so that the table is flipped on purpose
when coding builds it.

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_under_check as uc  # noqa: E402

RigError = cc.RigError

COURSES = {'cevict': 'plain', 'cevictne': 'no-evict', 'cevictnw': 'no-wake'}
# A control's line, by its kind.
CTL = {'no-evict': 'ctl_no_evict', 'no-wake': 'ctl_no_wake'}
# The pins a control must make FAILED, any one of them.
EXPECTED = {
    'no-evict': ('evicted', 'workload', 'course_workload', 'bound_brief', 'held_age', 'pass_90', 'pass_end_95',
                 'used_bound', 'overshoot_rest'),
    'no-wake': ('workload', 'course_workload', 'bound_brief', 'held_age'),
}
# The pins whose daemon has not landed: KEY -> what builds it.
WAITING = {
    'evicted': 'the status key cache_evicted (coding, M3.8)',
    'passes': 'the status key cache_passes (coding, M3.8)',
    'ctl_no_evict': 'serve --plant no-evict (coding, M3.8)',
    'ctl_no_wake': 'serve --plant no-wake (coding, M3.8)',
}
NOT_BUILT = uc.NOT_BUILT

# --- The course's figures (cache-evict-record.sh). ---
HOLD_LIMIT_MS = 10_000
AGE_SLACK_MS = 5_000
WORDS_OK = ('none', 'bound')
WORDS_SPACE = ('free_space', 'enospc')
COUNT = ('cache_used_image', 'cache_used_copies', 'cache_used_state')


class Waiting:
    """A report that reads the pins of WAITING as the table says (cache_under_check.py's, for this file)."""

    def __init__(self, rep, waiting=None):
        self.rep, self.waiting = rep, dict(WAITING if waiting is None else waiting)

    def put(self, key, verdict, detail):
        step = self.waiting.get(key)
        if verdict == NOT_BUILT:
            if step is not None:
                verdict, detail = 'WAITING', f'({step}, not built yet) {detail}'
            else:
                verdict = 'FAILED'
        elif step is not None and verdict == 'FAILED':
            detail = f'built, and wrong (WAITING holds it only while not built: {step}) {cc.flat(detail)}'
        elif step is not None and verdict == 'ok':
            verdict, detail = 'FAILED', (f'met, while WAITING marks it as {step}\'s: take it out of WAITING in '
                                         f'cache_evict_check.py ({cc.flat(detail)})')
        self.rep.put(key, verdict, detail)


class Lines:
    """The pins' lines as judged, before WAITING or a control reads them."""

    def __init__(self):
        self.lines = []

    def put(self, key, verdict, detail):
        self.lines.append((key, verdict, detail))

    def verdict(self, key):
        for k, v, _ in self.lines:
            if k == key:
                return v
        return None


def number(v):
    v = (v or '').strip()
    return int(v) if v.isdigit() else None


def pct(share, p):
    """p % of the share, as the daemon works it out (evict.rs)."""
    return share // 100 * p + share % 100 * p // 100


class Facts:
    """What the course left in DIR/e, each file read once; None where it is missing."""

    def __init__(self, rdir):
        self.rdir, self.cdir = rdir, os.path.join(rdir, 'e')
        self._st = {}

    def text(self, fn):
        return cc.text(self.cdir, fn, must=False)

    def num(self, fn):
        return number(self.text(fn))

    def status(self, label):
        if label not in self._st:
            fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
            t = self.text(fn)
            self._st[label] = None if t is None else cc.read_status(t)
        return self._st[label]

    def poll(self):
        """poll.tsv -> [{'ms': int, key: value}] of the reads that found a status (a state)."""
        t = self.text('poll.tsv')
        if t is None:
            return None
        lines = t.splitlines()
        if not lines or not lines[0].startswith('ms\t'):
            raise RigError('poll.tsv has no header of its columns')
        head = lines[0].split('\t')
        out = []
        for ln in lines[1:]:
            f = ln.split('\t')
            if len(f) != len(head) or not f[0].isdigit():
                continue
            row = {k: v for k, v in zip(head, f) if v != ''}
            row['ms'] = int(f[0])
            if 'state' in row:
                out.append(row)
        return out

    def work(self):
        t = self.text('work.tsv')
        if t is None:
            return None
        return dict(ln.split('\t', 1) for ln in t.splitlines() if '\t' in ln)


def counted(row):
    """A status's count -> (used, image, state, bound), or None where a field is missing or not a number."""
    vals = [number(row.get(k)) for k in COUNT + ('cache_bound',)]
    if None in vals:
        return None
    image, copies, state, bound = vals
    return image + copies + state, image, state, bound


def share_of(bound, state, size):
    return max(bound - uc.copies_bound(size) - state, 0)


# --- At the start. ---

def judge_start(f, bound):
    st = f.status('s0')
    if st is None:
        return 'start', 'ERROR', 'no status-s0.txt'
    want = {'cache_volume': '1', 'cache_bound': str(bound), 'cache_under_floor': '0'}
    wrong = [f'{k} {st.get(k, "missing")}, not {v}' for k, v in want.items() if st.get(k) != v]
    if wrong:
        return 'start', 'FAILED', '; '.join(wrong)
    return 'start', 'ok', f'a cache volume, bound {bound}, not under the floor'


# --- The work and the read-back. ---

def judge_workload(work):
    if work is None:
        return 'workload', 'ERROR', 'no work.tsv after serve 1 came ready'
    want, written = number(work.get('want')), number(work.get('written'))
    if want is None or written is None:
        return 'workload', 'ERROR', f'work.tsv: want {work.get("want")}, written {work.get("written")}'
    if work.get('ended') != 'yes':
        return 'workload', 'FAILED', (f'the writer had not ended at its limit, {written} of {want} bytes written '
                                      f'(held at {work.get("stall")} s, rescued {work.get("rescued")})')
    if work.get('stall', 'none') != 'none':
        return 'workload', 'FAILED', (f'the writer was held {work.get("stall")} s in, with nothing written for the '
                                      f'rig\'s limit, and went on only once serve 2 took the device over '
                                      f'(rescued {work.get("rescued")}): {written} of {want} bytes')
    if work.get('rc') != '0':
        return 'workload', 'FAILED', f'the writer ended {work.get("rc")} after {written} bytes'
    if written < want:
        return 'workload', 'ERROR', f'the writer ended 0 with {written} of {want} bytes written'
    return 'workload', 'ok', f'{written} bytes in {work.get("seconds", "?")} s, never held for the rig\'s limit'


def judge_writer_err(f):
    err = (f.text('writer.err') or '').strip()
    if err:
        return 'writer_err', 'FAILED', f'the writer\'s standard error: {err[:300]}'
    return 'writer_err', 'ok', 'nothing on the writer\'s standard error'


def judge_digests(f):
    files, t = f.text('files.tsv'), f.text('digests.tsv')
    if files is None or t is None:
        return 'digests', 'ERROR', 'no files.tsv or digests.tsv'
    want = {}
    for ln in files.splitlines():
        if not ln:
            continue
        r = ln.split('\t')
        if len(r) != 3 or not re.fullmatch(r'[0-9a-f]{64}', r[1]):
            return 'digests', 'ERROR', f'files.tsv: a line that is not NAME DIGEST K: {ln[:120]}'
        want[r[0]] = r[1]
    if not want:
        return 'digests', 'ERROR', 'the writer wrote no file'
    got, extra, bad = {}, [], []
    for ln in t.splitlines():
        if not ln:
            continue
        r = ln.split('\t')
        if len(r) != 3 or r[0] not in want or r[0] in got:
            extra.append(r[0])
            continue
        got[r[0]] = r[2]
        if r[1] != want[r[0]] or r[2] != want[r[0]]:
            bad.append(r[0])
    missing = [n for n in want if n not in got]
    if missing or extra or bad:
        return 'digests', 'FAILED', (f'of {len(want)} files: {len(missing)} not read back ({" ".join(missing[:8])}), '
                                     f'{len(extra)} rows not of the manifest or twice ({" ".join(extra[:8])}), '
                                     f'{len(bad)} differ from their last write ({" ".join(bad[:8])})')
    return 'digests', 'ok', f'{len(got)} files, each as last written'


def judge_seed(f):
    want_t, got_t = f.text('seed-want.sha256'), f.text('seed-read.sha256')
    if want_t is None or got_t is None:
        return 'seed_digests', 'ERROR', 'no seed-want.sha256 or seed-read.sha256'
    want = cc.read_sums(want_t)
    if not want:
        return 'seed_digests', 'ERROR', 'the seed\'s snapshot held no file'
    ok, said = cc.compare_sums(want, cc.read_sums(got_t))
    return 'seed_digests', 'ok' if ok else 'FAILED', said


SCRUB_OK = re.compile(r'scan:\s+scrub repaired 0B? in .* with 0 errors')


def judge_scrub(f):
    rc, st = (f.text('scrub.rc') or '').strip(), f.text('scrub-status.txt')
    if not rc or st is None:
        return 'scrub', 'ERROR', 'no scrub.rc or scrub-status.txt'
    if rc != '0':
        return 'scrub', 'FAILED', f'zpool scrub -w ended {rc}: {cc.flat(f.text("scrub.out") or "")[:200]}'
    m = re.search(r'scan:.*', st)
    if not SCRUB_OK.search(st):
        return 'scrub', 'FAILED', f'the scrub did not repair nothing with 0 errors: {m.group(0) if m else "no scan line"}'
    return 'scrub', 'ok', m.group(0).strip()


# --- The poll. ---

def judge_used_bound(rows, bound):
    seen, over = 0, []
    for r in rows:
        c = counted(r)
        if c is None:
            continue
        seen += 1
        if c[0] > c[3]:
            over.append((r['ms'], c[0], c[3]))
    if not seen:
        return 'used_bound', 'ERROR', 'no poll with the count\'s fields'
    if over:
        most = max(over, key=lambda x: x[1] - x[2])
        return 'used_bound', 'FAILED', (f'{len(over)} of {seen} polls with used over the bound; the most at '
                                        f'{most[0]}: used {most[1]}, bound {most[2]}, {most[1] - most[2]} over')
    most = max(counted(r)[0] for r in rows if counted(r))
    return 'used_bound', 'ok', f'{seen} polls, used at most {most} of {bound}'


def judge_overshoot_rest(f):
    said = []
    for label in ('end', 'rest'):
        st = f.status(label)
        if st is None:
            return 'overshoot_rest', 'ERROR', f'no status at rest ({label})'
        v = st.get('cache_overshoot')
        if v != '0':
            return 'overshoot_rest', 'FAILED', f'{label}: cache_overshoot {v if v is not None else "missing"}, not 0'
        said.append(f'{label} 0')
    return 'overshoot_rest', 'ok', ', '.join(said)


def judge_past_bound(rows, f, at_rest=True):
    """past_bound over the poll, and at rest unless the course ended early (AT_REST false)."""
    bad = [(r['ms'], r.get('cache_past_bound', 'missing')) for r in rows if r.get('cache_past_bound') != '0']
    for label in ('end', 'rest') if at_rest else ():
        st = f.status(label)
        if st is None:
            return 'past_bound', 'ERROR', f'no status at rest ({label})'
        if st.get('cache_past_bound') != '0':
            bad.append((label, st.get('cache_past_bound', 'missing')))
    if not rows:
        return 'past_bound', 'ERROR', 'no poll'
    if bad:
        return 'past_bound', 'FAILED', (f'cache_past_bound not 0 in {len(bad)} reads: '
                                        + ' '.join(f'{w}:{v}' for w, v in bad[:6]))
    return 'past_bound', 'ok', f'0 in {len(rows)} polls' + (' and at rest' if at_rest else '')


def judge_first_commit(work):
    if work is None or 'first' not in work:
        return 'first_commit', 'ERROR', 'work.tsv does not say when the first commit cleared the since-cut regions'
    if work['first'] == 'none':
        return 'first_commit', 'FAILED', ('cache_since_cut was not within the share before the writer: no first '
                                          'commit with MinIO up')
    return 'first_commit', 'ok', f'within the share {work["first"]} s after serve 1 came ready'


def judge_since_cut(rows, size, start_ms=None):
    """since_cut at every poll from START_MS (the writer's start; None: every poll)."""
    seen, over = 0, []
    for r in rows:
        if start_ms is not None and r['ms'] < start_ms:
            continue
        c, s = counted(r), number(r.get('cache_since_cut'))
        if c is None or s is None:
            continue
        seen += 1
        share = share_of(c[3], c[2], size)
        if s > share:
            over.append((r['ms'], s, share))
    if not seen:
        return 'since_cut', 'FAILED', 'no poll has cache_since_cut with the count (a cache volume\'s, since step 2)'
    if over:
        return 'since_cut', 'FAILED', (f'{len(over)} of {seen} polls with cache_since_cut over the share: '
                                       + ' '.join(f'{ms}:{s}>{sh}' for ms, s, sh in over[:4]))
    most = max(number(r.get('cache_since_cut')) for r in rows if number(r.get('cache_since_cut')) is not None)
    return 'since_cut', 'ok', f'{seen} polls, at most {most}'


def most_held(rows, f):
    vals = [number(r.get('cache_writes_held_max')) for r in rows]
    for label in ('end', 'rest'):
        st = f.status(label)
        if st is not None:
            vals.append(number(st.get('cache_writes_held_max')))
    vals = [v for v in vals if v is not None]
    return max(vals) if vals else None


def judge_held_by_bound(rows, f):
    m = most_held(rows, f)
    if m is None:
        return 'held_by_bound', 'ERROR', 'no read of cache_writes_held_max'
    if m == 0:
        return 'held_by_bound', 'ERROR', ('cache_writes_held_max 0: no write was held by the bound, the rig did not '
                                          'take the volume to its bound')
    return 'held_by_bound', 'ok', f'cache_writes_held_max {m}'


def fs_short(rows):
    for r in rows:
        free, res = number(r.get('cache_fs_free')), number(r.get('cache_reserve'))
        if free is not None and res is not None and free < res:
            return r['ms'], free, res
    return None


def judge_hold_words(rows):
    words = [(r['ms'], r.get('cache_hold')) for r in rows]
    if not rows:
        return 'hold_words', 'ERROR', 'no poll'
    other = [(ms, w) for ms, w in words if w not in WORDS_OK]
    if not other:
        return 'hold_words', 'ok', f'{len(rows)} polls: ' + ', '.join(f'{w} {sum(1 for _, x in words if x == w)}'
                                                                     for w in WORDS_OK)
    space = [(ms, w) for ms, w in other if w in WORDS_SPACE]
    short = fs_short(rows)
    if space and len(space) == len(other) and short:
        return 'hold_words', 'ERROR', (f'cache_hold {space[0][1]} at {space[0][0]}, with the file system short '
                                       f'(cache_fs_free {short[1]} under cache_reserve {short[2]} at {short[0]}): '
                                       'the rig\'s, its file system had no room')
    return 'hold_words', 'FAILED', (f'{len(other)} polls with cache_hold not none or bound, the file system having '
                                    'room: ' + ' '.join(f'{ms}:{w or "missing"}' for ms, w in other[:6]))


def judge_hold_held(rows):
    bad = []
    for r in rows:
        w, n = r.get('cache_hold'), number(r.get('cache_writes_held'))
        if n is None or (w == 'none') != (n == 0):
            bad.append(f'{r["ms"]}:{w}/{r.get("cache_writes_held", "missing")}')
    if not rows:
        return 'hold_held', 'ERROR', 'no poll'
    if bad:
        return 'hold_held', 'FAILED', f'cache_hold none and cache_writes_held 0 not together: {" ".join(bad[:6])}'
    return 'hold_held', 'ok', f'{len(rows)} polls'


def judge_held_age(rows):
    if not rows:
        return 'held_age', 'ERROR', 'no poll'
    bad, free_at, most = [], rows[0]['ms'], 0
    for r in rows:
        n, age = number(r.get('cache_writes_held')), number(r.get('cache_held_oldest_ms'))
        if n is None or age is None:
            bad.append(f'{r["ms"]}: writes held {r.get("cache_writes_held")}, age {r.get("cache_held_oldest_ms")}')
            continue
        if n == 0:
            if age != 0:
                bad.append(f'{r["ms"]}: none held, cache_held_oldest_ms {age}')
            free_at = r['ms']
            continue
        most = max(most, age)
        if age > r['ms'] - free_at + AGE_SLACK_MS:
            bad.append(f'{r["ms"]}: cache_held_oldest_ms {age}, held at most {r["ms"] - free_at} ms by the poll')
    if bad:
        return 'held_age', 'FAILED', '; '.join(bad[:4])
    return 'held_age', 'ok', f'the oldest held write\'s age at most {most} ms, within {AGE_SLACK_MS} ms of the poll\'s'


def judge_bound_brief(rows):
    bound = [(r['ms'], number(r.get('cache_held_oldest_ms'))) for r in rows if r.get('cache_hold') == 'bound']
    long = [(ms, a) for ms, a in bound if a is None or a >= HOLD_LIMIT_MS]
    most = max((a for _, a in bound if a is not None), default=0)
    seen = ('bound_seen', 'INFO', f'cache_hold bound in {len(bound)} of {len(rows)} polls, the oldest held write at '
                                  f'most {most} ms (the limit {HOLD_LIMIT_MS} ms)')
    if long:
        return [('bound_brief', 'FAILED', f'cache_hold bound with the oldest held write {long[0][1]} ms old at '
                                          f'{long[0][0]}, past {HOLD_LIMIT_MS} ms ({len(long)} polls)'), seen]
    return [('bound_brief', 'ok', f'no hold of the bound {HOLD_LIMIT_MS} ms old in {len(rows)} polls'), seen]


def last_with(rows, f, key):
    """The last read of KEY: at rest, else the poll's last; None where no read has it."""
    for label in ('rest', 'end'):
        st = f.status(label)
        if st is not None and key in st:
            return label, st[key]
    for r in reversed(rows):
        if key in r:
            return f'poll {r["ms"]}', r[key]
    return None


def judge_counter(key, field, least, rows, f):
    got = last_with(rows, f, field)
    if got is None:
        return key, NOT_BUILT, f'no status of the course has {field}'
    v = number(got[1])
    if v is None or v < least:
        return key, 'FAILED', f'{got[0]}: {field} {got[1]}, not {least} or more'
    return key, 'ok', f'{got[0]}: {field} {v}'


def judge_pass_90(rows, size):
    reached, low = None, None
    for r in rows:
        c = counted(r)
        if c is None:
            continue
        share = share_of(c[3], c[2], size)
        if reached is None and c[1] >= pct(share, 95):
            reached = (r['ms'], c[1], share)
        elif reached is not None and c[1] <= pct(share, 90):
            low = (r['ms'], c[1], share)
            break
    if reached is None:
        most = max(((counted(r)[1], share_of(counted(r)[3], counted(r)[2], size)) for r in rows if counted(r)),
                   default=None)
        return 'pass_90', 'ERROR', ('the image\'s used bytes never reached 95 % of the share: the rig did not take '
                                    f'them there (most {most[0]} of a share of {most[1]})' if most else
                                    'no poll with the count')
    if low is None:
        return 'pass_90', 'FAILED', (f'the image reached {reached[1]} ({reached[1] * 100 // max(reached[2], 1)} % '
                                     f'of the share {reached[2]}) at {reached[0]} and no later poll saw it at or under '
                                     '90 %')
    return 'pass_90', 'ok', (f'95 % at {reached[0]} ({reached[1]} of {reached[2]}), {low[1]} '
                             f'({low[1] * 100 // max(low[2], 1)} %) at {low[0]}')


def judge_pass_end_95(f, size):
    st = f.status('rest')
    if st is None:
        return 'pass_end_95', 'ERROR', 'no status-rest.txt'
    c = counted(st)
    if c is None:
        return 'pass_end_95', 'FAILED', 'status-rest.txt lacks the count\'s fields'
    share = share_of(c[3], c[2], size)
    if c[1] > pct(share, 95):
        return 'pass_end_95', 'FAILED', f'at rest the image\'s used bytes {c[1]}, over 95 % of the share {share}'
    return 'pass_end_95', 'ok', f'at rest {c[1]} of a share of {share} ({c[1] * 100 // max(share, 1)} %)'


def judge_not_failed(rows, f):
    lost = f.text('lost.txt')
    if lost is not None:
        return 'not_failed', 'FAILED', cc.flat(lost)
    bad = [f'poll {r["ms"]}: {r["state"]}' for r in rows if r['state'] != 'serving']
    for label in ('s0', 'work', 'rest'):
        st = f.status(label)
        if st is not None and st.get('state') != 'serving':
            bad.append(f'{label}: {st.get("state", "no state")}')
    if bad:
        return 'not_failed', 'FAILED', '; '.join(bad[:6])
    return 'not_failed', 'ok', f'serving in {len(rows)} polls and the statuses'


def bound_terms(f, bound, least, size):
    st = f.status('s0') or {}
    state = number(st.get('cache_used_state'))
    said = (f'bound {bound} (the least {least} + {bound - least}), the copies\' term {uc.copies_bound(size)}, '
            f'the state at s0 {state if state is not None else "missing"}')
    if state is not None:
        said += f', the share {share_of(bound, state, size)}'
    return 'bound_terms', 'INFO', said


def figures(rows, size):
    c = [(counted(r), r) for r in rows if counted(r)]
    if not c:
        return 'figures', 'INFO', 'no poll with the count'
    share = min(share_of(x[3], x[2], size) for x, _ in c)
    said = {
        'share': share,
        'used_max': max(x[0] for x, _ in c),
        'used_min': min(x[0] for x, _ in c),
        'image_max': max(x[1] for x, _ in c),
        'held_oldest_ms_max': max((number(r.get('cache_held_oldest_ms')) or 0) for _, r in c),
        'since_cut_max': max((number(r.get('cache_since_cut')) or 0) for _, r in c),
        'overshoot_max': max((number(r.get('cache_overshoot_max')) or 0) for _, r in c),
        'writes_held_max': max((number(r.get('cache_writes_held_max')) or 0) for _, r in c),
        'evictable_max': max((number(r.get('cache_evictable')) or 0) for _, r in c),
        'upload_eviction': '/'.join(sorted({r.get('upload_eviction', '-') for _, r in c})),
    }
    return 'figures', 'INFO', ', '.join(f'{k} {v}' for k, v in said.items())


def judge_pins(f, rep):
    """Every pin of the course into REP (a Lines)."""
    for pin, why in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        rep.put(f'course_{pin}', 'FAILED', why)
    size = f.num('size.txt')
    if size is None:
        raise RigError('size.txt holds no number')
    bound, least = f.num('bound.txt'), f.num('least.txt')
    if bound is None or least is None:
        raise RigError('no bound.txt or least.txt: the course made no volume')
    if bound <= least:
        raise RigError(f'the bound {bound} is not above the least {least}')
    rep.put(*judge_start(f, bound))
    rep.put(*bound_terms(f, bound, least, size))
    rows = f.poll()
    if rows is None:
        raise RigError('no poll.tsv')
    work = f.work()
    rep.put(*judge_workload(work))
    rep.put(*judge_not_failed(rows, f))
    rep.put(*judge_used_bound(rows, bound))
    rep.put(*judge_past_bound(rows, f, f.text('lost.txt') is None))
    rep.put(*judge_first_commit(work))
    rep.put(*judge_since_cut(rows, size, number((work or {}).get('start_ms'))))
    rep.put(*judge_held_by_bound(rows, f))
    rep.put(*judge_hold_words(rows))
    rep.put(*judge_hold_held(rows))
    rep.put(*judge_held_age(rows))
    for line in judge_bound_brief(rows):
        rep.put(*line)
    rep.put(*judge_pass_90(rows, size))
    rep.put(*figures(rows, size))
    if f.text('lost.txt') is not None:
        rep.put(*judge_counter('evicted', 'cache_evicted', 1, rows, f))
        rep.put(*judge_counter('passes', 'cache_passes', 1, rows, f))
        return
    rep.put(*judge_writer_err(f))
    rep.put(*rename(uc.judge_pool(f.text('pool-status.txt')), 'pool_clean'))
    rep.put(*judge_digests(f))
    rep.put(*judge_seed(f))
    rep.put(*judge_scrub(f))
    rep.put(*rename(uc.judge_pool(f.text('scrub-status.txt')), 'pool_clean_read'))
    rep.put(*judge_overshoot_rest(f))
    rep.put(*judge_pass_end_95(f, size))
    rep.put(*judge_counter('evicted', 'cache_evicted', 1, rows, f))
    rep.put(*judge_counter('passes', 'cache_passes', 1, rows, f))


def rename(line, key):
    return (key,) + tuple(line[1:])


def judge_control(kind, lines):
    """The control's line from the pins judged under the plant."""
    key = CTL[kind]
    caught = [k for k, v, _ in lines.lines if v == 'FAILED' and k in EXPECTED[kind]]
    if caught:
        return key, 'ok', f'--plant {kind} caught by {" ".join(caught)}'
    if lines.verdict('held_by_bound') == 'ERROR':
        return key, 'ERROR', (f'--plant {kind} caught by none of {" ".join(EXPECTED[kind])}, and no write was held '
                              'by the bound: the rig did not take the volume to it')
    return key, 'FAILED', f'--plant {kind} caught by none of {" ".join(EXPECTED[kind])}: the course does not see it'


def judge(name, rdir, rep, waiting=None):
    kind = COURSES[name]
    f = Facts(rdir)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/e: the course left nothing')
    k = (f.text('kind.txt') or '').strip()
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    out = Waiting(rep, waiting)
    plant = (f.text('plant.txt') or '').strip()
    if kind == 'plain':
        if plant != 'none':
            raise RigError(f'plant.txt says {plant!r} for the course with no plant')
        lines = Lines()
        judge_pins(f, lines)
        for line in lines.lines:
            out.put(*line)
        return
    if plant == f'missing {kind}':
        out.put(CTL[kind], NOT_BUILT, f'this skyzfsd\'s help offers no --plant {kind}')
        return
    if plant != kind:
        raise RigError(f'plant.txt says {plant!r}, not {kind}')
    lines = Lines()
    judge_pins(f, lines)
    for key, verdict, detail in lines.lines:
        rep.put(key, 'INFO', f'(under --plant {kind}) {verdict}: {cc.flat(detail)}')
    out.put(*judge_control(kind, lines))


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-evict-record.sh: {name}')
        judge(name, rdir, rep)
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
