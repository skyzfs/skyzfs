#!/usr/bin/env python3
"""The cache rig's course cunder (M3.8; docs/skyzfs-m3-notes.md, "M3.8:
design note", items 3 and 4 and the rig plan, item 7): a bound under the
floor is refused at `create` and `clone`, and a volume whose bound was
valid at create still starts once `zfs_dirty_data_max` has been raised
past it, says so, and serves a workload past its bound.

Usage: cache_under_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for cunder. What
the course recorded is in DIR/u (cache-under-record.sh says each file).
The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. The table
CASES says what each run of create or clone must end in; SERVES what
each start must say.

The runs at the lowered value D_low of zfs_dirty_data_max:
- refused_LABEL (a run CASES says is refused): exit 2, and the
  refusal's words (REFUSAL, bound::under_least of #241), naming the
  command and the bound given. An exit 0 is a bound under the floor
  accepted.
- least_LABEL: the words' arithmetic: the floor is 3 x D rounded up to
  whole 4 MiB regions, D is the value the module read then (dirty-low),
  the labels 1048576, the copies' bound state::default_bound of the
  volume's size, the state above the small files' 64 KiB, the least
  bound the sum of the four, the bound given under it, and `Give
  --bound M` names that least. At least-1, the same least as the
  probe's of that command (no rounding: M - 1 is refused, M made).
- nothing_made_LABEL: no directory, the bucket's listing as it was
  before the run, the pins of snap/ct as they were. ERROR where a
  listing is missing (the rig could not show it).
- made_LABEL (a run CASES says is made, at the least or with no bound):
  exit 0 and a directory with the volume's files. A daemon that refuses
  its own least bound (an off-by-one in the check) is caught here.

- raised (ERROR only): the course put zfs_dirty_data_max back to the
  node's value, and the floor from it is above the floor at create, so
  that a bound made at the least is under the floor: else the course did
  not do what it says.

The runs at the raised value (#241, the lead's ruling and its review):
- again_LABEL: the clone made at M, run again with M: exit 0. A daemon
  that checks the least again with the value now (the bug #241's review
  found) is caught here.
- refused_LABEL (other): the clone made at M run again with M + 4096 or
  with no --bound, and the clone made with none run again with M: exit
  2 and the other bound's words (OTHER), naming the bound the volume
  was made with and the one given.
- unchanged_LABEL: the clone's directory, every file's bytes in it, the
  bucket's listing and snap/ct's pins as they were before the run.

The starts (SERVES):
- start_K: serve K of the volume made at the least came ready. Serve 2
  follows the raise: a daemon that refuses it is caught here.
- under_floor_K: the status's cache_under_floor is 0 at serve 1 (at
  D_low; a daemon that always says 1 is caught) and 1 at serve 2.
- figures_K: cache_bound, cache_dirty_data_max, cache_floor and
  cache_reserve, where the status has them, are the bound, the value the
  module read, the floor from it and the floor again. FIGURES_REQUIRED says whether one missing is FAILED or
  INFO.
- start_line: serve 2's standard error has the line of a start under
  the floor (serve.rs's words), each field its own: the bound, the least
  now, the floor now, the multiple 3, the value now and at create.

The workload (serve 2), with object storage down (M3.8 step 4: while
the uploads commit, a pass evicts what a committed cut holds and keeps
the volume within its bound; with none committed, nothing the writer
wrote may be evicted, and the fallback takes the writes past the bound,
the design note's item 1, points 3, 4.2 and 8):
- workload: the writer wrote more than the bound and ended 0 within its
  limit; the line says whether the status said the volume past its
  bound before the writer stopped asking (work.tsv's past), after how
  many files (ERROR where it wrote less, or where serve 2 came ready and there
  is no work.tsv: the rig's). A start-K.txt missing while the volume made
  at the least is there is ERROR too. ERROR where work.tsv does not say
  the store was down for the work: `store down`, the store down until
  the writer ended, so that every count judged is taken with the store
  down (`back N`, from a course before #371's review that brought it
  back N s in with the writer not ended, is read and said). ERROR, the
  rig's and not premise_past, where work.tsv says ended stalled: no
  status read had said the volume past its bound UNDER_DOWN_S after the
  store went down; the line says whether the writer had reached its
  bytes (want_s) and whether a read had shown the count (read_s).
- pool_clean: `zpool status -p` after it: ONLINE, no read, write or
  checksum errors, no known data errors.
- past_bound (INFO): the status's figures of the bound after the work.
- count: the count of step 2 (the note's item 2, N3) after the work and
  after the export: cache_overshoot is the used bytes (cache_used_image
  + cache_used_copies + cache_used_state) less the bound where above 0,
  cache_overshoot_max is at least it and does not fall from the first
  read to the second (a running most), and cache_hold is one of its
  words (none, bound, free_space, enospc), not a number. ERROR, the
  rig's, where the most is 0 after the work: the writer did not take
  the volume past its bound by the count.
- premise_past (rig): the count's pin rests on the writer taking the
  volume past its bound. Where work.tsv says past no and the most is 0
  after the work, the touched set stayed under the bound: ERROR, the
  rig's, with the bytes written and the writer's latest read in
  work-trail.tsv (one line a status read: TRAIL_COLUMNS), and the count
  reads ERROR, not judged. Nothing is said where the premise held: the
  count is judged as it is. Run 50130180188 wrote 25.97 GB with the
  volume's image at 188 MB under a bound of 320 MB.
- count_files: at rest after the export (sizes-a.txt, status-sizes.txt,
  sizes-b.txt), cache_used_copies is copies.img's length,
  cache_used_state present.map's and intent.map's lengths and 64 KiB,
  and cache_reserve is cache_floor. ERROR where the lengths moved
  between the two reads.
- at_rest: after the export, the uploader came to rest (upload_state
  idle, no cut held).
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

WAITING: the table of pins whose daemon has not landed. It held
under_floor_1, under_floor_2 and start_line until M3.8 step 2 (#243)
built them; it is empty now, and they are required as any pin. A pin
in the table reads WAITING only while not built (under_floor_K where
serve K's status has no cache_under_floor, start_line where serve 2's
status has none); built and wrong it is FAILED; met it reads FAILED
(the table is flipped on purpose); not judged with nothing FAILED,
ERROR.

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

RigError = cc.RigError

# --- The daemon's words and names, as M3.8 step 1 built them (#241:
# bins/skyzfsd/src/bound.rs, commands.rs's other_bound,
# crates/skyzfs-local/src/inplace/bound.rs), and the status of step 2
# as the design note names it (not built at #241). ---
# Exit::Usage, "nothing was done".
EXIT_REFUSED = 2
# The refusal under the least (bound::under_least), its whitespace made
# single spaces (the daemon wraps it over four lines).
REFUSAL = re.compile(
    r"skyzfsd (?P<cmd>create|clone): --bound (?P<bound>\d+) is under the least this node allows, "
    r"(?P<least>\d+) bytes: the floor (?P<floor>\d+) \(3 x zfs_dirty_data_max (?P<dirty>\d+), "
    r"in 4 MiB regions\), the copies' bound (?P<copies>\d+), the state (?P<state>\d+) and the labels "
    r"(?P<labels>\d+)\. Give --bound (?P<give>\d+) or more, or lower zfs_dirty_data_max on this node\. "
    r"Nothing was made\.")
# The refusal of a clone run again with another bound than its volume's
# (other_bound): each bound is `--bound N` or `no --bound`.
OTHER = re.compile(
    r"skyzfsd: (?P<dir>\S+) holds this clone's volume, made with (?P<recorded>--bound \d+|no --bound), "
    r"and this command gives (?P<given>--bound \d+|no --bound): a clone's bound is set when its volume is "
    r"made, and running the command again does not change it\. Run it with (?P=recorded) to take the "
    r"volume as it is, or delete the clone \(skyzfsd delete --clone \.\.\. --dir (?P=dir)\) and clone it "
    r"again with (?P=given)\. Nothing was done")
FLOOR_MULTIPLE = 3
REGION = 4 << 20
LABELS = 1 << 20
# bound::SMALL_FILES: the small files' share of the state term (sixteen
# 4 KiB blocks); the state is that plus the present and intent maps.
SMALL_FILES = 16 * 4096
# state::default_bound (crates/skyzfs-local/src/inplace/state.rs).
COPIES_DIVISOR = 256
COPIES_MIN = 256 << 20
# The status (version 24, step 2 of the note's item 6).
UNDER_KEY = 'cache_under_floor'
# The reserve is the floor (status.rs, version 24: cache_reserve).
FIGURES = (('cache_bound', 'bound'), ('cache_dirty_data_max', 'dirty'), ('cache_floor', 'floor'),
           ('cache_reserve', 'floor'))
FIGURES_REQUIRED = True
PAST_KEYS = ('cache_past_bound', 'cache_overshoot', 'cache_overshoot_max', 'cache_used_image',
             'cache_used_copies', 'cache_used_state', 'cache_hold', 'cache_writes_held_max', 'intent_named')

# --- The course's table. ---
COURSES = ('cunder',)
# LABEL -> (command, the bound given, what it must end in, the value of
# zfs_dirty_data_max then, the run whose clone it runs again or None), in
# the order the course runs them. The bound: probe is one far under any
# floor; least-1, least and least+4096 the least its command's probe
# named, less one, as named and 4096 more; none no --bound. What it ends
# in: refused (exit 2, under the least, nothing made), made (exit 0), again
# (exit 0 and nothing changed: the clone taken as it is) and other (exit
# 2, the other bound's words naming both, nothing changed).
CASES = {
    'crprobe': ('create', 'probe', 'refused', 'low', None),
    'clprobe': ('clone', 'probe', 'refused', 'low', None),
    'clunder': ('clone', 'least-1', 'refused', 'low', None),
    'clat': ('clone', 'least', 'made', 'low', None),
    'clfree': ('clone', 'none', 'made', 'low', None),
    'crunder': ('create', 'least-1', 'refused', 'low', None),
    'crat': ('create', 'least', 'made', 'low', None),
    'clagain': ('clone', 'least', 'again', 'raised', 'clat'),
    'clother': ('clone', 'least+4096', 'other', 'raised', 'clat'),
    'clnone': ('clone', 'none', 'other', 'raised', 'clat'),
    'clextra': ('clone', 'least', 'other', 'raised', 'clfree'),
}
PROBE = {'create': 'crprobe', 'clone': 'clprobe'}
# The volume the starts serve: the one made at the least.
SERVED = 'crat'
# K -> (the value of zfs_dirty_data_max at serve K, cache_under_floor).
SERVES = {1: ('low', '0'), 2: ('raised', '1')}
# What a bound-less run's bound is in the course's args and in the words.
NONE = 'none'
# The pins whose daemon has not landed (the lead's ruling on #242): KEY
# -> the step that builds it. Empty since step 2 (#243) built the three
# it held (under_floor_1, under_floor_2, start_line). Such a pin is judged word for word. It
# reads WAITING, and counts for nothing, only where what it reads is not
# built at all (NOT_BUILT): under_floor_K where serve K's status has no
# cache_under_floor, start_line where serve 2's status has none. Built
# and wrong (values swapped, a value that is not 0 or 1, a status with
# the key and no line) it is FAILED as any pin. Where it passes it reads
# FAILED, so that the step that builds it flips this table on purpose,
# and where it was not judged with nothing else FAILED, ERROR. The
# course exits 0 only with exactly these not built and every other pin
# met.
WAITING = {}
# A judge's verdict for a pin whose key or line the daemon does not write
# at all: WAITING where the table holds the pin, else FAILED.
NOT_BUILT = 'NOT_BUILT'


class Waiting:
    """A report that reads the pins of WAITING as the table says."""

    def __init__(self, rep, waiting=None):
        self.rep, self.waiting, self.seen = rep, dict(WAITING if waiting is None else waiting), set()

    def put(self, key, verdict, detail):
        step = self.waiting.get(key)
        if step is not None:
            self.seen.add(key)
        if verdict == NOT_BUILT:
            if step is not None:
                verdict, detail = 'WAITING', f'({step}, not built yet) {detail}'
            else:
                verdict = 'FAILED'
        elif step is not None and verdict == 'FAILED':
            detail = f'built, and wrong (WAITING holds it only while not built: {step}) {cc.flat(detail)}'
        elif step is not None and verdict == 'ok':
            verdict, detail = 'FAILED', (f'met, while WAITING marks it as {step}\'s: take it out of WAITING in '
                                         f'cache_under_check.py ({cc.flat(detail)})')
        self.rep.put(key, verdict, detail)

    def finish(self):
        """A pin of WAITING that was not judged, with no verdict to explain it: the rig's."""
        if self.rep.failed:
            return
        for key in self.waiting:
            if key not in self.seen:
                self.rep.put(key, 'ERROR', f'WAITING ({self.waiting[key]}), and not judged')


