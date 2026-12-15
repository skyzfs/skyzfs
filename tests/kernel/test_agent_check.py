#!/usr/bin/env python3
"""The agent rig's check (agent_check.py): its parts, and its `main` from
end to end with no kernel and no object store. Node B is a stand-in that
answers `snap-row` and the stages as a right publish leaves them; each
test changes one thing and reads the lines and the exit code. A right
course ends 0; a pin that fails ends 1, and so does a control that
misses; a premise that does not hold, or anything the rig cannot read,
ends 2.
"""
import contextlib
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import agent_check as ac  # noqa: E402
import nodeb_check  # noqa: E402
from cut_check import RigError  # noqa: E402

# The words of the checkout's agent, as main reads them. The traces below
# use words that #153 kept.
ac.EFFECTS = ac.engine_effects()

S = 'b' * 32
ULID = '01ARZ3NDEKTSV4RRFFQ69G5FAV'
POOL = 'skzcut'
ROUND1 = 'round 1 ok took_ms=3000 late_ms=0 skipped=0 begun=r1 under_way=0'


def commit_of(t):
    return hashlib.sha256(t.encode()).hexdigest()


def sums_of(t):
    return f'{hashlib.sha256(("file of " + t).encode()).hexdigest()}  w0\n'


def manifest_of(t, txg, guid):
    return json.dumps({'createtxg': txg, 'format': 'skyzfs-manifest', 'members': [
        {'guid': '11', 'local': {}, 'name': POOL, 'snapshot_guid': str(guid), 'type': 'filesystem'}],
        'pool': POOL, 'pool_guid': '7', 'snapshot': t, 'version': 1}, sort_keys=True).encode()


def trace(name, *points, ns=1000):
    """[(effect, side)] -> --trace-points' text, each point named NAME."""
    out = []
    for e, s in points:
        ns += 10
        out.append(f'{ns}\t{e}\t{s}\t{"" if e == "enrol" else name}')
    return ''.join(ln + '\n' for ln in out)


WHOLE = [('enrol', 'before'), ('enrol', 'after'), ('intent', 'before'), ('intent', 'after'),
         ('holding', 'before'), ('holding', 'after'),
         ('ask', 'before'), ('ask', 'after'), ('asked', 'before'), ('asked', 'after'), ('look', 'before'),
         ('look', 'after'), ('release', 'before'), ('release', 'after'), ('done', 'before'), ('done', 'after')]
RECORD = f'volume {"a" * 64}\nenrolled {POOL} pool_guid=7 leaf_guid=8\n'
ASSIST = f'{POOL}\ton\tlocal\n{POOL}/fs\ton\tinherited from {POOL}\n'
STRAY = f'{POOL}@skz-stray-u\tskyzfs-publish\tThu Nov 26 10:00 2026\n'


def upto(*last):
    """WHOLE up to and with the point LAST."""
    return WHOLE[:WHOLE.index(last) + 1]


# A right course: the cases (id, scenario, kill, first run's status, T,
# {file: text}), the names published (case, name, createtxg, guid, the
# commit printed or '-'), node B's rows (name: (number, group)).
def right():
    return {
        'cases': [
            ('trace', 'plain', '-', '0', 'a1', {
                'trace.tsv': trace('a1', *WHOLE), 'publish.out': f'snap/a1 {commit_of("a1")}\n'}),
            ('A-asked-after-1', 'plain', 'asked:after:1', '137', 'a2', {
                'trace.tsv': trace('a2', *upto('asked', 'after')),
                'publish.err': 'skyzfs-agent: test hook --kill-at: killed at asked after (1)\n',
                'settle.out': f'snap/a2 {commit_of("a2")}\n'}),
            ('unmarked', 'unmarked', '-', '6', '-', {
                'record-before.txt': 'absent\n', 'record-before.rc': '0\n', 'stray-holds.txt': STRAY,
                'retry.out': f'snap/a3 {commit_of("a3")}\n', 'retry.rc': '0\n'}),
            ('gone', 'gone', 'holding:before:1', '137', 'g1', {
                'trace.tsv': trace('g1', *upto('holding', 'before')),
                'publish.err': 'skyzfs-agent: test hook --kill-at: killed at holding before (1)\n',
                'destroy.log': '', 'settle.out': 'abandoned g1 destroyed\n', 'settle.rc': '3\n',
                'snaprow.txt': 'ref\tnone\nsnaprow\tnone\nmanifest\tnone\n',
                'retry.out': f'snap/a4 {commit_of("a4")}\n', 'retry.rc': '0\n'}),
            ('d-carry-swap', 'dhook', '-', '0', 'a5', {
                'trace.tsv': trace('a5', *WHOLE), 'publish.out': f'snap/a5 {commit_of("a5")}\n',
                'kill.tsv': 'killed_rc\t137\nserve\t2\n',
                'serve-killed.log': 'skyzfsd: test hook --kill-at-upload: killed carry-swap:1: after the commit of '
                                    'cut 9 (group 90), chosen to carry publish 1, landed, before the cut was let go\n'}),
        ],
        'pub': [('trace', 'a1', 50, 501, commit_of('a1')), ('A-asked-after-1', 'a2', 60, 502, '-'),
                ('unmarked', 'a3', 70, 503, '-'), ('gone', 'a4', 80, 504, '-'),
                ('d-carry-swap', 'a5', 85, 505, commit_of('a5'))],
        'rows': {'a1': (5, 52), 'a2': (6, 61), 'a3': (7, 71), 'a4': (8, 81), 'a5': (9, 90)},
        # The daemon's accepted asks: (name, G, C).
        'asks': [('a5', 85, 8)],
    }


class FakeNodeB:
    """Node B as a right publish leaves it. ROWS: T -> (number, group,
    commit), PUB: T -> (createtxg, guid). FAIL: the names whose import
    fails; MISS_FILES: node B does not see a digest that differs."""
    ROWS = {}
    PUB = {}
    FAIL = set()
    MISS_FILES = False
    MISS_SNAP = False
    # snap-row's answer changed for a name: ROW_FAIL, the tool fails;
    # ROW_COMMIT, the row names another commit than the ref; NO_REF, the
    # ref is none and the row is there; NO_MANIFEST, no manifest object
    # (the file is still written); MANIFEST_DIFFERS, the object is not of
    # the row's length and hash.
    ROW_FAIL = set()
    ROW_COMMIT = {}
    NO_REF = set()
    NO_MANIFEST = set()
    MANIFEST_DIFFERS = set()

    def __init__(self, rdir, logdev):
        self.dir = os.path.join(rdir, 'nodeb')
        os.makedirs(self.dir, exist_ok=True)

    def tool_run(self, args, timeout=600):
        assert args[0] == 'snap-row', args
        t = args[args.index('--snapshot') + 1]
        if t in self.ROW_FAIL:
            return 1, 'skyzfs-nodeb: the store does not answer\n'
        if t not in self.ROWS:
            return 0, 'ref\tnone\nsnaprow\tnone\nmanifest\tnone\n'
        n, g, c = self.ROWS[t]
        m = manifest_of(t, *self.PUB.get(t, (1, 1)))
        if '--out' in args:
            with open(args[args.index('--out') + 1], 'wb') as f:
                f.write(m)
        h = hashlib.sha256(m).hexdigest()
        ref = 'ref\tnone' if t in self.NO_REF else f'ref\t{c}\t3'
        man = 'manifest\tnone' if t in self.NO_MANIFEST else \
            f'manifest\t{len(m)}\t{h}\t{"differs" if t in self.MANIFEST_DIFFERS else "matches"}'
        return 0, f'{ref}\nsnaprow\t{S}\t{n}\t{g}\t{self.ROW_COMMIT.get(t, c)}\t{ULID}\t{len(m)}\t{h}\n{man}\n'


    def verify(self, volume, ref, snap, want, damaged):
        seen = nodeb_check.Seen()
        right_sums = nodeb_check.read_sums(sums_of(snap))
        for st in nodeb_check.STAGES:
            ok = not (st == 'import' and snap in self.FAIL) and \
                not (st == 'snapshot' and ref != f'snap/{snap}' and not self.MISS_SNAP) and \
                not (st == 'files' and want != right_sums and not self.MISS_FILES)
            seen.put(st, ok, f'{st} of {ref}')
        return seen


def log_text(cuts, asks=(), tail=()):
    """[(number, group, itself)], [(name, G, C)] -> a request log of one
    instance: the asks, then the cuts, then TAIL: ('cut', number, group,
    opens) and ('ask', name, G, C, answer) lines, in its order."""
    out, ns = ['1000\t100\tstart\t0\t-\t-\t-\t64'], 1000
    for name, g, c in asks:
        ns += 10
        out.append(f'{ns}\t100\tpublish\t-\tasked\t{g}\t{c}\t{name} accepted')
    for n, g, itself in cuts:
        ns += 10
        out.append(f'{ns}\t100\tcut\t-\t-\t{"itself" if itself else "rewind"}\t{n}\t{g}')
    for t in tail:
        ns += 10
        out.append(f'{ns}\t100\tcut\t-\t-\t{t[3]}\t{t[1]}\t{t[2]}' if t[0] == 'cut'
                   else f'{ns}\t100\tpublish\t-\tasked\t{t[2]}\t{t[3]}\t{t[1]} {t[4]}')
    return ''.join(ln + '\n' for ln in out)


def run_course(name='arare', change=None, fail=(), miss_files=False, miss_snap=False, course=None, node_b=None):
    c = course or right()
    d = tempfile.mkdtemp()
    try:
        files = {'watch.log': '1000\tread cut 5\n', 'marks.tsv': '', 'published-gone.tsv': c.get('gone', ''),
                 'requests.tsv': log_text([(n, g, True) for n, g in sorted(c['rows'].values())], c.get('asks', ()),
                                          c.get('tail', ())),
                 'published.tsv': ''.join(f'{a}\t{n}\t{t}\t{g}\t{p}\n' for a, n, t, g, p in c['pub']),
                 'cases.tsv': ''.join(f'{i}\t{s}\t{k}\t{r}\t{t}\n' for i, s, k, r, t, _ in c['cases'])}
        for _, n, _, _, _ in c['pub']:
            files[f'snap-{n}.sha256'] = sums_of(n)
        for cid, _, _, _, _, own in c['cases']:
            base = {'record-after.txt': RECORD, 'record-after.rc': '0\n', 'holds.txt': '', 'manifests.txt': '',
                    'assist.txt': ASSIST, 'settle.rc': '0\n', 'snapshots-after.txt': ''}
            base.update(own)
            for fn, text in base.items():
                files[os.path.join('cases', cid, fn)] = text
        for fn, text in files.items():
            os.makedirs(os.path.dirname(os.path.join(d, fn)), exist_ok=True)
            with open(os.path.join(d, fn), 'w') as f:
                f.write(text)
        if change:
            change(d)
        fake = type('Fake', (FakeNodeB,), {
            'ROWS': {t: (n, g, commit_of(t)) for t, (n, g) in c['rows'].items()},
            'PUB': {n: (t, g) for _, n, t, g, _ in c['pub']},
            'FAIL': set(fail), 'MISS_FILES': miss_files, 'MISS_SNAP': miss_snap, **(node_b or {})})
        argv = ['agent_check.py', name, d, os.path.join(d, 'requests.tsv'), '-', '1048576']
        out = io.StringIO()
        with mock.patch.object(nodeb_check, 'NodeB', fake), mock.patch.object(sys, 'argv', argv), \
                contextlib.redirect_stdout(out):
            try:
                ac.main()
                rc = None
            except SystemExit as e:
                rc = e.code
        with open(os.path.join(d, 'results.tsv')) as f:
            lines = {}
            for ln in f.read().splitlines():
                k, v, detail = ln.split('\t')
                lines[k] = (v, detail)
        return rc, lines
    finally:
        shutil.rmtree(d)


def write(fn, text, mode='w'):
    def change(d):
        with open(os.path.join(d, fn), mode) as f:
            f.write(text)
    return change


def case_file(cid, fn, text):
    return write(os.path.join('cases', cid, fn), text)


def remove(fn):
    return lambda d: os.unlink(os.path.join(d, fn))


def with_case(cid, **files):
    """The course with case CID's files changed."""
    c = right()
    c['cases'] = [(i, s, k, r, t, dict(own, **files) if i == cid else own) for i, s, k, r, t, own in c['cases']]
    return c


def not_ok(lines):
    return {k: v for k, v in lines.items() if v[0] not in ('ok', 'INFO', 'CAUGHT', 'CAUGHT_AT_SNAPSHOT',
                                                         'CAUGHT_AT_FILES')}


class Points(unittest.TestCase):
    def test_points_count_each_reach(self):
        t = ac.read_trace(trace('x', ('ask', 'before'), ('ask', 'after'), ('ask', 'before'), ('done', 'before')))
        self.assertEqual(ac.points(t), ['ask:before:1', 'ask:after:1', 'ask:before:2', 'done:before:1'])

    def test_new_points_leave_out_what_the_base_reached(self):
        base = ac.read_trace(trace('x', ('ask', 'before'), ('done', 'before')))
        t = ac.read_trace(trace('y', ('ask', 'before'), ('ask', 'before'), ('sweep', 'before'), ('done', 'before')))
        # The shared step after the scenario's own (done) is kept (G1).
        self.assertEqual(ac.new_points(t, base), ['ask:before:2', 'sweep:before:1', 'done:before:1'])
        self.assertEqual(ac.new_points(base, base), [])

    def test_new_points_keep_the_shared_steps_after_the_scenario_s_own(self):
        # G1 of #158's review: destroy's trace shares look, release and
        # unlink with the plain one, after its withdrawal.
        base = ac.read_trace(trace('x', ('ask', 'before'), ('look', 'before'), ('release', 'before'),
                                   ('unlink', 'before')))
        t = ac.read_trace(trace('y', ('ask', 'before'), ('look', 'before'), ('withdraw', 'before'),
                                ('look', 'before'), ('release', 'before'), ('unlink', 'before')))
        self.assertEqual(ac.new_points(t, base), ['withdraw:before:1', 'look:before:2', 'release:before:1',
                                                  'unlink:before:1'])

    def test_new_points_keep_three_reaches_and_the_last(self):
        base = ac.read_trace(trace('x', ('ask', 'before')))
        t = ac.read_trace(trace('y', ('ask', 'before'), *[('look', 'before')] * 7, ('release', 'before')))
        self.assertEqual(ac.new_points(t, base), ['look:before:1', 'look:before:2', 'look:before:3',
                                                  'look:before:7', 'release:before:1'])

    def test_a_trace_line_that_does_not_read_is_the_rig_s_error(self):
        for bad in ('1\task\tbefore', 'x\task\tbefore\tt', '1\tasks\tbefore\tt', '1\task\tduring\tt'):
            with self.assertRaises(RigError, msg=bad):
                ac.read_trace(bad + '\n')

    def test_the_effects_are_read_from_the_engine(self):
        text = ('impl Effect {\n    pub fn word(self) -> &\'static str {\n        match self {\n'
                + ''.join(f'            Effect::E{k} => "{w}",\n' for k, w in enumerate(
                    ('enrol', 'intent', 'take', 'failed', 'destroy', 'manifest', 'taken', 'holding', 'hold',
                     'held', 'not-whole')))
                + '        }\n    }\n}\n')
        self.assertEqual(ac.effects_of(text)[:3], ('enrol', 'intent', 'take'))
        self.assertEqual(ac.effects_of(text)[-1], 'not-whole')
        for bad in ('', text.replace('"held"', '"enrol"'), text[:text.index('"hold"')]):
            with self.assertRaises(RigError):
                ac.effects_of(bad)
        self.assertIn('enrol', ac.engine_effects())
        self.assertIn('sweep', ac.engine_effects())

    def test_the_points_command(self):
        d = tempfile.mkdtemp()
        try:
            a, b = os.path.join(d, 'a.tsv'), os.path.join(d, 'b.tsv')
            with open(a, 'w') as f:
                f.write(trace('x', ('ask', 'before'), ('sweep', 'after')))
            with open(b, 'w') as f:
                f.write(trace('y', ('ask', 'before')))
            run = [sys.executable, '-I', os.path.join(HERE, 'agent_check.py'), 'points']
            p = subprocess.run(run + [a], capture_output=True, text=True)
            self.assertEqual((p.returncode, p.stdout), (0, 'ask:before:1\nsweep:after:1\n'))
            p = subprocess.run(run + [a, b], capture_output=True, text=True)
            self.assertEqual((p.returncode, p.stdout), (0, 'sweep:after:1\n'))
            with open(b, 'w') as f:
                f.write('')
            p = subprocess.run(run + [b], capture_output=True, text=True)
            self.assertEqual(p.returncode, 2)
            # An empty scenario trace, with a base: the rig's error, not
            # no cases (a review comment on #159).
            p = subprocess.run(run + [b, a], capture_output=True, text=True)
            self.assertEqual((p.returncode, p.stdout), (2, ''))
            self.assertIn('reached no point', p.stderr)
            # Two traces of the same points: no new point, and no error.
            p = subprocess.run(run + [a, a], capture_output=True, text=True)
            self.assertEqual((p.returncode, p.stdout), (0, '\n'))
            with open(b, 'w') as f:
                f.write('1\tnot\tbefore\tt\n')
            p = subprocess.run(run + [b], capture_output=True, text=True)
            self.assertEqual(p.returncode, 2)
        finally:
            shutil.rmtree(d)


