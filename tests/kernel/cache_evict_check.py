#!/usr/bin/env python3
"""The cache rig's course cevict and its control cevictne (M3.8; docs/skyzfs-m3-notes.md, "M3.8: design note", item 1, points 2
to 4, item 6, step 4 as built in #248, and the rig plan, item 7):
eviction keeps a bounded `cache` volume within its bound while its
uploads commit, and every block reads back as written.

Usage: cache_evict_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for the two. What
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
  rescued it with a serve with no plant, or where it never ended). Its
  exit 3 or 4 (a write or `zpool sync` failed) is FAILED; its exit 5 (the
  rig's own temporary file could not be made) is ERROR, never a verdict
  and never a control's catch.
- digests: every file the writer wrote reads back, after an export and
  an import, with the last digest it was written with; seed_digests: the
  seed's last snapshot's files as the seed wrote them (their blocks come
  through the base).
- scrub: `zpool scrub -w` ended 0 and repaired nothing with 0 errors
  (every block of the pool read); pool_clean and pool_clean_read: `zpool
  status -p` after the work's sync and after the scrub.
- used_bound: at every poll, used at or under the bound the volume was
  made with (bound.txt), and the poll's cache_bound that bound: a daemon
  that reports a larger bound does not relax this pin. Every share below
  is worked out from bound.txt too, never from a poll's cache_bound.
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
- hold_words: every poll's cache_hold is `none` or `bound`; `free_space`
  or `enospc` is FAILED (the file system has room: ERROR where a poll saw
  cache_fs_free under cache_reserve). hold_held: `none` exactly where
  cache_writes_held is 0.

Not here (the lead's ruling on #250): a write held by the bound
(held_by_bound), the oldest held write's age and the hold of the bound's
length, and the plant no-wake belong to the later course chold, with
the uplink gone (`--hold-cuts`, no release). The share is the bound less
the state and the copies' term; with the uploads committing the copies
stay drained, so used stays under the share plus the copies' term and
the bound cannot hold a write: those pins would pass with nothing to
judge here. They are moved, not weakened.

- evicted, passes: cache_evicted above 0 and cache_passes at least 1 at
  rest. WAITING while no status of the course (s0, work, end, rest or a
  poll) has the key (a daemon from before status v25, #254); FAILED
  where the key is there and wrong.
- pass_90 (the lead's ruling on #250): a fall of the image's used bytes
  from above 90 % of the share to at or under 90 %, over a window in
  which cache_passes rose and at whose end cache_evicted is above 0. The
  window runs from the last poll at or under 90 % before the rise (the
  rise's first poll where there is none) to the poll of the fall. ERROR
  where the image was never above 90 % (the rig did not take it there);
  FAILED where it was and no fall had both counters. WAITING while the
  counters are in no status of the course, poll or s0, work, end and
  rest (a daemon from before status v25, #254); ERROR where a status has
  them and the poll does not (the recorder's). The ERROR comes first: a run that never took the image above
  90 % reads ERROR whether or not the counters are there. A one-second
  poll does not see 95 %: the passes keep the image under it between
  polls. pass_end_95: at rest, at or under 95 % of the share, and
  cache_bound at rest the bound.
- fell_90 (INFO): the first fall of the image's used bytes from above
  90 % of the share to at or under it in the poll, with no counter read:
  that eviction took place, before status v25 says how.
- not_failed: no lost.txt, and every poll and status says serving.
- bound_terms (INFO): the bound, the least bound, the copies' term, the
  state at s0 and the share, the figures every other line rests on.
- figures (INFO): the least and most used, the most image, since-cut,
  overshoot, writes held and the oldest held write's age.
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

The control (cevictne: `serve --plant no-evict`): the same pins are
judged and each is written as INFO, but an ERROR stays ERROR (the
rig's, under a plant as without); the line ctl_no_evict is ERROR where
any pin is ERROR, whatever else FAILED (the rig failed, and the plant may
never have been exercised: a writer that wrote nothing evicts nothing),
else CAUGHT where one of the pins EXPECTED names for it is FAILED, and
FAILED where none is. A FAILED pin outside EXPECTED does not catch it. WAITING where the daemon's help offers no such plant
(plant.txt `missing`).

- takeover_lifts (cevictne only, a verdict and not INFO: serve 2 serves
  with no plant of the store's; since #267 with `--plant no-start-check`
  where the daemon offers it, so that its restart at the bound with no
  cut keeps eviction not allowed, the detail says which from
  start-plant.txt): serve 2, which takes the device over at the bound
  (work.tsv's rescued yes) with eviction not allowed until its uploader's
  first check, lifts the hold, as #257 (M3.8 step 5) has it: with no
  check to come its writes go past the bound into the reserve (NoCheck),
  so its cache_past_bound, counted from its own start, is above 0 in a
  read of serve 2 (a poll from work.tsv's rescue_ms on, when serve 2 came
  ready, or the statuses work, end and rest), and its last read (rest,
  else end, else the last such poll) has cache_writes_held 0, and the
  writer ended (no lost.txt). FAILED where the hold stays: a write held at
  the last read, cache_past_bound 0 in every read, or the writer not
  ended; the detail gives serve 2's poll lines (the time from rescue_ms,
  hold, held, past_bound, upload_eviction, upload_state). Before #257 a
  restart at the bound left upload_eviction not_told and 2 writes held
  for over 1000 s. WAITING only while no read of serve 2 has
  cache_past_bound or cache_writes_held. ERROR where there was no
  take-over (the writer never held, so the plant never took the volume
  to the bound), no rescue_ms, no read of serve 2, or serve 1's last
  poll before rescue_ms not showing cache_hold bound with
  cache_writes_held above 0 (the writer stalled for another reason:
  serve 2 did not start at the bound): nothing to judge.
  Not among the lines ctl_no_evict reads.

WAITING (#254 built what the table names): a pin in the table reads
WAITING only while what it reads is missing (NOT_BUILT: a status with no
such key, a help with no such plant, as from a daemon_ref from before
#254); built and wrong it is FAILED; met it is ok.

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

COURSES = {'cevict': 'plain', 'cevictne': 'no-evict'}
# A control's line, by its kind.
CTL = {'no-evict': 'ctl_no_evict'}
# The pins a control must make FAILED, any one of them.
EXPECTED = {
    'no-evict': ('evicted', 'workload', 'course_workload', 'pass_90', 'pass_end_95', 'used_bound', 'overshoot_rest'),
}
# The pins that read what a daemon from before #254 does not have: KEY -> what has it. Such a pin is WAITING
# only while that is missing (a daemon_ref from before #254); met it is ok, built and wrong FAILED.
WAITING = {
    'evicted': 'the status key cache_evicted (status v25, #254)',
    'passes': 'the status key cache_passes (status v25, #254)',
    'pass_90': 'the status keys cache_passes and cache_evicted (status v25, #254)',
    'ctl_no_evict': 'serve --plant no-evict (#254, a test-hooks build)',
    'takeover_lifts': 'the status keys cache_past_bound and cache_writes_held (M3.8 steps 3 and 4)',
}
# The keys takeover_lifts reads, and the columns of serve 2's poll lines it gives.
TAKEOVER_KEYS = ('cache_past_bound', 'cache_writes_held')
TAKEOVER_SAID = ('cache_hold', 'cache_writes_held', 'cache_past_bound', 'upload_eviction', 'upload_state')
NOT_BUILT = uc.NOT_BUILT

WORDS_OK = ('none', 'bound')
WORDS_SPACE = ('free_space', 'enospc')
COUNT = ('cache_used_image', 'cache_used_copies', 'cache_used_state')


class Waiting:
    """A report that reads the pins of WAITING as the table says: WAITING where what the pin reads is missing
    (NOT_BUILT), FAILED where it is there and wrong, ok where it is met. A pin outside the table that is
    NOT_BUILT is FAILED."""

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
        self.rep.put(key, verdict, detail)


class Lines:
    """The pins' lines as judged, before WAITING or a control reads them."""

    def __init__(self):
        self.lines = []

    def put(self, key, verdict, detail):
        self.lines.append((key, verdict, detail))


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


