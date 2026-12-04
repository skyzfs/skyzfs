#!/usr/bin/env python3
"""Tests of the clone courses' check (clone_check.py): its readers, and
each course judged on a directory made here as clone-record.sh leaves
it, each line passed and failed. No kernel, no node B.

Run: python3 tests/kernel/test_clone_check.py
"""
import os
import re
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cache_check as cc  # noqa: E402
import clone_check as kc  # noqa: E402

H = [f'{k:02x}' * 32 for k in range(1, 12)]
SRC_ID = '01HZZZZZZZZZZZZZZZZZZZZZZZ'
SIZE = 512 << 20
NAME = 'clplain'
MANIFEST = f'{"a" * 64}  f1\n{"b" * 64}  f2\n'.encode()
MAN_HASH = 'c' * 64
STATE = '0f' * 16


def snaprow(commit=H[0], length=len(MANIFEST), manifest='matches'):
    return (f'ref\t{commit}\t3\n'
            f'snaprow\t{STATE}\t2\t9\t{commit}\t01J0000000000000000000000S\t{length}\t{MAN_HASH}\n'
            f'manifest\t{length}\t{MAN_HASH}\t{manifest}\n')


def of_text(vol, size=SIZE, base=(SRC_ID, H[0])):
    sb = 'none' if size is None else f'{size}\t{4 << 20}'
    cb = 'none' if base is None else f'{base[0]}\t{base[1]}'
    return f'volume\t{vol}\nsuperblock\t{sb}\nclone_base\t{cb}\n'


def log_text(commits):
    return ''.join(f'commit\t{c}\t{p or "none"}\t{"none" if g is None else g}\t3\n' for c, p, g in commits)


LOCAL = 'ab' * 16       # the local id of a clone's volume, as its line and its record name it


def record(base, commit=H[0], length=len(MANIFEST), name=NAME, vol='clone-clplain', vol_id=None, local=LOCAL):
    """The file clone of VOL, whose id VOL_ID is VOL (as of_text gives a clone's) unless given."""
    return (f'skyzfs-clone 1\nvolume {vol}\nvolume-id {vol if vol_id is None else vol_id}\n'
            f'source cut-{name}\nsource-id {SRC_ID}\nsnapshot ct\ncommit {commit}\n'
            f'manifest-len {length}\nmanifest-hash {MAN_HASH}\nbase {base}\nlocal-volume {local}\n')


class Dir:
    """A course's directory DIR with DIR/k, as clone-record.sh leaves it."""

    def __init__(self, name):
        self.name = name
        self.rdir = tempfile.mkdtemp()
        self.k = os.path.join(self.rdir, 'k')
        os.mkdir(self.k)
        self.put('clone-cmd.txt', 'yes\n')
        self.put('verdicts.tsv', '')
        self.put('snaprow-ct.txt', snaprow())
        self.put('manifest-ct.published', MANIFEST)
        self.put('of-source.txt', of_text(SRC_ID, base=None))

    def put(self, fn, data):
        with open(os.path.join(self.k, fn), 'wb' if isinstance(data, bytes) else 'w') as fh:
            fh.write(data)

    def run(self, label, vol, rc, out='', err='', listing=None):
        self.put(f'clone-{label}.args', f'{vol}\n/w/{label}\nct\n\n')
        self.put(f'clone-{label}.rc', f'{rc}\n')
        self.put(f'clone-{label}.out', out)
        self.put(f'clone-{label}.err', err)
        self.put(f'clone-{label}.dir', 'absent\n' if listing is None else ''.join(f'{x}\n' for x in listing))

    def made(self, label, vol, first, placed='made', facts=None, pins=None, manifest=MANIFEST, read=MANIFEST,
             man_out=MANIFEST):
        """A clone run LABEL that made VOL, with first commit FIRST, its facts and ct read through it."""
        facts = facts or label
        self.run(label, vol, 0, out=f'cloned /w/{label}: {SIZE} bytes, volume {LOCAL}, identity {"0" * 32}, '
                                    f'... ({placed}), a clone of the snapshot ct\n',
                 listing=['clone', 'remote', 'volume.img'])
        self.put(f'record-{label}.txt', record(first, name=self.name, vol=vol))
        if man_out is not None:
            self.put(f'man-{label}.out', man_out)
        self.put(f'of-{facts}.txt', of_text(vol))
        self.put(f'log-{facts}.txt', log_text([(first, None, None)]))
        self.put(f'pins-{facts}.txt', ''.join(f'pin\t{p}\n' for p in sorted(pins or {f'clone:{vol}'})))
        if read is not None:
            self.put(f'read-{label}.sha256', read)
            self.put(f'read-{label}.err', '')

    def judge(self):
        rep = cc.Report(self.name)
        rep.lines = []
        kc.judge_course(self.name, self.rdir, self.k, SIZE, rep)
        return {ln.split('\t')[0]: ln.split('\t')[1] for ln in rep.lines}

    def close(self):
        shutil.rmtree(self.rdir)