class Parts(unittest.TestCase):
    def test_killed_at(self):
        t = ac.read_trace(trace('x', ('ask', 'after'), ('asked', 'after'), ('ask', 'after')))
        line = 'skyzfs-agent: test hook --kill-at: killed at ask after (2)\n'
        self.assertEqual(ac.killed_at('ask:after:2', '137', line, t), [])
        self.assertTrue(ac.killed_at('ask:after:2', '0', line, t))
        self.assertTrue(ac.killed_at('ask:after:2', '137', '', t))
        self.assertTrue(ac.killed_at('ask:after:1', '137', line.replace('(2)', '(1)'), t))
        self.assertTrue(ac.killed_at('asked:after:1', '137', line.replace('ask after (2)', 'asked after (1)'), t))
        self.assertTrue(ac.killed_at('ask:after:2', '137', line, []))
        with self.assertRaises(RigError):
            ac.parse_kill('ask:after:0')

    def test_read_outputs(self):
        o = ac.read_outputs(f'snap/t1 {"c" * 64}\nabandoned t2 destroyed\nstopped t3 by a person\nunsettled t4\n')
        self.assertEqual(o, {'published': {'t1': 'c' * 64}, 'abandoned': {'t2': 'destroyed'},
                             'stopped': {'t3': 'by a person'}, 'unsettled': ['t4'], 'rounds': []})
        with self.assertRaises(RigError):
            ac.read_outputs('something else\n')
        # `run`'s round lines, among its publishes' lines.
        o = ac.read_outputs(f'{ROUND1}\nsnap/r1 {"c" * 64}\n'
                            'round 2 failed took_ms=7 late_ms=12 skipped=3 begun=- under_way=1\n')
        self.assertEqual(o['published'], {'r1': 'c' * 64})
        self.assertEqual(o['rounds'], [
            {'n': 1, 'ok': True, 'took_ms': 3000, 'late_ms': 0, 'skipped': 0, 'begun': 'r1', 'under_way': 0,
             'synced': None},
            {'n': 2, 'ok': False, 'took_ms': 7, 'late_ms': 12, 'skipped': 3, 'begun': None, 'under_way': 1,
             'synced': None}])
        # With #170's synced=K, and fields after it (M2.7d-2's bound=),
        # by name in any order.
        head = 'round 3 ok took_ms=5 late_ms=0 skipped=0 begun=r3 under_way=0'
        for more in (' synced=2', ' synced=2 bound=1', ' bound=0 synced=2', ' synced=2 bound=1 next_one=x'):
            o = ac.read_outputs(head + more + '\n')
            self.assertEqual((o['rounds'][0]['n'], o['rounds'][0]['synced']), (3, 2), more)
        self.assertIsNone(ac.read_outputs(head + ' bound=1\n')['rounds'][0]['synced'])
        for bad in ('round 1 ok took_ms=1 late_ms=0 skipped=0 begun=x under_way=0 synced=\n',
                    'round 1 ok took_ms=1 late_ms=0 skipped=0 begun=x under_way=0 synced=2 more\n',
                    'round 1 ok took_ms=1 late_ms=0 skipped=0 begun=x under_way=0 synced=x\n',
                    'round 1 ok took_ms=1 late_ms=0 skipped=0 begun=x under_way=0 synced=2 bound=\n',
                    'round 1 ok took_ms=1 late_ms=0 skipped=0 begun=x under_way=0 synced=2 synced=3\n',
                    'round 1 ok took_ms=1 late_ms=0 skipped=0 begun=x under_way=0  synced=2\n',
                    'round 0 ok took_ms=1 late_ms=0 skipped=0 begun=x under_way=0',
                    'round 1 ok took_ms=1 late_ms=0 skipped=0 begun=x',
                    'round 1 done took_ms=1 late_ms=0 skipped=0 begun=x under_way=0'):
            with self.assertRaises(RigError):
                ac.read_outputs(bad + '\n')

    def test_outcome(self):
        outs = [ac.read_outputs('abandoned t destroyed\n')]
        self.assertEqual(ac.outcome('t', outs, {'t': {}}), 'published')
        self.assertEqual(ac.outcome('t', outs, {}), 'abandoned destroyed')
        self.assertEqual(ac.outcome('u', outs, {}), 'absent')
        self.assertEqual(ac.outcome('', outs, {}), 'absent')
        # A run killed after it abandoned T printed nothing: the record says.
        rec = RECORD + 'abandoned u why=too-old at_ms=17\n'
        self.assertEqual(ac.outcome('u', [], {}, rec), 'abandoned too-old')
        self.assertEqual(ac.outcome('t', outs, {}, rec), 'abandoned destroyed')
        self.assertEqual(ac.outcome('', [], {}, rec), 'absent')
        self.assertEqual(ac.record_abandoned(rec + 'publish v phase=held\n'), {'u': 'too-old'})

    def test_not_reached(self):
        t = ac.read_trace(trace('x', ('look', 'before'), ('look', 'after'), ('abandon', 'before')))
        self.assertTrue(ac.not_reached('look:before:2', '3', '', t))
        # The first reach, a SIGKILL, a hook line, or a reach made: not so.
        self.assertFalse(ac.not_reached('look:before:1', '3', '', []))
        self.assertFalse(ac.not_reached('look:before:2', '137', '', t))
        line = 'skyzfs-agent: test hook --kill-at: killed at look before (2)\n'
        self.assertFalse(ac.not_reached('look:before:2', '3', line, t))
        t2 = ac.read_trace(trace('x', ('look', 'before'), ('look', 'before')))
        self.assertFalse(ac.not_reached('look:before:2', '3', '', t2))

    def test_expected(self):
        self.assertEqual(ac.expected('plain', '', False, 't'), 'published')
        self.assertIsNone(ac.expected('plain', 'ask:after:1', False, 't'))
        self.assertIsNone(ac.expected('destroy', 'ask:after:1', False, 't'))
        self.assertEqual(ac.expected('destroy', '', True, 't'), 'abandoned destroyed')
        self.assertEqual(ac.expected('tooold', '', False, 't'), 'abandoned too-old')
        self.assertEqual(ac.expected('unmarked', '', False, ''), 'absent')
        # Killed before the publish had a name: the criterion alone.
        self.assertIsNone(ac.expected('sweep', 'sweep:before:1', False, ''))
        self.assertEqual(ac.expected('sweep', 'done:before:1', False, 't'), 'published')

    def test_clean(self):
        self.assertEqual(ac.clean(RECORD, '', '', ASSIST), [])
        self.assertEqual(len(ac.clean(RECORD + 'publish t phase=held count=1\n', '', '', ASSIST)), 1)
        self.assertEqual(len(ac.clean(RECORD, STRAY, '', ASSIST)), 1)
        self.assertEqual(len(ac.clean(RECORD, f'{POOL}@x\tother\tThu\n', '', ASSIST)), 0)
        self.assertEqual(len(ac.clean(RECORD, '', 't\n', ASSIST)), 1)
        self.assertEqual(len(ac.clean(RECORD, '', '', ASSIST + f'{POOL}/fs\toff\tlocal\n')), 1)
        self.assertEqual(len(ac.clean('', '', '', ASSIST)), 1)
        self.assertEqual(ac.clean(RECORD + 'abandoned t why=destroyed at_ms=1\n', '', '', ASSIST), [])
        # A record that does not read: its dump's status, whatever it printed.
        self.assertEqual(ac.clean(RECORD, '', '', ASSIST, '0\n', ''), [])
        bad = ac.clean(RECORD, '', '', ASSIST, '6\n', 'skyzfs-agent: d: the record is torn\n')
        self.assertEqual(len(bad), 1)
        self.assertIn('ended 6', bad[0])
        self.assertEqual(len(ac.clean(RECORD, '', '', ASSIST, '', '')), 1)

    def test_judge_manifest_json(self):
        m = manifest_of('t', 50, 501)
        self.assertEqual(ac.judge_manifest_json(m, 't', 50, 501), [])
        self.assertTrue(ac.judge_manifest_json(m, 'u', 50, 501))
        self.assertTrue(ac.judge_manifest_json(m, 't', 51, 501))
        self.assertTrue(ac.judge_manifest_json(m, 't', 50, 502))
        self.assertTrue(ac.judge_manifest_json(b'not json', 't', 50, 501))
        d = json.loads(m)
        d['members'][0]['name'] = POOL + '/fs'
        self.assertTrue(ac.judge_manifest_json(json.dumps(d).encode(), 't', 50, 501))

    def test_daemon_kill(self):
        log = ('skyzfsd: test hook --kill-at-upload: killed carry-put:1: after the first segment PUT of cut 4 '
               '(group 40), chosen to carry publish 1, landed (k)\n')
        self.assertEqual(ac.daemon_kill('carry-put:1', 'killed_rc\t137\n', log), ([], (4, 40)))
        bad, _ = ac.daemon_kill('carry-put:1', 'killed_rc\tnone\n', log)
        self.assertTrue(bad)
        bad, cut = ac.daemon_kill('carry-swap:1', 'killed_rc\t137\n', log)
        self.assertTrue(bad)
        self.assertIsNone(cut)
        # The variant whose commit call failed names the cut as well.
        swap = ('skyzfsd: test hook --kill-at-upload: killed carry-swap:1: after the commit of cut 4 (group 40), '
                'chosen to carry publish 1, landed (its call failed; seen as the cut was let go), before the cut '
                'was let go\n')
        self.assertEqual(ac.daemon_kill('carry-swap:1', 'killed_rc\t137\n', swap), ([], (4, 40)))
        man = 'skyzfsd: test hook --kill-at-upload: killed after the framed manifest PUT 1 landed (k), before its ref\n'
        self.assertEqual(ac.daemon_kill('manifest:1', 'killed_rc\t137\n', man), ([], None))
        # The line that says what is chosen is not the kill.
        chosen = 'skyzfsd: test hook --kill-at-upload: carry-put:1: cut 4 (group 40) chosen to carry publish 1\n'
        self.assertTrue(ac.daemon_kill('carry-put:1', 'killed_rc\t137\n', chosen)[0])

    def test_late_premise(self):
        stopped = RECORD + 'publish t phase=asked count=3 group=40\n'
        t = ac.read_trace(trace('t', ('asked', 'after'), ('look', 'before'), ('done', 'before'), ns=2000))
        self.assertEqual(ac.late_premise(stopped, 't', t, 2000), [])
        self.assertTrue(ac.late_premise(stopped.replace('phase=asked', 'phase=done'), 't', t, 2000))
        t2 = ac.read_trace(trace('t', ('done', 'before'), ('look', 'before'), ns=2000))
        self.assertTrue(ac.late_premise(stopped, 't', t2, 2000))
        # A look before the agent was continued does not count.
        self.assertTrue(ac.late_premise(stopped, 't', t, 2025))


