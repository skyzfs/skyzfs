#!/usr/bin/env python3
"""Tests of restore_scale.py on made-up results (no kernel, no store).

Each has a planted fault the summary has to show: a failed or a missing
restore, a dataset not mounted, a file not read, a limit's words, a poll
later than the step it lies in, a trace whose read is cut in two.
"""
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import restore_scale as rs  # noqa: E402

MIB = 1 << 20


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8') as f:
        f.write(text)


def good(delay=10, scale=1.0, **over):
    """A leg that ended: the steps of 1 s each from t=0.5, the serve
    ready 0.6 s into the step clone."""
    steps, t = {}, 0.5
    for n in rs.STEPS:
        steps[n] = [t * scale, (t + 1) * scale]
        t += 1
    end = steps['mount'][1]
    g = {'delay_ms': delay, 'rep': 1, 'datasets': 11, 'rc': 0, 'read_ok': True, 'err': '',
         'agent_s': end + 0.1, 'read_s': end + 0.3, 'mounted': 10, 'steps': steps,
         'seen': {'ready': steps['clone'][0] + 0.6, 'first_mount': end - 0.5},
         'samples': [{'at': 'ready', 't': 2.0, 'store_bytes': 100, 'cache_fetches': 1, 'cache_filled': 64},
                     {'at': 'end', 't': end + 1, 'store_bytes': 5 * MIB, 'cache_fetches': 22, 'cache_filled': 1472}],
         'serve_mem': {'VmHWM': 300 * MIB, 'VmLck': 200 * MIB}, 'clone_mem': {'VmHWM': 50 * MIB}, 'files': {}}
    g.update(over)
    return g


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.top = self.tmp.name

    def cell(self, name='base', legs=None, reps=1, delays='10 100', errors='', limits='', image='x', at=None):
        out = self.top if at == 'top' else os.path.join(self.top, name + image)
        write(os.path.join(out, 'plan.tsv'), f'cell\t{name}\nimage\t{image}\nsize_gib\t64\nreps\t{reps}\ndelays\t{delays}\nfiles\t0\n')
        write(os.path.join(out, 'phases.tsv'), 'load\t41000\n')
        write(os.path.join(out, 'phase-errors.tsv'), errors)
        write(os.path.join(out, 'limits.tsv'), limits)
        if legs is None:
            legs = {'l10a': good(), 'l100a': good(100, 3.0)}
        for label, g in legs.items():
            write(os.path.join(out, 'legs', label, 'leg.json'), json.dumps(g))
        return out

    def summary(self, out):
        return rs.summary(out)


class Split(Base):
    def test_the_parts_sum_to_the_first_read(self):
        g = good()
        s = rs.split(g)
        self.assertAlmostEqual(sum(s.values()), g['read_s'])
        self.assertAlmostEqual(s['start'], 0.6)
        self.assertAlmostEqual(s['labels'], 0.4)
        self.assertAlmostEqual(s['clone'], 1.0)
        self.assertAlmostEqual(s['between'], 8.0)
        self.assertAlmostEqual(s['read'], 0.2)
        self.assertAlmostEqual(s['other'], 0.6)

    def test_what_lies_between_the_import_and_the_log_is_the_premises(self):
        g = good()
        for n in rs.STEPS[4:]:
            g['steps'][n] = [t + 80 for t in g['steps'][n]]
        g.update(agent_s=g['agent_s'] + 80, read_s=g['read_s'] + 80)
        s = rs.split(g)
        self.assertAlmostEqual(s['premises'], 80)
        self.assertAlmostEqual(s['other'], 0.6)

    def test_a_late_poll_stays_in_its_step(self):
        g = good()
        g['seen']['ready'] = g['steps']['clone'][1] + 0.05
        s = rs.split(g)
        self.assertAlmostEqual(s['start'], 1.0)
        self.assertAlmostEqual(s['labels'], 0.0)

    def test_a_step_that_was_not_seen_is_no_split(self):
        g = good()
        del g['steps']['rollback']
        self.assertIsNone(rs.split(g))
        self.assertEqual(rs.word_of(g)[0], 'ERROR')

    def test_steps_are_those_of_the_agent(self):
        run = os.path.join(os.path.dirname(os.path.abspath(__file__)), '../../crates/skyzfs-agent/src/restore/run.rs')
        with open(run, encoding='utf-8') as f:
            named = re.search(r"A restore's steps, in order: (.*?)\. A browse's", f.read(), re.S).group(1)
        self.assertEqual(tuple(re.findall(r'`(\w+)`', named)), rs.STEPS)