def plain():
    d = Dir('clplain')
    vol = f'clone-{NAME}'
    d.made('plain', vol, H[1])
    d.put('first-ref.txt', f'ref\tcopied\thead\trig-first\t{H[1]}\n')
    d.put('start-1.txt', 'ready\n')
    d.put('start-ctl.txt', 'rings\n')
    d.put('end-status.txt', 'seconds 3\nupload_state idle\ncuts_held 0\nuploaded 4\nuploaded_whole 0\n'
                            'upload_rule delta\n')
    d.put('log-end.txt', log_text([(H[3], H[2], 9), (H[2], H[1], 8), (H[1], None, None)]))
    d.put('volume-2.txt', f'volume ... base={H[3]}\n')
    d.run('served', vol, 1, err='not cloned: it has been served', listing=None)
    d.put('seed-row.txt', f'head\t{H[0]}\n')
    d.put('source-row-end.txt', f'head\t{H[0]}\n')
    d.put('clend.sha256', f'{"a" * 64}  f1\n{"d" * 64}  f2\n{"e" * 64}  f3\n')
    d.put('wrote.txt', 'f2\n')
    return d


def kill(hook=True):
    d = Dir('clkill')
    d.made('again-1', 'clk-again-clkill', H[1], facts='x')
    d.made('again', 'clk-again-clkill', H[1], placed='found as a clone left it')
    d.put('kill-hook.txt', 'yes\n' if hook else 'no\n')
    if hook:
        for k, step in enumerate(kc.STEPS):
            vol = f'clk-{step}-clkill'
            d.run(f'{step}-kill', vol, 137, err=f'skyzfsd: test hook --kill-at: killed at {step}\n', listing=[])
            d.made(step, vol, H[2 + k % 8], placed='made' if k < 2 else 'found as a clone left it')
    return d


def refuse():
    d = Dir('clrefuse')
    for label in kc.REFUSED:
        d.run(label, f'clr-{label}', 1, err=f'{label}: not cloned: refused')
    d.made('manback', 'clr-mb-clrefuse', H[1], facts='refuse', pins={'clone:clr-mb-clrefuse', 'clone:clr-a-clrefuse'})
    d.put('pins-refuse2.txt', 'pin\tnone\n')
    d.run('empty', 'clr-e0-clrefuse', 1, err='ct0 has no ZFS manifest: --without-manifest clones it all the same')
    d.run('emptyok', 'clr-e-clrefuse', 0, out='cloned (made), with no manifest: best effort, and no restore\n',
          listing=['clone', 'remote'])
    d.put('man-emptyok.out', '')
    d.put('pins-refuse0.txt', 'pin\tclone:clr-e-clrefuse\n')
    return d