class Main(unittest.TestCase):
    def test_a_right_course_ends_0(self):
        rc, lines = run_course()
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertNotIn('rig_error', lines)
        for k in ('pin_trace_criterion', 'pin_trace_outcome', 'pin_unmarked_refused', 'pin_gone_outcome',
                  'premise_gone_killed', 'premise_d-carry-swap_daemon_killed', 'pin_d-carry-swap_carried_by_the_last_request',
                  'pin_d-carry-swap_no_older_than_the_killed_cut',
                  'pin_a1_row', 'pin_a1_manifest', 'pin_a1_nodeb', 'pin_a5_nodeb'):
            self.assertEqual(lines[k][0], 'ok', (k, lines.get(k)))
        self.assertEqual(lines['obs_A-asked-after-1_outcome'][0], 'INFO')
        self.assertEqual(lines['ctl_early'][0], 'CAUGHT_AT_SNAPSHOT')
        self.assertEqual(lines['ctl_files'][0], 'CAUGHT_AT_FILES')
        self.assertEqual(lines['ctl_manifest'][0], 'CAUGHT')
        self.assertIn('manifest', lines['obs_points'][1].split('none reached: ')[1].split(', '))

    def test_a_course_not_of_the_agent_is_the_rig_s_error(self):
        rc, lines = run_course('pplain')
        self.assertEqual(rc, 2)
        self.assertIn('rig_error', lines)

    def test_a_kill_not_reached_is_the_rig_s_error(self):
        rc, lines = run_course(change=case_file('A-asked-after-1', 'publish.err', ''))
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_A-asked-after-1_killed'][0], 'ERROR')
        # The other cases are still judged.
        self.assertEqual(lines['pin_a1_nodeb'][0], 'ok')

    def test_a_later_reach_not_made_is_judged_as_no_kill(self):
        # Run 45747041657: the agent looked once, abandoned and ended 3.
        c = right()
        c['cases'].append(('K-destroy-look-before-2', 'destroy', 'look:before:2', '3', 'k1', {
            'trace.tsv': trace('k1', *upto('asked', 'after'), ('withdraw', 'before'), ('withdraw', 'after'),
                               ('look', 'before'), ('look', 'after'), ('abandon', 'before'), ('abandon', 'after')),
            'destroy.log': '', 'publish.out': 'abandoned k1 destroyed\n',
            'retry.out': f'snap/a6 {commit_of("a6")}\n', 'retry.rc': '0\n'}))
        c['pub'].append(('K-destroy-look-before-2', 'a6', 95, 506, commit_of('a6')))
        c['rows']['a6'] = (10, 96)
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertEqual(lines['obs_K-destroy-look-before-2_not_reached'][0], 'INFO')
        self.assertNotIn('premise_K-destroy-look-before-2_killed', lines)
        self.assertEqual(lines['pin_K-destroy-look-before-2_outcome'][0], 'ok')
        self.assertIn('look:before:2 not reached', lines['case_K-destroy-look-before-2'][1])
        # Another point's later reach: the same.
        c['cases'][-1] = c['cases'][-1][:2] + ('withdraw:before:2',) + c['cases'][-1][3:]
        rc, lines = run_course(course=c)
        self.assertEqual(lines['obs_K-destroy-look-before-2_not_reached'][0], 'INFO')
        # A first reach not made is still the rig's error.
        c['cases'][-1] = c['cases'][-1][:2] + ('look:after:1',) + c['cases'][-1][3:]
        c['cases'][-1][5]['trace.tsv'] = trace('k1', *upto('asked', 'after'))
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_K-destroy-look-before-2_killed'][0]), (2, 'ERROR'))

    def test_an_abandon_in_the_record_alone_is_the_outcome(self):
        # Run 45747041657: killed after abandon, the settle had nothing to print.
        c = right()
        rec = RECORD + 'abandoned k2 why=too-old at_ms=5\n'
        c['cases'].append(('K-tooold-abandon-after-1', 'tooold', 'abandon:after:1', '137', 'k2', {
            'trace.tsv': trace('k2', *upto('asked', 'after'), ('withdraw', 'before'), ('withdraw', 'after'),
                               ('abandon', 'before'), ('abandon', 'after')),
            'publish.err': 'skyzfs-agent: test hook --kill-at: killed at abandon after (1)\n',
            'record-after.txt': rec, 'retry.out': f'snap/a6 {commit_of("a6")}\n', 'retry.rc': '0\n'}))
        c['pub'].append(('K-tooold-abandon-after-1', 'a6', 95, 506, commit_of('a6')))
        c['rows']['a6'] = (10, 96)
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertEqual(lines['pin_K-tooold-abandon-after-1_outcome'], ('ok', '[server] k2: abandoned too-old'))

    def test_a_trace_that_goes_on_past_the_kill_is_the_rig_s_error(self):
        c = with_case('A-asked-after-1', **{'trace.tsv': trace('a2', *WHOLE)})
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_A-asked-after-1_killed'][0]), (2, 'ERROR'))

    def test_a_hold_left_ends_1(self):
        rc, lines = run_course(change=case_file('trace', 'holds.txt', f'{POOL}@a1\tskyzfs-publish\tThu\n'))
        self.assertEqual((rc, lines['pin_trace_clean'][0]), (1, 'FAILED'))

    def test_a_publish_left_under_way_ends_1(self):
        rc, lines = run_course(change=case_file('gone', 'record-after.txt', RECORD + 'publish g1 phase=held\n'))
        self.assertEqual((rc, lines['pin_gone_clean'][0]), (1, 'FAILED'))

    def test_a_manifest_left_ends_1(self):
        rc, lines = run_course(change=case_file('trace', 'manifests.txt', 'a1\n'))
        self.assertEqual((rc, lines['pin_trace_clean'][0]), (1, 'FAILED'))

    def test_a_snapshot_destroyed_and_published_ends_1(self):
        # As the recorder leaves it (D1 of #158's review): node B has
        # snap/g1, node A has no g1, so published.tsv has no line of it and
        # published-gone.tsv has one.
        c = right()
        c['gone'] = 'gone\tg1\n'
        c['cases'] = [(i, s, k, r, t, dict(own, **{'settle.out': '', 'settle.rc': '0\n'}) if i == 'gone' else own)
                      for i, s, k, r, t, own in c['cases']]
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_published_snapshots_exist'][0], 'FAILED')
        self.assertIn('g1 (case gone)', lines['pin_published_snapshots_exist'][1])
        self.assertEqual(lines['pin_gone_outcome'], ('FAILED', '[server] g1: published, not abandoned destroyed'))
        self.assertNotIn('rig_error', lines)
        rc, lines = run_course()
        self.assertEqual(lines['pin_published_snapshots_exist'][0], 'ok')

    def test_a_first_run_that_ended_otherwise_ends_1(self):
        # D2 of #158's review: a panic (101) where a plain publish with no
        # kill ends 0, and a later reach not made where the run ended 1.
        c = right()
        c['cases'][0] = c['cases'][0][:3] + ('101',) + c['cases'][0][4:]
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_trace_first_run'][0]), (1, 'FAILED'))
        self.assertEqual(lines['pin_trace_criterion'][0], 'ok')
        rc, lines = run_course()
        self.assertEqual(lines['pin_trace_first_run'][0], 'ok')
        self.assertNotIn('pin_A-asked-after-1_first_run', lines)
        self.assertNotIn('pin_unmarked_first_run', lines)
        c = right()
        c['cases'].append(('K-restart-look-before-2', 'restart', 'look:before:2', '1', 'k1', {
            'trace.tsv': trace('k1', *upto('look', 'before')), 'between.txt': 'ref\tnone\nsnaprow\tnone\n',
            'settle.out': f'snap/k1 {commit_of("k1")}\n'}))
        c['pub'].append(('K-restart-look-before-2', 'k1', 95, 506, commit_of('k1')))
        c['rows']['k1'] = (10, 96)
        rc, lines = run_course(course=c)
        self.assertEqual(lines['obs_K-restart-look-before-2_not_reached'][0], 'INFO')
        self.assertEqual((rc, lines['pin_K-restart-look-before-2_first_run'][0]), (1, 'FAILED'))
        self.assertEqual(lines['pin_K-restart-look-before-2_outcome'][0], 'ok')
        # Abandoned with no kill: 3, as FIRST_RC says.
        self.assertEqual(ac.FIRST_RC['destroy'], '3')

    def test_the_settle_s_status(self):
        # G5 of #158's review: 0, or 3 where its output gives T up.
        rc, lines = run_course()
        self.assertEqual(lines['pin_gone_settle'], ('ok', '[server] the settle ended 3, giving up g1'))
        self.assertEqual(lines['pin_A-asked-after-1_settle'][0], 'ok')
        for cid, code in (('A-asked-after-1', '101'), ('A-asked-after-1', '3'), ('gone', '0'), ('gone', '')):
            rc, lines = run_course(change=case_file(cid, 'settle.rc', code))
            self.assertEqual((rc, lines[f'pin_{cid}_settle'][0]), (1, 'FAILED'), (cid, code))

    def test_a_record_that_does_not_read_ends_1(self):
        # D3 of #158's review: the dump ended 6 and printed nothing under way.
        rc, lines = run_course(change=lambda d: (case_file('trace', 'record-after.rc', '6\n')(d),
                                                 case_file('trace', 'record-after.err', 'torn\n')(d)))
        self.assertEqual((rc, lines['pin_trace_clean'][0]), (1, 'FAILED'))
        self.assertIn('torn', lines['pin_trace_clean'][1])
        rc, lines = run_course(change=case_file('unmarked', 'record-before.rc', '1\n'))
        self.assertEqual((rc, lines['pin_unmarked_refused'][0]), (1, 'FAILED'))

    def test_a_verdict_the_rig_wrote_fails_its_case(self):
        # D5 of #158's review: what the recorder saw the agent or the
        # daemon do wrong is FAILED (exit 1), not the rig's error.
        rc, lines = run_course(change=case_file('A-asked-after-1', 'verdicts.tsv',
                                                'landed\tsnap/a2 had not landed 120 s after the thaw\n'))
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_A-asked-after-1_landed'][0], 'FAILED')
        self.assertIn('had not landed', lines['pin_A-asked-after-1_landed'][1])
        self.assertEqual(lines['pin_gone_criterion'][0], 'ok')

    def test_a_verdict_in_a_case_cases_tsv_does_not_list(self):
        # The case under way when the rig failed has no line yet.
        def change(d):
            os.makedirs(os.path.join(d, 'cases', 'K-x'))
            write(os.path.join('cases', 'K-x', 'verdicts.tsv'), 'daemon_stopped\tserve 3 ended with 1\n')(d)
        rc, lines = run_course(change=change)
        self.assertEqual((rc, lines['pin_K-x_daemon_stopped'][0]), (1, 'FAILED'))

    def test_a_verdict_of_the_course_s_end(self):
        # end_daemon's verdict goes to cases/course, which no line of
        # cases.tsv names (Z08 in G1 of #163's review).
        def change(d):
            os.makedirs(os.path.join(d, 'cases', 'course'))
            write(os.path.join('cases', 'course', 'verdicts.tsv'),
                  'daemon_stopped\tskyzfsd serve ended with 1 on SIGTERM\n')(d)
        rc, lines = run_course(change=change)
        self.assertEqual((rc, lines['pin_course_daemon_stopped'][0]), (1, 'FAILED'))
        self.assertIn('ended with 1 on SIGTERM', lines['pin_course_daemon_stopped'][1])

    def test_a_verdict_line_that_does_not_read_is_the_rig_s_error(self):
        for bad in ('no tab\n', 'Bad-Pin\twhat\n', 'pin\t\n'):
            rc, lines = run_course(change=case_file('trace', 'verdicts.tsv', bad))
            self.assertEqual((rc, lines['premise_trace_verdicts'][0]), (2, 'ERROR'), bad)
        # The lines that read beside it are still verdicts.
        rc, lines = run_course(change=case_file('trace', 'verdicts.tsv', 'no tab\nlanded\tsnap/a1 had not landed\n'))
        self.assertEqual((rc, lines['pin_trace_landed'][0]), (1, 'FAILED'))

    def test_a_verdict_is_read_before_the_watcher_s_error(self):
        # Codex on #159: the watcher's error raised before the verdicts
        # were read, and the run ended 2 with the verdict lost.
        rc, lines = run_course(change=lambda d: (
            case_file('trace', 'verdicts.tsv', 'landed\tsnap/a1 had not landed 120 s after the thaw\n')(d),
            write('watch.log', '1001\tERROR the store did not answer\n', 'a')(d)))
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_trace_landed'][0], 'FAILED')
        self.assertEqual(lines['rig_error'][0], 'ERROR')

    def test_the_check_s_own_error_in_a_case_ends_that_case(self):
        # D8 of #159's review: an output line the check cannot read.
        rc, lines = run_course(change=case_file('trace', 'publish.out', 'what\n'))
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_trace_rig'][0], 'ERROR')
        self.assertIn('not one of its five', lines['premise_trace_rig'][1])
        self.assertNotIn('pin_trace_criterion', lines)
        for k in ('pin_gone_criterion', 'pin_unmarked_refused', 'pin_A-asked-after-1_clean', 'ctl_manifest'):
            self.assertIn(lines[k][0], ('ok', 'CAUGHT'), k)
        # A verdict in a later case still ends 1.
        rc, lines = run_course(change=lambda d: (case_file('trace', 'publish.out', 'what\n')(d),
                                                 case_file('gone', 'manifests.txt', 'g1\n')(d)))
        self.assertEqual((rc, lines['pin_gone_clean'][0]), (1, 'FAILED'))

    def test_a_timed_out_first_run_fails(self):
        def change(d):
            with open(os.path.join(d, 'cases.tsv')) as f:
                text = f.read()
            write('cases.tsv', text.replace('trace\tplain\t-\t0', 'trace\tplain\t-\ttimeout'))(d)
            case_file('trace', 'verdicts.tsv', "publish_ended\tthe agent's publish had not ended 700 s on\n")(d)
        rc, lines = run_course(change=change)
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_trace_first_run'][0], 'FAILED')
        self.assertEqual(lines['pin_trace_publish_ended'][0], 'FAILED')

    def test_the_rig_s_error_in_one_case_leaves_the_others_judged(self):
        # G6 of #158's review.
        rc, lines = run_course(change=case_file('A-asked-after-1', 'rig-error.txt',
                                                'releasing and destroying skzcut@a2 failed: busy\n'))
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_A-asked-after-1_rig'][0], 'ERROR')
        self.assertNotIn('pin_A-asked-after-1_criterion', lines)
        for k in ('pin_gone_criterion', 'pin_unmarked_refused', 'pin_trace_clean'):
            self.assertEqual(lines[k][0], 'ok', k)
        # A verdict in another case still ends 1.
        rc, lines = run_course(change=lambda d: (
            case_file('A-asked-after-1', 'rig-error.txt', 'busy\n')(d),
            case_file('trace', 'manifests.txt', 'a1\n')(d)))
        self.assertEqual((rc, lines['pin_trace_clean'][0]), (1, 'FAILED'))

    def test_the_rig_s_error_in_the_course_and_in_a_trace(self):
        rc, lines = run_course(change=write('rig-error.tsv', 'K-destroy-x\tzfs holds failed: no pool\n'))
        self.assertEqual(rc, 2)
        self.assertEqual(lines['rig_error_in_the_course'][0], 'ERROR')
        self.assertIn('K-destroy-x', lines['rig_error_in_the_course'][1])
        self.assertEqual(lines['pin_gone_criterion'][0], 'ok')
        rc, lines = run_course(change=write('points-error.tsv', 'destroy\tthe trace reached no point\n'))
        self.assertEqual((rc, lines['premise_destroy_points'][0]), (2, 'ERROR'))

    def test_a_name_absent_after_the_settle_stays_absent(self):
        # G7 of #158's review: node B read again at the check.
        rc, lines = run_course()
        self.assertEqual((rc, lines['pin_gone_stays_absent'][0]), (0, 'ok'))
        c = right()
        c['rows']['g1'] = (10, 95)
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_gone_stays_absent'][0], 'FAILED')
        self.assertIn('snap/g1', lines['pin_gone_stays_absent'][1])

    def test_a_retry_under_t_s_own_name(self):
        # Run 45774302182 (a1, A-intent-before-1): killed before T was
        # recorded, the retry took T's name in the same second. Node B has
        # the retry's publish under it; T is not published.
        def course(printed):
            c = right()
            c['cases'].append(('A-intent-before-1', 'plain', 'intent:before:1', '137', 'a9', {
                'trace.tsv': trace('a9', *upto('intent', 'before')),
                'publish.err': 'skyzfs-agent: test hook --kill-at: killed at intent before (1)\n',
                'snaprow.txt': 'ref\tnone\nsnaprow\tnone\nmanifest\tnone\n',
                'retry.out': f'snap/a9 {printed}\n', 'retry.rc': '0\n'}))
            c['pub'].append(('A-intent-before-1', 'a9', 95, 509, printed))
            c['rows']['a9'] = (10, 96)
            return c
        rc, lines = run_course(course=course(commit_of('a9')))
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertEqual(lines['obs_A-intent-before-1_name_reused'][0], 'INFO')
        self.assertEqual(lines['pin_A-intent-before-1_stays_absent'][0], 'ok')
        self.assertEqual(lines['pin_A-intent-before-1_name_not_given_up'][0], 'ok')
        self.assertEqual(lines['obs_A-intent-before-1_outcome'], ('INFO', '[server] a9: absent'))
        self.assertEqual(lines['pin_A-intent-before-1_criterion'][0], 'ok')
        # Node B has another publish under the name.
        rc, lines = run_course(course=course('e' * 64))
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_A-intent-before-1_stays_absent'][0], 'FAILED')
        self.assertIn('not on the retry', lines['pin_A-intent-before-1_stays_absent'][1])

    def test_a_retry_under_a_name_given_up(self):
        # G-a of #159's review: the engine never takes again a name it gave
        # up (fresh_name skips the record's abandoned names). Gone's T was
        # given up as destroyed; a retry under its name is a verdict.
        def course(**files):
            c = with_case('gone', **dict({'retry.out': f'snap/g1 {commit_of("g1")}\n'}, **files))
            c['pub'] = [p for p in c['pub'] if p[1] != 'a4'] + [('gone', 'g1', 80, 504, commit_of('g1'))]
            c['rows'] = {n: r for n, r in c['rows'].items() if n != 'a4'}
            c['rows']['g1'] = (8, 81)
            return c
        rc, lines = run_course(course=course())
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_gone_name_not_given_up'][0], 'FAILED')
        self.assertIn("took g1's name, which the agent had given up (destroyed)", lines['pin_gone_name_not_given_up'][1])
        self.assertEqual(lines['pin_gone_stays_absent'][0], 'ok')
        # Given up in the record alone (a run killed after it abandoned T).
        rc, lines = run_course(course=course(**{'settle.out': '', 'settle.rc': '0\n',
                                                'record-after.txt': RECORD + 'abandoned g1 why=destroyed at_ms=5\n'}))
        self.assertEqual((rc, lines['pin_gone_name_not_given_up'][0]), (1, 'FAILED'))

    def test_stays_absent_only_where_node_b_had_no_t(self):
        # K21 of #159's review: where node B had snap/T after the settle,
        # there is nothing to stay absent.
        rc, lines = run_course(change=case_file('trace', 'snaprow.txt', f'ref\t{commit_of("a1")}\t3\nsnaprow\tnone\n'))
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertNotIn('pin_trace_stays_absent', lines)
        # K22: node B failing to answer at the check is the check's error
        # in the case, not an absent T.
        rc, lines = run_course(node_b={'ROW_FAIL': {'g1'}})
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_gone_rig'][0], 'ERROR')
        self.assertIn('snap-row g1: exit 1', lines['premise_gone_rig'][1])
        self.assertNotIn('pin_gone_stays_absent', lines)

    def test_a_kill_between_the_take_and_taken(self):
        # Run 45800708400 (k, K-sweep-take-after-1): the next start
        # destroys the take and publishes under a new name. The trace is
        # that run's: the sweep, two intents (the sweep's publish of the
        # directory had enrolled it), the take.
        self.assertTrue(ac.moved('take:after:1') and ac.moved('taken:before:1') and ac.moved('manifest:after:2'))
        self.assertFalse(ac.moved('take:before:1') or ac.moved('taken:after:1') or ac.moved('intent:after:1')
                         or ac.moved(''))
        self.assertEqual(ac.expected('sweep', 'take:after:1', False, 'k5'), 'absent')
        self.assertEqual(ac.expected('plain', 'manifest:before:1', False, 'k5'), 'absent')
        self.assertEqual(ac.expected('sweep', 'taken:after:1', False, 'k5'), 'published')
        self.assertIsNone(ac.expected('sweep', 'intent:before:1', False, 'k5'))
        self.assertEqual(ac.expected('sweep', 'intent:before:2', False, 'k5'), 'published')
        self.assertEqual(ac.expected('destroy', 'take:after:1', True, 'k5'), 'abandoned destroyed')
        # D11 of #159's review: a kill after the destroy of the take leaves
        # T at Intent with no pool@T, and the next start takes T again.
        self.assertTrue(ac.moved('destroy:before:1'))
        self.assertFalse(ac.moved('destroy:after:1'))
        self.assertEqual(ac.expected('sweep', 'destroy:after:1', False, 'k5'), 'published')

        def course(**files):
            c = right()
            own = {'trace.tsv': trace('k5', ('sweep', 'before'), ('sweep', 'after'), ('intent', 'before'),
                                      ('intent', 'after'), ('intent', 'before'), ('intent', 'after'),
                                      ('take', 'before'), ('take', 'after')),
                   'publish.err': 'skyzfs-agent: test hook --kill-at: killed at take after (1)\n',
                   'first.out': f'snap/a7 {commit_of("a7")}\n', 'first.rc': '0\n',
                   'settle.out': f'snap/k6 {commit_of("k6")}\n',
                   'snaprow.txt': 'ref\tnone\nsnaprow\tnone\nmanifest\tnone\n',
                   'retry.out': f'snap/k7 {commit_of("k7")}\n', 'retry.rc': '0\n', 'stray-holds.txt': ''}
            own.update(files)
            c['cases'].append(('K-sweep-take-after-1', 'sweep', 'take:after:1', '137', 'k5', own))
            c['pub'] += [('K-sweep-take-after-1', 'k7', 92, 510, commit_of('k7')),
                         ('K-sweep-take-after-1', 'k6', 91, 511, commit_of('k6')),
                         ('K-sweep-take-after-1', 'a7', 88, 508, commit_of('a7'))]
            c['rows'].update({'k6': (10, 92), 'k7': (11, 93), 'a7': (12, 89)})
            return c
        rc, lines = run_course(course=course())
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertEqual(lines['pin_K-sweep-take-after-1_outcome'], ('ok', '[server] k5: absent'))
        self.assertEqual(lines['pin_K-sweep-take-after-1_moved'][0], 'ok')
        self.assertIn('as k6', lines['pin_K-sweep-take-after-1_moved'][1])
        # The settle published nothing: the publish did not go on.
        rc, lines = run_course(course=course(**{'settle.out': ''}))
        self.assertEqual((rc, lines['pin_K-sweep-take-after-1_moved'][0]), (1, 'FAILED'))
        # G-b of #159's review: one take, one publish; the settle published
        # two names for it.
        c = course(**{'settle.out': f'snap/k6 {commit_of("k6")}\nsnap/k8 {commit_of("k8")}\n'})
        c['pub'].append(('K-sweep-take-after-1', 'k8', 91, 513, commit_of('k8')))
        c['rows']['k8'] = (14, 95)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_K-sweep-take-after-1_moved'][0]), (1, 'FAILED'))
        self.assertIn('published 2 names but k5, not 1: k6, k8', lines['pin_K-sweep-take-after-1_moved'][1])
        # G-c: the take the next start destroyed is still on node A.
        rc, lines = run_course(course=course(**{'snapshots-after.txt': f'{POOL}@a7\n{POOL}@k5\n{POOL}@k6\n'}))
        self.assertEqual((rc, lines['pin_K-sweep-take-after-1_moved'][0]), (1, 'FAILED'))
        self.assertIn(f'{POOL}@k5, the take, is still on node A', lines['pin_K-sweep-take-after-1_moved'][1])
        # A snapshot whose name only holds T's is not T's take.
        rc, lines = run_course(course=course(**{'snapshots-after.txt': f'{POOL}@k55\n{POOL}/fs@k5\n'}))
        self.assertEqual(rc, 0, not_ok(lines))
        # T published after all: its take was adopted across a restart.
        c = course(**{'settle.out': f'snap/k5 {commit_of("k5")}\n', 'snaprow.txt': ''})
        c['pub'].append(('K-sweep-take-after-1', 'k5', 90, 512, commit_of('k5')))
        c['rows']['k5'] = (13, 94)
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_K-sweep-take-after-1_outcome'][0], 'FAILED')
        self.assertEqual(lines['pin_K-sweep-take-after-1_moved'][0], 'FAILED')

    def test_a_verdict_is_not_hidden_by_the_rig_s_error(self):
        # G3 of #158's review: a premise that does not hold and a pin that
        # fails end 1, both lines kept.
        rc, lines = run_course(change=lambda d: (case_file('A-asked-after-1', 'publish.err', '')(d),
                                                 case_file('trace', 'manifests.txt', 'a1\n')(d)))
        self.assertEqual(rc, 1)
        self.assertEqual(lines['premise_A-asked-after-1_killed'][0], 'ERROR')
        self.assertEqual(lines['pin_trace_clean'][0], 'FAILED')
        # And a later error of the rig (too few names for the controls).
        c = right()
        c['cases'] = c['cases'][:1]
        c['pub'] = c['pub'][:1]
        c['rows'] = {'a1': c['rows']['a1']}
        rc, lines = run_course(course=c, change=case_file('trace', 'manifests.txt', 'a1\n'))
        self.assertEqual((rc, lines['pin_trace_clean'][0]), (1, 'FAILED'))
        self.assertIn('rig_error', lines)

    def test_both_s_daemon_killed(self):
        # G2 of #158's review.
        c = right()
        c['cases'].append(('b-ask-after-1', 'both', 'ask:after:1', '137', 'a6', {
            'trace.tsv': trace('a6', *upto('ask', 'after')),
            'publish.err': 'skyzfs-agent: test hook --kill-at: killed at ask after (1)\n',
            'both-kill.tsv': 'killed_rc\t137\n', 'settle.out': f'snap/a6 {commit_of("a6")}\n'}))
        c['pub'].append(('b-ask-after-1', 'a6', 90, 507, '-'))
        c['rows']['a6'] = (11, 91)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_b-ask-after-1_daemon_killed'][0]), (0, 'ok'), not_ok(lines))
        for text in ('killed_rc\t0\n', 'killed_rc\t7\n', ''):
            rc, lines = run_course(course=c, change=case_file('b-ask-after-1', 'both-kill.tsv', text))
            self.assertEqual((rc, lines['pin_b-ask-after-1_daemon_killed'][0]), (1, 'FAILED'), text)

    def test_t_absent_and_no_retry_published_ends_1(self):
        c = with_case('unmarked', **{'retry.out': '', 'retry.rc': '1\n'})
        c['pub'] = [p for p in c['pub'] if p[1] != 'a3']
        del c['rows']['a3']
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_unmarked_criterion'][0]), (1, 'FAILED'))

    def test_a_publish_not_refused_unmarked_ends_1(self):
        c = right()
        c['cases'] = [(i, s, k, '0' if i == 'unmarked' else r, t, own) for i, s, k, r, t, own in c['cases']]
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_unmarked_refused'][0]), (1, 'FAILED'))

    def test_a_refused_publish_that_released_the_stray_hold_ends_1(self):
        # P43 of #158's review.
        rc, lines = run_course(change=case_file('unmarked', 'stray-holds.txt', ''))
        self.assertEqual((rc, lines['pin_unmarked_refused'][0]), (1, 'FAILED'))
        self.assertIn('the stray hold was released', lines['pin_unmarked_refused'][1])

    def test_a_retry_whose_name_node_a_never_listed_is_no_publish(self):
        # P46: the retry printed a name that is neither published nor gone.
        rc, lines = run_course(change=case_file('gone', 'retry.out', f'snap/zz {commit_of("zz")}\n'))
        self.assertEqual((rc, lines['pin_gone_criterion'][0]), (1, 'FAILED'))
        self.assertIn('the retry did not publish', lines['pin_gone_criterion'][1])

    def test_a_retry_published_and_gone_meets_the_criterion(self):
        # N05 and N07: a name the retry published that node A no longer
        # has is a verdict of its own (pin_published_snapshots_exist), not
        # of the criterion; and each gone line counts.
        c = right()
        c['pub'] = [p for p in c['pub'] if p[1] != 'a4']
        c['gone'] = 'gone\ta4\ntrace\ta8\n'
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_gone_criterion'][0], 'ok')
        self.assertEqual(lines['pin_published_snapshots_exist'][0], 'FAILED')
        self.assertIn('a4 (case gone)', lines['pin_published_snapshots_exist'][1])
        self.assertIn('a8 (case trace)', lines['pin_published_snapshots_exist'][1])

    def test_node_b_s_row_against_its_ref_and_object(self):
        # P48: the row names another commit than the ref.
        rc, lines = run_course(node_b={'ROW_COMMIT': {'a1': 'f' * 64}})
        self.assertEqual((rc, lines['pin_a1_row'][0]), (1, 'FAILED'))
        self.assertIn('the row names commit ffffffffffff', lines['pin_a1_row'][1])
        # P73: no ref, and a row.
        rc, lines = run_course(node_b={'NO_REF': {'a2'}})
        self.assertEqual((rc, lines['pin_a2_row']), (1, ('FAILED', '[server] no ref')))
        self.assertNotIn('rig_error', lines)
        # P52: the object is not of the row's length and hash.
        rc, lines = run_course(node_b={'MANIFEST_DIFFERS': {'a1'}})
        self.assertEqual((rc, lines['pin_a1_manifest'][0]), (1, 'FAILED'))
        self.assertIn("not of the row's length and hash", lines['pin_a1_manifest'][1])
        # P74: no object, though a file was written.
        rc, lines = run_course(node_b={'NO_MANIFEST': {'a1'}})
        self.assertEqual((rc, lines['pin_a1_manifest']), (1, ('FAILED', '[server] no manifest object')))
        self.assertNotIn('rig_error', lines)

    def test_a_destroy_case_with_no_destroy_is_the_rig_s_error(self):
        # P61.
        c = right()
        c['cases'].append(('destroy', 'destroy', '-', '3', 'a6', {
            'trace.tsv': trace('a6', *upto('look', 'after')), 'publish.out': 'abandoned a6 destroyed\n',
            'snaprow.txt': 'ref\tnone\nsnaprow\tnone\nmanifest\tnone\n',
            'retry.out': f'snap/a8 {commit_of("a8")}\n', 'retry.rc': '0\n'}))
        c['pub'].append(('destroy', 'a8', 90, 507, commit_of('a8')))
        c['rows']['a8'] = (11, 91)
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 2, not_ok(lines))
        self.assertEqual(lines['premise_destroy_destroyed'], ('ERROR', '[rig] the rig did not destroy the snapshot'))

    def test_lists_that_do_not_read_say_which(self):
        # P64: a createtxg or guid that is not a number.
        rc, lines = run_course(change=write('published.tsv', 'trace\ta1\tfifty\t501\t-\n'))
        self.assertEqual(rc, 2)
        self.assertIn('published.tsv: not case, name, createtxg, guid, commit', lines['rig_error'][1])
        rc, lines = run_course(change=write('published.tsv', 'trace\ta1\t50\t5x1\t-\n'))
        self.assertIn('published.tsv: not case, name, createtxg, guid, commit', lines['rig_error'][1])
        # P65: a scenario the check does not know ends that case, and the
        # next ones are judged.
        c = right()
        c['cases'].insert(0, ('x', 'nosuch', '-', '0', '-', {}))
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_x_rig'][0], 'ERROR')
        self.assertIn('no scenario nosuch', lines['premise_x_rig'][1])
        self.assertEqual(lines['pin_trace_criterion'][0], 'ok')
        self.assertNotIn('rig_error', lines)

    def test_a_kill_premise_that_fails_leaves_the_case_judged(self):
        # Q23: the premise's ERROR does not stop the case's pins.
        rc, lines = run_course(change=lambda d: (case_file('A-asked-after-1', 'publish.err', '')(d),
                                                 case_file('A-asked-after-1', 'manifests.txt', 'a2\n')(d)))
        self.assertEqual(rc, 1)
        self.assertEqual(lines['premise_A-asked-after-1_killed'][0], 'ERROR')
        self.assertEqual(lines['pin_A-asked-after-1_clean'][0], 'FAILED')

    def test_ctl_early_asks_for_a_name_published_after_the_first_s_cut(self):
        # P67: a2 was taken before a1's cut (group 52); ctl_early asks for
        # the next name published after it.
        c = right()
        c['pub'] = [(a, n, 50 if n == 'a2' else t, g, p) for a, n, t, g, p in c['pub']]
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertIn(f'snap/a1 asked for {POOL}@a3', lines['ctl_early'][1])

    def test_a_refused_publish_that_wrote_a_record_ends_1(self):
        rc, lines = run_course(change=case_file('unmarked', 'record-before.txt', RECORD))
        self.assertEqual((rc, lines['pin_unmarked_refused'][0]), (1, 'FAILED'))

    def test_a_published_name_below_its_createtxg_ends_1(self):
        c = right()
        c['rows']['a1'] = (4, 45)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_a1_row'][0]), (1, 'FAILED'))

    def test_a_row_on_a_cut_that_opens_only_with_a_rewind_ends_1(self):
        def change(d):
            p = os.path.join(d, 'requests.tsv')
            with open(p) as f:
                text = f.read()
            with open(p, 'w') as f:
                f.write(text.replace('itself\t5\t52', 'rewind\t5\t52'))
        rc, lines = run_course(change=change)
        self.assertEqual((rc, lines['pin_a1_row'][0]), (1, 'FAILED'))

    def test_a_printed_commit_other_than_the_ref_s_ends_1(self):
        c = right()
        c['pub'][0] = ('trace', 'a1', 50, 501, 'f' * 64)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_a1_row'][0]), (1, 'FAILED'))

    def test_a_manifest_that_differs_from_node_a_ends_1(self):
        def change(d):
            p = os.path.join(d, 'published.tsv')
            with open(p) as f:
                text = f.read()
            with open(p, 'w') as f:
                f.write(text.replace('\ta1\t50\t501\t', '\ta1\t50\t5011\t'))
        rc, lines = run_course(change=change)
        self.assertEqual((rc, lines['pin_a1_manifest'][0]), (1, 'FAILED'))

    def test_node_b_failing_a_stage_ends_1(self):
        rc, lines = run_course(fail=('a2',))
        self.assertEqual((rc, lines['pin_a2_nodeb'][0]), (1, 'FAILED'))

    def test_a_missed_control_ends_1(self):
        rc, lines = run_course(miss_files=True)
        self.assertEqual((rc, lines['ctl_files'][0]), (1, 'MISSED'))
        rc, lines = run_course(miss_snap=True)
        self.assertEqual(rc, 1)
        self.assertNotEqual(lines['ctl_early'][0], 'CAUGHT_AT_SNAPSHOT')

    def test_the_carry_hooks_row_against_the_last_request(self):
        # Run 45749017239: killed at cut 9, asked anew with C 10 after the
        # take-over, the row on cut 11: right (the lead's ruling on #158).
        c = right()
        c['rows']['a5'] = (11, 92)
        c['asks'] = [('a5', 85, 8), ('a5', 85, 10)]
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertEqual(lines['pin_d-carry-swap_carried_by_the_last_request'][0], 'ok')
        self.assertEqual(lines['pin_d-carry-swap_no_older_than_the_killed_cut'][0], 'ok')
        self.assertIn('the hook killed at cut 9 (group 90)', lines['obs_d-carry-swap_carried_by'][1])
        self.assertIn('first carried by cut 11 (group 92)', lines['obs_d-carry-swap_carried_by'][1])
        # The row on a cut the last request does not accept: counted at C.
        c['asks'] = [('a5', 85, 8), ('a5', 85, 11)]
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_d-carry-swap_carried_by_the_last_request'][0]), (1, 'FAILED'))
        # Below G.
        c['asks'] = [('a5', 93, 10)]
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_d-carry-swap_carried_by_the_last_request'][0]), (1, 'FAILED'))
        # A row older than the killed cut, though the request accepts it.
        c = right()
        c['rows']['a5'] = (8, 85)
        c['rows']['a4'] = (7, 81)
        c['rows']['a3'] = (6, 71)
        c['rows']['a2'] = (5, 61)
        c['rows']['a1'] = (4, 52)
        c['asks'] = [('a5', 85, 7)]
        rc, lines = run_course(course=c)
        self.assertEqual(lines['pin_d-carry-swap_carried_by_the_last_request'][0], 'ok')
        self.assertEqual((rc, lines['pin_d-carry-swap_no_older_than_the_killed_cut'][0]), (1, 'FAILED'))
        # carry-put: an older cut is no finding, the last request still is.
        put = with_case('d-carry-swap', **{
            'serve-killed.log': 'skyzfsd: test hook --kill-at-upload: killed carry-put:1: after the first segment '
                                'PUT of cut 9 (group 90), chosen to carry publish 1, landed (k)\n'})
        put['cases'] = [('d-carry-put' if i == 'd-carry-swap' else i, s, k, r, t, own)
                        for i, s, k, r, t, own in put['cases']]
        put['pub'] = [('d-carry-put' if p[0] == 'd-carry-swap' else p[0],) + p[1:] for p in put['pub']]
        put['rows'] = c['rows']
        put['asks'] = [('a5', 85, 7)]
        rc, lines = run_course(course=put)
        self.assertEqual(rc, 0, not_ok(lines))
        self.assertNotIn('pin_d-carry-put_no_older_than_the_killed_cut', lines)
        self.assertEqual(lines['pin_d-carry-put_carried_by_the_last_request'][0], 'ok')
        put['asks'] = [('a5', 85, 8)]
        rc, lines = run_course(course=put)
        self.assertEqual((rc, lines['pin_d-carry-put_carried_by_the_last_request'][0]), (1, 'FAILED'))

    def test_a_carry_hook_with_no_ask_accepted_is_the_rig_s_error(self):
        c = right()
        c['asks'] = [('a4', 85, 8)]
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_d-carry-swap_asked'][0]), (2, 'ERROR'))

    def test_a_daemon_not_killed_by_its_hook_is_the_rig_s_error(self):
        rc, lines = run_course(change=case_file('d-carry-swap', 'kill.tsv', 'killed_rc\tnone\nserve\t2\n'))
        self.assertEqual((rc, lines['premise_d-carry-swap_daemon_killed'][0]), (2, 'ERROR'))
        rc, lines = run_course(change=case_file('d-carry-swap', 'serve-killed.log', ''))
        self.assertEqual((rc, lines['premise_d-carry-swap_daemon_killed'][0]), (2, 'ERROR'))

    def test_a_stray_hold_left_by_the_sweep_ends_1(self):
        c = right()
        c['cases'].append(('sweep', 'sweep', '-', '0', 'a6', {
            'trace.tsv': trace('a6', ('sweep', 'before'), ('sweep', 'after'), *WHOLE),
            'first.out': f'snap/a7 {commit_of("a7")}\n', 'first.rc': '0\n',
            'publish.out': f'snap/a6 {commit_of("a6")}\n', 'stray-holds.txt': ''}))
        c['pub'] += [('sweep', 'a6', 90, 507, commit_of('a6')), ('sweep', 'a7', 88, 508, commit_of('a7'))]
        c['rows'].update({'a6': (11, 91), 'a7': (10, 89)})
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_sweep_swept'][0]), (0, 'ok'), not_ok(lines))
        rc, lines = run_course(course=c, change=case_file('sweep', 'stray-holds.txt',
                                                          f'{POOL}@skz-sweep-sweep\tskyzfs-publish\tThu\n'))
        self.assertEqual((rc, lines['pin_sweep_swept'][0]), (1, 'FAILED'))
        # D4 of #158's review: the publish that marks the directory failed.
        rc, lines = run_course(course=c, change=case_file('sweep', 'first.rc', '1\n'))
        self.assertEqual((rc, lines['pin_sweep_first_publish'][0]), (1, 'FAILED'))
        # Its status missing is the rig's error, not a 0.
        rc, lines = run_course(course=c, change=remove(os.path.join('cases', 'sweep', 'first.rc')))
        self.assertEqual((rc, lines['premise_sweep_rig'][0]), (2, 'ERROR'))
        self.assertIn('first.rc', lines['premise_sweep_rig'][1])

    def test_late_s_premise(self):
        c = right()
        c['cases'].append(('d6', 'late', '-', '0', 'a6', {
            'trace.tsv': trace('a6', *WHOLE, ns=1000),
            'record-stopped.txt': RECORD + 'publish a6 phase=asked count=2\n', 'record-stopped.rc': '0\n',
            'publish.out': f'snap/a6 {commit_of("a6")}\n'}))
        c['pub'].append(('d6', 'a6', 90, 507, commit_of('a6')))
        c['rows']['a6'] = (11, 91)
        # Continued at 1105: the look (1110) comes after it, before done (1150).
        rc, lines = run_course(course=c, change=write('marks.tsv', '1105\tcontinued-d6\n'))
        self.assertEqual((rc, lines['premise_d6_answer_lost'][0]), (0, 'ok'), not_ok(lines))
        rc, lines = run_course(course=c, change=write('marks.tsv', '1125\tcontinued-d6\n'))
        self.assertEqual((rc, lines['premise_d6_answer_lost'][0]), (2, 'ERROR'))
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_d6_answer_lost'][0]), (2, 'ERROR'))
        # The record that did not read when the agent was stopped.
        rc, lines = run_course(course=c, change=lambda d: (write('marks.tsv', '1105\tcontinued-d6\n')(d),
                                                           case_file('d6', 'record-stopped.rc', '6\n')(d)))
        self.assertEqual((rc, lines['premise_d6_answer_lost'][0]), (2, 'ERROR'))

    def test_restart_s_premise(self):
        c = right()
        c['cases'].append(('d1', 'restart', '-', '0', 'a6', {
            'trace.tsv': trace('a6', *WHOLE), 'between.txt': 'ref\tnone\nsnaprow\tnone\n',
            'publish.out': f'snap/a6 {commit_of("a6")}\n'}))
        c['pub'].append(('d1', 'a6', 90, 507, commit_of('a6')))
        c['rows']['a6'] = (11, 91)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_d1_pending_at_the_loss'][0]), (0, 'ok'), not_ok(lines))
        landed = f'ref\t{commit_of("a6")}\t3\nsnaprow\t{S}\t11\t91\t{commit_of("a6")}\t{ULID}\t1\t{"0" * 64}\n'
        rc, lines = run_course(course=c, change=case_file('d1', 'between.txt', landed))
        self.assertEqual((rc, lines['premise_d1_pending_at_the_loss'][0]), (2, 'ERROR'))

    def test_a_restart_or_assist_that_did_not_happen_is_the_rig_s_error(self):
        c = right()
        c['cases'].append(('restart', 'restart', '-', '0', '-', {'retry.out': f'snap/a6 {commit_of("a6")}\n'}))
        c['pub'].append(('restart', 'a6', 90, 507, '-'))
        c['rows']['a6'] = (11, 91)
        rc, lines = run_course(course=c)
        # With no T its outcome fails too, and a FAILED line is never
        # hidden behind the premise's error (G3 of #158's review).
        self.assertEqual((rc, lines['premise_restart_pending_at_the_loss'][0]), (1, 'ERROR'))
        self.assertEqual(lines['pin_restart_outcome'][0], 'FAILED')
        c = right()
        c['cases'].append(('assist', 'assist', '-', '0', 'a6', {
            'trace.tsv': trace('a6', *WHOLE), 'publish.out': f'snap/a6 {commit_of("a6")}\n'}))
        c['pub'].append(('assist', 'a6', 90, 507, commit_of('a6')))
        c['rows']['a6'] = (11, 91)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_assist_assisted'][0]), (2, 'ERROR'))
        c['cases'][-1][5]['trace.tsv'] = trace('a6', *(WHOLE[:12] + [('assist', 'before'), ('assist', 'after')]
                                                         + WHOLE[12:]))
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_assist_assisted'][0]), (0, 'ok'), not_ok(lines))

    def test_the_watcher_s_verdict_ends_1(self):
        rc, lines = run_course(change=write('watch.log', '1000\tVERDICT cut 5 differs\n', 'a'))
        self.assertEqual((rc, lines['pin_watcher_reads'][0]), (1, 'FAILED'))

    def test_files_that_do_not_read_are_the_rig_s_error(self):
        for change in (write('cases.tsv', 'x\tplain\n', 'a'), write('cases.tsv', 'x\tnone\t-\t0\t-\n', 'a'),
                       write('published.tsv', 'x\ty\n', 'a'), remove('watch.log'),
                       case_file('trace', 'publish.out', 'what\n'),
                       # The gone list missing, a line of one field or none
                       # named, and a record's dump with no status.
                       remove('published-gone.tsv'), write('published-gone.tsv', 'gone\n'),
                       write('published-gone.tsv', 'gone\t\n'),
                       remove(os.path.join('cases', 'trace', 'record-after.rc'))):
            rc, lines = run_course(change=change)
            self.assertEqual(rc, 2)
            self.assertTrue([k for k, v in lines.items() if v[0] == 'ERROR'], lines)
            self.assertNotIn('FAILED', [v[0] for v in lines.values()])

    def test_one_name_published_is_too_few_for_the_controls(self):
        c = right()
        c['cases'] = c['cases'][:1]
        c['pub'] = c['pub'][:1]
        c['rows'] = {'a1': c['rows']['a1']}
        rc, lines = run_course(course=c)
        self.assertEqual(rc, 2)
        self.assertIn('the controls need two', lines['rig_error'][1])


