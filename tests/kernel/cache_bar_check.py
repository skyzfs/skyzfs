#!/usr/bin/env python3
"""The cache rig's course cbar (M3.8; docs/skyzfs-m3-notes.md, N3's
"Scrub", "M3.8: design note", item 6, step 6 (the bar) and step 6b as
built in #264 (the scrub's pass-through, status v26), and the rig plan,
item 7, "Barred commands"): a person's `zpool scrub` through the agent
refused while the volume's daemon holds a write at its bound; the same
scrub, once the hold has ended, told to the daemon and passed through;
the pass-through's end 90 s after the one `yes`; and a scrub issued
directly, not told, as the course's control.

Usage: cache_bar_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for cbar. What the
course recorded is in DIR/s (cache-bar-record.sh says each file). The
lines, each `KEY VERDICT DETAIL`, go to DIR/results.tsv. A file the
course should have left and did not is ERROR (the rig's), never a pass.

Times are the rig's clock in ms (the poller's `ms`, the course's
start_ms and end_ms). A poll's `ms` is taken before its status is read,
and a status may say a change up to LAG_MS late on an idle device
(#264: the status is written when the store's figures are posted), so
each window below allows for both. Serve 2's polls are those whose
`pid` is serve 2's (work.tsv serve2_pid): a status file serve 1 left is
not serve 2's.

The lines:
- hooks: WAITING where the daemon's help offers no `--plant no-evict` or
  the agent's no `zpool` (hooks.txt), and then no other line.
- status_version (INFO): serve 2's.
- hold: serve 1 (under `--plant no-evict`) held a write at its bound
  (hold.tsv); ERROR where no write was held within the course's limit
  (the bar was not exercised); WAITING where no status has
  cache_writes_held.
- refused: the person's `skyzfs-agent zpool ... -- scrub POOL` during
  the hold ended BARRED_EXIT (13) and said REFUSED on standard error;
  FAILED where it ran (0), said otherwise, or had not ended
  AGENT_LIMIT_S on (a refusal comes from the status, at once), ERROR
  where it ran but the status read after it says no write was held then
  (the hold had ended).
- nothing_run: `zpool status -p` after the refusal shows no scrub in
  progress and the same scan line as before it (a scrub of this pool
  ends within a second, so one begun reads `scrub repaired ...`); FAILED
  where either differs, ERROR where a status did not return or the one
  before already showed a scrub in progress.
- lifted: serve 2 (no plant), which took the device over at the bound,
  let the held writes go (#257): lifted.tsv names when no write was held
  any more, in an answer of serve 2's pid. FAILED where serve 2 answered (its pid, cache_writes_held a
  number) and still held writes at the limit; ERROR where it did not
  answer or the last answer was not its own (the lead's ruling on #265).
- scrub_run: the same command once lifted ended 0, and `zpool wait -t
  scrub` ended 0; FAILED where it was refused with no write held, ended
  another way, or the scrub had not ended BAR_SCRUB_S on; ERROR where
  the hold was never lifted.
- tell: the agent said nothing on standard error (NOT_TOLD: the daemon
  did not take `scrub running=yes`); ERROR where the agent's scrub did
  not end 0 (no tell to judge).
- told: some poll of serve 2 from the tell's end to before the expiry
  can be (start_ms + EXPIRES_MS) reads cache_scrub 1, and every poll
  from LAG_MS after the tell's end to then reads cache_scrub 1 and
  cache_scrub_expired 0 (a person's scrub is told once, so nothing ends
  it earlier); ERROR where no poll is in that window.
- passed: cache_passed after the expiry (status-expired.txt) above its
  value before the tell (status-pre-told.txt): the scrub missed (the
  seed's blocks were never read through the volume) and each miss was
  passed through.
- not_stored: cache_filled before the tell (status-pre-told.txt) is the
  baseline; every poll of serve 2 from the tell on that reads cache_scrub
  1 and cache_scrub_expired 0, and status-expired.txt where the scrub
  ended before its 90 s (nothing reads between), read it: a miss during
  the pass-through is not filled. The baseline is taken before the tell
  because a scrub that ends within a second does all its I/O before the
  first poll that reads 1 (#265's review, B1). ERROR where a figure is
  missing or no poll reads cache_scrub 1.
- expired: every poll of serve 2 from end_ms + EXPIRES_MS + LAG_MS +
  SLACK_MS on reads cache_scrub 0 and cache_scrub_expired 1, and the
  last status (rest, else end, else the last poll) cache_scrub_expired
  1: one `yes`, one expiry; ERROR where no poll is that late.
- expiry_said: serve 2's standard error (serve-2.log) has exactly one
  line that begins with EXPIRY_LINE, and it ends `(cache_scrub_expired
  1)`.
- scrub_clean: `zpool status -p` after the told scrub says it repaired
  nothing with 0 errors: every block passed through checked by ZFS.
- seed_digests: the seed's last snapshot's files, read back after the
  expiry, as the seed held them.
- refetched (INFO): cache_filled's rise over that read-back (the blocks
  the scrub passed through are fetched again, now stored).
- ctl_told, ctl_passed (INFO): told's and passed's tests over the
  control's scrub, issued directly and never told: from its start to
  LAG_MS + SLACK_MS after its end, a poll reading cache_scrub 1 (none
  expected; no poll with the key there is the premise's ERROR), and cache_passed's rise from status-pre-untold.txt to
  status-untold-after.txt (none expected).
- ctl_untold: CAUGHT where each pin of EXPECTED['ctl'] reads FAILED
  under the control (a scrub not told is not passed through: the
  course's pins tell one from the other); FAILED where one does not;
  ERROR where the control's premise does not hold (its scrub did not
  run or end, cache_scrub was not 0 at its start, or cache_filled did
  not rise over it: nothing was absent, and the control shows nothing).
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

The pins that read status v26's keys (cache_scrub, cache_passed,
cache_scrub_expired; #264) are WAITING where no poll of serve 2 has
them or serve 2's status_version is under 26 (a daemon_ref from before
#264, whose `status` prints no such key; a reader of v26 prints them as
0 for an older file, which is no evidence either way), never FAILED. A
course with no poll of serve 2 at all is the rig's ERROR: no evidence
is not an older daemon.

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
import cache_evict_check as ec  # noqa: E402
import cache_under_check as uc  # noqa: E402

RigError = cc.RigError
NOT_BUILT = uc.NOT_BUILT

COURSES = ('cbar',)
# --- The daemon's and the agent's words (#258, #264). Fix them here and
# in cache-bar-record.sh together. ---
PLANT = 'no-evict'
AGENT_USAGE = 'skyzfs-agent zpool'
BARRED_EXIT = 13
AGENT_LIMIT_S = 120
# hold.rs's why_barred, as program.rs's zpool says it.
REFUSED = 'skyzfs-agent: `zpool scrub` on {pool} is barred: '
# admin.rs's not_passed.
NOT_TOLD = 'the daemon was not told that a scrub of '
# serve.rs's scrub_turn, as say() writes it.
EXPIRY_LINE = 'skyzfsd: the scrub\'s pass-through ended: no `scrub running=yes` came for 90 s'
EXPIRY_END = '(cache_scrub_expired 1)'
# inplace/cache.rs's SCRUB_EXPIRES.
EXPIRES_MS = 90_000
# How late the status may say a scrub's state (the lead, on #264's
# merge: cache_scrub can read 1 for up to 20 s after the pass-through
# ends on an idle device), and the poller's period and a read's time.
LAG_MS = 20_000
SLACK_MS = 2_000
STATUS_VERSION = 26
SCRUB_KEYS = ('cache_scrub', 'cache_passed', 'cache_scrub_expired')
V26 = 'the status keys cache_scrub, cache_passed and cache_scrub_expired (status v26, #264)'
# The pins that read what a daemon from before #264 does not have: WAITING only while it is missing.
WAITING = {
    'hold': 'the status key cache_writes_held (status v24, M3.8 step 2)',
    'tell': 'the control request `scrub running=yes` taken (#264)',
    'told': V26,
    'passed': V26,
    'not_stored': V26,
    'expired': V26,
    'expiry_said': V26,
    'ctl_untold': V26,
}
# The pins an untold scrub must make FAILED, each of them.
EXPECTED = {'ctl': ('told', 'passed')}
CTL_KEY = 'ctl_untold'
SCRUB_OK = ec.SCRUB_OK


class Facts(ec.Facts):
    """What the course left in DIR/s."""

    def __init__(self, rdir):
        super().__init__(rdir)
        self.cdir = os.path.join(rdir, 's')

    def tsv(self, fn):
        t = self.text(fn)
        if t is None:
            return None
        return dict(ln.split('\t', 1) for ln in t.splitlines() if '\t' in ln)

    def rdir_text(self, fn):
        return cc.text(self.rdir, fn, must=False)


def num(v):
    return ec.number(v)


def serve2_rows(f):
    """serve 2's polls, by its pid, in time order; None where there is no poll or no pid."""
    rows, work = f.poll(), f.tsv('work.tsv')
    if rows is None or work is None or not (work.get('serve2_pid') or '').isdigit():
        return None
    pid = work['serve2_pid']
    return sorted((r for r in rows if r.get('pid') == pid), key=lambda r: r['ms'])


