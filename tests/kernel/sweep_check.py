#!/usr/bin/env python3
"""The sweep rig's judge (M4.T0's sweep courses, docs/skyzfs-sweep-courses-plan.md
§2): course S0, `srestart`, a forced sweep at a restart, judged EXACT.

    sweep_check.py NAME DIR LOG BASE DEV_BYTES     (cut-record.sh's CUT_CHECK)
    sweep_check.py last-write PUT_LOG REFS_KEY     (the course's quiet wait)
    sweep_check.py quiet-after OBJECTS STATUS REFS_KEY

The course (sweep-record.sh's rec_srestart) loads a pool through a daemon
that uploads but does not sweep (instance 1), exports it, lets the
uploader come to rest and stops it with SIGTERM. A second instance serves
the volume with `--sweep` (and `--sweep-first-s 86400`, so that no sweep
runs but the ones asked) and nothing writes to the device. After the
quiet premise it forces a sweep (`skyzfsd sweep --force`), stops the
daemon, and node B checks the store at rest with `fsck --exact`. A
restart empties the daemon's known window of 64 cuts (`publish.rs:592`),
so the roots are the refs and head's parent alone: the question is
whether that sweep leaves exactly their closure, which §4's final
account of the soak rests on. The answer is recorded either way
(`s0_answer`), and this judge says what each answer means.

The evidence (the plan's §2): E1, every request the daemon sent to
object storage, through the counting proxy (`proxy/put-log.tsv`,
put_count.py's columns, CLOCK_MONOTONIC); E2, node B's `objects` listing
(sizes and the store's times); E3, node B's `fsck --exact` and `fsck`;
E5, the status's `sweep*` keys. E3 is computed by the same mark as the
sweep: it is not independent of the daemon.

**Premises** (the rig's; a miss is an ERROR line and exit 2, and the pins
are then shown NOT JUDGED with what they saw). `fsck --exact` marks with
no age margin and none of a running daemon's own roots, so on a correct
daemon it reports a key as `extra` in these cases, each a premise here:

- `premise_garbage`: instance 1 committed at least 3 cuts (E1: 3 `commit/`
  PUTs answered), so that the restart has commits beyond head and head's
  parent to collect: without them the question is not asked.
- `premise_sweep_on`: the second instance sweeps (`sweep_sweeping 1`).
- `premise_quiet_before`: no PUT or POST but of `refs` sent or answered
  in the 35 s before the judged sweep was asked (E1): 15 s of the
  sweep's age margin, a third of the lease's 30 s (how far the sweep's
  reference, the `LastModified` of `refs`, can lag) and 10 s of slack.
- `premise_quiet_after`, the check that decides: every key but `refs` in
  E2's listing after the sweep is older than `sweep_last_reference_ms`
  less 16 s (the margin and a second of slack), both on the store's
  clock. A key kept for its age is an `extra` of `fsck --exact` on a
  correct daemon. The course sweeps again (three tries at most) while it
  does not hold; the judged sweep is its last.
- `premise_window`: the second instance committed at most two cuts before
  the judged sweep (E1): its known window then holds no commit but head
  and head's parent, which are roots anyway. More would be `extra`.
- `premise_no_publish`: no publish pending at the sweep (`publish_pending`
  0 or absent from the status): a pending publish's commit and manifests
  are the daemon's roots and no row's.
- `premise_no_reader`: no reader pin row (`skyzfs/reader/`) before the
  judged sweep nor at rest (node B `rows`): one expired within the sweep's
  margin keeps its commit at the sweep and not in `fsck --exact`.
- `premise_no_cut_after`: no cut committed between the judged sweep and
  the fsck: no `commit/` PUT begun after the ask (E1), and head as node B
  read it after the sweep is head at rest. Such a cut makes the old
  head's parent an `extra`.

**Pins** (FAILED is a verdict, exit 1): `pin_stops` (both instances end
0 on SIGTERM), `pin_sweep_accepted` (the ask is answered `accepted`),
`pin_sweep_done` (E5: the judged sweep was forced and ended `done`),
`pin_exact` (S0: `fsck --exact` at rest exits 0 with no line but
`fsck clean`), `pin_fsck` (plain `fsck`, every ref's closure, clean).

**Controls** (the table EXPECTED; one that differs from it is exit 1):
each rule above given the run's own evidence with one thing falsified,
which must give `caught`: `ctl_extra` (one planted key added to E2 and
named `extra` in E3, the exit code left 0), `ctl_missing` (a key of E2
named `missing`), `ctl_young` (a key of E2 put 10 s before the
reference), `ctl_busy` (a segment PUT 10 s before the ask added to E1),
`ctl_window` (three commits of the second instance added to E1),
`ctl_cut_after` (a commit PUT after the ask added to E1), `ctl_reader`
(a reader row), `ctl_pending` (a publish pending). `ctl_store_extra` is
the one control on the real store: after the judged evidence was taken,
the rig PUT a key under the volume's prefix that nothing reaches
(`planted-key.txt`, straight to MinIO) and ran `fsck --exact` again: it
must name exactly that key more, and the exact rule must catch it.

INFO lines: `s0_answer`, `s0_cut_came` (whether the second instance
committed a cut, the plan's "recorded beside the verdict"),
`s0_deleted` (E1's DELETEs of the judged sweep by phase beside E5's
counts), `s0_sweep` (E5), `s0_tries`, `s0_e1_e2` (E2 at rest against
what E1 put and did not delete).

results.tsv gets the lines (KEY, VERDICT, DETAIL), which cut_summary.py
prints. Each detail says what it rests on: `server`, `rig` (a premise),
or `check` (a control). Exit 0: every line holds. Exit 1: a verdict.
Exit 2: the rig's own error, which is also what any exception ends in.
"""
import os
import sys
import time