def share_at(bound, c, size):
    """The share at a status counted as C, from BOUND (bound.txt), never from the status's own cache_bound."""
    return share_of(bound, c[2], size)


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
    if work.get('rc') == '5':
        return 'workload', 'ERROR', (f'the writer ended 5 after {written} bytes: the rig\'s temporary file could not '
                                     'be made (head of /dev/urandom), the rig\'s, not the daemon\'s')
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
    """Used at or under BOUND (bound.txt) at every poll, and every poll's cache_bound BOUND."""
    seen, over, other = 0, [], []
    for r in rows:
        c = counted(r)
        if c is None:
            continue
        seen += 1
        if c[3] != bound:
            other.append((r['ms'], c[3]))
        if c[0] > bound:
            over.append((r['ms'], c[0]))
    if not seen:
        return 'used_bound', 'ERROR', 'no poll with the count\'s fields'
    said = []
    if over:
        most = max(over, key=lambda x: x[1])
        said.append(f'{len(over)} of {seen} polls with used over the bound {bound} the volume was made with; the '
                    f'most at {most[0]}: used {most[1]}, {most[1] - bound} over')
    if other:
        said.append(f'{len(other)} of {seen} polls with cache_bound not {bound}: '
                    + ' '.join(f'{ms}:{b}' for ms, b in other[:4]))
    if said:
        return 'used_bound', 'FAILED', '; '.join(said)
    most = max(counted(r)[0] for r in rows if counted(r))
    return 'used_bound', 'ok', f'{seen} polls, used at most {most} of {bound}, cache_bound {bound} in each'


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