def has_v26(rows):
    """Whether serve 2's polls show status v26's keys."""
    return any(all(k in r for k in SCRUB_KEYS) and (num(r.get('status_version')) or 0) >= STATUS_VERSION
               for r in rows)


def times(f, label):
    """LABEL.tsv's start_ms and end_ms, or a RigError."""
    t = f.tsv(f'{label}.tsv')
    if t is None:
        raise RigError(f'no {label}.tsv')
    a, b = num(t.get('start_ms')), num(t.get('end_ms'))
    if a is None or b is None or b < a:
        raise RigError(f'{label}.tsv: no start_ms and end_ms in order: {t}')
    return t, a, b


# --- The bar. ---

def judge_hold(f):
    t = f.tsv('hold.tsv')
    if t is None:
        return 'hold', 'ERROR', 'no hold.tsv: the course did not reach the writer'
    if (t.get('ms') or '').isdigit():
        return 'hold', 'ok', f'{t.get("held")} writes held {t.get("seconds")} s after the writer began'
    rows = f.poll() or []
    if not any('cache_writes_held' in r for r in rows):
        return 'hold', NOT_BUILT, 'no status of the course has cache_writes_held'
    return 'hold', 'ERROR', (f'no write was held in {t.get("seconds")} s under --plant {PLANT} '
                             f'({cc.flat(f.text("writer.log") or "")[:80]}): the bar was not exercised')