class Words(Base):
    def test_a_sound_cell_ends_0(self):
        rc, text = self.summary(self.cell())
        self.assertEqual(rc, 0)
        self.assertIn('No limit was met', text)
        self.assertIn('| l10a | 10 | 13.80 | 13.50 |', text)

    def test_a_failed_restore_ends_1_and_names_the_limit(self):
        err = 'skyzfsd serve of the clone (pid 7) gave no device within 120 s; it is left running'
        rc, text = self.summary(self.cell(legs={'l10a': good(), 'l100a': good(100, rc=1, err=err)}))
        self.assertEqual(rc, 1)
        self.assertIn("the agent's limit for the serve's start (120 s)", text)
        self.assertIn(err, text)

    def test_a_failed_restore_says_how_far_it_came(self):
        g = good(rc=1, err='`zfs` did not end within 302.2 s: killed', agent_s=317.0,
                 last={'t': 315.0, 'cache_fetches': 1180})
        g['steps'] = {n: g['steps'][n] for n in rs.STEPS[:4]}
        rc, text = self.summary(self.cell(legs={'l10a': good(), 'l100a': g}))
        self.assertEqual(rc, 1)
        self.assertIn('ended after 317.0 s, the last step done `import` at 4.5 s, 1180 fetches at 315.0 s', text)
        self.assertIn('a time limit of the agent for a command', text)

    def test_a_failure_with_no_known_limit_says_so(self):
        rc, text = self.summary(self.cell(legs={'l10a': good(rc=1, err='cannot open pool'), 'l100a': good(100)}))
        self.assertEqual(rc, 1)
        self.assertIn('no known limit: a failure', text)

    def test_a_file_not_read_and_a_dataset_not_mounted_are_failures(self):
        self.assertEqual(rs.word_of(good(read_ok=False))[0], 'FAILED')
        self.assertEqual(rs.word_of(good(mounted=9))[0], 'FAILED')
        self.assertIn('9 datasets mounted of 10', rs.word_of(good(mounted=9))[1])

    def test_a_missing_restore_is_not_run_and_ends_2(self):
        out = self.cell(legs={'l10a': good()}, limits='time\tthe restores\' 60 s were used up before l100a\n')
        rc, text = self.summary(out)
        self.assertEqual(rc, 2)
        self.assertIn('| base | l100a | not run |', text)
        self.assertIn('were used up', text)

    def test_a_leg_with_no_result_is_the_rigs_error(self):
        out = self.cell(legs={'l10a': good()})
        os.makedirs(os.path.join(out, 'legs', 'l100a'))
        rc, text = self.summary(out)
        self.assertEqual(rc, 2)
        self.assertIn('no leg.json', text)

    def test_a_source_that_failed_shows_its_words(self):
        out = self.cell(legs={}, errors="publish\tthe agent's publish ended 1: the manifest: 1300000 bytes; at most 1048576\n")
        rc, text = self.summary(out)
        self.assertEqual(rc, 2)
        self.assertIn("the manifest's size (1 MiB)", text)
        self.assertIn('1300000 bytes', text)

    def test_the_rigs_own_stop_is_named(self):
        self.assertEqual(rs.limit_of('the rig stopped the restore after 5400 s, its last step done members'),
                         "the rig's limit for one restore")


