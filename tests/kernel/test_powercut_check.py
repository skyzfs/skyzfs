#!/usr/bin/env python3
"""Tests of powercut_check.py's logic, with no kernel: the intent map's
control, the prefix plan, the files due, the control's verdict and the
lines. Run: python3 tests/kernel/test_powercut_check.py"""
import os
import shutil
import sys
import tempfile
import types
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import powercut_check as pc  # noqa: E402
import replay_check  # noqa: E402

PAGE = pc.PAGE


def seal(page):
    page = bytearray(page)
    page[pc.SUM_AT:] = pc.crc32c(bytes(page[:pc.SUM_AT])).to_bytes(4, 'little')
    return bytes(page)


def a_map(bits_by_page):
    """A map as the crate writes it: a header, then a bit page per entry."""
    head = bytearray(PAGE)
    head[:8] = pc.MAP_MAGIC
    head[8:12] = pc.MAP_VERSION.to_bytes(4, 'little')
    head[32:40] = (16384).to_bytes(8, 'little')
    out = [seal(head)]
    for p, bits in enumerate(bits_by_page, start=1):
        page = bytearray(PAGE)
        page[:8] = p.to_bytes(8, 'little')
        for b in bits:
            page[pc.BITS_AT + b // 8] |= 1 << (b % 8)
        out.append(seal(page))
    return b''.join(out)


def rec(flags=(), mark=None):
    r = {'flags': list(flags)}
    if mark is not None:
        r['flags'] = ['mark']
        r['mark'] = mark
    return r


def log_of(*items):
    """'w' a write, 'F' a flush, any other text a mark."""
    return [rec() if x == 'w' else rec(('flush',)) if x == 'F' else rec(mark=x) for x in items]


class Crc(unittest.TestCase):
    def test_the_castagnoli_check_value(self):
        # The CRC-32C of "123456789" is 0xE3069283 (RFC 3720, B.4).
        self.assertEqual(pc.crc32c(b'123456789'), 0xE3069283)

    def test_empty(self):
        self.assertEqual(pc.crc32c(b''), 0)


class ClearMap(unittest.TestCase):
    def test_every_bit_cleared_and_each_page_whole_again(self):
        m = a_map([[0, 5, 63, 64, (pc.SUM_AT - pc.BITS_AT) * 8 - 1], [7]])
        new, bits, pages = pc.clear_map(m)
        self.assertEqual((bits, pages), (6, 2))
        self.assertEqual(len(new), len(m))
        for p in range(3):
            page = new[p * PAGE:(p + 1) * PAGE]
            self.assertTrue(pc.page_whole(page), p)
        for p in (1, 2):
            page = new[p * PAGE:(p + 1) * PAGE]
            self.assertEqual(page[pc.BITS_AT:pc.SUM_AT], bytes(pc.SUM_AT - pc.BITS_AT))
            self.assertEqual(int.from_bytes(page[:8], 'little'), p, 'the page number is kept')

    def test_the_header_is_left_as_it_was(self):
        m = a_map([[1]])
        new, _, _ = pc.clear_map(m)
        self.assertEqual(new[:PAGE], m[:PAGE])

    def test_a_map_with_no_bit_set_clears_nothing(self):
        new, bits, _ = pc.clear_map(a_map([[]]))
        self.assertEqual(bits, 0)
        self.assertEqual(new, a_map([[]]))

    def test_a_torn_page_is_refused(self):
        m = bytearray(a_map([[1], [2]]))
        m[2 * PAGE + 100] ^= 1
        with self.assertRaisesRegex(ValueError, 'page 2 is torn'):
            pc.clear_map(bytes(m))

    def test_a_torn_header_is_refused(self):
        m = bytearray(a_map([[1]]))
        m[100] ^= 1
        with self.assertRaisesRegex(ValueError, 'page 0 is torn'):
            pc.clear_map(bytes(m))

    def test_another_version_is_refused(self):
        m = bytearray(a_map([[1]]))
        m[8:12] = (3).to_bytes(4, 'little')
        m[:PAGE] = seal(bytes(m[:PAGE]))
        with self.assertRaisesRegex(ValueError, 'version 3'):
            pc.clear_map(bytes(m))

    def test_no_magic_and_a_short_file_are_refused(self):
        with self.assertRaisesRegex(ValueError, 'magic'):
            pc.clear_map(bytes(2 * PAGE))
        with self.assertRaisesRegex(ValueError, 'whole bit pages'):
            pc.clear_map(a_map([[1]])[:-1])

    def test_a_page_that_names_another_is_refused(self):
        m = bytearray(a_map([[1], [2]]))
        m[2 * PAGE:2 * PAGE + 8] = (1).to_bytes(8, 'little')
        m[2 * PAGE:3 * PAGE] = seal(bytes(m[2 * PAGE:3 * PAGE]))
        with self.assertRaisesRegex(ValueError, 'bit page 2 names page 1'):
            pc.clear_map(bytes(m))


class Plan(unittest.TestCase):
    # Prefixes: a record i is at prefix i + 1.
    LOG = log_of('w', 'F', 'w', pc.FREEZE, 'w', 'F', 'w', 'F', 'fsync-0', 'w', 'F', 'sync-1-1',
                 'w', 'F', 'w', 'F', 'w', 'F', pc.END, 'w', 'F')

    def test_required_first_then_the_budget(self):
        plan, flushes = pc.interval_plan(self.LOG, 4)
        self.assertEqual(flushes, [6, 8, 11, 14, 16, 18])
        # One more of 8, 11, 14, 16, 18: spread takes the middle one.
        self.assertEqual(plan, [(6, 'first flush'), (12, 'sync'), (14, 'flush'), (19, 'end')])

    def test_full_is_every_flush_boundary(self):
        plan, flushes = pc.interval_plan(self.LOG, 'full')
        self.assertEqual([n for n, _ in plan], sorted(set(flushes) | {12, 19}))
        self.assertNotIn(2, [n for n, _ in plan], 'a flush before the freeze is not in the interval')
        self.assertNotIn(21, [n for n, _ in plan], 'a flush after the end is not in the interval')

    def test_a_budget_below_the_required_keeps_the_required(self):
        plan, _ = pc.interval_plan(self.LOG, 1)
        self.assertEqual(plan, [(6, 'first flush'), (12, 'sync'), (19, 'end')])

    def test_no_marks_is_the_rigs_error(self):
        with self.assertRaises(pc.RigError):
            pc.interval_plan(log_of('w', 'F'), 8)
        with self.assertRaises(pc.RigError):
            pc.interval_plan(log_of(pc.END, 'w', pc.FREEZE), 8)

    def test_an_interval_with_no_flush_has_its_end(self):
        plan, flushes = pc.interval_plan(log_of(pc.FREEZE, 'w', pc.END), 8)
        self.assertEqual((plan, flushes), ([(3, 'end')], []))

    def test_files_due(self):
        log = self.LOG
        self.assertEqual(pc.due_files(log, 8), 0)
        self.assertEqual(pc.due_files(log, 9), 1, 'f.0 fsynced')
        self.assertEqual(pc.due_files(log, 12), 1, 'the sync with one file complete')
        self.assertEqual(pc.due_files(log, 21), 1)


class Manifest(unittest.TestCase):
    def test_in_order(self):
        m = pc.read_manifest(f"f.0\t{'a' * 64}\nf.1\t{'b' * 64}\n")
        self.assertEqual(m, [('f.0', 'a' * 64), ('f.1', 'b' * 64)])

    def test_out_of_order_or_short_is_the_rigs_error(self):
        with self.assertRaises(pc.RigError):
            pc.read_manifest(f"f.1\t{'a' * 64}\n")
        with self.assertRaises(pc.RigError):
            pc.read_manifest('f.0\tabc\n')

    def test_files_verdict(self):
        want = [('f.0', 'a'), ('f.1', 'b'), ('f.2', 'c')]
        self.assertEqual(pc.files_verdict({'f.0': 'a', 'f.1': 'b', 'f.2': 'c'}, want)[0], True)
        ok, d = pc.files_verdict({'f.0': 'a', 'f.1': None, 'f.2': 'x'}, want)
        self.assertFalse(ok)
        self.assertIn("1 missing ['f.1']", d)
        self.assertIn("1 differ ['f.2']", d)

    def test_a_file_that_differs_alone_fails(self):
        ok, d = pc.files_verdict({'f.0': 'a', 'f.1': 'x'}, [('f.0', 'a'), ('f.1', 'b')])
        self.assertFalse(ok)
        self.assertIn("0 missing [], 1 differ ['f.1']", d)

    def test_status(self):
        st = pc.read_status('upload_rule delta\nupload_state off: this daemon does not upload\nupload_rule whole\n')
        self.assertEqual(st, {'upload_rule': 'delta', 'upload_state': 'off: this daemon does not upload'})


def res(n, **kw):
    r = {'n': n, 'kind': 'flush', 'ok': True, 'intent_state': 'taken_up', 'named_at_start': '12',
         'rule': 'delta', 'uploaded': '1', 'uploaded_whole': '0'}
    r.update(kw)
    return r


class Control(unittest.TestCase):
    def test_the_last_delta_on_a_map_taken_up(self):
        rs = [res(5), res(9), res(12, rule='whole', uploaded_whole='1'), res(14, intent_state='begun')]
        self.assertEqual(pc.choose_control(rs), 9)

    def test_none_where_no_start_took_the_map_up(self):
        self.assertIsNone(pc.choose_control([res(5, intent_state='begun'), res(9, ok=False)]))

    def test_caught_at_node_b(self):
        r = res(9, kind='control', ok=False, failed='node B', detail='copies FAILED: 3 bad', nodeb_stage='copies', ctl_bits=40,
                named_at_start='0', T='pc-9-ctl')
        self.assertEqual(pc.control_verdict(r)[:2], ('CAUGHT', True))

    def test_missed_where_node_b_finds_it_whole(self):
        r = res(9, kind='control', ctl_bits=40, named_at_start='0', T='pc-9-ctl')
        self.assertEqual(pc.control_verdict(r)[:2], ('MISSED', False))

    def test_not_built_where_the_start_did_not_take_the_cleared_map_up(self):
        for kw in ({'intent_state': 'begun'}, {'named_at_start': '3'}):
            r = res(9, kind='control', ctl_bits=40, **kw)
            self.assertEqual(pc.control_verdict(r)[:2], ('NOT BUILT', None), kw)
        self.assertEqual(pc.control_verdict(res(9, ok=False, failed='rig: ctl_map'))[:2], ('NOT BUILT', None))

    def test_not_built_where_a_stage_before_node_b_failed(self):
        r = res(9, kind='control', ok=False, failed='publish', ctl_bits=40, named_at_start='0')
        self.assertEqual(pc.control_verdict(r)[:2], ('NOT BUILT', None))


    def test_a_map_that_named_no_region_is_not_built(self):
        r = res(9, kind='control', ok=False, failed='node B', nodeb_stage='files', ctl_bits=0, named_at_start='0')
        verdict, as_must, text = pc.control_verdict(r)
        self.assertEqual((verdict, as_must), ('NOT BUILT', None))
        self.assertIn('named no region', text)

    def test_caught_only_at_a_stage_of_the_image(self):
        for st in pc.CTL_STAGES:
            r = res(9, kind='control', ok=False, failed='node B', nodeb_stage=st, ctl_bits=4, named_at_start='0')
            self.assertEqual(pc.control_verdict(r)[:2], ('CAUGHT', True), st)
        for st in ('refs', 'content', None):
            r = res(9, kind='control', ok=False, failed='node B', nodeb_stage=st, ctl_bits=4, named_at_start='0')
            self.assertEqual(pc.control_verdict(r)[:2], ('NOT BUILT', None), st)

    def test_the_rigs_error_at_the_control_is_not_built(self):
        r = res(9, kind='control', ok=False, failed='rig', rig=True, detail='zdb timed out', ctl_bits=4,
                named_at_start='0')
        self.assertEqual(pc.control_verdict(r)[:2], ('NOT BUILT', None))

    def test_the_line_sets_the_uploads_side_by_side(self):
        # The head's control at prefix 456 (run 47041021840): 6 regions,
        # 507 blocks against the same prefix's 6638.
        r = res(456, kind='control', ok=False, failed='node B', nodeb_stage='copies', ctl_bits=6,
                named_at_start='0', upload_blocks='507')
        text = pc.control_verdict(r, res(456, named_at_start='6', upload_blocks='6638'))[2]
        self.assertIn('6 regions the map named cleared; after the publish the control had uploaded 507 blocks, '
                      'the same prefix 6638 with 6 regions named at its start', text)


class Judge(unittest.TestCase):
    COUNTS = {'flushes': 30, 'budget': '8', 'records': 900}
    OK = [('premise_delta', True, 'x'), ('premise_held', True, 'y'), ('premise_interval', True, 'z')]
    CTL = res(9, kind='control', ok=False, failed='node B', detail='files FAILED', nodeb_stage='files', ctl_bits=4, named_at_start='0')

    def lines(self, results, ctl=CTL, premises=None):
        lines, code = pc.judge(results, ctl, self.COUNTS, self.OK if premises is None else premises)
        return {k: (v, t) for k, v, _, t in lines}, code

    def test_all_holds(self):
        d, code = self.lines([res(5, kind='first flush'), res(9), res(12, kind='end', rule='whole')])
        self.assertEqual(code, 0)
        self.assertEqual(d['pin_every_prefix'][0], 'ok')
        self.assertEqual(d['ctl_map'][0], 'CAUGHT')
        self.assertIn('3 prefixes checked: 2 of the 30 flush boundaries in the interval and 1 marks '
                      '(each sync, the end) (budget 8)', d['obs_prefixes'][1])
        self.assertIn('delta 2, whole 1', d['obs_rules'][1])

    def test_a_full_budget_counts_the_marks_beside_the_flush_boundaries(self):
        # Run 47039810890 on 26.04: 15 flush boundaries, two syncs and the
        # end, 18 prefixes; the line read '18 of 15' before.
        rs = ([res(1, kind='first flush')] + [res(n) for n in range(2, 16)]
              + [res(20, kind='sync'), res(30, kind='sync'), res(31, kind='end')])
        lines, _ = pc.judge(rs, self.CTL, {'flushes': 15, 'budget': 'full', 'records': 500}, self.OK)
        text = {k: t for k, _, _, t in lines}['obs_prefixes']
        self.assertIn('18 prefixes checked: 15 of the 15 flush boundaries in the interval and 3 marks', text)

    def test_a_failed_prefix_is_a_verdict(self):
        d, code = self.lines([res(5), res(9, ok=False, failed='node B', detail='copies FAILED')])
        self.assertEqual(code, 1)
        self.assertEqual(d['pin_every_prefix'][0], 'FAILED')
        self.assertIn('prefix 9 at node B', d['pin_every_prefix'][1])

    def test_a_missed_control_is_a_verdict(self):
        d, code = self.lines([res(5)], ctl=res(5, kind='control', ctl_bits=4, named_at_start='0'))
        self.assertEqual((d['ctl_map'][0], code), ('MISSED', 1))

    def test_a_control_not_built_is_the_rigs_error(self):
        d, code = self.lines([res(5)], ctl=None)
        self.assertEqual((d['ctl_map'][0], code), ('ERROR', 2))
        d, code = self.lines([res(5)], ctl=res(5, kind='control', ctl_bits=4, intent_state='begun'))
        self.assertEqual((d['ctl_map'][0], code), ('ERROR', 2))

    def test_a_premise_that_fails_is_the_rigs_error_whatever_else(self):
        d, code = self.lines([res(5, ok=False, failed='files')],
                             premises=[('premise_delta', False, 'no delta')] + self.OK[1:])
        self.assertEqual((d['premise_delta'][0], code), ('ERROR', 2))

    # B4 of the review of #201: a verdict against the daemon comes before
    # the rig's errors.
    def test_every_prefix_failed_and_so_no_control_is_still_a_verdict(self):
        d, code = self.lines([res(n, ok=False, failed='node B', detail='x') for n in (5, 9, 12)], ctl=None)
        self.assertEqual((d['pin_every_prefix'][0], d['ctl_map'][0], code), ('FAILED', 'ERROR', 1))

    def test_a_failed_prefix_beside_a_control_not_built_is_a_verdict(self):
        d, code = self.lines([res(5), res(9, ok=False, failed='import', detail='x')],
                             ctl=res(5, kind='control', ok=False, failed='import', ctl_bits=4, named_at_start='0'))
        self.assertEqual((d['pin_every_prefix'][0], d['ctl_map'][0], code), ('FAILED', 'ERROR', 1))

    def test_a_later_rig_error_does_not_hide_an_earlier_verdict(self):
        d, code = self.lines([res(10, ok=False, failed='files', detail='1 missing'),
                              res(11, ok=False, failed='rig: import', rig=True, detail='could not start'),
                              res(12)])
        self.assertEqual((d['pin_every_prefix'][0], d['rig_prefixes'][0], code), ('FAILED', 'ERROR', 1))
        self.assertIn('1 of 2 judged prefixes failed; first: prefix 10 at files', d['pin_every_prefix'][1])
        self.assertIn('1 of 3 prefixes ended in the rig', d['rig_prefixes'][1])

    def test_a_rig_error_alone_is_the_rigs(self):
        d, code = self.lines([res(10), res(11, ok=False, failed='rig', rig=True, detail='x')])
        self.assertEqual((d['pin_every_prefix'][0], d['rig_prefixes'][0], code), ('ok', 'ERROR', 2))

    def test_a_run_that_stopped_says_so_and_tries_no_control(self):
        lines, code = pc.judge([res(10), res(11, ok=False, failed='rig', rig=True, detail='x', abort='left behind')],
                               None, dict(self.COUNTS, planned=8), self.OK)
        d = {k: (v, t) for k, v, _, t in lines}
        self.assertEqual(code, 2)
        self.assertIn('8 prefixes planned, 2 checked): left behind', d['rig_stopped'][1])
        self.assertEqual(d['ctl_map'], ('ERROR', 'not tried: the run stopped first'))

    def test_obs_rules_counts_the_starts_that_took_the_map_up(self):
        d, _ = self.lines([res(5), res(9), res(12, intent_state='begun', rule='whole')])
        self.assertIn('took the intent map up 2, began one anew 1; last commit by rule: delta 2, whole 1',
                      d['obs_rules'][1])

    def test_no_prefix_is_the_rigs_error(self):
        d, code = self.lines([], ctl=None)
        self.assertEqual((d['pin_every_prefix'][0], code), ('ERROR', 2))


class Premises(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.d = tempfile.mkdtemp()

    def tearDown(self):
        import shutil
        shutil.rmtree(self.d)

    def put(self, frozen, end):
        for name, text in (('status-frozen.txt', frozen), ('status-end.txt', end)):
            with open(os.path.join(self.d, name), 'w') as f:
                f.write(text)

    def test_held(self):
        self.put('uploaded 3\nupload_rule delta\ncuts 5\n', 'uploaded 3\nupload_rule delta\ncuts 9\n')
        self.assertEqual([ok for _, ok, _ in pc.recording_premises(self.d)], [True, True])

    def test_a_commit_in_the_interval_or_no_cut_taken(self):
        self.put('uploaded 3\nupload_rule delta\ncuts 5\n', 'uploaded 4\nupload_rule delta\ncuts 9\n')
        self.assertEqual([ok for _, ok, _ in pc.recording_premises(self.d)], [True, False])
        self.put('uploaded 3\nupload_rule delta\ncuts 5\n', 'uploaded 3\nupload_rule delta\ncuts 5\n')
        self.assertEqual([ok for _, ok, _ in pc.recording_premises(self.d)], [True, False])

    def test_no_delta_before_the_freeze(self):
        self.put('uploaded 1\nupload_rule whole\ncuts 5\n', 'uploaded 1\nupload_rule whole\ncuts 9\n')
        self.assertEqual([ok for _, ok, _ in pc.recording_premises(self.d)], [False, True])

    def test_missing_files(self):
        self.assertEqual([ok for _, ok, _ in pc.recording_premises(self.d)], [False, False])


class StatusUnderBoot(unittest.TestCase):
    """A daemon served with --boot-id-file is read under that boot id."""

    def test_command_runs_with_the_boot_bound_over_the_kernels(self):
        argv = pc.in_boot('/run/x.boot', ['skyzfsd', 'status', '--dir', 'v', '--run-dir', 'r'])
        self.assertEqual(argv[:4], ['unshare', '-m', '--propagation', 'private'])
        script = argv[argv.index('-c') + 1]
        self.assertIn('mount --bind "$1" /proc/sys/kernel/random/boot_id', script)
        self.assertTrue(script.endswith('shift && exec "$@"'))
        self.assertEqual(argv[argv.index('-c') + 2:], ['sh', '/run/x.boot', 'skyzfsd', 'status', '--dir', 'v',
                                                         '--run-dir', 'r'])

    def test_script_passes_the_command_on_whole(self):
        # The script with the bind replaced by `true`: what it runs is the
        # command, its arguments as given.
        argv = pc.in_boot('/b', ['printf', '%s|', 'a b', '$c'])
        i = argv.index('-c')
        script = argv[i + 1].replace(f'mount --bind "$1" {pc.BOOT_ID}', 'true')
        import subprocess
        out = subprocess.run(['sh', '-c', script] + argv[i + 2:], capture_output=True, text=True).stdout
        self.assertEqual(out, 'a b|$c|')

    def test_a_status_of_another_boot_has_no_counters(self):
        # What `status` says of a volume attached under another boot id.
        self.assertFalse(pc.counters_read(pc.read_status('state detached\n')))
        self.assertFalse(pc.counters_read({'said': 'no ublk driver'}))
        st = pc.read_status('state serving\nintent_state taken_up\nupload_rule delta\nuploaded 4\n'
                            'uploaded_whole 0\n')
        self.assertTrue(pc.counters_read(st))
        self.assertEqual(pc.status_said({}), 'nothing')



class Fake:
    """A PowerCut whose make() answers from a table, n -> (failed, detail) or an exception."""

    def __init__(self, answers):
        self.answers, self.made, self.resets = answers, [], 0

    def make(self, n, log, hooks=()):
        self.made.append((n, tuple(hooks)))
        a = self.answers.get((n, tuple(hooks)), self.answers.get(n, (None, '')))
        if isinstance(a, Exception):
            raise a
        if callable(a):
            return a()
        failed, detail = a
        return failed, detail, {'intent_state': 'taken_up', 'named_at_start': '6', 'rule': 'delta',
                                'uploaded_whole': '0'}

    def reset(self):
        self.resets += 1
        if getattr(self, 'reset_raises', None):
            raise self.reset_raises


class OnePrefix(unittest.TestCase):
    PLAN = [(10, 'first flush'), (11, 'flush'), (12, 'end')]

    def run_plan(self, answers):
        fake = Fake(answers)
        results, ctl = pc.check_plan(fake, self.PLAN, [])
        return fake, results, ctl

    def test_a_rig_error_is_the_prefixes_and_the_run_goes_on(self):
        fake, results, ctl = self.run_plan({10: ('files', '1 missing'), 11: ('rig: import', 'could not start')})
        self.assertEqual([r['n'] for r in results], [10, 11, 12])
        self.assertTrue(results[1]['rig'])
        self.assertNotIn('rig', results[0])
        self.assertEqual(ctl['n'], 12)
        self.assertEqual(fake.made[-1], (12, (pc.CTL_HOOK,)))

    def test_a_stage_that_is_not_judged_is_the_rigs(self):
        _, results, _ = self.run_plan({11: ('advance', 'x')})
        self.assertTrue(results[1]['rig'])

    def test_a_rig_error_out_of_make_stops_the_run(self):
        fake, results, ctl = self.run_plan({11: pc.RigError('cleaning up after the start failed')})
        self.assertEqual([r['n'] for r in results], [10, 11])
        self.assertIn('cleaning up', results[1]['abort'])
        self.assertIsNone(ctl)
        self.assertEqual(fake.resets, 0)

    def test_a_child_left_behind_stops_the_run(self):
        def stuck():
            replay_check.LEFT_BEHIND.append(('zpool import', 'stat D; wchan spl_panic'))
            return 'import', 'did not return', {}
        self.addCleanup(replay_check.LEFT_BEHIND.clear)
        _, results, ctl = self.run_plan({11: stuck})
        self.assertEqual([r['n'] for r in results], [10, 11])
        self.assertEqual(results[1]['failed'], 'import')
        self.assertIn('left behind: zpool import: stat D; wchan spl_panic', results[1]['abort'])
        self.assertIsNone(ctl)


class Later(unittest.TestCase):
    """An error outside a prefix's make() keeps the verdicts reached before
    it (second look at #201, D12)."""

    def test_a_reset_that_fails_before_the_control_is_the_controls(self):
        fake = Fake({10: ('files', '1 missing')})
        fake.reset_raises = pc.RigError('cp of the frozen bucket: No space left on device')
        results, ctl = pc.check_plan(fake, OnePrefix.PLAN, [])
        self.assertEqual(len(results), 3)
        self.assertTrue(ctl['rig'])
        self.assertIn('No space left', ctl['abort'])
        lines, code = pc.judge(results, ctl, Judge.COUNTS, Judge.OK)
        d = {k: v for k, v, _, _ in lines}
        self.assertEqual((d['pin_every_prefix'], d['rig_stopped'], d['ctl_map'], code), ('FAILED', 'ERROR', 'ERROR', 1))

    def test_an_error_after_a_verdict_keeps_it(self):
        results = [res(10, ok=False, failed='files', detail='1 missing'), res(11)]
        lines, code = pc.judged_so_far(results, Judge.COUNTS, Judge.OK, 'OSError: No space left on device')
        d = {k: (v, t) for k, v, _, t in lines}
        self.assertEqual(code, 1)
        self.assertEqual(d['pin_every_prefix'][0], 'FAILED')
        self.assertEqual(d['rig'], ('ERROR', 'OSError: No space left on device'))
        self.assertEqual(d['ctl_map'], ('ERROR', "not tried: the run ended in the rig's error"))
        self.assertEqual([k for k, _, _, _ in lines].count('ctl_map'), 1)

    def test_an_error_alone_is_the_rigs(self):
        lines, code = pc.judged_so_far([res(10)], Judge.COUNTS, Judge.OK, 'boom')
        self.assertEqual(code, 2)
        lines, code = pc.judged_so_far([], None, None, 'no log')
        self.assertEqual((lines, code), ([('rig', 'ERROR', 'rig', 'no log')], 2))

    def test_a_failed_premise_still_makes_it_the_rigs(self):
        results = [res(10, ok=False, failed='files', detail='1 missing')]
        _, code = pc.judged_so_far(results, Judge.COUNTS, [('premise_delta', False, 'x')], 'boom')
        self.assertEqual(code, 2)

    def test_a_judge_that_raises_leaves_the_rigs_line_alone(self):
        """Third look at #201, N3: a fault of judge() is the rig's, exit 2."""
        results = [res(10, ok=False, failed='files', detail='1 missing')]
        saved = pc.judge

        def broken(*a, **k):
            raise KeyError('n')
        pc.judge = broken
        try:
            lines, code = pc.judged_so_far(results, Judge.COUNTS, Judge.OK, 'boom')
        finally:
            pc.judge = saved
        self.assertEqual(code, 2)
        self.assertEqual([k for k, _, _, _ in lines], ['rig_judge', 'rig'])
        self.assertIn("KeyError('n')", lines[0][3])


class Serve(unittest.TestCase):
    """serve()'s set-up: each prefix is the node after a power cut, with the
    bucket as at the freeze and a new boot (plants of the review of #201)."""

    def setUp(self):
        self.d = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.d)
        self.saved = pc.rd.RUN_PARENT
        pc.rd.RUN_PARENT = os.path.join(self.d, 'run')
        os.makedirs(pc.rd.RUN_PARENT)
        self.addCleanup(setattr, pc.rd, 'RUN_PARENT', self.saved)
        p = pc.PowerCut.__new__(pc.PowerCut)
        p.a = types.SimpleNamespace(volume='vol', skyzfsd='true', holder='h', out=os.path.join(self.d, 'out'))
        p.mnt = os.path.join(self.d, 'mnt')
        p.serve_args = []
        p.at = 7
        self.order, self.seen = [], []
        p.s3_reset = lambda: self.order.append('s3_reset')

        def steps(proc, vol, run_dir, pdir, out_path, err_path, hooks, info, state):
            self.order.append('steps')
            with open(state['boot']) as f:
                boot = f.read().strip()
            self.seen.append((run_dir, os.listdir(run_dir), boot, os.path.basename(pdir)))
            return None, ''
        p._steps = steps
        self.p = p

    def test_the_bucket_is_put_back_before_the_daemon_starts(self):
        self.p.serve(None, (), {})
        self.assertEqual(self.order, ['s3_reset', 'steps'])

    def test_each_prefix_boots_anew_with_an_empty_run_directory(self):
        self.p.serve(None, (), {})
        self.p.serve(None, (), {})
        (r1, l1, b1, _), (r2, l2, b2, _) = self.seen
        self.assertEqual((l1, l2), ([], []))
        self.assertNotEqual(r1, r2)
        self.assertNotEqual(b1, b2)
        self.assertRegex(b1, r'^[0-9a-f-]{36}$')
        # Gone after the prefix, as after a power cut.
        self.assertFalse(os.path.exists(r1) or os.path.exists(r1 + '.boot'))



class Steps(unittest.TestCase):
    """_steps with the daemon, the commands and node B stubbed: what is a
    verdict on node A, and the path node B takes (plants of the second
    look at #201, and B9)."""

    def setUp(self):
        self.d = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.d)
        p = pc.PowerCut.__new__(pc.PowerCut)
        p.a = types.SimpleNamespace(skyzfsd='skyzfsd', volume_name='cut-pc', pool_mnt='/skzcut')
        p.alt = os.path.join(self.d, 'alt')
        p.records, p.manifest = [], []
        counters = {'intent_state': 'taken_up', 'upload_rule': 'delta', 'uploaded': '3', 'uploaded_whole': '0'}
        p.status = lambda vol, run_dir, boot: dict(counters)
        self.verify_args = []

        class NodeB:
            def __init__(nb, pdir, logdev):
                pass

            def verify(nb, volume, ref, snap, want, damaged, userland_first=False):
                self.verify_args.append((damaged, userland_first))
                seen = pc.nodeb_check.Seen()
                seen.put('copies', True, 'stub')
                seen.hung = self.hung
                if self.hung:
                    seen.put(self.hung, False, 'did not end')
                return seen
        self.hung = None
        for mod, name, new in ((pc.nodeb_check, 'NodeB', NodeB), (pc, 'due_files', lambda records, n: 0),
                               (pc.rd, 'ready_device', lambda text: ('/dev/null',)), (pc, 'run', self.fake_run)):
            self.addCleanup(setattr, mod, name, getattr(mod, name))
            setattr(mod, name, new)
        self.answers, self.timeouts = {}, {}
        self.p = p

    def fake_run(self, cmd, timeout=300):
        key = 'digest' if cmd[0] == sys.executable else 'publish' if cmd[0] == 'python3' else \
            f'{cmd[0]} {cmd[1]}' if cmd[0] in ('zpool', 'zfs') else cmd[0]
        if key == 'publish':
            with open(cmd[cmd.index('--manifest-out') + 1], 'w') as f:
                f.write('')
        self.timeouts[key] = timeout
        return self.answers.get(key, (0, 'done ok\n' if key == 'publish' else '', 0.0))

    def steps(self, hooks=()):
        pdir = os.path.join(self.d, 'p')
        os.makedirs(pdir, exist_ok=True)
        out, err = os.path.join(pdir, 'serve.out'), os.path.join(pdir, 'serve.err')
        for f in (out, err):
            open(f, 'w').close()
        proc = types.SimpleNamespace(poll=lambda: None, send_signal=lambda s: None, wait=lambda t=None: 0,
                                     returncode=None)
        info = {'n': 7}
        state = {'imported': False, 'boot': os.path.join(self.d, 'boot')}
        got = self.p._steps(proc, 'vol', 'run', pdir, out, err, hooks, info, state)
        return got, info

    def test_a_prefix_and_the_control_take_one_node_b_path(self):
        self.assertEqual(self.steps()[0], (None, ''))
        self.assertEqual(self.steps((pc.CTL_HOOK,))[0], (None, ''))
        self.assertEqual(self.verify_args, [(False, True), (True, True)])

    def test_node_as_kernel_steps_have_their_limits(self):
        self.steps()
        self.assertEqual((self.timeouts['zpool import'], self.timeouts['digest']), (pc.IMPORT_S, pc.FILES_S))

    def test_an_import_that_does_not_end_is_a_verdict(self):
        self.answers['zpool import'] = (124, 'TIMEOUT after 300s', 0.0)
        (failed, detail), _ = self.steps()
        self.assertEqual(failed, 'import')
        self.assertIn('did not return', detail)
        self.answers['zpool import'] = (127, 'zpool: not found', 0.0)
        self.assertEqual(self.steps()[0][0], 'rig: import')

    def test_a_files_read_that_does_not_end_is_a_verdict(self):
        self.answers['digest'] = (124, 'TIMEOUT after 600s', 0.0)
        (failed, detail), _ = self.steps()
        self.assertEqual(failed, 'files')
        self.assertIn('did not return', detail)
        self.answers['digest'] = (1, 'Traceback', 0.0)
        self.assertEqual(self.steps()[0][0], 'rig: files')

    def test_a_node_b_step_that_does_not_end_fails_the_prefix_and_stops_the_run(self):
        self.hung = 'import'
        (failed, _), info = self.steps()
        self.assertEqual(failed, 'node B')
        self.assertIn("node B's import did not end", info['abort'])
        self.hung = None
        self.assertNotIn('abort', self.steps()[1])


if __name__ == '__main__':
    unittest.main()