def judge_refused(f, held):
    if not held:
        return 'refused', 'ERROR', 'no write was held: the bar was not exercised'
    pool = (f.text('pool.txt') or '').strip()
    t, rc, err = f.tsv('refused.tsv'), (f.text('refused.rc') or '').strip(), f.text('refused.err')
    if t is None or not rc or err is None or not pool:
        return 'refused', 'ERROR', 'no refused.tsv, refused.rc, refused.err or pool.txt'
    first = (err.splitlines() or [''])[0]
    want = REFUSED.format(pool=pool)
    if rc == str(BARRED_EXIT) and first.startswith(want):
        return 'refused', 'ok', f'exit {rc}: {cc.flat(first)[:240]}'
    if rc == '124':
        return 'refused', 'FAILED', (f'the agent had not ended {AGENT_LIMIT_S} s on, with a write held: a refusal '
                                     'is at once')
    st = f.status('refused')
    after = None if st is None else num(st.get('cache_writes_held'))
    if rc == '0' and after == 0:
        return 'refused', 'ERROR', ('the scrub ran, but the status read after it says no write was held: the hold '
                                    'had ended, the bar was not exercised')
    return 'refused', 'FAILED', (f'with {after} writes held after it, the agent ended {rc}, not {BARRED_EXIT} with '
                                 f'`{want}...`: {cc.flat(err)[:240]}')


