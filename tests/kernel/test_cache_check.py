#!/usr/bin/env python3
"""Tests of the cache rig's check (cache_check.py): its readers and its
judges on facts made here, each line passed and failed. No kernel.

Run: python3 tests/kernel/test_cache_check.py
"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cache_check as cc  # noqa: E402

H = [f'{k:02x}' * 32 for k in range(1, 12)]


def log_text(commits):
    """[(commit, parent, group)] from head down -> node B's log."""
    return ''.join(f'commit\t{c}\t{p or "none"}\t{"none" if g is None else g}\t3\n' for c, p, g in commits)


def chain(*names_groups):
    """(name, group) from head down to the root -> [(commit, parent, group)]."""
    out = []
    for k, (c, g) in enumerate(names_groups):
        parent = names_groups[k + 1][0] if k + 1 < len(names_groups) else None
        out.append((c, parent, g))
    return out


SEED_SUMS = {'f1': 'a' * 64, 'f2': 'b' * 64}
END = {'upload_state': 'idle', 'cuts_held': '0', 'upload_checked': 'matched', 'upload_eviction': 'allowed',
       'upload_bases_advanced': '3', 'uploaded': '3', 'uploaded_whole': '0', 'upload_rule': 'delta',
       'upload_blocks': '100', 'upload_mismatches': '0'}


def facts(point, **kw):
    """A course that went as it should. H[0] the seed's head (the root
    here), H[1] serve 1's commit (serve 2's base), H[2] the commit at
    the kill where one landed, H[3] and H[4] later ones."""
    seed, b2 = H[0], H[1]
    if point in cc.AFTER_COMMIT:
        kill_head = H[2]
        kill_log = cc.read_log(log_text(chain((H[2], 12), (H[1], 10), (H[0], 5))))
        end = chain((H[4], 20), (H[3], 15), (H[2], 12), (H[1], 10), (H[0], 5))
    else:
        kill_head = b2
        kill_log = cc.read_log(log_text(chain((H[1], 10), (H[0], 5))))
        end = chain((H[4], 20), (H[3], 15), (H[1], 10), (H[0], 5))
    f = {'point': point, 'seed_head': seed, 'base_ref': seed, 'vol1': seed, 'vol2': b2, 'vol4': H[4],
         'kill': (point, '137', 'rig' if point == 'kill' else 'hook'), 'kill_head': kill_head, 'kill_log': kill_log,
         'end_log': cc.read_log(log_text(end)), 'end_log_rc': '0', 'end': dict(END), 'written': 500, 'touched': 300,
         'seed_sums': dict(SEED_SUMS), 'read_sums': dict(SEED_SUMS)}
    f.update(kw)
    return f


def verdicts(lines):
    return {k: v for k, v, _ in lines}