GAP = 12_000_000_000
# The commit that records a publish asked, before its `ask` point (engine.rs
# `ask`): the agent's `took` starts before it.
ASKING = [('asking', 'before'), ('asking', 'after')]


def notsent_trace(t, gap=GAP, sent_early=False, anew=True):
    """notsent's trace: the points up to holding, the first `ask before`,
    GAP ns of standing, then (ANEW) the round that asks anew and
    publishes; SENT_EARLY puts an `ask after` of the first request
    straight after its stand."""
    head = upto('holding', 'after') + ASKING
    text = trace(t, *head, ('ask', 'before'))
    ns = 1000 + 10 * (len(head) + 1) + gap
    rest = ([('ask', 'after')] if sent_early else []) + (ASKING + WHOLE[WHOLE.index(('ask', 'before')):]
                                                         if anew else [])
    return text + trace(t, *rest, ns=ns)


NOTSENT_ERR = ('skyzfs-agent: report {t} not-sent {ms}: its request was not sent, {ms} ms after its record\'s '
               'time, past the slack of 10000 ms (a slow save of the agent\'s record, or a stop); asked anew at a '
               'later round\n')
HELD = 'held\t5000\t12000005000\t12\n'


class NotSent(unittest.TestCase):
    """The notsent case: the agent stood at `ask before` past the slack
    (#189's `not-sent`)."""

    def judge(self, t='n1', err=None, tr=None, hold=HELD):
        return ac.not_sent(t, NOTSENT_ERR.format(t=t, ms=12000) if err is None else err,
                           ac.read_trace(notsent_trace(t) if tr is None else tr), hold)

    def test_right(self):
        self.assertEqual(self.judge(), ([], []))

    def test_premise(self):
        # No stand, two stands, a short one: the rig did not hold.
        for hold in ('', HELD + HELD, 'held\t5000\t9000005000\t9\n', 'held\tx\ty\t12\n'):
            lack, _ = self.judge(hold=hold)
            self.assertTrue(lack, hold)
        # The agent went on within the slack after the first `ask before`.
        lack, _ = self.judge(tr=notsent_trace('n1', gap=9_000_000_000))
        self.assertIn('within the slack', lack[0])
        # Exactly the slack is within it: the engine's check is `took >
        # ASKING_SLACK` (#193's review, nit).
        lack, _ = self.judge(hold='held\t0\t10000000000\t10\n', err='')
        self.assertIn('the stand lasted 10000 ms, not past the slack of 10000 ms', lack)
        lack, _ = self.judge(tr=notsent_trace('n1', gap=10_000_000_000 - 10))
        self.assertIn('within the slack', lack[0])
        self.assertEqual(self.judge(tr=notsent_trace('n1', gap=10_000_000_000 - 9),
                                    hold='held\t0\t10000000001\t10\n', err=NOTSENT_ERR.format(t='n1', ms=10001)),
                         ([], []))
        # No `ask before` of T: the premise is unmet and nothing is judged.
        self.assertEqual(self.judge(tr=trace('n1', *upto('holding', 'after'))),
                         (['the trace has no `ask before` of n1'], []))
        lack, bad = self.judge(tr=trace('n1', *upto('ask', 'before')))
        self.assertEqual(lack, ['the trace ends at the first `ask before`'])
        # The pin's reason, never printed (the premise fails first), names
        # the end of the trace and not a missing `asking` line.
        lines = notsent_trace('n1').splitlines(keepends=True)
        cut = next(k for k, ln in enumerate(lines) if ln.endswith('\task\tbefore\tn1\n'))
        lack, bad = self.judge(tr=''.join(lines[:cut + 1]))
        self.assertEqual(lack, ['the trace ends at the first `ask before`'])
        self.assertIn('`not-sent 12000`: the trace ends at its first `ask before`, so the time cannot be bounded', bad)

    def test_pin(self):
        _, bad = self.judge(tr=notsent_trace('n1', sent_early=True))
        self.assertTrue(any('the first request was sent' in b for b in bad), bad)
        _, bad = self.judge(tr=notsent_trace('n1', anew=False))
        self.assertTrue(any('not asked anew' in b for b in bad), bad)
        self.assertIn('0 `not-sent` reports, not 1', self.judge(err='')[1])
        self.assertIn('2 `not-sent` reports, not 1', self.judge(err=NOTSENT_ERR.format(t='n1', ms=12000) * 2)[1])
        self.assertEqual(self.judge(err=NOTSENT_ERR.format(t='n2', ms=12000))[1], ['`not-sent` told for n2, not n1'])
        self.assertEqual(self.judge(err=NOTSENT_ERR.format(t='n1', ms=10000))[1],
                         ['`not-sent 10000`: within the slack of 10000 ms',
                          '`not-sent 10000`: shorter than the stand of 12000 ms'])
        # G1 of #193's review: MS is the stand or more, and at most the
        # time from the `asking` commit's line to the line after the stand.
        self.assertEqual(self.judge(err=NOTSENT_ERR.format(t='n1', ms=10001))[1],
                         ['`not-sent 10001`: shorter than the stand of 12000 ms'])
        self.assertEqual(self.judge(err=NOTSENT_ERR.format(t='n1', ms=11999))[1],
                         ['`not-sent 11999`: shorter than the stand of 12000 ms'])
        # The gap rounded up, and 1 ms for the engine's floored ms.
        self.assertEqual(self.judge(err=NOTSENT_ERR.format(t='n1', ms=12001))[1], [])
        self.assertEqual(self.judge(err=NOTSENT_ERR.format(t='n1', ms=12002))[1], [])
        self.assertEqual(self.judge(err=NOTSENT_ERR.format(t='n1', ms=12003))[1],
                         ['`not-sent 12003`: longer than the 12002 ms from `asking before` to the line after the '
                          'first `ask before`'])
        self.assertIn('`not-sent 999999`: longer than the 12002 ms',
                      self.judge(err=NOTSENT_ERR.format(t='n1', ms=999999))[1][0])
        # With no `asking before` of T before the stand, MS has no bound.
        tr = notsent_trace('n1').replace('\tasking\tbefore\tn1\n', '\tasking\tbefore\tn2\n', 1)
        self.assertEqual(self.judge(tr=tr)[1], ['`not-sent 12000`: the trace has no `asking before` of n1 '
                                                'before its first `ask before`, so the time cannot be bounded'])
        # The stand and the trace of #193's run (job 143224687936).
        held = 'held\t1827984774000\t1839984853259\t12\n'
        tr = ('1827984273636\tasking\tbefore\tn1\n1827984756767\tasking\tafter\tn1\n'
              '1827984768117\task\tbefore\tn1\n1841061375366\tcount\tbefore\tn1\n'
              '1841061847399\tasking\tbefore\tn1\n1841062232810\tasking\tafter\tn1\n'
              '1841062237617\task\tbefore\tn1\n1841062397407\task\tafter\tn1\n')
        self.assertEqual(self.judge(tr=tr, hold=held), ([], []))
        self.assertEqual(self.judge(tr=tr, hold=held, err=NOTSENT_ERR.format(t='n1', ms=13079))[1], [])
        self.assertEqual(self.judge(tr=tr, hold=held, err=NOTSENT_ERR.format(t='n1', ms=13080))[1],
                         ['`not-sent 13080`: longer than the 13079 ms from `asking before` to the line after the '
                          'first `ask before`'])

    def test_through_the_course(self):
        c = right()
        c['cases'].append(('notsent', 'notsent', '-', '0', 'n1', {
            'trace.tsv': notsent_trace('n1'), 'publish.out': f'snap/n1 {commit_of("n1")}\n',
            'publish.err': NOTSENT_ERR.format(t='n1', ms=12000), 'hold.tsv': HELD}))
        c['pub'].append(('notsent', 'n1', 95, 509, commit_of('n1')))
        c['rows']['n1'] = (12, 96)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_notsent_not_sent'][0], lines['premise_notsent_held'][0],
                          lines['pin_notsent_first_run'][0]), (0, 'ok', 'ok', 'ok'), not_ok(lines))
        rc, lines = run_course(course=c, change=case_file('notsent', 'publish.err', ''))
        self.assertEqual((rc, lines['pin_notsent_not_sent'][0]), (1, 'FAILED'))
        # The rig's stand missing: its error, exit 2, not a verdict.
        rc, lines = run_course(course=c, change=remove(os.path.join('cases', 'notsent', 'hold.tsv')))
        self.assertEqual((rc, lines['premise_notsent_held'][0]), (2, 'ERROR'))
        self.assertNotIn('pin_notsent_not_sent', lines)

    def test_only_the_names_own_asks_count(self):
        # N11 of #193's review: another name asked after the stand is not
        # T asked anew, and another name's `ask before` first is not T's.
        other = trace('n2', *ASKING, *WHOLE[WHOLE.index(('ask', 'before')):], ns=1000 + GAP + 1000)
        _, bad = self.judge(tr=notsent_trace('n1', anew=False) + other)
        self.assertIn('n1 was not asked anew after the request not sent', bad)
        before = trace('n2', ('ask', 'before'), ns=0)
        self.assertEqual(self.judge(tr=before + notsent_trace('n1')), ([], []))

    def test_a_shim_that_never_stood_is_the_rigs_error_not_the_agents(self):
        # D1 of #193's review: no stand, so a correct agent sent its request
        # at once and told nothing. The course ends 2 and judges no pin of
        # the agent's on it.
        c = right()
        sent = trace('n1', *upto('holding', 'after'), *ASKING, *WHOLE[WHOLE.index(('ask', 'before')):])
        for hold in (None, ''):
            files = {'trace.tsv': sent, 'publish.out': f'snap/n1 {commit_of("n1")}\n', 'publish.err': ''}
            if hold is not None:
                files['hold.tsv'] = hold
            course = dict(c, cases=c['cases'] + [('notsent', 'notsent', '-', '0', 'n1', files)],
                          pub=c['pub'] + [('notsent', 'n1', 95, 509, commit_of('n1'))],
                          rows=dict(c['rows'], n1=(12, 96)))
            rc, lines = run_course(course=course)
            self.assertEqual((rc, lines['premise_notsent_held'][0]), (2, 'ERROR'), not_ok(lines))
            self.assertNotIn('pin_notsent_not_sent', lines)
            self.assertEqual([k for k, v in lines.items() if v[0] == 'FAILED'], [])