SCRUBBING = re.compile(r'scan:\s+scrub in progress')


def scan_of(text):
    m = re.search(r'scan:.*', text or '')
    return m.group(0).strip() if m else None


def judge_nothing_run(f, held):
    """The scan line after the refusal: no scrub in progress, and none since the one before (a scrub of this
    pool takes under a second, so one begun and ended reads `scrub repaired ...`; #265's review)."""
    if not held:
        return 'nothing_run', 'ERROR', 'no write was held: the bar was not exercised'
    before, rcb = f.text('pool-before.txt'), (f.text('pool-before.rc') or '').strip()
    after, rca = f.text('pool-after.txt'), (f.text('pool-after.rc') or '').strip()
    if after is None or not rca or before is None or not rcb:
        return 'nothing_run', 'ERROR', 'no pool-before.txt, pool-before.rc, pool-after.txt or pool-after.rc'
    if rcb != '0' or rca != '0':
        return 'nothing_run', 'ERROR', (f'zpool status before and after the refusal ended {rcb} and {rca}: '
                                        f'{cc.flat(after)[:200]}')
    if SCRUBBING.search(before):
        return 'nothing_run', 'ERROR', 'a scrub was in progress before the refusal already: nothing to tell'
    sb, sa = scan_of(before), scan_of(after)
    if SCRUBBING.search(after):
        return 'nothing_run', 'FAILED', f'a scrub began during the hold: {sa}'
    if sa != sb:
        return 'nothing_run', 'FAILED', f'the scan line changed over the refusal: {sb or "none"}, then {sa}'
    return 'nothing_run', 'ok', f'the scan line as before: {sa or "none"}'


# --- The pass-through. ---

def judge_lifted(f):
    """lifted: FAILED only where serve 2 was reached and answered, and still held writes at the limit (a
    verdict against the daemon); ERROR where serve 2 did not answer, or the answers were not serve 2's (the
    case was not reached: the rig's). The lead's ruling on #265."""
    t, work = f.tsv('lifted.tsv'), f.tsv('work.tsv')
    if t is None:
        return 'lifted', 'ERROR', 'no lifted.tsv: the course did not reach the take-over\'s end'
    pid2 = (work or {}).get('serve2_pid') or ''
    answered, pid, held = num(t.get('answered')), t.get('pid') or '', num(t.get('held'))
    if not pid2.isdigit():
        return 'lifted', 'ERROR', 'no serve2_pid in work.tsv: serve 2 was not reached'
    if (t.get('ms') or '').isdigit():
        if pid != pid2 or held != 0:
            return 'lifted', 'ERROR', (f'lifted.tsv names a time, but its answer was pid {pid or "none"}\'s with '
                                       f'{t.get("held")} held, not serve 2\'s ({pid2}) with 0')
        return 'lifted', 'ok', f'no write held {t.get("seconds")} s after serve 2 (pid {pid2}) took the device over'
    if not answered or held is None:
        return 'lifted', 'ERROR', (f'serve 2 (pid {pid2}) gave no status with cache_writes_held in '
                                   f'{t.get("seconds")} s: it did not answer, the case was not reached')
    if pid != pid2:
        return 'lifted', 'ERROR', (f'the last status that answered was pid {pid or "none"}\'s, not serve 2\'s '
                                   f'({pid2}): serve 2 did not answer, the case was not reached')
    return 'lifted', 'FAILED', (f'serve 2 (no plant, pid {pid2}) answered {answered} times and still held {held} '
                                f'writes {t.get("seconds")} s after it took the device over at the bound (#257: it '
                                'lets them go past the bound)')