class Figures(Base):
    def test_a_failed_leg_is_in_no_median(self):
        legs = {'l10a': good(), 'l10b': good(rc=1, read_s=999.0), 'l10c': good(scale=2.0)}
        c = rs.load_cell(self.cell(legs=legs, reps=3, delays='10'))
        v = rs.figures(c, 10)
        self.assertEqual(v['n'], 2)
        self.assertAlmostEqual(v['max'], 27.3)
        self.assertAlmostEqual(v['first_read'], (13.8 + 27.3) / 2)

    def test_the_peak_is_the_most_and_not_the_median(self):
        legs = {'l10a': good(), 'l10b': good(serve_mem={'VmHWM': 900 * MIB, 'VmLck': 1}), 'l10c': good()}
        c = rs.load_cell(self.cell(legs=legs, reps=3, delays='10'))
        self.assertEqual(rs.figures(c, 10)['hwm'], 900 * MIB)

    def test_compare_puts_base_first_and_names_what_is_missing(self):
        self.cell()
        self.cell('v4t', legs={'l10a': good(scale=2.0)}, delays='10')
        self.cell('d1000', legs={'l10a': good(rc=1, err='x')}, delays='10')
        text = rs.compare(self.top)
        at = [text.index(f'| {n} |') for n in ('base', 'v4t', 'd1000')]
        self.assertEqual(at, sorted(at))
        self.assertIn('| v4t | 1 | 27.30 (27.30 to 27.30) | 1.98 |', text)
        self.assertIn('| d1000 | 0 | none measured (Limits) |', text)
        self.assertIn('Not in this run: v1t, s1000, f2m, frag', text)

    def test_compare_of_one_cell_unpacked_at_the_top(self):
        self.cell(at='top')
        self.assertIn('| base | 1 | 13.80', rs.compare(self.top))

    def test_an_images_cells_are_set_beside_its_own_base(self):
        self.cell()
        self.cell(image='x-arm', legs={'l10a': good(scale=2.0)}, delays='10')
        text = rs.compare(self.top)
        self.assertIn('all cells on x\n', text)
        self.assertIn('all cells on x-arm\n', text)
        self.assertIn('| base | 1 | 27.30 (27.30 to 27.30) | 1.00 |', text)

    def test_every_table_row_has_its_heads_columns(self):
        self.cell()
        self.cell('v4t', legs={'l10a': good(rc=1, err='a | b')}, delays='10')
        texts = [rs.compare(self.top)] + [rs.summary(os.path.join(self.top, n))[1] for n in ('basex', 'v4tx')]
        for text in texts:
            head = None
            for ln in text.splitlines():
                if not ln.startswith('|'):
                    head = None
                    continue
                n = len(re.findall(r'(?<!\\)\|', ln))
                head = head or n
                self.assertEqual(n, head, ln)