COURSES = ('srestart',)
QUIET_BEFORE_NS = 35 * 10**9
QUIET_AFTER_MS = 16_000
WINDOW_MAX = 2
GARBAGE_MIN = 3
READER_PREFIX = 'skyzfs/reader/'
PLANTED = 'rig/ctl-extra'
CONTROLS = ('ctl_extra', 'ctl_missing', 'ctl_young', 'ctl_busy', 'ctl_window', 'ctl_cut_after', 'ctl_reader',
            'ctl_pending', 'ctl_store_extra')
# control -> course -> what it must give: 'caught', or a tuple of the
# answers allowed while runs have not shown which (none here).
EXPECTED = {c: {'srestart': 'caught'} for c in CONTROLS}
WRITES = ('PUT', 'POST')
PHASES = ('manifest', 'commit', 'node', 'seg')


class RigError(Exception):
    """The rig's own error: exit 2."""


def flat(text):
    return ' '.join(str(text).split())


# ------------------------------------------------------------------ readers
def read_put_log(text):
    """put_count.py's log -> [request dicts], by seq. The `total` line is skipped."""
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith('total\t'):
            continue
        f = line.split('\t')
        if len(f) != 12:
            raise RigError(f'put-log.tsv line {n} has {len(f)} columns, not 12: {line[:120]!r}')
        try:
            out.append({'seq': int(f[0]), 'begin': int(f[1]), 'end': int(f[2]), 'method': f[3], 'key': f[4],
                        'status': f[8], 'outcome': f[9]})
        except ValueError:
            raise RigError(f'put-log.tsv line {n} does not read: {line[:120]!r}')
    return sorted(out, key=lambda r: r['seq'])


def read_objects(text):
    """node B's `objects` -> {key: (size or None, mtime_ms or None)}."""
    out = {}
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        f = line.split('\t')
        if len(f) != 4 or f[0] != 'obj':
            raise RigError(f'objects line {n} does not read: {line[:120]!r}')
        fig = [None if v == '-' else int(v) for v in f[2:]]
        out[f[1]] = (fig[0], fig[1])
    return out


def read_status(text):
    out = {}
    for line in text.splitlines():
        k, _, v = line.partition(' ')
        if k and k not in out:
            out[k] = v.strip()
    return out


def reader_rows(text):
    """node B's `rows --prefix skyzfs/reader/` -> the reader rows' keys."""
    return [f[1] for f in (ln.split('\t') for ln in text.splitlines()) if len(f) >= 2 and f[0] == 'meta'
            and f[1].startswith(READER_PREFIX)]


