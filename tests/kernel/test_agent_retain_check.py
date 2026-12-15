#!/usr/bin/env python3
"""Tests of agent_retain_check.py: a course whose every case holds, built
in a temporary directory, and each pin made to fail by one change."""
import contextlib
import functools
import hashlib
import io
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import agent_retain_check as rc  # noqa: E402
from cut_check import RigError  # noqa: E402

POOL = rc.POOL
PID = 4242
KILLED = 'skyzfs-agent: test hook --kill-at: killed at {} {} ({})'
CUT = 'killed here'
# In a case's 'retires': a mark of the rig at that point of the log.
MARK = 'mark'
# In a case's 'retires': (BEGAN, t), run2's point `intent before t` at
# that point of the log (run2.trace.tsv), where its round began.
BEGAN = 'began'
OTHER_AGAIN = 'retire refused other: snap/o1 names another commit than this publish\'s; the local snapshot is kept'
OTHER_SAID = "retire refused other: snap/T names commit {}, not the request's; it is left as it is"
STUCK_SAID = ('skyzfs-agent: report s1 not-retired: tried again at the next round: zfs destroy skzcut/c1@s1: '
              'cannot destroy snapshot skzcut/c1@s1: dataset is busy')


def commit_of(t):
    return hashlib.sha256(t.encode()).hexdigest()


def guid_of(s):
    return str(int(hashlib.sha256(s.encode()).hexdigest()[:12], 16))


def members(t):
    return [f'{POOL}@{t}'] + [f'{POOL}/{c}@{t}' for c in rc.CHILDREN]


def snaps_text(names, extra=(), less=()):
    rows = [(s, guid_of(s)) for t in names for s in members(t) if s not in less] + list(extra)
    return ''.join(f'{s}\t{g}\n' for s, g in rows)


def out_text(rounds):
    """[[item]] -> a run's stdout: each round's items, then its line. An
    item is ('snap', t), ('retired', t), ('unsettled', t), ('abandoned', t, why),
    ('forgotten', t, why), or ('begun', t), which names the round line's
    begun= and prints nothing (by default the round's last snap, or -),
    or ('failed',), which makes the round line `failed`, or ('line', x),
    which prints x as it is; a round whose
    last item is CUT was cut by a kill (no round line)."""
    out = []
    for n, items in enumerate(rounds, 1):
        begun, how = '-', 'ok'
        for it in items:
            if it == CUT:
                continue
            if it[0] == 'failed':
                how = 'failed'
            elif it[0] == 'begun':
                begun = it[1]
            elif it[0] == 'snap':
                begun = it[1]
                out.append(f'snap/{it[1]} {commit_of(it[1])}')
            elif it[0] in ('retired', 'unsettled'):
                out.append(f'{it[0]} {it[1]}')
            elif it[0] == 'line':
                out.append(it[1])
            else:
                out.append(f'{it[0]} {it[1]} {it[2]}')
        if not items or items[-1] != CUT:
            out.append(f'round {n} {how} took_ms=1200 late_ms=0 skipped=0 begun={begun} under_way=0 synced=0 bound=0')
    return ''.join(ln + '\n' for ln in out)


def model():
    """The course as the recorder leaves it when every case holds."""
    ks = [f'k{i}' for i in range(1, 8)]
    bs = [f'b{i}' for i in range(1, 14)]
    m = {}
    m['K'] = {
        'runs': {'publish': [[('snap', ks[0])], [('snap', ks[1])], [('snap', ks[2])]]
                 + [[('retired', ks[i - 3]), ('snap', ks[i])] for i in range(3, 7)]},
        'kept': ks[4:], 'retired': ks[:4], 'retires': [(t, 'retired') for t in ks[:4]],
        'extra_snaps': [(f'{POOL}/late@k1', '501'), (f'{POOL}/c2@k1', '301')],
        'files': {'others.tsv': f'late\t{POOL}/late@k1\t-\t501\nremade\t{POOL}/c2@k1\t300\t301\n',
                  'others.rounds': '1\n'},
    }
    m['S'] = {
        'runs': {'publish': [[('snap', 's1')], [('snap', 's2')], [('snap', 's3')],
                             [('retired', 's2'), ('snap', 's4')],
                             [('retired', 's1'), ('retired', 's3'), ('snap', 's5')],
                             [('retired', 's4'), ('snap', 's6')]]},
        'err': {'publish': STUCK_SAID + '\n'},
        'kept': ['s5', 's6'], 'retired': ['s1', 's2', 's3', 's4'],
        'retires': [('s1', 'retired'), ('s2', 'retired'), ('s3', 'retired'), ('s4', 'retired')],
        'files': {'held.rounds': '1\n', 'released.rounds': '4\n',
                  'stuck-dump.txt': 'volume ab\nenrolled skzcut pool_guid=1 leaf_guid=2\n'
                                    f'published s3 commit={commit_of("s3")} group=9 members=4 at_ms=3 retire=-\n'
                                    f'published s4 commit={commit_of("s4")} group=9 members=4 at_ms=3 retire=-\n'
                                    'stuck s1 members=4 at_ms=2\n',
                  'stuck-row.txt': 'ref\tnone\nsnaprow\tnone\n',
                  'stuck-snaps.txt': snaps_text(['s3', 's4'], [(f'{POOL}@s1', '11'), (f'{POOL}/c1@s1', '12')])},
    }
    for cid, x in (('X-retire', 'x'), ('X-retain', 'y'), ('X-destroy', 'z')):
        effect, side, n = rc.KILLS[cid].split(':')
        first = [[('snap', f'{x}1')], [('snap', f'{x}2')],
                 ([('retired', f'{x}1')] if cid == 'X-retain' else []) + [CUT]]
        less = (f'{POOL}/c1/g@{x}1',) if cid == 'X-destroy' else ()
        m[cid] = {
            'runs': {'publish': first,
                     'run2': [[('retired', f'{x}1'), ('snap', f'{x}3'), ('snap', f'{x}4')],
                              [('retired', f'{x}2'), ('retired', f'{x}3'), ('snap', f'{x}5')]]},
            'err': {'publish': KILLED.format(effect, side, n) + '\n'}, 'rc': {'publish': '137'},
            'kept': [f'{x}4', f'{x}5'], 'retired': [f'{x}1', f'{x}2', f'{x}3'],
            'retires': [(f'{x}1', a) for a in rc.X_WANT[cid][0]] + [(f'{x}2', 'retired'), (f'{x}3', 'retired')],
            'files': {'killed-snaps.txt': snaps_text([f'{x}1', f'{x}2'], less=less)},
        }
    m['B'] = {
        'runs': {'publish': [[('snap', t)] for t in bs[:10]],
                 'run2': [[('retired', t) for t in bs[:8]] + [('snap', bs[10])],
                          [('retired', t) for t in bs[8:10]] + [('snap', bs[11])],
                          [('retired', bs[10]), ('snap', bs[12])]]},
        'kept': bs[11:], 'retired': bs[:11], 'retires': [(t, 'retired') for t in bs[:11]],
    }
    # Z: four names at --keep 60; the store down for run2's three rounds,
    # each beginning a publish (z1 to z3, its first point where the
    # round began) and asking w1 once, refused store, and a fourth round
    # (z4) whose line came after the SIGTERM (as on the kernel: it asked
    # nothing); then run retires w1 to w4.
    m['Z'] = {
        'runs': {'publish': [[('snap', 'w1')], [('snap', 'w2')], [('snap', 'w3')], [('snap', 'w4')]],
                 'run2': [[('begun', f'z{i}')] for i in range(1, 5)],
                 'run': [[('retired', 'w1'), ('retired', 'w2'), ('retired', 'w3')], [('snap', 'w5')],
                         [('retired', 'w4'), ('snap', 'w6')]]},
        'kept': ['w5', 'w6'], 'retired': ['w1', 'w2', 'w3', 'w4'],
        'retires': [(MARK, 'freeze-Z')] + [r for i in range(1, 4) for r in ((BEGAN, f'z{i}'), ('w1', 'refused store'))]
        + [(BEGAN, 'z4'), (MARK, 'thaw-Z')] + [(t, 'retired') for t in ('w1', 'w2', 'w3', 'w4')],
        'files': {'run2.rounds.tsv': '1\t100.5\n2\t110.7\n3\t125.0\n4\t125.3\n', 'run2.term-at': '125.1\n'},
    }
    m['A-old'] = {
        'runs': {'publish': [[('begun', 'a1')], [('abandoned', 'a1', 'too-old'), ('snap', 'a2')],
                             [('retired', 'a1'), ('snap', 'a3')], [('snap', 'a4')]]},
        'kept': ['a2', 'a3', 'a4'], 'retired': ['a1'], 'retires': [],
        'files': {'given-up.txt': 'volume ab\nabandoned a1 why=too-old at_ms=5 left=members:4\n',
                  'given-up.wait': '0\n'},
    }
    for cid, t, left in (('A-nothing', 'n', 'nothing'), ('A-members', 'm', 'members:4')):
        effect, side, n = rc.KILLS[cid].split(':')
        run = [[('snap', f'{t}2')], [('snap', f'{t}3')] + ([('retired', f'{t}1')] if cid == 'A-members' else []),
               [('snap', f'{t}4')]]
        m[cid] = {
            'runs': {'publish': [], 'run': run},
            'err': {'publish': KILLED.format(effect, side, n) + '\n'}, 'rc': {'publish': '137'},
            'kept': [f'{t}2', f'{t}3', f'{t}4'], 'retired': [f'{t}1'] if cid == 'A-members' else [],
            'gone': [f'{t}1'], 'retires': [],
            'files': {'names.txt': f'{t}1\n', 'giveup.out': f'abandoned {t}1 person\n', 'giveup.rc': '3\n',
                      'given-up.txt': f'volume ab\nabandoned {t}1 why=person at_ms=1 left={left}\n'},
        }
    # A-members: two rounds with a keep of 3600 s first, then the run
    # with 5 s, which looks snap/m1 up before it destroys m1's members.
    a = m['A-members']
    a['runs'] = {'publish': [], 'young': [[('snap', 'my1')], [('snap', 'my2')]], 'run': a['runs']['run']}
    a['kept'] = ['my1', 'my2'] + a['kept']
    a['files']['young-dump.txt'] = 'volume ab\nabandoned m1 why=person at_ms=1 left=members:4\n'
    a['files']['young-dump.rc'] = '0\n'
    a['files']['young-snaps.txt'] = snaps_text(['m1', 'my1', 'my2'])
    a['files']['trace.tsv'] = trace_text([('take', 'after', 'm1'), ('taken', 'before', 'm1'), ('taken', 'after', 'm1')]
                                         + [('look-given-up', s, 'm1') for s in ('before', 'after')]
                                         + [('destroy-member', s, 'm1') for _ in range(4) for s in ('before', 'after')])
    # O: o1 and o2 published; node B moved snap/o1 to o2's commit; run2
    # asks o1's retire once (refused other) and stops it; held says it
    # again from its record; the person destroys o1's @t and forgets it;
    # run goes on.
    c1, c2 = commit_of('o1'), commit_of('o2')
    moved_row = f'ref\t{c2}\t7\nsnaprow\tpublished\t3\t40\t{c1}\to1\t10\t{"0" * 64}\n'

    def dump(names, other=('o1',)):
        return 'volume ab\nenrolled skzcut pool_guid=1 leaf_guid=2\n' + ''.join(
            f'published {t} commit={commit_of(t)} group=9 members=4 at_ms=3 retire='
            + ('other' if t in other else '-') + '\n' for t in names)
    m['O'] = {
        'runs': {'publish': [[('snap', 'o1')], [('snap', 'o2')]],
                 'run2': [[('stopped', 'o1', OTHER_SAID.format(c2)),
                           ('snap', 'o3')], [('retired', 'o2'), ('snap', 'o4')], [('retired', 'o3'), ('snap', 'o5')]],
                 'held': [[('stopped', 'o1', OTHER_AGAIN), ('retired', 'o4'), ('snap', 'o6')],
                          [('retired', 'o5'), ('snap', 'o7')]],
                 'run': [[('retired', 'o6'), ('snap', 'o8')], [('retired', 'o7'), ('snap', 'o9')]]},
        'kept': ['o8', 'o9'], 'retired': [f'o{i}' for i in range(2, 8)],
        'retires': [('o1', 'refused other', c1, c2)] + [(f'o{i}', 'retired') for i in range(2, 8)],
        'files': {'moved.txt': f'snap\tmoved\to1\t{c1}\t{c2}\n', 'row-moved.txt': moved_row, 'row-o1.txt': moved_row,
                  'forget-held.out': '', 'forget-held.rc': '8\n', 'stopped-dump.txt': dump(['o1', 'o6', 'o7']),
                  'stopped-dump.rc': '0\n', 'person-snaps.txt': snaps_text(['o1', 'o6', 'o7']), 'kept-name.txt': 'o7\n',
                  'forget-absent.out': '', 'forget-absent.rc': '1\n', 'forget-kept.out': '', 'forget-kept.rc': '1\n',
                  'forget.out': f'forgotten o1 (stopped other; commit={c1}; {rc.FORGOTTEN_BY_A_PERSON})\n',
                  'forget.rc': '0\n', 'forgotten-dump.txt': dump(['o6', 'o7']), 'forgotten-dump.rc': '0\n'},
    }
    for c in m.values():
        c.setdefault('files', {})
        c.setdefault('err', {})
    return m


