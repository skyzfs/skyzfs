#!/usr/bin/env python3
"""Tests of restore_kill.py, the judge of the restore rig's kill courses."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import restore_kill as rk  # noqa: E402

G1, G2 = '1111', '2222'


def killed(cmd, point, guid=G1, rc=rk.KILLED, err=None):
    order = rk.STATES[cmd]
    states = [] if point.startswith('undo:') else order[:order.index(rk.state_at(cmd, point)) + 1]
    out = ''.join(f'fact record {s} {guid}\n' for s in states)
    return {'rc': rc, 'out': out, 'err': err if err is not None else
            f'skyzfs-agent: step x\n{rk.KILL_LINE.format(point=point)}\n'}


def undo_out(cmd, state, steps, then=''):
    return f'undo found {cmd} {state}\n' + ''.join(f'undo {s}\n' for s in steps) + then


class CoursesTests(unittest.TestCase):
    def test_the_matrix(self):
        c = rk.courses()
        keys = [k for k, *_x in c]
        self.assertEqual(len(keys), len(set(keys)))
        self.assertEqual(len(c), 17 + 8 + 7 + 1)
        kinds = {k: kind for k, kind, *_x in c}
        self.assertEqual(kinds['k_restore_record-done'], 'done')
        self.assertEqual(kinds['k_restore_step-mount'], 'done')
        self.assertEqual(kinds['k_restore_step-rollback'], 'kill')
        self.assertEqual(kinds['k_browse_record-done'], 'done')
        self.assertEqual(kinds['k_undo_record'], 'undo')
        self.assertEqual(kinds['k_undo_unmount'], 'undo')
        self.assertEqual(dict((k, r) for k, _kd, _c, _p, r in c)['k_restore_record-done'],
                         [['--kill-at', 'record:done'], [], ['--undo-done']])

    def test_the_pull_requests_set_covers_each_state(self):
        got, unknown = rk.chosen('pr')
        self.assertEqual(unknown, [])
        self.assertEqual([k for k, *_x in got], [k for k, *_x in rk.courses() if k in rk.PR_SET])
        states = {(cmd, rk.state_at(cmd, p)) for _k, kind, cmd, p, _r in got if kind in ('kill', 'done')}
        self.assertEqual(states, {('restore', 'begun'), ('restore', 'cloned'), ('restore', 'log-add'),
                                  ('restore', 'done'), ('browse', 'begun'), ('browse', 'cloned'),
                                  ('browse', 'done')})
        self.assertEqual(len(rk.chosen('all')[0]), len(rk.courses()))
        self.assertEqual(rk.chosen('k_undo_work, nope')[1], ['nope'])

    def test_states(self):
        self.assertEqual(rk.state_at('restore', 'record:begun'), 'begun')
        self.assertEqual(rk.state_at('restore', 'record:cloned'), 'cloned')
        self.assertEqual(rk.state_at('restore', 'step:import'), 'cloned')
        self.assertEqual(rk.state_at('browse', 'record:cloned'), 'cloned')
        self.assertEqual(rk.state_at('restore', 'record:log-add'), 'log-add')
        self.assertEqual(rk.state_at('browse', 'step:mount'), 'done')
        with self.assertRaises(ValueError):
            rk.state_at('browse', 'step:log')


class KilledTests(unittest.TestCase):
    def test_as_it_should_be(self):
        for cmd in ('restore', 'browse'):
            for p, _s in rk.POINTS[cmd]:
                self.assertEqual(rk.judge_killed(killed(cmd, p), cmd, p), ([], G1), (cmd, p))

    def test_each_fault(self):
        p = 'step:log'
        faults = {
            'exit 0': dict(killed('restore', p), rc=0),
            'another point': killed('restore', 'step:holds') | {'err': rk.KILL_LINE.format(point='step:holds')},
            'a line after the kill': dict(killed('restore', p), err=rk.KILL_LINE.format(point=p) + '\nmore\n'),
            'no log-add record': dict(killed('restore', p), out=f'fact record begun {G1}\n'),
            'a done record': dict(killed('restore', p), out=killed('restore', p)['out'] + f'fact record done {G1}\n'),
            'two GUIDs': dict(killed('restore', p), out=f'fact record begun {G1}\nfact record log-add {G2}\n'),
        }
        for name, r in faults.items():
            self.assertNotEqual(rk.judge_killed(r, 'restore', p)[0], [], name)


class UndoTests(unittest.TestCase):
    FULL = ['export skzk', 'labelclear /dev/loop9', 'serve 1 4242', 'work 2 a b', 'clone deleted', 'record']

    def test_after_step_log(self):
        r = {'out': undo_out('restore', 'log-add', self.FULL)}
        self.assertEqual(rk.judge_undo(r, 'restore', 'step:log', 'log-add'), [])

    def test_what_the_point_decides(self):
        # Before the record says cloned the undo does not touch the clone
        # and prints no `undo clone` line (M3.5b, #234).
        r = {'out': undo_out('restore', 'begun', ['serve 0', 'work 0', 'record'])}
        self.assertEqual(rk.judge_undo(r, 'restore', 'record:begun', 'begun'), [])
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'record:cloned', 'cloned'), [], 'the clone was made')
        r = {'out': undo_out('restore', 'begun', ['serve 0', 'work 0', 'clone gone', 'record'])}
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'record:begun', 'begun'), [], 'a clone line before cloned')
        r = {'out': undo_out('restore', 'cloned', ['serve 0', 'work 1 vol', 'clone deleted', 'record'])}
        self.assertEqual(rk.judge_undo(r, 'restore', 'record:cloned', 'cloned'), [])
        self.assertEqual(rk.judge_undo(r, 'restore', 'step:resolve', 'cloned'), [])
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'step:clone', 'cloned'), [], 'the serve was started')
        r = {'out': undo_out('restore', 'cloned', ['serve 0', 'work 1 vol', 'record'])}
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'record:cloned', 'cloned'), [], 'no clone line')
        r = {'out': undo_out('restore', 'cloned', ['serve 1 9', 'work 1 vol', 'clone deleted', 'record'])}
        self.assertEqual(rk.judge_undo(r, 'restore', 'step:clone', 'cloned'), [])
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'step:resolve', 'cloned'), [], 'no serve yet')
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'step:import', 'cloned'), [], 'the pool was imported')
        r = {'out': undo_out('restore', 'cloned', ['export skzk', 'serve 1 9', 'work 1 a', 'clone deleted',
                                                    'record'])}
        self.assertEqual(rk.judge_undo(r, 'restore', 'step:import', 'cloned'), [])
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'step:log', 'log-add'), [], 'state, and no labelclear')

    def test_the_wrapper_shells_line_after_it(self):
        r = killed('restore', 'step:log')
        r['err'] += 'Killed\n'
        self.assertEqual(rk.judge_killed(r, 'restore', 'step:log')[0], [])
        r['err'] = f'{rk.KILL_LINE.format(point="step:log")}\nKilled\nKilled\n'
        self.assertNotEqual(rk.judge_killed(r, 'restore', 'step:log')[0], [], 'only the one line is the shell\'s')
        r['err'] = 'skyzfs-agent: step x\nKilled\n'
        self.assertNotEqual(rk.judge_killed(r, 'restore', 'step:log')[0], [], 'no kill line')

    def test_each_fault(self):
        faults = {
            'no undo': {'out': 'fact record begun 1\n'},
            'another state': {'out': undo_out('restore', 'cloned', self.FULL)},
            'browse for restore': {'out': undo_out('browse', 'log-add', self.FULL)},
            'no export': {'out': undo_out('restore', 'log-add', self.FULL[1:])},
            'no labelclear': {'out': undo_out('restore', 'log-add', [self.FULL[0]] + self.FULL[2:])},
            'clone gone': {'out': undo_out('restore', 'log-add', self.FULL[:4] + ['clone gone', 'record'])},
            'record not last': {'out': undo_out('restore', 'log-add', self.FULL[:4] + ['record', 'clone deleted'])},
            'no record': {'out': undo_out('restore', 'log-add', self.FULL[:5])},
            'an unmount before done': {'out': undo_out('restore', 'log-add', ['unmount a /x'] + self.FULL)},
            'out of order': {'out': undo_out('restore', 'log-add', [self.FULL[1], self.FULL[0]] + self.FULL[2:])},
            'no serve line': {'out': undo_out('restore', 'log-add', self.FULL[:2] + self.FULL[3:])},
            'no work line': {'out': undo_out('restore', 'log-add', self.FULL[:3] + self.FULL[4:])},
            'serve twice': {'out': undo_out('restore', 'log-add', self.FULL[:3] + self.FULL[2:])},
            'a step it has not': {'out': undo_out('restore', 'log-add', self.FULL[:5] + ['dance', 'record'])},
        }
        for name, r in faults.items():
            self.assertNotEqual(rk.judge_undo(r, 'restore', 'step:log', 'log-add'), [], name)

    def test_after_the_mount_under_undo_done(self):
        r = {'out': undo_out('restore', 'done', ['unmount skzk/a /alt/a'] + self.FULL)}
        self.assertEqual(rk.judge_undo(r, 'restore', 'step:mount', 'done'), [])
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'record:done', 'done'), [], 'nothing was mounted')
        r = {'out': undo_out('restore', 'done', self.FULL)}
        self.assertNotEqual(rk.judge_undo(r, 'restore', 'step:mount', 'done'), [], 'no unmount')

    def test_an_undo_killed_and_finished(self):
        # Killed after undo:export: run 2 printed up to export; run 3 prints
        # no export, and the rest.
        r2 = {'out': undo_out('restore', 'log-add', self.FULL[:1])}
        self.assertEqual(rk.judge_undo(r2, 'restore', 'step:log', 'log-add', killed_at='export'), [])
        r3 = {'out': undo_out('restore', 'log-add', self.FULL[1:])}
        self.assertEqual(rk.judge_undo(r3, 'restore', 'step:log', 'log-add', done_steps=('unmount', 'export')), [])
        self.assertNotEqual(rk.judge_undo({'out': undo_out('restore', 'log-add', self.FULL)}, 'restore', 'step:log',
                                          'log-add', done_steps=('unmount', 'export')), [], 'exported twice')
        # Killed after undo:serve: run 3 prints serve 0.
        done = ('unmount', 'export', 'labelclear', 'serve')
        r3 = {'out': undo_out('restore', 'log-add', ['serve 0', 'work 1 vol', 'clone deleted', 'record'])}
        self.assertEqual(rk.judge_undo(r3, 'restore', 'step:log', 'log-add', done_steps=done), [])
        r3 = {'out': undo_out('restore', 'log-add', self.FULL[2:])}
        self.assertNotEqual(rk.judge_undo(r3, 'restore', 'step:log', 'log-add', done_steps=done), [], 'served')
        # Killed after undo:delete: run 3 finds the clone gone.
        r3 = {'out': undo_out('restore', 'log-add', ['serve 0', 'work 0', 'clone gone', 'record'])}
        self.assertEqual(rk.judge_undo(r3, 'restore', 'step:log', 'log-add',
                                       done_steps=('unmount', 'export', 'labelclear', 'serve', 'work', 'delete')), [])
        r2 = {'out': undo_out('restore', 'log-add', self.FULL[:3])}
        self.assertNotEqual(rk.judge_undo(r2, 'restore', 'step:log', 'log-add', killed_at='export'), [],
                            'lines past the step it was killed after')


class RefusedTests(unittest.TestCase):
    ERR = ('skyzfs-agent: refused: the work directory holds the record of a restore of snap/skz-T into the pool '
           'skzk that reached its mount step: what it left is not undone by the agent.\n')
    INV = {'pools': {'skzk': G1}, 'mounts': [], 'serves': {}}

    def test_as_it_should_be(self):
        r = {'rc': 5, 'out': '', 'err': self.ERR}
        self.assertEqual(rk.judge_refused(r, 'restore', 'skz-T', 'skzk', self.INV, dict(self.INV)), [])

    def test_each_fault(self):
        r = {'rc': 5, 'out': '', 'err': self.ERR}
        faults = {
            'exit 0': (dict(r, rc=0), self.INV),
            'other words': (dict(r, err='skyzfs-agent: refused: no\n'), self.INV),
            'another pool': (dict(r, err=self.ERR.replace('pool skzk', 'pool skzz')), self.INV),
            'a browse': (dict(r, err=self.ERR.replace('a restore', 'a browse')), self.INV),
            'it undid': (dict(r, out='undo found restore done\n'), self.INV),
            'it changed': (r, {'pools': {}, 'mounts': [], 'serves': {}}),
        }
        for name, (run, after) in faults.items():
            self.assertNotEqual(rk.judge_refused(run, 'restore', 'skz-T', 'skzk', self.INV, after), [], name)


class LeftTests(unittest.TestCase):
    def inv(self, **kw):
        i = {'pools': {'skzk': G2}, 'serves': {'/w/k': [77]}, 'mounts': [('skzk', '/alt'), ('skzk/a', '/alt/a')],
             'log_guids': [G2, G2]}
        i.update(kw)
        return i

    def test_as_it_should_be(self):
        self.assertEqual(rk.judge_left(self.inv(), 'restore', 'skzk', G1, G2, '/w/k'), [])

    def test_each_fault(self):
        faults = {
            'the killed pool kept': self.inv(pools={'skzk': G2, 'other': G1}),
            'the old GUID in place': self.inv(pools={'skzk': G1}),
            'not imported': self.inv(pools={}),
            'two serves': self.inv(serves={'/w/k': [77, 78]}),
            'no serve': self.inv(serves={}),
            'a stray mount': self.inv(mounts=[('skzk', '/alt'), ('other/a', '/alt/a')]),
            'the log names the old pool': self.inv(log_guids=[G1, G2]),
        }
        for name, inv in faults.items():
            self.assertNotEqual(rk.judge_left(inv, 'restore', 'skzk', G1, G2, '/w/k'), [], name)
        self.assertEqual(rk.judge_left(self.inv(log_guids=[G1]), 'browse', 'skzk', G1, G2, '/w/k'), [],
                         'a browse adds no log')


class ParseTests(unittest.TestCase):
    def test_pools(self):
        self.assertEqual(rk.parse_pools('a\t12\nb\t34\nbad\nc\tx\n'), {'a': '12', 'b': '34'})

    def test_labels(self):
        self.assertEqual(rk.parse_label_guids('---\n    pool_guid: 77\n    guid: 5\n    pool_guid: 77\n'),
                         ['77', '77'])

    def test_serves(self):
        procs = [(1, ['/usr/bin/skyzfsd', 'serve', '--dir', '/w/k/vol', '--x']),
                 (2, ['/usr/bin/skyzfsd', 'serve', '--dir', '/w/other/vol']),
                 (3, ['/usr/bin/skyzfsd', 'clone', '--dir', '/w/k/vol']),
                 (4, ['sh', '-c', 'skyzfsd serve --dir /w/k/vol'])]
        self.assertEqual(rk.serves_of(procs, ['/w/k']), {'/w/k': [1]})

    def test_records_and_undo_lines(self):
        self.assertEqual(rk.records('x\nfact record begun 5\nfact record done 5\n'), [('begun', '5'), ('done', '5')])
        self.assertEqual(rk.undo_lines('undo serve 1\nundo found browse begun\nundo clone gone\nundo record\n'),
                         (('browse', 'begun'), [('clone', 'gone'), ('record', '')]))


class FakeRc:
    """restore_check's judges, as a test needs them: FAULTS by line."""
    def __init__(self, faults=None):
        self.faults = faults or {}

    def judge_restore(self, f, seen, pool, alt):
        return dict(self.faults), 0

    def judge_browse(self, f, seen, pool, alt):
        return dict(self.faults)


