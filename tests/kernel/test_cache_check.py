#!/usr/bin/env python3
"""Tests of the cache rig's check (cache_check.py): its readers and its
judges on facts made here, each line passed and failed. No kernel.

Run: python3 tests/kernel/test_cache_check.py
"""
import contextlib
import io
import os
import shutil
import sys
import tempfile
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


DEV = 512 << 20
SEED_SUMS = {'f1': 'a' * 64, 'f2': 'b' * 64}
END = {'upload_state': 'idle', 'cuts_held': '0', 'upload_checked': 'matched', 'upload_eviction': 'allowed',
       'upload_bases_advanced': '3', 'uploaded': '3', 'uploaded_whole': '0', 'upload_rule': 'delta',
       'upload_blocks': '100', 'upload_mismatches': '0', 'upload_found_committed': '0', 'upload_zero_blocks': '0'}
# What serve 3 found at its start, by point, as all 15 courses of the
# three jobs on 2cb1a36 found it (the review of #211, B1).
FOUND = {'put:1': ('3', '0'), 'pending:1': ('3', '0'), 'swap:1': ('4', '1'), 'advance:1': ('3', '1'),
         'kill': ('3', '0')}
# Serve 1 at rest before its stop (kill-pre-drain.txt).
PRE = {'seconds': '1', 'upload_state': 'idle', 'cuts_held': '0', 'cut_group': '33', 'pool_group': '33', 'uploaded': '2', 'uploaded_whole': '1',
       'upload_blocks': '90', 'upload_zero_blocks': '0'}


def hook_line(point, head):
    return {'put:1': 'skyzfsd: test hook: after segment PUT 1 landed (k/seg), SIGKILL\n',
            'pending:1': 'skyzfsd: test hook: after pending record 1 (cut 3 of group 9) was synced, before its\n',
            'swap:1': 'skyzfsd: test hook: after the swap of commit 1 (group 9) landed, before its cut\n',
            'advance:1': f'skyzfsd: test hook: after base advance 1 (to {head}) was synced, before its cut\n',
            'kill': ''}[point]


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
    adv, found = FOUND[point]
    f = {'point': point, 'seed_head': seed, 'base_ref': seed, 'vol1': seed, 'vol2': b2, 'vol2_said': None,
         'vol4': H[4], 'kill': (point, '137', 'rig' if point == 'kill' else 'hook'), 'kill_head': kill_head,
         'kill_log': kill_log, 'end_log': cc.read_log(log_text(end)), 'end_log_rc': '0',
         'end': dict(END, upload_bases_advanced=adv, upload_found_committed=found), 'written': 500, 'touched': 300,
         'written_1': 100, 'pre_drain': dict(PRE), 'serve2_log': 'skyzfsd: serving\n' + hook_line(point, kill_head),
         'seed_sums': dict(SEED_SUMS), 'read_sums': dict(SEED_SUMS),
         'kill_row': row_text(kill_head, 9, '1b' * 16), 'end_row': row_text(H[4], 20, '2c' * 16)}
    f.update(kw)
    return f


def row_text(head, number, token, commit=None):
    """node B's `row` as the rig records it: head, the row's cut, its
    commit and its token (`none` for a row of version 2)."""
    return (f'head\t{head}\t{number}\nrow\tuploaded\t{number}\t{number + 30}\nrow_commit\t{commit or head}\n'
            f'row_token\t{token}\n')


def verdicts(lines):
    return {k: v for k, v, _ in lines}


class Readers(unittest.TestCase):
    def test_row_token(self):
        self.assertEqual(cc.row_token(f'head\t{H[0]}\t3\nrow_token\t{"ab" * 16}\n'), 'ab' * 16)
        self.assertEqual(cc.row_token('row_token\tnone\n'), 'none')
        self.assertEqual(cc.row_token(f'head\t{H[0]}\t3\n'), 'missing')
        # A line with a field more is not read as a token.
        got = cc.row_token(f'row_token\t{"ab" * 16}\tx\n')
        self.assertNotEqual(got, 'ab' * 16)
        self.assertIn('ab' * 16, got)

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
        self.assertEqual(cc.applied_write_blocks(self.LOG, DEV), 1 + 1 + 2 + 2)
        with self.assertRaises(cc.RigError):
            cc.applied_write_blocks('1\t9\tcommit\t0\twrite\tx\t8\t0\n', DEV)

    def test_writes_of_one_instance(self):
        log = self.LOG + '10\t11\tcommit\t0\twrite\t0\t16\t8192\n'
        self.assertEqual((cc.applied_write_blocks(log, DEV, '9'), cc.applied_write_blocks(log, DEV, '11'),
                          cc.applied_write_blocks(log, DEV)), (6, 2, 8))

    def test_a_torn_line_past_the_volume_is_the_rigs(self):
        # The review of #211, D2: a commit line cut by a kill, and serve
        # 3's start line appended to it.
        torn = '553839323300\t15645\tcommit\t7\twrite\t0\t553861056026\t15894\tstart\t0\t-\t-\t-\t64\n'
        # The reader alone first, before anything counts blocks (N4).
        with self.assertRaises(cc.RigError):
            cc._committed(self.LOG + torn, DEV)
        for fn in (cc.applied_write_blocks, cc.touched_blocks):
            with self.assertRaises(cc.RigError):
                fn(self.LOG + torn, DEV)
        # The last block of the volume is in it.
        self.assertEqual(cc.touched_blocks(f'1\t9\tcommit\t0\twrite\t{DEV // 512 - 8}\t8\t4096\n', DEV), 1)

    def test_last_cut_group_of_one_instance(self):
        # The cut line as run 51317144922 has it.
        log = (self.LOG + '10\t9\tcut\t48\tflush\trewind\t2\t31\n11\t9\tcut\t58\tflush\trewind\t3\t33\n'
               '12\t11\tcut\t2\tflush\titself\t4\t36\n')
        self.assertEqual((cc.last_cut_group(log, '9'), cc.last_cut_group(log, '11'), cc.last_cut_group(self.LOG, '9')),
                         (33, 36, None))
        with self.assertRaises(cc.RigError):
            cc.last_cut_group('10\t9\tcut\t48\tflush\trewind\t2\n', '9')

    def test_first_instance(self):
        self.assertEqual(cc.first_instance('4242\tadded\n4343\ttaken-over\n'), '4242')
        for bad in ('', 'x\tadded\n'):
            with self.assertRaises(cc.RigError):
                cc.first_instance(bad)

    def test_an_applied_line_without_sectors_is_not_an_error(self):
        self.assertEqual(cc.applied_write_blocks('1\t9\tapplied\t29\twrite\t-\t-\t-\tab,cd\n', DEV), 0)

    def test_touched_blocks_counts_distinct_blocks_read_or_written(self):
        # Blocks 0 and 1 (writes), 4 and 5 (the read), 2 and 3 (the discard).
        self.assertEqual(cc.touched_blocks(self.LOG, DEV), 6)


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
                 # Serve 1's 100 written blocks are not uploaded again
                 # (S6 of the review of #211): 400, no more.
                 ('delta_bound', {'upload_blocks': '401'}),
                 # A whole cut may hold the present blocks (300 read or
                 # written), no more.
                 ('delta_bound', {'uploaded_whole': '1', 'upload_rule': 'whole', 'upload_blocks': '701'}),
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
        end = dict(END, uploaded_whole='1', upload_rule='whole', upload_blocks='700')
        v = verdicts(cc.judge_course(facts('put:1', end=end)))
        self.assertEqual((v['delta_only'], v['delta_bound']), ('ok', 'ok'))
        end = dict(END, upload_blocks='400')
        self.assertEqual(verdicts(cc.judge_course(facts('put:1', end=end)))['delta_bound'], 'ok')

    def test_delta_bound_after_a_mismatch_is_info(self):
        end = dict(END, upload_blocks='900', upload_mismatches='1')
        self.assertEqual(verdicts(cc.judge_course(facts('kill', end=end)))['delta_bound'], 'INFO')
        end = dict(END)
        del end['upload_blocks']
        self.assertEqual(verdicts(cc.judge_course(facts('kill', end=end)))['delta_bound'], 'ERROR')