def judge_scrub_run(f, lifted_ok):
    t, rc = f.tsv('scrub-told.tsv'), (f.text('scrub-told.rc') or '').strip()
    if t is None or not rc:
        return 'scrub_run', 'ERROR', 'no scrub-told.tsv or scrub-told.rc'
    err = cc.flat(f.text('scrub-told.err') or '')[:240]
    if rc == str(BARRED_EXIT):
        if not lifted_ok:
            return 'scrub_run', 'ERROR', f'refused with writes still held (lifted): {err}'
        return 'scrub_run', 'FAILED', f'refused, exit {rc}, with no write held: {err}'
    if rc != '0':
        return 'scrub_run', 'FAILED', f'the agent\'s zpool scrub ended {rc}: {err}'
    w = (t.get('wait_rc') or '').strip()
    if w == '124':
        return 'scrub_run', 'FAILED', 'the scrub had not ended within the course\'s limit (zpool wait -t scrub)'
    if w != '0':
        out = cc.flat(f.text('scrub-told-wait.out') or '')[:200]
        return 'scrub_run', 'ERROR', f'zpool wait -t scrub ended {w}: {out}'
    a, e = num(t.get('start_ms')), num(t.get('scrubbed_ms'))
    took = '' if a is None or e is None else f', the scrub ended {(e - a) / 1000:.0f} s after the tell'
    return 'scrub_run', 'ok', f'exit 0{took}'


def judge_tell(f, v26):
    err, rc = f.text('scrub-told.err'), (f.text('scrub-told.rc') or '').strip()
    if err is None or not rc:
        return 'tell', 'ERROR', 'no scrub-told.err or scrub-told.rc'
    if rc != '0':
        return 'tell', 'ERROR', f'the agent\'s scrub ended {rc}: no tell to judge (scrub_run says why)'
    said = [ln for ln in err.splitlines() if NOT_TOLD in ln]
    if not said:
        return 'tell', 'ok', 'the daemon took `scrub running=yes`'
    if not v26:
        return 'tell', NOT_BUILT, cc.flat(said[0])[:240]
    return 'tell', 'FAILED', cc.flat(said[0])[:240]


def scrub_seen(rows, a, b, lag=True):
    """told's test over the rows: (verdict, detail), for a tell begun at A and ended at B."""
    window = [r for r in rows if r['ms'] >= b and r['ms'] + SLACK_MS < a + EXPIRES_MS]
    if not window:
        return 'ERROR', f'no poll of serve 2 from {b} to {a + EXPIRES_MS - SLACK_MS}'
    on = [r for r in window if r.get('cache_scrub') == '1']
    if not on:
        return 'FAILED', (f'no poll of {len(window)} from the tell\'s end to before its expiry reads cache_scrub 1: '
                          'the scrub was not passed through')
    if lag:
        early = [r for r in window if r['ms'] >= b + LAG_MS
                 and (r.get('cache_scrub') != '1' or r.get('cache_scrub_expired') != '0')]
        if early:
            r = early[0]
            return 'FAILED', (f'{(r["ms"] - a) / 1000:.1f} s after the tell (before its 90 s, past the status\'s '
                              f'{LAG_MS // 1000} s): cache_scrub {r.get("cache_scrub")}, cache_scrub_expired '
                              f'{r.get("cache_scrub_expired")}: the pass-through ended early')
    return 'ok', (f'{len(on)} of {len(window)} polls from the tell\'s end to before its expiry read cache_scrub 1, '
                  f'the first {(on[0]["ms"] - a) / 1000:.1f} s after the tell')


def judge_told(rows, a, b):
    v, d = scrub_seen(rows, a, b)
    return 'told', v, d


def judge_passed(f, key='passed', before='pre-told', after='expired'):
    s0, s1 = f.status(before), f.status(after)
    if s0 is None or s1 is None:
        return key, 'ERROR', f'no status-{before}.txt or status-{after}.txt'
    p0, p1 = num(s0.get('cache_passed')), num(s1.get('cache_passed'))
    if p0 is None or p1 is None:
        return key, NOT_BUILT, f'cache_passed {s0.get("cache_passed")} then {s1.get("cache_passed")}'
    if p1 <= p0:
        return key, 'FAILED', f'cache_passed {p0} before the scrub and {p1} after: no miss was passed through'
    return key, 'ok', f'cache_passed {p0} before the scrub and {p1} after'


