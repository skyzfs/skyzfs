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

The runs (at the lowered value D_low of zfs_dirty_data_max):
- refused_LABEL (a run CASES says is refused): exit 2, and the
  refusal's words as the note gives them (REFUSAL), naming the command
  and the bound given. An exit 0 is a bound under the floor accepted.
- least_LABEL: the words' arithmetic: the floor is 3 x D rounded up to
  whole 4 MiB regions, D is the value the module read then (dirty-low),
  the labels 1048576, the copies' bound state::default_bound of the
  volume's size, the least bound the sum of the four, the bound given
  under it, and `Give --bound M` names that least. At LABEL least-1,
  the same least as the probe's of that command.
- nothing_made_LABEL: no directory, the bucket's listing as it was
  before the run, the pins of snap/ct as they were. ERROR where a
  listing is missing (the rig could not show it).
- made_LABEL (a run CASES says is made, at the least bound): exit 0 and
  a directory with the volume's files. A daemon that refuses its own
  least bound (an off-by-one in the check) is caught here.

The starts (SERVES):
- start_K: serve K of the volume made at the least came ready. Serve 2
  follows the raise: a daemon that refuses it is caught here.
- under_floor_K: the status's cache_under_floor is 0 at serve 1 (at
  D_low; a daemon that always says 1 is caught) and 1 at serve 2.
- figures_K: cache_bound, cache_dirty_data_max and cache_floor, where
  the status has them, are the bound, the value the module read and the
  floor from it. FIGURES_REQUIRED says whether one missing is FAILED or
  INFO.
- raised (ERROR only): the course put zfs_dirty_data_max back to the
  node's value, and the floor from it is above the floor at create, so
  that the bound is under the floor at serve 2: else the course did not
  do what it says.
- start_line: serve 2's standard error has a line that names the bound,
  the floor now, and the value now and at create (decimal bytes).