class Survivors(unittest.TestCase):
    """G9 of #158's review: the plants that no test killed."""

    def test_killed_at_reads_the_hook_s_line_for_the_point(self):
        # P02: the trace ends where the case names, the hook's line names
        # another point, or names two.
        t = ac.read_trace(trace('x', ('ask', 'after'), ('asked', 'after'), ('ask', 'after')))
        right_line = 'skyzfs-agent: test hook --kill-at: killed at ask after (2)\n'
        other = 'skyzfs-agent: test hook --kill-at: killed at asked after (1)\n'
        self.assertEqual(ac.killed_at('ask:after:2', '137', right_line, t), [])
        self.assertTrue(ac.killed_at('ask:after:2', '137', other, t))
        self.assertTrue(ac.killed_at('ask:after:2', '137', right_line + other, t))

    def test_expected_of_each_scenario_that_publishes(self):
        # P17, P18, P20, with and without a kill.
        for scen in ('restart', 'assist', 'sweep', 'dhook', 'late', 'both'):
            self.assertEqual(ac.expected(scen, '', False, 't'), 'published', scen)
        self.assertEqual(ac.expected('both', 'ask:after:1', False, 't'), 'published')
        self.assertEqual(ac.expected('late', 'asked:after:1', False, 't'), 'published')

    def test_first_rc_names_each_scenario_judged_with_no_kill(self):
        # N20, N23: gone and both always kill; unmarked has its own pin.
        self.assertEqual(set(ac.FIRST_RC), set(ac.EXPECTED) - set(ac.KILLED_ONLY) - {'unmarked'})
        self.assertEqual({k: v for k, v in ac.FIRST_RC.items() if v != '0'},
                         {'destroy': '3', 'tooold': '3', 'runtwice': '1', 'runbad': '6'})

    def test_a_tooold_case_with_no_kill_ends_its_first_run_3(self):
        # N18.
        def course(rc):
            c = right()
            c['cases'].append(('K-tooold', 'tooold', '-', rc, 'o1', {
                'trace.tsv': trace('o1', ('enrol', 'before'), ('intent', 'after'), ('abandon', 'before')),
                'publish.out': 'abandoned o1 too-old\n'}))
            return c
        rc, lines = run_course(course=course('3'))
        self.assertEqual(lines['pin_K-tooold_first_run'][0], 'ok', not_ok(lines))
        self.assertEqual(lines['pin_K-tooold_outcome'][0], 'ok', not_ok(lines))
        rc, lines = run_course(course=course('0'))
        self.assertEqual((rc, lines['pin_K-tooold_first_run'][0]), (1, 'FAILED'))

    def test_a_gone_or_both_case_with_no_kill_is_the_rig_s_error(self):
        # N20, N23: such a case has nothing to judge its first run by.
        c = right()
        c['cases'] = [(i, s, '-' if i == 'gone' else k, '0' if i == 'gone' else r, t, own)
                      for i, s, k, r, t, own in c['cases']]
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_gone_killed'][0]), (2, 'ERROR'))
        self.assertNotIn('pin_gone_first_run', lines)
        c = right()
        c['cases'].append(('b-x', 'both', '-', '0', 'a6', {
            'trace.tsv': trace('a6', *WHOLE), 'publish.out': f'snap/a6 {commit_of("a6")}\n',
            'both-kill.tsv': 'killed_rc\t137\n'}))
        c['pub'].append(('b-x', 'a6', 90, 506, commit_of('a6')))
        c['rows']['a6'] = (10, 91)
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['premise_b-x_killed'][0]), (2, 'ERROR'))
        self.assertNotIn('pin_b-x_first_run', lines)

    def test_a_missed_control_beside_the_rig_s_error_ends_1(self):
        # N62-N64, P58, Q17: a control missed is a verdict, whatever else
        # the course had.
        err = case_file('d-carry-swap', 'kill.tsv', 'killed_rc\tnone\nserve\t2\n')
        rc, lines = run_course(change=err)
        self.assertEqual((rc, lines['premise_d-carry-swap_daemon_killed'][0]), (2, 'ERROR'))
        rc, lines = run_course(change=err, miss_files=True)
        self.assertEqual((rc, lines['ctl_files'][0]), (1, 'MISSED'))
        rc, lines = run_course(change=err, miss_snap=True)
        self.assertEqual(rc, 1)
        self.assertNotEqual(lines['ctl_early'][0], 'CAUGHT_AT_SNAPSHOT')
        with mock.patch.object(ac, 'judge_manifest_json', return_value=[]):
            rc, lines = run_course(change=err)
        self.assertEqual((rc, lines['ctl_manifest'][0]), (1, 'MISSED'))
        with mock.patch.object(ac, 'judge_manifest_json', return_value=[]):
            rc, lines = run_course()
        self.assertEqual((rc, lines['ctl_manifest'][0]), (1, 'MISSED'))

    def test_the_carry_helpers(self):
        # R03: a row on a cut that opens only with a rewind; R11: the first
        # carrier opens as itself; R06: an ask refused, or of another name.
        cuts = [(9, 90, False, 1, 'l9'), (10, 91, True, 1, 'l10'), (11, 92, True, 1, 'l11')]
        ask = (5, 85, 8)
        self.assertEqual(ac.judge_carried(cuts, {'number': 10, 'group': 91}, ask), [])
        self.assertTrue(ac.judge_carried(cuts, {'number': 9, 'group': 90}, ask))
        self.assertEqual(ac.first_carrier(cuts, ask), (10, 91))
        self.assertIsNone(ac.first_carrier(cuts[:1], ask))

        def asked(result, ns='5'):
            return {'event': 'publish', 'op': 'asked', 'result': result, 'sector': '85', 'sectors': '8', 'ns': ns}
        self.assertEqual(ac.last_ask([{'lines': [asked('a5 accepted')]}], 'a5'), ('5', 85, 8))
        for result in ('a5 refused', 'a5x accepted', 'a55 accepted'):
            self.assertIsNone(ac.last_ask([{'lines': [asked(result)]}], 'a5'), result)
        self.assertEqual(ac.last_ask([{'lines': [asked('a5 accepted'), asked('a5 refused', '6')]}], 'a5'),
                         ('5', 85, 8))

    def test_a_carry_hook_whose_name_has_no_row_ends_1(self):
        # R09.
        c = right()
        del c['rows']['a5']
        rc, lines = run_course(course=c)
        self.assertEqual((rc, lines['pin_d-carry-swap_carried_by_the_last_request'][0]), (1, 'FAILED'))