def floor_of(dirty):
    """F: FLOOR_MULTIPLE x zfs_dirty_data_max, rounded up to whole regions."""
    return -(-FLOOR_MULTIPLE * dirty // REGION) * REGION


def copies_bound(size):
    return max(size // COPIES_DIVISOR, COPIES_MIN)


def number(text, what):
    t = (text or '').strip()
    if not t.isdigit():
        raise RigError(f'{what}: not a number: {t[:80]!r}')
    return int(t)


def said_bound(bound):
    """A bound (int, or None for none) as the daemon's other-bound words say it."""
    return 'no --bound' if bound is None else f'--bound {bound}'


def listing(cdir, fn):
    """A listing the course kept (bucket or pins) -> its lines as a set, or None where it is missing or its
    command failed (FN.rc not 0)."""
    t = cc.text(cdir, fn, must=False)
    rc = (cc.text(cdir, fn + '.rc', must=False) or '0').strip()
    if t is None or rc != '0':
        return None
    return {ln for ln in t.splitlines() if ln.strip()}


def run_facts(cdir, label):
    """One run's files -> its facts, or {'skipped': why}."""
    why = cc.text(cdir, f'run-{label}.skipped', must=False)
    if why is not None:
        return {'skipped': cc.flat(why)}
    args = cc.text(cdir, f'run-{label}.args').splitlines()
    if len(args) < 3:
        raise RigError(f'run-{label}.args: not command, bound, directory')
    out = cc.text(cdir, f'run-{label}.out', must=False) or ''
    err = cc.text(cdir, f'run-{label}.err', must=False) or ''
    return {'skipped': None, 'cmd': args[0],
            'bound': None if args[1] == NONE else number(args[1], f'run-{label}.args bound'),
            'rc': cc.text(cdir, f'run-{label}.rc').strip(), 'said': cc.flat(out + ' ' + err),
            'before': cc.text(cdir, f'run-{label}.before').strip(),
            'after': cc.text(cdir, f'run-{label}.dir').strip(),
            'sums': (cc.text(cdir, f'run-{label}.sum.before', must=False),
                     cc.text(cdir, f'run-{label}.sum.after', must=False)),
            'bucket': (listing(cdir, f'bucket-{label}.before'), listing(cdir, f'bucket-{label}.after')),
            'pins': (listing(cdir, f'pins-{label}.before'), listing(cdir, f'pins-{label}.after'))}


def words(said):
    """The refusal's figures, from what a run said -> {name: value} (cmd a str, the rest int), or None."""
    m = REFUSAL.search(said)
    if not m:
        return None
    return {k: v if k == 'cmd' else int(v) for k, v in m.groupdict().items()}


ANY = object()


def bound_wanted(label, runs):
    """The bound the table says LABEL is given: ANY for a probe (any bound under the least), None for none,
    else from the least its command's probe gave (`Give --bound M`, which the course reads)."""
    cmd, rule = CASES[label][:2]
    if rule == 'probe':
        return ANY
    if rule == NONE:
        return None
    probe = runs[PROBE[cmd]]
    w = None if probe['skipped'] else words(probe['said'])
    if w is None:
        raise RigError(f'{label} ran with no least bound from {PROBE[cmd]}')
    return w['give'] + {'least-1': -1, 'least': 0, 'least+4096': 4096}[rule]


def judge_refused(label, run, size, dirty, probe=None):
    """refused_LABEL and least_LABEL for a run that must be refused under the least. PROBE: the probe's words of
    the same command, for a run at least-1."""
    cmd = CASES[label][0]
    w = words(run['said'])
    if run['rc'] == '0':
        r = ('FAILED', f'{cmd} --bound {run["bound"]} ended 0 under the floor: made, not refused: {run["said"][:300]}')
    elif run['rc'] != str(EXIT_REFUSED):
        r = ('FAILED', f'{cmd} --bound {run["bound"]} ended {run["rc"]}, not {EXIT_REFUSED}: {run["said"][:300]}')
    elif w is None:
        r = ('FAILED', f'{cmd} --bound {run["bound"]} ended {EXIT_REFUSED} without the refusal\'s words: '
                       f'{run["said"][:300]}')
    elif w['cmd'] != cmd or w['bound'] != run['bound']:
        r = ('FAILED', f'the refusal names `{w["cmd"]} --bound {w["bound"]}`, not `{cmd} --bound {run["bound"]}`')
    else:
        r = ('ok', f'exit {EXIT_REFUSED}: --bound {run["bound"]} under the least {w["least"]}')
    lines = [(f'refused_{label}', *r)]
    if w is None:
        lines.append((f'least_{label}', 'INFO', 'no refusal\'s words to read'))
        return lines
    wrong = []
    f = floor_of(dirty)
    if w['dirty'] != dirty:
        wrong.append(f'zfs_dirty_data_max {w["dirty"]}, where the module read {dirty}')
    if w['floor'] != floor_of(w['dirty']):
        wrong.append(f'the floor {w["floor"]}, not {floor_of(w["dirty"])} '
                     f'({FLOOR_MULTIPLE} x {w["dirty"]} in {REGION >> 20} MiB regions)')
    if w['labels'] != LABELS:
        wrong.append(f'the labels {w["labels"]}, not {LABELS}')
    if w['copies'] != copies_bound(size):
        wrong.append(f'the copies\' bound {w["copies"]}, not {copies_bound(size)} for {size} bytes')
    if w['state'] <= SMALL_FILES:
        wrong.append(f'the state {w["state"]}, not above the small files\' {SMALL_FILES} and the two maps')
    if w['least'] != w['floor'] + w['copies'] + w['state'] + w['labels']:
        wrong.append(f'the least {w["least"]}, not the sum {w["floor"] + w["copies"] + w["state"] + w["labels"]}')
    if w['give'] != w['least']:
        wrong.append(f'`Give --bound {w["give"]}` and the least {w["least"]}')
    if w['bound'] >= w['least']:
        wrong.append(f'the bound {w["bound"]} is not under the least {w["least"]}')
    if probe is not None and probe['least'] != w['least']:
        wrong.append(f'the least {w["least"]}, where the probe said {probe["least"]} on the same node')
    if wrong:
        lines.append((f'least_{label}', 'FAILED', '; '.join(wrong)))
    else:
        lines.append((f'least_{label}', 'ok', f'floor {f} (3 x {dirty}), copies {w["copies"]}, state {w["state"]}, '
                                              f'labels {w["labels"]}: least {w["least"]}'))
    return lines


def listings_missing(run):
    for what, (before, after) in (('the bucket\'s listing', run['bucket']), ('snap/ct\'s pins', run['pins'])):
        if before is None or after is None:
            return f'{what} before or after the run is missing or its command failed'
    return None


def judge_nothing(label, run):
    """nothing_made_LABEL: no directory, the bucket and snap/ct's pins as they were."""
    key = f'nothing_made_{label}'
    if run['before'] != 'absent':
        return key, 'ERROR', f'its directory was there before the run: {run["before"][:120]}'
    missing = listings_missing(run)
    if missing:
        return key, 'ERROR', missing
    wrong = []
    if run['after'] != 'absent':
        wrong.append(f'a directory holding {run["after"][:120] or "nothing"}')
    new = sorted(run['bucket'][1] - run['bucket'][0])
    if new:
        wrong.append(f'{len(new)} new in the bucket: {" ".join(new[:5])}')
    if run['pins'][0] != run['pins'][1]:
        wrong.append(f'snap/ct\'s pins {sorted(run["pins"][0])} became {sorted(run["pins"][1])}')
    if wrong:
        return key, 'FAILED', 'the refusal left ' + '; '.join(wrong)
    return key, 'ok', f'no directory, nothing new in the bucket ({len(run["bucket"][1])} entries), pins as they were'


def judge_unchanged(label, run):
    """unchanged_LABEL (a run again): its directory, every file's bytes in it, the bucket and snap/ct's pins
    as they were before the run."""
    key = f'unchanged_{label}'
    if run['before'] in ('absent', ''):
        return key, 'ERROR', 'the clone\'s directory was not there before the run again'
    missing = listings_missing(run)
    if missing or None in run['sums']:
        return key, 'ERROR', missing or 'the digests of the directory\'s files before or after are missing'
    wrong = []
    if run['after'] != run['before']:
        wrong.append(f'the directory held {cc.flat(run["before"])}, then {cc.flat(run["after"])}')
    elif run['sums'][0] != run['sums'][1]:
        a, b = set(run['sums'][0].splitlines()), set(run['sums'][1].splitlines())
        wrong.append('files changed: ' + ' '.join(sorted(ln.split()[-1] for ln in b - a))[:200])
    if run['bucket'][0] != run['bucket'][1]:
        new, gone = run['bucket'][1] - run['bucket'][0], run['bucket'][0] - run['bucket'][1]
        wrong.append(f'the bucket: {len(new)} new, {len(gone)} gone: {" ".join(sorted(new | gone)[:5])}')
    if run['pins'][0] != run['pins'][1]:
        wrong.append(f'snap/ct\'s pins {sorted(run["pins"][0])} became {sorted(run["pins"][1])}')
    if wrong:
        return key, 'FAILED', 'the run again changed ' + '; '.join(wrong)
    return key, 'ok', 'the directory, its files, the bucket and the pins as they were'


def judge_again(label, run, raised):
    """again_LABEL: a clone run again with the bound its volume was made with, after the raise: exit 0."""
    key = f'again_{label}'
    if run['rc'] != '0':
        return key, 'FAILED', (f'clone {said_bound(run["bound"])} run again with its own bound at zfs_dirty_data_max '
                               f'{raised} ended {run["rc"]}: {run["said"][:300]}')
    return key, 'ok', f'exit 0 with {said_bound(run["bound"])} at zfs_dirty_data_max {raised}'


def judge_other(label, run, recorded):
    """refused_LABEL for a clone run again with another bound than RECORDED (its volume's; None for none)."""
    key = f'refused_{label}'
    want_r, want_g = said_bound(recorded), said_bound(run['bound'])
    if run['rc'] == '0':
        return key, 'FAILED', f'made with {want_r}, run again with {want_g}: ended 0, the volume taken'
    if run['rc'] != str(EXIT_REFUSED):
        return key, 'FAILED', f'{want_g} on a clone made with {want_r} ended {run["rc"]}, not {EXIT_REFUSED}: ' \
                              f'{run["said"][:300]}'
    m = OTHER.search(run['said'])
    if not m:
        return key, 'FAILED', f'{want_g} on a clone made with {want_r} ended {EXIT_REFUSED} without the other ' \
                              f'bound\'s words: {run["said"][:300]}'
    if (m.group('recorded'), m.group('given')) != (want_r, want_g):
        return key, 'FAILED', (f'the refusal names `made with {m.group("recorded")}` and `gives {m.group("given")}`, '
                               f'not {want_r} and {want_g}')
    return key, 'ok', f'exit {EXIT_REFUSED}: made with {want_r}, given {want_g}'


def judge_made(label, run):
    key = f'made_{label}'
    if run['rc'] != '0':
        return key, 'FAILED', (f'{CASES[label][0]} {said_bound(run["bound"])} ended {run["rc"]}: '
                               f'{run["said"][:300]}')
    if run['after'] in ('absent', ''):
        return key, 'FAILED', f'{CASES[label][0]} ended 0 and its directory holds nothing'
    return key, 'ok', f'made with {said_bound(run["bound"])}'


def first_key(label):
    return {'refused': 'refused', 'made': 'made', 'again': 'again', 'other': 'refused'}[CASES[label][2]] \
        + f'_{label}'


def judge_runs(runs, size, dirty, labels, raised=None):
    """The runs LABELS of CASES, in order -> lines. DIRTY: the value read when they ran under the least."""
    lines = []
    for label in labels:
        cmd, rule, want, _, of = CASES[label]
        run = runs[label]
        if run['skipped']:
            lines.append((first_key(label), 'INFO', f'not run: {run["skipped"]}'))
            continue
        if run['cmd'] != cmd:
            raise RigError(f'{label} ran {run["cmd"]}, where CASES says {cmd}')
        b = bound_wanted(label, runs)
        if b is not ANY and b != run['bound']:
            raise RigError(f'{label} ran with {said_bound(run["bound"])}, where CASES says {rule}: {said_bound(b)}')
        if of is not None and (runs[of]['skipped'] or runs[of]['rc'] != '0'):
            raise RigError(f'{label} ran again {of}, which was not made')
        if want == 'refused':
            probe = None
            if rule != 'probe':
                probe = words(runs[PROBE[cmd]]['said'])
            lines += judge_refused(label, run, size, dirty, probe)
            lines.append(judge_nothing(label, run))
        elif want == 'made':
            lines.append(judge_made(label, run))
        elif want == 'again':
            lines.append(judge_again(label, run, raised))
            lines.append(judge_unchanged(label, run))
        else:
            lines.append(judge_other(label, run, runs[of]['bound']))
            lines.append(judge_unchanged(label, run))
    return lines


def judge_raised(dirty0, low, raised):
    """raised: the course put the value back and the floor from it is above the floor at create, so that a
    bound made at the least is under the floor (ERROR otherwise)."""
    if raised is None:
        return 'raised', 'ERROR', 'no dirty-raised.txt: the course did not raise zfs_dirty_data_max'
    if raised != dirty0:
        return 'raised', 'ERROR', f'zfs_dirty_data_max read {raised} after the raise, not the node\'s {dirty0}'
    if floor_of(raised) <= floor_of(low):
        return 'raised', 'ERROR', (f'the floor from {raised} ({floor_of(raised)}) is not above the floor at create '
                                   f'({floor_of(low)}): a bound made at the least is not under the floor')
    return 'raised', 'ok', (f'zfs_dirty_data_max {low} at create, {raised} after: the floor {floor_of(low)} '
                            f'became {floor_of(raised)}, the least bound by {floor_of(raised) - floor_of(low)} more')


def judge_serve(k, start, st, bound, dirty):
    """start_K, under_floor_K, figures_K. START: start-K.txt (None: not run); ST: the status read then."""
    if start is None:
        return [(f'start_{k}', 'ERROR', f'not run: no start-{k}.txt, while the volume made at the least was there '
                                        f'to serve')]
    if start.strip() != 'ready':
        what = 'after zfs_dirty_data_max was raised past its bound' if SERVES[k][1] == '1' else 'at create\'s value'
        return [(f'start_{k}', 'FAILED', f'serve {k} {what} did not come ready: {cc.flat(start)}')]
    lines = [(f'start_{k}', 'ok', f'ready, zfs_dirty_data_max {dirty}')]
    want = SERVES[k][1]
    got = st.get(UNDER_KEY)
    if got is None:
        lines.append((f'under_floor_{k}', NOT_BUILT, f'the status has no {UNDER_KEY}'))
    elif got != want:
        lines.append((f'under_floor_{k}', 'FAILED', f'{UNDER_KEY} {got}, not {want} (bound {bound}, floor '
                                                    f'{floor_of(dirty)})'))
    else:
        lines.append((f'under_floor_{k}', 'ok', f'{UNDER_KEY} {got}'))
    expect = {'bound': bound, 'dirty': dirty, 'floor': floor_of(dirty)}
    wrong, absent, right = [], [], []
    for key, what in FIGURES:
        v = st.get(key)
        if v is None:
            absent.append(key)
        elif not v.isdigit() or int(v) != expect[what]:
            wrong.append(f'{key} {v}, not {expect[what]}')
        else:
            right.append(f'{key} {v}')
    if wrong:
        if absent:
            wrong.append(f'not in the status: {" ".join(absent)}')
        lines.append((f'figures_{k}', 'FAILED', '; '.join(wrong)))
    elif absent:
        lines.append((f'figures_{k}', 'FAILED' if FIGURES_REQUIRED else 'INFO',
                      f'not in the status: {" ".join(absent)}' + (f'; {"; ".join(right)}' if right else '')))
    else:
        lines.append((f'figures_{k}', 'ok', '; '.join(right)))
    return lines


# The line a start under the floor says (serve.rs, under_floor_said), field
# by field: each is held to its own value.
START_LINE = re.compile(r'the bound (?P<bound>\d+) is under the least this node allows now, (?P<least>\d+) bytes: '
                        r'the floor (?P<floor>\d+) is (?P<multiple>\d+) x zfs_dirty_data_max (?P<now>\d+) now, in '
                        r'4 MiB regions \((?P<made>\d+) when the volume was made\)')


def judge_start_line(log, bound, low, raised, built):
    """start_line: a line of serve 2's standard error in the words of a start under the floor, whose fields
    are each its own: the bound, the least now, the floor now, the multiple, the value now and the value at
    create. The bound is the least at LOW (the volume made at it), so the least now is it with the floor now
    for the floor then. BUILT: serve 2's status has cache_under_floor; without it, no line is NOT_BUILT."""
    want = {'bound': bound, 'least': bound - floor_of(low) + floor_of(raised), 'floor': floor_of(raised),
            'multiple': FLOOR_MULTIPLE, 'now': raised, 'made': low}
    for ln in (log or '').splitlines():
        m = START_LINE.search(ln)
        if m is None:
            continue
        wrong = [f'{k} {m[k]}, not {v}' for k, v in want.items() if int(m[k]) != v]
        if wrong:
            return 'start_line', 'FAILED', f'{"; ".join(wrong)}: {cc.flat(ln)[:300]}'
        return 'start_line', 'ok', cc.flat(ln)[:300]
    return 'start_line', 'FAILED' if built else NOT_BUILT, (
        'no line of serve 2\'s standard error says the bound is under the least this node allows now, '
        f'with the floor and zfs_dirty_data_max now and when the volume was made (want '
        + ', '.join(f'{k} {v}' for k, v in want.items()) + ')'
        + ('' if built else f' (its status has no {UNDER_KEY})'))


def read_work(text):
    out = {}
    for ln in (text or '').splitlines():
        k, _, v = ln.partition('\t')
        out[k] = v.strip()
    for k in ('written', 'rc', 'ended'):
        if k not in out:
            raise RigError(f'work.tsv has no {k}')
    return out


STORE_BACK = re.compile(r'back (\d+)')


def judge_work(work, bound):
    w = number(work['written'], 'work.tsv written')
    if work['ended'] == 'stalled':
        want, reached, read = work.get('want', '?'), work.get('want_s', '-'), work.get('read_s', '-')
        if not reached.isdigit():
            how = f'did not reach its {want} bytes'
        elif read.isdigit():
            how = (f'reached its {want} bytes {reached} s after the store went down, a status read showed the count '
                   f'{read} s in, and none said the volume past its bound')
        else:
            how = (f'reached its {want} bytes {reached} s after the store went down and no status read from there on '
                   f'showed the count')
        # written is the writer's final count: the course reads it once the writer has stopped or was killed,
        # so it can be past what the stall found (its bytes not reached).
        return 'workload', 'ERROR', (f'the writer stalled with the store down: it {how} in {work.get("seconds", "?")} '
                                     f's (UNDER_DOWN_S), {w} bytes written by the time it stopped; the rig\'s, '
                                     f'not premise_past: the count is not judged')
    if work['ended'] != 'yes':
        return 'workload', 'FAILED', f'the writer had not ended at its limit, {w} bytes written: writes held'
    if work['rc'] != '0':
        return 'workload', 'FAILED', f'the writer ended {work["rc"]} after {w} bytes'
    store = work.get('store')
    back = STORE_BACK.fullmatch(store or '')
    if store != 'down' and not back:
        return 'workload', 'ERROR', (f'work.tsv does not say object storage was down for the work (store '
                                     f'{store or "missing"}): the course did not do what it says')
    if w <= bound:
        return 'workload', 'ERROR', f'the writer wrote {w} bytes, not more than the bound {bound}'
    said = ('object storage down throughout' if not back else
            f'object storage brought back {back.group(1)} s in, the writer not ended')
    if work.get('want_s', '').isdigit():
        said += f', its bytes reached {work["want_s"]} s in'
    return 'workload', 'ok', (f'{w} bytes written, {w / bound:.1f} x the bound, in {work.get("seconds", "?")} s, '
                              f'{said}{said_past(work)}')


PAST_SAID = {'yes': 'the status said past the bound', 'no': 'the status not past the bound at UNDER_PAST_S'}


def said_past(work):
    """How the writer's asking for more ended (work.tsv's past, files and live_files), or '' where work.tsv
    has none (a course from before the writer asked the status)."""
    past, files, live = work.get('past'), work.get('files', ''), work.get('live_files', '')
    if past not in PAST_SAID:
        return ''
    passes = ''
    if files.isdigit() and live.isdigit() and int(live):
        passes = f', {int(files) / int(live):.1f} passes of {live} files'
    when = ''
    if work.get('past_s', '').isdigit():
        when += f', {work["past_s"]} s after the store went down'
    if work.get('checks', '').isdigit():
        when += f', at the status read {work["checks"]} from the bytes on'
    return f'; {PAST_SAID[past]} after {files or "?"} files{passes}{when}'


def judge_pool(text):
    """pool_clean from `zpool status -p POOL`."""
    if not text:
        return 'pool_clean', 'ERROR', 'no zpool status'
    wrong = []
    m = re.search(r'^\s*state:\s*(\S+)', text, re.M)
    if not m or m.group(1) != 'ONLINE':
        wrong.append(f'state {m.group(1) if m else "missing"}')
    rows = 0
    for ln in text.splitlines():
        f = ln.split()
        if len(f) >= 5 and f[1] in ('ONLINE', 'DEGRADED', 'FAULTED', 'OFFLINE', 'UNAVAIL', 'REMOVED') \
                and all(x.isdigit() for x in f[2:5]):
            rows += 1
            if f[2:5] != ['0', '0', '0']:
                wrong.append(f'{f[0]} read {f[2]} write {f[3]} cksum {f[4]}')
    if not rows:
        wrong.append('no vdev row')
    if not re.search(r'^errors: No known data errors', text, re.M):
        wrong.append('data errors')
    if wrong:
        return 'pool_clean', 'FAILED', '; '.join(wrong)
    return 'pool_clean', 'ok', f'ONLINE, {rows} rows with no error'


def judge_past(st):
    seen = [f'{k} {st[k]}' for k in PAST_KEYS if k in st]
    return 'past_bound', 'INFO', '; '.join(seen) if seen else 'no figure of the bound in the status'


HOLD_WORDS = ('none', 'bound', 'free_space', 'enospc')
COUNT_KEYS = ('cache_used_image', 'cache_used_copies', 'cache_used_state', 'cache_overshoot', 'cache_overshoot_max')


def judge_count(work, end, bound, premise=True):
    """count: the count of step 2 in the status after the work (WORK) and after the export (END). PREMISE
    false: premise_past does not hold, and a most of 0 is not judged."""
    if not any(k in st for st in (work, end) for k in COUNT_KEYS + ('cache_hold',)):
        return 'count', NOT_BUILT, 'the status has none of the count\'s keys (step 2)'
    wrong, said = [], []
    for when, st in (('after the work', work), ('after the export', end)):
        missing = [k for k in COUNT_KEYS + ('cache_hold',) if k not in st]
        if missing:
            wrong.append(f'{when}: not in the status: {" ".join(missing)}')
            continue
        bad = [k for k in COUNT_KEYS if not st[k].isdigit()]
        if bad:
            wrong.append(f'{when}: not a number: ' + '; '.join(f'{k} {st[k]!r}' for k in bad))
            continue
        used = sum(int(st[k]) for k in COUNT_KEYS[:3])
        over, most = int(st['cache_overshoot']), int(st['cache_overshoot_max'])
        if over != max(used - bound, 0):
            wrong.append(f'{when}: cache_overshoot {over}, not the used {used} less the bound {bound} '
                         f'({max(used - bound, 0)})')
        if most < over:
            wrong.append(f'{when}: cache_overshoot_max {most} under cache_overshoot {over}')
        if st['cache_hold'] not in HOLD_WORDS:
            wrong.append(f'{when}: cache_hold {st["cache_hold"]!r}, not one of {"/".join(HOLD_WORDS)}')
        said.append(f'{when}: used {used}, overshoot {over}, most {most}, hold {st["cache_hold"]}')
    if not wrong and int(end['cache_overshoot_max']) < int(work['cache_overshoot_max']):
        wrong.append(f'cache_overshoot_max fell from {work["cache_overshoot_max"]} after the work to '
                     f'{end["cache_overshoot_max"]} after the export')
    if wrong:
        return 'count', 'FAILED', '; '.join(wrong)
    if int(work['cache_overshoot_max']) == 0:
        if not premise:
            return 'count', 'ERROR', (f'not judged: its premise does not hold (premise_past): the writer did not '
                                      f'take the volume past its bound by the count: {said[0]}')
        return 'count', 'ERROR', f'the writer did not take the volume past its bound by the count: {said[0]}'
    return 'count', 'ok', '; '.join(said)


# work-trail.tsv's columns, its first line (cache-under-record.sh's UNDER_TRAIL_COLUMNS): the second from
# the store's going down, the files written, four of the status's figures and the pool's alloc and frag.
TRAIL_COLUMNS = ('seconds', 'files', 'used_image', 'used_copies', 'evicted', 'passes', 'alloc', 'frag')


def read_trail(text):
    """work-trail.tsv -> its lines after the first, each {column: value}. RigError where the first line is
    not TRAIL_COLUMNS or a line has not one field a column."""
    lines = (text or '').splitlines()
    if not lines:
        return []
    if tuple(lines[0].split('\t')) != TRAIL_COLUMNS:
        raise RigError(f'work-trail.tsv\'s first line is {lines[0]!r}, not the columns {" ".join(TRAIL_COLUMNS)}')
    rows = []
    for ln in lines[1:]:
        f = ln.split('\t')
        if len(f) != len(TRAIL_COLUMNS):
            raise RigError(f'work-trail.tsv has a line of {len(f)} fields, not {len(TRAIL_COLUMNS)}: {ln!r}')
        rows.append(dict(zip(TRAIL_COLUMNS, f)))
    return rows


def latest_read(rows):
    """The writer's latest read among work-trail.tsv's ROWS: the last of the lines with the most files. The
    course's reads in the background come before the writer's bytes, so they hold fewer files than any of the
    writer's, but one begun just before the bytes can be written after the writer's first line."""
    def files(row):
        return int(row['files']) if row['files'].isdigit() else -1
    most = max(files(r) for r in rows)
    return [r for r in rows if files(r) == most][-1]


def trail_said(text):
    """The writer's latest read in work-trail.tsv (TEXT, None where there is none; latest_read) in words, or
    what is wrong with it: the premise's line says it rather than end the check."""
    if text is None:
        return 'no work-trail.tsv'
    try:
        rows = read_trail(text)
    except RigError as e:
        return str(e)
    if not rows:
        return 'work-trail.tsv has no status read'
    return (f'the trail\'s latest read ({len(rows)} status reads): '
            + ', '.join(f'{k} {v}' for k, v in latest_read(rows).items()))


def judge_premise_past(work, st, trail):
    """premise_past: None where it held (work.tsv's past not no, or the status after the work ST with a most
    above 0), else the rig's ERROR, with the bytes written and the trail's latest read (TRAIL: work-trail.tsv,
    or None)."""
    if work.get('past') != 'no':
        return None
    most = st.get('cache_overshoot_max', '')
    if most.isdigit() and int(most) > 0:
        return None
    return 'premise_past', 'ERROR', (
        f'the touched set stayed under the bound after {work.get("written", "?")} bytes written '
        f'({work.get("files", "?")} files, {work.get("checks", "?")} status reads, {work.get("seconds", "?")} s): '
        f'the status not past the bound at UNDER_PAST_S, the count\'s premise; {trail_said(trail)}')


STATE_FILES = ('copies.img', 'present.map', 'intent.map')


def read_sizes(text):
    """sizes-X.txt -> {file: length, or None where absent}, or None where the course left none."""
    if text is None:
        return None
    out = {}
    for ln in text.splitlines():
        name, _, v = ln.partition(' ')
        if name in STATE_FILES:
            out[name] = int(v) if v.strip().isdigit() else None
    return out if set(out) == set(STATE_FILES) else None


def judge_count_files(a, st, b):
    """count_files: the count at rest held to the files (status.rs, version 24): cache_used_copies is
    copies.img's length, cache_used_state present.map's and intent.map's lengths and SMALL_FILES, and
    cache_reserve is cache_floor. A: the lengths before the status ST; B: after it. A file absent counts 0."""
    if a is None or b is None:
        return 'count_files', 'ERROR', 'the course left no lengths of the volume\'s files (sizes-a.txt, sizes-b.txt)'
    if a != b:
        return 'count_files', 'ERROR', f'the files were not at rest: {a} before the status, {b} after'
    keys = ('cache_used_copies', 'cache_used_state', 'cache_reserve', 'cache_floor')
    if not any(k in st for k in keys):
        return 'count_files', NOT_BUILT, 'the status has none of the count\'s keys (step 2)'
    missing = [k for k in keys if not (st.get(k) or '').isdigit()]
    if missing:
        return 'count_files', 'FAILED', f'not in the status, or not a number: {" ".join(missing)}'
    length = {k: v or 0 for k, v in b.items()}
    state = length['present.map'] + length['intent.map'] + SMALL_FILES
    wrong = []
    if int(st['cache_used_copies']) != length['copies.img']:
        wrong.append(f'cache_used_copies {st["cache_used_copies"]}, not copies.img\'s length {length["copies.img"]}')
    if int(st['cache_used_state']) != state:
        wrong.append(f'cache_used_state {st["cache_used_state"]}, not present.map {length["present.map"]} + '
                     f'intent.map {length["intent.map"]} + {SMALL_FILES} = {state}')
    if st['cache_reserve'] != st['cache_floor']:
        wrong.append(f'cache_reserve {st["cache_reserve"]}, not cache_floor {st["cache_floor"]}')
    if wrong:
        return 'count_files', 'FAILED', '; '.join(wrong)
    return 'count_files', 'ok', (f'copies {length["copies.img"]}, state {state} (present.map {length["present.map"]}, '
                                 f'intent.map {length["intent.map"]}), reserve {st["cache_reserve"]}')


def judge_rest(st):
    if st.get('upload_state') == 'idle' and st.get('cuts_held') == '0':
        return 'at_rest', 'ok', f'idle with no cut held after {st.get("seconds", "?")} s'
    return 'at_rest', 'FAILED', (f'upload_state {st.get("upload_state", "missing")}, cuts_held '
                                 f'{st.get("cuts_held", "missing")} {st.get("seconds", "?")} s after the export')


def judge(rdir, rep, waiting=None):
    """The course's lines into REP, the pins of WAITING (or of the table WAITING given) read as it says."""
    w = Waiting(rep, waiting)
    judge_pins(rdir, w)
    w.finish()


def judge_pins(rdir, rep):
    cdir = os.path.join(rdir, 'u')
    for pin, why in cc.read_verdicts(cc.text(cdir, 'verdicts.tsv', must=False) or ''):
        rep.put(f'course_{pin}', 'FAILED', why)
    size = number(cc.text(cdir, 'size.txt'), 'size.txt')
    dirty0 = number(cc.text(cdir, 'dirty-0.txt'), 'dirty-0.txt')
    low = number(cc.text(cdir, 'dirty-low.txt'), 'dirty-low.txt')
    raised_t = cc.text(cdir, 'dirty-raised.txt', must=False)
    raised = None if raised_t is None else number(raised_t, 'dirty-raised.txt')
    runs = {label: run_facts(cdir, label) for label in CASES}
    for line in judge_runs(runs, size, low, [x for x in CASES if CASES[x][3] == 'low']):
        rep.put(*line)
    later = [x for x in CASES if CASES[x][3] == 'raised']
    if raised is not None or any(not runs[x]['skipped'] for x in later) \
            or cc.text(cdir, 'start-2.txt', must=False) is not None:
        line = judge_raised(dirty0, low, raised)
        rep.put(*line)
        if line[1] != 'ok':
            return
    for line in judge_runs(runs, size, low, later, raised):
        rep.put(*line)
    served = runs[SERVED]
    if served['skipped'] or served['rc'] != '0':
        rep.put('start_1', 'INFO', f'not run: no volume made at the least ({SERVED})')
        return
    bound = served['bound']
    dirty = {'low': low, 'raised': raised}
    for k, (when, _) in SERVES.items():
        start = cc.text(cdir, f'start-{k}.txt', must=False)
        st = cc.read_status(cc.text(cdir, f'status-{k}.txt', must=False) or '')
        for line in judge_serve(k, start, st, bound, dirty[when]):
            rep.put(*line)
        if start is None or start.strip() != 'ready':
            return
    rep.put(*judge_start_line(cc.text(cdir, 'serve-2.log', must=False), bound, low, raised, UNDER_KEY in st))
    work_t = cc.text(cdir, 'work.tsv', must=False)
    if work_t is None:
        rep.put('workload', 'ERROR', 'not run: no work.tsv after serve 2 came ready')
        return
    work = read_work(work_t)
    rep.put(*judge_work(work, bound))
    if work['ended'] == 'stalled':
        # The course ended at the stall (the rig's error): nothing after the work was read.
        return
    rep.put(*judge_pool(cc.text(cdir, 'pool-status.txt', must=False)))
    work_st = cc.read_status(cc.text(cdir, 'status-work.txt', must=False) or '')
    rep.put(*judge_past(work_st))
    premise = judge_premise_past(work, work_st, cc.text(cdir, 'work-trail.tsv', must=False))
    if premise is not None:
        rep.put(*premise)
    rep.put(*judge_count(work_st, cc.read_status(cc.text(cdir, 'end-status.txt') or ''), bound, premise is None))
    rep.put(*judge_count_files(read_sizes(cc.text(cdir, 'sizes-a.txt', must=False)),
                               cc.read_status(cc.text(cdir, 'status-sizes.txt', must=False) or ''),
                               read_sizes(cc.text(cdir, 'sizes-b.txt', must=False))))
    rep.put(*judge_rest(cc.read_status(cc.text(cdir, 'end-status.txt'))))


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not the course cunder: {name}')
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