def judge_not_stored(f, rows, a):
    """not_stored: cache_filled of the status before the tell (status-pre-told.txt) is the baseline; every
    poll of serve 2 from the tell on that reads cache_scrub 1 and cache_scrub_expired 0, and the status after
    the expiry (where the scrub ended before its 90 s: nothing reads between), must read it. A told scrub that
    ends within a poll's second (run 49012771624) does all its I/O before the first poll that reads 1: the
    baseline is taken before the tell for that (#265's review, B1)."""
    st = f.status('pre-told')
    base = None if st is None else num(st.get('cache_filled'))
    if base is None:
        return 'not_stored', 'ERROR', 'no cache_filled in status-pre-told.txt: no baseline'
    on = [r for r in rows if r['ms'] >= a and r.get('cache_scrub') == '1' and r.get('cache_scrub_expired') == '0']
    if not on:
        return 'not_stored', 'ERROR', 'no poll of serve 2 from the tell on reads cache_scrub 1: nothing to judge'
    bad = [r for r in on if num(r.get('cache_filled')) is None]
    if bad:
        return 'not_stored', 'ERROR', f'a poll reading cache_scrub 1 at {bad[0]["ms"]} has no cache_filled number'
    moved = [r for r in on if num(r.get('cache_filled')) != base]
    if moved:
        r = moved[0]
        return 'not_stored', 'FAILED', (f'cache_filled {base} before the tell and {r.get("cache_filled")} '
                                        f'{(r["ms"] - a) / 1000:.1f} s after it, cache_scrub 1: a miss was stored '
                                        'during the pass-through')
    t = f.tsv('scrub-told.tsv') or {}
    done = num(t.get('scrubbed_ms'))
    said = f'cache_filled {base} before the tell and at {len(on)} polls reading cache_scrub 1'
    if done is None or done + SLACK_MS >= a + EXPIRES_MS:
        return 'not_stored', 'ok', f'{said} (the scrub ran past its 90 s: the status after the expiry not held)'
    ex = f.status('expired')
    after = None if ex is None else num(ex.get('cache_filled'))
    if after is None:
        return 'not_stored', 'ERROR', 'no cache_filled in status-expired.txt'
    if after != base:
        return 'not_stored', 'FAILED', (f'cache_filled {base} before the tell and {after} after the expiry, with '
                                        'nothing read between the scrub\'s end and then: a miss was stored')
    return 'not_stored', 'ok', f'{said}, and after the expiry'


def last_status(f, rows):
    for label in ('rest', 'end'):
        st = f.status(label)
        if st is not None and 'cache_scrub_expired' in st:
            return label, st
    return ('the last poll', rows[-1]) if rows else (None, None)


def judge_expired(f, rows, a, b):
    early = [r for r in rows if a <= r['ms'] and r['ms'] + SLACK_MS < a + EXPIRES_MS
             and r.get('cache_scrub_expired') not in ('0', None)]
    if early:
        r = early[0]
        return 'expired', 'FAILED', (f'cache_scrub_expired {r.get("cache_scrub_expired")} '
                                     f'{(r["ms"] - a) / 1000:.1f} s after the tell: an expiry before its 90 s')
    since = b + EXPIRES_MS + LAG_MS + SLACK_MS
    late = [r for r in rows if r['ms'] >= since]
    if not late:
        return 'expired', 'ERROR', f'no poll of serve 2 from {since} on: the course ended before the expiry was due'
    wrong = [r for r in late if r.get('cache_scrub') != '0' or r.get('cache_scrub_expired') != '1']
    if wrong:
        r = wrong[0]
        return 'expired', 'FAILED', (f'{(r["ms"] - b) / 1000:.1f} s after the tell\'s end: cache_scrub '
                                     f'{r.get("cache_scrub")}, cache_scrub_expired {r.get("cache_scrub_expired")}, '
                                     f'not 0 and 1 (the expiry is due at 90 s, the status {LAG_MS // 1000} s late at '
                                     'most)')
    label, st = last_status(f, rows)
    if st is None or st.get('cache_scrub_expired') != '1':
        return 'expired', 'FAILED', (f'cache_scrub_expired {None if st is None else st.get("cache_scrub_expired")} '
                                     f'at {label}, not 1: one `yes`, one expiry')
    first = [r for r in rows if r['ms'] >= b and r.get('cache_scrub') == '0']
    when = f', the first poll reading 0 {(first[0]["ms"] - a) / 1000:.1f} s after the tell' if first else ''
    return 'expired', 'ok', f'{len(late)} polls from {(since - b) // 1000} s after the tell\'s end read 0 and 1{when}'