def head_of(text):
    """node B's `row` -> its head line's fields after `head`, or None."""
    for line in text.splitlines():
        f = line.split('\t')
        if f[0] == 'head':
            return ' '.join(f[1:])
    return None


def read_tries(text):
    """sweep-tries.tsv -> [(k, ask_ns, answer, quiet)]."""
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        f = line.split('\t')
        if len(f) != 4 or not f[0].isdigit() or not f[1].isdigit():
            raise RigError(f'sweep-tries.tsv line {n} does not read: {line[:120]!r}')
        out.append((int(f[0]), int(f[1]), f[2], f[3]))
    return out


def phase_of(key):
    if '/skyzfs/manifest/' in key:
        return 'manifest'
    for p in ('commit', 'node', 'seg'):
        if f'/{p}/' in key:
            return p
    return None


# ------------------------------------------------------------------ rules
def is_write(r, refs_key):
    return r['method'] in WRITES and r['key'] not in (refs_key, '-')


def last_write(e1, refs_key):
    """The CLOCK_MONOTONIC ns at which the last PUT or POST but of refs ended; 0 for none."""
    return max((r['end'] for r in e1 if is_write(r, refs_key)), default=0)


def commits(e1, since=None, until=None):
    """The `commit/` PUTs answered, begun in [since, until), the first of each key (a retry that the store
    answered twice is one commit)."""
    seen, out = set(), []
    for r in e1:
        if r['method'] == 'PUT' and r['outcome'] == 'ok' and phase_of(r['key']) == 'commit' \
                and (since is None or r['begin'] >= since) and (until is None or r['begin'] < until) \
                and r['key'] not in seen:
            seen.add(r['key'])
            out.append(r)
    return out


def quiet_before(e1, refs_key, ask):
    """-> what broke the 35 s of quiet before the ask: writes but of refs that were under way in it."""
    return [f"{r['method']} {r['key']} seq {r['seq']} ended {(ask - r['end']) / 1e9:.1f} s before the ask"
            for r in e1 if is_write(r, refs_key) and r['end'] > ask - QUIET_BEFORE_NS and r['begin'] < ask]


def quiet_after(objects, reference_ms, refs_key):
    """-> the keys but refs not older than the sweep's reference less 16 s (and a reference that does not read)."""
    if not isinstance(reference_ms, int) or reference_ms <= 0:
        return [f'sweep_last_reference_ms is {reference_ms!r}, not a time']
    bad = []
    for k, (_, mtime) in sorted(objects.items()):
        if k == refs_key:
            continue
        if mtime is None:
            bad.append(f'{k} has no time')
        elif mtime >= reference_ms - QUIET_AFTER_MS:
            bad.append(f'{k} put {(reference_ms - mtime) / 1000:.1f} s before the reference')
    return bad


def window(e1, serve2, ask):
    """-> the second instance's commits before the ask, where more than WINDOW_MAX.

    E1 shows only the commits the instance PUT. A held cut that its start
    check finds committed already (`driver.rs`, `upload_found_committed`)
    enters the known window too, with no PUT. In this course none can be
    held: instance 1 is stopped by SIGTERM after a drain to `cuts_held 0`
    (end_row), and nothing writes to the device after.
    """
    c = commits(e1, serve2, ask)
    if len(c) <= WINDOW_MAX:
        return []
    return [f"{len(c)} commits: {', '.join(r['key'].rsplit('/', 1)[-1][:12] for r in c)}"]


def cut_after(e1, ask, head_sweep, head_rest):
    bad = [f"commit {r['key'].rsplit('/', 1)[-1][:12]} PUT {(r['begin'] - ask) / 1e9:.1f} s after the ask"
           for r in commits(e1, ask)]
    if head_sweep is None or head_rest is None:
        bad.append(f'head not read (after the sweep: {head_sweep}, at rest: {head_rest})')
    elif head_sweep != head_rest:
        bad.append(f'head after the sweep {head_sweep} is not head at rest {head_rest}')
    return bad