class Readers(unittest.TestCase):
    def test_head(self):
        self.assertEqual(cc.read_head(f'head\t{H[0]}\t3\nrow\tnone\n'), H[0])
        self.assertIsNone(cc.read_head('head\tnone\nrow\tnone\n'))
        with self.assertRaises(cc.RigError):
            cc.read_head('row\tnone\n')
        with self.assertRaises(cc.RigError):
            cc.read_head('head\txyz\t3\n')

    def test_log_is_a_chain(self):
        got = cc.read_log(log_text(chain((H[1], 7), (H[0], None))))
        self.assertEqual([c['commit'] for c in got], [H[1], H[0]])
        self.assertEqual(got[0]['group'], 7)
        self.assertIsNone(got[1]['group'])
        self.assertEqual(cc.read_log('commit\tnone\n'), [])
        with self.assertRaises(cc.RigError):
            cc.read_log(log_text([(H[1], H[2], 7), (H[0], None, 5)]))
        with self.assertRaises(cc.RigError):
            cc.read_log('commit\tzz\tnone\t1\t3\n')

    def test_volume(self):
        self.assertEqual(cc.read_volume(f'volume id=ab size=1 block=4096 uploads=true base={H[2]}\n'), H[2])
        self.assertIsNone(cc.read_volume('volume id=ab size=1 block=4096 uploads=false base=none\n'))
        with self.assertRaises(cc.RigError):
            cc.read_volume('volume id=ab\n')
        with self.assertRaises(cc.RigError):
            cc.read_volume('volume base=12\n')

    def test_copied(self):
        self.assertEqual(cc.read_copied(f'ref\tcopied\thead\trig-base\t{H[0]}\n'), H[0])
        with self.assertRaises(cc.RigError):
            cc.read_copied('ref\tthere\trig-base\n')

    def test_status_drain_line(self):
        st = cc.read_status('seconds 2\nupload_state idle\nuploaded 3\n')
        self.assertEqual((st['seconds'], st['upload_state'], st['uploaded']), ('2', 'idle', '3'))

    def test_kill(self):
        self.assertEqual(cc.read_kill('swap:1\t137\thook\n'), ('swap:1', '137', 'hook'))
        with self.assertRaises(cc.RigError):
            cc.read_kill('swap:1\t137\n')

    # The daemon's request log as run 47160429413 wrote it: recv and
    # commit lines name the sectors, an applied line names only the tag.
    LOG = ('1\t9\trecv\t0\twrite\t0\t8\t-\n'
           '2\t9\tapplied\t0\twrite\t-\t-\t-\tad7facb2586fc6e9\n'
           '3\t9\tcommit\t0\twrite\t0\t8\t4096\n'          # one block
           '4\t9\tcommit\t1\twrite\t0\t8\t4096\n'          # the same again
           '5\t9\tcommit\t2\twrite\t4\t8\t4096\n'          # 2 KiB in, across two blocks
           '6\t9\tcommit\t3\tread\t32\t16\t8192\n'         # a read of two blocks
           '7\t9\trecv\t4\twrite\t64\t8\t-\n'              # received, never answered
           '8\t9\tcommit\t5\tdiscard\t16\t16\t0\n'         # two blocks
           '9\t9\tcommit\t6\tflush\t0\t0\t0\n')

    def test_applied_write_blocks_counts_answered_writes_with_repeats(self):
        self.assertEqual(cc.applied_write_blocks(self.LOG), 1 + 1 + 2 + 2)
        with self.assertRaises(cc.RigError):
            cc.applied_write_blocks('1\t9\tcommit\t0\twrite\tx\t8\t0\n')

    def test_an_applied_line_without_sectors_is_not_an_error(self):
        self.assertEqual(cc.applied_write_blocks('1\t9\tapplied\t29\twrite\t-\t-\t-\tab,cd\n'), 0)

    def test_touched_blocks_counts_distinct_blocks_read_or_written(self):
        # Blocks 0 and 1 (writes), 4 and 5 (the read), 2 and 3 (the discard).
        self.assertEqual(cc.touched_blocks(self.LOG), 6)


