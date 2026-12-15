#!/usr/bin/env python3
"""The cache rig's courses chold and cfloor and their controls (M3.8;
docs/skyzfs-m3-notes.md, "M3.8: design note", item 1, points 3, 4 and 8,
item 6, steps 4 and 4c as built in #248 and #254, and the rig plan, item
7): the bound's hold, brief and let go at the punch or the release that
makes room; and, at the floor with object storage down, the fallback
past the bound and the return to it.

Usage: cache_hold_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for the five. What
the course recorded is in DIR/h (cache-hold-record.sh says each file).
The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. A file the
course should have left and did not is ERROR (the rig's), never a pass;
each pin reads its own field.

The share is the design note's: the bound the volume was made with
(bound.txt, never a status's cache_bound) less the copies' term
(state::default_bound of the volume's size) and the state
(cache_used_state). Used is cache_used_image + cache_used_copies +
cache_used_state. The poll (poll.tsv) is a status every CH_POLL_S from
serve 1's start to the end; a poll's time is its ms less the status's
age_ms (when the daemon wrote it).

A pin that reads a status key this daemon's status does not have (no
poll has it: a daemon_ref from before the key) is WAITING, not FAILED.

Both families:
- start: status s0 says cache_volume 1, cache_bound the bound, and
  cache_under_floor 0 (1 for cfloornf, served under the floor).
- workload: the writer ended 0 by itself (chold: with its bytes
  written), never held CH_STALL_S with nothing written and the store up,
  never past CH_WORK_S. Its exit 3 or 4 (a write or a `zpool sync`
  failed) is FAILED; its exit 5 (the rig's temporary file) is ERROR.
- sync: the `zpool sync` after the writer ended 0 within its limit
  (sync.tsv): 124 (held) or any other status is FAILED.
- not_failed: no lost.txt, and every poll and status says serving. For
  chold, the polls begun between serve 1's stop (less RETURN_MARGIN_MS)
  and serve 2's ready (restart.tsv's stop_ms and ready_ms) see no server
  (waiting for a server, run 48975881820) and are not judged; failed_seen
  skips them too, and hold_words and hold_held. A chold course with no
  restart.tsv is ERROR.
- first_commit: before the writer, the first commit cleared the
  since-cut regions a new state names (work.tsv's first).
- hold_words: every poll's cache_hold is `none` or `bound` (free_space
  or enospc is FAILED, ERROR where a poll saw cache_fs_free under
  cache_reserve: the rig's file system had no room); hold_held: `none`
  exactly where cache_writes_held is 0, and cache_held_oldest_ms 0 there.
- held_short: cfloor: the bound holds a write no longer than a pass
  takes (item 1, point 8: not cache_hold 1 for the stop): no run of polls
  with cache_hold `bound` spans more than HOLD_LIMIT_MS, and no such
  poll's cache_held_oldest_ms is above it. chold: its hold lasts while
  eviction is not allowed, the outage: the limit is the outage (store.tsv,
  down to up) and RECOVER_MS. INFO where no poll saw the word.
- held_age: cache_held_oldest_ms within AGE_SLACK_MS of the real age:
  never above the time since the last poll with no write held, nor
  growing faster than the time between two polls. INFO where no poll saw
  a held write.
- since_cut_rises: from the store's going down to its return, no poll's
  cache_since_cut under the one before (nothing commits, so nothing
  since-cut is let go), and `uploaded` not rising (ERROR where it does:
  the store was not down).
- recovery: after the store's return, a poll with cache_overshoot 0, used
  at or under the bound and no write held within RECOVER_MS of the return
  (store.tsv's up), 15 s on amd64 and 30 s on arm64 (arch.txt); FAILED
  where the first such poll, or back.tsv's (ch_back's read with no
  overshoot, no write held and its used, image, copies and state at or
  under the bound; its ms from up) where no poll has one, is later or
  never. A poll without the whole count (image, copies, state) or
  cache_writes_held shows nothing and is skipped; with no such poll after
  the return and no return in back.tsv, ERROR. backoff (INFO): the uploader's states and its
  longest wait (upload_wait_ms) from the down to the recovery.
- after the work (not where the course was lost): writer_err, pool_clean
  (`zpool status -p` after the work's sync), digests (every file read
  back with its last digest), seed_digests, scrub (`zpool scrub -w`
  ended 0, repaired nothing, 0 errors), pool_clean_read (after it), and
  overshoot_rest (cache_overshoot 0 at rest: end-status.txt and
  status-rest.txt).
- rescue (INFO, where the course was lost): whether a serve with no
  plant took the device over and the pool was exported (rescue.tsv).
- bound_terms, figures, zed (INFO): the bound, the least, the copies'
  term, the share, the floor; the poll's most; zed's slow-I/O settings,
  the vdev's state and its events (Q7).
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

The hold word (cache_hold `bound`) is racy: a hold of under WAKE_MS can
fall between two polls CH_POLL_S apart. A poll's sighting of it, or its
absence, is therefore INFO, never ERROR: held_by_bound reads the
daemon's running most, not the word.

chold (serve 1 commits an image of CH_COMMIT_PCT % of the share; serve 2,
with the plant, starts with the store up and no cut held, so eviction is
not allowed and the uploader's check is to come; the store goes down, the
pool is imported and new files are written, which allocate: design 5.1's
hold "while eviction is disallowed"; a rewrite of present blocks is never
held, cache-hold-record.sh's header says why):
- premise: hold.tsv (serve 2's figures before the store went down) says
  upload_eviction not `allowed`, and the since-cut regions with the bytes
  to write within the share; no poll of the outage says upload_eviction
  `allowed`. ERROR otherwise (the rig did not set the case up); an
  allow at serve 2's start names start-check.txt: a daemon with the
  uploader's start check (#267) allows eviction at a start with no cut
  held unless served with `--plant no-start-check`.
- start_check (INFO): start-check.txt: `--plant no-start-check` planted
  in serve 2 (after a control's own plant), or not offered (a daemon
  with no start check).
- outage, fill, copies (INFO): the outage's uploader states and eviction
  words, cuts_held, cache_past_bound and the first held write; fill.tsv's
  figures; the most cache_used_copies against the copies' term.
- held_by_bound: a write held by the bound while eviction was not
  allowed: a poll of the outage (window(), before the return began) with
  a write held, or with cache_writes_held_max above its most before the
  down; the last read of cache_writes_held_max above 0 with neither is
  ERROR (a hold seen only before or after the outage does not show the
  case). None held and the volume failed or the writer took an error
  (the plant hold-error fails the write before it is counted) is INFO:
  the failure is volume_failed's and writer_err's to say. None held and
  nothing failed (a stall alone included) is ERROR (the rig did not reach
  the case), and says where cache_past_bound rose in the outage (the
  writes went past the bound).
- volume_failed: no poll of serve 2 or status says other than serving,
  and the sync after the writer ended 0 or 124 (124 is a sync held: a
  stall, workload's and sync's to judge).
  held_seen (INFO): the polls that saw `bound` with a write held.
- wake: once the uploader's check allows eviction after the store's
  return (the first poll after it with upload_eviction `allowed`), the
  held writes go on at the allow or the punch that makes room: no poll
  with eviction allowed has a write held WAKE_MS or more after that first
  poll. ERROR where no poll after the return says `allowed`.
- past_bound (INFO): cache_past_bound at rest.

cfloor (the store down, the bound at the least; cfloornf under it). The
outage is the window from store.tsv's down to its up_begin (the ms
before CUT_S3_UP ran; its up is stamped after MinIO answered its health
check, up to half a second later); a poll is in it where its status was
written (its t) at or after the down and more than RETURN_MARGIN_MS
before up_begin. The poll's ms is taken before the status command runs,
so t is earlier than the status's real write by the command's own run
time (about 13 ms a poll in run 48975881820, polls 113 ms apart at
CH_POLL_S 0.1); 100 ms covers it several times over, so no status
written after the return began counts as the outage, while an eviction
or an upload seconds inside the outage still does. Run 48975881820 saw
the race on 24.04 chold and 26.04 choldnw: a status written 47 and 76
ms before the up stamp, after MinIO answered, said allowed with
`uploaded` risen. A store.tsv without up_begin (older runs) ends the
window at its up. The same window serves chold.
- past_bound: cache_past_bound in a poll of the outage above its last
  read before it (work.tsv's past_before, else the last poll before the
  down): the fallback entered while the store was down. Where it does
  not rise: FAILED where a poll of the outage saw cache_since_cut above
  the share (the fallback's premise) or the writer or the sync after it
  was held (lost.txt); ERROR otherwise (the rig did not take the
  since-cut regions there).
- overshoot: a poll of the outage with cache_overshoot above 0, every
  poll's cache_overshoot at or under its cache_overshoot_max, and the
  most never falling from one poll to the next. None above 0 in the
  outage where the fallback entered, or where the premise held, is
  FAILED (under no-fallback that is the plant caught); with neither,
  ERROR.
- since_cut_rises, recovery and backoff: as above.

The controls (`serve --plant PLANT`): the same pins are judged and each
is written as INFO, but an ERROR stays ERROR (the rig's, under a plant
as without) and a WAITING stays WAITING; the line CTL[PLANT] is ok
(CAUGHT) where one of the pins EXPECTED names for it is FAILED; else
WAITING where one of them is WAITING. hold-error is judged by what it
does, a failure for a hold: caught by volume_failed or writer_err
(EXPECTED), never by a stall alone (workload, lost.txt); missed (FAILED)
on a pass whose held_by_bound is ok (a write held, nothing failed);
ERROR where the case was not reached (no write held, nothing failed). no-wake needs a pass that held
(held_by_bound ok; ERROR where it is not, WAITING where it waits). Else
ERROR where a pin is ERROR (nothing is shown either way); else FAILED. A
FAILED pin outside EXPECTED does not catch it. WAITING where the daemon's
help offers no such plant (plant.txt `missing`).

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

COURSES = {'chold': 'plain', 'choldhe': 'hold-error', 'choldnw': 'no-wake',
           'cfloor': 'plain', 'cfloornf': 'no-fallback'}
FAMILY = {'chold': 'hold', 'choldhe': 'hold', 'choldnw': 'hold', 'cfloor': 'floor', 'cfloornf': 'floor'}
# A control's line, by its kind.
CTL = {'hold-error': 'ctl_hold_error', 'no-wake': 'ctl_no_wake', 'no-fallback': 'ctl_no_fallback'}
# The pins a control must make FAILED, any one of them.
EXPECTED = {
    'hold-error': ('volume_failed', 'writer_err'),
    'no-wake': ('wake',),
    'no-fallback': ('past_bound', 'workload', 'course_workload', 'overshoot', 'recovery'),
}
# The bound's hold no longer than a pass takes: the limit, to be lowered
# once the runs have shown the figures.
HOLD_LIMIT_MS = 10000
# A poll is in the outage where its status was written more than this before the return began (the module's
# docstring, cfloor).
RETURN_MARGIN_MS = 100
# cache_held_oldest_ms against the real age.
AGE_SLACK_MS = 5000
# Well under the free-space timer's second: a held write still held this
# long after eviction is allowed waits for the timer (the plant no-wake
# lets it go at the timer's next turn, 0 to 1 s on).
WAKE_MS = 200
# The return to the bound after the store's return, by the machine's
# architecture (uname -m).
RECOVER_MS = {'aarch64': 30000, 'arm64': 30000}
RECOVER_DEFAULT_MS = 15000

WORDS_OK = ('none', 'bound')
WORDS_SPACE = ('free_space', 'enospc')
COUNT = ('cache_used_image', 'cache_used_copies', 'cache_used_state')


class Lines:
    """The pins' lines as judged, before a control reads them."""

    def __init__(self):
        self.lines = []

    def put(self, key, verdict, detail):
        self.lines.append((key, verdict, detail))