def publish_pending(status):
    v = status.get('publish_pending')
    if v is None:
        return []
    if not v.isdigit():
        return [f'publish_pending reads {v!r}']
    return [f'publish_pending {v}'] if int(v) > 0 else []


def readers(*texts):
    return [k for t in texts for k in reader_rows(t)]


def judge_exact(text, rc):
    """S0's account: `fsck --exact` exits 0 and says nothing but `fsck clean`."""
    lines = [ln for ln in text.splitlines() if ln.strip()]
    bad = []
    if rc != 0:
        bad.append(f'exit {rc}')
    if not lines or lines[-1] != 'fsck\tclean':
        bad.append(f"last line {lines[-1] if lines else 'none'!r}")
    findings = [ln for ln in lines if ln != 'fsck\tclean']
    if findings:
        kinds = {}
        for ln in findings:
            kinds.setdefault(ln.split('\t', 1)[0], []).append(ln.split('\t', 1)[-1])
        bad.extend(f"{len(v)} {k}: {', '.join(v[:4])}{' ...' if len(v) > 4 else ''}" for k, v in sorted(kinds.items()))
    return bad


def findings_of(text):
    """`fsck --exact`'s finding lines, without its summary."""
    return {ln for ln in text.splitlines() if ln.strip() and not ln.startswith('fsck\t')}


def plant_seen(rest_text, planted_text, planted_rc, key):
    """-> what the real planted key's `fsck --exact` failed to show: exactly that key more, `extra`."""
    bad = []
    more = findings_of(planted_text) - findings_of(rest_text)
    fewer = findings_of(rest_text) - findings_of(planted_text)
    if more != {f'extra\t{key}'}:
        bad.append(f"the findings it added are {sorted(more) or 'none'}, not extra {key}")
    if fewer:
        bad.append(f'findings gone: {sorted(fewer)}')
    if planted_rc != 1:
        bad.append(f'exit {planted_rc}, not 1')
    return bad


def control(name, course, got):
    """-> (verdict, detail) of a control that gave GOT ('caught' or 'same')."""
    want = EXPECTED[name][course]
    allowed = want if isinstance(want, tuple) else (want,)
    return ('ok' if got in allowed else 'FAILED'), f'{got}; EXPECTED {"/".join(allowed)}'


# ------------------------------------------------------------------ main
class Lines:
    def __init__(self, name):
        self.name = name
        self.lines = []
        self.rc = 0

    def put(self, key, verdict, rests, detail):
        self.lines.append(f'{key}\t{verdict}\t{flat(f"[{rests}] {detail}")}')
        print(f'{self.name}: {key}: {verdict}: [{rests}] {flat(detail)}', flush=True)