class FindingsOf211(unittest.TestCase):
    """The review of #211: B1, D1, D3, S1, S2."""

    def test_start_found_tells_each_point(self):
        for point in ('put:1', 'pending:1', 'swap:1', 'advance:1'):
            self.assertEqual(verdicts(cc.judge_course(facts(point)))['start_found'], 'ok', point)
        # ckill: the rig's kill lands before a swap, between a swap and
        # its advance, or after the advance (N6); nothing else.
        for adv, found, want in (('3', '0', 'ok'), ('4', '1', 'ok'), ('3', '1', 'ok'), ('4', '0', 'FAILED'),
                                 ('3', '2', 'FAILED'), ('2', '0', 'FAILED'), ('5', '1', 'FAILED')):
            f = facts('kill')
            f['end'].update(upload_bases_advanced=adv, upload_found_committed=found)
            self.assertEqual(verdicts(cc.judge_course(f))['start_found'], want, (adv, found))
        # B1: a daemon that answered the advance without writing it: the
        # start recovers through the pending record, as at swap:1.
        f = facts('advance:1')
        f['end'].update(upload_bases_advanced='4', upload_found_committed='1')
        v = verdicts(cc.judge_course(f))
        self.assertEqual([k for k, x in v.items() if x == 'FAILED'], ['start_found'])
        for point, adv, found in (('swap:1', '3', '1'), ('swap:1', '4', '0'), ('put:1', '3', '1'),
                                  ('pending:1', '4', '0'), ('advance:1', '3', '0')):
            f = facts(point)
            f['end'].update(upload_bases_advanced=adv, upload_found_committed=found)
            self.assertEqual(verdicts(cc.judge_course(f))['start_found'], 'FAILED', (point, adv, found))
        f = facts('swap:1')
        del f['end']['upload_found_committed']
        self.assertEqual(verdicts(cc.judge_course(f))['start_found'], 'FAILED')

    def test_zero_blocks(self):
        for where in ('pre_drain', 'end'):
            f = facts('put:1')
            f[where]['upload_zero_blocks'] = '8'
            self.assertEqual(verdicts(cc.judge_course(f))['zero_blocks'], 'FAILED', where)
        f = facts('put:1')
        del f['pre_drain']['upload_zero_blocks']
        self.assertEqual(verdicts(cc.judge_course(f))['zero_blocks'], 'INFO')

    def test_serve1_bound(self):
        f = facts('put:1', written_1=89)
        self.assertEqual(verdicts(cc.judge_course(f))['delta_bound_serve1'], 'FAILED')
        f = facts('put:1', written_1=90)
        self.assertEqual(verdicts(cc.judge_course(f))['delta_bound_serve1'], 'ok')
        # Judged with no whole cut too: delta cuts hold written blocks (N6).
        f = facts('put:1', written_1=10)
        f['pre_drain']['uploaded_whole'] = '0'
        self.assertEqual(verdicts(cc.judge_course(f))['delta_bound_serve1'], 'FAILED')
        f['pre_drain']['upload_blocks'] = '10'
        self.assertEqual(verdicts(cc.judge_course(f))['delta_bound_serve1'], 'ok')
        f = facts('put:1')
        del f['pre_drain']['upload_blocks']
        self.assertEqual(verdicts(cc.judge_course(f))['delta_bound_serve1'], 'ERROR')

    def test_handover(self):
        # What the drain waits for, and not its time (N1, N2).
        for change in ({}, {'seconds': '305'}, {'seconds': ''}):
            self.assertEqual(cc.judge_handover(dict(PRE, **change), 33)[1], 'ok', change)
        for change in ({'upload_state': 'uploading'}, {'cuts_held': '1'}, {'cuts_held': ''}):
            self.assertEqual(cc.judge_handover(dict(PRE, **change), 33)[1], 'FAILED', change)

    def test_a_handover_that_does_not_count_the_pools_last_group(self):
        # The daemon made no cut of the last group that wrote, or did not
        # say one: a verdict on it, whatever the log says.
        for change in ({'cut_group': '31'}, {'cut_group': 'none'}):
            for logged in (31, 33, None):
                got = cc.judge_handover(dict(PRE, **change), logged)
                self.assertEqual(got[1], 'FAILED', (change, logged))
                self.assertIn('33', got[2])
        self.assertEqual(cc.judge_handover({k: v for k, v in PRE.items() if k != 'cut_group'}, 33)[1], 'FAILED')
        # The recording names no such group: the rig's.
        self.assertEqual(cc.judge_handover({k: v for k, v in PRE.items() if k != 'pool_group'}, 33)[1], 'ERROR')

    def test_a_cut_after_the_rest_is_the_rigs(self):
        # Run 51317144922: at rest at group 31 by its status, and the
        # request log has serve 1's cut of group 33. No verdict rests on
        # a kill that landed on a cut serve 1 left held.
        got = cc.judge_handover(dict(PRE, cut_group='31', pool_group='31'), 33)
        self.assertEqual(got[1], 'ERROR')
        lines = cc.judge_course(facts('swap:1', vol2=None, vol2_said='no base'))
        v = verdicts(cc.rest_on_handover(got, lines))
        self.assertEqual({k: v[k] for k in cc.RESTS_ON_HANDOVER},
                         {k: 'ERROR' if k == 'head_at_kill' else 'INFO' for k in cc.RESTS_ON_HANDOVER})
        # A log with no cut of serve 1's cannot show it: the rig's too.
        self.assertEqual(cc.judge_handover(PRE, None)[1], 'ERROR')
        # Nor can one whose last cut is older than the one the status counts.
        self.assertEqual(cc.judge_handover(PRE, 31)[1], 'ERROR')

    def test_lines_that_rest_on_a_failed_handover_are_info(self):
        bad = cc.judge_handover(dict(PRE, cuts_held='1'), 33)
        f = facts('advance:1', serve2_log='skyzfsd: serving\n', vol2=None, vol2_said='no base')
        f['end'].update(upload_bases_advanced='4', upload_blocks='9999')
        lines = cc.judge_course(f)
        v = verdicts(lines)
        self.assertEqual((v['killed_at_point'], v['start_found'], v['delta_bound'], v['head_at_kill']),
                         ('FAILED', 'FAILED', 'FAILED', 'ERROR'))
        got = verdicts(cc.rest_on_handover(bad, lines))
        self.assertEqual({k for k, x in got.items() if x == 'INFO'} - {'zero_blocks'},
                         set(cc.RESTS_ON_HANDOVER) - {'head_at_kill'})
        # The rig's own error stays; the other lines are judged as before.
        self.assertEqual(got['head_at_kill'], 'ERROR')
        self.assertEqual({k: x for k, x in got.items() if k not in cc.RESTS_ON_HANDOVER},
                         {k: x for k, x in v.items() if k not in cc.RESTS_ON_HANDOVER})
        self.assertEqual(cc.rest_on_handover(cc.judge_handover(PRE, 33), lines), lines)

    def test_the_hooks_own_line(self):
        for point in ('put:1', 'pending:1', 'swap:1', 'advance:1'):
            v = verdicts(cc.judge_course(facts(point, serve2_log='skyzfsd: serving\n')))
            self.assertEqual(v['killed_at_point'], 'FAILED', point)
            other = 'swap:1' if point != 'swap:1' else 'put:1'
            v = verdicts(cc.judge_course(facts(point, serve2_log=hook_line(other, H[2]))))
            self.assertEqual(v['killed_at_point'], 'FAILED', (point, other))
        # The advance names a commit that is not the head at the kill.
        v = verdicts(cc.judge_course(facts('advance:1', serve2_log=hook_line('advance:1', H[9]))))
        self.assertEqual(v['killed_at_point'], 'FAILED')
        # ckill has no hook and no line.
        self.assertEqual(verdicts(cc.judge_course(facts('kill')))['killed_at_point'], 'ok')

    def test_no_base_from_serve_2_is_the_rigs_and_the_rest_is_judged(self):
        v = verdicts(cc.judge_course(facts('swap:1', vol2=None, vol2_said='no base= in skyzfsd volume\'s answer')))
        self.assertEqual(v['head_at_kill'], 'ERROR')
        self.assertEqual({k for k, x in v.items() if x != 'ok'}, {'head_at_kill'})

    def test_compare_sums_counts_extra_files(self):
        ok, d = cc.compare_sums(SEED_SUMS, dict(SEED_SUMS, f3='c' * 64))
        self.assertFalse(ok)
        self.assertIn('1 extra', d)