def rline(n, name, took=3000, late=0, skipped=0, ok=True, synced=None):
    return (f'round {n} {"ok" if ok else "failed"} took_ms={took} late_ms={late} skipped={skipped} '
            f'begun={name or "-"} under_way=0' + ('' if synced is None else f' synced={synced}'))


def rounds_of(*lines):
    return ac.read_outputs(''.join(ln + '\n' for ln in lines))['rounds']


def arrivals(*at):
    return ''.join(f'{k}\t{a}\n' for k, a in enumerate(at, 1))


# Three rounds of 3 s at ticks 1000, 1010, 1020 on the rig's clock.
THREE = [rline(1, 'r1'), rline(2, 'r2'), rline(3, 'r3')]
THREE_AT = (1003.0, 1013.0, 1023.0)


def run_out(lines, names):
    return ''.join(f'{ln}\nsnap/{n} {commit_of(n)}\n' if n else f'{ln}\n' for ln, n in zip(lines, names))


def with_run_case(cid, scen, kill, rc, t, own, pub=(('r1', 91), ('r2', 92), ('r3', 93))):
    """The course with a case of `run` added; PUB: the names its runs
    published, with their groups."""
    c = right()
    c['cases'].append((cid, scen, kill, rc, t, own))
    for k, (n, g) in enumerate(pub):
        c['pub'].append((cid, n, g, 600 + k + 10 * len(c['pub']), commit_of(n)))
        c['rows'][n] = (20 + len(c['rows']), g + 1)
    return c