def judge_expiry_said(f):
    log = f.rdir_text('serve-2.log')
    if log is None:
        return 'expiry_said', 'ERROR', 'no serve-2.log'
    said = [ln for ln in log.splitlines() if ln.startswith(EXPIRY_LINE)]
    if len(said) != 1:
        return 'expiry_said', 'FAILED', f'{len(said)} lines of the expiry on serve 2\'s standard error, not 1'
    if not said[0].rstrip().endswith(EXPIRY_END):
        return 'expiry_said', 'FAILED', f'the expiry\'s line does not end {EXPIRY_END}: {cc.flat(said[0])[:240]}'
    return 'expiry_said', 'ok', cc.flat(said[0])[:240]


def judge_scrub_clean(f):
    rc, st = (f.text('scrub-told-status.rc') or '').strip(), f.text('scrub-told-status.txt')
    if st is None or rc != '0':
        return 'scrub_clean', 'ERROR', f'zpool status after the scrub: rc {rc or "?"}'
    m = re.search(r'scan:.*', st)
    if not SCRUB_OK.search(st):
        scan = m.group(0) if m else 'no scan line'
        return 'scrub_clean', 'FAILED', f'the scrub did not repair nothing with 0 errors: {scan}'
    return 'scrub_clean', 'ok', m.group(0).strip()


def judge_refetched(f):
    s0, s1 = f.status('expired'), f.status('read')
    if s0 is None or s1 is None:
        return 'refetched', 'INFO', 'no status-expired.txt or status-read.txt'
    return 'refetched', 'INFO', (f'cache_filled {s0.get("cache_filled")} before the read-back, '
                                 f'{s1.get("cache_filled")} after')


# --- The control. ---

def control_lines(f, rows):
    """told's and passed's tests over the untold scrub -> ([(pin, verdict, detail)], premise error or None)."""
    t, rc = f.tsv('scrub-untold.tsv'), (f.text('scrub-untold.rc') or '').strip()
    if t is None or not rc:
        return [], 'no scrub-untold.tsv or scrub-untold.rc: the control did not run'
    if rc != '0' or t.get('wait_rc') != '0':
        err = cc.flat(f.text('scrub-untold.err') or '')[:200]
        return [], f'the untold scrub ended {rc}, its wait {t.get("wait_rc")}: {err}'
    a, e = num(t.get('start_ms')), num(t.get('scrubbed_ms'))
    if a is None or e is None:
        return [], f'scrub-untold.tsv has no start_ms or scrubbed_ms: {t}'
    s0, s1 = f.status('pre-untold'), f.status('untold-after')
    if s0 is None or s1 is None:
        return [], 'no status-pre-untold.txt or status-untold-after.txt'
    if s0.get('cache_scrub') != '0':
        return [], (f'cache_scrub {s0.get("cache_scrub")} at the control\'s start, not 0: its scrub would be passed '
                    'through')
    f0, f1 = num(s0.get('cache_filled')), num(s1.get('cache_filled'))
    if f0 is None or f1 is None or f1 <= f0:
        return [], (f'cache_filled {f0} then {f1} over the untold scrub: nothing was absent, and the control shows '
                    'nothing either way')
    window = [r for r in rows if a <= r['ms'] <= e + LAG_MS + SLACK_MS and 'cache_scrub' in r]
    if not window:
        return [], 'no poll of serve 2 with cache_scrub from the untold scrub\'s start to its end and the lag'
    on = [r for r in window if r.get('cache_scrub') == '1']
    told = ('told', 'FAILED' if not on else 'ok',
            f'{len(on)} of {len(window)} polls of the untold scrub read cache_scrub 1')
    passed = judge_passed(f, 'passed', 'pre-untold', 'untold-after')
    return [told, passed, ('filled', 'INFO', f'cache_filled {f0} then {f1}: the untold scrub\'s misses stored')], None