def judge_since_cut(rows, bound, size, start_ms=None):
    """since_cut at every poll from START_MS (the writer's start; None: every poll), against the share of BOUND."""
    seen, over, most = 0, [], 0
    for r in rows:
        if start_ms is not None and r['ms'] < start_ms:
            continue
        c, s = counted(r), number(r.get('cache_since_cut'))
        if c is None or s is None:
            continue
        seen += 1
        most = max(most, s)
        share = share_at(bound, c, size)
        if s > share:
            over.append((r['ms'], s, share))
    if not seen:
        return 'since_cut', 'FAILED', 'no poll has cache_since_cut with the count (a cache volume\'s, since step 2)'
    if over:
        return 'since_cut', 'FAILED', (f'{len(over)} of {seen} polls with cache_since_cut over the share: '
                                       + ' '.join(f'{ms}:{s}>{sh}' for ms, s, sh in over[:4]))
    return 'since_cut', 'ok', f'{seen} polls from the writer\'s start, at most {most}'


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


def last_with(rows, f, key):
    """The last read of KEY: at rest, else the poll's last, else the work's or s0's status; None where no
    read has it."""
    for label in ('rest', 'end'):
        st = f.status(label)
        if st is not None and key in st:
            return label, st[key]
    for r in reversed(rows):
        if key in r:
            return f'poll {r["ms"]}', r[key]
    for label in ('work', 's0'):
        st = f.status(label)
        if st is not None and key in st:
            return label, st[key]
    return None


def judge_counter(key, field, least, rows, f):
    got = last_with(rows, f, field)
    if got is None:
        return key, NOT_BUILT, f'no status of the course has {field}'
    v = number(got[1])
    if v is None or v < least:
        return key, 'FAILED', f'{got[0]}: {field} {got[1]}, not {least} or more'
    return key, 'ok', f'{got[0]}: {field} {v}'


def above_90(have, bound, size):
    """The first poll (ms, image, share) with the image above 90 % of the share; None where there is none."""
    for c, r in have:
        share = share_at(bound, c, size)
        if c[1] > pct(share, 90):
            return r['ms'], c[1], share
    return None


def judge_pass_90(rows, f, bound, size):
    """pass_90: a fall from above 90 % of the share to at or under it, with cache_passes risen over its window
    and cache_evicted above 0 at its end."""
    have = [(counted(r), r) for r in rows if counted(r)]
    if not have:
        return 'pass_90', 'ERROR', 'no poll with the count'
    above = above_90(have, bound, size)
    if above is None:
        most = max(have, key=lambda x: x[0][1])[0]
        return 'pass_90', 'ERROR', (f'the image\'s used bytes were never above 90 % of the share: the rig did not take '
                                    f'them there (most {most[1]} of a share of {share_at(bound, most, size)})')
    if not any('cache_passes' in r and 'cache_evicted' in r for _, r in have):
        said = [label for label in ('s0', 'work', 'end', 'rest')
                if 'cache_passes' in (f.status(label) or {}) and 'cache_evicted' in (f.status(label) or {})]
        if said:
            return 'pass_90', 'ERROR', (f'no poll has cache_passes and cache_evicted, but the statuses {" ".join(said)} '
                                        'have both: the daemon has them and the poll did not keep them (the rig\'s)')
        return 'pass_90', NOT_BUILT, (f'no status of the course has cache_passes and cache_evicted (the image above '
                                      f'90 % of the share at {above[0]}: {above[1]} of {above[2]})')
    low, start, bare = None, None, []
    for c, r in have:
        share = share_at(bound, c, size)
        if c[1] > pct(share, 90):
            if start is None:
                start = low or r
            continue
        if start is not None:
            p0, p1, ev = number(start.get('cache_passes')), number(r.get('cache_passes')), number(r.get('cache_evicted'))
            if p0 is not None and p1 is not None and p1 > p0 and ev is not None and ev > 0:
                return 'pass_90', 'ok', (f'{c[1]} ({c[1] * 100 // max(share, 1)} % of the share {share}) at {r["ms"]}, '
                                         f'cache_passes {p0} at {start["ms"]} then {p1}, cache_evicted {ev}')
            bare.append(f'{r["ms"]}: passes {start.get("cache_passes", "-")} then {r.get("cache_passes", "-")}, '
                        f'evicted {r.get("cache_evicted", "-")}')
            start = None
        low = r
    if bare:
        return 'pass_90', 'FAILED', (f'{len(bare)} falls to 90 % of the share with no pass counted or nothing '
                                     f'evicted: {"; ".join(bare[:3])}')
    return 'pass_90', 'FAILED', (f'the image was above 90 % of the share at {above[0]} ({above[1]} of {above[2]}) '
                                 'and no later poll saw it at or under 90 %')