class Readers(unittest.TestCase):
    def test_of(self):
        self.assertEqual(kc.read_of(of_text('V')), {'volume': 'V', 'superblock': (SIZE, 4 << 20),
                                                    'clone_base': (SRC_ID, H[0])})
        self.assertEqual(kc.read_of(of_text('V', size=None, base=None))['clone_base'], None)
        for bad in ('volume\tV\n', of_text('V') + 'what\n', of_text('V').replace(H[0], 'zz')):
            with self.assertRaises(kc.RigError):
                kc.read_of(bad)

    def test_pins(self):
        self.assertEqual(kc.read_pins('pin\tnone\n'), set())
        self.assertEqual(kc.read_pins('pin\tclone:a\npin\tclone:b\n'), {'clone:a', 'clone:b'})
        with self.assertRaises(kc.RigError):
            kc.read_pins('pins\tx\n')

    def test_snaprow(self):
        r = kc.read_snaprow(snaprow())
        self.assertEqual((r['ref'], r['commit'], r['len'], r['hash'], r['manifest']),
                         (H[0], H[0], len(MANIFEST), MAN_HASH, 'matches'))
        with self.assertRaises(kc.RigError):
            kc.read_snaprow('ref\tnone\nsnaprow\tnone\n')

    def test_record_is_exactly_version_1(self):
        self.assertEqual(kc.read_record(record(H[1]))['base'], H[1])
        for bad in (record(H[1]).replace('skyzfs-clone 1', 'skyzfs-clone 2'), record(H[1]) + 'x\n',
                    record(H[1]).rstrip('\n'), record(H[1]).replace('snapshot ct', 'snap ct'),
                    record(H[1]).replace('\nbase ', '\nbase\n'),
                    # The record from before #210 put it before the volume: no volume lines.
                    re.sub(r'volume(-id)? [^\n]*\n', '', record(H[1])),
                    record(H[1]).replace('volume-id', 'volume_id'),
                    # Both lines, but after the source's.
                    record(H[1]).replace('volume clone-clplain\nvolume-id clone-clplain\n', '')
                    .replace('\nbase ', '\nvolume clone-clplain\nvolume-id clone-clplain\nbase '),
                    # The ten lines of #210 before 7143c1d: no local-volume.
                    record(H[1]).replace(f'local-volume {LOCAL}\n', ''),
                    record(H[1]).replace('local-volume', 'local_volume')):
            self.assertIsNone(kc.read_record(bad), bad)

    def test_steps_in_clones_order(self):
        # #210 (54fbdee): the record before the volume, so that a clone cut
        # off at either is finished by the same command; and the shell's list
        # is the same.
        self.assertEqual(kc.STEPS, ('pin', 'superblock', 'clone-base', 'commit', 'head', 'manifest', 'record',
                                    'volume'))
        with open(os.path.join(os.path.dirname(os.path.abspath(kc.__file__)), 'clone-record.sh')) as fh:
            line = [ln for ln in fh if ln.startswith('CLONE_STEPS=')]
        self.assertEqual(line, [f'CLONE_STEPS="{" ".join(kc.STEPS)}"\n'])

    def test_run(self):
        d = Dir('clplain')
        try:
            self.assertIsNone(kc.read_run(d.k, 'x'))
            d.run('x', 'v', 1, listing=[])
            self.assertEqual(kc.read_run(d.k, 'x')['dir'], [])
            d.run('y', 'v', 1)
            self.assertIsNone(kc.read_run(d.k, 'y')['dir'])
            d.put('clone-z.rc', 'what\n')
            with self.assertRaises(kc.RigError):
                kc.read_run(d.k, 'z')
        finally:
            d.close()