class KillRows(unittest.TestCase):
    """kill_row_v3 and end_row_v3 (#218's review S4, its next look S5):
    the kill courses' rows at the kill and at the end are of version 3."""

    def test_each_point_reads_two_rows_of_version_3(self):
        for point in FOUND:
            v = verdicts(cc.judge_course(facts(point)))
            self.assertEqual((v['kill_row_v3'], v['end_row_v3']), ('ok', 'ok'), point)

    def test_each_row(self):
        for key, fact, head in (('kill_row_v3', 'kill_row', H[2]), ('end_row_v3', 'end_row', H[4])):
            for tok, want in (('none', 'FAILED'), ('missing', 'ERROR'), ('0a' * 15, 'ERROR')):
                text = row_text(head, 9, tok) if tok != 'missing' else f'head\t{head}\t9\n'
                v = verdicts(cc.judge_course(facts('swap:1', **{fact: text})))
                self.assertEqual(v[key], want, (key, tok))
                other = 'end_row_v3' if key == 'kill_row_v3' else 'kill_row_v3'
                self.assertEqual(v[other], 'ok', (key, tok))
            # Still the seed's: C committed nothing (course_uploads
            # says so) is ERROR, else FAILED.
            seed = row_text(H[0], 3, 'none')
            self.assertEqual(verdicts(cc.judge_course(facts('swap:1', uploads_said=True, **{fact: seed})))[key],
                             'ERROR')
            self.assertEqual(verdicts(cc.judge_course(facts('swap:1', **{fact: seed})))[key], 'FAILED')

    def test_a_row_not_of_version_3_is_failed_whatever_its_commit(self):
        """#220's third look, D1: node B prints row_token none and
        row_commit none for a row of version 1, `row none` and an
        unreadable row; each is a verdict, not the rig's error."""
        for key, fact, head in (('kill_row_v3', 'kill_row', H[2]), ('end_row_v3', 'end_row', H[4])):
            for text in (f'head\t{head}\t9\nrow\tuploaded\t9\t39\nrow_commit\tnone\nrow_token\tnone\n',
                         f'head\t{head}\t9\nrow\tnone\nrow_commit\tnone\nrow_token\tnone\n',
                         f'head\t{head}\t9\nrow\tunreadable\t0a0b\nrow_commit\tnone\nrow_token\tnone\n'):
                v = verdicts(cc.judge_course(facts('swap:1', **{fact: text})))
                self.assertEqual(v[key], 'FAILED', (key, text))
        self.assertEqual(cc.read_row_commit('row_commit\tnone\n'), 'missing')
        self.assertEqual(cc.read_row_commit('row_commit\t' + 'g' * 64 + '\n'), 'missing')
        self.assertEqual(cc.read_row_commit('row_commit\t' + H[3][:63] + '\n'), 'missing')

    def test_the_row_must_be_heads(self):
        """#220's review, P2: a token counts only on a row whose commit
        is the head read with it. No commit can land between node B's
        reads at the kill (serve 2 has ended) or at the end (serve 3 at
        rest, two equal reads), so another commit is FAILED."""
        for key, fact, head in (('kill_row_v3', 'kill_row', H[2]), ('end_row_v3', 'end_row', H[4])):
            tok = '0a' * 16
            for text, want in (
                    (f'head\tnone\nrow\tuploaded\t9\t39\nrow_commit\t{head}\nrow_token\t{tok}\n', 'FAILED'),
                    (row_text(head, 9, tok, commit=H[0]), 'FAILED'),
                    (row_text(head, 9, tok, commit=H[6]), 'FAILED'),
                    (f'head\t{head}\t9\nrow\tuploaded\t9\t39\nrow_token\t{tok}\n', 'ERROR')):
                v = verdicts(cc.judge_course(facts('swap:1', **{fact: text})))
                self.assertEqual(v[key], want, (key, text))
            self.assertIn(cc.short(head), dict((k, x) for k, _, x in cc.judge_course(facts('swap:1')))[key])

    def test_the_token_is_in_the_line(self):
        d = {k: x for k, _, x in cc.judge_course(facts('swap:1'))}
        self.assertIn('1b' * 16, d['kill_row_v3'])
        self.assertIn('2c' * 16, d['end_row_v3'])


class Seen:
    def __init__(self, failed=None):
        self._failed, self.hung = failed, None

    def ok(self, stage):
        return self._failed is None or stage != self._failed

    def failed(self):
        return self._failed

    def text(self):
        return f'failed at {self._failed}' if self._failed else 'every stage passed'