def fell_90(rows, bound, size):
    """INFO: the first fall of the image from above 90 % of the share to at or under it, no counter read."""
    have = [(counted(r), r) for r in rows if counted(r)]
    above = above_90(have, bound, size) if have else None
    if above is None:
        return 'fell_90', 'INFO', 'the image was never above 90 % of the share in the poll'
    # In the poll's order, not by its times: two reads can carry the same ms.
    top = None
    for c, r in have:
        share = share_at(bound, c, size)
        if c[1] > pct(share, 90):
            if top is None or c[1] > top[1]:
                top = (r['ms'], c[1])
            continue
        if top is None:
            continue
        return 'fell_90', 'INFO', (f'the image fell from {top[1]} at {top[0]} ({top[1] * 100 // max(share, 1)} % of '
                                   f'the share {share}) to {c[1]} at {r["ms"]} ({c[1] * 100 // max(share, 1)} %): '
                                   f'eviction, read with no counter; above 90 % in '
                                   f'{sum(1 for x, _ in have if x[1] > pct(share_at(bound, x, size), 90))} polls')
    return 'fell_90', 'INFO', (f'the image was above 90 % of the share from {above[0]} ({above[1]} of {above[2]}) '
                               'and no later poll saw it at or under 90 %')


def judge_pass_end_95(f, bound, size):
    st = f.status('rest')
    if st is None:
        return 'pass_end_95', 'ERROR', 'no status-rest.txt'
    c = counted(st)
    if c is None:
        return 'pass_end_95', 'FAILED', 'status-rest.txt lacks the count\'s fields'
    if c[3] != bound:
        return 'pass_end_95', 'FAILED', f'at rest cache_bound {c[3]}, not the bound {bound} the volume was made with'
    share = share_at(bound, c, size)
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


def figures(rows, bound, size):
    c = [(counted(r), r) for r in rows if counted(r)]
    if not c:
        return 'figures', 'INFO', 'no poll with the count'
    share = min(share_at(bound, x, size) for x, _ in c)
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
    rep.put(*judge_since_cut(rows, bound, size, number((work or {}).get('start_ms'))))
    rep.put(*judge_hold_words(rows))
    rep.put(*judge_hold_held(rows))
    rep.put(*judge_pass_90(rows, f, bound, size))
    rep.put(*fell_90(rows, bound, size))
    rep.put(*figures(rows, bound, size))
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
    rep.put(*judge_pass_end_95(f, bound, size))
    rep.put(*judge_counter('evicted', 'cache_evicted', 1, rows, f))
    rep.put(*judge_counter('passes', 'cache_passes', 1, rows, f))


def rename(line, key):
    return (key,) + tuple(line[1:])


def poll_line(r, rescue_ms):
    """One poll of serve 2 as the detail gives it: the time from rescue_ms and TAKEOVER_SAID."""
    return f'+{r["ms"] - rescue_ms}ms ' + ' '.join(f'{k.removeprefix("cache_")}={r.get(k, "-")}' for k in TAKEOVER_SAID)