class Course(unittest.TestCase):
    def test_each_point_as_it_should_go_passes(self):
        for point in ('put:1', 'pending:1', 'swap:1', 'advance:1', 'kill'):
            got = verdicts(cc.judge_course(facts(point)))
            bad = {k: v for k, v in got.items() if v not in ('ok', 'INFO')}
            self.assertEqual(bad, {}, point)
            self.assertEqual(got['head_at_kill'], 'INFO' if point == 'kill' else 'ok', point)

    def test_reads_through_base(self):
        got = verdicts(cc.judge_course(facts('put:1', read_sums={'f1': 'a' * 64, 'f2': 'c' * 64})))
        self.assertEqual(got['reads_through_base'], 'FAILED')
        got = verdicts(cc.judge_course(facts('put:1', read_sums=None)))
        self.assertEqual(got['reads_through_base'], 'FAILED')

    def test_create_base(self):
        for k in ('vol1', 'base_ref'):
            got = verdicts(cc.judge_course(facts('put:1', **{k: H[9]})))
            self.assertEqual(got['create_base'], 'FAILED', k)
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', vol1=None)))['create_base'], 'FAILED')

    def test_killed_at_point(self):
        self.assertEqual(verdicts(cc.judge_course(facts('swap:1', kill=('swap:1', '0', 'hook'))))['killed_at_point'],
                         'FAILED')
        self.assertEqual(verdicts(cc.judge_course(facts('swap:1', kill=('swap:1', '137', 'none'))))['killed_at_point'],
                         'FAILED')
        self.assertEqual(verdicts(cc.judge_course(facts('kill', kill=('kill', '137', 'hook'))))['killed_at_point'],
                         'FAILED')
        with self.assertRaises(cc.RigError):
            cc.judge_course(facts('swap:1', kill=('put:1', '137', 'hook')))

    def test_head_at_kill_before_a_commit_is_the_base(self):
        f = facts('pending:1', kill_head=H[2],
                  kill_log=cc.read_log(log_text(chain((H[2], 12), (H[1], 10), (H[0], 5)))))
        self.assertEqual(verdicts(cc.judge_course(f))['head_at_kill'], 'FAILED')

    def test_head_at_kill_after_a_commit_is_one_onto_the_base(self):
        # Head still the base: the swap did not land.
        f = facts('swap:1', kill_head=H[1], kill_log=cc.read_log(log_text(chain((H[1], 10), (H[0], 5)))))
        self.assertEqual(verdicts(cc.judge_course(f))['head_at_kill'], 'FAILED')
        # Two commits past the base.
        f = facts('advance:1', kill_head=H[3],
                  kill_log=cc.read_log(log_text(chain((H[3], 14), (H[2], 12), (H[1], 10), (H[0], 5)))))
        self.assertEqual(verdicts(cc.judge_course(f))['head_at_kill'], 'FAILED')

    def test_lineage(self):
        # The seed's head is not below head.
        end = cc.read_log(log_text(chain((H[4], 20), (H[3], 15), (H[1], 10), (H[5], 5))))
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', end_log=end)))['lineage'], 'FAILED')
        # The kill's head is not below head: history rewritten.
        end = cc.read_log(log_text(chain((H[4], 20), (H[3], 15), (H[6], 12), (H[1], 10), (H[0], 5))))
        self.assertEqual(verdicts(cc.judge_course(facts('swap:1', end_log=end)))['lineage'], 'FAILED')
        # Nothing above the seed's head.
        end = cc.read_log(log_text(chain((H[0], 5))))
        self.assertEqual(verdicts(cc.judge_course(facts('kill', end_log=end, kill_head=H[0])))['lineage'],
                         'FAILED')
        # A log node B could not read to its end.
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', end_log_rc='4')))['lineage'], 'FAILED')

    def test_cut_not_uploaded_twice(self):
        # The cut committed at the kill uploaded again: a commit of the same group above it.
        end = cc.read_log(log_text(chain((H[4], 20), (H[3], 12), (H[2], 12), (H[1], 10), (H[0], 5))))
        for point in cc.AFTER_COMMIT:
            got = verdicts(cc.judge_course(facts(point, end_log=end, vol4=H[4])))
            self.assertEqual(got['cut_not_uploaded_twice'], 'FAILED', point)
        # Groups that go down.
        end = cc.read_log(log_text(chain((H[4], 9), (H[3], 15), (H[1], 10), (H[0], 5))))
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', end_log=end)))['cut_not_uploaded_twice'], 'FAILED')
        # A commit with no group.
        end = cc.read_log(log_text(chain((H[4], None), (H[3], 15), (H[1], 10), (H[0], 5))))
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', end_log=end)))['cut_not_uploaded_twice'], 'FAILED')

    def test_base_is_head(self):
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', vol4=H[3])))['base_is_head'], 'FAILED')
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', vol4=None)))['base_is_head'], 'FAILED')

    def test_status_lines(self):
        cases = [('bases_advanced', {'upload_bases_advanced': '0'}),
                 ('bases_advanced', {'upload_bases_advanced': ''}),
                 ('delta_only', {'upload_rule': 'whole'}),
                 ('delta_only', {'uploaded': '0'}),
                 ('delta_only', {'uploaded_whole': ''}),
                 ('delta_bound', {'upload_blocks': '501'}),
                 # A whole cut may hold the present blocks (300 read or
                 # written), no more.
                 ('delta_bound', {'uploaded_whole': '1', 'upload_rule': 'whole', 'upload_blocks': '801'}),
                 ('at_rest', {'upload_state': 'no_descent'}),
                 ('at_rest', {'cuts_held': '1'}),
                 ('at_rest', {'upload_checked': 'no_descent'}),
                 ('at_rest', {'upload_eviction': 'stopped'}),
                 ('at_rest', {'upload_eviction': 'not_told'})]
        for key, change in cases:
            end = dict(END)
            end.update(change)
            self.assertEqual(verdicts(cc.judge_course(facts('put:1', end=end)))[key], 'FAILED', change)

    def test_a_whole_cut_of_the_present_blocks_passes(self):
        # Serve 1's first cut in run 47160429413: rule whole, 102 blocks.
        end = dict(END, uploaded_whole='1', upload_rule='whole', upload_blocks='800')
        v = verdicts(cc.judge_course(facts('put:1', end=end)))
        self.assertEqual((v['delta_only'], v['delta_bound']), ('ok', 'ok'))

    def test_delta_bound_after_a_mismatch_is_info(self):
        end = dict(END, upload_blocks='900', upload_mismatches='1')
        self.assertEqual(verdicts(cc.judge_course(facts('kill', end=end)))['delta_bound'], 'INFO')
        end = dict(END)
        del end['upload_blocks']
        self.assertEqual(verdicts(cc.judge_course(facts('kill', end=end)))['delta_bound'], 'ERROR')