def number(v):
    v = (v or '').strip()
    return int(v) if v.isdigit() else None


class Facts:
    """What the course left in DIR/h, each file read once; None where it is missing."""

    def __init__(self, rdir):
        self.rdir, self.cdir = rdir, os.path.join(rdir, 'h')
        self._st = {}

    def text(self, fn):
        return cc.text(self.cdir, fn, must=False)

    def num(self, fn):
        return number(self.text(fn))

    def word(self, fn):
        return (self.text(fn) or '').strip()

    def status(self, label):
        if label not in self._st:
            fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
            t = self.text(fn)
            self._st[label] = None if t is None else cc.read_status(t)
        return self._st[label]

    def poll(self):
        """poll.tsv -> [{'ms': int, 't': int, key: value}] of the reads that found a status (a state); t is
        ms less age_ms where the status has it."""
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
            row['t'] = row['ms'] - (number(row.get('age_ms')) or 0)
            if 'state' in row:
                out.append(row)
        return out

    def table(self, fn):
        t = self.text(fn)
        if t is None:
            return None
        return dict(ln.split('\t', 1) for ln in t.splitlines() if '\t' in ln)

    def up_begin(self):
        """store.tsv's up_begin (the ms before CUT_S3_UP ran) after the first down, else its up, else None."""
        down, up = self.store()
        if down is None:
            return None
        for ln in (self.text('store.tsv') or '').splitlines():
            f = ln.split('\t')
            if len(f) == 2 and f[0] == 'up_begin' and f[1].isdigit() and int(f[1]) >= down:
                return int(f[1])
        return up

    def restart(self):
        """restart.tsv -> (stop_ms, ready_ms): serve 1's stop and serve 2's ready (chold), None where absent."""
        r = self.table('restart.tsv') or {}
        a, b = number(r.get('stop_ms')), number(r.get('ready_ms'))
        return (a, b) if a is not None and b is not None else None

    def store(self):
        """store.tsv -> (down ms or None, up ms or None): the first down and the up after it."""
        t = self.text('store.tsv') or ''
        down = up = None
        for ln in t.splitlines():
            f = ln.split('\t')
            if len(f) == 2 and f[1].isdigit():
                if f[0] == 'down' and down is None:
                    down = int(f[1])
                elif f[0] == 'up' and down is not None and up is None:
                    up = int(f[1])
        return down, up


def counted(row):
    """A status's count -> (used, image, state), or None where a field is missing or not a number."""
    vals = [number(row.get(k)) for k in COUNT]
    if None in vals:
        return None
    image, copies, state = vals
    return image + copies + state, image, state


def share_of(bound, state, size):
    return max(bound - uc.copies_bound(size) - state, 0)