def trace_text(points, ns=1000):
    """[(effect, side, name)] -> --trace-points' text."""
    return ''.join(f'{ns + 10 * i}\t{e}\t{s}\t{n}\n' for i, (e, s, n) in enumerate(points))


def write(d, m, log_extra=(), watch='1\tok head 3\n'):
    """The course's files in D from the model M."""
    log = [f'1000\t{PID}\tstart\t0\t-\t-\t-\t64']
    marks = []
    ns = 1000
    cases = []
    for cid in rc.CASES:
        if cid not in m:
            continue
        c = m[cid]
        cd = os.path.join(d, 'cases', cid)
        os.makedirs(os.path.join(cd, 'agent'), exist_ok=True)
        names = set()
        for lb, rounds in c['runs'].items():
            text = out_text(rounds)
            with open(os.path.join(cd, f'{lb}.out'), 'w') as f:
                f.write(text)
            with open(os.path.join(cd, f'{lb}.err'), 'w') as f:
                f.write(c.get('err', {}).get(lb, ''))
            with open(os.path.join(cd, f'{lb}.rc'), 'w') as f:
                f.write(c.get('rc', {}).get(lb, '0') + '\n')
            for ln in text.splitlines():
                w = ln.split(' ')
                if w[0].startswith('snap/'):
                    names.add(w[0][5:])
                elif w[0] == 'abandoned':
                    names.add(w[1])
        names |= set(c.get('gone', ()))
        files = dict(c.get('files', {}))
        files['printed.txt'] = ''.join(t + '\n' for t in sorted(names))
        for t in names:
            files.setdefault(f'row-{t}.txt', f'ref\t{commit_of(t)}\t1\nsnaprow\tpublished\t3\t40\t{commit_of(t)}\t{t}\t10\t'
                                         f'{"0" * 64}\nmanifest\t10\t{"0" * 64}\tmatches\n'
                             if t in c['kept'] else 'ref\tnone\nsnaprow\tnone\nmanifest\tnone\n')
        files.setdefault('snaps-after.txt', snaps_text(c['kept'], c.get('extra_snaps', ())))
        files.setdefault('record-after.txt', 'volume ab\nenrolled skzcut pool_guid=1 leaf_guid=2\n' + ''.join(
            f'published {t} commit={commit_of(t)} group=9 members=4 at_ms=3 retire=-\n' for t in c['kept']))
        files.setdefault('record-after.rc', '0\n')
        counts = {k: 0 for k in rc.STATUS_KEYS}
        trace = []
        for r in c['retires']:
            t, a = r[:2]
            ns += 10
            if t == MARK:
                marks.append(f'{ns}\t{a}')
                continue
            if t == BEGAN:
                trace.append(f'{ns}\tintent\tbefore\t{a}\n{ns + 1}\tintent\tafter\t{a}\n')
                continue
            if a in rc.ANSWER_KEY:
                counts[rc.ANSWER_KEY[a]] += 1
            log.append(f'{ns}\t{PID}\tpublish\t-\tretire\t-\t-\t{t} {a} commit={r[2] if len(r) > 2 else commit_of(t)}'
                       + (f' found={r[3]}' if len(r) > 3 else ''))
        base = {'publish_retired': 7, 'publish_retire_gone': 2, 'publish_retire_other': 0}
        files.setdefault('status-before.txt', 'version 20\n' + ''.join(f'{k} {v}\n' for k, v in base.items()))
        files.setdefault('status-after.txt', 'version 20\n' + ''.join(
            f'{k} {base[k] + counts[k]}\n' for k in rc.STATUS_KEYS))
        files.setdefault('holds.txt', '')
        if trace:
            files.setdefault('run2.trace.tsv', ''.join(trace))
        for name, text in files.items():
            if text is None:
                continue
            with open(os.path.join(cd, name), 'w') as f:
                f.write(text)
        cases.append(f'{cid}\tscen\t{rc.KILLS.get(cid, "-")}\t0\t-')
    log += list(log_extra)
    with open(os.path.join(d, 'requests.tsv'), 'w') as f:
        f.write(''.join(ln + '\n' for ln in log))
    with open(os.path.join(d, 'cases.tsv'), 'w') as f:
        f.write(''.join(ln + '\n' for ln in cases))
    with open(os.path.join(d, 'marks.tsv'), 'w') as f:
        f.write(''.join(ln + '\n' for ln in marks))
    with open(os.path.join(d, 'watch.log'), 'w') as f:
        f.write(watch)


def run(change=None, **kw):
    """-> (status, {key: verdict}) of the check on the model, changed."""
    m = model()
    if change:
        change(m)
    with tempfile.TemporaryDirectory() as d:
        write(d, m, **kw)
        with contextlib.redirect_stdout(io.StringIO()):
            st = rc.main(['aretain', d, os.path.join(d, 'requests.tsv')])
        with open(os.path.join(d, 'results.tsv')) as f:
            lines = [ln.split('\t') for ln in f.read().splitlines()]
    return st, {ln[0]: ln[1] for ln in lines}, {ln[0]: ln[2] for ln in lines}