class NoDescent(unittest.TestCase):
    def nf(self, **kw):
        f = {'seed_head': H[0], 'base_ref': H[0], 'vol1': H[0], 'seed_sums': dict(SEED_SUMS),
             'read_sums': dict(SEED_SUMS), 'moved': H[7],
             'state': {'upload_state': 'no_descent', 'upload_eviction': 'stopped', 'upload_checked': 'no_descent'},
             'after_head': H[7]}
        f.update(kw)
        return verdicts(cc.judge_nodesc(f))

    def test_as_it_should_go(self):
        got = self.nf()
        self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {})

    def test_failures(self):
        self.assertEqual(self.nf(after_head=H[8])['nodesc_no_commit'], 'FAILED')
        self.assertEqual(self.nf(state={'upload_state': 'idle', 'upload_eviction': 'stopped'})['nodesc_state'],
                         'FAILED')
        self.assertEqual(self.nf(state={'upload_state': 'no_descent', 'upload_eviction': 'allowed'})['nodesc_state'],
                         'FAILED')
        got = self.nf(moved=None)
        self.assertEqual((got['nodesc_moved'], got['nodesc_no_commit']), ('ERROR', 'FAILED'))


class Control(unittest.TestCase):
    def test_caught_only_at_the_snapshot_of_a_whole_pool(self):
        self.assertEqual(cc.judge_control('snapshot', True, True)[0], 'CAUGHT')
        self.assertEqual(cc.judge_control(None, True, True)[0], 'FAILED')
        self.assertEqual(cc.judge_control('import', False, True)[0], 'FAILED')
        self.assertEqual(cc.judge_control('copies', True, False)[0], 'FAILED')
        self.assertEqual(cc.judge_control('snapshot', True, False)[0], 'FAILED')
        self.assertEqual(cc.judge_control('files', True, True)[0], 'FAILED')


class Report(unittest.TestCase):
    def test_exit(self):
        r = cc.Report('t')
        r.put('a', 'ok', '')
        r.put('b', 'CAUGHT', '')
        self.assertEqual(r.rc, 0)
        r.put('c', 'ERROR', '')
        self.assertEqual(r.rc, 2)
        r.put('d', 'FAILED', '')
        self.assertEqual(r.rc, 1)

    def test_courses_and_points(self):
        self.assertEqual(set(cc.COURSES), {'cput', 'cpend', 'cswap', 'cadv', 'ckill', 'cnodesc'})
        self.assertEqual(cc.COURSES['cswap'], 'swap:1')


if __name__ == '__main__':
    unittest.main()