def volume_failures(rows, f):
    """What says the volume failed: a poll (not between chold's serves) or a status not serving, or the sync
    after the writer ending neither 0 nor 124 (124 is a sync held, not failed). A stall (lost.txt) is not one."""
    out = []
    bad = [r for r in served(rows, f) if r['state'] != 'serving']
    if bad:
        out.append(f'{len(bad)} polls not serving, the first at {bad[0]["ms"]}: {bad[0]["state"]}')
    for x in ('work', 'end', 'rest'):
        st = f.status(x)
        if st is not None and st.get('state', 'serving') != 'serving':
            out.append(f'status {x}: {st.get("state")}')
    rc = (f.table('sync.tsv') or {}).get('rc')
    if rc is not None and rc not in ('0', '124'):
        out.append(f'zpool sync ended {rc}')
    return out


def failed_seen(rows, f):
    """Whether the volume failed or the writer took an error (writer.err): what the plant hold-error makes of a
    hold. A stall alone is not."""
    return bool(volume_failures(rows, f)) or bool((f.text('writer.err') or '').strip())


def judge_volume_failed(rows, f):
    """chold: the volume did not fail (volume_failures). Under hold-error, its catch with the writer's error."""
    got = volume_failures(rows, f)
    if got:
        return 'volume_failed', 'FAILED', '; '.join(got[:4])
    return 'volume_failed', 'ok', 'no poll of serve 2 or status said other than serving; the sync did not fail'


def runs(rows, pred):
    """The runs of consecutive polls for which PRED holds -> [(first index, last index)]."""
    out, start = [], None
    for i, r in enumerate(rows):
        if pred(r):
            if start is None:
                start = i
        elif start is not None:
            out.append((start, i - 1))
            start = None
    if start is not None:
        out.append((start, len(rows) - 1))
    return out


def absent(rows, *keys):
    """The keys no poll has (a daemon whose status does not have them), or an empty list."""
    return [k for k in keys if not any(k in r for r in rows)]


# The keys of the course's statuses (s0, s2, work, end, rest), set by judge_pins: a key one of them has and no
# poll has was dropped by the poll, not lacked by the daemon.
STATUS_KEYS = set()


def waiting(key, missing):
    dropped = [k for k in missing if k in STATUS_KEYS]
    if dropped:
        return key, 'ERROR', (f'no poll has {" ".join(dropped)}, but the course\'s statuses have it: the poll dropped '
                              'a key this daemon has, the rig\'s')
    return key, 'WAITING', (f'this daemon\'s status has no {" ".join(missing)} (a daemon from before the key): '
                            'nothing to judge')


def window(rows, f):
    """The polls of the outage (written at or after store.tsv's down and more than RETURN_MARGIN_MS before its
    up_begin), or None where the store never went down."""
    down, _ = f.store()
    if down is None:
        return None
    end = f.up_begin()
    return [r for r in rows if r['t'] >= down and (end is None or r['t'] < end - RETURN_MARGIN_MS)]


def served(rows, f):
    """The polls not between chold's serve 1 stop and serve 2 ready (restart.tsv): those see no server. By the
    poll's own ms (taken before its status command ran), not its t: a status that says waiting for a server
    carries the age of serve 1's last write, from before the stop. A poll begun up to RETURN_MARGIN_MS before the
    stop may read after it (the command's run time)."""
    gap = f.restart()
    if gap is None:
        return rows
    return [r for r in rows if not gap[0] - RETURN_MARGIN_MS <= r['ms'] <= gap[1]]


# --- At the start. ---

def judge_start(f, bound, under):
    st = f.status('s0')
    if st is None:
        return 'start', 'ERROR', 'no status-s0.txt'
    want = {'cache_volume': '1', 'cache_bound': str(bound), 'cache_under_floor': under}
    wrong = [f'{k} {st.get(k, "missing")}, not {v}' for k, v in want.items() if st.get(k) != v]
    if wrong:
        return 'start', 'FAILED', '; '.join(wrong)
    return 'start', 'ok', f'a cache volume, bound {bound}, cache_under_floor {under}'


def info_copies(rows, size):
    vals = [number(r.get('cache_used_copies')) for r in rows if number(r.get('cache_used_copies')) is not None]
    term = uc.copies_bound(size)
    if not vals:
        return 'copies', 'INFO', 'no poll with cache_used_copies'
    first = next((r['ms'] for r in rows if (number(r.get('cache_used_copies')) or 0) >= term), None)
    return 'copies', 'INFO', (f'cache_used_copies at most {max(vals)}, the term {term}: '
                              + (f'at the term from {first}' if first is not None else 'never at the term'))


# --- The work and the read-back. ---

def judge_workload(work, family):
    if work is None:
        return 'workload', 'ERROR', 'no work.tsv after serve 1 came ready'
    want, written = number(work.get('want')), number(work.get('written'))
    if want is None or written is None:
        return 'workload', 'ERROR', f'work.tsv: want {work.get("want")}, written {work.get("written")}'
    ended = work.get('ended')
    if ended == 'stall':
        return 'workload', 'FAILED', (f'the writer wrote nothing for the rig\'s limit with the store up: held, '
                                      f'{written} bytes written')
    if ended != 'yes':
        return 'workload', 'FAILED', f'the writer had not ended at its limit, {written} bytes written'
    if work.get('rc') == '5':
        return 'workload', 'ERROR', (f'the writer ended 5 after {written} bytes: the rig\'s temporary file could not '
                                     'be made, the rig\'s, not the daemon\'s')
    if work.get('rc') != '0':
        return 'workload', 'FAILED', f'the writer ended {work.get("rc")} after {written} bytes'
    if family == 'hold' and written < want:
        return 'workload', 'ERROR', f'the writer ended 0 with {written} of {want} bytes written'
    if family == 'floor' and written == 0:
        return 'workload', 'ERROR', 'the writer ended 0 with nothing written'
    return 'workload', 'ok', f'{written} bytes in {work.get("seconds", "?")} s, never held for the rig\'s limit'


def judge_sync(f):
    t = f.table('sync.tsv')
    if t is None:
        if f.text('lost.txt') is not None:
            return 'sync', 'INFO', 'no sync.tsv: the course was lost before the sync'
        return 'sync', 'ERROR', 'no sync.tsv'
    rc = t.get('rc')
    if rc == '0':
        return 'sync', 'ok', f'zpool sync ended 0 in {t.get("seconds")} s (limit {t.get("limit")})'
    if rc == '124':
        return 'sync', 'FAILED', f'zpool sync had not ended {t.get("limit")} s after the writer: writes held'
    return 'sync', 'FAILED', f'zpool sync after the writer ended {rc} in {t.get("seconds")} s'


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
    rc, st = f.word('scrub.rc'), f.text('scrub-status.txt')
    if not rc or st is None:
        return 'scrub', 'ERROR', 'no scrub.rc or scrub-status.txt'
    if rc != '0':
        return 'scrub', 'FAILED', f'zpool scrub -w ended {rc}: {cc.flat(f.text("scrub.out") or "")[:200]}'
    m = re.search(r'scan:.*', st)
    if not SCRUB_OK.search(st):
        return 'scrub', 'FAILED', f'the scrub did not repair nothing with 0 errors: {m.group(0) if m else "no scan line"}'
    return 'scrub', 'ok', m.group(0).strip()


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