def judge_control(lines, premise):
    if premise is not None:
        return CTL_KEY, 'ERROR', premise
    if any(v == NOT_BUILT for _, v, _ in lines):
        return CTL_KEY, NOT_BUILT, 'cache_passed missing'
    caught = [k for k, v, _ in lines if v == 'FAILED' and k in EXPECTED['ctl']]
    if sorted(caught) == sorted(EXPECTED['ctl']):
        return CTL_KEY, 'CAUGHT', f'a scrub not told is not passed through: {" ".join("ctl_" + k for k in caught)}'
    missed = [k for k in EXPECTED['ctl'] if k not in caught]
    return CTL_KEY, 'FAILED', (f'under a scrub not told, {" ".join("ctl_" + k for k in missed)} did not read FAILED: '
                               'its misses were passed through all the same, or the course does not tell one from '
                               'the other')


# --- The course. ---

def judge(rdir, rep):
    f = Facts(rdir)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/s: the course left nothing')
    out = ec.Waiting(rep, WAITING)
    hooks = (f.text('hooks.txt') or '').strip()
    if not hooks:
        raise RigError('no s/hooks.txt: the course did not begin')
    if hooks != 'ok':
        rep.put('hooks', 'WAITING', f'{hooks.removeprefix("missing ")} not offered: the course waits for it')
        return
    rep.put('hooks', 'ok', f'--plant {PLANT} and {AGENT_USAGE} offered')
    verdicts = cc.read_verdicts(f.text('verdicts.tsv') or '')
    lost = f.text('lost.txt')
    hold = judge_hold(f)
    out.put(*hold)
    held = hold[1] == 'ok'
    out.put(*judge_refused(f, held))
    out.put(*judge_nothing_run(f, held))
    if lost is not None:
        rep.put('course_ended', 'ERROR', f'the course ended at the writer ({cc.flat(lost)}): the pass-through was '
                                         'not reached')
    else:
        rows = serve2_rows(f)
        if rows is None:
            raise RigError('no poll.tsv or no serve2_pid in work.tsv')
        if not rows:
            raise RigError('no poll of serve 2 (its pid) in poll.tsv: the poller or the pid failed, and an older '
                           'daemon cannot be told from no evidence')
        v26 = has_v26(rows)
        vers = sorted({r.get('status_version') for r in rows if r.get('status_version')})
        rep.put('status_version', 'INFO', f'serve 2: {" ".join(vers) or "none"} ({len(rows)} polls)')
        lifted = judge_lifted(f)
        out.put(*lifted)
        out.put(*judge_scrub_run(f, lifted[1] == 'ok'))
        out.put(*judge_tell(f, v26))
        _, a, b = times(f, 'scrub-told')
        if not v26:
            for pin in ('told', 'passed', 'not_stored', 'expired', 'expiry_said', CTL_KEY):
                out.put(pin, NOT_BUILT, f'serve 2\'s status has no {" ".join(SCRUB_KEYS)}, or is of a version '
                                        f'under {STATUS_VERSION}')
        else:
            out.put(*judge_told(rows, a, b))
            out.put(*judge_passed(f))
            out.put(*judge_not_stored(f, rows, a))
            out.put(*judge_expired(f, rows, a, b))
            out.put(*judge_expiry_said(f))
        out.put(*judge_scrub_clean(f))
        out.put(*ec.judge_seed(f))
        rep.put(*judge_refetched(f))
        if v26:
            lines, premise = control_lines(f, rows)
            for k, v, d in lines:
                rep.put(f'ctl_{k}', 'INFO', f'{v} under the untold scrub: {d}')
            out.put(*judge_control(lines, premise))
    for pin, what in verdicts:
        rep.put(f'course_{pin}', 'FAILED', what)


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-bar-record.sh: {name}')
        judge(rdir, rep)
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