class StubNodeB:
    """node B: head passes; rig-base fails at the snapshot unless told."""

    def __init__(self, head=None, base='snapshot'):
        self.head, self.base = head, base

    def verify(self, vol, ref, snap, want, damaged=False, userland_first=True):
        return Seen(self.head if ref == 'head' else self.base)


class Main(unittest.TestCase):
    """main() on a course's directory, with node B stubbed (S5)."""

    def setUp(self):
        self.rdir = tempfile.mkdtemp()
        self.c = os.path.join(self.rdir, 'c')
        os.mkdir(self.c)
        sums = ''.join(f'{v}  {k}\n' for k, v in SEED_SUMS.items())
        files = {'c/seed-snap.txt': 's9\n', 'c/seed-read.sha256': sums, 'c/seed-row.txt': f'head\t{H[0]}\t3\n',
                 'c/base-ref.txt': f'ref\tcopied\thead\trig-base\t{H[0]}\n', 'snap-s9.sha256': sums,
                 'c/volume-1.txt': f'volume base={H[0]}\n', 'c/volume-2.txt': f'volume base={H[1]}\n',
                 'c/volume-4.txt': f'volume base={H[4]}\n', 'c/kill.tsv': 'swap:1\t137\thook\n',
                 'c/kill-row.txt': f'head\t{H[2]}\t9\nrow\tuploaded\t9\t52\nrow_commit\t{H[2]}\n'
                                   f'row_token\t{"1b" * 16}\n',
                 'c/end-row.txt': f'head\t{H[4]}\t20\nrow\tuploaded\t20\t71\nrow_commit\t{H[4]}\n'
                                  f'row_token\t{"2c" * 16}\n',
                 'c/kill-log.txt': log_text(chain((H[2], 12), (H[1], 10), (H[0], 5))),
                 'c/end-log.txt': log_text(chain((H[4], 20), (H[3], 15), (H[2], 12), (H[1], 10), (H[0], 5))),
                 'c/end-log.txt.rc': '0\n',
                 'c/end-status.txt': 'seconds 1\n' + ''.join(f'{k} {v}\n' for k, v in dict(
                     END, upload_bases_advanced='4', upload_found_committed='1').items()),
                 'c/kill-pre-drain.txt': ''.join(f'{k} {v}\n' for k, v in PRE.items()),
                 'c/serve-2.log': hook_line('swap:1', H[2]), 'instances.tsv': '9\tadded\n11\ttaken-over\n',
                 # Serve 1 (pid 9) wrote 300 blocks, the later instances
                 # (11) 900: serve 1's bound and serve 3's are each
                 # instance's own (N3 and S6 of the review of #211).
                 'requests.tsv': ''.join(f'{k}\t{9 if k < 10 else 11}\tcommit\t{k}\twrite\t{8 * k}\t{8 * 30}\t0\n'
                                         for k in range(40))
                 + '40\t9\tcut\t9\tflush\trewind\t3\t33\n41\t11\tcut\t9\tflush\titself\t4\t36\n',
                 'c/cend.sha256': sums, 'c/verdicts.tsv': ''}
        for fn, data in files.items():
            with open(os.path.join(self.rdir, fn), 'w') as fh:
                fh.write(data)

    def tearDown(self):
        shutil.rmtree(self.rdir)

    def run_main(self, node=None, name='cswap'):
        argv = sys.argv
        sys.argv = ['cache_check.py', name, self.rdir, '-', '-', str(DEV)]
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                rc = cc.main(lambda rdir: node or StubNodeB())
        finally:
            sys.argv = argv
        with open(os.path.join(self.rdir, 'results.tsv')) as fh:
            lines = {ln.split('\t')[0]: ln.split('\t')[1] for ln in fh.read().splitlines()}
        os.unlink(os.path.join(self.rdir, 'results.tsv'))
        return rc, lines

    def test_as_it_should_go(self):
        rc, v = self.run_main()
        self.assertEqual(rc, 0, v)
        self.assertEqual(v['nodeb_head'], 'ok')
        self.assertEqual(v['ctl_whole_base'], 'CAUGHT')
        self.assertEqual(v['handover'], 'ok')

    def put(self, fn, d):
        with open(os.path.join(self.c, fn), 'w') as fh:
            fh.write(''.join(f'{k} {x}\n' for k, x in d.items()))

    def test_the_rows_are_read_from_their_files(self):
        rc, v = self.run_main()
        self.assertEqual((rc, v['kill_row_v3'], v['end_row_v3']), (0, 'ok', 'ok'))
        with open(os.path.join(self.c, 'kill-row.txt'), 'w') as fh:
            fh.write(row_text(H[2], 9, 'none'))
        rc, v = self.run_main()
        self.assertEqual((rc, v['kill_row_v3'], v['end_row_v3']), (1, 'FAILED', 'ok'))
        with open(os.path.join(self.c, 'end-row.txt'), 'w') as fh:
            fh.write(f'head\t{H[4]}\t20\n')
        rc, v = self.run_main()
        self.assertEqual((v['kill_row_v3'], v['end_row_v3']), ('FAILED', 'ERROR'))

    def test_a_row_still_the_seeds_rests_on_the_uploads_verdict(self):
        with open(os.path.join(self.c, 'end-row.txt'), 'w') as fh:
            fh.write(row_text(H[0], 3, 'none'))
        rc, v = self.run_main()
        self.assertEqual((rc, v['end_row_v3']), (1, 'FAILED'))
        with open(os.path.join(self.c, 'verdicts.tsv'), 'w') as fh:
            fh.write('uploads\tserve 1 of the cache volume uploaded no cut in 300 s\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['course_uploads'], v['end_row_v3']), (1, 'FAILED', 'ERROR'))

    def test_each_bound_counts_its_own_instances(self):
        # Serve 1: at most pid 9's 300 blocks.
        self.put('kill-pre-drain.txt', dict(PRE, upload_blocks='300'))
        self.assertEqual(self.run_main()[1]['delta_bound_serve1'], 'ok')
        self.put('kill-pre-drain.txt', dict(PRE, upload_blocks='301'))
        rc, v = self.run_main()
        self.assertEqual((rc, v['delta_bound_serve1']), (1, 'FAILED'))
        # Serve 3: at most the later instances' 900.
        end = dict(END, upload_bases_advanced='4', upload_found_committed='1')
        self.put('end-status.txt', dict(end, upload_blocks='900'))
        self.assertEqual(self.run_main()[1]['delta_bound'], 'ok')
        self.put('end-status.txt', dict(end, upload_blocks='901'))
        rc, v = self.run_main()
        self.assertEqual((rc, v['delta_bound']), (1, 'FAILED'))

    def test_node_b_failing_on_head_is_a_verdict(self):
        rc, v = self.run_main(StubNodeB(head='copies'))
        self.assertEqual((rc, v['nodeb_head']), (1, 'FAILED'))
        rc, v = self.run_main(StubNodeB(base=None))
        self.assertEqual((rc, v['ctl_whole_base']), (1, 'FAILED'))

    def test_a_course_verdict_is_failed(self):
        with open(os.path.join(self.c, 'verdicts.tsv'), 'w') as fh:
            fh.write('daemon_stopped\tserve 3 ended 1\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['course_daemon_stopped']), (1, 'FAILED'))

    def test_a_missing_file_is_the_rigs(self):
        os.unlink(os.path.join(self.c, 'kill-pre-drain.txt'))
        rc, v = self.run_main()
        self.assertEqual((rc, v['rig_error']), (2, 'ERROR'))

    def test_a_missing_base_from_serve_2_leaves_the_rest_judged(self):
        os.unlink(os.path.join(self.c, 'volume-2.txt'))
        rc, v = self.run_main()
        self.assertEqual((rc, v['head_at_kill'], v['nodeb_head']), (2, 'ERROR', 'ok'))

    def test_a_handover_not_at_rest_is_a_verdict_and_what_rests_on_it_info(self):
        self.put('kill-pre-drain.txt', dict(PRE, cuts_held='1'))
        with open(os.path.join(self.c, 'serve-2.log'), 'w') as fh:
            fh.write('skyzfsd: serving\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['handover'], v['killed_at_point'], v['start_found']), (1, 'FAILED', 'INFO', 'INFO'))
        self.assertEqual(v['nodeb_head'], 'ok')

    def test_a_cut_after_the_rest_is_read_from_the_log(self):
        with open(os.path.join(self.rdir, 'requests.tsv'), 'a') as fh:
            fh.write('42\t9\tcut\t10\tflush\trewind\t4\t36\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['handover'], v['killed_at_point']), (2, 'ERROR', 'INFO'))

    def test_a_log_that_ends_before_the_cut_the_status_counts_is_the_rigs(self):
        # The daemon ends a handle's record at a write error (record.rs,
        # Lines::line) and serves on: a cut after that is in no line.
        p = os.path.join(self.rdir, 'requests.tsv')
        with open(p) as fh:
            log = fh.read()
        short = log.replace('\trewind\t3\t33\n', '\trewind\t2\t31\n')
        self.assertNotEqual(short, log)
        with open(p, 'w') as fh:
            fh.write(short)
        rc, v = self.run_main()
        self.assertEqual((rc, v['handover']), (2, 'ERROR'))
        self.assertEqual({k: v[k] for k in cc.RESTS_ON_HANDOVER}, {k: 'INFO' for k in cc.RESTS_ON_HANDOVER})

    def test_a_torn_request_log_is_the_rigs(self):
        torn = '553839323300\t15645\tcommit\t7\twrite\t0\t553861056026\t15894\tstart\t0\n'
        with open(os.path.join(self.rdir, 'requests.tsv')) as fh:
            log = fh.read()
        # The reader alone first, before anything counts blocks (N4).
        with self.assertRaises(cc.RigError):
            cc._committed(log + torn, DEV)
        with open(os.path.join(self.rdir, 'requests.tsv'), 'a') as fh:
            fh.write(torn)
        rc, v = self.run_main()
        self.assertEqual((rc, v['rig_error']), (2, 'ERROR'))

    def test_not_a_course(self):
        self.assertEqual(self.run_main(name='cnone')[0], 2)


class NoDescent(unittest.TestCase):
    def nf(self, **kw):
        f = {'seed_head': H[0], 'base_ref': H[0], 'vol1': H[0], 'seed_sums': dict(SEED_SUMS),
             'read_sums': dict(SEED_SUMS), 'moved': H[7], 'row_commit': H[7], 'c_row_token': '0a' * 16,
             'c_row_head': H[5], 'c_row_commit': H[5], 'seed_row_token': 'none', 'seed_row_cut': True,
             'state': {'upload_state': 'no_descent', 'upload_eviction': 'stopped', 'upload_checked': 'no_descent'},
             'after_head': H[7]}
        f.update(kw)
        return verdicts(cc.judge_nodesc(f))

    def details(self, **kw):
        f = {'seed_head': H[0], 'base_ref': H[0], 'vol1': H[0], 'seed_sums': dict(SEED_SUMS),
             'read_sums': dict(SEED_SUMS), 'moved': H[7], 'row_commit': H[7], 'c_row_token': '0a' * 16,
             'c_row_head': H[5], 'c_row_commit': H[5], 'seed_row_token': 'none', 'seed_row_cut': True,
             'state': {'upload_state': 'no_descent', 'upload_eviction': 'stopped', 'upload_checked': 'no_descent'},
             'after_head': H[7]}
        f.update(kw)
        return {k: d for k, _, d in cc.judge_nodesc(f)}

    def test_as_it_should_go(self):
        got = self.nf()
        self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {'ctl_row_v2': 'CAUGHT'})

    def test_failures(self):
        self.assertEqual(self.nf(after_head=H[8])['nodesc_no_commit'], 'FAILED')
        self.assertEqual(self.nf(state={'upload_state': 'idle', 'upload_eviction': 'stopped'})['nodesc_state'],
                         'FAILED')
        self.assertEqual(self.nf(state={'upload_state': 'no_descent', 'upload_eviction': 'allowed'})['nodesc_state'],
                         'FAILED')
        # No commit of node B's: the rig's error, not a verdict (D3), and
        # the state is not judged, as nothing was put before the volume
        # to refuse (N7).
        for st in ({'upload_state': 'idle', 'upload_eviction': 'allowed'},
                   {'upload_state': 'no_descent', 'upload_eviction': 'stopped'}):
            got = self.nf(moved=None, state=st)
            self.assertEqual((got['nodesc_moved'], got['nodesc_state'], got['nodesc_no_commit']),
                             ('ERROR', 'INFO', 'ERROR'), st)
        # The row not on node B's commit: the course cannot tell exact
        # descent from the walk (S3).
        for rc in (None, H[6]):
            got = self.nf(row_commit=rc)
            self.assertEqual((got['nodesc_moved'], got['nodesc_no_commit']), ('ERROR', 'ok'))

    def test_c_row_must_be_heads(self):
        """#220's review, P2. C still serves when node B reads its row,
        so a row of another commit is no evidence (ERROR); no head is
        FAILED."""
        self.assertEqual(self.nf(c_row_commit=H[6])['nodesc_row_v3'], 'ERROR')
        self.assertIn('no evidence', self.details(c_row_commit=H[6])['nodesc_row_v3'])
        self.assertEqual(self.nf(c_row_head=None)['nodesc_row_v3'], 'FAILED')
        self.assertEqual(self.nf(c_row_commit='missing')['nodesc_row_v3'], 'ERROR')

    def test_c_row_must_be_of_version_3(self):
        """A cache volume's own row names a token (version 3, #212):
        none is a verdict, no line at all the rig's error."""
        self.assertEqual(self.nf(c_row_token='none')['nodesc_row_v3'], 'FAILED')
        self.assertEqual(self.nf(c_row_token='missing')['nodesc_row_v3'], 'ERROR')
        self.assertEqual(self.nf(c_row_token='0a' * 15)['nodesc_row_v3'], 'ERROR')

    def test_the_ok_line_names_the_rows_own_token(self):
        """#218 review S1: the token in the line is the row's, read whole."""
        self.assertEqual(self.nf()['nodesc_row_v3'], 'ok')
        tok = '0123456789abcdef' * 2
        self.assertIn(tok, self.details(c_row_token=tok)['nodesc_row_v3'])

    def test_a_missing_and_a_malformed_token_line_say_which(self):
        """#218 review N2."""
        self.assertIn('no row_token line', self.details(c_row_token='missing')['nodesc_row_v3'])
        bad = self.details(c_row_token='0a' * 15)['nodesc_row_v3']
        self.assertIn('not 32 hex digits', bad)
        self.assertIn('0a' * 15, bad)

    def test_the_seeds_row_is_not_cs_to_judge(self):
        """#218 review S3: when C committed nothing, the row node B read
        is still the seed's (version 2): no verdict on C's writer."""
        got = self.nf(c_row_head=H[0], c_row_token='none', uploads_said=True)
        self.assertEqual(got['nodesc_row_v3'], 'ERROR')
        self.assertIn('still the seed', self.details(c_row_head=H[0], uploads_said=True)['nodesc_row_v3'])
        # With no `uploads` verdict the course saw C upload: an upload
        # counted whose commit is not head is the daemon's (#218's next
        # look, S7).
        self.assertEqual(self.nf(c_row_head=H[0], c_row_token='none')['nodesc_row_v3'], 'FAILED')

    def test_control_the_seeds_row_reads_no_token(self):
        """#218 review S1: on rows the daemon wrote, the check tells
        version 2 (an ordinary volume's) from version 3."""
        self.assertEqual(self.nf()['ctl_row_v2'], 'CAUGHT')
        self.assertEqual(self.nf(seed_row_token='ab' * 16)['ctl_row_v2'], 'FAILED')
        self.assertEqual(self.nf(seed_row_token='missing')['ctl_row_v2'], 'ERROR')
        self.assertEqual(self.nf(seed_row_token='ab' * 17)['ctl_row_v2'], 'ERROR')
        # A seed row that names no cut and commit (row none, unreadable,
        # version 1) reads row_token none too: not the control (#218's
        # next look, S6).
        self.assertEqual(self.nf(seed_row_cut=False)['ctl_row_v2'], 'ERROR')

    def test_a_seed_row_names_a_cut_and_a_commit(self):
        self.assertTrue(cc.row_names_cut(row_text(H[0], 3, 'none')))
        for text in ('row\tnone\nrow_commit\tnone\nrow_token\tnone\n',
                     'row\tunreadable\t0a0b\nrow_commit\tnone\nrow_token\tnone\n',
                     f'head\t{H[0]}\t3\nrow\tuploaded\t3\t40\nrow_commit\tnone\nrow_token\tnone\n',
                     f'head\t{H[0]}\t3\nrow\tuploaded\tx\t40\nrow_commit\t{H[0]}\nrow_token\tnone\n',
                     f'head\t{H[0]}\t3\nrow_commit\t{H[0]}\nrow_token\tnone\n'):
            self.assertFalse(cc.row_names_cut(text), text)


class NoDescentMain(unittest.TestCase):
    """main() on a cnodesc directory: the token is read from the files
    (#218 review S1)."""

    TOKEN = 'f892e68cb9b996a672978bae8e964193'

    def setUp(self):
        self.rdir = tempfile.mkdtemp()
        self.c = os.path.join(self.rdir, 'c')
        os.mkdir(self.c)
        sums = ''.join(f'{v}  {k}\n' for k, v in SEED_SUMS.items())
        files = {'c/seed-snap.txt': 's9\n', 'c/seed-read.sha256': sums, 'snap-s9.sha256': sums,
                 'c/seed-row.txt': f'head\t{H[0]}\t3\nrow\tuploaded\t3\t40\nrow_commit\t{H[0]}\nrow_token\tnone\n',
                 'c/base-ref.txt': f'ref\tcopied\thead\trig-base\t{H[0]}\n',
                 'c/volume-1.txt': f'volume base={H[0]}\n',
                 'c/nodesc-row.txt': f'head\t{H[5]}\t11\nrow_commit\t{H[5]}\nrow_token\t{self.TOKEN}\n',
                 'c/moved.txt': f'head\t{H[7]}\n', 'c/rowset.txt': f'row_commit\t{H[7]}\n',
                 'c/nodesc-status.txt': 'upload_state no_descent\nupload_eviction stopped\n',
                 'c/row-after.txt': f'head\t{H[7]}\t12\n', 'c/verdicts.tsv': ''}
        for fn, data in files.items():
            with open(os.path.join(self.rdir, fn), 'w') as fh:
                fh.write(data)

    def tearDown(self):
        shutil.rmtree(self.rdir)

    def run_main(self):
        argv = sys.argv
        sys.argv = ['cache_check.py', 'cnodesc', self.rdir, '-', '-', str(DEV)]
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                rc = cc.main(lambda rdir: StubNodeB())
        finally:
            sys.argv = argv
        with open(os.path.join(self.rdir, 'results.tsv')) as fh:
            lines = {ln.split('\t')[0]: ln.split('\t')[1:] for ln in fh.read().splitlines()}
        return rc, lines

    def write(self, fn, data):
        with open(os.path.join(self.c, fn), 'w') as fh:
            fh.write(data)

    def test_as_it_should_go(self):
        rc, v = self.run_main()
        self.assertEqual(rc, 0, v)
        self.assertEqual(v['nodesc_row_v3'][0], 'ok')
        self.assertIn(self.TOKEN, v['nodesc_row_v3'][1])
        self.assertEqual(v['ctl_row_v2'][0], 'CAUGHT')

    def test_a_row_of_version_2(self):
        self.write('nodesc-row.txt', f'head\t{H[5]}\t11\nrow_commit\t{H[5]}\nrow_token\tnone\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['nodesc_row_v3'][0]), (1, 'FAILED'))

    def test_a_row_of_version_1_or_2(self):
        """#220's third look, D1: row_token none is FAILED at nodesc,
        with row_commit none (version 1) and with head's own commit
        (version 2). A row that names no cut ends the course before
        node B's commit (#220's review, D2), so it is not given here
        (#226's review, N2)."""
        for text in (f'head\t{H[5]}\t11\nrow\tuploaded\t11\t40\nrow_commit\tnone\nrow_token\tnone\n',
                     f'head\t{H[5]}\t11\nrow\tuploaded\t11\t40\nrow_commit\t{H[5]}\nrow_token\tnone\n'):
            self.write('nodesc-row.txt', text)
            rc, v = self.run_main()
            self.assertEqual((rc, v['nodesc_row_v3'][0]), (1, 'FAILED'), text)

    def test_the_rows_commit_is_read_from_its_own_line(self):
        """#220's third look, S2: the file's row_commit, not its head,
        is what nodesc_row_v3 holds against head."""
        self.write('nodesc-row.txt', f'head\t{H[5]}\t11\nrow_commit\t{H[6]}\nrow_token\t{self.TOKEN}\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['nodesc_row_v3'][0]), (2, 'ERROR'), v)
        self.assertIn('no evidence', v['nodesc_row_v3'][1])

    def test_the_seeds_row_with_a_token(self):
        self.write('seed-row.txt', f'head\t{H[0]}\t3\nrow_token\t{self.TOKEN}\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['ctl_row_v2'][0]), (1, 'FAILED'))

    def test_a_seed_row_with_no_cut_is_not_the_control(self):
        """#218's next look, S6: node B prints row_token none for a row
        that is none, unreadable or of version 1 too."""
        for text in ('row\tnone\nrow_commit\tnone\nrow_token\tnone\n',
                     'row\tunreadable\t0a0b\nrow_commit\tnone\nrow_token\tnone\n',
                     f'head\t{H[0]}\t3\nrow\tuploaded\t3\t40\nrow_commit\tnone\nrow_token\tnone\n'):
            self.write('seed-row.txt', f'head\t{H[0]}\t3\n' + text if not text.startswith('head') else text)
            rc, v = self.run_main()
            self.assertEqual((rc, v['ctl_row_v2'][0]), (2, 'ERROR'), text)

    def test_cs_row_still_the_seeds(self):
        """#218's next look, S7: the row read before node B's commit is
        the seed's. With the course's `uploads` verdict, C committed
        nothing: ERROR beside course_uploads FAILED. Without it, FAILED."""
        with open(os.path.join(self.c, 'seed-row.txt')) as fh:
            seed = fh.read()
        self.write('nodesc-row.txt', seed)
        rc, v = self.run_main()
        self.assertEqual((rc, v['nodesc_row_v3'][0]), (1, 'FAILED'))
        self.write('verdicts.tsv', 'uploads\tthe cache volume uploaded no cut in 300 s with a writer on the pool\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['course_uploads'][0], v['nodesc_row_v3'][0]), (1, 'FAILED', 'ERROR'))


class NoDescentMainOf211(unittest.TestCase):
    """main() on a cnodesc directory (N3 of the review of #211): the
    row's commit is read from rowset.txt, not taken from moved.txt. The
    rows hold the lines #218's check reads too (C's row of version 3,
    the seed's of version 2), so that the class holds after either
    pull request merges (the review of #219, D4)."""

    def setUp(self):
        self.rdir = tempfile.mkdtemp()
        self.c = os.path.join(self.rdir, 'c')
        os.mkdir(self.c)
        sums = ''.join(f'{v}  {k}\n' for k, v in SEED_SUMS.items())
        files = {'c/seed-snap.txt': 's9\n', 'c/seed-read.sha256': sums,
                 'c/seed-row.txt': f'head\t{H[0]}\t3\nrow\tuploaded\t3\t40\nrow_commit\t{H[0]}\nrow_token\tnone\n',
                 'c/nodesc-row.txt': f'head\t{H[7]}\t4\nrow_commit\t{H[7]}\nrow_token\t{"0a" * 16}\n',
                 'c/base-ref.txt': f'ref\tcopied\thead\trig-base\t{H[0]}\n', 'snap-s9.sha256': sums,
                 'c/volume-1.txt': f'volume base={H[0]}\n', 'c/moved.txt': f'head\t{H[7]}\n',
                 'c/rowset.txt': f'row_commit\t{H[7]}\n', 'c/row-after.txt': f'head\t{H[7]}\t4\n',
                 'c/nodesc-status.txt': 'upload_state no_descent\nupload_eviction stopped\n'
                                        'upload_checked no_descent\n',
                 'c/verdicts.tsv': ''}
        for fn, data in files.items():
            with open(os.path.join(self.rdir, fn), 'w') as fh:
                fh.write(data)

    def tearDown(self):
        shutil.rmtree(self.rdir)

    def run_main(self):
        argv = sys.argv
        sys.argv = ['cache_check.py', 'cnodesc', self.rdir, '-', '-', str(DEV)]
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                rc = cc.main(lambda rdir: StubNodeB())
        finally:
            sys.argv = argv
        with open(os.path.join(self.rdir, 'results.tsv')) as fh:
            lines = {ln.split('\t')[0]: ln.split('\t')[1] for ln in fh.read().splitlines()}
        os.unlink(os.path.join(self.rdir, 'results.tsv'))
        return rc, lines

    def test_as_it_should_go(self):
        rc, v = self.run_main()
        self.assertEqual(rc, 0, v)
        self.assertEqual((v['nodesc_moved'], v['nodesc_state'], v['nodesc_no_commit']), ('ok', 'ok', 'ok'))

    def test_a_row_on_another_commit_than_node_bs(self):
        with open(os.path.join(self.c, 'rowset.txt'), 'w') as fh:
            fh.write(f'row_commit\t{H[6]}\n')
        rc, v = self.run_main()
        self.assertEqual((rc, v['nodesc_moved']), (2, 'ERROR'))
        os.unlink(os.path.join(self.c, 'rowset.txt'))
        rc, v = self.run_main()
        self.assertEqual((rc, v['nodesc_moved']), (2, 'ERROR'))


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


class StartFoundAbandoned(unittest.TestCase):
    """swap:1 may also find (1, 0) when serve 3's start fired M4.2's start rule (docs/skyzfs-m4-discard-plan.md,
    "A rewind makes the next cut whole": it abandons every held cut after a kill between an applied uberblock and
    its flush, and the next cut is whole): #313's cache rig on ubuntu-26.04, run 49762921584 attempt 1, cswap:
    advanced 39, uploaded 38, found 0, discard_start_whole 1, cuts_abandoned 2, no mismatch, no cut lost, no
    commit gone. A deliberate loosening, and only that far."""

    CLEAN = {'discard_start_whole': '1', 'cuts_abandoned': '2', 'upload_mismatches': '0', 'upload_cuts_lost': '0',
             'upload_committed_gone': '0'}

    def judge(self, point, adv, found, **end):
        f = facts(point)
        f['end'].update(upload_bases_advanced=adv, upload_found_committed=found, **end)
        return {k: (v, d) for k, v, d in cc.judge_course(f)}['start_found']

    def test_abandoned_with_no_loss_passes_and_says_its_path(self):
        v, d = self.judge('swap:1', '4', '0', **self.CLEAN)
        self.assertEqual(v, 'ok', d)
        self.assertIn("the start rule's path", d)
        self.assertIn('discard_start_whole 1, cuts_abandoned 2', d)
        self.assertIn('docs/skyzfs-m4-discard-plan.md', d)
        self.assertNotIn('D7', d)

    def test_cuts_abandoned_without_the_start_rule_stays_failed(self):
        # An abandonment elsewhere in serve 3 (the copy bound, a failed flush) is not the start's.
        for fired in ('0', None):
            end = dict(self.CLEAN, discard_start_whole=fired)
            if fired is None:
                del end['discard_start_whole']
            v, d = self.judge('swap:1', '4', '0', **end)
            self.assertEqual(v, 'FAILED', (fired, d))
            self.assertIn("not the start rule's path", d)

    def test_none_abandoned_stays_failed(self):
        for abandoned in ('0', None):
            end = dict(self.CLEAN, cuts_abandoned=abandoned)
            if abandoned is None:
                del end['cuts_abandoned']
            v, d = self.judge('swap:1', '4', '0', **end)
            self.assertEqual(v, 'FAILED', (abandoned, d))

    def test_a_loss_counter_above_0_or_unsaid_stays_failed(self):
        for key in ('upload_mismatches', 'upload_cuts_lost', 'upload_committed_gone'):
            v, d = self.judge('swap:1', '4', '0', **dict(self.CLEAN, **{key: '1'}))
            self.assertEqual(v, 'FAILED', (key, d))
            self.assertIn(f'{key} 1', d)
            f = facts('swap:1')
            f['end'].update(upload_bases_advanced='4', upload_found_committed='0', **self.CLEAN)
            del f['end'][key]
            self.assertEqual(verdicts(cc.judge_course(f))['start_found'], 'FAILED', key)

    def test_one_one_still_passes_and_says_its_path(self):
        for end in ({}, self.CLEAN):
            v, d = self.judge('swap:1', '4', '1', **end)
            self.assertEqual(v, 'ok', d)
            self.assertIn('found the commit through the pending record', d)

    def test_every_other_pair_at_swap_1_still_fails(self):
        for adv, found in (('3', '0'), ('3', '1'), ('5', '0'), ('5', '1'), ('4', '2')):
            v, d = self.judge('swap:1', adv, found, **self.CLEAN)
            self.assertEqual(v, 'FAILED', (adv, found, d))

    def test_other_points_are_unchanged(self):
        self.assertEqual(cc.START_FOUND, {'put:1': {(0, 0)}, 'pending:1': {(0, 0)}, 'swap:1': {(1, 1)},
                                          'advance:1': {(0, 1)}, 'kill': {(0, 0), (1, 1), (0, 1)}})
        for point in ('put:1', 'pending:1', 'advance:1', 'kill'):
            v, d = self.judge(point, '4', '0', **self.CLEAN)
            self.assertEqual(v, 'FAILED', (point, d))

    def test_the_loosened_points_are_swap_1_and_advance_1_alone(self):
        self.assertEqual(cc.ABANDONED_AT, {'swap:1': (1, 0), 'advance:1': (0, 0)})
        # (0, 0), advance:1's pair on the path, is not swap:1's.
        v, d = self.judge('swap:1', '3', '0', **self.CLEAN)
        self.assertEqual(v, 'FAILED', d)


class StartFoundAbandonedAtAdvance(unittest.TestCase):
    """advance:1 may also find (0, 0) when serve 3's start fired M4.2's start rule (the same rule as swap:1's (1, 0)
    above): the held cuts were abandoned, so nothing was left to find committed, and the advance was written
    before the kill, so the base advanced as often as serve 3 uploaded. #313's cache rig on its arm image, run
    49850167459 (head bf29dda4), cadv: advanced 38, uploaded 38, found 0, discard_start_whole 1, cuts_abandoned 2
    (cuts_held 2 at serve 3's start), no mismatch, no cut lost, no commit gone. A deliberate loosening, and only
    that far."""

    CLEAN = StartFoundAbandoned.CLEAN

    def judge(self, adv, found, point='advance:1', **end):
        f = facts(point)
        f['end'].update(upload_bases_advanced=adv, upload_found_committed=found, **end)
        return {k: (v, d) for k, v, d in cc.judge_course(f)}['start_found']

    def test_abandoned_with_no_loss_passes_and_says_its_path(self):
        v, d = self.judge('3', '0', **self.CLEAN)
        self.assertEqual(v, 'ok', d)
        self.assertIn("the start rule's path", d)
        self.assertIn('discard_start_whole 1, cuts_abandoned 2', d)
        self.assertIn('upload_mismatches 0, upload_cuts_lost 0, upload_committed_gone 0', d)
        self.assertIn('docs/skyzfs-m4-discard-plan.md', d)

    def test_the_runs_status_passes(self):
        # serve 3 at rest in run 49850167459's cadv (c/end-status.txt).
        v, d = self.judge('38', '0', uploaded='38', uploaded_whole='1', **self.CLEAN)
        self.assertEqual(v, 'ok', d)

    def test_a_plain_status_stays_failed_and_says_what_was_wanted(self):
        v, d = self.judge('3', '0')
        self.assertEqual(v, 'FAILED', d)
        self.assertIn("not the start rule's path", d)
        self.assertIn('at advance:1 the start must find one of [(0, 1)], '
                      'or (0, 0) when the start rule fired and nothing was lost', d)

    def test_cuts_abandoned_without_the_start_rule_stays_failed(self):
        for fired in ('0', None):
            end = dict(self.CLEAN, discard_start_whole=fired)
            if fired is None:
                del end['discard_start_whole']
            v, d = self.judge('3', '0', **end)
            self.assertEqual(v, 'FAILED', (fired, d))
            self.assertIn("not the start rule's path", d)

    def test_none_abandoned_stays_failed(self):
        for abandoned in ('0', None):
            end = dict(self.CLEAN, cuts_abandoned=abandoned)
            if abandoned is None:
                del end['cuts_abandoned']
            v, d = self.judge('3', '0', **end)
            self.assertEqual(v, 'FAILED', (abandoned, d))

    def test_a_loss_counter_above_0_or_unsaid_stays_failed(self):
        for key in NO_LOSS_KEYS:
            v, d = self.judge('3', '0', **dict(self.CLEAN, **{key: '1'}))
            self.assertEqual(v, 'FAILED', (key, d))
            self.assertIn(f'{key} 1', d)
            f = facts('advance:1')
            f['end'].update(upload_bases_advanced='3', upload_found_committed='0', **self.CLEAN)
            del f['end'][key]
            self.assertEqual(verdicts(cc.judge_course(f))['start_found'], 'FAILED', key)

    def test_zero_one_still_passes(self):
        for end in ({}, self.CLEAN):
            v, d = self.judge('3', '1', **end)
            self.assertEqual(v, 'ok', d)
            self.assertNotIn("start rule's path", d)

    def test_one_one_still_fails_and_says_the_advance_was_not_written(self):
        for end in ({}, self.CLEAN):
            v, d = self.judge('4', '1', **end)
            self.assertEqual(v, 'FAILED', d)
            self.assertIn('or (0, 0) when the start rule fired and nothing was lost', d)
            self.assertIn('(the advance was not written: the start recovered through the pending record)', d)

    def test_every_other_pair_at_advance_1_still_fails(self):
        for adv, found in (('4', '0'), ('2', '0'), ('2', '1'), ('3', '2'), ('4', '2')):
            v, d = self.judge(adv, found, **self.CLEAN)
            self.assertEqual(v, 'FAILED', (adv, found, d))
            self.assertNotIn("start rule's path", d)

    def test_other_points_are_unchanged(self):
        # (0, 0) is in the table at put:1, pending:1 and kill already, with or without the start rule.
        for point in ('put:1', 'pending:1', 'kill'):
            for end in ({}, self.CLEAN):
                v, d = self.judge('3', '0', point=point, **end)
                self.assertEqual(v, 'ok', (point, d))
                self.assertNotIn("start rule's path", d)


NO_LOSS_KEYS = ('upload_mismatches', 'upload_cuts_lost', 'upload_committed_gone')


if __name__ == '__main__':
    unittest.main()