def judge_not_failed(rows, f, family):
    lost = f.text('lost.txt')
    if lost is not None:
        return 'not_failed', 'FAILED', cc.flat(lost)
    if family == 'hold' and f.restart() is None:
        return 'not_failed', 'ERROR', 'no restart.tsv (serve 1\'s stop and serve 2\'s ready): the polls between are unknown'
    judged = served(rows, f)
    bad = [f'poll {r["ms"]}: {r["state"]}' for r in judged if r['state'] != 'serving']
    for label in ('s0', 'work', 'rest'):
        st = f.status(label)
        if st is not None and st.get('state') != 'serving':
            bad.append(f'{label}: {st.get("state", "no state")}')
    if bad:
        return 'not_failed', 'FAILED', '; '.join(bad[:6])
    return 'not_failed', 'ok', (f'serving in {len(judged)} polls and the statuses'
                                + (f' ({len(rows) - len(judged)} polls between the serves not judged)'
                                   if len(judged) < len(rows) else ''))


def judge_first_commit(work):
    if work is None or 'first' not in work:
        return 'first_commit', 'ERROR', 'work.tsv does not say when the first commit cleared the since-cut regions'
    if work['first'] == 'none':
        return 'first_commit', 'FAILED', ('cache_since_cut was not within the share before the writer: no first '
                                          'commit with the store up')
    return 'first_commit', 'ok', f'within the share {work["first"]} s after serve 1 came ready'


# --- The holds, from the poll. ---

def fs_short(rows):
    for r in rows:
        free, res = number(r.get('cache_fs_free')), number(r.get('cache_reserve'))
        if free is not None and res is not None and free < res:
            return r['ms'], free, res
    return None


def judge_hold_words(rows):
    if not rows:
        return 'hold_words', 'ERROR', 'no poll'
    if absent(rows, 'cache_hold'):
        return waiting('hold_words', absent(rows, 'cache_hold'))
    words = [(r['ms'], r.get('cache_hold')) for r in rows]
    other = [(ms, w) for ms, w in words if w not in WORDS_OK]
    if not other:
        counts = ', '.join(f'{w} {sum(1 for _, x in words if x == w)}' for w in WORDS_OK)
        return 'hold_words', 'ok', f'{len(rows)} polls: {counts}'
    space = [(ms, w) for ms, w in other if w in WORDS_SPACE]
    short = fs_short(rows)
    if space and len(space) == len(other) and short:
        return 'hold_words', 'ERROR', (f'cache_hold {space[0][1]} at {space[0][0]}, with the file system short '
                                       f'(cache_fs_free {short[1]} under cache_reserve {short[2]} at {short[0]}): '
                                       'the rig\'s, its file system had no room')
    return 'hold_words', 'FAILED', (f'{len(other)} polls with cache_hold not none or bound, the file system having '
                                    'room: ' + ' '.join(f'{ms}:{w or "missing"}' for ms, w in other[:6]))


def judge_hold_held(rows):
    if not rows:
        return 'hold_held', 'ERROR', 'no poll'
    miss = absent(rows, 'cache_hold', 'cache_writes_held', 'cache_held_oldest_ms')
    if miss:
        return waiting('hold_held', miss)
    bad = []
    for r in rows:
        w, n, age = r.get('cache_hold'), number(r.get('cache_writes_held')), number(r.get('cache_held_oldest_ms'))
        if n is None or age is None or (w == 'none') != (n == 0) or (n == 0 and age != 0):
            bad.append(f'{r["ms"]}:{w}/{r.get("cache_writes_held", "missing")}/{r.get("cache_held_oldest_ms", "missing")}')
    if bad:
        return 'hold_held', 'FAILED', ('cache_hold none, cache_writes_held 0 and cache_held_oldest_ms 0 not together '
                                       f'(word/held/age): {" ".join(bad[:6])}')
    return 'hold_held', 'ok', f'{len(rows)} polls'


def is_bound(r):
    return r.get('cache_hold') == 'bound'


def is_held(r):
    return (number(r.get('cache_writes_held')) or 0) > 0


def hold_limit(f, family):
    """The longest the bound may hold a write: HOLD_LIMIT_MS (cfloor), or chold's outage and RECOVER_MS; None
    where chold's store.tsv has no outage."""
    if family != 'hold':
        return HOLD_LIMIT_MS
    down, up = f.store()
    if down is None or up is None:
        return None
    return up - down + recover_ms(f)


def judge_held_short(rows, limit=HOLD_LIMIT_MS):
    miss = absent(rows, 'cache_hold')
    if miss:
        return waiting('held_short', miss)
    rs = runs(rows, is_bound)
    if not rs:
        return 'held_short', 'INFO', 'no poll saw cache_hold bound'
    if limit is None:
        return 'held_short', 'ERROR', 'store.tsv has no outage (down and up) to hold the bound\'s hold against'
    long_runs = [(rows[a]['t'], rows[b]['t'] - rows[a]['t']) for a, b in rs if rows[b]['t'] - rows[a]['t'] > limit]
    old = [(r['ms'], number(r.get('cache_held_oldest_ms'))) for r in rows
           if is_bound(r) and (number(r.get('cache_held_oldest_ms')) or 0) > limit]
    span = max(rows[b]['t'] - rows[a]['t'] for a, b in rs)
    most = max((number(r.get('cache_held_oldest_ms')) or 0) for r in rows if is_bound(r))
    if long_runs or old:
        said = []
        if long_runs:
            said.append(f'{len(long_runs)} runs of cache_hold bound longer than {limit} ms: '
                        + ' '.join(f'{t}+{d}' for t, d in long_runs[:4]))
        if old:
            said.append(f'{len(old)} polls with cache_hold bound and cache_held_oldest_ms above {limit}: '
                        + ' '.join(f'{ms}:{a}' for ms, a in old[:4]))
        return 'held_short', 'FAILED', '; '.join(said)
    return 'held_short', 'ok', (f'{len(rs)} runs of cache_hold bound, the longest {span} ms between its first and '
                                f'last poll, cache_held_oldest_ms at most {most}, the limit {limit}')


def judge_held_age(rows):
    """cache_held_oldest_ms within AGE_SLACK_MS of the real age: never above the time since the last poll with
    none held, nor growing faster than the time between two polls."""
    miss = absent(rows, 'cache_writes_held', 'cache_held_oldest_ms')
    if miss:
        return waiting('held_age', miss)
    seen, bad = 0, []
    last_none = rows[0]['t'] if rows else 0
    prev = None
    for r in rows:
        if not is_held(r):
            last_none, prev = r['t'], None
            continue
        seen += 1
        age = number(r.get('cache_held_oldest_ms'))
        if age is None:
            bad.append(f'{r["ms"]}: no age')
        else:
            if age > r['t'] - last_none + AGE_SLACK_MS:
                bad.append(f'{r["ms"]}: {age} ms, the last poll with none held {r["t"] - last_none} ms before')
            if prev is not None and prev[1] is not None and age > prev[1] + (r['t'] - prev[0]) + AGE_SLACK_MS:
                bad.append(f'{r["ms"]}: {age} ms, {prev[1]} ms {r["t"] - prev[0]} ms before')
        prev = (r['t'], age)
    if not seen:
        return 'held_age', 'INFO', 'no poll saw a held write'
    if bad:
        return 'held_age', 'FAILED', (f'{len(bad)} of {seen} polls with a held write whose cache_held_oldest_ms is '
                                      f'more than {AGE_SLACK_MS} ms off the real age: {"; ".join(bad[:4])}')
    return 'held_age', 'ok', f'{seen} polls with a held write, each age within {AGE_SLACK_MS} ms of the time held'