def run_files(**more):
    files = {'trace.tsv': trace('r3', *WHOLE), 'publish.out': run_out(THREE, ('r1', 'r2', 'r3')),
             'publish.rounds.tsv': arrivals(*THREE_AT), 'publish.term-at': '1025.0\n',
             'publish.ended-at': '1025.4\n'}
    files.update(more)
    return files


class Rounds(unittest.TestCase):
    def test_read_arrivals(self):
        self.assertEqual(ac.read_arrivals(arrivals(1.5, 2.25)), [1.5, 2.25])
        self.assertEqual(ac.read_arrivals(''), [])
        for bad in ('2\t1.0\n', '1\t1.0\n1\t2.0\n', '1\tsoon\n', '1 1.0\n', '1\t1.0\tx\n'):
            with self.assertRaises(RigError, msg=bad):
                ac.read_arrivals(bad)

    def test_rounds_at_their_ticks(self):
        self.assertEqual(ac.judge_rounds(rounds_of(*THREE), list(THREE_AT), 3), [])
        # Within TICK_SLACK of the tick on the rig's clock.
        self.assertEqual(ac.judge_rounds(rounds_of(*THREE), [1003.0, 1013.9, 1023.4], 3), [])

    def test_too_few_rounds(self):
        self.assertTrue(ac.judge_rounds(rounds_of(*THREE[:2]), list(THREE_AT[:2]), 3))
        self.assertTrue(ac.judge_rounds([], [], 1))

    def test_numbering(self):
        r = rounds_of(rline(1, 'r1'), rline(3, 'r2'), rline(4, 'r3'))
        self.assertTrue(any('numbered' in b for b in ac.judge_rounds(r, list(THREE_AT), 3)))
        r = rounds_of(rline(2, 'r1'), rline(3, 'r2'), rline(4, 'r3'))
        self.assertTrue(any('numbered' in b for b in ac.judge_rounds(r, list(THREE_AT), 3)))

    def test_a_failed_round(self):
        r = rounds_of(rline(1, 'r1'), rline(2, 'r2', ok=False), rline(3, 'r3'))
        self.assertTrue(any('failed' in b for b in ac.judge_rounds(r, list(THREE_AT), 3)))

    def test_no_publish_begun_or_a_name_twice(self):
        r = rounds_of(rline(1, 'r1'), rline(2, None), rline(3, 'r3'))
        self.assertTrue(any('began no publish' in b for b in ac.judge_rounds(r, list(THREE_AT), 3)))
        r = rounds_of(rline(1, 'r1'), rline(2, 'r1'), rline(3, 'r3'))
        self.assertTrue(any('twice' in b for b in ac.judge_rounds(r, list(THREE_AT), 3)))

    def test_lines_the_rig_did_not_see_come(self):
        self.assertTrue(any('saw 2' in b for b in ac.judge_rounds(rounds_of(*THREE), list(THREE_AT[:2]), 3)))

    def test_a_round_past_its_tick_skips_it(self):
        # Round 2 took 12 s: tick 1020 is skipped, round 3 begins at 1030.
        r = rounds_of(rline(1, 'r1'), rline(2, 'r2', took=12000, skipped=1), rline(3, 'r3'))
        self.assertEqual(ac.judge_rounds(r, [1003.0, 1022.0, 1033.0], 3), [])
        # Not skipped: round 3 at 1020 would have been late by 2 s.
        r = rounds_of(rline(1, 'r1'), rline(2, 'r2', took=12000), rline(3, 'r3', late=2000))
        self.assertEqual(ac.judge_rounds(r, [1003.0, 1022.0, 1025.0], 3), [])

    def test_a_round_ended_in_time_skips_none(self):
        r = rounds_of(rline(1, 'r1'), rline(2, 'r2', skipped=1), rline(3, 'r3'))
        self.assertTrue(any('skipped 1' in b for b in ac.judge_rounds(r, [1003.0, 1013.0, 1033.0], 3)))

    def test_a_late_round_after_one_ended_in_time(self):
        r = rounds_of(rline(1, 'r1'), rline(2, 'r2', late=1500), rline(3, 'r3'))
        self.assertTrue(any('1500 ms after its tick' in b
                            for b in ac.judge_rounds(r, [1003.0, 1014.5, 1023.0], 3)))
        r = rounds_of(rline(1, 'r1'), rline(2, 'r2', late=900), rline(3, 'r3'))
        self.assertEqual(ac.judge_rounds(r, [1003.0, 1013.9, 1023.0], 3), [])

    def test_a_round_off_its_tick_on_the_rig_clock(self):
        # Round 2 says it began on its tick; the rig saw it 2 s later.
        self.assertTrue(any("rig's clock" in b
                            for b in ac.judge_rounds(rounds_of(*THREE), [1003.0, 1015.0, 1023.0], 3)))
        # Or a round every 5 s with every 10.
        self.assertTrue(ac.judge_rounds(rounds_of(*THREE), [1003.0, 1008.0, 1013.0], 3))
        self.assertEqual(ac.judge_rounds(rounds_of(*THREE), [1003.0, 1008.0, 1013.0], 3, every=5), [])

    def test_rounds_after(self):
        self.assertEqual(ac.rounds_after([1003.0, 1013.0], '1014.0\n'), [])
        self.assertEqual(ac.rounds_after([], '1014.0'), [])
        self.assertTrue(any('[3]' in b for b in ac.rounds_after([1003.0, 1013.0, 1014.5], '1014.0')))
        with self.assertRaises(RigError):
            ac.rounds_after([1.0], 'soon')

    def test_ended_within(self):
        self.assertEqual(ac.ended_within('10.0', '11.9'), [])
        self.assertTrue(ac.ended_within('10.0', '12.5'))
        with self.assertRaises(RigError):
            ac.ended_within('10.0', '')


class Run(unittest.TestCase):
    def judged(self, c, cid):
        rc, lines = run_course(course=c, name='arun')
        return rc, {k: v for k, v in lines.items() if cid in k}

    def test_run(self):
        rc, lines = self.judged(with_run_case('R-run', 'run', '-', '0', 'r3', run_files()), 'R-run')
        for k in ('pin_R-run_rounds', 'pin_R-run_ended_on_sigterm', 'pin_R-run_no_round_after_sigterm',
                  'pin_R-run_first_run', 'pin_R-run_outcome'):
            self.assertEqual(lines[k][0], 'ok', (k, lines))
        self.assertEqual(rc, 0, lines)

    def test_run_fails(self):
        for change, key in [
                ({'publish.out': run_out([rline(1, 'r1'), rline(2, 'r2', ok=False), rline(3, 'r3')],
                                         ('r1', 'r2', 'r3'))}, 'rounds'),
                ({'publish.out': run_out(THREE[:2], ('r1', 'r2'))}, 'rounds'),
                ({'publish.rounds.tsv': arrivals(1003.0, 1013.0, 1029.0)}, 'rounds'),
                ({'publish.ended-at': '1028.0\n'}, 'ended_on_sigterm'),
                ({'publish.term-at': '1022.0\n', 'publish.ended-at': '1023.5\n'}, 'no_round_after_sigterm')]:
            rc, lines = self.judged(with_run_case('R-run', 'run', '-', '0', 'r3', run_files(**change)), 'R-run')
            self.assertEqual(lines[f'pin_R-run_{key}'][0], 'FAILED', (change, lines))
            self.assertEqual(rc, 1, (change, lines))
        rc, lines = self.judged(with_run_case('R-run', 'run', '-', '1', 'r3', run_files()), 'R-run')
        self.assertEqual(lines['pin_R-run_first_run'][0], 'FAILED', lines)

    def test_runheld(self):
        held = {'held.rounds': '1\n', 'held.rc': '8\n', 'held-settle.rc': '8\n', 'held.out': '',
                'held.err': 'skyzfs-agent: another agent holds the directory\n'}
        rc, lines = self.judged(with_run_case('R-held', 'runheld', '-', '0', 'r3', run_files(**held)), 'R-held')
        for k in ('pin_R-held_rounds', 'pin_R-held_held', 'pin_R-held_ended_on_sigterm', 'pin_R-held_first_run'):
            self.assertEqual(lines[k][0], 'ok', (k, lines))
        for change in ({'held.rc': '0\n'}, {'held-settle.rc': '1\n'}, {'held.rc': ''},
                       {'held.out': 'snap/r1 x\n'}, {'held.rounds': '3\n'}, {'held.rounds': ''}):
            rc, lines = self.judged(with_run_case('R-held', 'runheld', '-', '0', 'r3',
                                                  run_files(**dict(held, **change))), 'R-held')
            self.assertEqual(lines['pin_R-held_held'][0], 'FAILED', (change, lines))

    def run2(self, **change):
        files = {'trace.tsv': trace('r2', *WHOLE, *upto('intent', 'after')),
                 'publish.out': run_out(THREE[:1], ('r1',)),
                 'publish.err': 'skyzfs-agent: test hook --kill-at: killed at intent after (2)\n',
                 'run2.out': run_out([rline(1, 'r4'), rline(2, 'r5')], ('r4', 'r5')), 'run2.rc': '0\n',
                 'run2.rounds.tsv': arrivals(2003.0, 2013.0), 'run2.term-at': '2014.0\n',
                 'run2.ended-at': '2014.2\n', 'settle.out': f'snap/r2 {commit_of("r2")}\n'}
        files.update(change)
        return with_run_case('R-kill', 'runkill', 'intent:after:2', '137', 'r2', files,
                             pub=(('r1', 91), ('r2', 92), ('r4', 94), ('r5', 95)))

    def test_runkill(self):
        rc, lines = self.judged(self.run2(), 'R-kill')
        for k in ('premise_R-kill_killed', 'pin_R-kill_restarted', 'pin_R-kill_ended_on_sigterm',
                  'pin_R-kill_no_round_after_sigterm', 'pin_R-kill_outcome'):
            self.assertEqual(lines[k][0], 'ok', (k, lines))
        for change in ({'run2.rc': '1\n'}, {'run2.out': run_out([rline(1, 'r4')], ('r4',))},
                       {'run2.rounds.tsv': arrivals(2003.0, 2020.0)}):
            rc, lines = self.judged(self.run2(**change), 'R-kill')
            self.assertEqual(lines['pin_R-kill_restarted'][0], 'FAILED', (change, lines))
        rc, lines = self.judged(self.run2(**{'run2.ended-at': '2020.0\n'}), 'R-kill')
        self.assertEqual(lines['pin_R-kill_ended_on_sigterm'][0], 'FAILED', lines)
        rc, lines = self.judged(self.run2(**{'run2.term-at': '2012.0\n'}), 'R-kill')
        self.assertEqual(lines['pin_R-kill_no_round_after_sigterm'][0], 'FAILED', lines)

    def twice(self, rc='1', **change):
        files = {'trace.tsv': trace('r1', *upto('asked', 'after')), 'publish.out': '',
                 'publish.term-at': '1001.0\n', 'publish.ended-at': '1001.3\n',
                 'settle.out': f'snap/r1 {commit_of("r1")}\n'}
        files.update(change)
        return with_run_case('R-twice', 'runtwice', '-', rc, 'r1', files, pub=(('r1', 91),))

    def test_runtwice(self):
        rc, lines = self.judged(self.twice(), 'R-twice')
        for k in ('pin_R-twice_ended_on_second_signal', 'pin_R-twice_first_run', 'pin_R-twice_outcome'):
            self.assertEqual(lines[k][0], 'ok', (k, lines))
        rc, lines = self.judged(self.twice(**{'publish.ended-at': '1004.0\n'}), 'R-twice')
        self.assertEqual(lines['pin_R-twice_ended_on_second_signal'][0], 'FAILED', lines)
        rc, lines = self.judged(self.twice(rc='0'), 'R-twice')
        self.assertEqual(lines['pin_R-twice_first_run'][0], 'FAILED', lines)

    def bad(self, kind, rc='6', **change):
        words = {'corrupt': 'the record is corrupt (line 1); a person must judge it',
                 'volume': f'the record is of volume {"b" * 64}'}[kind]
        files = {'trace.tsv': trace('r1', *WHOLE), 'bad.kind': kind + '\n', 'bad.rounds': '1\n',
                 'publish.out': run_out([rline(1, 'r1'), rline(2, None, took=8, ok=False)], ('r1', None)),
                 'publish.err': f'skyzfs-agent: round 2: {words}\n'}
        if kind == 'volume':
            files['other.rc'] = '1\n'
        files.update(change)
        return with_run_case(f'R-{kind}', 'runbad', '-', rc, 'r1', files, pub=(('r1', 91),))

    def test_runbad(self):
        for kind in ('corrupt', 'volume'):
            rc, lines = self.judged(self.bad(kind), f'R-{kind}')
            keys = [f'pin_R-{kind}_record_judged', f'pin_R-{kind}_first_run', f'pin_R-{kind}_outcome']
            keys += ['premise_R-volume_other_record'] if kind == 'volume' else []
            for k in keys:
                self.assertEqual(lines[k][0], 'ok', (k, lines))
            self.assertEqual(rc, 0, lines)

    def test_runbad_fails(self):
        # Round 2's line, last, says ok; or round 2 ended with a publish.
        ok_out = run_out([rline(1, 'r1'), rline(2, 'r2')], ('r1', None))
        for kind, change in [
                ('corrupt', {'publish.out': ok_out}),
                ('corrupt', {'publish.out': run_out([rline(1, 'r1'), rline(2, 'r2')], ('r1', 'r2'))}),
                ('corrupt', {'publish.err': f'skyzfs-agent: round 2: the record is of volume {"b" * 64}\n'}),
                ('corrupt', {'bad.rounds': '2\n'}),
                ('corrupt', {'publish.err': 'skyzfs-agent: round 2: the daemon: gone\n'}),
                ('corrupt', {'publish.err': 'skyzfs-agent: round 3: the record is corrupt (x)\n'}),
                ('volume', {'publish.err': 'skyzfs-agent: round 2: the record is corrupt (x)\n'}),
                ('corrupt', {'publish.out': run_out([rline(1, 'r1'), rline(2, None, ok=False)], ('r1', None))
                             + 'snap/r9 x\n'})]:
            rc, lines = self.judged(self.bad(kind, **change), f'R-{kind}')
            self.assertEqual(lines[f'pin_R-{kind}_record_judged'][0], 'FAILED', (kind, change, lines))
        rc, lines = self.judged(self.bad('corrupt', rc='1'), 'R-corrupt')
        self.assertEqual(lines['pin_R-corrupt_first_run'][0], 'FAILED', lines)
        rc, lines = self.judged(self.bad('volume', **{'other.rc': '0\n'}), 'R-volume')
        self.assertEqual(lines['premise_R-volume_other_record'][0], 'ERROR', lines)
        self.assertEqual(rc, 2, lines)

    def test_runbad_kind_and_count_are_the_rigs(self):
        for change in ({'bad.kind': 'other\n'}, {'bad.rounds': 'one\n'}):
            rc, lines = self.judged(self.bad('corrupt', **change), 'R-corrupt')
            self.assertEqual(rc, 2, (change, lines))