class Readers(Base):
    def test_present_load_joins_a_read_cut_in_two(self):
        t = ['10  100.000000 mmap(NULL, 24576, PROT_READ, MAP_PRIVATE, -1, 0) = 0x7f0000000000 <0.000010>',
             '10  100.100000 pread64(9</w/vol/present.map>, "ab"..., 12288, 0) = 8192 <0.200000>',
             '10  100.300000 pread64(9</w/vol/present.map>,  <unfinished ...>',
             '11  100.310000 pread64(7</w/vol/intent.map>, "x"..., 4096, 0) = 4096 <0.001000>',
             '10  100.400000 <... pread64 resumed>"cd"..., 4096, 8192) = 4096 <0.100000>',
             '10  100.500000 mmap(NULL, 8192, PROT_READ, MAP_PRIVATE, -1, 0) = 0x7f0000100000 <0.000010>',
             '10  100.600000 munmap(0x7f0000100000, 8192) = 0 <0.000010>',
             '11  100.450000 munmap(0x7f0000000000, 4096) = 0 <0.000010>',
             '10  100.900000 munmap(0x7f0000000000, 24576) = 0 <0.000010>',
             '10  101.000000 pwrite64(9</w/vol/present.map>, "ab"..., 4096, 4096) = 4096 <0.000100>']
        r = rs.present_load(t)
        self.assertEqual((r['read_bytes'], r['reads'], r['written_bytes']), (12288, 2, 4096))
        self.assertAlmostEqual(r['read_s'], 0.3)
        # From the last read's end (100.3 + 0.1) to the same thread's
        # munmap of the whole buffer: not the smaller one before it.
        self.assertAlmostEqual(r['check_s'], 0.5, places=5)
        self.assertAlmostEqual(r['load_s'], 0.8, places=4)

    def test_present_load_of_another_file_is_nothing(self):
        r = rs.present_load(['10  1.0 pread64(9</w/present.map.d/x>, "/present.map>", 4096, 0) = 4096 <0.1>'])
        self.assertEqual(r['read_bytes'], 0)
        self.assertIsNone(r['check_s'])

    def test_store_bytes_are_the_sent_ones(self):
        text = ('Inter-|   Receive  |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes\n'
                '    lo: 1 1 0 0 0 0 0 0 1 1 0 0 0 0 0 0\n  eth0: 111 2 0 0 0 0 0 0 777 5 0 0 0 0 0 0\n')
        self.assertEqual(rs.store_bytes(text), 777)

    def test_memory_in_bytes(self):
        self.assertEqual(rs.mem_of('VmPeak:\t 9 kB\nVmLck:\t  2 kB\nVmHWM:\t 1024 kB\n'), {'VmLck': 2048, 'VmHWM': MIB})