def recover_ms(f):
    return RECOVER_MS.get(f.word('arch.txt'), RECOVER_DEFAULT_MS)


# --- chold. ---

def judge_premise(rows, f):
    h = f.table('hold.tsv')
    if h is None:
        return 'premise', 'ERROR', 'no hold.tsv: serve 2 was not started with the store down'
    since, want, share = number(h.get('since_cut')), number(h.get('want')), number(h.get('share'))
    if h.get('upload_eviction') == 'allowed':
        sc = (f.text('start-check.txt') or 'missing').strip()
        return 'premise', 'ERROR', ('hold.tsv: upload_eviction allowed at serve 2\'s start, before the store went down: '
                                    'a check came, and the bound\'s hold with eviction not allowed is not reached '
                                    f'(serve 2\'s start check: {sc}; `--plant no-start-check` keeps a start with no '
                                    'cut held from allowing it)')
    if since is None or want is None or share is None:
        return 'premise', 'ERROR', f'hold.tsv: since_cut {h.get("since_cut")}, want {h.get("want")}, share {h.get("share")}'
    if since + want > share:
        return 'premise', 'ERROR', (f'hold.tsv: the since-cut regions {since} with {want} bytes to write pass the share '
                                    f'{share}: the writes go by the fallback, not the hold')
    dr = window(rows, f)
    if dr is None:
        return 'premise', 'ERROR', 'store.tsv says the store never went down'
    allowed = [r for r in dr if r.get('upload_eviction') == 'allowed']
    if allowed:
        return 'premise', 'ERROR', (f'upload_eviction allowed at {allowed[0]["ms"]} with the store down: eviction was '
                                    'allowed in the outage, the case is not reached')
    return 'premise', 'ok', (f'serve 2: upload_state {h.get("upload_state")}, upload_eviction {h.get("upload_eviction")}, '
                             f'since-cut {since} with {want} to write within the share {share}; no poll of the outage '
                             f'({len(dr)}) with eviction allowed')


def info_start_check(f):
    """start-check.txt: whether serve 2 was given `--plant no-start-check` (chold), or its control's own plant."""
    return 'start_check', 'INFO', (f.text('start-check.txt') or 'missing (a rig from before #267)').strip()


def info_fill(f):
    w = f.table('fill.tsv') or {}
    h = f.table('hold.tsv') or {}
    return 'fill', 'INFO', (', '.join(f'{k} {w.get(k, "missing")}' for k in ('image_before', 'share', 'fill', 'image',
                                                                             'since_cut', 'passes'))
                            + '; serve 2: ' + ', '.join(f'{k} {h.get(k, "missing")}' for k in (
                                'image', 'since_cut', 'state', 'want', 'import_s')))


def info_outage(rows, f):
    dr = window(rows, f)
    if dr is None:
        return 'outage', 'INFO', 'the store never went down'
    down, up = f.store()

    def words(key):
        out = []
        for r in dr:
            w = r.get(key, '-')
            if not out or out[-1] != w:
                out.append(w)
        return ' '.join(out[:10]) or 'unread'
    held = next((r for r in dr if is_held(r)), None)
    cuts = [number(r.get('cuts_held')) for r in dr if number(r.get('cuts_held')) is not None]
    past = [number(r.get('cache_past_bound')) for r in dr if number(r.get('cache_past_bound')) is not None]
    return 'outage', 'INFO', (f'{(up - down) if up is not None else "unended"} ms, {len(dr)} polls: upload_state '
                              f'{words("upload_state")}; upload_eviction {words("upload_eviction")}; cuts_held '
                              f'{min(cuts) if cuts else "unread"} to {max(cuts) if cuts else "unread"}; cache_past_bound '
                              f'{min(past) if past else "unread"} to {max(past) if past else "unread"}; the first held '
                              f'write {held["ms"] - down if held else "none"} ms after the down'
                              + (f' (cache_hold {held.get("cache_hold")}, cache_writes_held {held.get("cache_writes_held")}, '
                                 f'cuts_held {held.get("cuts_held", "unread")})' if held else ''))


def judge_held_by_bound(rows, f):
    got = None
    for label in ('rest', 'end', 'work'):
        st = f.status(label)
        if st is not None and number(st.get('cache_writes_held_max')) is not None:
            got = (label, number(st.get('cache_writes_held_max')))
            break
    if got is None:
        vals = [number(r.get('cache_writes_held_max')) for r in rows]
        vals = [v for v in vals if v is not None]
        if vals:
            got = ('poll', max(vals))
    if got is None:
        if absent(rows, 'cache_writes_held_max'):
            return waiting('held_by_bound', ['cache_writes_held_max'])
        return 'held_by_bound', 'ERROR', 'no read of cache_writes_held_max'
    dr = window(rows, f) or []
    before = [number(r.get('cache_writes_held_max')) for r in rows if dr and r['t'] < dr[0]['t']]
    base = max([v for v in before if v is not None], default=0)
    inside = [r for r in dr if is_held(r) or (number(r.get('cache_writes_held_max')) or 0) > base]
    if got[1] > 0 and not inside:
        return 'held_by_bound', 'ERROR', (f'{got[0]}: cache_writes_held_max {got[1]}, but no poll of the outage '
                                          f'({len(dr)}, before the return began) had a write held or the most above '
                                          f'its {base} before the down: no write was held while eviction was not '
                                          'allowed, the case is not reached')
    if got[1] == 0:
        if failed_seen(rows, f):
            return 'held_by_bound', 'INFO', (f'{got[0]}: cache_writes_held_max 0, the volume failed or the writer '
                                             'took an error: no write was counted held, the failure is '
                                             'volume_failed\'s and writer_err\'s to judge')
        dr = window(rows, f) or []
        past = [number(r.get('cache_past_bound')) for r in dr if number(r.get('cache_past_bound')) is not None]
        went = ''
        if past and max(past) > min(past):
            r = next(r for r in dr if number(r.get('cache_past_bound')) == max(past))
            went = (f'; cache_past_bound rose from {min(past)} to {max(past)} in the outage (at {r["ms"]}: '
                    f'upload_state {r.get("upload_state")}, upload_eviction {r.get("upload_eviction")}, cuts_held '
                    f'{r.get("cuts_held", "unread")}, cache_hold {r.get("cache_hold")}): the writes went past the bound')
        return 'held_by_bound', 'ERROR', (f'{got[0]}: cache_writes_held_max 0 and the volume did not fail: the rig did '
                                          f'not reach the case, a write held by the bound{went}')
    return 'held_by_bound', 'ok', (f'{got[0]}: cache_writes_held_max {got[1]}; {len(inside)} polls of the outage '
                                   f'with a write held or the most above {base}, the first at {inside[0]["ms"]}')


def info_held_seen(rows):
    word = [r for r in rows if is_bound(r) and is_held(r)]
    if not word:
        return 'held_seen', 'INFO', 'no poll saw cache_hold bound with a write held (the word is racy)'
    return 'held_seen', 'INFO', f'{len(word)} polls saw cache_hold bound with a write held, the first at {word[0]["ms"]}'