def judge(name, rdir):
    """-> (lines, rc) for the course NAME recorded in RDIR."""
    out = Lines(name)

    def text_of(fn):
        p = os.path.join(rdir, fn)
        if not os.path.exists(p):
            raise RigError(f'no {fn}')
        with open(p, errors='replace') as f:
            return f.read()

    def int_of(fn):
        v = text_of(fn).strip()
        if not v.lstrip('-').isdigit():
            raise RigError(f'{fn} reads {v[:40]!r}, not a number')
        return int(v)

    try:
        if name not in COURSES:
            raise RigError(f'not a sweep course: {name}')
        prefix = text_of('prefix.txt').strip()
        refs_key = f'{prefix}refs'
        e1 = read_put_log(text_of('proxy/put-log.tsv'))
        serve2 = int_of('serve2-begin-ns.txt')
        tries = read_tries(text_of('sweep-tries.tsv'))
        if not tries:
            raise RigError('no sweep was asked (sweep-tries.tsv is empty)')
        k, ask, answer, quiet = tries[-1]
        accepted = answer == 'accepted'
        status = read_status(text_of(f'sweep-{k}-status.txt')) if accepted else {}
        before = read_status(text_of(f'sweep-{k}-before.txt'))
        after = read_objects(text_of(f'sweep-{k}-objects.tsv')) if accepted else {}
        rest = read_objects(text_of('objects-rest.tsv'))
        exact_text, exact_rc = text_of('fsck-exact.txt'), int_of('fsck-exact.rc')
        fsck_text, fsck_rc = text_of('fsck.txt'), int_of('fsck.rc')
        rd_before, rd_rest = text_of(f'sweep-{k}-readers.txt'), text_of('rows-reader-rest.txt')
        h_sweep, h_rest = head_of(text_of('row-after-sweep.txt')), head_of(text_of('row-rest.txt'))
        ref = status.get('sweep_last_reference_ms', '')
        ref_ms = int(ref) if ref.isdigit() else ref

        # The premises.
        premises = []

        def premise(key, bad, good):
            premises.append(key)
            if bad:
                out.put(key, 'ERROR', 'rig', '; '.join(bad))
                out.rc = 2
            else:
                out.put(key, 'ok', 'rig', good)

        c1 = commits(e1, None, serve2)
        premise('premise_garbage', [] if len(c1) >= GARBAGE_MIN else
                [f'instance 1 committed {len(c1)} cuts, not at least {GARBAGE_MIN}: nothing beyond head and '
                 "head's parent to collect, the question is not asked"],
                f'instance 1 committed {len(c1)} cuts (E1): the restart has commits beyond head and its parent')
        premise('premise_sweep_on', [] if before.get('sweep_sweeping') == '1' else
                [f"sweep_sweeping {before.get('sweep_sweeping', 'absent')}: the second instance does not sweep"],
                'the second instance sweeps (sweep_sweeping 1)')
        premise('premise_quiet_before', quiet_before(e1, refs_key, ask),
                'no PUT or POST but of refs in the 35 s before the judged ask (E1)')
        if answer == 'accepted':
            premise('premise_quiet_after', quiet_after(after, ref_ms, refs_key),
                    f'every key but refs older than the reference {ref_ms} less 16 s (E2 after the sweep)')
            premise('premise_no_publish', publish_pending(status),
                    f"no publish pending (publish_pending {status.get('publish_pending', 'absent')})")
        premise('premise_window', window(e1, serve2, ask),
                f'the second instance committed {len(commits(e1, serve2, ask))} cuts before the ask, at most '
                f'{WINDOW_MAX}: its known window holds head and head\'s parent at most')
        premise('premise_no_reader', [f'reader row {r}' for r in readers(rd_before, rd_rest)],
                'no reader row before the judged sweep nor at rest')
        premise('premise_no_cut_after', cut_after(e1, ask, h_sweep, h_rest),
                f'no commit PUT after the ask, head {h_rest} after the sweep and at rest')
        judged = out.rc == 0

        # The pins.
        def holds(key, bad, rests, good):
            if not judged:
                out.put(key, 'NOT JUDGED', rests, f"a premise failed; it saw: {'; '.join(bad) if bad else good}")
            elif bad:
                out.rc = max(out.rc, 1)
                out.put(key, 'FAILED', rests, '; '.join(bad))
            else:
                out.put(key, 'ok', rests, good)

        stops = [f'instance {i}: {text_of(f"stop-{i}.txt").strip()}' for i in (1, 2)
                 if text_of(f'stop-{i}.txt').strip() != '0']
        holds('pin_stops', stops, 'server', 'both instances ended 0 on SIGTERM')
        holds('pin_sweep_accepted', [] if answer == 'accepted' else [f'answered {answer!r}'], 'server',
              f'skyzfsd sweep --force answered accepted (try {k})')
        done = [] if (status.get('sweep_last_ended') == 'done' and status.get('sweep_last_why') == 'forced') else \
            [f"sweep_last_why {status.get('sweep_last_why', 'absent')}, sweep_last_ended "
             f"{status.get('sweep_last_ended', 'absent')}"]
        holds('pin_sweep_done', done, 'server', 'the judged sweep was forced and ended done (E5)')
        exact = judge_exact(exact_text, exact_rc)
        holds('pin_exact', exact, 'server',
              'fsck --exact at rest: no extra and no missing key (E3, the same mark as the sweep\'s)')
        holds('pin_fsck', judge_exact(fsck_text, fsck_rc), 'server', 'fsck at rest: every ref\'s closure is there')

        # The answer to S0's question, either way.
        if not judged:
            why = ', '.join(p for p in premises if any(ln.startswith(f'{p}\tERROR') for ln in out.lines))
            ans = (f'not answered: {why} failed, so fsck --exact\'s '
                   f"{'clean' if not exact else 'findings (' + '; '.join(exact) + ')'} is recorded and not judged")
        elif not exact:
            ans = ('exact: after a restart (the known window empty) a forced sweep at rest left exactly the closure '
                   "of the refs and head's parent. The final account of the soak (plan §4) can be judged exact "
                   'after a restart, as S0 pins')
        else:
            extra = [ln for ln in exact_text.splitlines() if ln.startswith('extra\t')]
            missing = [ln for ln in exact_text.splitlines() if ln.startswith('missing\t')]
            parts = []
            if extra:
                parts.append(f'{len(extra)} extra: the restart\'s sweep kept keys no root reaches with every '
                             'premise met, so the sweep keeps more than the roots of plan §2 (a root the plan does '
                             'not know, or a key the mark does not list); the final account cannot be judged exact '
                             'on this daemon and is reopened with the lead, not loosened (plan §5)')
            if missing:
                parts.append(f'{len(missing)} missing: the sweep deleted what a root reaches, or left a commit '
                             'not whole: a loss, the worse answer')
            ans = 'not exact: ' + '; '.join(parts or exact)
        out.put('s0_answer', 'INFO', 'server', ans)
        c2 = commits(e1, serve2)
        out.put('s0_cut_came', 'INFO', 'server',
                f'the second instance committed {len(c2)} cut(s) (E1), {len(commits(e1, serve2, ask))} before the '
                f"judged ask; status sweeps {status.get('sweeps', '-')} (of which this the try {k})")
        dels = {p: 0 for p in PHASES}
        for r in e1:
            if r['method'] == 'DELETE' and r['begin'] >= ask and phase_of(r['key']):
                dels[phase_of(r['key'])] += 1
        out.put('s0_deleted', 'INFO', 'server', 'E1 DELETEs of the judged sweep / E5: ' + ', '.join(
            f"{p} {dels[p]}/{status.get(f'sweep_last_deleted_{p}', '-')}" for p in PHASES))
        out.put('s0_sweep', 'INFO', 'server', ', '.join(f"{x} {status.get(f'sweep_last_{x}', '-')}" for x in (
            'reference_ms', 'roots', 'young', 'took_ms', 'live_slice_bytes', 'dead_slice_bytes', 'segment_bytes',
            'unsized_segments', 'stray', 'given_up')))
        out.put('s0_tries', 'INFO', 'rig', ' | '.join(f'try {t}: {a}, quiet after {q}' for t, _, a, q in tries))
        live = {}
        for r in e1:
            if r['outcome'] != 'ok' or r['key'] in ('-', refs_key):
                continue
            if r['method'] in WRITES:
                live[r['key']] = True
            elif r['method'] == 'DELETE':
                live[r['key']] = False
        put_live = {k for k, v in live.items() if v}
        listed = set(rest) - {refs_key}
        out.put('s0_e1_e2', 'INFO', 'server',
                f'E2 at rest {len(listed)} keys but refs, E1 put and not deleted {len(put_live)}; in E2 only: '
                f'{sorted(listed - put_live)[:4]}; in E1 only: {sorted(put_live - listed)[:4]}')

        # The controls: each rule on the run's evidence with one thing falsified.
        planted = f'{prefix}{PLANTED}'
        some = sorted(k for k in rest if k != refs_key)
        lines = [ln for ln in exact_text.splitlines() if ln.strip() and not ln.startswith('fsck\t')]
        got = {
            'ctl_extra': judge_exact('\n'.join(lines + [f'extra\t{planted}', 'fsck\tmissing\t0\textra\t1']), exact_rc),
            'ctl_missing': judge_exact('\n'.join(lines + [f"missing\t{some[0] if some else planted}",
                                                          'fsck\tmissing\t1\textra\t0']), exact_rc),
            'ctl_young': quiet_after({**after, planted: (1, ref_ms - 10_000 if isinstance(ref_ms, int) else 0)},
                                     ref_ms, refs_key),
            'ctl_busy': quiet_before(e1 + [{'seq': 0, 'begin': ask - 11 * 10**9, 'end': ask - 10 * 10**9,
                                            'method': 'PUT', 'key': f'{prefix}seg/ctl', 'status': '200',
                                            'outcome': 'ok'}], refs_key, ask),
            'ctl_window': window(e1 + [{'seq': 0, 'begin': serve2 + i, 'end': serve2 + i, 'method': 'PUT',
                                        'key': f'{prefix}commit/ctl{i}', 'status': '200', 'outcome': 'ok'}
                                       for i in range(1, 4)], serve2, ask),
            'ctl_cut_after': cut_after(e1 + [{'seq': 0, 'begin': ask + 1, 'end': ask + 2, 'method': 'PUT',
                                              'key': f'{prefix}commit/ctl', 'status': '200', 'outcome': 'ok'}],
                                       ask, h_sweep, h_rest),
            'ctl_reader': readers(rd_before + f'\nmeta\t{READER_PREFIX}nodeb-ctl\t48\t{"0" * 64}\n', rd_rest),
            'ctl_pending': publish_pending(dict(status, publish_pending='1')),
        }
        pkey = text_of('planted-key.txt').strip()
        if pkey != f'{prefix}rig/planted-extra':
            raise RigError(f'planted-key.txt names {pkey!r}, not a key under the volume\'s prefix')
        if int_of('planted-put.rc') != 0:
            raise RigError(f"the rig could not PUT its planted key: {flat(text_of('planted-put.txt'))[:200]}")
        p_text, p_rc = text_of('fsck-exact-planted.txt'), int_of('fsck-exact-planted.rc')
        if p_rc == 2:
            raise RigError('node B\'s fsck --exact with the planted key ended with its own error (2)')
        # The real plant is caught only where fsck --exact names exactly
        # it more and the exact rule then fails.
        unseen = plant_seen(exact_text, p_text, p_rc, pkey)
        caught = {c: bool(got[c]) for c in got}
        caught['ctl_store_extra'] = not unseen and bool(judge_exact(p_text, p_rc))
        got['ctl_store_extra'] = ['not seen: ' + '; '.join(unseen)] if unseen else judge_exact(p_text, p_rc)
        for c in CONTROLS:
            verdict, detail = control(c, name, 'caught' if caught[c] else 'same')
            if verdict != 'ok':
                out.rc = max(out.rc, 1)
            out.put(c, verdict, 'check', f"{detail}: {'; '.join(got[c])[:200] if got[c] else 'nothing found'}")
    except RigError as e:
        out.put('rig_error', 'ERROR', 'rig', str(e))
        out.rc = 2
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        out.put('rig_error', 'ERROR', 'rig', f'{type(e).__name__}: {e}')
        out.rc = 2
    return out.lines, out.rc


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if argv[:1] == ['last-write'] and len(argv) == 3:
        try:
            with open(argv[1], errors='replace') as f:
                print(last_write(read_put_log(f.read()), argv[2]))
        except (OSError, RigError) as e:
            print(f'sweep_check.py last-write: {e}', file=sys.stderr)
            return 2
        return 0
    if argv[:1] == ['quiet-after'] and len(argv) == 4:
        try:
            with open(argv[1], errors='replace') as f:
                objects = read_objects(f.read())
            with open(argv[2], errors='replace') as f:
                ref = read_status(f.read()).get('sweep_last_reference_ms', '')
        except (OSError, RigError) as e:
            print(f'sweep_check.py quiet-after: {e}', file=sys.stderr)
            return 2
        bad = quiet_after(objects, int(ref) if ref.isdigit() else ref, argv[3])
        for b in bad:
            print(b)
        return 1 if bad else 0
    if len(argv) not in (5, 6):
        print(__doc__, file=sys.stderr)
        return 2
    name, rdir = argv[0], argv[1]
    t0 = time.monotonic()
    lines, rc = judge(name, rdir)
    lines.append(f'time\tINFO\t[rig] {time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as f:
        f.write(''.join(ln + '\n' for ln in lines))
    return rc


if __name__ == '__main__':
    sys.exit(main())