class Leg(Base):
    def test_a_restore_is_polled_and_read(self):
        """A made-up agent: a clone, a serve, the steps, no pool."""
        w, d = os.path.join(self.top, 'w'), os.path.join(self.top, 'd')
        os.makedirs(d)
        write(os.path.join(self.top, 'file'), '18\n')
        steps = ' '.join(rs.STEPS[1:])
        write(os.path.join(self.top, 'agent'), f'''#!/bin/bash
mono() {{ awk '{{printf "%d", $1 * 1e9}}' /proc/uptime; }}
mkdir -p {w}/vol
a=$(mono); sleep 0.1; echo "step resolve $a $(mono)"
sleep 30 > /dev/null 2>&1 & echo $! > {w}/serve.pid; : > {w}/serve.out
sleep 0.2; echo "ready /dev/ublkb0" > {w}/serve.out; sleep 0.1
for s in {steps}; do echo "step $s $a $(mono)"; done
kill $(cat {w}/serve.pid)
''')
        write(os.path.join(self.top, 'skyzfsd'), '#!/bin/sh\necho "cache_fetches 7"\necho "cache_filled 99"\n')
        for n in ('agent', 'skyzfsd'):
            os.chmod(os.path.join(self.top, n), 0o755)
        rc = rs.main(['leg', '--dir', d, '--work', w, '--run-dir', w, '--skyzfsd', os.path.join(self.top, 'skyzfsd'),
                      '--pool', 'nopool', '--read', os.path.join(self.top, 'file'), '--delay', '10', '--rep', '1',
                      '--limit', '20', '--datasets', '1', '--', os.path.join(self.top, 'agent')])
        self.assertEqual(rc, 0)
        with open(os.path.join(d, 'leg.json'), encoding='utf-8') as f:
            g = json.load(f)
        self.assertEqual((g['rc'], g['read_ok']), (0, True))
        self.assertEqual(rs.word_of(g)[0], 'MEASURED')
        self.assertEqual(sorted(s['at'] for s in g['samples']), sorted(['ready', *rs.STEPS, 'end']))
        self.assertIn('ready', g['seen'])
        self.assertGreater(g['serve_mem']['VmHWM'], 0)
        self.assertEqual(rs.end_sample(g, 'cache_filled'), 99)

    def test_the_reads_fetches_are_not_the_last_steps(self):
        """The agent ends right after its last step's line, so the poll
        sees that line only once it has ended. `head` here raises the
        fetches the status gives."""
        w, d, b = (os.path.join(self.top, x) for x in ('w', 'd', 'bin'))
        os.makedirs(d)
        write(os.path.join(self.top, 'file'), '18\n')
        write(os.path.join(self.top, 'fetches'), '7')
        write(os.path.join(b, 'head'), f'#!/bin/sh\necho 8 > {self.top}/fetches\nsleep 0.3\necho 18\n')
        write(os.path.join(b, 'skyzfsd'), f'#!/bin/sh\necho "cache_fetches $(cat {self.top}/fetches)"\n')
        write(os.path.join(b, 'agent'), f'''#!/bin/bash
mkdir -p {w}/vol; echo $$ > {w}/serve.pid; echo "ready /dev/ublkb0" > {w}/serve.out; sleep 0.3
echo "step mount 1 2"
''')
        for n in os.listdir(b):
            os.chmod(os.path.join(b, n), 0o755)
        path = os.environ['PATH']
        os.environ['PATH'] = b + ':' + path
        try:
            rs.main(['leg', '--dir', d, '--work', w, '--run-dir', w, '--skyzfsd', os.path.join(b, 'skyzfsd'), '--pool', 'p',
                     '--read', os.path.join(self.top, 'file'), '--delay', '10', '--rep', '1', '--limit', '20',
                     '--datasets', '1', '--', os.path.join(b, 'agent')])
        finally:
            os.environ['PATH'] = path
        with open(os.path.join(d, 'leg.json'), encoding='utf-8') as f:
            g = json.load(f)
        self.assertEqual({s['at']: s['cache_fetches'] for s in g['samples']}, {'ready': 7, 'mount': 7, 'end': 8})
        self.assertGreater(g['read_s'] - g['agent_s'], 0.3)

    def test_a_restore_past_the_rigs_limit_is_stopped_and_said(self):
        d = os.path.join(self.top, 'd')
        os.makedirs(d)
        rs.main(['leg', '--dir', d, '--work', self.top, '--run-dir', self.top, '--skyzfsd', '/bin/false', '--pool', 'p',
                 '--read', '/nonexistent', '--delay', '10', '--rep', '1', '--limit', '1', '--datasets', '1', '--',
                 '/bin/sleep', '60'])
        with open(os.path.join(d, 'leg.json'), encoding='utf-8') as f:
            g = json.load(f)
        self.assertEqual(rs.word_of(g)[0], 'FAILED')
        self.assertEqual(rs.limit_of(rs.word_of(g)[1]), "the rig's limit for one restore")

    def test_files_are_made_whole(self):
        roots = [os.path.join(self.top, x) for x in 'ab']
        with redirect_stdout(io.StringIO()):
            rs.main(['mkfiles', '--count', '2500', *roots])
        sizes = [os.path.getsize(os.path.join(d, n)) for r in roots for d, _s, ns in os.walk(r) for n in ns]
        self.assertEqual((len(sizes), set(sizes)), (2500, {64}))