def judge_wake(rows, f):
    """Once eviction is allowed after the store's return, the held writes go on at the allow or a punch: none
    still held WAKE_MS after the first poll that says allowed."""
    miss = absent(rows, 'cache_writes_held', 'upload_eviction')
    if miss:
        return waiting('wake', miss)
    _, up = f.store()
    if up is None:
        return 'wake', 'ERROR', 'store.tsv says the store never came back'
    # From the return's start (up_begin, less the window's margin): MinIO may answer before up is stamped.
    begin = f.up_begin() - RETURN_MARGIN_MS
    first = next((r for r in rows if r['t'] >= begin and r.get('upload_eviction') == 'allowed'), None)
    if first is None:
        return 'wake', 'ERROR', ('no poll after the store\'s return says upload_eviction allowed: the uploader\'s check '
                                 'that lets the held writes go never came')
    ta = first['t']
    held = [r for r in rows if r['t'] >= ta and r.get('upload_eviction') == 'allowed' and is_held(r)]
    late = [r for r in held if r['t'] - ta >= WAKE_MS]
    if late:
        return 'wake', 'FAILED', (f'{len(late)} polls with eviction allowed and a write held {WAKE_MS} ms or more after '
                                  f'the first that said allowed (at {first["ms"]}): not let go at the allow or the punch '
                                  'that makes room: ' + ' '.join(f'{r["ms"]}:+{r["t"] - ta}' for r in late[:6]))
    return 'wake', 'ok', (f'eviction allowed from {first["ms"]}, {ta - up} ms from the store\'s return (up); '
                          f'{len(held)} polls with it allowed saw a write held, none {WAKE_MS} ms on')


def info_past(f):
    st = f.status('rest') or f.status('end') or f.status('work') or {}
    return 'past_bound', 'INFO', f'cache_past_bound {st.get("cache_past_bound", "missing")} at rest'


# --- cfloor. ---

def last_num(rows, f, key):
    vals = []
    for label in ('s0', 'work', 'end', 'rest'):
        st = f.status(label)
        if st is not None and number(st.get(key)) is not None:
            vals.append(number(st.get(key)))
    vals += [number(r.get(key)) for r in rows if number(r.get(key)) is not None]
    return max(vals) if vals else None


def down_rows(rows, f):
    return window(rows, f)


def premise(dr, bound, size):
    """The polls of the outage with cache_since_cut above the share."""
    return [r for r in dr if counted(r) and number(r.get('cache_since_cut')) is not None
            and number(r.get('cache_since_cut')) > share_of(bound, counted(r)[2], size)]


def past_base(rows, f, work):
    """cache_past_bound before the outage: work.tsv's past_before, else the last poll before the down."""
    v = number((work or {}).get('past_before'))
    if v is not None:
        return v
    down, _ = f.store()
    before = [number(r.get('cache_past_bound')) for r in rows
              if down is not None and r['t'] < down and number(r.get('cache_past_bound')) is not None]
    if before:
        return before[-1]
    return number((f.status('s0') or {}).get('cache_past_bound'))


def judge_past_bound(rows, f, bound, size, work):
    if absent(rows, 'cache_past_bound'):
        return waiting('past_bound', ['cache_past_bound'])
    dr = down_rows(rows, f)
    if dr is None:
        return 'past_bound', 'ERROR', 'store.tsv says the store never went down'
    base = past_base(rows, f, work)
    if base is None:
        return 'past_bound', 'ERROR', 'no read of cache_past_bound before the store went down'
    rose = [r for r in dr if (number(r.get('cache_past_bound')) or 0) > base]
    if rose:
        return 'past_bound', 'ok', (f'cache_past_bound {rose[0]["cache_past_bound"]} at {rose[0]["ms"]}, {base} before '
                                    f'the store went down: the fallback entered during the outage')
    over = premise(dr, bound, size)
    held = (work or {}).get('ended') == 'stall' or f.text('lost.txt') is not None
    if over or held:
        why = []
        if over:
            why.append(f'cache_since_cut {over[0]["cache_since_cut"]} above the share at {over[0]["ms"]}, the store down')
        if held:
            why.append('the writer was held')
        return 'past_bound', 'FAILED', (f'cache_past_bound never above {base} (its read before the outage) in the '
                                        f'{len(dr)} polls of the outage, with {" and ".join(why)}')
    return 'past_bound', 'ERROR', (f'cache_past_bound never above {base} in the {len(dr)} polls of the outage, and none '
                                   'saw cache_since_cut above the share: the rig did not take the regions there')


def judge_overshoot(rows, f, bound, size, work):
    if not rows:
        return 'overshoot', 'ERROR', 'no poll'
    miss = absent(rows, 'cache_overshoot', 'cache_overshoot_max')
    if miss:
        return waiting('overshoot', miss)
    bad, prev_max = [], None
    for r in rows:
        o, m = number(r.get('cache_overshoot')), number(r.get('cache_overshoot_max'))
        if o is None or m is None:
            continue
        if o > m:
            bad.append(f'{r["ms"]}: overshoot {o} above its most {m}')
        if prev_max is not None and m < prev_max:
            bad.append(f'{r["ms"]}: the most {m} fell from {prev_max}')
        prev_max = m
    if bad:
        return 'overshoot', 'FAILED', f'{len(bad)} polls: {"; ".join(bad[:4])}'
    dr = down_rows(rows, f)
    if dr is None:
        return 'overshoot', 'ERROR', 'store.tsv says the store never went down'
    seen = [r for r in dr if (number(r.get('cache_overshoot')) or 0) > 0]
    most = last_num(rows, f, 'cache_overshoot_max') or 0
    if seen:
        return 'overshoot', 'ok', (f'{len(seen)} polls of the outage with cache_overshoot above 0, the first at '
                                   f'{seen[0]["ms"]}; every poll under its most; the most {most}')
    entered = judge_past_bound(rows, f, bound, size, work)[1] == 'ok'
    over = premise(dr, bound, size)
    if entered:
        return 'overshoot', 'FAILED', 'the fallback entered in the outage and no poll of it saw cache_overshoot above 0'
    if over:
        return 'overshoot', 'FAILED', (f'no poll of the outage saw cache_overshoot above 0, with cache_since_cut '
                                       f'{over[0]["cache_since_cut"]} above the share at {over[0]["ms"]}: no fallback')
    return 'overshoot', 'ERROR', ('no poll of the outage saw cache_overshoot above 0 or cache_since_cut above the share: '
                                  'the rig did not take the volume there')


def judge_since_cut_rises(rows, f, bound, size):
    if absent(rows, 'cache_since_cut'):
        return waiting('since_cut_rises', ['cache_since_cut'])
    dr = down_rows(rows, f)
    if dr is None:
        return 'since_cut_rises', 'ERROR', 'store.tsv says the store never went down'
    have = [r for r in dr if number(r.get('cache_since_cut')) is not None]
    if len(have) < 2:
        return 'since_cut_rises', 'ERROR', f'{len(have)} polls with cache_since_cut while the store was down'
    up = [r['ms'] for a, r in zip(have, have[1:])
          if number(r.get('uploaded')) is not None and number(a.get('uploaded')) is not None
          and number(r.get('uploaded')) > number(a.get('uploaded'))]
    if up:
        return 'since_cut_rises', 'ERROR', f'`uploaded` rose at {up[0]} with the store down: the store was not down'
    fell = [(r['ms'], a['cache_since_cut'], r['cache_since_cut']) for a, r in zip(have, have[1:])
            if number(r['cache_since_cut']) < number(a['cache_since_cut'])]
    first, last = number(have[0]['cache_since_cut']), number(have[-1]['cache_since_cut'])
    if fell:
        return 'since_cut_rises', 'FAILED', ('cache_since_cut fell with nothing committed: '
                                             + ' '.join(f'{ms}:{a}>{b}' for ms, a, b in fell[:4]))
    above = sum(1 for r in have if counted(r) and number(r['cache_since_cut']) > share_of(bound, counted(r)[2], size))
    return 'since_cut_rises', 'ok', (f'{len(have)} polls with the store down, from {first} to {last}, never falling; '
                                     f'{above} above the share')