class Plain(unittest.TestCase):
    def setUp(self):
        self.d = plain()

    def tearDown(self):
        self.d.close()

    def test_as_it_should_go(self):
        v = self.d.judge()
        want = ['clone_made', 'shape_plain', 'reads_source', 'labels_present', 'ctl_labels_absent', 'first_upload',
                'lineage', 'base_is_head', 'served_refused', 'source_untouched', 'base_content']
        self.assertEqual(list(v), want)
        self.assertEqual({k: x for k, x in v.items() if x != 'ok'}, {'ctl_labels_absent': 'CAUGHT'})

    def failed(self, key):
        v = self.d.judge()
        self.assertEqual(v[key], 'FAILED', v)
        self.assertEqual([k for k, x in v.items() if x == 'FAILED'], [key])

    def test_clone_failed(self):
        self.d.run('plain', 'clone-clplain', 1, err='refused')
        v = self.d.judge()
        self.assertEqual(v['clone_made'], 'FAILED')

    def test_clone_said_found(self):
        self.d.put('clone-plain.out', f'cloned /w/plain: {SIZE} bytes, volume {LOCAL}, ... (found as a clone left it)\n')
        self.failed('clone_made')

    def test_shape(self):
        for fn, data in (('of-plain.txt', of_text('clone-clplain', size=SIZE - 4096)),
                         ('of-plain.txt', of_text('clone-clplain', base=(SRC_ID, H[5]))),
                         ('of-plain.txt', of_text('clone-clplain', base=None)),
                         ('log-plain.txt', log_text([(H[1], H[0], 3), (H[0], None, None)])),
                         ('pins-plain.txt', 'pin\tnone\n'),
                         ('record-plain.txt', record(H[2])),
                         ('record-plain.txt', record(H[1], length=3)),
                         ('record-plain.txt', record(H[1], vol='clone-other', vol_id='clone-clplain')),
                         ('record-plain.txt', record(H[1], vol_id='01J00000000000000000000OTH')),
                         ('record-plain.txt', record(H[1], local='cd' * 16)),
                         ('clone-plain.out', 'cloned /w/plain: ... (made), a clone of the snapshot ct\n'),
                         ('record-plain.txt', 'skyzfs-clone 2\n'),
                         ('man-plain.out', MANIFEST + b'x')):
            d = plain()
            try:
                d.put(fn, data)
                v = d.judge()
                self.assertEqual([k for k, x in v.items() if x == 'FAILED'], ['shape_plain'], (fn, data))
            finally:
                d.close()
        os.unlink(os.path.join(self.d.k, 'man-plain.out'))
        self.failed('shape_plain')

    def test_reads(self):
        self.d.put('read-plain.sha256', f'{"a" * 64}  f1\n{"0" * 64}  f2\n')
        self.failed('reads_source')

    def test_read_error(self):
        self.d.put('read-plain.err', 'Input/output error')
        self.failed('reads_source')

    def test_labels(self):
        for start in ('rings', 'none', 'ended'):
            self.d.put('start-1.txt', f'{start}\n')
            self.failed('labels_present')

    def test_control_not_caught(self):
        self.d.put('start-ctl.txt', 'ready\n')
        self.failed('ctl_labels_absent')
        for start in ('none', 'ended'):
            self.d.put('start-ctl.txt', f'{start}\n')
            self.assertEqual(self.d.judge()['ctl_labels_absent'], 'CAUGHT')

    def test_first_upload(self):
        for k, v in (('uploaded', '0'), ('upload_zero_blocks', '3'), ('upload_rule', 'whole'), ('upload_state', 'busy'),
                     ('cuts_held', '1')):
            d = plain()
            try:
                st = cc.read_status(cc.text(d.k, 'end-status.txt'))
                st[k] = v
                d.put('end-status.txt', ''.join(f'{a} {b}\n' for a, b in st.items()))
                self.assertEqual([x for x, y in d.judge().items() if y == 'FAILED'], ['first_upload'], k)
            finally:
                d.close()

    def test_first_upload_whole_present_only(self):
        # A clone serves as a cache volume: its first cut of a state is
        # whole, of the present blocks, and goes up as a delta (run
        # 47180755813: 6 uploaded, 1 whole, rule delta).
        d = plain()
        try:
            st = cc.read_status(cc.text(d.k, 'end-status.txt'))
            st.update(uploaded='6', uploaded_whole='1', upload_zero_blocks='0')
            d.put('end-status.txt', ''.join(f'{a} {b}\n' for a, b in st.items()))
            self.assertEqual(d.judge()['first_upload'], 'ok')
        finally:
            d.close()

    def test_lineage(self):
        self.d.put('log-end.txt', log_text([(H[1], None, None)]))
        v = self.d.judge()
        self.assertEqual(v['lineage'], 'FAILED')
        self.d.put('log-end.txt', log_text([(H[3], H[2], 9), (H[2], None, 8)]))
        self.assertEqual(self.d.judge()['lineage'], 'FAILED')

    def test_base_is_head(self):
        self.d.put('volume-2.txt', f'volume base={H[2]}\n')
        self.failed('base_is_head')

    def test_served(self):
        for rc, listing in ((0, ['clone']), (1, ['volume.img']), (2, None)):
            self.d.run('served', 'clone-clplain', rc, listing=listing)
            self.failed('served_refused')
        os.unlink(os.path.join(self.d.k, 'clone-served.rc'))
        self.failed('served_refused')

    def test_source(self):
        self.d.put('source-row-end.txt', f'head\t{H[9]}\n')
        self.failed('source_untouched')

    def test_base_content(self):
        for sums in (f'{"0" * 64}  f1\n{"d" * 64}  f2\n', f'{"a" * 64}  f1\n{"b" * 64}  f2\n',
                     f'{"d" * 64}  f2\n'):
            self.d.put('clend.sha256', sums)
            self.failed('base_content')

    def test_course_verdict(self):
        self.d.put('verdicts.tsv', 'daemon_stopped\tserve 1 ended 1\n')
        rep = cc.Report('clplain')
        rep.lines = []
        for pin, why in cc.read_verdicts(cc.text(self.d.k, 'verdicts.tsv')):
            rep.put(f'course_{pin}', 'FAILED', why)
        self.assertEqual(rep.rc, 1)