The workload (serve 2):
- workload: the writer wrote more than the bound and ended 0 within its
  limit (ERROR where it wrote less: the rig's).
- pool_clean: `zpool status -p` after it: ONLINE, no read, write or
  checksum errors, no known data errors.
- past_bound (INFO): the status's figures of the bound after the work.
- at_rest: after the export, the uploader came to rest (upload_state
  idle, no cut held).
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

RigError = cc.RigError

# --- The daemon's words and names (M3.8 step 1 and the status of step
# 2, as the design note gives them; not in the tree when this was
# written). Fix them here, and UNDER_* in cache-under-record.sh, when
# step 1 lands. ---
# Exit::Usage, "nothing was done".
EXIT_REFUSED = 2
# The refusal, its whitespace made single spaces (the note wraps it over
# four lines).
REFUSAL = re.compile(
    r"skyzfsd (?P<cmd>create|clone): --bound (?P<bound>\d+) is under the least this node allows, "
    r"(?P<least>\d+) bytes: the floor (?P<floor>\d+) \(3 x zfs_dirty_data_max (?P<dirty>\d+), "
    r"in 4 MiB regions\), the copies' bound (?P<copies>\d+), the state (?P<state>\d+) and the labels "
    r"(?P<labels>\d+)\. Give --bound (?P<give>\d+) or more, or lower zfs_dirty_data_max on this node\. "
    r"Nothing was made\.")
FLOOR_MULTIPLE = 3
REGION = 4 << 20
LABELS = 1 << 20
# state::default_bound (crates/skyzfs-local/src/inplace/state.rs).
COPIES_DIVISOR = 256
COPIES_MIN = 256 << 20
# The status (version 24).
UNDER_KEY = 'cache_under_floor'
FIGURES = (('cache_bound', 'bound'), ('cache_dirty_data_max', 'dirty'), ('cache_floor', 'floor'))
FIGURES_REQUIRED = False
PAST_KEYS = ('cache_past_bound', 'cache_overshoot', 'cache_overshoot_max', 'cache_used_image',
             'cache_used_copies', 'cache_used_state', 'cache_hold', 'cache_writes_held_max', 'intent_named')

# --- The course's table. ---
COURSES = ('cunder',)
# LABEL -> (command, the bound given, what it must end in), in the order
# the course runs them; probe is a bound far under any floor, least-1 and
# least the probe's least of that command less one and as given.
CASES = {
    'crprobe': ('create', 'probe', 'refused'),
    'clprobe': ('clone', 'probe', 'refused'),
    'clunder': ('clone', 'least-1', 'refused'),
    'clat': ('clone', 'least', 'made'),
    'crunder': ('create', 'least-1', 'refused'),
    'crat': ('create', 'least', 'made'),
}
PROBE = {'create': 'crprobe', 'clone': 'clprobe'}
# The volume the starts serve: the one made at the least.
SERVED = 'crat'
# K -> (the value of zfs_dirty_data_max at serve K, cache_under_floor).
SERVES = {1: ('low', '0'), 2: ('raised', '1')}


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
    return {'skipped': None, 'cmd': args[0], 'bound': number(args[1], f'run-{label}.args bound'),
            'rc': cc.text(cdir, f'run-{label}.rc').strip(), 'said': cc.flat(out + ' ' + err),
            'before': cc.text(cdir, f'run-{label}.before').strip(),
            'after': cc.text(cdir, f'run-{label}.dir').strip(),
            'bucket': (listing(cdir, f'bucket-{label}.before'), listing(cdir, f'bucket-{label}.after')),
            'pins': (listing(cdir, f'pins-{label}.before'), listing(cdir, f'pins-{label}.after'))}


def words(said):
    """The refusal's figures, from what a run said -> {name: value} (cmd a str, the rest int), or None."""
    m = REFUSAL.search(said)
    if not m:
        return None
    return {k: v if k == 'cmd' else int(v) for k, v in m.groupdict().items()}


def bound_wanted(label, runs):
    """The bound the table says LABEL is given, or None for a probe (any bound under the least): the least
    its command's probe gave (`Give --bound M`, which the course reads), less one at least-1."""
    cmd, rule, _ = CASES[label]
    if rule == 'probe':
        return None
    w = words(runs[PROBE[cmd]].get('said', '')) if not runs[PROBE[cmd]]['skipped'] else None
    if w is None:
        raise RigError(f'{label} ran with no least bound from {PROBE[cmd]}')
    return w['give'] - 1 if rule == 'least-1' else w['give']


def judge_refused(label, run, size, dirty, probe=None):
    """refused_LABEL and least_LABEL for a run that must be refused. PROBE: the probe's words of the same
    command, for a run at least-1."""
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
    if w['state'] <= 0:
        wrong.append('the state 0')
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


def judge_nothing(label, run):
    """nothing_made_LABEL: no directory, the bucket and snap/ct's pins as they were."""
    key = f'nothing_made_{label}'
    if run['before'] != 'absent':
        return key, 'ERROR', f'its directory was there before the run: {run["before"][:120]}'
    for what, (before, after) in (('the bucket\'s listing', run['bucket']), ('snap/ct\'s pins', run['pins'])):
        if before is None or after is None:
            return key, 'ERROR', f'{what} before or after the run is missing or its command failed'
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


def judge_made(label, run):
    key = f'made_{label}'
    if run['rc'] != '0':
        return key, 'FAILED', (f'{CASES[label][0]} --bound {run["bound"]}, the least bound, ended {run["rc"]}: '
                               f'{run["said"][:300]}')
    if run['after'] in ('absent', ''):
        return key, 'FAILED', f'{CASES[label][0]} ended 0 and its directory holds nothing'
    return key, 'ok', f'made at --bound {run["bound"]}'


def judge_runs(runs, size, dirty):
    """Every run of CASES, in order -> lines."""
    lines = []
    for label, (cmd, rule, want) in CASES.items():
        run = runs[label]
        if run['skipped']:
            lines.append((f'{"refused" if want == "refused" else "made"}_{label}', 'INFO',
                          f'not run: {run["skipped"]}'))
            continue
        if run['cmd'] != cmd:
            raise RigError(f'{label} ran {run["cmd"]}, where CASES says {cmd}')
        b = bound_wanted(label, runs)
        if b is not None and b != run['bound']:
            raise RigError(f'{label} ran with --bound {run["bound"]}, where CASES says {rule}: {b}')
        if want == 'refused':
            probe = None
            if rule != 'probe':
                probe = words(runs[PROBE[cmd]]['said'])
            lines += judge_refused(label, run, size, dirty, probe)
            lines.append(judge_nothing(label, run))
        else:
            lines.append(judge_made(label, run))
    return lines


def judge_raised(dirty0, low, raised, bound):
    """raised: the course put the value back and the bound is under the floor from it (ERROR otherwise)."""
    if raised is None:
        return 'raised', 'ERROR', 'no dirty-raised.txt: the course did not raise zfs_dirty_data_max'
    if raised != dirty0:
        return 'raised', 'ERROR', f'zfs_dirty_data_max read {raised} after the raise, not the node\'s {dirty0}'
    if floor_of(raised) <= floor_of(low):
        return 'raised', 'ERROR', (f'the floor from {raised} ({floor_of(raised)}) is not above the floor at create '
                                   f'({floor_of(low)}): the bound {bound} is not under the floor at serve 2')
    return 'raised', 'ok', (f'zfs_dirty_data_max {low} at create, {raised} at serve 2: the floor {floor_of(low)} '
                            f'became {floor_of(raised)}, the least bound by {floor_of(raised) - floor_of(low)} more')


def judge_serve(k, start, st, bound, dirty):
    """start_K, under_floor_K, figures_K. START: start-K.txt (None: not run); ST: the status read then."""
    if start is None:
        return [(f'start_{k}', 'INFO', 'not run')]
    if start.strip() != 'ready':
        what = 'after zfs_dirty_data_max was raised past its bound' if SERVES[k][1] == '1' else 'at create\'s value'
        return [(f'start_{k}', 'FAILED', f'serve {k} {what} did not come ready: {cc.flat(start)}')]
    lines = [(f'start_{k}', 'ok', f'ready, zfs_dirty_data_max {dirty}')]
    want = SERVES[k][1]
    got = st.get(UNDER_KEY)
    if got is None:
        lines.append((f'under_floor_{k}', 'FAILED', f'the status has no {UNDER_KEY}'))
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


def judge_start_line(log, bound, low, raised):
    """start_line: a line of serve 2's standard error that names the bound, the floor now and both values."""
    want = {bound, floor_of(raised), raised, low}
    for ln in (log or '').splitlines():
        if want <= {int(x) for x in re.findall(r'\d+', ln)}:
            return 'start_line', 'ok', cc.flat(ln)[:300]
    return 'start_line', 'FAILED', (f'no line of serve 2\'s standard error names the bound {bound}, the floor '
                                    f'{floor_of(raised)} and zfs_dirty_data_max {raised} and {low}')


def read_work(text):
    out = {}
    for ln in (text or '').splitlines():
        k, _, v = ln.partition('\t')
        out[k] = v.strip()
    for k in ('written', 'rc', 'ended'):
        if k not in out:
            raise RigError(f'work.tsv has no {k}')
    return out


def judge_work(work, bound):
    w = number(work['written'], 'work.tsv written')
    if work['ended'] != 'yes':
        return 'workload', 'FAILED', f'the writer had not ended at its limit, {w} bytes written: writes held'
    if work['rc'] != '0':
        return 'workload', 'FAILED', f'the writer ended {work["rc"]} after {w} bytes'
    if w <= bound:
        return 'workload', 'ERROR', f'the writer wrote {w} bytes, not more than the bound {bound}'
    return 'workload', 'ok', f'{w} bytes written, {w / bound:.1f} x the bound, in {work.get("seconds", "?")} s'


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


def judge_rest(st):
    if st.get('upload_state') == 'idle' and st.get('cuts_held') == '0':
        return 'at_rest', 'ok', f'idle with no cut held after {st.get("seconds", "?")} s'
    return 'at_rest', 'FAILED', (f'upload_state {st.get("upload_state", "missing")}, cuts_held '
                                 f'{st.get("cuts_held", "missing")} {st.get("seconds", "?")} s after the export')


def judge(rdir, rep):
    cdir = os.path.join(rdir, 'u')
    for pin, why in cc.read_verdicts(cc.text(cdir, 'verdicts.tsv', must=False) or ''):
        rep.put(f'course_{pin}', 'FAILED', why)
    size = number(cc.text(cdir, 'size.txt'), 'size.txt')
    dirty0 = number(cc.text(cdir, 'dirty-0.txt'), 'dirty-0.txt')
    low = number(cc.text(cdir, 'dirty-low.txt'), 'dirty-low.txt')
    raised_t = cc.text(cdir, 'dirty-raised.txt', must=False)
    raised = None if raised_t is None else number(raised_t, 'dirty-raised.txt')
    runs = {label: run_facts(cdir, label) for label in CASES}
    for line in judge_runs(runs, size, low):
        rep.put(*line)
    served = runs[SERVED]
    if served['skipped'] or served['rc'] != '0':
        rep.put('start_1', 'INFO', f'not run: no volume made at the least ({SERVED})')
        return
    bound = served['bound']
    dirty = {'low': low, 'raised': raised}
    for k, (when, _) in SERVES.items():
        start = cc.text(cdir, f'start-{k}.txt', must=False)
        if when == 'raised' and start is not None:
            line = judge_raised(dirty0, low, raised, bound)
            rep.put(*line)
            if line[1] != 'ok':
                return
        st = cc.read_status(cc.text(cdir, f'status-{k}.txt', must=False) or '')
        for line in judge_serve(k, start, st, bound, dirty[when]):
            rep.put(*line)
        if start is None or start.strip() != 'ready':
            return
    rep.put(*judge_start_line(cc.text(cdir, 'serve-2.log', must=False), bound, low, raised))
    work_t = cc.text(cdir, 'work.tsv', must=False)
    if work_t is None:
        rep.put('workload', 'INFO', 'not run')
        return
    rep.put(*judge_work(read_work(work_t), bound))
    rep.put(*judge_pool(cc.text(cdir, 'pool-status.txt', must=False)))
    rep.put(*judge_past(cc.read_status(cc.text(cdir, 'status-work.txt', must=False) or '')))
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