def complete(r):
    """A poll with the whole count (image, copies, state) and cache_writes_held: one that can show a recovery."""
    return counted(r) is not None and number(r.get('cache_writes_held')) is not None


def back_poll(rows, f, bound):
    """The first poll after the store's return with cache_overshoot 0, used at or under the bound and no write
    held. A poll without the whole count or the held count shows nothing and is skipped."""
    _, up = f.store()
    if up is None:
        return None
    for r in rows:
        if r['t'] < up or not complete(r):
            continue
        if r.get('cache_overshoot') == '0' and counted(r)[0] <= bound and not is_held(r):
            return r
    return None


def judge_recovery(rows, f, bound):
    if absent(rows, 'cache_overshoot'):
        return waiting('recovery', ['cache_overshoot'])
    _, up = f.store()
    if up is None:
        return 'recovery', 'ERROR', 'store.tsv says the store never came back'
    limit = recover_ms(f)
    r = back_poll(rows, f, bound)
    if r is not None:
        d = r['t'] - up
        if d > limit:
            return 'recovery', 'FAILED', (f'used at or under the bound with no write held {d} ms after the store\'s '
                                          f'return, past the limit of {limit} ms')
        return 'recovery', 'ok', (f'used at or under the bound with no write held {d} ms after the store\'s return '
                                  f'(limit {limit} ms)')
    b = f.table('back.tsv') or {}
    ms, used = number(b.get('ms')), number(b.get('used'))
    if ms is not None and used is not None and used <= bound and ms <= limit:
        return 'recovery', 'ok', (f'no poll saw it, back.tsv: no overshoot, used {used} at or under the bound and no '
                                  f'write held {ms} ms after the store\'s return (limit {limit} ms)')
    if not any(r['t'] >= up and complete(r) for r in rows):
        return 'recovery', 'ERROR', ('no poll after the store\'s return has the whole count (cache_used_image, '
                                     'cache_used_copies, cache_used_state) and cache_writes_held, and back.tsv shows no '
                                     'return: nothing to judge the recovery on')
    return 'recovery', 'FAILED', (f'no poll with cache_overshoot 0, used at or under the bound and no write held '
                                  f'within {limit} ms of the store\'s return; back.tsv: {b.get("seconds", "missing")} s '
                                  f'(its own limit {b.get("limit", "missing")} s)')


def info_backoff(rows, f, bound):
    down, up = f.store()
    if down is None:
        return 'backoff', 'INFO', 'the store never went down'
    r = back_poll(rows, f, bound)
    end = r['t'] if r is not None else None
    rs = [x for x in rows if x['t'] >= down and (end is None or x['t'] <= end)]
    states = []
    for x in rs:
        w = x.get('upload_state', '-')
        if not states or states[-1] != w:
            states.append(w)
    waits = [number(x.get('upload_wait_ms')) for x in rs if number(x.get('upload_wait_ms')) is not None]
    errs = [number(x.get('upload_errors')) for x in rs if number(x.get('upload_errors')) is not None]
    at_up = [number(x.get('upload_wait_ms')) for x in rs if up is not None and x['t'] <= up
             and x.get('upload_state') == 'backoff' and number(x.get('upload_wait_ms')) is not None]
    return 'backoff', 'INFO', (f'from the down to the recovery: the uploader\'s states {" ".join(states[:12]) or "unread"}; '
                               f'the longest wait {max(waits) if waits else "unread"} ms, the wait at the return '
                               f'{at_up[-1] if at_up else "none"} ms; upload_errors '
                               f'{(max(errs) - min(errs)) if errs else "unread"} in the window; the outage '
                               f'{(up - down) if up is not None else "unended"} ms')


def since_most(rows, f, bound, size):
    st = f.status('s0') or {}
    floor = number(st.get('cache_floor'))
    state = number(st.get('cache_used_state'))
    share = share_of(bound, state, size) if state is not None else None
    said = (f'cache_floor F {floor if floor is not None else "missing"}, the share {share}, the most '
            f'cache_since_cut {last_num(rows, f, "cache_since_cut")}, cache_past_bound '
            f'{last_num(rows, f, "cache_past_bound")}, cache_overshoot_max {last_num(rows, f, "cache_overshoot_max")}')
    if floor:
        o = last_num(rows, f, 'cache_overshoot_max') or 0
        s = last_num(rows, f, 'cache_since_cut') or 0
        said += f'; against F: the overshoot {o / floor:.2f} F, the since-cut regions {s / floor:.2f} F'
    return 'since_most', 'INFO', said


# --- INFO. ---

def bound_terms(f, bound, least, size):
    st = f.status('s0') or {}
    state = number(st.get('cache_used_state'))
    said = (f'bound {bound} (the least {least} + {bound - least}), the copies\' term {uc.copies_bound(size)}, '
            f'the state at s0 {state if state is not None else "missing"}, cache_floor {st.get("cache_floor", "missing")}, '
            f'zfs_dirty_data_max at create {f.word("dirty.txt")} and at serve {f.word("dirty-serve.txt")}')
    if state is not None:
        said += f', the share {share_of(bound, state, size)}'
    return 'bound_terms', 'INFO', said