CUTS_TOP = 'cuts attachment=' + 'a' * 32 + ' state=' + 'b' * 32 + ' count=40 group=120 opens=itself'
CUTS_AFTER = 'cuts attachment=' + 'a' * 32 + ' state=' + 'b' * 32 + ' count=12 group=114 opens=rewind'
# Protocol 3 (M2.7b-1) ends the answer with the rewind mark: after the
# import, the count the daemon started with (as on the kernel, where run
# 45998074504 read count=65 rewound=65).
CUTS_TOP3, CUTS_AFTER3 = CUTS_TOP + ' rewound=0', CUTS_AFTER + ' rewound=12'


# The request log of R-rewind's run: cut 17 opens only as a rewind, cut
# 18 as itself, and round 1 asked r1 from it, accepted; then r2 from 19.
REWIND_TAIL = [('cut', 17, 113, 'rewind'), ('cut', 18, 116, 'itself'), ('ask', 'r1', 116, 18, 'accepted'),
               ('cut', 19, 121, 'itself'), ('ask', 'r2', 121, 19, 'accepted')]
# As REWIND_TAIL, with each ask refused rewound once (rule R) before it
# was accepted.
REFUSED_TAIL = [('cut', 17, 113, 'rewind'), ('cut', 18, 116, 'itself'), ('ask', 'r1', 116, 18, 'refused rewound'),
                ('ask', 'r1', 116, 18, 'accepted'), ('ask', 'r2', 121, 19, 'refused rewound'),
                ('ask', 'r2', 121, 19, 'accepted')]


class Rewind(unittest.TestCase):
    def test_read_cuts(self):
        self.assertEqual(ac.read_cuts(CUTS_TOP + '\n'), (120, 'itself'))
        self.assertEqual(ac.read_cuts(CUTS_AFTER), (114, 'rewind'))
        self.assertEqual(ac.read_cuts('cuts attachment=a state=none count=0 group=none opens=none'), (None, 'none'))
        for bad in ('', 'refused gone the daemon', 'cuts group=12', 'cuts group=12 opens=maybe',
                    'accepted group=12 opens=rewind'):
            with self.assertRaises(RigError, msg=bad):
                ac.read_cuts(bad)
        self.assertEqual(ac.read_cuts(CUTS_TOP3 + '\n'), (120, 'itself'))
        self.assertEqual(ac.read_cuts(CUTS_AFTER3), (114, 'rewind'))
        for bad in (CUTS_AFTER + ' rewound=x', CUTS_AFTER + ' rewound=', CUTS_AFTER + ' rewound=12 more=1',
                    CUTS_AFTER + ' other=1', CUTS_AFTER + 'x', CUTS_AFTER + ' rewound=1\u00b2'):
            with self.assertRaises(RigError, msg=bad):
                ac.read_cuts(bad)

    def test_read_mark(self):
        self.assertIsNone(ac.read_mark(CUTS_AFTER))
        self.assertEqual(ac.read_mark(CUTS_AFTER3 + '\n'), 12)
        self.assertEqual(ac.read_mark(CUTS_TOP3), 0)
        for bad in ('', 'refused gone x', CUTS_AFTER + ' rewound=x', CUTS_AFTER + ' rewound=-1'):
            with self.assertRaises(RigError, msg=bad):
                ac.read_mark(bad)

    def test_rewind_premise(self):
        self.assertEqual(ac.rewind_premise('112\n', CUTS_TOP, CUTS_AFTER), [])
        self.assertTrue(ac.rewind_premise('112', CUTS_TOP, CUTS_AFTER.replace('rewind', 'itself')))
        self.assertTrue(ac.rewind_premise('120', CUTS_TOP, CUTS_AFTER))
        self.assertTrue(ac.rewind_premise('112', CUTS_TOP.replace('group=120 opens=itself', 'group=none opens=none'),
                                          CUTS_AFTER))
        with self.assertRaises(RigError):
            ac.rewind_premise('', CUTS_TOP, CUTS_AFTER)
        self.assertEqual(ac.rewind_premise('112', CUTS_TOP3, CUTS_AFTER3), [])
        self.assertTrue(ac.rewind_premise('112', CUTS_TOP3, CUTS_AFTER3.replace('opens=rewind', 'opens=itself')))

    def test_judge_synced(self):
        good, ask = rounds_of(rline(1, 'r1', synced=5), rline(2, 'r2', synced=0)), (18, 'itself')
        self.assertEqual(ac.judge_synced(good, {'r1': 'c', 'r2': 'c'}, '', ask), [])
        for rounds, pub, err, a, what in [
                ([], {}, '', ask, 'no round line'),
                (rounds_of(rline(1, 'r1'), rline(2, 'r2')), {'r1': 'c'}, '', ask, 'no synced='),
                (rounds_of(rline(1, 'r1', synced=0), rline(2, 'r2', synced=0)), {'r1': 'c'}, '', ask, 'synced 0'),
                (rounds_of(rline(1, None, synced=5)), {}, '', None, 'began no publish'),
                (rounds_of(rline(1, 'r1', synced=5)), {'r2': 'c'}, '', ask, 'not printed published'),
                (rounds_of(rline(1, 'r1', synced=5), rline(2, 'r2', synced=1)), {'r1': 'c'}, '', ask, 'synced again'),
                (good, {'r1': 'c'}, 'skyzfs-agent: round 2: no publish begun: the newest cut, of group 9, does not '
                                    'open as itself: the daemon counted no cut after a sync\n', ask, 'standard error'),
                (good, {'r1': 'c'}, '', None, 'no ask of r1'),
                (good, {'r1': 'c'}, '', (17, 'rewind'), 'from cut 17, which opens rewind'),
                (good, {'r1': 'c'}, '', (19, None), 'has no cut line before the ask')]:
            bad = ac.judge_synced(rounds, pub, err, a)
            self.assertTrue(any(what in b for b in bad), (what, bad))

    def test_first_ask_cut(self):
        inst = ac.cut_daemon_check.parse_log(log_text([], tail=REFUSED_TAIL))
        self.assertEqual(ac.first_ask_cut(inst, 'r1'), (18, 'itself'))
        self.assertEqual(ac.first_ask_cut(inst, 'r9'), None)
        self.assertEqual(ac.first_ask_answer(inst, 'r1'), 'refused rewound')
        self.assertEqual(ac.first_ask_answer(inst, 'r9'), None)
        self.assertEqual(ac.refused_rewound(inst, {'r1', 'r2'}), 2)
        self.assertEqual(ac.refused_rewound(inst, {'r2'}), 1)
        inst = ac.cut_daemon_check.parse_log(log_text([], tail=REWIND_TAIL))
        self.assertEqual(ac.first_ask_answer(inst, 'r1'), 'accepted')
        self.assertEqual(ac.refused_rewound(inst, {'r1', 'r2'}), 0)
        # A cut line numbered C after the ask, or of another number, is
        # not the cut it was asked from; the last one before it is.
        inst = ac.cut_daemon_check.parse_log(log_text([], tail=[
            ('cut', 18, 116, 'rewind'), ('cut', 18, 117, 'itself'), ('ask', 'r1', 116, 18, 'accepted')]))
        self.assertEqual(ac.first_ask_cut(inst, 'r1'), (18, 'itself'))
        inst = ac.cut_daemon_check.parse_log(log_text([], tail=[
            ('cut', 17, 116, 'itself'), ('ask', 'r1', 116, 18, 'accepted'), ('cut', 18, 117, 'itself')]))
        self.assertEqual(ac.first_ask_cut(inst, 'r1'), (18, None))

    def case(self, tail=None, **change):
        # Round 1's syncs and settle took 14 s: round 2 is tick 10's, 4 s late.
        lines = [rline(1, 'r1', took=14000, synced=6), rline(2, 'r2', late=4000, synced=0)]
        files = {'trace.tsv': trace('r2', *WHOLE), 'publish.out': run_out(lines, ('r1', 'r2')),
                 'publish.rounds.tsv': arrivals(1014.0, 1017.0), 'publish.term-at': '1018.0\n',
                 'publish.ended-at': '1018.3\n', 'rewind-txg': '112\n', 'rewind-top.txt': CUTS_TOP3 + '\n',
                 'rewind-cuts.txt': CUTS_AFTER3 + '\n'}
        files.update(change)
        c = with_run_case('R-rewind', 'runrewind', '-', '0', 'r2', files, pub=(('r1', 121), ('r2', 122)))
        c['tail'] = REWIND_TAIL if tail is None else tail
        return c

    def judged(self, c):
        rc, lines = run_course(course=c, name='arun')
        return rc, {k: v for k, v in lines.items() if 'R-rewind' in k}

    def test_runrewind(self):
        rc, lines = self.judged(self.case())
        for k in ('premise_R-rewind_rewound', 'pin_R-rewind_synced_past', 'pin_R-rewind_rounds',
                  'pin_R-rewind_ended_on_sigterm', 'pin_R-rewind_no_round_after_sigterm', 'pin_R-rewind_first_run',
                  'pin_R-rewind_outcome', 'pin_R-rewind_first_ask_accepted'):
            self.assertEqual(lines[k][0], 'ok', (k, lines))
        self.assertEqual(rc, 0, lines)
        self.assertIn('from cut 18, answered accepted; the rewind mark after the import was 12 (the newest cut '
                      'before it of group 120); 0 asks refused rewound', lines['pin_R-rewind_first_ask_accepted'][1])
        self.assertNotIn('obs_R-rewind_mark', lines)

    def test_judge_first_ask(self):
        self.assertEqual(ac.judge_first_ask((18, 'itself'), 'accepted', 12, 0), [])
        for args, what in [(((18, 'itself'), 'accepted', None, 0), 'no rewound='),
                           ((None, None, 12, 0), 'asked no publish'),
                           (((18, 'itself'), None, 12, 0), 'asked no publish'),
                           (((18, 'itself'), 'refused rewound', 12, 0), "answered 'refused rewound'"),
                           (((12, 'itself'), 'accepted', 12, 0), 'not above the rewind mark 12'),
                           (((11, 'itself'), 'accepted', 12, 0), 'not above the rewind mark 12'),
                           (((18, 'itself'), 'accepted', 12, 1), '1 asks')]:
            bad = ac.judge_first_ask(*args)
            self.assertEqual(len(bad), 1, (args, bad))
            self.assertIn(what, bad[0], args)

    def test_runrewind_first_ask_not_accepted(self):
        # A daemon of protocol 2 (no mark), a first ask refused, a first
        # ask from a count at the mark, a later ask refused rewound.
        for change, tail in [({'rewind-top.txt': CUTS_TOP + '\n', 'rewind-cuts.txt': CUTS_AFTER + '\n'}, None),
                             ({}, REFUSED_TAIL),
                             ({'rewind-cuts.txt': CUTS_AFTER + ' rewound=18\n'}, None),
                             ({}, REWIND_TAIL[:-1] + [('ask', 'r2', 121, 19, 'refused rewound'),
                                                      ('ask', 'r2', 121, 19, 'accepted')])]:
            rc, lines = self.judged(self.case(tail=tail, **change))
            self.assertEqual(lines['pin_R-rewind_first_ask_accepted'][0], 'FAILED', (change, tail, lines))
            self.assertEqual(rc, 1, (change, tail, lines))

    def test_runrewind_fails(self):
        for change, key in [
                ({'publish.out': run_out([rline(1, 'r1', took=14000, synced=0),
                                          rline(2, 'r2', late=4000, synced=0)], ('r1', 'r2'))}, 'synced_past'),
                ({'publish.out': run_out([rline(1, 'r1', took=14000, skipped=1),
                                          rline(2, 'r2', late=4000)], ('r1', 'r2'))}, 'synced_past'),
                ({'publish.err': 'skyzfs-agent: round 1: no publish begun: x\n'}, 'synced_past'),
                ({'publish.out': run_out([rline(1, 'r1', took=14000, synced=6)], ('r1',))}, 'rounds'),
                ({'publish.ended-at': '1021.0\n'}, 'ended_on_sigterm'),
                ({'publish.rounds.tsv': arrivals(1014.0, 1023.0)}, 'rounds')]:
            rc, lines = self.judged(self.case(**change))
            self.assertEqual(lines[f'pin_R-rewind_{key}'][0], 'FAILED', (change, lines))
            self.assertEqual(rc, 1, (change, lines))

    def test_runrewind_began_behind(self):
        # Round 1 asked first from a cut that opens only as a rewind: it
        # began while behind, though the publish landed in time (M1).
        for tail in ([('cut', 17, 113, 'rewind'), ('ask', 'r1', 113, 17, 'refused rewound'),
                      ('cut', 18, 116, 'itself'), ('ask', 'r1', 116, 18, 'accepted')],
                     [('ask', 'r2', 116, 18, 'accepted')]):
            rc, lines = self.judged(self.case(tail=tail))
            self.assertEqual(lines['pin_R-rewind_synced_past'][0], 'FAILED', (tail, lines))
            self.assertEqual(rc, 1, (tail, lines))

    def test_runrewind_premise(self):
        for change in ({'rewind-cuts.txt': CUTS_AFTER.replace('rewind', 'itself')}, {'rewind-txg': '120\n'}):
            rc, lines = self.judged(self.case(**change))
            self.assertEqual(lines['premise_R-rewind_rewound'][0], 'ERROR', (change, lines))
            self.assertNotIn('pin_R-rewind_synced_past', lines)
            self.assertNotIn('pin_R-rewind_first_ask_accepted', lines)
            self.assertEqual(rc, 2, (change, lines))
        rc, lines = self.judged(self.case(**{'rewind-cuts.txt': 'refused gone x\n'}))
        self.assertEqual(rc, 2, lines)


if __name__ == '__main__':
    unittest.main()