class Kill(unittest.TestCase):
    def test_as_it_should_go(self):
        d = kill()
        try:
            v = d.judge()
            self.assertEqual([k for k, x in v.items() if x not in ('ok', 'INFO')], [])
            for step in kc.STEPS:
                for key in ('kill', 'rerun', 'said', 'shape', 'reads'):
                    self.assertIn(f'{key}_{step}', v)
            for key in ('again_first', 'again_found', 'shape_again', 'reads_again'):
                self.assertEqual(v[key], 'ok')
        finally:
            d.close()

    def test_without_the_hook_kills_wait(self):
        d = kill(hook=False)
        try:
            v = d.judge()
            self.assertEqual(v['kills'], 'WAITING')
            self.assertFalse(any(k.startswith('kill_') for k in v))
        finally:
            d.close()

    def test_again_must_be_found(self):
        d = kill(hook=False)
        try:
            d.put('clone-again.out', 'cloned (made)\n')
            self.assertEqual(d.judge()['again_found'], 'FAILED')
        finally:
            d.close()

    def test_a_kill_that_did_not_land(self):
        hook = 'skyzfsd: test hook --kill-at: killed at '
        # Not killed, killed at another step, killed with no line of the
        # hook (a name that holds the step's), the line but not a kill.
        for rc, err in ((0, ''), (137, hook + 'elsewhere\n'), (137, hook + 'manifest\n'),
                        (137, 'skyzfsd: head of clk-head-clkill\n'), (137, hook + 'header\n'),
                        (1, hook + 'head\n')):
            d = kill()
            try:
                d.run('head-kill', 'clk-head-clkill', rc, err=err)
                self.assertEqual([k for k, x in d.judge().items() if x == 'FAILED'], ['kill_head'], (rc, err))
            finally:
                d.close()

    def test_a_rerun_that_failed(self):
        d = kill()
        try:
            d.run('commit', 'clk-commit-clkill', 1, err='no')
            v = d.judge()
            self.assertEqual(v['rerun_commit'], 'FAILED')
            self.assertNotIn('shape_commit', v)
        finally:
            d.close()

    def test_a_rerun_with_the_wrong_shape(self):
        d = kill()
        try:
            d.put('log-manifest.txt', log_text([(H[1], H[0], 3), (H[0], None, None)]))
            self.assertEqual([k for k, x in d.judge().items() if x == 'FAILED'], ['shape_manifest'])
        finally:
            d.close()


class Refuse(unittest.TestCase):
    def test_as_it_should_go(self):
        d = refuse()
        try:
            v = d.judge()
            self.assertEqual([k for k, x in v.items() if x != 'ok'], [])
            self.assertEqual(list(v), [f'refused_{x}' for x in kc.REFUSED]
                             + ['ctl_manifest_back', 'empty_refused', 'empty_best_effort'])
        finally:
            d.close()

    def test_each_refusal(self):
        for label in kc.REFUSED:
            for how in ('made', 'files', 'pinned'):
                d = refuse()
                try:
                    vol = f'clr-{label}'
                    if how == 'made':
                        d.run(label, vol, 0, out='cloned (made)')
                    elif how == 'files':
                        d.run(label, vol, 1, listing=['clone.new'])
                    else:
                        fn = 'pins-refuse2.txt' if label == 'othersnap' else 'pins-refuse.txt'
                        with open(os.path.join(d.k, fn), 'a') as fh:
                            fh.write(f'pin\tclone:{vol}\n')
                    v = d.judge()
                    self.assertEqual([k for k, x in v.items() if x == 'FAILED'], [f'refused_{label}'], (label, how))
                finally:
                    d.close()

    def test_a_pin_of_another_snapshot_is_not_othersnaps(self):
        d = refuse()
        try:
            # clr-a pins ct (made first); othersnap asks ct2 under that name.
            d.run('othersnap', 'clr-a-clrefuse', 1)
            self.assertEqual(d.judge()['refused_othersnap'], 'ok')
        finally:
            d.close()

    def test_control(self):
        d = refuse()
        try:
            d.run('manback', 'clr-mb-clrefuse', 1, err='manifest differs')
            self.assertEqual(d.judge()['ctl_manifest_back'], 'FAILED')
            d.made('manback', 'clr-mb-clrefuse', H[1], facts='refuse', man_out=b'')
            self.assertEqual(d.judge()['ctl_manifest_back'], 'FAILED')
        finally:
            d.close()

    def test_empty(self):
        d = refuse()
        try:
            d.put('clone-empty.err', 'ct0 has no ZFS manifest')
            self.assertEqual(d.judge()['empty_refused'], 'FAILED')
            d.put('clone-empty.err', '--without-manifest')
            d.put('pins-refuse0.txt', 'pin\tclone:clr-e-clrefuse\npin\tclone:clr-e0-clrefuse\n')
            self.assertEqual(d.judge()['empty_refused'], 'FAILED')
        finally:
            d.close()

    def test_empty_best_effort(self):
        for fn, data in (('clone-emptyok.out', 'cloned (made)\n'), ('man-emptyok.out', 'x'),
                         ('pins-refuse0.txt', 'pin\tnone\n'), ('clone-emptyok.rc', '1\n')):
            d = refuse()
            try:
                d.put(fn, data)
                self.assertEqual([k for k, x in d.judge().items() if x == 'FAILED'], ['empty_best_effort'], fn)
            finally:
                d.close()
        d = refuse()
        try:
            os.unlink(os.path.join(d.k, 'man-emptyok.out'))
            self.assertEqual(d.judge()['empty_best_effort'], 'FAILED')
        finally:
            d.close()