def done_run(cmd, guid=G2, before=''):
    return {'rc': 0, 'err': '', 'out': before + ''.join(f'fact record {s} {guid}\n' for s in rk.STATES[cmd])}


def inv(pools, work='/w/ra-k', serves=1, mounts=(), log=(G2,)):
    return {'pools': pools, 'serves': {work: list(range(100, 100 + serves))}, 'mounts': list(mounts),
            'log_guids': list(log)}


ALL_UNDO = ['export', 'labelclear', 'serve 1 9', 'work 1 x', 'clone deleted', 'record']


class CourseTests(unittest.TestCase):
    SEEN = {'alt': '/a'}

    def course(self, key):
        return [c for c in rk.courses() if c[0] == key][0]

    def judge(self, key, rs, invs, rc=None, work='/w/ra-k'):
        return rk.judge_course(rc or FakeRc(), {}, 'T', self.course(key), 'skzk0', work, rs, invs, self.SEEN)

    def test_kill(self):
        rs = [killed('restore', 'step:log'), done_run('restore', before=undo_out('restore', 'log-add', ALL_UNDO))]
        invs = [inv({'skzk0': G1}), inv({'skzk0': G2})]
        v, d = self.judge('k_restore_step-log', rs, invs)
        self.assertEqual(v, 'ok', d)
        v, d = self.judge('k_restore_step-log', rs, [invs[0], inv({'skzk0': G2, 'x': G1})])
        self.assertEqual(v, 'FAILED')
        self.assertIn('still imported as x', d)
        v, d = self.judge('k_restore_step-log', rs, invs, rc=FakeRc({'d_restore_names': ['missing m']}))
        self.assertEqual(v, 'FAILED')
        self.assertIn('d_restore_names: missing m', d)
        v, d = self.judge('k_restore_step-log', [rs[0], done_run('restore', guid=G1)], invs)
        self.assertEqual(v, 'FAILED')
        self.assertIn('undo found nothing', d)

    def test_done(self):
        before = inv({'skzk0': G1})
        rs = [killed('restore', 'record:done'),
              {'rc': 5, 'out': '', 'err': 'refused: the work directory holds the record of a restore of snap/T '
                                          'into the pool skzk0 that reached its mount step: x\n'},
              done_run('restore', before=undo_out('restore', 'done', ALL_UNDO))]
        v, d = self.judge('k_restore_record-done', rs, [before, before, inv({'skzk0': G2})])
        self.assertEqual(v, 'ok', d)
        v, d = self.judge('k_restore_record-done', rs, [before, inv({'skzk0': G1}, serves=0),
                                                        inv({'skzk0': G2})])
        self.assertEqual(v, 'FAILED')
        self.assertIn('it changed what was there', d)

    def test_an_undo_killed(self):
        rs = [killed('restore', 'step:log'),
              dict(killed('restore', 'undo:export'), out=undo_out('restore', 'log-add', ['export'])),
              done_run('restore', before=undo_out('restore', 'log-add', ALL_UNDO[1:]))]
        invs = [inv({'skzk0': G1}), inv({}), inv({'skzk0': G2})]
        v, d = self.judge('k_undo_export', rs, invs)
        self.assertEqual(v, 'ok', d)
        rs[2] = done_run('restore', before=undo_out('restore', 'log-add', ALL_UNDO))
        v, d = self.judge('k_undo_export', rs, invs)
        self.assertEqual(v, 'FAILED')
        self.assertIn('run 3: undo export', d)
        rs[1] = dict(killed('restore', 'undo:export'), out=undo_out('restore', 'log-add', ['export'])
                     + f'fact record begun {G2}\n')
        v, d = self.judge('k_undo_export', rs, invs)
        self.assertIn('run 2: record lines begun, want ', d)

    def test_an_undo_killed_after_the_record(self):
        rs = [killed('restore', 'step:log'),
              dict(killed('restore', 'undo:record'), out=undo_out('restore', 'log-add', ALL_UNDO)),
              done_run('restore')]
        v, d = self.judge('k_undo_record', rs, [inv({'skzk0': G1}), inv({}), inv({'skzk0': G2})])
        self.assertEqual(v, 'ok', d)
        rs[2] = done_run('restore', before=undo_out('restore', 'log-add', ALL_UNDO))
        v, d = self.judge('k_undo_record', rs, [inv({'skzk0': G1}), inv({}), inv({'skzk0': G2})])
        self.assertEqual(v, 'FAILED')

    def test_the_control(self):
        rs = [killed('restore', 'step:log'), done_run('restore')]
        w = '/w/ra-k'
        caught = inv({'skzk0': G1, 'skzk0b': G2}, work=w + '-2')
        v, d = self.judge('ctl_k_skipped', rs, [inv({'skzk0': G1}), caught], work=w)
        self.assertEqual(v, 'CAUGHT', d)
        v, d = self.judge('ctl_k_skipped', rs, [inv({}), inv({'skzk0b': G2}, work=w + '-2')], work=w)
        self.assertEqual(v, 'FAILED')
        self.assertIn('not caught', d)
        v, d = self.judge('ctl_k_skipped', [rs[0], dict(rs[1], rc=1)], [inv({}), caught], work=w)
        self.assertEqual(v, 'ERROR')

    def test_the_spec(self):
        self.assertEqual(rk.chosen('none'), ([], []))
        self.assertEqual(len(rk.chosen('pr')[0]), len(rk.PR_SET))
        self.assertEqual(rk.chosen('k_undo_record nope')[1], ['nope'])


if __name__ == '__main__':
    unittest.main()