class Rig(Base):
    """Functions of restore-scale.sh with the tools made up."""

    SH = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'restore-scale.sh')

    def clean(self, listing, export_rc, mounts=''):
        """leg_clean of l10a: its status and what is left."""
        with open(self.SH, encoding='utf-8') as f:
            sh = f.read()
        parts = [re.search(rf'^{n}\(\) \{{\n.*?^\}}\n', sh, re.S | re.M).group(0)
                 for n in ('pool_gone', 'still_mounted', 'leg_clean')]
        for n in ('alts/l10a', 'rw-l10a', 'legs/l10a'):
            write(os.path.join(self.top, n, 'x'), '')
        write(os.path.join(self.top, 'mounts'), mounts.format(top=self.top))
        r = subprocess.run(['bash', '-c', f'''
WORK={self.top} ALTS={self.top}/alts OUT={self.top} MOUNTS={self.top}/mounts LEFT=l10a
store_delay() {{ :; }}; log() {{ :; }}; end_pid() {{ :; }}; umount() {{ return 32; }}
lim() {{ shift; "$@"; }}
phase_fail() {{ echo "phase_fail $1"; return 1; }}
zpool() {{ case $1 in list) {listing} ;; export) echo gone > {self.top}/exported; return {export_rc} ;; esac; }}
''' + '\n'.join(parts) + 'leg_clean l10a; echo "rc $? left ${LEFT:-none}"'], capture_output=True, text=True, check=False)
        left = [n for n in ('alts/l10a', 'rw-l10a') if os.path.exists(os.path.join(self.top, n))]
        return r.stdout.split('\n')[:-1], left

    def test_an_exported_pool_is_removed(self):
        out, left = self.clean(f'[ -e {self.top}/exported ] || echo rl10a', 0)
        self.assertEqual((out, left), (['rc 0 left none'], []))

    def test_a_pool_that_stays_imported_keeps_its_files(self):
        out, left = self.clean('echo rl10a', 1)
        self.assertEqual((out, left), (['phase_fail clean-l10a', 'rc 1 left l10a'], ['alts/l10a', 'rw-l10a']))

    def test_a_list_that_does_not_end_shows_no_pool_gone(self):
        out, left = self.clean('return 124', 0)
        self.assertEqual((out[-1], left), ('rc 1 left l10a', ['alts/l10a', 'rw-l10a']))

    def test_a_mount_under_the_altroot_is_not_removed_through(self):
        for at in ('/mnt', ''):
            out, left = self.clean('return 0', 0, 'other/fs {top}/alts/l10a' + at + ' zfs rw 0 0\n')
            self.assertEqual((out, left), (['phase_fail clean-l10a', 'rc 1 left l10a'], ['alts/l10a', 'rw-l10a']))
        out, left = self.clean('return 0', 0, 'other/fs {top}/alts/l10ab zfs rw 0 0\n')
        self.assertEqual((out, left), (['rc 0 left none'], []))

    def start(self, delays='10,100'):
        """The script up to its checks' end: its status and words."""
        env = dict(os.environ, RS_BUCKET='b', RS_DELAYS=delays,
                   **{k: '/bin/true' for k in ('SKYZFSD', 'AGENT', 'LAUNCHER', 'REGUID')})
        with open(self.SH, encoding='utf-8') as f:
            sh = f.read().replace('"$(id -u)" = 0', '0 = 0')
        sh = sh[:sh.index('ENDPOINT=')].replace('$(dirname "$0")', os.path.dirname(self.SH))
        r = subprocess.run(['bash', '-c', sh, 'x', self.top + '/out', self.top + '/work'], env=env, capture_output=True,
                           text=True, check=False)
        return r.returncode, r.stderr

    def test_a_delay_named_twice_is_refused(self):
        rc, err = self.start('10,10')
        self.assertEqual(rc, 64)
        self.assertIn('names a delay twice', err)

    def test_what_an_earlier_run_left_is_refused_and_kept(self):
        # The workflow's own files in OUT are no run's results.
        write(self.top + '/out/facts-of-the-machine.txt', '')
        os.makedirs(self.top + '/work')
        self.assertEqual(self.start(), (0, ''))
        write(self.top + '/out/legs/l10a/leg.json', '{}')
        self.assertIn("earlier run's results", self.start()[1])
        os.remove(self.top + '/out/legs/l10a/leg.json')
        os.removedirs(self.top + '/out/legs/l10a')
        write(self.top + '/work/alts/l10a/x', '')
        rc, err = self.start()
        self.assertEqual(rc, 64)
        self.assertIn('is not empty', err)
        self.assertTrue(os.path.exists(self.top + '/work/alts/l10a/x'))


if __name__ == '__main__':
    unittest.main()
