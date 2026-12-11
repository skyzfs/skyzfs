#!/usr/bin/env python3
"""The cache rig's courses cfull, cfullb and cfullu (M3.8 step 3;
docs/skyzfs-m3-notes.md, "M3.8: design note", item 1, points 4 to 7,
item 2 and the rig plan, item 7, and N3): a volume whose image's file
system is filled to the brim, on both policies. The free-space hold,
then ENOSPC from a direct write, each held and retried; the next sync
succeeds; nothing failed and nothing was answered before it was written.

Usage: cache_full_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for the three. What
the course recorded is in DIR/f (cache-full-record.sh says each file),
serve's standard error in DIR/serve.log. The lines, each `KEY VERDICT
DETAIL` in DIR/results.tsv. Each pin reads one field or one word: a word
or a field that is dropped fails its own line, not a line that loops
over several. A file the course should have left and did not is ERROR
(the rig's), never a pass.

At the start (status s0, the pool imported, nothing held), on every
policy, the complete one included (step 3 writes these for both):
- dirty_data_max: cache_dirty_data_max is the value the module read back
  (dirty.txt).
- floor: cache_floor is 3 x that value in whole 4 MiB regions.
- reserve: cache_reserve is that floor (item 1, point 5: the reserve is
  F for both policies).
- cache_volume: 0 for cfull, 1 for the clones.
- cache_bound: the bound the clone was made with (cfullb), else 0.
- start_hold: cache_hold the word `none`.
- start_held: cache_writes_held 0.

Phase A, the free-space hold (statuses a1, a2 in the hold, a3 after):
- a_held: the status said writes were held (a-held in phases.tsv). With
  none, FAILED where the file system's free bytes went under the reserve
  (the poll, fs-a1.txt) and nothing was held; else ERROR: the ballast
  did not bring it there.
- a_hold_word: a1's cache_hold is the word `free_space`.
- a_writes_held: a1's and a2's cache_writes_held are at least 1.
- a_fs_free: a1's cache_fs_free is under its cache_reserve.
- a_fs_free_read: a2's cache_fs_free is the file system's free bytes the
  rig read just after it (fs-a2.txt), within FS_SLACK.
- a_age: cache_held_oldest_ms grew from a1 to a2 by the time between the
  two reads, within AGE_SLACK_MS: the timer re-posts the age while held.
- a_line: serve's standard error in phase A (from a-begin to a-release)
  has exactly one line of a hold, the free-space hold's (FREE_LINE), and
  no ENOSPC line. a_line_policy: its policy word is the course's.
  a_line_free: the free bytes it names are under the reserve it names.
  a_line_reserve: the reserve it names is the floor.
- a_sync_waited: the `zpool sync` begun in the hold had not returned at
  the release (sync-a-at-release.txt) and returned after it: no held
  write was answered before it was written.
- a_woke: that sync returned 0, within the rig's FULL_WAKE_S after the
  release.
- a_after: a3's cache_hold is `none` and its cache_writes_held 0.
- a_held_max: a3's cache_writes_held_max is at least a1's writes held.

Phase B, ENOSPC (try K, the first whose segment of standard error has
the ENOSPC line; tries.txt names it):
- b_enospc_line: from bK-fill to bK-release, the first line of a hold
  is the ENOSPC hold's (ENOSPC_LINE): the lane was empty, and a direct
  write found the file system full. ERROR where no try had it but every
  try held writes for free space (the timer read the file system before
  a write came: the rig did not provoke it); FAILED where a try filled
  the file system and nothing was held. b_enospc_line_policy: its word.
- b_enospc_word: the poll saw cache_hold `enospc` in the try, between
  the fill and the release.
- b_writes_held: bK-1's cache_writes_held at least 1.
- b_sync_waited, b_woke, b_after: as in phase A.
- b_words (INFO): the words of cache_hold the poll saw in the try, in
  order (N3 item 5's "the free-space hold, then ENOSPC": a write held
  for ENOSPC goes through the check again at the next timer, and with
  the file system under the reserve it is held for free space).

The end:
- not_failed: no lost.txt (the course found the volume failed or serve
  ended), every status read says `state serving`, and so does every row
  of the poll.
- writer: the writer ended 0 by itself when asked, with nothing on its
  standard error: no write of the application failed.
- next_sync: the `zpool sync` after the writer returned 0.
- pool_clean: `zpool status -p` after it, and again after the export, an
  import and every file read back: ONLINE, no read, write or checksum
  errors, no known data errors (pool_clean_read for the second).
- digests: every file of the manifest (files.tsv: the writer's and the kicks') is read back
  once, under its name, with the SHA-256 the manifest kept.
- cfull only, the agent on this node (item 1, point 7): agent_continue,
  agent_panic (zfs_deadman_failmode `continue`, `panic`) and agent_hung
  (`wait` and kernel.hung_task_panic 1): exit 5 (the premise refused)
  and the refusal's words (REFUSAL_FAILMODE, REFUSAL_HUNG);
  agent_accepted (`wait` and 0): exit 0. ERROR where the setting did not
  hold (agent-L.set).
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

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

COURSES = {'cfull': 'complete', 'cfullb': 'bounded', 'cfullu': 'unbounded'}
# The policy word serve's lines say for each kind.
POLICY = {'complete': 'complete', 'bounded': 'cache', 'unbounded': 'cache'}

# --- The daemon's words, as #245 (M3.8 step 3) says them
# (crates/skyzfs-local/src/inplace/space.rs, hold_said; serve's say()
# puts `skyzfsd: ` before each). Fix them here and in
# cache-full-record.sh (FULL_ENOSPC_WORDS) together. ---
HELD = 'skyzfsd: writes are held on this '
FREE_LINE = re.compile(
    r"skyzfsd: writes are held on this (?P<policy>\w+) volume: its image's file system has (?P<free>\d+) "
    r"bytes free, under the reserve of (?P<reserve>\d+) \(the free-space hold, cache_hold free_space\)\. "
    r"They go on, and nothing fails, once it has room again: it is looked at each second and at each "
    r"release of a cut$")
ENOSPC_WORDS = '(ENOSPC; the ENOSPC hold, cache_hold enospc)'
ENOSPC_LINE = re.compile(
    r"skyzfsd: writes are held on this (?P<policy>\w+) volume: a write of its image found the file system "
    r"full " + re.escape(ENOSPC_WORDS) + r"\. It is tried again each second and at each release of a cut, "
    r"and nothing fails$")
# The status's words of cache_hold (status.rs, HoldShown).
WORD_NONE, WORD_FREE, WORD_ENOSPC = 'none', 'free_space', 'enospc'
# The agent's (crates/skyzfs-agent: engine.rs's Error::Premise, zfs.rs's
# Refusal), whitespace made single spaces.
EXIT_PREMISE = 5
PREMISE = 'the pool is refused a publish: '
REFUSAL_FAILMODE = ("zfs_deadman_failmode is `{mode}`, not `wait`: a write the volume's daemon holds for space "
                    "would {what} the node's pool; set it to `wait`")
REFUSAL_HUNG = ("kernel.hung_task_panic is set: a write the volume's daemon holds for space would panic the node "
                "after the kernel's hung-task time-out; set it to 0")
# LABEL -> (failmode, hung_task_panic, refused), as FULL_AGENT_CASES.
AGENT_CASES = {'continue': ('continue', '0', True), 'panic': ('panic', '0', True), 'hung': ('wait', '1', True),
               'accepted': ('wait', '0', False)}

# --- The course's figures (cache-full-record.sh). ---
WAKE_MS = 60_000
FS_SLACK = 4 << 20
AGE_SLACK_MS = 2_500


def refusal_words(mode, hung):
    if mode != 'wait':
        what = 'panic the node with' if mode == 'panic' else 'fail'
        return PREMISE + REFUSAL_FAILMODE.format(mode=mode, what=what)
    return PREMISE + REFUSAL_HUNG if hung == '1' else None


def number(v):
    v = (v or '').strip()
    return int(v) if v.isdigit() else None


class Facts:
    """What the course left in DIR/f, each file read once; None where it is missing."""

    def __init__(self, rdir):
        self.rdir, self.cdir = rdir, os.path.join(rdir, 'f')
        self._st = {}

    def text(self, fn):
        return cc.text(self.cdir, fn, must=False)

    def status(self, label):
        if label not in self._st:
            t = self.text(f'status-{label}.txt')
            self._st[label] = None if t is None else cc.read_status(t)
        return self._st[label]

    def num(self, fn):
        return number(self.text(fn))

    def phases(self):
        """phases.tsv -> {name: (ms, offset)}, the first of each name."""
        out = {}
        for ln in (self.text('phases.tsv') or '').splitlines():
            f = ln.split('\t')
            if len(f) == 3 and f[1].isdigit() and f[2].isdigit():
                out.setdefault(f[0], (int(f[1]), int(f[2])))
        return out

    def serve_log(self):
        p = os.path.join(self.rdir, 'serve.log')
        if not os.path.exists(p):
            return None
        with open(p, 'rb') as fh:
            return fh.read()

    def sync(self, label):
        """sync-LABEL.tsv -> (begun, returned, rc) or None."""
        f = (self.text(f'sync-{label}.tsv') or '').strip().split('\t')
        if len(f) != 3 or not all(x.isdigit() for x in f):
            return None
        return int(f[0]), int(f[1]), int(f[2])

    def poll(self):
        """poll.tsv -> [(ms, hold, held, fs_free, state, the rig's free bytes)].

        A row of five columns (a recording from before the rig read the
        free bytes itself) gives '' for the sixth: no reading of the rig's.
        """
        out = []
        for ln in (self.text('poll.tsv') or '').splitlines():
            f = ln.split('\t')
            if len(f) in (5, 6) and f[0].isdigit():
                out.append((int(f[0]), f[1], f[2], f[3], f[4], f[5] if len(f) == 6 else ''))
        return out


def held_lines(log, begin, end):
    """The lines of a hold in serve's standard error between two lengths."""
    seg = log[begin:end].decode(errors='replace')
    return [ln for ln in seg.splitlines() if ln.startswith(HELD)]


# --- At the start. ---

def judge_start(f, kind, dirty, rep):
    st = f.status('s0')
    if st is None:
        for key in ('dirty_data_max', 'floor', 'reserve', 'cache_volume', 'cache_bound', 'start_hold', 'start_held'):
            rep.put(key, 'ERROR', 'no status-s0.txt')
        return
    floor = uc.floor_of(dirty)

    def field(key, name, want):
        got = st.get(name)
        if got is None:
            rep.put(key, 'FAILED', f'{name} not in the status (step 3 writes it on both policies)')
        elif got != str(want):
            rep.put(key, 'FAILED', f'{name} {got}, not {want}')
        else:
            rep.put(key, 'ok', f'{name} {got}')
    field('dirty_data_max', 'cache_dirty_data_max', dirty)
    field('floor', 'cache_floor', floor)
    field('reserve', 'cache_reserve', floor)
    field('cache_volume', 'cache_volume', 0 if kind == 'complete' else 1)
    bound = (f.text('bound.txt') or '').strip()
    if kind == 'bounded':
        if not bound.isdigit():
            rep.put('cache_bound', 'ERROR', f'bound.txt holds no bound: {bound!r}')
        else:
            field('cache_bound', 'cache_bound', bound)
    else:
        field('cache_bound', 'cache_bound', 0)
    field('start_hold', 'cache_hold', WORD_NONE)
    field('start_held', 'cache_writes_held', 0)


# --- A hold's statuses and syncs, both phases. ---

def judge_word(key, st, label, want):
    if st is None:
        return key, 'ERROR', f'no status-{label}.txt'
    got = st.get('cache_hold')
    if got != want:
        return key, 'FAILED', f'{label}: cache_hold {got if got is not None else "missing"}, not the word {want}'
    return key, 'ok', f'{label}: cache_hold {got}'


def judge_writes_held(key, sts):
    """At least one write held in each status (LABEL, status)."""
    said = []
    for label, st in sts:
        if st is None:
            return key, 'ERROR', f'no status-{label}.txt'
        n = number(st.get('cache_writes_held'))
        if n is None or n < 1:
            return key, 'FAILED', f'{label}: cache_writes_held {st.get("cache_writes_held", "missing")}, not 1 or more'
        said.append(f'{label} {n}')
    return key, 'ok', ', '.join(said)


def judge_sync_waited(key, f, label, release):
    at = (f.text(f'sync-{label}-at-release.txt') or '').strip()
    s = f.sync(label)
    if at not in ('pending', 'returned') or release is None:
        return key, 'ERROR', f'no sync-{label}-at-release.txt, or no release in phases.tsv ({at!r})'
    if at == 'returned' or (s is not None and s[1] < release):
        when = f' {release - s[1]} ms before it' if s is not None else ''
        return key, 'FAILED', (f'the sync begun in the hold had returned at the release{when}: writes held were '
                               'answered before they were written')
    return key, 'ok', 'pending at the release' + (f', returned {s[1] - release} ms after it' if s else '')


def judge_woke(key, f, label, release):
    s = f.sync(label)
    if release is None:
        return key, 'ERROR', 'no release in phases.tsv'
    if s is None:
        return key, 'FAILED', f'the sync begun in the hold had not returned {WAKE_MS // 1000} s after the release'
    if s[2] != 0:
        return key, 'FAILED', f'the sync begun in the hold ended {s[2]}'
    if s[1] - release > WAKE_MS:
        return key, 'FAILED', f'the sync returned {s[1] - release} ms after the release, past {WAKE_MS} ms'
    return key, 'ok', f'returned 0, {s[1] - release} ms after the release'


def judge_after(key, st, label):
    if st is None:
        return key, 'ERROR', f'no status-{label}.txt'
    hold, n = st.get('cache_hold'), st.get('cache_writes_held')
    if hold != WORD_NONE or n != '0':
        return key, 'FAILED', f'{label}: cache_hold {hold}, cache_writes_held {n}, not none and 0 after the release'
    return key, 'ok', f'{label}: none, 0'


# --- Phase A. ---

def judge_phase_a(f, kind, dirty, rep):
    ph, floor = f.phases(), uc.floor_of(dirty)
    if 'a-begin' not in ph:
        rep.put('a_held', 'ERROR', 'phase A did not begin (no a-begin in phases.tsv)')
        return
    if 'a-held' not in ph:
        # Phase A's window: from the ballast to the end of its look (a-none), or phase B's begin.
        end = ph.get('a-none', ph.get('b1-begin', (float('inf'),)))[0]
        # The rig's own reads of the file system, not the daemon's cache_fs_free.
        low = [int(p[5]) for p in f.poll() if ph['a-begin'][0] <= p[0] <= end and p[5].isdigit() and int(p[5]) < floor]
        fs1 = f.num('fs-a1.txt')
        if low or (fs1 is not None and fs1 < floor):
            rep.put('a_held', 'FAILED', (f'no write held, with the file system\'s free bytes under the reserve {floor} '
                                         f'(the rig read {min(low + ([fs1] if fs1 is not None else []))})'))
        else:
            rep.put('a_held', 'ERROR', f'no write held, and the free bytes did not go under the reserve {floor} '
                                       f'(the rig read {fs1}): the ballast did not bring it there')
        return
    rep.put('a_held', 'ok', f'held {ph["a-held"][0] - ph["a-begin"][0]} ms after the ballast')
    a1, a2, a3 = f.status('a1'), f.status('a2'), f.status('a3')
    rep.put(*judge_word('a_hold_word', a1, 'a1', WORD_FREE))
    rep.put(*judge_writes_held('a_writes_held', [('a1', a1), ('a2', a2)]))
    if a1 is None:
        rep.put('a_fs_free', 'ERROR', 'no status-a1.txt')
    else:
        free, res = number(a1.get('cache_fs_free')), number(a1.get('cache_reserve'))
        if free is None or res is None:
            rep.put('a_fs_free', 'FAILED', f'cache_fs_free {a1.get("cache_fs_free")}, cache_reserve '
                                           f'{a1.get("cache_reserve")}: not both numbers')
        elif free >= res:
            rep.put('a_fs_free', 'FAILED', f'cache_fs_free {free} not under cache_reserve {res} in the hold')
        else:
            rep.put('a_fs_free', 'ok', f'cache_fs_free {free} under cache_reserve {res}')
    fs2 = f.num('fs-a2.txt')
    if a2 is None or fs2 is None:
        rep.put('a_fs_free_read', 'ERROR', 'no status-a2.txt or fs-a2.txt')
    else:
        free = number(a2.get('cache_fs_free'))
        if free is None or abs(free - fs2) > FS_SLACK:
            rep.put('a_fs_free_read', 'FAILED', f'cache_fs_free {a2.get("cache_fs_free")}, the file system had {fs2}')
        else:
            rep.put('a_fs_free_read', 'ok', f'cache_fs_free {free}, the file system {fs2}')
    t1, t2 = f.num('t-a1.txt'), f.num('t-a2.txt')
    if a1 is None or a2 is None or t1 is None or t2 is None:
        rep.put('a_age', 'ERROR', 'no status or time of a1 or a2')
    else:
        g1, g2 = number(a1.get('cache_held_oldest_ms')), number(a2.get('cache_held_oldest_ms'))
        if g1 is None or g2 is None or abs((g2 - g1) - (t2 - t1)) > AGE_SLACK_MS:
            rep.put('a_age', 'FAILED', f'cache_held_oldest_ms {a1.get("cache_held_oldest_ms")} then '
                                       f'{a2.get("cache_held_oldest_ms")}, {t2 - t1} ms apart')
        else:
            rep.put('a_age', 'ok', f'{g1} then {g2} ms, {t2 - t1} ms apart')
    judge_line_a(f, kind, floor, ph, rep)
    release = ph.get('a-release', (None,))[0]
    rep.put(*judge_sync_waited('a_sync_waited', f, 'a', release))
    rep.put(*judge_woke('a_woke', f, 'a', release))
    rep.put(*judge_after('a_after', a3, 'a3'))
    if a3 is None or a1 is None:
        rep.put('a_held_max', 'ERROR', 'no status-a1.txt or status-a3.txt')
    else:
        most, n = number(a3.get('cache_writes_held_max')), number(a1.get('cache_writes_held'))
        if most is None or n is None or most < n:
            rep.put('a_held_max', 'FAILED', f'cache_writes_held_max {a3.get("cache_writes_held_max")} after a hold of '
                                            f'{a1.get("cache_writes_held")}')
        else:
            rep.put('a_held_max', 'ok', f'{most}')


def judge_line_a(f, kind, floor, ph, rep):
    keys = ('a_line', 'a_line_policy', 'a_line_free', 'a_line_reserve')
    log = f.serve_log()
    if log is None or 'a-release' not in ph:
        for key in keys:
            rep.put(key, 'ERROR', 'no serve.log, or no release in phases.tsv')
        return
    lines = held_lines(log, ph['a-begin'][1], ph['a-release'][1])
    free = [m for m in (FREE_LINE.fullmatch(ln) for ln in lines) if m]
    if len(lines) != 1 or len(free) != 1:
        rep.put('a_line', 'FAILED', f'{len(lines)} lines of a hold in phase A, {len(free)} of the free-space hold\'s '
                                    f'words, not one at the hold\'s first write: {" | ".join(lines)[:400] or "none"}')
    else:
        rep.put('a_line', 'ok', 'one line, the free-space hold\'s words')
    # The fields are read from the first line of the free-space hold, whatever a_line says of the count.
    if not free:
        for key in keys[1:]:
            rep.put(key, 'FAILED', 'no line of the free-space hold to read')
        return
    m = free[0]
    want = POLICY[kind]
    rep.put('a_line_policy', *(('ok', want) if m['policy'] == want else ('FAILED', f'{m["policy"]}, not {want}')))
    fr, res = int(m['free']), int(m['reserve'])
    rep.put('a_line_free', *(('ok', f'{fr} under {res}') if fr < res else ('FAILED', f'{fr} not under {res}')))
    rep.put('a_line_reserve', *(('ok', f'{res}') if res == floor else ('FAILED', f'{res}, not the floor {floor}')))


# --- Phase B. ---

def judge_phase_b(f, kind, rep):
    ph = f.phases()
    tries = sorted({int(n[1:].split('-')[0]) for n in ph if re.fullmatch(r'b\d+-begin', n)})
    if not tries:
        rep.put('b_enospc_line', 'ERROR', 'phase B did not begin (no b1-begin in phases.tsv)')
        return
    log = f.serve_log()
    if log is None:
        rep.put('b_enospc_line', 'ERROR', 'no serve.log')
        return
    seen, first = [], None
    for k in tries:
        fill, rel = ph.get(f'b{k}-fill'), ph.get(f'b{k}-release')
        if fill is None:
            seen.append(f'{k}: no fill')
            continue
        lines = held_lines(log, fill[1], rel[1] if rel else len(log))
        said = 'none held' if f'b{k}-held' not in ph else (
            'ENOSPC' if lines and ENOSPC_LINE.fullmatch(lines[0]) else
            'free space' if lines and FREE_LINE.fullmatch(lines[0]) else
            f'other: {lines[0][:120]}' if lines else 'held, no line')
        seen.append(f'{k}: {said}')
        if said == 'ENOSPC' and first is None:
            first = k
    told = (f.text('tries.txt') or '').strip()
    rep.put('b_tries', 'INFO', '; '.join(seen) + (f' (tries.txt {told})' if told else ''))
    provoked = True
    if first is None:
        if any(s.endswith('none held') for s in seen):
            rep.put('b_enospc_line', 'FAILED', 'a try filled the file system and no write was held: ' + '; '.join(seen))
        elif all(s.endswith('free space') for s in seen):
            provoked = False
            rep.put('b_enospc_line', 'ERROR', ('every try was held for free space first (the timer read the full file '
                                               'system before a write came): ENOSPC was not provoked'))
        else:
            rep.put('b_enospc_line', 'FAILED', 'no try said the ENOSPC hold\'s line first: ' + '; '.join(seen))
        if provoked:
            rep.put('b_enospc_line_policy', 'FAILED', 'no ENOSPC line to read')
        else:
            rep.put('b_enospc_line_policy', 'ERROR', 'ENOSPC was not provoked: no ENOSPC line to read')
        k = tries[-1]
    else:
        k = first
        lines = held_lines(log, ph[f'b{k}-fill'][1], ph[f'b{k}-release'][1] if f'b{k}-release' in ph else len(log))
        m = ENOSPC_LINE.fullmatch(lines[0])
        rep.put('b_enospc_line', 'ok', f'try {k}: the first line of a hold is the ENOSPC hold\'s')
        want = POLICY[kind]
        rep.put('b_enospc_line_policy',
                *(('ok', want) if m['policy'] == want else ('FAILED', f'{m["policy"]}, not {want}')))
    fill, rel = ph.get(f'b{k}-fill'), ph.get(f'b{k}-release')
    words = []
    if fill is not None:
        for p in f.poll():
            if p[0] >= fill[0] and (rel is None or p[0] <= rel[0]) and (not words or words[-1] != p[1]):
                words.append(p[1])
    if fill is None or not f.poll():
        rep.put('b_enospc_word', 'ERROR', 'no fill in phases.tsv, or no poll.tsv')
    elif not provoked:
        rep.put('b_enospc_word', 'ERROR', f'ENOSPC was not provoked, so no cache_hold {WORD_ENOSPC} to look for')
    elif WORD_ENOSPC in words:
        rep.put('b_enospc_word', 'ok', f'try {k}: cache_hold {WORD_ENOSPC} seen')
    else:
        rep.put('b_enospc_word', 'FAILED', f'try {k}: cache_hold never {WORD_ENOSPC} from the fill to the release: '
                                           f'{" ".join(w or "-" for w in words)}')
    rep.put('b_words', 'INFO', f'try {k}: {" ".join(w or "-" for w in words) or "none"}')
    if f'b{k}-held' not in ph:
        return
    rep.put(*judge_writes_held('b_writes_held', [(f'b{k}-1', f.status(f'b{k}-1'))]))
    release = rel[0] if rel else None
    rep.put(*judge_sync_waited('b_sync_waited', f, f'b{k}', release))
    rep.put(*judge_woke('b_woke', f, f'b{k}', release))
    rep.put(*judge_after('b_after', f.status(f'b{k}-3'), f'b{k}-3'))


# --- The end. ---

STATUS_LABELS = re.compile(r'status-(.+)\.txt$')


def judge_not_failed(f):
    lost = f.text('lost.txt')
    if lost is not None:
        return 'not_failed', 'FAILED', lost.strip()
    labels = sorted(m.group(1) for m in (STATUS_LABELS.match(n) for n in os.listdir(f.cdir)) if m)
    if 'end' not in labels:
        return 'not_failed', 'ERROR', 'no status-end.txt'
    bad = [f'{label}: {f.status(label).get("state", "no state")}' for label in labels
           if f.status(label).get('state') != 'serving']
    poll = f.poll()
    if not poll:
        return 'not_failed', 'ERROR', 'no poll.tsv'
    bad += [f'poll at {p[0]}: {p[4] or "no state"}' for p in poll if p[4] and p[4] != 'serving'][:5]
    if bad:
        return 'not_failed', 'FAILED', '; '.join(bad)
    return 'not_failed', 'ok', f'serving in {len(labels)} statuses and {len(poll)} polls'


def judge_writer(f):
    t = f.text('writer.tsv')
    if t is None:
        return 'writer', 'ERROR', 'no writer.tsv'
    w = dict(ln.split('\t', 1) for ln in t.splitlines() if '\t' in ln)
    err = (f.text('writer.err') or '').strip()
    if w.get('ended') != 'yes' or w.get('rc') != '0' or err:
        return 'writer', 'FAILED', f'ended {w.get("ended")}, status {w.get("rc")}: {err[:200]}'
    return 'writer', 'ok', f'{w.get("files")} files, ended 0'


def judge_next_sync(f):
    s = f.sync('final')
    if f.text('writer.tsv') is None:
        return 'next_sync', 'ERROR', 'the course did not reach it (no writer.tsv)'
    if s is None:
        return 'next_sync', 'FAILED', f'the sync after the writer had not returned in {WAKE_MS // 1000} s'
    if s[2] != 0:
        return 'next_sync', 'FAILED', f'the sync after the writer ended {s[2]}'
    return 'next_sync', 'ok', f'0 in {s[1] - s[0]} ms'


def judge_digests(f):
    t, files = f.text('digests.tsv'), f.text('files.tsv')
    if t is None or files is None:
        return 'digests', 'ERROR', 'no digests.tsv or files.tsv'
    # The manifest (files.tsv) is the truth: each of its files read back
    # once, under its own name, with the digest the manifest kept.
    want = {}
    for ln in files.splitlines():
        if not ln:
            continue
        r = ln.split('\t')
        if len(r) != 2 or r[0] in want:
            return 'digests', 'ERROR', f'files.tsv: a line that is not NAME DIGEST, or a name twice: {ln[:120]}'
        want[r[0]] = r[1]
    if not want:
        return 'digests', 'ERROR', 'the writer wrote no file'
    got, bad, extra = {}, [], []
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
        return 'digests', 'FAILED', (f'of {len(want)} files written: {len(missing)} not read back '
                                     f'({" ".join(missing[:10])}), {len(extra)} rows not of the manifest or twice '
                                     f'({" ".join(extra[:10])}), {len(bad)} differ ({" ".join(bad[:10])})')
    return 'digests', 'ok', f'{len(got)} files as written'


def judge_agent(f, label):
    key = f'agent_{label}'
    mode, hung, refused = AGENT_CASES[label]
    st, rc = (f.text(f'agent-{label}.set') or '').split(), (f.text(f'agent-{label}.rc') or '').strip()
    if st != [mode, hung] or not rc:
        return key, 'ERROR', f'the setting {" ".join(st) or "missing"} is not {mode} {hung}, or no status'
    err = cc.flat(f.text(f'agent-{label}.err') or '')
    if refused:
        words = refusal_words(mode, hung)
        if rc != str(EXIT_PREMISE) or words not in err:
            return key, 'FAILED', f'{mode}, hung_task_panic {hung}: exit {rc}, not {EXIT_PREMISE} with the words: {err[:300]}'
        return key, 'ok', f'{mode}, hung_task_panic {hung}: refused, exit {rc}'
    if rc != '0' or 'refused a publish' in err:
        return key, 'FAILED', f'wait, hung_task_panic 0: exit {rc}, not 0: {err[:300]}'
    return key, 'ok', f'wait, hung_task_panic 0: published ({(f.text(f"agent-{label}.out") or "").strip()[:120]})'


def judge(name, rdir, rep):
    kind = COURSES[name]
    f = Facts(rdir)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/f: the course left nothing')
    for pin, why in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        rep.put(f'course_{pin}', 'FAILED', why)
    k = (f.text('kind.txt') or '').strip()
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    dirty = f.num('dirty.txt')
    if dirty is None:
        raise RigError('dirty.txt holds no number')
    judge_start(f, kind, dirty, rep)
    judge_phase_a(f, kind, dirty, rep)
    judge_phase_b(f, kind, rep)
    rep.put(*judge_not_failed(f))
    if f.text('lost.txt') is not None:
        return
    rep.put(*judge_writer(f))
    rep.put(*judge_next_sync(f))
    rep.put(*rename(uc.judge_pool(f.text('pool-status.txt')), 'pool_clean'))
    rep.put(*rename(uc.judge_pool(f.text('pool-status-read.txt')), 'pool_clean_read'))
    rep.put(*judge_digests(f))
    if kind == 'complete':
        for label in AGENT_CASES:
            rep.put(*judge_agent(f, label))


def rename(line, key):
    return (key,) + tuple(line[1:])


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-full-record.sh: {name}')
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