def judge_takeover(rows, f, work):
    """takeover_lifts: serve 2, at the bound after the take-over, lifts the hold (#257)."""
    key = 'takeover_lifts'
    if work is None:
        return key, 'ERROR', 'no work.tsv'
    if work.get('rescued') != 'yes':
        return key, 'ERROR', (f'no take-over: the writer was never held (stall {work.get("stall", "missing")}, '
                              f'rescued {work.get("rescued", "missing")}), so the course never took the volume to a '
                              'take-over at the bound and there is nothing to judge')
    rescue_ms = number(work.get('rescue_ms'))
    if rescue_ms is None:
        return key, 'ERROR', f'work.tsv does not say when serve 2 came ready (rescue_ms {work.get("rescue_ms")})'
    polls = [r for r in rows if r['ms'] >= rescue_ms]
    statuses = [(label, f.status(label)) for label in ('work', 'end', 'rest') if f.status(label) is not None]
    reads = [(f'poll +{r["ms"] - rescue_ms}ms', r) for r in polls] + statuses
    if not reads:
        return key, 'ERROR', f'no read of serve 2: no poll from rescue_ms {rescue_ms} on, no status work, end or rest'
    if not any(all(k in st for k in TAKEOVER_KEYS) for _, st in reads):
        return key, NOT_BUILT, f'no read of serve 2 has {" and ".join(TAKEOVER_KEYS)}'
    # The case: serve 1 killed with writes held by the bound. Its status file stays until serve 2's first write,
    # so its last poll before rescue_ms is its last word.
    before = [r for r in rows if r['ms'] < rescue_ms]
    if not before:
        return key, 'ERROR', f'no poll of serve 1 before rescue_ms {rescue_ms}: whether it was at the bound is unknown'
    s1 = before[-1]
    s1_held = number(s1.get('cache_writes_held'))
    if s1.get('cache_hold') != 'bound' or not s1_held:
        return key, 'ERROR', (f'serve 1\'s last poll before the take-over ({rescue_ms - s1["ms"]} ms before '
                              f'rescue_ms): cache_hold {s1.get("cache_hold", "missing")}, cache_writes_held '
                              f'{s1.get("cache_writes_held", "missing")}, not writes held by the bound: the writer '
                              'stalled for another reason, the rig did not reach the case, nothing to judge')
    past = [(w, number(st.get('cache_past_bound'))) for w, st in reads if 'cache_past_bound' in st]
    most = max((v for _, v in past if v is not None), default=0)
    last = next(((label, st) for label, st in statuses[::-1] if label in ('rest', 'end')), None)
    if last is None:
        last = reads[len(polls) - 1] if polls else statuses[-1]
    held = last[1].get('cache_writes_held', 'missing')
    wrong = []
    if held != '0':
        wrong.append(f'{last[0]}: cache_writes_held {held} (cache_hold {last[1].get("cache_hold", "-")}), the hold '
                     'stayed')
    if most <= 0:
        wrong.append(f'cache_past_bound 0 in every read of serve 2 ({len(past)}): no write went past the bound')
    lost = f.text('lost.txt')
    if lost is not None:
        wrong.append(f'the writer did not end: {cc.flat(lost)}')
    upload = last[1].get('upload_eviction', '-')
    plant = cc.start_plant_said(f.text('start-plant.txt'))
    if wrong:
        shown = polls if len(polls) <= 8 else polls[:3] + polls[-5:]
        return key, 'FAILED', ('serve 2 took over at the bound and did not lift the hold: ' + '; '.join(wrong)
                               + f'; upload_eviction {upload} at the last read; serve 2\'s polls ({len(polls)}): '
                               + ' | '.join(poll_line(r, rescue_ms) for r in shown) + f'; {plant}')
    return key, 'ok', (f'serve 2 lifted the hold: cache_past_bound {most} (past the bound into the reserve, no check '
                       f'to come), cache_writes_held 0 at {last[0]}, upload_eviction {upload}, '
                       f'{len(polls)} polls of serve 2; {plant}')


def judge_control(kind, lines):
    """The control's line from the pins judged under the plant."""
    key = CTL[kind]
    # A pin that is the rig's error (a writer that could not make its file, a file the course did not leave)
    # means the plant may never have been exercised: what FAILED beside it (nothing evicted by a writer that
    # wrote nothing) is no catch. ERROR before the catches are counted.
    errors = [k for k, v, _ in lines.lines if v == 'ERROR']
    if errors:
        return key, 'ERROR', (f'--plant {kind}: {" ".join(errors)} read ERROR, the rig failed and the plant may not '
                              'have been exercised: the control shows nothing either way')
    caught = [k for k, v, _ in lines.lines if v == 'FAILED' and k in EXPECTED[kind]]
    if caught:
        return key, 'ok', f'--plant {kind} caught by {" ".join(caught)}'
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
        rep.put(key, 'ERROR' if verdict == 'ERROR' else 'INFO', f'(under --plant {kind}) {verdict}: {cc.flat(detail)}')
    out.put(*judge_control(kind, lines))
    # Serve 2 has no plant: its pin is a verdict.
    out.put(*judge_takeover(f.poll(), f, f.work()))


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