class Main(unittest.TestCase):
    def main(self, d, name):
        argv = sys.argv
        sys.argv = ['clone_check.py', name, d.rdir, '-', '-', str(SIZE)]
        try:
            return kc.main()
        finally:
            sys.argv = argv

    def lines(self, d):
        with open(os.path.join(d.rdir, 'results.tsv')) as fh:
            return {ln.split('\t')[0]: ln.split('\t')[1] for ln in fh.read().splitlines()}

    def test_no_clone_command_waits(self):
        d = Dir('clkill')
        try:
            d.put('clone-cmd.txt', 'no\n')
            self.assertEqual(self.main(d, 'clkill'), 0)
            self.assertEqual(self.lines(d), {'clone_command': 'WAITING', 'time': 'INFO'})
        finally:
            d.close()

    def test_a_missing_file_is_the_rigs(self):
        d = kill(hook=False)
        try:
            os.unlink(os.path.join(d.k, 'snaprow-ct.txt'))
            self.assertEqual(self.main(d, 'clkill'), 2)
            self.assertEqual(self.lines(d)['rig_error'], 'ERROR')
        finally:
            d.close()

    def test_a_publish_that_is_not_whole_is_the_rigs(self):
        for data in (snaprow(manifest='differs'), snaprow().replace(f'ref\t{H[0]}', f'ref\t{H[4]}')):
            d = kill(hook=False)
            try:
                d.put('snaprow-ct.txt', data)
                self.assertEqual(self.main(d, 'clkill'), 2)
            finally:
                d.close()

    def test_a_verdict_beats_a_rig_error(self):
        d = kill(hook=False)
        try:
            d.put('verdicts.tsv', 'daemon_ready\tserve ended\n')
            os.unlink(os.path.join(d.k, 'snaprow-ct.txt'))
            self.assertEqual(self.main(d, 'clkill'), 1)
        finally:
            d.close()

    def test_exit_0(self):
        d = kill(hook=False)
        try:
            self.assertEqual(self.main(d, 'clkill'), 0)
        finally:
            d.close()

    def test_not_a_course(self):
        d = kill(hook=False)
        try:
            self.assertEqual(self.main(d, 'cput'), 2)
        finally:
            d.close()

    def test_cache_check_hands_clone_courses_over(self):
        self.assertEqual(cc.CLONE_COURSES, kc.COURSES)
        self.assertFalse(set(cc.CLONE_COURSES) & set(cc.COURSES))


class FirstControl(unittest.TestCase):
    def test_caught_only_at_the_snapshot_of_a_whole_pool(self):
        self.assertEqual(kc.judge_first('snapshot', True, True)[0], 'CAUGHT')
        for args in ((None, True, True), ('snapshot', False, True), ('snapshot', True, False), ('import', False, True)):
            self.assertEqual(kc.judge_first(*args)[0], 'FAILED', args)


if __name__ == '__main__':
    unittest.main()