class Whole(unittest.TestCase):
    def test_every_pin_holds(self):
        st, v, d = run()
        bad = {k: (x, d[k]) for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')}
        self.assertEqual(bad, {})
        self.assertEqual(st, 0)
        for key in ('pin_K_retired', 'pin_K_keep', 'pin_K_retired_in_round', 'pin_K_others_kept', 'pin_K_request_log',
                    'ctl_K_keep_3', 'ctl_K_left', 'pin_S_stuck', 'pin_S_children_first', 'pin_S_said',
                    'pin_S_rounds_held', 'pin_S_others_go_on', 'pin_S_released', 'pin_S_request_log', 'pin_X-retire_said',
                    'pin_X-retire_request_log', 'pin_X-retire_nothing_destroyed', 'pin_X-retain_said',
                    'pin_X-destroy_first_member', 'pin_B_kept_60', 'pin_B_retired', 'pin_B_steps', 'obs_B_rounds',
                    'pin_A-old_left', 'pin_A-old_retired', 'pin_A-nothing_left', 'pin_A-nothing_dropped',
                    'pin_A-members_left', 'pin_A-members_retired', 'pin_A-members_kept_young',
                    'pin_A-members_looked_first', 'pin_Z_one_a_round', 'pin_Z_none_while_down', 'pin_Z_retired_after',
                    'obs_Z_down', 'pin_watcher_reads', 'premise_O_names', 'premise_O_moved', 'pin_O_refused_other',
                    'pin_O_stopped', 'pin_O_kept_while_stopped', 'pin_O_forget_held', 'premise_O_kept',
                    'pin_O_forget_refused', 'pin_O_forgotten', 'pin_O_ref_untouched', 'pin_O_run_after',
                    'ctl_O_unforgotten'):
            self.assertIn(key, v)
        for cid in rc.CASES:
            for p in ('record_reads', 'retired_gone', 'kept', 'holds', 'status'):
                self.assertEqual(v[f'pin_{cid}_{p}'], 'ok', (cid, p))
        self.assertEqual(v['ctl_K_keep_3'], 'CAUGHT')
        self.assertEqual(v['ctl_K_left'], 'CAUGHT')
        self.assertEqual(v['ctl_O_unforgotten'], 'CAUGHT')

    def test_agent_check_hands_it_on(self):
        m = model()
        with tempfile.TemporaryDirectory() as d:
            write(d, m)
            p = subprocess.run([sys.executable, '-I', os.path.join(HERE, 'agent_check.py'), 'aretain', d,
                                os.path.join(d, 'requests.tsv'), '-', '1024'], capture_output=True, text=True)
            self.assertEqual(p.returncode, 0, p.stdout[-2000:] + p.stderr[-2000:])
            with open(os.path.join(d, 'results.tsv')) as f:
                self.assertIn('pin_K_retired\tok', f.read())


def fails(test, change, key, want='FAILED', status=1, **kw):
    st, v, d = run(change, **kw)
    test.assertEqual(v.get(key), want, d.get(key))
    test.assertEqual(st, status, {k: x for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')})
    return v, d


def set_round(m, cid, lb, n, items):
    m[cid]['runs'][lb][n - 1] = items


class Common(unittest.TestCase):
    def test_a_retired_name_left_on_the_pool(self):
        def ch(m):
            m['K']['extra_snaps'].append((f'{POOL}/c1@k2', '77'))
        _, d = fails(self, ch, 'pin_K_retired_gone')
        self.assertIn('skzcut/c1@k2', d['pin_K_retired_gone'])

    def test_a_retired_name_with_a_ref(self):
        def ch(m):
            m['B']['files'] = {'row-b3.txt': f'ref\t{commit_of("b3")}\t1\nsnaprow\tnone\n'}
        fails(self, ch, 'pin_B_retired_gone')

    def test_a_retired_name_with_a_row(self):
        def ch(m):
            m['S']['files']['row-s2.txt'] = (f'ref\tnone\nsnaprow\tpublished\t3\t40\t{commit_of("s2")}\ts2\t10\t'
                                             f'{"0" * 64}\n')
        fails(self, ch, 'pin_S_retired_gone')

    def test_a_retired_name_in_the_record(self):
        def ch(m):
            m['X-retain']['files']['record-after.txt'] = (
                f'published y4 commit={commit_of("y4")} group=9 members=4 at_ms=3 retire=-\n'
                f'published y2 commit={commit_of("y2")} group=9 members=4 at_ms=3 retire=members\n')
        fails(self, ch, 'pin_X-retain_retired_gone')

    def test_a_kept_name_marked(self):
        # b12 as it should be, b13 marked: only the mark is wrong (#181's T2).
        def ch(m):
            m['B']['files']['record-after.txt'] = (
                'volume ab\nenrolled skzcut pool_guid=1 leaf_guid=2\n'
                f'published b12 commit={commit_of("b12")} group=9 members=4 at_ms=3 retire=-\n'
                f'published b13 commit={commit_of("b13")} group=9 members=4 at_ms=3 retire=ref\n')
        _, d = fails(self, ch, 'pin_B_kept')
        self.assertEqual(d['pin_B_kept'], '[server] b13 is kept and marked retire=ref')

    def test_a_kept_name_on_another_commit(self):
        def ch(m):
            m['A-old']['files']['row-a3.txt'] = f'ref\t{commit_of("zz")}\t1\nsnaprow\tnone\n'
        fails(self, ch, 'pin_A-old_kept')

    def test_a_kept_name_with_no_pool_snapshot(self):
        def ch(m):
            m['A-nothing']['files']['snaps-after.txt'] = snaps_text(['n2', 'n3'])
        fails(self, ch, 'pin_A-nothing_kept')

    def test_a_kept_name_not_in_the_record(self):
        def ch(m):
            m['A-members']['files']['record-after.txt'] = f'published m4 commit={commit_of("m4")} retire=-\n'
        fails(self, ch, 'pin_A-members_kept')

    def test_a_hold_left(self):
        def ch(m):
            m['K']['files']['holds.txt'] = f'{POOL}@k7\tskyzfs-publish\tThu Nov 27 10:00 2026\n'
        fails(self, ch, 'pin_K_holds')

    def test_a_hold_of_another_tag_is_not_the_agents(self):
        def ch(m):
            m['K']['files']['holds.txt'] = f'{POOL}@k7\tskz-rig\tThu Nov 27 10:00 2026\n'
        st, v, _ = run(ch)
        self.assertEqual((st, v['pin_K_holds']), (0, 'ok'))

    def test_the_record_unread(self):
        def ch(m):
            m['B']['files']['record-after.rc'] = '6\n'
        fails(self, ch, 'pin_B_record_reads')

    def test_the_status_counts_one_retire_less(self):
        def ch(m):
            m['K']['files']['status-after.txt'] = ('publish_retired 10\npublish_retire_gone 2\n'
                                                   'publish_retire_other 0\n')
        _, d = fails(self, ch, 'pin_K_status')
        self.assertIn('publish_retired counted 3 over the case, the request log has 4', d['pin_K_status'])

    def test_the_status_counts_a_gone(self):
        def ch(m):
            m['X-retire']['files']['status-after.txt'] = ('publish_retired 10\npublish_retire_gone 2\n'
                                                          'publish_retire_other 0\n')
        _, d = fails(self, ch, 'pin_X-retire_status')
        self.assertIn('publish_retire_gone counted 0', d['pin_X-retire_status'])

    def test_a_retire_on_another_commit(self):
        st, v, d = run(None, log_extra=[f'5000\t{PID}\tpublish\t-\tretire\t-\t-\tb13 refused other '
                                        f'commit={commit_of("q")} found={commit_of("b13")}'])
        self.assertEqual(v['pin_B_status'], 'FAILED')
        self.assertIn('names commit', d['pin_B_status'])
        self.assertEqual(st, 1)

    def test_a_status_from_before_the_counts(self):
        def ch(m):
            m['S']['files']['status-before.txt'] = 'version 19\n'
        fails(self, ch, 'premise_S_status', 'ERROR', 2)

    def test_the_daemon_served_again(self):
        def ch(m):
            m['S']['files']['recovered.txt'] = 'the daemon served again\n'
        fails(self, ch, 'premise_S_status', 'ERROR', 2)

    def test_a_retired_name_left_under_a_rig_snapshots_name_with_another_guid(self):
        def ch(m):
            m['K']['extra_snaps'] = [(f'{POOL}/late@k1', '502'), (f'{POOL}/c2@k1', '301')]
        _, d = fails(self, ch, 'pin_K_retired_gone')
        self.assertIn('skzcut/late@k1', d['pin_K_retired_gone'])

    def test_a_kept_name_on_another_commit_in_the_record(self):
        def ch(m):
            m['K']['files']['record-after.txt'] = (
                f'published k6 commit={commit_of("k6")} group=9 members=4 at_ms=3 retire=-\n'
                f'published k7 commit={commit_of("zz")} group=9 members=4 at_ms=3 retire=-\n')
        _, d = fails(self, ch, 'pin_K_kept')
        self.assertIn('the record has k7 on commit', d['pin_K_kept'])

    def test_the_control_missed(self):
        j = rc.Judge('x', out=io.StringIO())
        j.control('ctl_x', [], 'what')
        self.assertEqual((j.lines, j.status()), (['ctl_x\tMISSED\t[check] what: the judge found nothing'], 1))
        j = rc.Judge('x', out=io.StringIO())
        j.control('ctl_x', ['a'], 'what')
        self.assertEqual((j.lines, j.status()), (['ctl_x\tCAUGHT\t[check] what: a'], 0))

    def test_rounds_counted_on_across_runs(self):
        with tempfile.TemporaryDirectory() as d:
            write(d, model())
            k = rc.read_case(rc.Case(d, 'X-retire'), [])
        self.assertEqual([(ln['run'], ln['kind'], ln['round']) for ln in k['lines'] if ln['kind'] != 'round'],
                         [('publish', 'snap', 1), ('publish', 'snap', 2), ('run2', 'retired', 3),
                          ('run2', 'snap', 3), ('run2', 'snap', 3), ('run2', 'retired', 4), ('run2', 'retired', 4),
                          ('run2', 'snap', 4)])


class Keep(unittest.TestCase):
    def test_retired_a_round_early(self):
        def ch(m):
            set_round(m, 'K', 'publish', 2, [('snap', 'k2'), ('retired', 'k1')])
            set_round(m, 'K', 'publish', 3, [('snap', 'k3')])
        fails(self, ch, 'pin_K_keep')

    def test_retired_a_round_late(self):
        def ch(m):
            set_round(m, 'K', 'publish', 4, [('snap', 'k4')])
            set_round(m, 'K', 'publish', 5, [('retired', 'k1'), ('retired', 'k2'), ('snap', 'k5')])
        _, d = fails(self, ch, 'pin_K_retired_in_round')
        self.assertIn('k1 said retired in round 5, not in round 4', d['pin_K_retired_in_round'])

    def test_late_where_a_report_names_it(self):
        def ch(m):
            set_round(m, 'K', 'publish', 4, [('snap', 'k4')])
            set_round(m, 'K', 'publish', 5, [('retired', 'k1'), ('retired', 'k2'), ('snap', 'k5')])
            m['K']['err'] = {'publish': 'skyzfs-agent: report k1 not-retired: tried again at the next round: '
                                        'retire not answered: timed out\n'}
        st, v, _ = run(ch)
        self.assertEqual((v['pin_K_retired_in_round'], st), ('ok', 0))

    def test_retired_out_of_order(self):
        def ch(m):
            set_round(m, 'K', 'publish', 4, [('snap', 'k4')])
            set_round(m, 'K', 'publish', 5, [('snap', 'k5'), ('retired', 'k3'), ('retired', 'k2')])
        fails(self, ch, 'pin_K_retired')

    def test_one_not_retired(self):
        def ch(m):
            set_round(m, 'K', 'publish', 7, [('snap', 'k7')])
            m['K']['retired'] = m['K']['retired'][:4]
            m['K']['retires'] = m['K']['retires'][:4]
            m['K']['files']['row-k5.txt'] = f'ref\t{commit_of("k5")}\t1\nsnaprow\tnone\n'
        fails(self, ch, 'pin_K_retired')

    def test_the_record_keeps_three(self):
        def ch(m):
            m['K']['files']['record-after.txt'] = ''.join(
                f'published {t} commit={commit_of(t)} retire=-\n' for t in ('k6', 'k7'))
            m['K']['files']['record-after.txt'] += 'abandoned k0 why=person at_ms=1 left=nothing\n'
        fails(self, ch, 'pin_K_retired')

    def test_the_remade_snapshot_destroyed(self):
        def ch(m):
            m['K']['extra_snaps'] = [(f'{POOL}/late@k1', '501')]
        _, d = fails(self, ch, 'pin_K_others_kept')
        self.assertIn('skzcut/c2@k1', d['pin_K_others_kept'])

    def test_the_late_snapshot_destroyed(self):
        def ch(m):
            m['K']['extra_snaps'] = [(f'{POOL}/c2@k1', '301')]
        fails(self, ch, 'pin_K_others_kept')

    def test_the_others_made_late(self):
        def ch(m):
            m['K']['files']['others.rounds'] = '2\n'
        fails(self, ch, 'premise_K_others', 'ERROR', 2)

    def test_the_remade_snapshot_has_its_old_guid(self):
        def ch(m):
            m['K']['files']['others.tsv'] = f'late\t{POOL}/late@k1\t-\t501\nremade\t{POOL}/c2@k1\t301\t301\n'
        fails(self, ch, 'premise_K_others', 'ERROR', 2)

    def test_a_guid_not_read(self):
        for text in (f'late\t{POOL}/late@k1\t-\t501\nremade\t{POOL}/c2@k1\t\t301\n',
                     f'late\t{POOL}/late@k1\t-\t501\nremade\t{POOL}/c2@k1\t300\t-\n',
                     f'late\t{POOL}/late@k1\t-\t\nremade\t{POOL}/c2@k1\t300\t301\n'):
            with self.subTest(text=text):
                def ch(m):
                    m['K']['files']['others.tsv'] = text
                _, d = fails(self, ch, 'premise_K_others', 'ERROR', 2)
                self.assertIn('a GUID that is not a number', d['premise_K_others'])

    def test_too_few_names(self):
        def ch(m):
            m['K']['runs']['publish'] = [[('snap', 'k1')], [('snap', 'k2')], [('snap', 'k3'), ('retired', 'k1')]]
        fails(self, ch, 'premise_K_names', 'ERROR', 2)

    def test_a_retire_line_twice(self):
        def ch(m):
            m['K']['retires'] = [('k1', 'retired')] + m['K']['retires']
            m['K']['files']['status-after.txt'] = ('publish_retired 13\npublish_retire_gone 2\n'
                                                   'publish_retire_other 0\n')
        fails(self, ch, 'pin_K_request_log')

    def test_a_retire_of_a_kept_name(self):
        def ch(m):
            m['K']['retires'].append(('k7', 'gone'))
        fails(self, ch, 'pin_K_request_log')

    def test_a_retire_line_on_another_commit(self):
        def ch(m):
            m['K']['retires'][2] = ('k3', 'retired', commit_of('zz'))
        _, d = fails(self, ch, 'pin_K_request_log')
        self.assertIn('the retire of k3 (retired) names commit', d['pin_K_request_log'])

    def test_retire_lines_out_of_order(self):
        def ch(m):
            r = m['K']['retires']
            r[0], r[1] = r[1], r[0]
        fails(self, ch, 'pin_K_request_log')

    def test_retired_in_the_round_that_published_the_keepth_after_it(self):
        def ch(m):
            set_round(m, 'K', 'publish', 3, [('retired', 'k1'), ('snap', 'k3')])
            set_round(m, 'K', 'publish', 4, [('snap', 'k4')])
        _, d = fails(self, ch, 'pin_K_keep')
        self.assertIn('k1 said retired in round 3, not after k3 was published (round 3)', d['pin_K_keep'])

    def test_the_newest_two_alone_kept_after_the_last_round(self):
        def ch(m):
            set_round(m, 'K', 'publish', 7, [('retired', 'k4'), ('retired', 'k5'), ('snap', 'k7')])
            m['K']['kept'], m['K']['retired'] = ['k6', 'k7'], ['k1', 'k2', 'k3', 'k4', 'k5']
            m['K']['retires'].append(('k5', 'retired'))
        v, d = fails(self, ch, 'pin_K_retired')
        self.assertEqual(v['pin_K_keep'], 'FAILED')

    def test_due_retired(self):
        lines = rc.read_out(out_text([[('snap', 'a')], [('snap', 'b')], [('snap', 'c'), ('snap', 'd')], [('snap', 'e')],
                                      [CUT]]))
        self.assertEqual((rc.due_retired(lines, 1), rc.due_retired(lines, 3), rc.due_retired(lines, 9)),
                         (['a', 'b', 'c'], ['a'], []))
        self.assertEqual(rc.due_retired([], 1), [])

    def test_judge_keep(self):
        lines = rc.read_out(out_text(model()['K']['runs']['publish']))
        self.assertEqual(rc.judge_keep(lines, 2), [])
        self.assertEqual(len(rc.judge_keep(lines, 3)), 4)
        self.assertEqual(len(rc.judge_keep(lines, 1)), 0)


class Stuck(unittest.TestCase):
    def test_not_stuck(self):
        def ch(m):
            m['S']['files']['stuck-dump.txt'] = f'published s1 commit={commit_of("s1")} retire=members\n'
        fails(self, ch, 'pin_S_stuck')

    def test_neither_stuck_nor_published(self):
        def ch(m):
            m['S']['files']['stuck-dump.txt'] = 'volume ab\n'
        fails(self, ch, 'pin_S_stuck')

    def test_the_ref_kept_while_stuck(self):
        def ch(m):
            m['S']['files']['stuck-row.txt'] = f'ref\t{commit_of("s1")}\t1\nsnaprow\tnone\n'
        fails(self, ch, 'pin_S_stuck')

    def test_the_grandchild_left(self):
        def ch(m):
            m['S']['files']['stuck-snaps.txt'] += f'{POOL}/c1/g@s1\t13\n'
        fails(self, ch, 'pin_S_children_first')

    def test_the_root_destroyed_first(self):
        def ch(m):
            m['S']['files']['stuck-snaps.txt'] = f'{POOL}/c1@s1\t12\n'
        fails(self, ch, 'pin_S_children_first')

    def test_said_twice(self):
        def ch(m):
            m['S']['err']['publish'] = STUCK_SAID + '\n' + STUCK_SAID + '\n'
        fails(self, ch, 'pin_S_said')

    def test_said_again_for_another_reason(self):
        def ch(m):
            m['S']['err']['publish'] = STUCK_SAID + '\n' + STUCK_SAID.replace('busy', 'gone') + '\n'
        st, v, _ = run(ch)
        self.assertEqual((v['pin_S_said'], st), ('ok', 0))

    def test_not_said(self):
        def ch(m):
            m['S']['err']['publish'] = ''
        fails(self, ch, 'pin_S_said')

    def test_said_of_the_root(self):
        def ch(m):
            m['S']['err']['publish'] = STUCK_SAID.replace('zfs destroy skzcut/c1@s1', 'zfs destroy skzcut@s1') + '\n'
        fails(self, ch, 'pin_S_said')

    def test_the_others_wait(self):
        def ch(m):
            set_round(m, 'S', 'publish', 4, [('snap', 's4')])
            set_round(m, 'S', 'publish', 5, [('retired', 's1'), ('retired', 's2'), ('retired', 's3'), ('snap', 's5')])
        fails(self, ch, 'pin_S_others_go_on')

    def window(self, at, rounds=None):
        # s1 said retired once, in round AT; all else as the model, so
        # that only the window can fail pin_S_released (#181's T1).
        def ch(m):
            runs = m['S']['runs']['publish']
            for items in runs:
                items[:] = [x for x in items if x != ('retired', 's1')]
            for n in range(len(runs) + 1, (rounds or len(runs)) + 1):
                runs.append([('retired', f's{n - 2}'), ('snap', f's{n}')])
                m['S']['retired'].append(f's{n - 2}')
                m['S']['retires'].append((f's{n - 2}', 'retired'))
                m['S']['kept'] = [f's{n - 1}', f's{n}']
            runs[at - 1].insert(0, ('retired', 's1'))
        st, v, d = run(ch)
        return st, v['pin_S_released'], d['pin_S_released'], v

    def test_retired_in_the_window(self):
        for at in (5, 6):
            st, verdict, detail, _ = self.window(at, rounds=6)
            self.assertEqual((st, verdict), (0, 'ok'), (at, detail))

    def test_retired_while_held(self):
        st, verdict, detail, v = self.window(4)
        self.assertEqual((verdict, st), ('FAILED', 1), detail)
        self.assertIn('said retired in rounds 4; the hold was let go after round 4', detail)
        self.assertEqual([k for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')], ['pin_S_released'])

    def test_retired_three_rounds_after(self):
        st, verdict, detail, v = self.window(7, rounds=7)
        self.assertEqual((verdict, st), ('FAILED', 1), detail)
        self.assertIn('said retired in rounds 7; the hold was let go after round 4', detail)
        self.assertEqual([k for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')], ['pin_S_released'])

    def test_retired_twice(self):
        def ch(m):
            set_round(m, 'S', 'publish', 6, [('retired', 's4'), ('retired', 's1'), ('snap', 's6')])
        fails(self, ch, 'pin_S_released')

    def test_asked_again_while_stuck(self):
        def ch(m):
            m['S']['retires'].insert(1, ('s1', 'gone'))
        fails(self, ch, 'pin_S_request_log')

    def test_held_late(self):
        def ch(m):
            m['S']['files']['held.rounds'] = '2\n'
        fails(self, ch, 'premise_S_held', 'ERROR', 2)

    def test_released_early(self):
        def ch(m):
            m['S']['files']['released.rounds'] = '2\n'
        fails(self, ch, 'premise_S_held', 'ERROR', 2)

    def test_released_not_read(self):
        # #185's nit: no pin_S_rounds_held line ("rounds 2 to 0") then.
        def ch(m):
            m['S']['files']['released.rounds'] = '\n'
        st, v, d = run(ch)
        self.assertEqual((st, v['premise_S_held'], v.get('pin_S_rounds_held')), (2, 'ERROR', None))

    def test_rounds_failed_while_held(self):
        # #183's F1a: a stuck name that holds up the rounds (a destroy
        # refused taken as an error: the round fails and does not
        # settle) moves s2's due round past the release. That is the
        # agent's doing: a verdict, not the rig's error.
        def ch(m):
            m['S']['runs']['publish'] = [[('snap', 's1')], [('snap', 's2')], [('failed',)], [('failed',)],
                                         [('retired', 's1'), ('snap', 's3')], [('snap', 's4')],
                                         [('retired', 's2'), ('retired', 's3'), ('snap', 's5')]]
        v, d = fails(self, ch, 'pin_S_rounds_held')
        self.assertIn('round 3, 4 failed while s1 was held', d['pin_S_rounds_held'])
        self.assertEqual(v['premise_S_held'], 'ok', d['premise_S_held'])
        self.assertEqual(v['pin_S_others_go_on'], 'FAILED', d['pin_S_others_go_on'])

    def test_one_round_failed_while_held(self):
        def ch(m):
            m['S']['runs']['publish'][1] = [('snap', 's2'), ('failed',)]
        v, d = fails(self, ch, 'pin_S_rounds_held')
        self.assertIn('round 2 failed while s1 was held', d['pin_S_rounds_held'])

    def test_a_round_failed_outside_the_hold(self):
        for n in (1, 5):
            with self.subTest(round=n):
                def ch(m):
                    m['S']['runs']['publish'][n - 1] = m['S']['runs']['publish'][n - 1] + [('failed',)]
                st, v, d = run(ch)
                self.assertEqual(v['pin_S_rounds_held'], 'ok', d['pin_S_rounds_held'])
                self.assertEqual(st, 0, {k: x for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')})

    def test_a_settle_a_round_late(self):
        # #181's F1: s3's publish settled in round 4, so s2 was due in
        # round 5, after the hold was let go after round 4: the rig's
        # error, not a verdict on the agent.
        def ch(m):
            set_round(m, 'S', 'publish', 3, [])
            set_round(m, 'S', 'publish', 4, [('snap', 's3'), ('snap', 's4')])
        _, d = fails(self, ch, 'premise_S_held', 'ERROR', 2)
        self.assertIn('s2 was due in round 5 (s3 published in round 4), after the hold was let go after round 4',
                      d['premise_S_held'])

        def ch1(m):
            set_round(m, 'S', 'publish', 2, [])
            set_round(m, 'S', 'publish', 3, [('snap', 's2'), ('snap', 's3')])
            m['S']['files']['released.rounds'] = '4\n'
        st, v, d = run(ch1)
        self.assertEqual(v['premise_S_held'], 'ok', d['premise_S_held'])

        def ch2(m):
            ch1(m)
            m['S']['files']['held.rounds'] = '1\n'
            set_round(m, 'S', 'publish', 3, [])
            set_round(m, 'S', 'publish', 4, [('snap', 's2'), ('snap', 's3')])
            set_round(m, 'S', 'publish', 5, [('retired', 's1'), ('retired', 's3'), ('snap', 's5')])
            m['S']['files']['released.rounds'] = '4\n'
        _, d = fails(self, ch2, 'premise_S_held', 'ERROR', 2)
        self.assertIn('s1 was due in round 5 (s2 published in round 4)', d['premise_S_held'])

    def test_two_names_published(self):
        def ch(m):
            m['S']['runs']['publish'] = [[('snap', 's1')], [('snap', 's2')], [], [], [], []]
        _, d = fails(self, ch, 'premise_S_held', 'ERROR', 2)
        self.assertIn('2 names published, not 3 or more', d['premise_S_held'])


class Clauses(unittest.TestCase):
    """Clauses that no other test isolates (#181's T3 and T4)."""
    def test_b_retired_twice(self):
        def ch(m):
            m['B']['runs']['run2'][2] = [('retired', 'b11'), ('retired', 'b11'), ('snap', 'b13')]
        fails(self, ch, 'pin_B_retired')

    def test_b_out_of_order(self):
        def ch(m):
            r = m['B']['runs']['run2'][0]
            r[0], r[1] = r[1], r[0]
        _, d = fails(self, ch, 'pin_B_retired')
        self.assertIn('retired b2 b1 b3', d['pin_B_retired'])

    def test_k_record_keeps_a_retired_name(self):
        def ch(m):
            m['K']['files']['record-after.txt'] = 'volume ab\n' + ''.join(
                f'published {t} commit={commit_of(t)} group=9 members=4 at_ms=3 retire=-\n' for t in ('k5', 'k6'))
        _, d = fails(self, ch, 'pin_K_retired')
        self.assertIn('the record keeps published k5 k6', d['pin_K_retired'])

    def test_k_record_has_a_name_stuck_or_given_up(self):
        for extra in ('stuck k9 members=4 at_ms=2\n', 'abandoned k9 why=person at_ms=1 left=nothing\n'):
            def ch(m, extra=extra):
                m['K']['files']['record-after.txt'] = 'volume ab\n' + ''.join(
                    f'published {t} commit={commit_of(t)} group=9 members=4 at_ms=3 retire=-\n'
                    for t in m['K']['kept']) + extra
            _, d = fails(self, ch, 'pin_K_retired')
            self.assertIn('k9', d['pin_K_retired'])

    def test_judge_keep_the_newest_said_retired(self):
        lines = rc.read_out(out_text([[('snap', 'a')], [('snap', 'b')], [('retired', 'b'), ('snap', 'c')]]))
        self.assertEqual(rc.judge_keep(lines, 2), ['b said retired with fewer than 2 names published after it'])

    def test_ctl_k_keep_3_missed(self):
        ks = [f'k{i}' for i in range(1, 8)]

        def ch(m):
            m['K']['runs']['publish'] = ([[('snap', t)] for t in ks[:4]]
                                         + [[('retired', ks[i - 4]), ('snap', ks[i])] for i in range(4, 7)])
        st, v, d = run(ch)
        self.assertEqual(v['ctl_K_keep_3'], 'MISSED', d['ctl_K_keep_3'])
        self.assertEqual(st, 1)

    def test_a_old_retired_twice(self):
        def ch(m):
            set_round(m, 'A-old', 'publish', 4, [('retired', 'a1'), ('snap', 'a4')])
        fails(self, ch, 'pin_A-old_retired')

    def test_a_members_retired_twice(self):
        def ch(m):
            set_round(m, 'A-members', 'run', 3, [('retired', 'm1'), ('snap', 'm4')])
        fails(self, ch, 'pin_A-members_retired')

    def test_a_nothing_left_on_the_pool(self):
        def ch(m):
            m['A-nothing']['extra_snaps'] = [(f'{POOL}@n1', '99')]
        _, d = fails(self, ch, 'pin_A-nothing_dropped')
        self.assertIn('skzcut@n1 is on the pool', d['pin_A-nothing_dropped'])

    def test_s_stuck_and_published(self):
        def ch(m):
            m['S']['files']['stuck-dump.txt'] += f'published s1 commit={commit_of("s1")} group=9 members=4 at_ms=3 retire=-\n'
        fails(self, ch, 'pin_S_stuck')

    def test_a_rig_error_in_the_course(self):
        with tempfile.TemporaryDirectory() as d:
            write(d, model())
            with open(os.path.join(d, 'rig-error.tsv'), 'w') as f:
                f.write('B\tzfs list failed\n')
            with contextlib.redirect_stdout(io.StringIO()):
                st = rc.main(['aretain', d, os.path.join(d, 'requests.tsv')])
            with open(os.path.join(d, 'results.tsv')) as f:
                text = f.read()
        self.assertEqual(st, 2)
        self.assertIn('rig_error_in_the_course\tERROR\t[rig] in case B: zfs list failed', text)

    def test_an_unexpected_error(self):
        with tempfile.TemporaryDirectory() as d:
            write(d, model())
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                st = rc.main(['aretain', d, os.path.join(d, 'no-such-log.tsv')])
            with open(os.path.join(d, 'results.tsv')) as f:
                text = f.read()
        self.assertEqual(st, 2)
        self.assertIn('rig_error\tERROR\t[rig] FileNotFoundError', text)


class Young(unittest.TestCase):
    """#181's G1 and G2: --abandoned-keep-s, and the look before a
    person's give-up is destroyed."""
    def test_destroyed_at_once(self):
        def ch(m):
            set_round(m, 'A-members', 'young', 1, [('retired', 'm1'), ('snap', 'my1')])
        _, d = fails(self, ch, 'pin_A-members_kept_young')
        self.assertIn('it said: retired m1', d['pin_A-members_kept_young'])

    def test_forgotten_at_once(self):
        def ch(m):
            set_round(m, 'A-members', 'young', 2, [('forgotten', 'm1', 'why'), ('snap', 'my2')])
        fails(self, ch, 'pin_A-members_kept_young')

    def test_left_the_record(self):
        def ch(m):
            m['A-members']['files']['young-dump.txt'] = 'volume ab\n'
        fails(self, ch, 'pin_A-members_kept_young')

    def test_a_member_destroyed(self):
        def ch(m):
            m['A-members']['files']['young-snaps.txt'] = snaps_text(['m1', 'my1', 'my2'], less=(f'{POOL}/c1/g@m1',))
        _, d = fails(self, ch, 'pin_A-members_kept_young')
        self.assertIn('3 snapshots @m1 on the pool, not the 4', d['pin_A-members_kept_young'])

    def test_one_round(self):
        def ch(m):
            m['A-members']['runs']['young'] = [[('snap', 'my1')]]
            m['A-members']['kept'].remove('my2')
            m['A-members']['files']['young-snaps.txt'] = snaps_text(['m1', 'my1'])
        fails(self, ch, 'pin_A-members_kept_young')

    def test_no_young_run(self):
        def ch(m):
            del m['A-members']['runs']['young']
            for t in ('my1', 'my2'):
                m['A-members']['kept'].remove(t)
        fails(self, ch, 'premise_A-members_young', 'ERROR', 2)

    def trace(self, points):
        def ch(m):
            m['A-members']['files']['trace.tsv'] = trace_text(points)
        return ch

    def test_destroyed_before_the_look(self):
        pts = ([('destroy-member', 'before', 'm1'), ('destroy-member', 'after', 'm1')]
               + [('look-given-up', s, 'm1') for s in ('before', 'after')])
        _, d = fails(self, self.trace(pts), 'pin_A-members_looked_first')
        self.assertIn('before its look-given-up was answered', d['pin_A-members_looked_first'])

    def test_destroyed_while_the_look_is_asked(self):
        pts = [('look-given-up', 'before', 'm1'), ('destroy-member', 'before', 'm1'),
               ('look-given-up', 'after', 'm1')]
        fails(self, self.trace(pts), 'pin_A-members_looked_first')

    def test_not_looked_up(self):
        pts = [('destroy-member', s, 'm1') for s in ('before', 'after')]
        _, d = fails(self, self.trace(pts), 'pin_A-members_looked_first')
        self.assertIn('no look-given-up', d['pin_A-members_looked_first'])

    def test_a_look_of_another_name(self):
        pts = [('look-given-up', 'after', 'm2'), ('destroy-member', 'before', 'm1')]
        fails(self, self.trace(pts), 'pin_A-members_looked_first')

    def test_no_destroy_traced(self):
        pts = [('look-given-up', s, 'm1') for s in ('before', 'after')]
        _, d = fails(self, self.trace(pts), 'pin_A-members_looked_first')
        self.assertIn('no destroy-member', d['pin_A-members_looked_first'])

    def test_a_trace_line_of_another_form(self):
        def ch(m):
            m['A-members']['files']['trace.tsv'] = 'x\tlook-given-up\tafter\tm1\n'
        st, v, _ = run(ch)
        self.assertEqual(st, 2)

    def test_a_trace_line_of_another_side(self):
        # #183's N3: a line that is well formed but for its side.
        def ch(m):
            m['A-members']['files']['trace.tsv'] += '9000\tlook-given-up\tduring\tm1\n'
        st, v, _ = run(ch)
        self.assertEqual(st, 2)
        with self.assertRaisesRegex(rc.RigError, 'not ns, effect, side, name'):
            rc.read_trace('9000\tlook-given-up\tduring\tm1\n')

    def test_the_young_dump_failed(self):
        # #183's N5: a dump that failed says so, not "no longer given up".
        def ch(m):
            m['A-members']['files']['young-dump.rc'] = '6\n'
            m['A-members']['files']['young-dump.txt'] = ''
        _, d = fails(self, ch, 'pin_A-members_kept_young')
        self.assertIn('skyzfs-agent record ended 6 after that run', d['pin_A-members_kept_young'])
        self.assertNotIn('no longer has', d['pin_A-members_kept_young'])

    def test_the_young_dump_failed_unread(self):
        # #185's nit: the status is read first, so a failed dump with a
        # line the rig cannot read is still the verdict.
        def ch(m):
            m['A-members']['files']['young-dump.rc'] = '6\n'
            m['A-members']['files']['young-dump.txt'] = 'abandoned m1 half\n'
        _, d = fails(self, ch, 'pin_A-members_kept_young')
        self.assertIn('skyzfs-agent record ended 6 after that run', d['pin_A-members_kept_young'])


class StoreDown(unittest.TestCase):
    @staticmethod
    def down(rounds, before=()):
        """ROUNDS: what each of run2's four rounds asked while the store
        was down; BEFORE: what was asked before its first round began."""
        def ch(m):
            m['Z']['retires'] = ([(MARK, 'freeze-Z')] + list(before)
                                 + [r for i, asked in enumerate(rounds, 1) for r in [(BEGAN, f'z{i}')] + asked]
                                 + [(MARK, 'thaw-Z')] + [(t, 'retired') for t in ('w1', 'w2', 'w3', 'w4')])
        return ch

    W1 = [('w1', 'refused store')]

    def test_every_marked_name_asked_each_round(self):
        # The agent before #182: each refused retire cost one step, and
        # the round went on to the next name.
        _, d = fails(self, self.down([[(t, 'refused store') for t in ('w1', 'w2', 'w3')]] * 3 + [[]]),
                     'pin_Z_one_a_round')
        self.assertIn('round 1 of run2 asked 3 retires while the store was down', d['pin_Z_one_a_round'])

    def test_one_round_asks_two(self):
        fails(self, self.down([self.W1 + [('w2', 'refused store')]] + [self.W1] * 3), 'pin_Z_one_a_round')

    def test_two_in_one_round_and_none_in_the_next(self):
        # TG1's slack in #188's review: the totals (3 over 3 ok rounds)
        # hid a round that asked two beside one that asked none.
        _, d = fails(self, self.down([self.W1 * 2, [], self.W1, []]), 'pin_Z_one_a_round')
        self.assertIn('round 1 of run2 asked 2 retires', d['pin_Z_one_a_round'])
        self.assertIn('round 2 of run2 asked 0 retires', d['pin_Z_one_a_round'])

    def test_refused_stopped(self):
        st, v, d = run(self.down([[('w1', 'refused stopped')]] * 3 + [[]]))
        self.assertEqual((st, v['pin_Z_one_a_round']), (0, 'ok'), d['pin_Z_one_a_round'])
        self.assertIn('refused stopped 3', d['obs_Z_down'])
        self.assertIn('by round 1 1 1 0', d['pin_Z_one_a_round'])

    def test_rounds_that_ask_nothing(self):
        # TG1 of #185's review: a refusal kept past its round (the reset
        # of `refusing` removed) asks once over the whole outage.
        for rounds, empty in (([self.W1, [], [], []], 2), ([self.W1, self.W1, [], []], 3),
                              ([[], self.W1, self.W1, []], 1)):
            with self.subTest(rounds=rounds):
                _, d = fails(self, self.down(rounds), 'pin_Z_one_a_round')
                self.assertIn(f'round {empty} of run2 asked 0 retires while the store was down, over 1 ok rounds '
                              'before the SIGTERM', d['pin_Z_one_a_round'])

    def test_rounds_after_the_term_need_nothing(self):
        # Round 3's line came after the SIGTERM too: two ok rounds before it.
        def ch(m):
            self.down([self.W1, self.W1, [], []])(m)
            m['Z']['files']['run2.term-at'] = '124.9\n'
        st, v, d = run(ch)
        self.assertEqual((st, v['pin_Z_one_a_round']), (0, 'ok'), d['pin_Z_one_a_round'])

    def test_the_round_at_the_term_may_ask_one(self):
        # G4 of #188's review: the round whose line came after the
        # SIGTERM asks one at most, as every round.
        st, v, d = run(self.down([self.W1] * 4))
        self.assertEqual((st, v['pin_Z_one_a_round']), (0, 'ok'), d['pin_Z_one_a_round'])
        _, d = fails(self, self.down([self.W1] * 3 + [self.W1 * 2]), 'pin_Z_one_a_round')
        self.assertIn('round 4 of run2 asked 2 retires', d['pin_Z_one_a_round'])

    def test_a_failed_round_needs_nothing(self):
        def ch(m):
            self.down([self.W1, [], self.W1, []])(m)
            m['Z']['runs']['run2'][1].append(('failed',))
        st, v, d = run(ch)
        self.assertEqual((st, v['pin_Z_one_a_round']), (0, 'ok'), d['pin_Z_one_a_round'])

    def test_a_round_began_at_the_first_point_of_its_name(self):
        # A publish under way has points in the rounds after the one that
        # began it (look, ask): its round began at the first of them.
        st, v, d = run(self.down([self.W1, self.W1 + [(BEGAN, 'z1')], self.W1 + [(BEGAN, 'z1'), (BEGAN, 'z2')], []]))
        self.assertEqual((st, v['pin_Z_one_a_round']), (0, 'ok'), d['pin_Z_one_a_round'])
        self.assertIn('by round 1 1 1 0', d['pin_Z_one_a_round'])

    def test_a_retire_before_the_first_round_began(self):
        _, d = fails(self, self.down([[], self.W1, self.W1, []], before=self.W1), 'pin_Z_one_a_round')
        self.assertIn('before the first round of run2 began', d['pin_Z_one_a_round'])

    def test_rounds_that_began_none_share_a_bound(self):
        # Rounds 2 and 3 began no publish: their retires count with
        # round 1's, two at most and two at least (ok, before the TERM).
        def ch(m, rounds):
            self.down(rounds)(m)
            m['Z']['retires'] = [r for r in m['Z']['retires'] if r not in ((BEGAN, 'z2'), (BEGAN, 'z3'))]
            for n in (1, 2):
                m['Z']['runs']['run2'][n] = []
        st, v, d = run(lambda m: ch(m, [self.W1 * 3, [], [], []]))
        self.assertEqual((st, v['pin_Z_one_a_round']), (0, 'ok'), d['pin_Z_one_a_round'])
        self.assertIn('by round 3 0', d['pin_Z_one_a_round'])
        _, d = fails(self, lambda m: ch(m, [self.W1 * 4, [], [], []]), 'pin_Z_one_a_round')
        self.assertIn('rounds 1 to 3 of run2 asked 4 retires', d['pin_Z_one_a_round'])
        _, d = fails(self, lambda m: ch(m, [self.W1 * 2, [], [], []]), 'pin_Z_one_a_round')
        self.assertIn('rounds 1 to 3 of run2 asked 2 retires while the store was down, over 3 ok rounds',
                      d['pin_Z_one_a_round'])

    def test_no_answer_ends_a_round_too(self):
        st, v, d = run(self.down([self.W1, [('w1', 'refused no-answer')], self.W1, []]))
        self.assertEqual((st, v['premise_Z_down'], v['pin_Z_one_a_round']), (0, 'ok', 'ok'), d['premise_Z_down'])

    def test_an_answer_that_ends_nothing(self):
        # TG2: after `refused ended` a correct agent asks the next name.
        _, d = fails(self, self.down([self.W1, [('w1', 'refused ended'), ('w2', 'refused ended')], [], []]),
                     'premise_Z_down', 'ERROR', 2)
        self.assertIn("answered refused ended, which do not end a round's retires", d['premise_Z_down'])

    def test_trace_not_read(self):
        for text in (None, 'x\n', '1\tintent\tbefore\tz1\n'):
            with self.subTest(text=text):
                def ch(m):
                    m['Z']['files']['run2.trace.tsv'] = text
                st, v, d = run(ch)
                self.assertEqual(st, 2)

    def test_rounds_or_term_not_read(self):
        for name, text in (('run2.rounds.tsv', '1\t100.5\n3\t110.7\n'), ('run2.term-at', 'x\n'),
                           ('run2.rounds.tsv', None), ('run2.term-at', None)):
            with self.subTest(name=name, text=text):
                def ch(m):
                    m['Z']['files'][name] = text
                st, v, d = run(ch)
                self.assertEqual(st, 2)

    def test_lines_after_the_thaw_are_not_counted(self):
        def ch(m):
            m['Z']['retires'][9:9] = [('w1', 'refused store')] * 3
        st, v, d = run(ch)
        self.assertEqual((st, v['pin_Z_one_a_round']), (0, 'ok'), d['pin_Z_one_a_round'])

    def test_no_refusal_while_down(self):
        for rounds in ([[]] * 4, [[('w1', 'refused asked')]] * 3 + [[]]):
            with self.subTest(rounds=rounds):
                _, d = fails(self, self.down(rounds), 'premise_Z_down', 'ERROR', 2)
                self.assertIn('no retire while the store was down was refused stopped or store', d['premise_Z_down'])

    def test_no_marks(self):
        for drop in ('freeze-Z', 'thaw-Z'):
            with self.subTest(drop=drop):
                def ch(m):
                    m['Z']['retires'] = [r for r in m['Z']['retires'] if r != (MARK, drop)]
                fails(self, ch, 'premise_Z_down', 'ERROR', 2)

    def test_marks_the_wrong_way(self):
        def ch(m):
            r = m['Z']['retires']
            r[0], r[8] = (MARK, 'thaw-Z'), (MARK, 'freeze-Z')
        fails(self, ch, 'premise_Z_down', 'ERROR', 2)

    def test_too_few_names_or_rounds(self):
        def ch(m):
            m['Z']['runs']['publish'] = m['Z']['runs']['publish'][:3]
        fails(self, ch, 'premise_Z_down', 'ERROR', 2)

        def ch1(m):
            m['Z']['runs']['run2'] = [[('begun', 'z1')]]
            m['Z']['retires'][1:8] = [(BEGAN, 'z1'), ('w1', 'refused store')]
        fails(self, ch1, 'premise_Z_down', 'ERROR', 2)

    def test_a_retire_landed_while_down(self):
        def ch(m):
            m['Z']['retires'][4] = ('w1', 'gone')
        v, d = fails(self, ch, 'pin_Z_none_while_down')
        self.assertIn('w1 answered gone while the store was down', d['pin_Z_none_while_down'])

    def test_run2_said_retired(self):
        def ch(m):
            m['Z']['runs']['run2'][1] = [('begun', 'z2'), ('retired', 'w9')]
        v, d = fails(self, ch, 'pin_Z_none_while_down')
        self.assertIn('run2 said w9 retired', d['pin_Z_none_while_down'])

    def test_not_retired_after(self):
        def ch(m):
            m['Z']['runs']['run'][2] = [('snap', 'w6')]
        fails(self, ch, 'pin_Z_retired_after')


class Kill(unittest.TestCase):
    def test_not_killed(self):
        def ch(m):
            m['X-retire']['err']['publish'] = KILLED.format('retire', 'before', 1) + '\n'
        fails(self, ch, 'premise_X-retire_killed', 'ERROR', 2)

    def test_retain_said_once(self):
        def ch(m):
            set_round(m, 'X-retain', 'run2', 1, [('snap', 'y3'), ('retired', 'y2')])
        _, d = fails(self, ch, 'pin_X-retain_said')
        self.assertIn('1 times by the killed run and 0 by run2, not 1 and 1', d['pin_X-retain_said'])

    def test_retire_said_twice(self):
        def ch(m):
            m['X-retire']['runs']['publish'][1] = [('snap', 'x2'), ('retired', 'x1'), CUT]
        fails(self, ch, 'pin_X-retire_said')

    def test_retire_not_asked_again(self):
        def ch(m):
            m['X-retire']['retires'] = [('x1', 'retired'), ('x2', 'retired'), ('x3', 'retired')]
        fails(self, ch, 'pin_X-retire_request_log')

    def test_destroy_asked_again(self):
        def ch(m):
            m['X-destroy']['retires'].insert(1, ('z1', 'gone'))
        fails(self, ch, 'pin_X-destroy_request_log')

    def test_retire_destroyed_before_the_kill(self):
        def ch(m):
            m['X-retire']['files']['killed-snaps.txt'] = snaps_text(['x1'], less=(f'{POOL}/c2@x1',))
        fails(self, ch, 'pin_X-retire_nothing_destroyed')

    def test_destroy_destroyed_another(self):
        def ch(m):
            m['X-destroy']['files']['killed-snaps.txt'] = snaps_text(['z1'], less=(f'{POOL}@z1',))
        fails(self, ch, 'pin_X-destroy_first_member')

    def test_destroy_destroyed_none(self):
        def ch(m):
            m['X-destroy']['files']['killed-snaps.txt'] = snaps_text(['z1'])
        fails(self, ch, 'pin_X-destroy_first_member')

    def test_x1_left_after_run2(self):
        def ch(m):
            m['X-destroy']['extra_snaps'] = [(f'{POOL}@z1', '9')]
        fails(self, ch, 'pin_X-destroy_retired_gone')


class Backlog(unittest.TestCase):
    def test_nine_in_a_round(self):
        def ch(m):
            bs = [f'b{i}' for i in range(1, 14)]
            set_round(m, 'B', 'run2', 1, [('snap', 'b11')] + [('retired', t) for t in bs[:9]])
            set_round(m, 'B', 'run2', 2, [('snap', 'b12')] + [('retired', t) for t in bs[9:11]])
        _, d = fails(self, ch, 'pin_B_steps')
        self.assertIn('round 1 of run2 said 9 retired', d['pin_B_steps'])

    def test_nine_in_a_round_with_a_report(self):
        def ch(m):
            bs = [f'b{i}' for i in range(1, 14)]
            set_round(m, 'B', 'run2', 1, [('snap', 'b11')] + [('retired', t) for t in bs[:9]])
            set_round(m, 'B', 'run2', 2, [('snap', 'b12')] + [('retired', t) for t in bs[9:11]])
            m['B']['err'] = {'run2': 'skyzfs-agent: report b2 not-retired: tried again at the next round: x\n'}
        v, d = fails(self, ch, 'pin_B_steps')
        self.assertEqual(v['premise_B_backlog'], 'ERROR')

    def test_seven_in_round_one(self):
        def ch(m):
            bs = [f'b{i}' for i in range(1, 14)]
            set_round(m, 'B', 'run2', 1, [('snap', 'b11')] + [('retired', t) for t in bs[:7]])
            set_round(m, 'B', 'run2', 2, [('snap', 'b12')] + [('retired', t) for t in bs[7:11]])
        _, d = fails(self, ch, 'pin_B_steps')
        self.assertIn('round 1 of run2 said 7 retired, not 8', d['pin_B_steps'])

    def test_a_report_makes_round_one_unjudged(self):
        def ch(m):
            m['B']['err'] = {'run2': 'skyzfs-agent: report b2 not-retired: tried again at the next round: x\n'}
        fails(self, ch, 'premise_B_backlog', 'ERROR', 2)

    def test_retired_at_keep_60(self):
        def ch(m):
            set_round(m, 'B', 'publish', 10, [('snap', 'b10'), ('retired', 'b1')])
            set_round(m, 'B', 'run2', 1, [('snap', 'b11')] + [('retired', f'b{i}') for i in range(2, 10)])
            set_round(m, 'B', 'run2', 2, [('snap', 'b12'), ('retired', 'b10'), ('retired', 'b11')])
        fails(self, ch, 'pin_B_kept_60')

    def test_one_kept_too_many(self):
        def ch(m):
            set_round(m, 'B', 'run2', 3, [('snap', 'b13')])
            m['B']['kept'] = ['b12', 'b13']
            m['B']['retired'] = m['B']['retired'][:11]
            m['B']['retires'] = m['B']['retires'][:11]
        fails(self, ch, 'pin_B_retired')

    def test_too_few_names(self):
        def ch(m):
            m['B']['runs']['publish'] = m['B']['runs']['publish'][:9]
        fails(self, ch, 'premise_B_names', 'ERROR', 2)


class Abandoned(unittest.TestCase):
    def test_too_old_left_nothing(self):
        def ch(m):
            m['A-old']['files']['given-up.txt'] = 'abandoned a1 why=too-old at_ms=5 left=nothing\n'
        fails(self, ch, 'pin_A-old_left')

    def test_too_old_left_unknown(self):
        def ch(m):
            m['A-old']['files']['given-up.txt'] = 'abandoned a1 why=too-old at_ms=5 left=unknown\n'
        fails(self, ch, 'pin_A-old_left')

    def test_too_old_left_says_how_the_record_was_read(self):
        # #226's next look, S4: "the save never came" and "read too
        # early" read alike without the wait's outcome.
        for wait, said in (('1\n', 'no `abandon after` in the trace within 60 s'),
                           ('0\n', 'read after the point `abandon after`'),
                           (None, 'the wait for `abandon after` not recorded')):
            def ch(m):
                m['A-old']['files']['given-up.txt'] = 'publish a1 phase=abandoning\n'
                if wait is None:
                    del m['A-old']['files']['given-up.wait']
                else:
                    m['A-old']['files']['given-up.wait'] = wait
            v, d = fails(self, ch, 'pin_A-old_left')
            self.assertIn('why=- left=- (', d['pin_A-old_left'])
            self.assertIn(said, d['pin_A-old_left'])

    def test_too_old_retired_in_the_round_that_gave_it_up(self):
        def ch(m):
            set_round(m, 'A-old', 'publish', 2, [('abandoned', 'a1', 'too-old'), ('retired', 'a1'), ('snap', 'a2')])
            set_round(m, 'A-old', 'publish', 3, [('snap', 'a3')])
        fails(self, ch, 'pin_A-old_retired')

    def test_too_old_forgotten(self):
        def ch(m):
            set_round(m, 'A-old', 'publish', 3, [('snap', 'a3'), ('forgotten', 'a1', '(why)')])
            m['A-old']['retired'] = []
        fails(self, ch, 'pin_A-old_retired')

    def test_given_up_not_the_one_round_one_began(self):
        def ch(m):
            set_round(m, 'A-old', 'publish', 1, [('begun', 'a0')])
        fails(self, ch, 'premise_A-old_given_up', 'ERROR', 2)

    def test_given_up_in_round_one(self):
        def ch(m):
            set_round(m, 'A-old', 'publish', 1, [('abandoned', 'a1', 'too-old'), ('begun', 'a1')])
            set_round(m, 'A-old', 'publish', 2, [('snap', 'a2')])
        st, v, _ = run(ch)
        self.assertEqual((v['premise_A-old_given_up'], v['pin_A-old_retired'], st), ('ok', 'ok', 0))

    def test_too_old_forgotten_as_well(self):
        def ch(m):
            set_round(m, 'A-old', 'publish', 4, [('snap', 'a4'), ('forgotten', 'a1', '(x)')])
        fails(self, ch, 'pin_A-old_retired')

    def test_not_too_old(self):
        def ch(m):
            set_round(m, 'A-old', 'publish', 1, [('abandoned', 'a1', 'no-progress')])
        fails(self, ch, 'premise_A-old_given_up', 'ERROR', 2)

    def test_nothing_said(self):
        def ch(m):
            set_round(m, 'A-nothing', 'run', 2, [('snap', 'n3'), ('retired', 'n1')])
        fails(self, ch, 'pin_A-nothing_dropped')

    def test_nothing_forgotten(self):
        def ch(m):
            set_round(m, 'A-nothing', 'run', 2, [('snap', 'n3'), ('forgotten', 'n1', '(x)')])
        fails(self, ch, 'pin_A-nothing_dropped')

    def test_nothing_kept(self):
        def ch(m):
            m['A-nothing']['files']['record-after.txt'] = ''.join(
                f'published {t} commit={commit_of(t)} retire=-\n' for t in ('n2', 'n3', 'n4'))
            m['A-nothing']['files']['record-after.txt'] += 'abandoned n1 why=person at_ms=1 left=nothing\n'
        fails(self, ch, 'pin_A-nothing_dropped')

    def test_nothing_left_members(self):
        def ch(m):
            m['A-nothing']['files']['given-up.txt'] = 'abandoned n1 why=person at_ms=1 left=members:4\n'
        fails(self, ch, 'pin_A-nothing_left')

    def test_members_left_nothing(self):
        def ch(m):
            m['A-members']['files']['given-up.txt'] = 'abandoned m1 why=person at_ms=1 left=nothing\n'
        fails(self, ch, 'pin_A-members_left')

    def test_members_given_up_by_another(self):
        def ch(m):
            m['A-members']['files']['given-up.txt'] = 'abandoned m1 why=too-old at_ms=1 left=members:4\n'
        fails(self, ch, 'pin_A-members_left')

    def test_members_not_retired(self):
        def ch(m):
            set_round(m, 'A-members', 'run', 2, [('snap', 'm3')])
            m['A-members']['retired'] = []
        fails(self, ch, 'pin_A-members_retired')

    def test_members_forgotten_as_well(self):
        def ch(m):
            set_round(m, 'A-members', 'run', 3, [('snap', 'm4'), ('forgotten', 'm1', '(x)')])
        fails(self, ch, 'pin_A-members_retired')

    def test_members_left_on_the_pool(self):
        def ch(m):
            m['A-members']['extra_snaps'] = [(f'{POOL}/c1@m1', '8')]
        fails(self, ch, 'pin_A-members_retired_gone')

    def test_no_name_before_the_kill(self):
        def ch(m):
            m['A-members']['files']['names.txt'] = '-\n'
        fails(self, ch, 'premise_A-members_name', 'ERROR', 2)


class Course(unittest.TestCase):
    def test_a_case_with_the_rigs_error(self):
        def ch(m):
            m['S']['files']['rig-error.txt'] = 'round 1 published no name\n'
        st, v, _ = run(ch)
        self.assertEqual(v['premise_S_rig'], 'ERROR')
        self.assertNotIn('pin_S_stuck', v)
        self.assertEqual(v['pin_K_retired'], 'ok')
        self.assertEqual(st, 2)

    def test_a_verdict_of_the_recorder(self):
        def ch(m):
            m['B']['files']['verdicts.tsv'] = 'rounds\tthe run printed 2 round lines, not 10\n'
        fails(self, ch, 'pin_B_rounds')

    def test_a_verdict_beats_an_error(self):
        def ch(m):
            m['B']['files']['verdicts.tsv'] = 'rounds\tthe run printed 2 round lines, not 10\n'
            m['S']['files']['rig-error.txt'] = 'x\n'
        fails(self, ch, 'pin_B_rounds')

    def test_the_watcher_saw_a_verdict(self):
        fails(self, None, 'pin_watcher_reads', watch='1\tVERDICT head unreadable\n')

    def test_the_watcher_wrote_nothing(self):
        fails(self, None, 'premise_watcher', 'ERROR', 2, watch='')

    def test_a_case_not_reached(self):
        def ch(m):
            del m['A-members']
        st, v, _ = run(ch)
        self.assertEqual((v['case_A-members'], st), ('INFO', 0))

    def test_a_file_missing(self):
        def ch(m):
            m['K']['files']['snaps-after.txt'] = None
        fails(self, ch, 'premise_K_files', 'ERROR', 2)

    def test_not_the_course(self):
        with tempfile.TemporaryDirectory() as d:
            with contextlib.redirect_stdout(io.StringIO()):
                st = rc.main(['afail', d, os.path.join(d, 'requests.tsv')])
        self.assertEqual(st, 2)


def set_file(cid, name, text):
    def change(m):
        m[cid]['files'][name] = text
    return change


class Forget(unittest.TestCase):
    """O: a name stopped other, and a person's forget (#184)."""

    def test_one_name_published_first(self):
        def change(m):
            m['O']['runs']['publish'] = [[('snap', 'o1')]]
        fails(self, change, 'premise_O_names', 'ERROR', 2)

    def test_moved_elsewhere(self):
        fails(self, set_file('O', 'moved.txt', f'snap\tmoved\to1\t{commit_of("o1")}\t{commit_of("o9")}\n'),
              'premise_O_moved', 'ERROR', 2)

    def test_moved_line_unread(self):
        fails(self, set_file('O', 'moved.txt', 'snap\traced\n'), 'premise_O_files', 'ERROR', 2)

    def test_the_move_not_seen_by_node_b(self):
        fails(self, set_file('O', 'row-moved.txt', 'ref\tnone\nsnaprow\tnone\n'), 'premise_O_moved', 'ERROR', 2)

    def test_moved_from_another_commit(self):
        # G4 of #188's review: FROM is checked as well as TO.
        fails(self, set_file('O', 'moved.txt', f'snap\tmoved\to1\t{commit_of("o9")}\t{commit_of("o2")}\n'),
              'premise_O_moved', 'ERROR', 2)

    def test_node_b_read_the_ref_unmoved(self):
        fails(self, set_file('O', 'row-moved.txt', f'ref\t{commit_of("o1")}\t7\nsnaprow\tnone\n'),
              'premise_O_moved', 'ERROR', 2)

    def test_asked_twice(self):
        def change(m):
            m['O']['retires'].insert(1, ('o1', 'refused other', commit_of('o1'), commit_of('o2')))
        v, _ = fails(self, change, 'pin_O_refused_other')
        self.assertEqual(v['pin_O_status'], 'ok')

    def test_retired_instead(self):
        def change(m):
            m['O']['retires'][0] = ('o1', 'retired')
        fails(self, change, 'pin_O_refused_other')

    def test_found_another_commit(self):
        def change(m):
            m['O']['retires'][0] = ('o1', 'refused other', commit_of('o1'), commit_of('o3'))
        fails(self, change, 'pin_O_refused_other')

    def test_not_said_by_run2(self):
        def change(m):
            m['O']['runs']['run2'][0] = [('snap', 'o3')]
        fails(self, change, 'pin_O_stopped')

    def test_said_twice_by_run2(self):
        def change(m):
            m['O']['runs']['run2'][1].insert(0, m['O']['runs']['run2'][0][0])
        fails(self, change, 'pin_O_stopped')

    def test_said_without_the_daemons_text(self):
        def change(m):
            m['O']['runs']['run2'][0][0] = ('stopped', 'o1', 'something else')
        fails(self, change, 'pin_O_stopped')

    def test_the_daemons_text_exactly(self):
        c1, c2 = commit_of('o1'), commit_of('o2')
        for why in (OTHER_SAID.format(c1), OTHER_SAID.format(c2) + ' x',
                    OTHER_SAID.format(c2).replace('snap/T', 'snap/o1'), 'retire refused other: ', OTHER_AGAIN):
            with self.subTest(why=why):
                def change(m):
                    m['O']['runs']['run2'][0][0] = ('stopped', 'o1', why)
                _, d = fails(self, change, 'pin_O_stopped')
                self.assertIn('run2 said', d['pin_O_stopped'])

    def test_said_otherwise_by_the_next_process(self):
        for why in (OTHER_SAID.format(commit_of('o2')), OTHER_AGAIN + ' x', OTHER_AGAIN.replace('o1', 'o2')):
            with self.subTest(why=why):
                def change(m):
                    m['O']['runs']['held'][0][0] = ('stopped', 'o1', why)
                _, d = fails(self, change, 'pin_O_stopped')
                self.assertIn('held said', d['pin_O_stopped'])

    def stopped_again(self, lb, items, want='ok'):
        def change(m):
            m['O']['runs'][lb][1:1] = items
        st, v, d = run(change)
        self.assertEqual(v['pin_O_stopped'], want, d['pin_O_stopped'])
        return d['pin_O_stopped']

    def test_said_again_after_a_failed_round(self):
        # R1 of #188's review: a failed round loads the agent anew, and
        # the next round says the stop again from the record.
        for lb in ('run2', 'held'):
            with self.subTest(lb=lb):
                self.stopped_again(lb, [[('failed',)], [('stopped', 'o1', OTHER_AGAIN)]])
                self.stopped_again(lb, [[('failed',)], [('stopped', 'o1', OTHER_AGAIN)],
                                        [('failed',)], [('stopped', 'o1', OTHER_AGAIN)]])
                self.stopped_again(lb, [[('failed',)], [('snap', 'ox')], [('stopped', 'o1', OTHER_AGAIN)]])

    def test_said_again_in_the_round_that_fails(self):
        # D2 of #193's review: a `sync_past` or a `begin` whose error
        # restarts the agent does so at once, and the same round's
        # retention says the stop again before its `round N failed` line.
        for lb in ('run2', 'held'):
            with self.subTest(lb=lb):
                self.stopped_again(lb, [[('stopped', 'o1', OTHER_AGAIN), ('failed',)]])
                self.stopped_again(lb, [[('stopped', 'o1', OTHER_AGAIN), ('failed',)],
                                        [('stopped', 'o1', OTHER_AGAIN), ('failed',)]])
                # A round that fails after an ok round said it again does not
                # excuse that round.
                d = self.stopped_again(lb, [[('stopped', 'o1', OTHER_AGAIN)], [('failed',)]], 'FAILED')
                self.assertIn('again with no failed round', d)
                # The round after one that failed: loaded anew again.
                self.stopped_again(lb, [[('stopped', 'o1', OTHER_AGAIN), ('failed',)],
                                        [('stopped', 'o1', OTHER_AGAIN)], [('failed',)]])
                d = self.stopped_again(lb, [[('stopped', 'o1', OTHER_AGAIN), ('failed',)],
                                            [('stopped', 'o1', OTHER_AGAIN)], [('stopped', 'o1', OTHER_AGAIN)],
                                            [('failed',)]], 'FAILED')
                self.assertIn('again with no failed round', d)

    def test_said_twice_in_one_round(self):
        # A nit of #193's next look: retention runs once a round, so even
        # a round that fails says the stop at most once.
        for lb in ('run2', 'held'):
            with self.subTest(lb=lb):
                d = self.stopped_again(lb, [[('stopped', 'o1', OTHER_AGAIN), ('stopped', 'o1', OTHER_AGAIN),
                                             ('failed',)]], 'FAILED')
                self.assertIn('twice in one round', d)

    def test_said_again_after_the_last_round_line(self):
        # R5 of #193's next look: a stop after the run's last round line
        # (a round the run ended in) has no round that fails after it.
        for lb in ('run2', 'held'):
            with self.subTest(lb=lb):
                def cut_after(failed):
                    def change(m):
                        if failed:
                            m['O']['runs'][lb][-1].append(('failed',))
                        m['O']['runs'][lb].append([('stopped', 'o1', OTHER_AGAIN), CUT])
                    return change
                st, v, d = run(cut_after(False))
                self.assertEqual(v['pin_O_stopped'], 'FAILED', d['pin_O_stopped'])
                self.assertIn('again with no failed round', d['pin_O_stopped'])
                st, v, d = run(cut_after(True))
                self.assertNotIn('again with no failed round', d.get('pin_O_stopped', ''))

    def test_said_again_without_a_failed_round(self):
        for lb in ('run2', 'held'):
            with self.subTest(lb=lb):
                d = self.stopped_again(lb, [[('stopped', 'o1', OTHER_AGAIN)]], 'FAILED')
                self.assertIn('again with no failed round', d)
                d = self.stopped_again(lb, [[('failed',)], [('stopped', 'o1', OTHER_AGAIN)],
                                            [('stopped', 'o1', OTHER_AGAIN)]], 'FAILED')
                self.assertIn('again with no failed round', d)

    def test_the_round_of_the_stop_failed(self):
        # Its round line comes after the stop: the agent is loaded anew
        # after it and the next round may say it again.
        for lb in ('run2', 'held'):
            with self.subTest(lb=lb):
                def change(m):
                    m['O']['runs'][lb][0].append(('failed',))
                    m['O']['runs'][lb][1].insert(0, ('stopped', 'o1', OTHER_AGAIN))
                st, v, d = run(change)
                self.assertEqual(v['pin_O_stopped'], 'ok', d['pin_O_stopped'])

    def test_said_again_after_a_failed_round_with_the_daemons_text(self):
        d = self.stopped_again('run2', [[('failed',)], [('stopped', 'o1', OTHER_SAID.format(commit_of('o2')))]],
                               'FAILED')
        self.assertIn('not ' + repr(OTHER_AGAIN), d)

    def test_a_failed_round_before_the_first_stop(self):
        def change(m):
            m['O']['runs']['run2'].insert(0, [('failed',)])
        st, v, d = run(change)
        self.assertEqual(v['pin_O_stopped'], 'ok', d['pin_O_stopped'])

    def test_not_said_by_the_next_process(self):
        def change(m):
            del m['O']['runs']['held'][0][0]
        fails(self, change, 'pin_O_stopped')

    def test_said_after_the_forget(self):
        def change(m):
            m['O']['runs']['run'][0].insert(0, ('stopped', 'o1', OTHER_AGAIN))
        v, _ = fails(self, change, 'pin_O_stopped')
        self.assertEqual(v['pin_O_run_after'], 'FAILED')

    def test_said_forgotten_by_a_run(self):
        def change(m):
            m['O']['runs']['held'][1].insert(0, ('forgotten', 'o1', '(x)'))
        fails(self, change, 'pin_O_stopped')

    def test_said_retired_given_up_or_unsettled(self):
        for lb, n in (('run2', 1), ('held', 0)):
            for item in (('retired', 'o1'), ('abandoned', 'o1', 'person'), ('unsettled', 'o1')):
                with self.subTest(lb=lb, item=item):
                    def change(m):
                        m['O']['runs'][lb][n].insert(0, item)
                    _, d = fails(self, change, 'pin_O_stopped')
                    self.assertIn(f'{lb} said: {item[0]} o1', d['pin_O_stopped'])

    def test_marked_otherwise(self):
        fails(self, set_file('O', 'stopped-dump.txt', 'volume ab\n' + ''.join(
            f'published {t} commit={commit_of(t)} group=9 members=4 at_ms=3 retire=ref\n' for t in ('o1', 'o6', 'o7'))),
            'pin_O_kept_while_stopped')

    def test_on_another_commit_while_stopped(self):
        def change(m):
            m['O']['files']['stopped-dump.txt'] = m['O']['files']['stopped-dump.txt'].replace(
                f'published o1 commit={commit_of("o1")}', f'published o1 commit={commit_of("o2")}')
        _, d = fails(self, change, 'pin_O_kept_while_stopped')
        self.assertIn('the record had o1 on', d['pin_O_kept_while_stopped'])

    def test_a_member_destroyed_while_stopped(self):
        fails(self, set_file('O', 'person-snaps.txt', snaps_text(['o1', 'o6', 'o7'], less=(f'{POOL}/c2@o1',))),
              'pin_O_kept_while_stopped')

    def test_not_in_the_record_while_stopped(self):
        fails(self, set_file('O', 'stopped-dump.txt', 'volume ab\n'), 'pin_O_kept_while_stopped')

    def test_the_stopped_dump_failed(self):
        _, d = fails(self, set_file('O', 'stopped-dump.rc', '6\n'), 'pin_O_kept_while_stopped')
        self.assertIn('skyzfs-agent record ended 6 after the held run', d['pin_O_kept_while_stopped'])

    def test_forgotten_while_held(self):
        v, _ = fails(self, set_file('O', 'forget-held.rc', '0\n'), 'pin_O_forget_held')
        self.assertEqual(v['pin_O_forgotten'], 'ok')

    def test_held_ended_otherwise(self):
        for code in ('1', '0', '2', ''):
            with self.subTest(code=code):
                fails(self, set_file('O', 'forget-held.rc', code + '\n'), 'pin_O_forget_held')

    def test_held_and_printed(self):
        fails(self, set_file('O', 'forget-held.out', 'forgotten o1 (x)\n'), 'pin_O_forget_held')

    def test_an_absent_name_forgotten(self):
        fails(self, set_file('O', 'forget-absent.rc', '0\n'), 'pin_O_forget_refused')

    def test_a_kept_name_forgotten(self):
        fails(self, set_file('O', 'forget-kept.rc', '0\n'), 'pin_O_forget_refused')

    def test_refused_forgets_ended_otherwise_or_printed(self):
        for lb in ('forget-absent', 'forget-kept'):
            for name, text in ((f'{lb}.rc', '2\n'), (f'{lb}.rc', '8\n'), (f'{lb}.out', 'no such name\n')):
                with self.subTest(name=name, text=text):
                    fails(self, set_file('O', name, text), 'pin_O_forget_refused')

    def test_a_kept_name_dropped(self):
        def change(m):
            m['O']['files']['forgotten-dump.txt'] = m['O']['files']['forgotten-dump.txt'].replace(
                'published o7 ', 'published o7x ')
        v, _ = fails(self, change, 'pin_O_forget_refused')
        self.assertEqual(v['pin_O_forgotten'], 'FAILED')

    def test_no_kept_name(self):
        v, _ = fails(self, set_file('O', 'kept-name.txt', '-\n'), 'premise_O_kept', 'ERROR', 2)
        # #188's nit: the pins that do not rest on a kept name are judged.
        self.assertNotIn('pin_O_forget_refused', v)
        for key in ('pin_O_forgotten', 'ctl_O_unforgotten', 'pin_O_ref_untouched', 'pin_O_run_after'):
            self.assertIn(v.get(key), ('ok', 'CAUGHT'), key)

    def test_no_kept_name_and_the_forget_failed(self):
        def change(m):
            m['O']['files']['kept-name.txt'] = '-\n'
            m['O']['files']['forget.rc'] = '1\n'
        fails(self, change, 'pin_O_forgotten')

    def test_a_ref_absent_at_the_move(self):
        def change(m, verdict=True):
            m['O']['files']['moved.txt'] = 'snap\tnone\tsnap/o2\n'
            if verdict:
                m['O']['files']['verdicts.tsv'] = 'moved\tnode B found no snap/o2 after the agent printed both\n'
        v, d = fails(self, change, 'pin_O_moved')
        self.assertEqual(v.get('case_O'), 'INFO', d.get('case_O'))
        self.assertNotIn('premise_O_moved', v)
        self.assertNotIn('premise_O_files', v)
        self.assertNotIn('pin_O_refused_other', v)
        fails(self, lambda m: change(m, False), 'premise_O_moved', 'ERROR', 2)

    def test_forget_failed(self):
        fails(self, set_file('O', 'forget.rc', '1\n'), 'pin_O_forgotten')

    def test_forget_said_another_commit(self):
        fails(self, set_file('O', 'forget.out', f'forgotten o1 (stopped other; commit={commit_of("o2")}; '
                                                f'{rc.FORGOTTEN_BY_A_PERSON})\n'), 'pin_O_forgotten')

    def test_still_in_the_record(self):
        def change(m):
            m['O']['files']['forgotten-dump.txt'] = m['O']['files']['stopped-dump.txt']
        fails(self, change, 'pin_O_forgotten')

    def test_the_forgotten_dump_failed(self):
        _, d = fails(self, set_file('O', 'forgotten-dump.rc', '6\n'), 'pin_O_forgotten')
        self.assertIn('skyzfs-agent record ended after the forget', d['pin_O_forgotten'])

    def test_the_ref_deleted(self):
        fails(self, set_file('O', 'row-o1.txt', 'ref\tnone\nsnaprow\tnone\n'), 'pin_O_ref_untouched')

    def test_the_ref_moved_back(self):
        fails(self, set_file('O', 'row-o1.txt', f'ref\t{commit_of("o1")}\t8\nsnaprow\tpublished\t3\t40\t'
                                               f'{commit_of("o1")}\to1\t10\t{"0" * 64}\n'), 'pin_O_ref_untouched')

    def test_no_row_after_the_case(self):
        def change(m):
            m['O']['files']['row-o1.txt'] = None
        _, d = fails(self, change, 'pin_O_ref_untouched')
        self.assertIn('no row of it from node B', d['pin_O_ref_untouched'])

    def test_the_row_deleted(self):
        fails(self, set_file('O', 'row-o1.txt', f'ref\t{commit_of("o2")}\t7\nsnaprow\tnone\n'),
              'pin_O_ref_untouched')

    def test_a_round_failed_after(self):
        def change(m):
            m['O']['runs']['run'][1].append(('failed',))
        fails(self, change, 'pin_O_run_after')

    def test_one_round_after(self):
        def change(m):
            m['O']['runs']['run'] = [[('retired', 'o6'), ('retired', 'o7'), ('snap', 'o8'), ('snap', 'o9')]]
        fails(self, change, 'pin_O_run_after')

    def test_reported_after_the_forget(self):
        def change(m):
            m['O']['err']['run'] = 'skyzfs-agent: report o1 not-retired: tried again at the next round: x\n'
        fails(self, change, 'pin_O_run_after')

    def test_another_name_reported_after_the_forget(self):
        def change(m):
            m['O']['err']['run'] = 'skyzfs-agent: report o10 not-retired: x o1x\n'
        st, v, d = run(change)
        self.assertEqual(v['pin_O_run_after'], 'ok', d['pin_O_run_after'])

    def test_named_on_either_output_after_the_forget(self):
        for side in ('out', 'err'):
            for said in ('the ref snap/o1 is absent', 'zfs destroy skzcut@o1: no such snapshot', 'kept `o1`',
                         'forgotten o1', 'stopped o1', 'names stopped: o1, o3', "report 'o1'", 'looked at o1.',
                         '(o1)', 'o1: x', 'o1', 'snap/o1 is gone', 'round 3 ok took_ms=1 begun=o1'):
                with self.subTest(side=side, said=said):
                    def change(m):
                        if side == 'err':
                            m['O']['err']['run'] = f'skyzfs-agent: {said}\n'
                        else:
                            m['O']['runs']['run'][0].append(('line', said))
                    _, d = fails(self, change, 'pin_O_run_after')
                    self.assertIn(f"standard {'error' if side == 'err' else 'output'}", d['pin_O_run_after'])

    def test_lines_naming(self):
        t = 'skz-20261202T014700Z'
        for said in (f'snap/{t}', f'skzcut@{t}', f'`{t}`', f'forgotten {t}', f'{t}.', f'{t}: x', f'"{t}"', t,
                     f'{t}-', f'{t}-.'):
            with self.subTest(said=said):
                self.assertEqual(rc.lines_naming(t, f'a\nx {said} y\nb\n'), [f'x {said} y'])
        for said in (f'{t}-1', f'{t}0', f'{t}_x', f'a{t}', f'-{t}', f'_{t}', 'skz-20261202T014700'):
            with self.subTest(said=said):
                self.assertEqual(rc.lines_naming(t, f'x {said} y\n'), [])

    def test_left_otherwise_in_the_record_by_the_forget(self):
        for line in ('stuck o1 members=4 at_ms=3\n', 'abandoned o1 why=person at_ms=1 left=nothing\n'):
            with self.subTest(line=line):
                def change(m):
                    m['O']['files']['forgotten-dump.txt'] += line
                _, d = fails(self, change, 'pin_O_forgotten')
                self.assertIn(f'new line {line.strip()!r}', d['pin_O_forgotten'])

    def test_in_the_record_after_the_case(self):
        def change(m):
            m['O']['files']['record-after.txt'] = ('volume ab\n' + ''.join(
                f'published {t} commit={commit_of(t)} group=9 members=4 at_ms=3 retire=-\n' for t in ('o8', 'o9'))
                + 'abandoned o1 why=person at_ms=1 left=nothing\n')
        fails(self, change, 'pin_O_run_after')

    def test_the_forgotten_judge(self):
        under_way = ('publish o8 phase=asked count=5 group=41 stalls=0 attempts=1 held=yes asked_ms=2000 '
                     'held_until_ms=3000 manifest=ab commit=- person=- begun_ms=1000\n')
        before = model()['O']['files']['stopped-dump.txt'] + under_way
        after = model()['O']['files']['forgotten-dump.txt'] + under_way
        line = f'forgotten o1 (stopped other; commit=ab; {rc.FORGOTTEN_BY_A_PERSON})\n'
        judge = functools.partial(rc.judge_forgotten, 'o1', 'ab')
        self.assertEqual(judge('0', line, before, after), [])
        self.assertEqual(len(judge('0', line + 'x\n', before, after)), 1)
        self.assertEqual(len(judge('8', line, before, after)), 1)
        self.assertIn("new line 'published o1 ", ' '.join(judge('0', line, before, before)))
        # A field changed in a line kept: a line lost and a line new.
        for old, new in (('published o6 ', 'stuck o6 '), ('retire=-\npublished o7', 'retire=ref\npublished o7'),
                         ('members=4 at_ms=3 retire=-\npublished o7', 'members=1 at_ms=3 retire=-\npublished o7'),
                         ('phase=asked', 'phase=done'), ('held_until_ms=3000', 'held_until_ms=3001')):
            with self.subTest(changed=new):
                bad = judge('0', line, before, after.replace(old, new))
                self.assertEqual([b.split(' ')[2] for b in bad], ['lost', 'has'], bad)
        # The publish under way gone, or a second one: one line each.
        self.assertIn('lost', ' '.join(judge('0', line, before, after.replace(under_way, ''))))
        self.assertIn('new line', ' '.join(judge('0', line, before, after + under_way.replace('o8', 'o9'))))
        added = f'published o9 commit={commit_of("o9")} group=9 members=4 at_ms=3 retire=-\n'
        self.assertEqual(len(judge('0', line, before, after + added)), 1)
        self.assertEqual(len(judge('0', line, before, after.replace('enrolled', 'x'))), 2)
        # The same lines in another order.
        lines = after.splitlines(keepends=True)
        self.assertIn('another order', ' '.join(judge('0', line, before, ''.join([lines[0]] + lines[:0:-1]))))
        # t1 had no line `published` before the forget, or two.
        self.assertIn('0 lines', ' '.join(judge('0', line, after, after)))
        two = before.replace('published o1 ', 'published o1 x=1 ', 1) + before.split('\n')[2] + '\n'
        self.assertIn('2 lines', ' '.join(judge('0', line, two, after)))

    def test_moved_line(self):
        self.assertEqual(rc.read_moved('snap\tmoved\tt\tab\tcd\n'), ('t', 'ab', 'cd'))
        for bad in ('snap\tnone\tsnap/t\n', 'snap\tmoved\tt\tab\n', '', 'snap\traced\tt\tab\tcd\n',
                    'row\tmoved\tt\tab\tcd\n'):
            with self.assertRaises(RigError):
                rc.read_moved(bad)


class Reading(unittest.TestCase):
    def test_lines_belong_to_the_round_after_them(self):
        lines = rc.read_out('snap/t1 ab\nround 1 ok took_ms=5 late_ms=0 skipped=0\nretired t0\nsnap/t2 cd\n'
                            'round 2 ok took_ms=7 late_ms=0 skipped=0\nforgotten t9 (why so)\n')
        self.assertEqual([(ln['kind'], ln['name'], ln['round']) for ln in lines],
                         [('snap', 't1', 1), ('round', None, 1), ('retired', 't0', 2), ('snap', 't2', 2),
                          ('round', None, 2), ('forgotten', 't9', 3)])
        self.assertEqual(lines[-1]['why'], '(why so)')
        self.assertEqual(lines[4]['took_ms'], 7)
        self.assertEqual([ln['ok'] for ln in rc.read_out('round 1 ok took_ms=5 late_ms=0\nround 2 failed took_ms=5 '
                                                         'late_ms=0\n')], [True, False])

    def test_dump(self):
        d = rc.read_dump('volume ab\npublished t1 commit=ab group=3 members=4 at_ms=1 retire=-\n'
                         'abandoned t2 why=person at_ms=2 left=members:4\nstuck t3 members=4 at_ms=3\n')
        self.assertEqual(d['order'], ['t1'])
        self.assertEqual(d['abandoned']['t2']['left'], 'members:4')
        self.assertEqual(d['stuck']['t3']['members'], '4')
        for bad in ('published t1 commit\n', 'stuck t3 a=1\nstuck t3 a=2\n', 'published\n'):
            with self.assertRaises(RigError):
                rc.read_dump(bad)

    def test_snaps(self):
        self.assertEqual(rc.read_snaps('skzcut@t\t12\n'), {'skzcut@t': '12'})
        for bad in ('skzcut@t 12\n', 'skzcut\t12\n', 'skzcut@t\tx\n'):
            with self.assertRaises(RigError):
                rc.read_snaps(bad)
        self.assertEqual(rc.at({'a@t': '1', 'a/b@t': '2', 'a@tt': '3', 'a@t-1': '4'}, 't'), ['a/b@t', 'a@t'])

    def test_killed(self):
        err = 'x\nskyzfs-agent: test hook --kill-at: killed at destroy-member after (1)\n'
        self.assertTrue(rc.killed(err, 'destroy-member:after:1'))
        self.assertFalse(rc.killed(err, 'destroy-member:after:2'))
        self.assertFalse(rc.killed(err, 'destroy-member:before:1'))

    def test_reports(self):
        self.assertEqual(rc.reports('skyzfs-agent: report t not-retired: tried again at the next round: a b\n'
                                    'skyzfs-agent: report u no-guids: x\n'), [('t', 'a b')])

    def test_the_tables(self):
        self.assertEqual(rc.STEPS_MAX, 8)
        self.assertEqual(rc.CASES, ('K', 'S', 'X-retire', 'X-retain', 'X-destroy', 'B', 'Z', 'A-old', 'A-nothing',
                                    'A-members', 'O'))
        self.assertEqual(rc.REFUSING, ('refused stopped', 'refused store'))
        self.assertEqual(rc.ENDING, ('refused stopped', 'refused store', 'refused no-answer'))
        self.assertEqual(rc.X_WANT, {'X-retire': (['retired', 'gone'], 0, 1), 'X-retain': (['retired'], 1, 1),
                                     'X-destroy': (['retired'], 0, 1)})
        with open(os.path.join(HERE, 'agent-record.sh')) as f:
            src = f.read()
        for cid in rc.CASES:
            self.assertIn(f'rcase {cid} ', src)
        for cid, kill in rc.KILLS.items():
            self.assertIn(f'rcase {cid} ', src)
            self.assertIn(f' {kill}\n', src)


if __name__ == '__main__':
    unittest.main()