def figures(rows, bound, size):
    c = [(counted(r), r) for r in rows if counted(r)]
    if not c:
        return 'figures', 'INFO', 'no poll with the count'
    held = [r for _, r in c if is_held(r)]
    said = {
        'polls': len(rows),
        'share_min': min(share_of(bound, x[2], size) for x, _ in c),
        'used_max': max(x[0] for x, _ in c),
        'image_max': max(x[1] for x, _ in c),
        'copies_max': max(number(r.get('cache_used_copies')) or 0 for _, r in c),
        'since_cut_max': max((number(r.get('cache_since_cut')) or 0) for _, r in c),
        'overshoot_max': max((number(r.get('cache_overshoot_max')) or 0) for _, r in c),
        'past_bound': max((number(r.get('cache_past_bound')) or 0) for _, r in c),
        'writes_held_max': max((number(r.get('cache_writes_held_max')) or 0) for _, r in c),
        'held_polls': len(held),
        'bound_polls': sum(1 for _, r in c if is_bound(r)),
        'held_oldest_ms_max': max((number(r.get('cache_held_oldest_ms')) or 0) for _, r in c),
        'evicted': max((number(r.get('cache_evicted')) or 0) for _, r in c),
        'passes': max((number(r.get('cache_passes')) or 0) for _, r in c),
        'reads_waiting_max': max((number(r.get('cache_reads_waiting')) or 0) for _, r in c),
        'upload_eviction': '/'.join(sorted({r.get('upload_eviction', '-') for _, r in c})),
    }
    ages = sorted(number(r.get('cache_held_oldest_ms')) or 0 for r in held)
    if ages:
        said['held_oldest_ms_median'] = ages[len(ages) // 2]
    return 'figures', 'INFO', ', '.join(f'{k} {v}' for k, v in said.items())


def zed_info(f):
    t = f.text('zed.txt')
    if t is None:
        return 'zed', 'INFO', 'no zed.txt'
    rows = [ln.split('\t', 1) for ln in t.splitlines() if '\t' in ln]
    settings = [v for k, v in rows if k in ('zio_slow_io_ms', 'vdev')]
    states = [v for k, v in rows if k == 'state']
    events = [v for k, v in rows if k == 'event']
    classes = sorted({e.split()[-1] for e in events if e.strip() and not e.startswith('TIME')})
    return 'zed', 'INFO', (f'zio_slow_io_ms {next((v for k, v in rows if k == "zio_slow_io_ms"), "missing")}; '
                           f'{"; ".join(s for s in settings[1:5])}; vdev state {", ".join(states) or "missing"}; '
                           f'{len(events)} event lines, classes {" ".join(classes[:8]) or "none"}')


# --- The course's pins. ---

def judge_pins(f, rep, name):
    family = FAMILY[name]
    STATUS_KEYS.clear()
    for label in ('s0', 's2', 'work', 'end', 'rest'):
        STATUS_KEYS.update((f.status(label) or {}).keys())
    for pin, why in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        rep.put(f'course_{pin}', 'FAILED', why)
    size = f.num('size.txt')
    if size is None:
        raise RigError('size.txt holds no number')
    bound, least = f.num('bound.txt'), f.num('least.txt')
    if bound is None or least is None:
        raise RigError('no bound.txt or least.txt: the course made no volume')
    if family == 'floor' and bound != least:
        raise RigError(f'cfloor\'s bound {bound} is not the least {least}')
    rep.put(*judge_start(f, bound, '1' if COURSES[name] == 'no-fallback' else '0'))
    rep.put(*bound_terms(f, bound, least, size))
    rows = f.poll()
    if rows is None:
        raise RigError('no poll.tsv')
    work = f.table('work.tsv')
    lost = f.text('lost.txt') is not None
    rep.put(*judge_workload(work, family))
    rep.put(*judge_sync(f))
    rep.put(*judge_not_failed(rows, f, family))
    rep.put(*judge_first_commit(work))
    rep.put(*judge_hold_words(served(rows, f)))
    rep.put(*judge_hold_held(served(rows, f)))
    rep.put(*judge_held_short(rows, hold_limit(f, family)))
    rep.put(*judge_held_age(rows))
    if family == 'hold':
        rep.put(*judge_premise(rows, f))
        rep.put(*info_start_check(f))
        rep.put(*info_fill(f))
        rep.put(*info_outage(rows, f))
        rep.put(*info_copies(rows, size))
        rep.put(*judge_held_by_bound(rows, f))
        rep.put(*judge_volume_failed(rows, f))
        rep.put(*info_held_seen(rows))
        if not lost:
            rep.put(*judge_wake(rows, f))
        rep.put(*info_past(f))
    else:
        rep.put(*judge_past_bound(rows, f, bound, size, work))
        rep.put(*judge_overshoot(rows, f, bound, size, work))
        rep.put(*since_most(rows, f, bound, size))
    rep.put(*judge_since_cut_rises(rows, f, bound, size))
    if not lost:
        rep.put(*judge_recovery(rows, f, bound))
    rep.put(*info_backoff(rows, f, bound))
    rep.put(*figures(rows, bound, size))
    if lost:
        r = f.table('rescue.tsv') or {}
        rep.put('rescue', 'INFO', (f'the course lost: a serve with no plant took the device over: ready '
                                   f'{r.get("ready", "missing")}, the export {r.get("export", "missing")}'))
        return
    rep.put(*zed_info(f))
    rep.put(*judge_writer_err(f))
    rep.put(*rename(uc.judge_pool(f.text('pool-status.txt')), 'pool_clean'))
    rep.put(*judge_digests(f))
    rep.put(*judge_seed(f))
    rep.put(*judge_scrub(f))
    rep.put(*rename(uc.judge_pool(f.text('scrub-status.txt')), 'pool_clean_read'))
    rep.put(*judge_overshoot_rest(f))


def rename(line, key):
    return (key,) + tuple(line[1:])


def judge_control(kind, lines):
    """The control's line from the pins judged under the plant."""
    key = CTL[kind]
    hb = next((v for k, v, _ in lines.lines if k == 'held_by_bound'), None)
    if kind == 'no-wake':
        if hb == 'WAITING':
            return key, 'WAITING', f'--plant {kind}: held_by_bound WAITING, this daemon\'s status has not the key'
        if hb != 'ok':
            return key, 'ERROR', (f'--plant {kind}: held_by_bound {hb or "not judged"}: the pass reached no write held '
                                  'by the bound, so the control shows nothing either way')
    caught = [k for k, v, _ in lines.lines if v == 'FAILED' and k in EXPECTED[kind]]
    if caught:
        return key, 'ok', f'--plant {kind} caught by {" ".join(caught)}'
    wait = [k for k, v, _ in lines.lines if v == 'WAITING' and k in EXPECTED[kind]]
    if wait:
        return key, 'WAITING', f'--plant {kind}: {" ".join(wait)} WAITING, this daemon\'s status has not the keys'
    if kind == 'hold-error':
        if hb == 'WAITING':
            return key, 'WAITING', f'--plant {kind}: held_by_bound WAITING, this daemon\'s status has not the key'
        if hb == 'ok':
            return key, 'FAILED', (f'--plant {kind}: a write was held by the bound and nothing failed: the hold was '
                                   'not replaced by a failure')
        return key, 'ERROR', (f'--plant {kind}: no write held and nothing failed (held_by_bound {hb or "not judged"}): '
                              'the pass did not reach the case, the control shows nothing either way')
    errors = [k for k, v, _ in lines.lines if v == 'ERROR']
    if errors:
        return key, 'ERROR', (f'--plant {kind} caught by none of {" ".join(EXPECTED[kind])}, and {" ".join(errors)} '
                              'read ERROR: the rig failed, the control shows nothing either way')
    return key, 'FAILED', f'--plant {kind} caught by none of {" ".join(EXPECTED[kind])}: the course does not see it'


def judge(name, rdir, rep):
    kind = COURSES[name]
    f = Facts(rdir)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/h: the course left nothing')
    k = f.word('kind.txt')
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    fam = f.word('family.txt')
    if fam != FAMILY[name]:
        raise RigError(f'family.txt says {fam!r}, not {FAMILY[name]}')
    plant = f.word('plant.txt')
    if kind == 'plain':
        if plant != 'none':
            raise RigError(f'plant.txt says {plant!r} for a course with no plant')
        lines = Lines()
        judge_pins(f, lines, name)
        for line in lines.lines:
            rep.put(*line)
        return
    if plant == f'missing {kind}':
        rep.put(CTL[kind], 'WAITING', f'this skyzfsd\'s help offers no --plant {kind}')
        return
    if plant != kind:
        raise RigError(f'plant.txt says {plant!r}, not {kind}')
    lines = Lines()
    judge_pins(f, lines, name)
    for key, verdict, detail in lines.lines:
        rep.put(key, verdict if verdict in ('ERROR', 'WAITING') else 'INFO',
                f'(under --plant {kind}) {verdict}: {cc.flat(detail)}')
    rep.put(*judge_control(kind, lines))


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-hold-record.sh: {name}')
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
