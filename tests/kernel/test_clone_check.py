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
             man_out=MANIFEST, here=False, local=LOCAL):
        """A clone run LABEL that made VOL, with first commit FIRST, its facts and ct read through it."""
        facts = facts or label
        self.run(label, vol, 0, out=f'cloned /w/{label}: {SIZE} bytes, volume {local}, identity {"0" * 32}, '
                                    f'... ({placed}), a clone of the snapshot ct'
                                    + (kc.FOUND_HERE if here else '') + '\n',
                 listing=['clone', 'home.img', 'lock', 'present.map', 'remote', 'volume'])
        self.put(f'record-{label}.txt', record(first, name=self.name, vol=vol, local=local))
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
        self.why = {ln.split('\t')[0]: '\t'.join(ln.split('\t')[2:]) for ln in rep.lines}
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


USAGE = ('  skyzfsd clone --dir DIR ...\n'
         '  skyzfsd clone  ... [--kill-at pin|superblock|clone-base|commit|head|manifest|record|volume]\n')
KILL_LOCAL = 'cd' * 16  # a local volume other than the re-run's, for the tests of kept_record and kept_volume


def kill_left(d, step, k, vol, first):
    """The kill at STEP of VOL, as #210 leaves it (the amd64 artifact of run 47243415436, the review of #219)."""
    want_dir, want_man, bucket, _ = kc.KILL_LEFT[step]
    listing = {None: None, 'clone': ['clone'], 'volume': ['clone', 'home.img', 'lock', 'present.map', 'volume']}
    d.run(f'{step}-kill', vol, 137, err=f'skyzfsd: test hook --kill-at: killed at {step}\n',
          listing=listing[want_dir])
    if want_dir is not None:
        # Since #221 the re-run takes the record whole, at record as at
        # volume, so the kill's record names the re-run's local volume.
        d.put(f'record-{step}-kill.txt', record(first, name=d.name, vol=vol, local=LOCAL))
    if want_man:
        d.put(f'man-{step}-kill.out', MANIFEST)
    n = kc.BUCKET.index(bucket)
    d.put(f'of-{step}-kill.txt', of_text(vol, size=SIZE if n >= 1 else None, base=(SRC_ID, H[0]) if n >= 2 else None))
    d.put(f'log-{step}-kill.txt', log_text([(first, None, None)]) if n >= 3 else 'commit\tnone\n')
    d.put(f'log-{step}-kill.rc', '0\n')
    holders = ['clone:clk-again-clkill'] + [f'clone:clk-{s}-clkill' for s in kc.STEPS[:k + 1]]
    d.put(f'pins-{step}-kill.txt', ''.join(f'pin\t{p}\n' for p in sorted(holders)))


def kill(hook=True, may_wait=False):
    d = Dir('clkill')
    d.put('may-wait.txt', 'yes\n' if may_wait else 'no\n')
    d.put('clone-usage.txt', USAGE if hook else USAGE.splitlines(keepends=True)[0])
    d.made('again-1', 'clk-again-clkill', H[1], facts='x')
    d.made('again', 'clk-again-clkill', H[1], placed='found as a clone left it')
    d.put('kill-hook.txt', 'yes\n' if hook else 'no\n')
    if hook:
        for k, step in enumerate(kc.STEPS):
            vol = f'clk-{step}-clkill'
            kill_left(d, step, k, vol, H[2 + k % 8])
            placed = {'made': 'made', 'found': 'found as a clone left it'}[kc.KILL_LEFT[step][3]]
            holders = {'clone:clk-again-clkill'} | {f'clone:clk-{s}-clkill' for s in kc.STEPS[:k + 1]}
            d.made(step, vol, H[2 + k % 8], placed=placed, pins=holders, here=step == 'volume')
        d.run('record-again', 'clk-record-clkill', 0, listing=['clone'] + VOLUME_FILES + ['remote'],
              out='cloned /w/k-record: ... (found as a clone left it)' + kc.FOUND_HERE + '\n')
    return d


# Each refusal's words as the daemon gave them in run 47258761744, with
# the volume and bucket cut.
WHY = {
    'other': "the volume oth-clrefuse in object storage is not a clone. The name is another volume's.",
    'self': "the volume cut-clrefuse in object storage is the snapshot's own volume: a clone needs a name of its own.",
    'nosnap': 'the snapshot nosuch of cut-clrefuse is not published: there is no ref.',
    'othersnap': "the volume clr-a-clrefuse in object storage is a clone of another volume or snapshot. "
                 "The name is another volume's.",
    'manlen': 'the manifest of the snapshot ct of cut-clrefuse holds 832 bytes, and its row says 831: it is not the '
              'one the publish wrote.',
    'manhash': 'the manifest of the snapshot ct of cut-clrefuse does not have the hash its row records: it is not '
               'the one the publish wrote.',
}


def refused_err(label, why):
    return f'skyzfsd: /w/{label}: not cloned: volume clr-{label} (ID) in bucket B at E: {why} Nothing was made in ' \
           f'/w/{label}\n'


# The refusals decided before anything is placed, in #221's words
# (bins/skyzfsd/src/commands.rs, look_here, not_for_a_volume and
# write_unit_on), and what each directory held before.
VOLUME_FILES = ['home.img', 'lock', 'present.map', 'volume']
HERE = {
    'dother': ('/w/k-r-mb holds the clone clr-mb-clrefuse of the snapshot ct of cut-clrefuse, not this clone. '
               'Nothing was done', ['clone'] + VOLUME_FILES + ['remote']),
    'dcreate': ("/w/k-r-cr holds a volume with no clone's record (/w/k-r-cr/clone), so it is not a clone this command "
                "made: a clone writes its record before its volume. Clone into another directory; removing /w/k-r-cr "
                "would lose that volume's data. Nothing was done", VOLUME_FILES),
    'dstray': ('/w/k-r-st holds stray, which neither a clone nor a create leaves there. Clone into an empty directory. '
               'Nothing was done', ['stray']),
    'wunit': ("/w/k-wu-mnt/k is on a file system with blocks of 131072 bytes: a volume's write unit must be at least "
              "the file system's block, and it is a power of two of at most 65536 bytes. Nothing was done", None),
    # Refused by the place, which only finds (bins/skyzfsd/src/clone.rs, place_within, and placed).
    'dnoplace': ('/w/k-r-np: not cloned: volume clr-np-clrefuse (ID) in bucket B at E: volume clr-np-clrefuse (ID) in '
                 'bucket B at E is not there, where the record of this clone in the directory says it was placed: it '
                 'is in another endpoint or bucket, or was removed. Nothing was pinned or made. Nothing was made in '
                 '/w/k-r-np', ['clone']),
}
# manback's finished clone asked of another bucket (bins/skyzfsd/src/commands.rs, other_place).
# Asked under another name of the same endpoint (#225's review, S1): E2 for E.
REMOTE_WHY = ("/w/k-r-mb holds this clone's volume, but its place in object storage (/w/k-r-mb/remote) names volume "
              "clr-mb-clrefuse (ID) in bucket B at E, not volume clr-mb-clrefuse (ID) in bucket B at E2. "
              "Nothing was done")
REMOTE = 'skyzfs-remote 1\nendpoint E\nbucket B\nvolume clr-mb-clrefuse\nid ID\n'
# The file `remote` as skyzfsd writes it (tests/fixtures/remote, M4.5f step f5).
REMOTE_FIXTURES = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'fixtures', 'remote')
MB_FILES = ['clone'] + VOLUME_FILES + ['remote']
MB_RECORD = record(H[1], name='clrefuse', vol='clr-mb-clrefuse')
# The records the refusals' directories held: manback's (dother), and
# manback's renamed to clr-np (dnoplace).
HELD_RECORD = {'dother': MB_RECORD, 'dnoplace': record(H[1], name='clrefuse', vol='clr-np-clrefuse')}
# The daemon's sentences of a kept clone (bins/skyzfsd/src/commands.rs, with Remote's Display).
KEPT = ('The clone volume clr-mb-clrefuse (01KB0000000000000000000000) in bucket skyzfs-cache-x at '
        'http://127.0.0.1:9000 is in object storage, and the same command takes it again',
        'The clone volume clr-mb-clrefuse (01KB0000000000000000000000) in bucket skyzfs-cache-x at '
        'http://127.0.0.1:9000 is in object storage, pinned, and the same clone into another directory takes it')
FOUND_OUT = 'cloned /w/k-r-mb: ... (found as a clone left it)' + kc.FOUND_HERE + '\n'


def here_refused(d, label, err=None, listing=None, before=None, pins=None, of=None, log='commit\tnone\n', rc=1,
                 rec_after=''):
    """The refusal LABEL as M3.2f leaves it: refused, the directory and its record as before, nothing of the clone
    anywhere. rec_after: the record after ('' for the one before, None for none)."""
    vol = f'clr-{label}-clrefuse'
    why, held = HERE[label]
    d.run(label, vol, rc, err=f'skyzfsd: {why if err is None else err}\n', listing=held if listing is None else
          listing)
    for fn in (f'record-{label}.before', f'record-{label}.txt'):
        if os.path.exists(os.path.join(d.k, fn)):
            os.unlink(os.path.join(d.k, fn))
    if label in HELD_RECORD:
        d.put(f'record-{label}.before', HELD_RECORD[label])
    after = HELD_RECORD.get(label) if rec_after == '' else rec_after
    if after is not None:
        d.put(f'record-{label}.txt', after)
    before = held if before is None else before
    d.put(f'clone-{label}.before', 'absent\n' if before is None else ''.join(f'{x}\n' for x in before))
    d.put(f'of-{label}.txt', of_text(vol, size=None, base=None) if of is None else of)
    d.put(f'log-{label}.txt', log)
    d.put(f'log-{label}.rc', '0\n')
    d.put(f'pins-{label}.txt', ''.join(f'pin\t{p}\n' for p in sorted(pins or {'clone:clr-mb-clrefuse'})))


def remote_refused(d, err=REMOTE_WHY, rc=1, listing=MB_FILES, after=REMOTE, of=None, log=None, pins=None,
                   of0=None, log0=None, pins0=None, before=REMOTE, rec_after=MB_RECORD, man_out=None,
                   ctl_man=MANIFEST):
    """dremote as #221 leaves it: refused, the directory, its record and its file remote as before, no
    --manifest-out, the bucket's clr-mb the same before (dremote-0) and after (dremote); then dremotectl finds it and
    writes the published manifest to its --manifest-out (CTL_MAN; None: not written)."""
    vol = 'clr-mb-clrefuse'
    d.run('dremote', vol, rc, err=f'skyzfsd: {err}\n', listing=listing)
    d.put('record-dremote.before', MB_RECORD)
    if os.path.exists(os.path.join(d.k, 'record-dremote.txt')):
        os.unlink(os.path.join(d.k, 'record-dremote.txt'))
    if rec_after is not None:
        d.put('record-dremote.txt', rec_after)
    d.run('dremotectl', vol, 0, out=FOUND_OUT, listing=MB_FILES)
    for fn, data in (('man-dremote.out', man_out), ('man-dremotectl.out', ctl_man)):
        if os.path.exists(os.path.join(d.k, fn)):
            os.unlink(os.path.join(d.k, fn))
        if data is not None:
            d.put(fn, data)
    d.put('clone-dremote.before', ''.join(f'{x}\n' for x in MB_FILES))
    d.put('remote-dremote.before', before)
    d.put('remote-dremote.after', 'absent\n' if after is None else after)
    held = {'clone:clr-mb-clrefuse', 'clone:clr-a-clrefuse'}
    for facts, o, lg, p in (('dremote-0', of0, log0, pins0), ('dremote', of, log, pins)):
        d.put(f'of-{facts}.txt', of_text(vol) if o is None else o)
        d.put(f'log-{facts}.txt', log_text([(H[1], None, None)]) if lg is None else lg)
        d.put(f'log-{facts}.rc', '0\n')
        d.put(f'pins-{facts}.txt', ''.join(f'pin\t{x}\n' for x in sorted(held if p is None else p)))
    # node B's clone-of through the other name: what the course's endpoint gave before the run.
    d.put('of-dremote-ep.txt', of_text(vol) if of0 is None else of0)
    d.put('of-dremote-ep.rc', '0\n')


def refuse():
    d = Dir('clrefuse')
    for label in kc.REFUSED:
        d.run(label, f'clr-{label}', 1, err=refused_err(label, WHY[label]))
    d.made('manback', 'clr-mb-clrefuse', H[1], facts='refuse', pins={'clone:clr-mb-clrefuse', 'clone:clr-a-clrefuse'})
    d.put('pins-refuse2.txt', 'pin\tnone\n')
    d.run('empty', 'clr-e0-clrefuse', 1, err='ct0 has no ZFS manifest: --without-manifest clones it all the same')
    d.run('emptyok', 'clr-e-clrefuse', 0, out='cloned (made), with no manifest: best effort, and no restore\n',
          listing=['clone', 'remote'])
    d.put('man-emptyok.out', '')
    d.put('pins-refuse0.txt', 'pin\tclone:clr-e-clrefuse\n')
    for label in kc.HERE_REFUSED:
        here_refused(d, label)
    remote_refused(d)
    d.put('wunit-bsize.txt', '131072\n')
    d.run('wunitok', 'clr-wunit-clrefuse', 0, out='cloned /w/k-r-wu: ... (made), a clone of the snapshot ct\n',
          listing=['clone'] + VOLUME_FILES + ['remote'])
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

    def test_a_start_the_course_does_not_record_is_the_rigs_error(self):
        for fn, key in (('start-ctl.txt', 'ctl_labels_absent'), ('start-1.txt', 'labels_present')):
            for said in ('', 'arbitrary', 'Ready'):
                d = plain()
                try:
                    d.put(fn, f'{said}\n')
                    v = d.judge()
                    self.assertEqual(v[key], 'ERROR', (fn, said))
                    self.assertEqual([k for k, x in v.items() if x not in ('ok', 'CAUGHT')], [key], (fn, said))
                finally:
                    d.close()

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
            self.assertEqual([k for k, x in v.items() if x != 'ok'], [])
            for step in kc.STEPS:
                for key in ('kill', 'left', 'rerun', 'said', 'shape', 'reads'):
                    self.assertIn(f'{key}_{step}', v)
            for key in ('again_first', 'again_found', 'shape_again', 'reads_again', 'kill_steps', 'kept_record',
                        'kept_volume', 'found_record'):
                self.assertEqual(v[key], 'ok')
        finally:
            d.close()

    def test_without_the_hook_kills_fail_even_for_daemon_ref(self):
        # The next look at #219, S3: WAITING only where there is no clone at all.
        for may_wait in (True, False):
            d = kill(hook=False, may_wait=may_wait)
            try:
                v = d.judge()
                self.assertEqual(v['kills'], 'FAILED')
                self.assertFalse(any(k.startswith(('kill_', 'left_')) for k in v))
            finally:
                d.close()

    def failed(self, change, want):
        """The lines FAILED once CHANGE(d) has changed a course that went as it should."""
        d = kill()
        try:
            change(d)
            return self.assertEqual([k for k, x in d.judge().items() if x == 'FAILED'], want)
        finally:
            d.close()

    def test_the_help_lists_other_steps(self):
        for usage in (USAGE.replace('|volume]', ']'), USAGE.replace('record|volume', 'volume|record'),
                      USAGE.replace('volume]', 'volume|later]'), USAGE.replace('--kill-at ', '--kill-at-upload ')):
            self.failed(lambda d: d.put('clone-usage.txt', usage), ['kill_steps'])

    def test_every_kill_landed_before_anything(self):
        # The review of #219, B1 (b): each hook fired before its step wrote
        # anything: every directory absent, nothing in the bucket, every
        # re-run made.
        def early(d):
            for k, step in enumerate(kc.STEPS):
                vol = f'clk-{step}-clkill'
                d.run(f'{step}-kill', vol, 137, err=f'skyzfsd: test hook --kill-at: killed at {step}\n')
                for fn in (f'record-{step}-kill.txt', f'man-{step}-kill.out'):
                    if os.path.exists(os.path.join(d.k, fn)):
                        os.unlink(os.path.join(d.k, fn))
                d.put(f'of-{step}-kill.txt', of_text(vol, size=None, base=None))
                d.put(f'log-{step}-kill.txt', 'commit\tnone\n')
                d.put(f'pins-{step}-kill.txt', 'pin\tclone:clk-again-clkill\n')
                d.put(f'clone-{step}.out', f'cloned /w/{step}: {SIZE} bytes, volume {LOCAL}, ... (made), a clone of '
                                           f'the snapshot ct\n')
        # Every left_; said_ where the re-run must find the clone; kept_
        # where the kill must have left a record.
        self.failed(early, [f'{key}_{s}' for s in kc.STEPS for key in ('left', 'said', 'kept')
                            if key == 'left' or (key == 'said' and kc.KILL_LEFT[s][3] == 'found')
                            or (key == 'kept' and s in ('record', 'volume'))])

    def test_the_volume_is_not_taken_back(self):
        # B1 (a): at volume the re-run throws the volume away and makes a
        # new one: a new local id, and no word of the volume found.
        def lost(d):
            d.made('volume', 'clk-volume-clkill', H[2 + 7], placed='found as a clone left it', local='ef' * 16,
                   pins={'clone:clk-again-clkill'} | {f'clone:clk-{s}-clkill' for s in kc.STEPS})
        self.failed(lost, ['said_volume', 'kept_volume'])

    def test_each_kill_left_something_else(self):
        cases = (
            # The pin missing at pin; a superblock already at pin.
            ('pin', 'pins-pin-kill.txt', 'pin\tclone:clk-again-clkill\n'),
            ('pin', 'of-pin-kill.txt', of_text('clk-pin-clkill', base=None)),
            # A clone base at superblock; none at clone-base.
            ('superblock', 'of-superblock-kill.txt', of_text('clk-superblock-clkill')),
            ('clone-base', 'of-clone-base-kill.txt', of_text('clk-clone-base-clkill', base=None)),
            # A head at commit; none at head.
            ('commit', 'log-commit-kill.txt', log_text([(H[5], None, None)])),
            ('head', 'log-head-kill.txt', 'commit\tnone\n'),
            # A head the re-run did not keep.
            ('manifest', 'log-manifest-kill.txt', log_text([(H[9], None, None)])),
            # A clone base with no superblock: not a prefix.
            ('clone-base', 'of-clone-base-kill.txt', of_text('clk-clone-base-clkill', size=None)),
            # node B could not read head's commit.
            ('head', 'log-head-kill.rc', '4\n'),
            # The directory: made at head, the record missing at record, remote at volume.
            ('head', 'clone-head-kill.dir', 'clone\n'),
            ('record', 'clone-record-kill.dir', 'absent\n'),
            ('volume', 'clone-volume-kill.dir', 'clone\nremote\nvolume\n'),
            ('volume', 'clone-volume-kill.dir', 'clone\n'),
            # --manifest-out: written before the manifest step, not at it.
            ('commit', 'man-commit-kill.out', MANIFEST),
            ('manifest', 'man-manifest-kill.out', MANIFEST + b'x'),
        )
        for step, fn, data in cases:
            self.failed(lambda d: d.put(fn, data), [f'left_{step}'])
        self.failed(lambda d: os.unlink(os.path.join(d.k, 'man-manifest-kill.out')), ['left_manifest'])

    def test_said(self):
        out = f'cloned /w/x: {SIZE} bytes, volume {LOCAL}, ... '
        for step, said in (('commit', '(found as a clone left it)'), ('head', '(made)'),
                           ('record', '(found as a clone left it)' + kc.FOUND_HERE),
                           ('volume', '(found as a clone left it)'), ('pin', '(made)' + kc.FOUND_HERE)):
            self.failed(lambda d: d.put(f'clone-{step}.out', out + said + '\n'), [f'said_{step}'])

    def test_kept(self):
        rec = record(H[2 + 6], name='clkill', vol='clk-record-clkill')
        self.failed(lambda d: d.put('record-record-kill.txt', rec.replace(f'base {H[8]}', f'base {H[5]}')),
                    ['kept_record'])
        self.failed(lambda d: os.unlink(os.path.join(d.k, 'record-record-kill.txt')), ['kept_record'])
        # Since #221 the re-run takes the record whole, its local volume
        # included, at record as at volume.
        self.failed(lambda d: d.put('record-record-kill.txt', rec.replace(f'local-volume {LOCAL}',
                                                                          f'local-volume {KILL_LOCAL}')), ['kept_record'])
        self.failed(lambda d: d.put('record-volume-kill.txt', record(H[9], name='clkill', vol='clk-volume-clkill',
                                                                     local=KILL_LOCAL)), ['kept_volume'])

    def test_a_third_run_at_record_finds_its_volume(self):
        # #225's review, S4: the identity from the disk, by the daemon's own look.
        for how, change in {
                'refused': lambda d: d.run('record-again', 'clk-record-clkill', 1, err='no'),
                'made': lambda d: d.run('record-again', 'clk-record-clkill', 0, out='cloned (made)\n'),
                'found, not here': lambda d: d.run('record-again', 'clk-record-clkill', 0,
                                                   out='cloned (found as a clone left it)\n'),
                # #225's review, N4: the words of a found clone with a
                # status that is not 0.
                'found here, ended 1': lambda d: d.run('record-again', 'clk-record-clkill', 1,
                                                       out='cloned (found as a clone left it)' + kc.FOUND_HERE + '\n'),
                'not run': lambda d: os.unlink(os.path.join(d.k, 'clone-record-again.rc')),
        }.items():
            self.failed(change, ['found_record'])

    def test_exact_pins(self):
        # A re-run that also pinned under another holder (S2), and one
        # holder lost.
        self.failed(lambda d: d.put('pins-head.txt', ''.join(
            f'pin\t{p}\n' for p in sorted({'clone:clk-again-clkill', 'clone:other'} |
                                          {f'clone:clk-{s}-clkill' for s in kc.STEPS[:5]}))), ['shape_head'])
        self.failed(lambda d: d.put('pins-record.txt', 'pin\tclone:clk-record-clkill\n'), ['shape_record'])

    def test_exact_pins_after_each_kill(self):
        # The next look at #219, S1: a stray pin the re-run drops, a pin
        # of the clone's own lost, one of a clone made before lost.
        for step in kc.STEPS:
            k = kc.STEPS.index(step)
            holders = {'clone:clk-again-clkill'} | {f'clone:clk-{s}-clkill' for s in kc.STEPS[:k + 1]}
            for pins in (holders | {'clone:stray'}, holders - {f'clone:clk-{step}-clkill'},
                         holders - {'clone:clk-again-clkill'}):
                self.failed(lambda d: d.put(f'pins-{step}-kill.txt', ''.join(f'pin\t{p}\n' for p in sorted(pins))),
                            [f'left_{step}'])

    def test_a_shard_size_of_its_own(self):
        other = of_text('clk-head-clkill').replace(f'\t{4 << 20}\n', f'\t{8 << 20}\n')
        self.failed(lambda d: d.put('of-head.txt', other), ['shape_head'])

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
            # The re-run committed again: the kill's head is not its head.
            d.put('log-manifest.txt', log_text([(H[1], H[0], 3), (H[0], None, None)]))
            self.assertEqual([k for k, x in d.judge().items() if x == 'FAILED'], ['left_manifest', 'shape_manifest'])
        finally:
            d.close()


class Refuse(unittest.TestCase):
    def test_as_it_should_go(self):
        d = refuse()
        try:
            v = d.judge()
            self.assertEqual([k for k, x in v.items() if x != 'ok'], [])
            self.assertEqual(list(v), [f'refused_{x}' for x in kc.REFUSED]
                             + ['ctl_manifest_back'] + [f'here_{x}' for x in kc.HERE_REFUSED]
                             + ['here_dremote', 'ctl_dremote', 'wunit_made_after', 'empty_refused',
                                'empty_best_effort'])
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
                        d.run(label, vol, 1, listing=['clone.new.0123456789abcdef0123456789abcdef'])
                    else:
                        fn = 'pins-refuse2.txt' if label == 'othersnap' else 'pins-refuse.txt'
                        with open(os.path.join(d.k, fn), 'a') as fh:
                            fh.write(f'pin\tclone:{vol}\n')
                    v = d.judge()
                    self.assertEqual([k for k, x in v.items() if x == 'FAILED'], [f'refused_{label}'], (label, how))
                finally:
                    d.close()

    def here_failed(self, change):
        d = refuse()
        try:
            change(d)
            return [k for k, x in d.judge().items() if x == 'FAILED']
        finally:
            d.close()

    def test_each_refusal_before_anything_is_placed(self):
        # M3.2f: what DIR holds, or its file system, decides before the
        # pin; each such refusal leaves nothing anywhere.
        for label in kc.HERE_REFUSED:
            why, held = HERE[label]
            other = HERE['dstray' if label != 'dstray' else 'dcreate'][0]
            changes = {
                'made': lambda d: here_refused(d, label, rc=0, err=''),
                'another reason': lambda d: here_refused(d, label, err=other),
                'no word of nothing done': lambda d: here_refused(
                    d, label, err=why.replace(kc.NOTHING_SAID.get(label, kc.NOTHING_DONE), '')),
                'kept in object storage': lambda d: here_refused(d, label, err=why + '. ' + KEPT[0]),
                'kept and pinned': lambda d: here_refused(d, label, err=why + '. ' + KEPT[1]),
                'the directory changed': lambda d: here_refused(d, label, listing=(held or []) + ['clone.new.0123456789abcdef0123456789abcdef']),
                'pinned': lambda d: here_refused(d, label, pins={'clone:clr-mb-clrefuse', f'clone:clr-{label}-clrefuse'}),
                'a superblock in the bucket': lambda d: here_refused(d, label, of=of_text(f'clr-{label}-clrefuse',
                                                                                       base=None)),
                'a clone base in the bucket': lambda d: here_refused(d, label, of=of_text(f'clr-{label}-clrefuse',
                                                                                        size=None)),
                'a head in the bucket': lambda d: here_refused(d, label, log=log_text([(H[1], None, None)])),
            }
            for how, change in changes.items():
                self.assertEqual(self.here_failed(change), [f'here_{label}'], (label, how))
        self.assertEqual(self.here_failed(lambda d: os.unlink(os.path.join(d.k, 'clone-dstray.rc'))),
                         ['here_dstray'])

    def test_a_record_of_a_clone_not_in_the_bucket_says_so_in_its_own_words(self):
        # "Nothing was done" alone is not the place's refusal; the
        # record's place refusing says nothing was pinned or made.
        why = HERE['dnoplace'][0].replace('Nothing was pinned or made', 'Nothing was done')
        self.assertEqual(self.here_failed(lambda d: here_refused(d, 'dnoplace', err=why)), ['here_dnoplace'])
        # The record left as it was is the directory as before; a record
        # taken away, or a volume made beside it, is not.
        for listing in ([], ['clone'] + VOLUME_FILES):
            self.assertEqual(self.here_failed(lambda d: here_refused(
                d, 'dnoplace', listing=listing, rec_after=HELD_RECORD['dnoplace'] if listing else None)),
                ['here_dnoplace'], listing)

    def test_a_finished_clone_asked_of_another_place(self):
        # #221's review, F1: the file remote is read before the place;
        # refused with the directory, remote and the bucket as they were.
        other = HERE['dstray'][0]
        missing = "/w/k-r-mb: not cloned: volume clr-mb-clrefuse (ID) in bucket B-elsewhere at E: reading the head " \
                  "of volume clr-mb-clrefuse: the bucket does not exist. Nothing was made in /w/k-r-mb"
        changes = {
            'taken': lambda d: remote_refused(d, rc=0, err=''),
            'another exit, the same words': lambda d: remote_refused(d, rc=2),
            'another reason': lambda d: remote_refused(d, err=other),
            'the bucket missing': lambda d: remote_refused(d, err=missing),
            'the place asked': lambda d: remote_refused(d, err=REMOTE_WHY.replace('B at E2.', 'B at E.')),
            'another place than remote names': lambda d: remote_refused(d, err=REMOTE_WHY.replace('B at E, not',
                                                                                                  'B9 at E, not')),
            '--manifest-out written': lambda d: remote_refused(d, man_out=MANIFEST),
            '--manifest-out written empty': lambda d: remote_refused(d, man_out=''),
            'its record changed': lambda d: remote_refused(d, rec_after=MB_RECORD.replace('base ', 'base 0')),
            'its record gone': lambda d: remote_refused(d, rec_after=None,
                                                        listing=[x for x in MB_FILES if x != 'clone']),
            'its record in CRLF': lambda d: remote_refused(d, rec_after=MB_RECORD.replace('\n', '\r\n')),
            'no word of nothing done': lambda d: remote_refused(d, err=REMOTE_WHY.replace('Nothing was done', '')),
            'kept in object storage': lambda d: remote_refused(d, err=REMOTE_WHY + '. ' + KEPT[0]),
            'kept and pinned': lambda d: remote_refused(d, err=REMOTE_WHY + '. ' + KEPT[1]),
            'the directory changed': lambda d: remote_refused(d, listing=MB_FILES + ['clone.new.' + '0' * 32]),
            'the directory gone': lambda d: remote_refused(d, listing=None, rec_after=None),
            'remote rewritten': lambda d: remote_refused(d, after=REMOTE.replace('endpoint E', 'endpoint E2')),
            'remote gone': lambda d: remote_refused(d, after=None),
            # #225's review, N1; Astra on 5a8295c: held as bytes.
            'remote in CRLF': lambda d: remote_refused(d, after=REMOTE.replace('\n', '\r\n')),
            'remote with no last newline': lambda d: remote_refused(d, after=REMOTE.rstrip('\n')),
            'the superblock gone': lambda d: remote_refused(d, of=of_text('clr-mb-clrefuse', size=None)),
            'a commit more': lambda d: remote_refused(d, log=log_text([(H[2], H[1], 9), (H[1], None, None)])),
            'its pin let go': lambda d: remote_refused(d, pins={'clone:clr-a-clrefuse'}),
            'nothing there before': lambda d: remote_refused(d, log0='commit\tnone\n', log='commit\tnone\n'),
            'no pin before': lambda d: remote_refused(d, pins0={'clone:clr-a-clrefuse'},
                                                      pins={'clone:clr-a-clrefuse'}),
        }
        for how, change in changes.items():
            self.assertEqual(self.here_failed(change), ['here_dremote'], how)
        self.assertEqual(self.here_failed(lambda d: os.unlink(os.path.join(d.k, 'clone-dremote.rc'))),
                         ['here_dremote'])

    def test_the_write_unit_case_rests_on_the_datasets_block(self):
        # A dataset whose block a write unit can be shows nothing of the
        # check: here_wunit is the rig's error, and the lines after it are
        # judged all the same (#225's review, S2). A refusal naming
        # another block: FAILED.
        d = refuse()
        try:
            d.put('wunit-bsize.txt', '65536\n')
            here_refused(d, 'dnoplace', rc=0, err='')
            d.run('emptyok', 'clr-e-clrefuse', 1, err='no')
            v = d.judge()
            self.assertEqual(v['here_wunit'], 'ERROR')
            self.assertEqual([k for k, x in v.items() if x == 'FAILED'], ['here_dnoplace', 'empty_best_effort'])
            self.assertIn('here_dremote', v)
        finally:
            d.close()
        self.assertEqual(self.here_failed(lambda d: here_refused(
            d, 'wunit', err=HERE['wunit'][0].replace('131072', '262144'))), ['here_wunit'])

    def test_a_record_the_directory_held_stays_byte_for_byte(self):
        # Astra's P2 and #225's review, S3: the listing alone would not
        # see a record written over in place.
        # Astra on a2bea50: compared as bytes, so a line ending changed
        # in place is seen.
        for label in ('dother', 'dnoplace'):
            held = HERE[label][1]
            for how, after, listing in (
                    ('changed', HELD_RECORD[label].replace('base ', 'base 0'), None),
                    ('gone', None, [x for x in held if x != 'clone']),
                    ('cut short', HELD_RECORD[label][:40], None),
                    ('its lines end in CRLF', HELD_RECORD[label].replace('\n', '\r\n'), None)):
                self.assertEqual(self.here_failed(lambda d: here_refused(d, label, rec_after=after,
                                                                         listing=listing)),
                                 [f'here_{label}'], (label, how))
        # A directory with no record must not gain one.
        self.assertEqual(self.here_failed(lambda d: here_refused(d, 'dstray', rec_after=MB_RECORD,
                                                                 listing=['stray', 'clone'])),
                         ['here_dstray'])

    def test_a_copy_of_a_record_against_its_listing_is_the_rigs(self):
        # Astra on a2bea50: a copy missing where the listing names clone,
        # or there where it does not, is missing evidence, not a record
        # unchanged or gained. That line alone is ERROR.
        def errs(change):
            d = refuse()
            try:
                change(d)
                return {k: x for k, x in d.judge().items() if x != 'ok'}
            finally:
                d.close()
        self.assertEqual(errs(lambda d: here_refused(d, 'dother', rec_after=None)), {'here_dother': 'ERROR'})
        self.assertEqual(errs(lambda d: os.unlink(os.path.join(d.k, 'record-dother.before'))),
                         {'here_dother': 'ERROR'})
        self.assertEqual(errs(lambda d: here_refused(d, 'dstray', rec_after=MB_RECORD)), {'here_dstray': 'ERROR'})
        self.assertEqual(errs(lambda d: d.put('record-dstray.before', MB_RECORD)), {'here_dstray': 'ERROR'})
        self.assertEqual(errs(lambda d: remote_refused(d, rec_after=None)), {'here_dremote': 'ERROR'})
        self.assertEqual(errs(lambda d: os.unlink(os.path.join(d.k, 'record-dremote.before'))),
                         {'here_dremote': 'ERROR'})

    def test_no_other_name_for_the_endpoint_is_the_rigs(self):
        # Astra on a2bea50: with no other name for the course's endpoint,
        # the pair is not run, and both its lines are ERROR.
        d = refuse()
        try:
            d.put('dremote.skipped', 'no other name for the course\'s endpoint http://h9:9000\n')
            v = d.judge()
            self.assertEqual({k: x for k, x in v.items() if x != 'ok'},
                             {'here_dremote': 'ERROR', 'ctl_dremote': 'ERROR'})
        finally:
            d.close()

    def test_the_same_command_with_the_courses_endpoint_finds_it(self):
        # #225's review, S1: the pair differs in the endpoint alone.
        for how, change in {
                'refused': lambda d: d.run('dremotectl', 'clr-mb-clrefuse', 1, err='no'),
                'made': lambda d: d.run('dremotectl', 'clr-mb-clrefuse', 0, out='cloned (made)\n'),
                'found, not here': lambda d: d.run('dremotectl', 'clr-mb-clrefuse', 0,
                                                   out='cloned (found as a clone left it)\n'),
                'not run': lambda d: os.unlink(os.path.join(d.k, 'clone-dremotectl.rc')),
                # Astra on a2bea50: the found clone writes the published
                # manifest, as found_record's does.
                'no --manifest-out': lambda d: remote_refused(d, ctl_man=None),
                '--manifest-out empty': lambda d: remote_refused(d, ctl_man=b''),
                '--manifest-out another manifest': lambda d: remote_refused(d, ctl_man=MANIFEST + b'x\n'),
                '--manifest-out in CRLF': lambda d: remote_refused(d, ctl_man=MANIFEST.replace(b'\n', b'\r\n')),
                # #225's review, N4.
                '--manifest-out without its last newline': lambda d: remote_refused(d, ctl_man=MANIFEST[:-1]),
                'found here, ended 1': lambda d: d.run('dremotectl', 'clr-mb-clrefuse', 1, out=FOUND_OUT,
                                                       listing=MB_FILES),
        }.items():
            self.assertEqual(self.here_failed(change), ['ctl_dremote'], how)

    def test_the_other_name_must_reach_the_courses_bucket(self):
        # #225's review, N2; Astra on 5a8295c: a name that serves something
        # else shows nothing of the look, so an ok of here_dremote is the
        # rig's error. The control does not use the other name and is
        # judged as usual (#225's third look, D1).
        def errs(change):
            d = refuse()
            try:
                change(d)
                return {k: x for k, x in d.judge().items() if x != 'ok'}
            finally:
                d.close()
        vol = 'clr-mb-clrefuse'
        nothing = of_text(vol, size=None, base=None)
        for how, change in {
                'not read': lambda d: os.unlink(os.path.join(d.k, 'of-dremote-ep.rc')),
                'no output kept': lambda d: os.unlink(os.path.join(d.k, 'of-dremote-ep.txt')),
                'refused': lambda d: (d.put('of-dremote-ep.rc', '3\n'), d.put('of-dremote-ep.txt', 'no bucket\n')),
                'ended 3, its output the same': lambda d: d.put('of-dremote-ep.rc', '3\n'),
                'another volume': lambda d: d.put('of-dremote-ep.txt', of_text('clr-mb-clrefuse', size=None)),
                # #225's third look, D2; Astra on 70b16e4: two reads that
                # find nothing are the same bytes from any bucket.
                'both reads find nothing': lambda d: remote_refused(d, of0=nothing, of=nothing),
                'both find no clone base': lambda d: remote_refused(d, of0=of_text(vol, base=None),
                                                                    of=of_text(vol, base=None)),
                'both find no superblock': lambda d: remote_refused(d, of0=of_text(vol, size=None),
                                                                    of=of_text(vol, size=None)),
                'both find another commit': lambda d: remote_refused(d, of0=of_text(vol, base=(SRC_ID, H[1])),
                                                                     of=of_text(vol, base=(SRC_ID, H[1]))),
                'both find another size': lambda d: remote_refused(d, of0=of_text(vol, size=SIZE * 2),
                                                                   of=of_text(vol, size=SIZE * 2)),
                'the course\'s read is not node B\'s': lambda d: remote_refused(d, of0='garbage\n', of=nothing),
                'the course\'s read is not UTF-8': lambda d: remote_refused(d, of0=b'volume\t\xff\n', of=nothing),
        }.items():
            self.assertEqual(errs(change), {'here_dremote': 'ERROR'}, how)

    def test_the_other_name_must_reach_manbacks_own_clone(self):
        # Astra on 44aae9a: clr-a is a clone of the same snapshot, with the
        # same superblock and clone base; only its volume id tells it from
        # manback's, which manback's record names.
        def errs(change):
            d = refuse()
            try:
                change(d)
                return {k: x for k, x in d.judge().items() if x != 'ok'}
            finally:
                d.close()
        sib = of_text('clr-a-clrefuse')
        odd = 'not a record\n'
        for how, change in {
                'every read of the sibling': lambda d: remote_refused(d, of0=sib, of=sib),
                'manback\'s record not of version 1': lambda d: (remote_refused(d, rec_after=odd),
                                                                d.put('record-dremote.before', odd)),
                'manback\'s record not UTF-8': lambda d: (remote_refused(d, rec_after=b'\xff\n'),
                                                         d.put('record-dremote.before', b'\xff\n')),
        }.items():
            self.assertEqual(errs(change), {'here_dremote': 'ERROR'}, how)
        d = refuse()
        try:
            remote_refused(d, of0=sib, of=sib)
            d.judge()
            self.assertIn('another clone\'s', d.why['here_dremote'])
        finally:
            d.close()

    def test_the_other_names_read_is_held_against_the_read_before_the_run(self):
        # The review's fourth look, V12: the read through the other name is
        # compared with the course's read before the run (of-dremote-0), not
        # with the one after it, which the run may have changed.
        vol = 'clr-mb-clrefuse'
        changed = of_text(vol, size=SIZE * 2)
        for how, ep, says in (('the other name reads as after the run', changed, True),
                              ('the other name reads as before the run', of_text(vol), False)):
            d = refuse()
            try:
                remote_refused(d, of=changed)
                d.put('of-dremote-ep.txt', ep)
                self.assertEqual(d.judge().get('here_dremote'), 'FAILED', how)
                self.assertIn('what the bucket holds of', d.why['here_dremote'], how)
                self.assertEqual('differs from the course\'s endpoint\'s' in d.why['here_dremote'], says, how)
            finally:
                d.close()

    def test_a_written_manifest_stands_where_the_bucket_was_not_read(self):
        # Astra on 44aae9a: the --manifest-out a refused run wrote is
        # evidence of its own; a baseline missing or unreadable is added to
        # the verdict, not put in its place.
        def got(change, man_out):
            d = refuse()
            try:
                remote_refused(d, man_out=man_out)
                change(d)
                return {k: x for k, x in d.judge().items() if x != 'ok'}, d.why.get('here_dremote', '')
            finally:
                d.close()
        for how, change in {
                'no baseline': lambda d: os.unlink(os.path.join(d.k, 'of-dremote-0.txt')),
                'a baseline line cut short': lambda d: d.put('of-dremote-0.txt', 'volume\tclr-mb-clrefuse\nsuper'),
                'no read after': lambda d: os.unlink(os.path.join(d.k, 'of-dremote.txt')),
                'no pins before': lambda d: os.unlink(os.path.join(d.k, 'pins-dremote-0.txt')),
                'no log after': lambda d: d.put('log-dremote.txt', 'commit\tshort\n'),
                'no copy of remote before': lambda d: os.unlink(os.path.join(d.k, 'remote-dremote.before')),
                'a copy of remote not UTF-8': lambda d: (d.put('remote-dremote.before', b'skyzfs-remote 1\n\xff\n'),
                                                         d.put('remote-dremote.after', b'skyzfs-remote 1\n\xff\n')),
                'no record after': lambda d: os.unlink(os.path.join(d.k, 'record-dremote.txt')),
        }.items():
            v, line = got(change, MANIFEST)
            self.assertEqual(v.get('here_dremote'), 'FAILED', how)
            self.assertIn('wrote --manifest-out', line, how)
            self.assertIn('and not read: ', line, how)
            v, line = got(change, None)
            self.assertEqual(v, {'here_dremote': 'ERROR'}, how)
            self.assertIn('not judged', line, how)

    def test_each_fact_read_is_judged_where_another_is_not(self):
        # Codex on 8e5ddf7: a file the rig cannot read leaves out only what
        # rests on it; a fault the others show is FAILED, with it named.
        def got(change):
            d = refuse()
            try:
                change(d)
                return d.judge().get('here_dremote'), d.why.get('here_dremote', '')
            finally:
                d.close()
        lost = {'clone:clr-a-clrefuse'}
        other = REMOTE.replace('bucket B\n', 'bucket B2\n')
        for how, change, says in (
                ('a pin lost, the log after cut short',
                 lambda d: (remote_refused(d, pins=lost), d.put('log-dremote.txt', 'commit\tshort\n')),
                 "pins ['clone:clr-a-clrefuse'] after"),
                ('a pin lost, the read after missing',
                 lambda d: (remote_refused(d, pins=lost), os.unlink(os.path.join(d.k, 'of-dremote.txt'))),
                 "pins ['clone:clr-a-clrefuse'] after"),
                ('the read of the clone changed, the pins before missing',
                 lambda d: (remote_refused(d, of=of_text('clr-mb-clrefuse', size=SIZE * 2)),
                            os.unlink(os.path.join(d.k, 'pins-dremote-0.txt'))),
                 'what the bucket holds of clr-mb-clrefuse changed: '),
                ('stderr names another place than the copy before, the copy after missing',
                 lambda d: (remote_refused(d, before=other), os.unlink(os.path.join(d.k, 'remote-dremote.after'))),
                 'says its file remote names volume clr-mb-clrefuse (ID) in bucket B at E, but it names '
                 'volume clr-mb-clrefuse (ID) in bucket B2 at E')):
            v, line = got(change)
            self.assertEqual(v, 'FAILED', how)
            self.assertIn(says, line, how)
            self.assertIn('and not read: ', line, how)
        # With nothing wrong in what was read, each is still the rig's error.
        for how, change in (
                ('the log after cut short', lambda d: (remote_refused(d), d.put('log-dremote.txt', 'commit\tshort\n'))),
                ('the copy after missing',
                 lambda d: (remote_refused(d), os.unlink(os.path.join(d.k, 'remote-dremote.after'))))):
            v, line = got(change)
            self.assertEqual(v, 'ERROR', how)
            self.assertIn('not judged', line, how)

    def test_a_read_node_b_did_not_finish_is_not_read(self):
        # Codex on cee245a: a log node B ended with neither 0 nor 4, or
        # left no status, is not its answer, and node B writes at least
        # one line for a log or pins, so an empty file is not either; a
        # file the rig cannot open is not read. A log before the run that
        # ended 4 is no whole baseline (#225's seventh look, D1). Each is
        # the rig's error where nothing else is wrong, not ok, not a false
        # FAILED.
        def got(change):
            d = refuse()
            try:
                change(d)
                return d.judge().get('here_dremote'), d.why.get('here_dremote', '')
            finally:
                d.close()
        def unlink(d, fn):
            os.unlink(os.path.join(d.k, fn))
        for how, change, says in (
                ('the log after ended 5', lambda d: (remote_refused(d), d.put('log-dremote.rc', '5\n')),
                 'ended 5, not 0 or 4'),
                ('both logs ended 4 with the same rows',
                 lambda d: (remote_refused(d), d.put('log-dremote-0.rc', '4\n'), d.put('log-dremote.rc', '4\n')),
                 'before the run ended 4, a commit it could not read'),
                ('the log after left no status', lambda d: (remote_refused(d), unlink(d, 'log-dremote.rc')),
                 'left no status'),
                ('the log after empty', lambda d: remote_refused(d, log=''), 'it is empty'),
                ('the log before empty', lambda d: remote_refused(d, log0=''), 'it is empty'),
                ('the pins after empty', lambda d: (remote_refused(d), d.put('pins-dremote.txt', '')),
                 'it is empty'),
                ('the pins before empty', lambda d: (remote_refused(d), d.put('pins-dremote-0.txt', '')),
                 'it is empty'),
                ('the log after a directory',
                 lambda d: (remote_refused(d), unlink(d, 'log-dremote.txt'),
                            os.mkdir(os.path.join(d.k, 'log-dremote.txt'))), 'log-dremote.txt')):
            v, line = got(change)
            self.assertEqual(v, 'ERROR', how)
            self.assertIn('not judged', line, how)
            self.assertIn(says, line, how)
        # A lost pin is still FAILED beside a log that was not read.
        v, line = got(lambda d: (remote_refused(d, pins={'clone:clr-a-clrefuse'}), d.put('log-dremote.rc', '5\n')))
        self.assertEqual(v, 'FAILED')
        self.assertIn('and not read: ', line)
        self.assertIn('ended 5, not 0 or 4', line)

    def test_a_log_after_that_node_b_stopped_is_a_changed_bucket(self):
        # #225's seventh look, D1: node B's exit 4 says a commit of the
        # clone is not there, holds bytes of another hash or does not
        # decode. After a whole log before the run, a log after that
        # ended 4 is a bucket the refused clone changed: FAILED, not the
        # rig's error, whatever rows it printed.
        def got(change):
            d = refuse()
            try:
                change(d)
                got = d.judge()
                return {k: (got.get(k), d.why.get(k, '')) for k in ('here_dremote', 'ctl_dremote')}
            finally:
                d.close()
        for how, change in (
                ('the head gone, nothing printed',
                 lambda d: (remote_refused(d, log=''), d.put('log-dremote.rc', '4\n'),
                            d.put('log-dremote.err', 'skyzfs-nodeb: commit 3f... is not there\n'))),
                ('the same rows, then a commit not read',
                 lambda d: (remote_refused(d), d.put('log-dremote.rc', '4\n')))):
            lines = got(change)
            v, line = lines['here_dremote']
            self.assertEqual(v, 'FAILED', (how, line))
            self.assertIn('what the bucket holds of clr-mb-clrefuse changed', line, how)
            self.assertIn('then one node B could not read (exit 4', line, how)
            self.assertNotIn('not read: ', line.split('exit 4')[0], how)
            self.assertEqual(lines['ctl_dremote'][0], 'ok', how)
        v, line = got(lambda d: (remote_refused(d, log=''), d.put('log-dremote.rc', '4\n'),
                                 d.put('log-dremote.err', 'skyzfs-nodeb: commit 3f... is not there\n')))['here_dremote']
        self.assertIn('is not there', line)
        # Astra on 799357d: what node B said cannot be read, and the status
        # still says a commit was not read: FAILED, with that named.
        v, line = got(lambda d: (remote_refused(d, log=''), d.put('log-dremote.rc', '4\n'),
                                 os.mkdir(os.path.join(d.k, 'log-dremote.err'))))['here_dremote']
        self.assertEqual(v, 'FAILED', line)
        self.assertIn('log-dremote.err, cannot be read', line)

    def test_the_rows_a_stopped_log_before_printed_are_compared(self):
        # Astra on 799357d: node B prints the head first, and each row it
        # printed passed its hash check. Where a stopped log before the run
        # and the log after differ in the rows both printed, or a whole log
        # after has fewer, the bucket changed. Where they match, a changed
        # stopping point or a whole log after is a changed bucket too
        # (Astra on 3604d7e); identical partial reads stay the rig's error.
        def got(change):
            d = refuse()
            try:
                change(d)
                got = d.judge()
                return {k: (got.get(k), d.why.get(k, '')) for k in ('here_dremote', 'ctl_dremote')}
            finally:
                d.close()
        A, B = 'a' * 64, 'b' * 64

        def stops(d, rows, err0, err):
            remote_refused(d, log0=rows, log=rows)
            for f, e in (('log-dremote-0', err0), ('log-dremote', err)):
                d.put(f'{f}.rc', '4\n')
                d.put(f'{f}.err', e + '\n')
        one, other = log_text([(H[1], None, None)]), log_text([(H[2], None, None)])
        two = log_text([(H[3], H[1], None), (H[1], None, None)])
        for how, change, want in (
                ('both stopped, other heads',
                 lambda d: (remote_refused(d, log0=one, log=other), d.put('log-dremote-0.rc', '4\n'),
                            d.put('log-dremote.rc', '4\n')), 'FAILED'),
                ('stopped before, whole after with another head',
                 lambda d: (remote_refused(d, log0=one, log=other), d.put('log-dremote-0.rc', '4\n')), 'FAILED'),
                ('stopped before with two rows, whole after with fewer',
                 lambda d: (remote_refused(d, log0=two, log=log_text([(H[3], H[1], None)])),
                            d.put('log-dremote-0.rc', '4\n')), 'FAILED'),
                ('stopped before, whole after with the same rows and more',
                 lambda d: (remote_refused(d, log0=log_text([(H[3], H[1], None)]), log=two),
                            d.put('log-dremote-0.rc', '4\n')), 'FAILED'),
                ('both stopped, the same head, the one after shorter',
                 lambda d: (remote_refused(d, log0=two, log=log_text([(H[3], H[1], None)])),
                            d.put('log-dremote-0.rc', '4\n'), d.put('log-dremote.rc', '4\n')), 'FAILED'),
                ('both stopped, the same head, the one after longer',
                 lambda d: (remote_refused(d, log0=log_text([(H[3], H[1], None)]), log=two),
                            d.put('log-dremote-0.rc', '4\n'), d.put('log-dremote.rc', '4\n')), 'FAILED'),
                ('stopped before, whole after with the same rows',
                 lambda d: (remote_refused(d, log0=two, log=two), d.put('log-dremote-0.rc', '4\n')), 'FAILED'),
                ('both stopped with the same rows',
                 lambda d: (remote_refused(d, log0=two, log=two), d.put('log-dremote-0.rc', '4\n'),
                            d.put('log-dremote.rc', '4\n')), 'ERROR'),
                ('stopped before with nothing printed, whole after',
                 lambda d: (remote_refused(d, log0=''), d.put('log-dremote-0.rc', '4\n')), 'FAILED'),
                ('both stopped with nothing printed',
                 lambda d: (remote_refused(d, log0='', log=''), d.put('log-dremote-0.rc', '4\n'),
                            d.put('log-dremote.rc', '4\n')), 'ERROR'),
                # Astra on ba16ac4: at the same depth, what node B named
                # where it stopped is compared where both name one.
                ('both stopped with nothing printed, another commit named',
                 lambda d: stops(d, '', f'the commit {A} is not there', f'the commit {B} is not there'), 'FAILED'),
                ('both stopped with the same rows, the same commit in another condition',
                 lambda d: stops(d, two, f'the commit {A} is not there', f'the commit {A} holds bytes of another hash'),
                 'FAILED'),
                ('both stopped with the same rows, the same commit and condition',
                 lambda d: stops(d, two, f'x: the commit {A} does not decode: short',
                                 f'the commit {A} does not decode: another reason'), 'ERROR'),
                ('both stopped with the same rows, the one after names nothing',
                 lambda d: stops(d, two, f'the commit {A} is not there', 'node B: a read failed'), 'ERROR'),
                ('both stopped with the same rows, the one before names two',
                 lambda d: stops(d, two, f'the commit {A} is not there; the commit {B} is not there',
                                 f'the commit {B} is not there'), 'ERROR')):
            lines = got(change)
            v, line = lines['here_dremote']
            self.assertEqual(v, want, (how, line))
            self.assertIn('before the run ended 4, a commit it could not read', line, how)
            if want == 'FAILED':
                self.assertIn('what the bucket holds of clr-mb-clrefuse changed', line, how)
                self.assertIn('are not the first of the' if 'head' in how and 'same head' not in how
                              else 'but said the commit' if 'named' in how or 'condition' in how
                              else 'and then stopped (exit 4), and ', line, how)
            self.assertEqual(lines['ctl_dremote'][0], 'ok', how)

    def test_a_copy_the_rig_cannot_read_leaves_the_lines_judged(self):
        # Astra on 4ef6db6: a file of the course that is there and cannot
        # be read (a directory here) was an OSError out of judge_course,
        # and here_dremote, ctl_dremote and the lines after them were not
        # reported. Each is now named, and the other lines stand.
        def got(fn, pins=None):
            d = refuse()
            try:
                remote_refused(d, **({} if pins is None else {'pins': pins}))
                p = os.path.join(d.k, fn)
                if os.path.exists(p):
                    os.unlink(p)
                os.mkdir(p)
                got = d.judge()
                return {k: (got.get(k), d.why.get(k, '')) for k in
                        ('here_dremote', 'ctl_dremote', 'wunit_made_after', 'empty_refused')}
            finally:
                d.close()
        for fn, here, ctl in (('remote-dremote.after', 'ERROR', 'ok'), ('of-dremote-0.txt', 'ERROR', 'ok'),
                              ('record-dremote.txt', 'ERROR', 'ok'), ('record-dremote.before', 'ERROR', 'ok'),
                              ('man-dremotectl.out', 'ok', 'ERROR'), ('of-dremote-ep.rc', 'ERROR', 'ok')):
            lines = got(fn)
            self.assertEqual((lines['here_dremote'][0], lines['ctl_dremote'][0]), (here, ctl), (fn, lines))
            self.assertIn(fn, lines['here_dremote' if here == 'ERROR' else 'ctl_dremote'][1], fn)
            self.assertEqual((lines['wunit_made_after'][0], lines['empty_refused'][0]), ('ok', 'ok'), fn)
        # A fault the rest shows is still FAILED.
        v, line = got('remote-dremote.after', pins={'clone:clr-a-clrefuse'})['here_dremote']
        self.assertEqual(v, 'FAILED', line)
        self.assertIn('remote-dremote.after cannot be read', line)
        # Astra on 799357d: of-dremote-ep.rc that cannot be read beside a
        # lost pin; a --manifest-out the refused clone wrote, there but not
        # readable, is written all the same.
        lines = got('of-dremote-ep.rc', pins={'clone:clr-a-clrefuse'})
        self.assertEqual([lines[k][0] for k in ('here_dremote', 'ctl_dremote', 'wunit_made_after')],
                         ['FAILED', 'ok', 'ok'], lines)
        self.assertIn('of-dremote-ep.rc cannot be read', lines['here_dremote'][1])
        lines = got('man-dremote.out')
        self.assertEqual(lines['here_dremote'][0], 'FAILED', lines)
        self.assertIn('wrote --manifest-out (a file the rig cannot read)', lines['here_dremote'][1])

    def test_the_controls_run_is_judged_before_its_manifest(self):
        # Astra on 799357d: dremotectl ended 1 and its --manifest-out cannot
        # be read: the run is FAILED; ended 0, the manifest not read is the
        # rig's error.
        for rc, want, says in ((1, 'FAILED', 'ended 1, not 0'), (0, 'ERROR', 'man-dremotectl.out cannot be read')):
            d = refuse()
            try:
                remote_refused(d)
                d.run('dremotectl', 'clr-mb-clrefuse', rc, out=FOUND_OUT, listing=MB_FILES)
                os.unlink(os.path.join(d.k, 'man-dremotectl.out'))
                os.mkdir(os.path.join(d.k, 'man-dremotectl.out'))
                v = d.judge().get('ctl_dremote')
                self.assertEqual(v, want, d.why.get('ctl_dremote'))
                self.assertIn(says, d.why.get('ctl_dremote'))
            finally:
                d.close()

    def test_a_case_that_shows_nothing_is_failed_from_the_one_fact_read(self):
        # The review's sixth look, Y10: before the run, a head missing or
        # the clone's own pin missing makes the case show nothing, whether
        # or not the other of the two was read.
        def got(change):
            d = refuse()
            try:
                change(d)
                return d.judge().get('here_dremote'), d.why.get('here_dremote', '')
            finally:
                d.close()
        for how, change in (
                ('no head, the pins not read',
                 lambda d: (remote_refused(d, log0='commit\tnone\n'), d.put('pins-dremote-0.txt', ''))),
                ('no pin, the log not read',
                 lambda d: (remote_refused(d, pins0={'clone:clr-a-clrefuse'}), d.put('log-dremote-0.rc', '4\n')))):
            v, line = got(change)
            self.assertEqual(v, 'FAILED', how)
            self.assertIn('the case shows nothing', line, how)

    def test_a_verdict_stands_where_the_other_name_is_not_shown_to_reach(self):
        # #225's third look, D1: a refusal that wrote --manifest-out, a
        # kept clone's words, or a failing control is FAILED, not ERROR.
        def failed(change):
            d = refuse()
            try:
                change(d)
                d.put('of-dremote-ep.rc', '3\n')
                v = d.judge()
                return {k: x for k, x in v.items() if x != 'ok'}, d
            finally:
                d.close()
        for how, change, want in (
                ('--manifest-out written', lambda d: remote_refused(d, man_out=MANIFEST), 'here_dremote'),
                ('taken', lambda d: remote_refused(d, rc=0, err=''), 'here_dremote'),
                ('the control refused', lambda d: d.run('dremotectl', 'clr-mb-clrefuse', 1, err='no'),
                 'ctl_dremote')):
            got, _ = failed(change)
            self.assertEqual(got.get(want), 'FAILED', how)
            if want == 'ctl_dremote':
                self.assertEqual(got, {'here_dremote': 'ERROR', 'ctl_dremote': 'FAILED'}, how)
            else:
                self.assertEqual(got, {'here_dremote': 'FAILED'}, how)

    def test_the_file_remote_the_rig_cannot_read_is_this_lines(self):
        # #225's review, N1: here_dremote's ERROR, and the course's other
        # lines are still judged.
        def errs(change):
            d = refuse()
            try:
                change(d)
                return {k: x for k, x in d.judge().items() if x != 'ok'}
            finally:
                d.close()
        NOT_UTF8 = b'skyzfs-remote 1\n\xff\n'
        for how, change in {
                'version 2': lambda d: remote_refused(d, before=REMOTE.replace(' 1\n', ' 2\n', 1),
                                                      after=REMOTE.replace(' 1\n', ' 2\n', 1)),
                'not UTF-8': lambda d: remote_refused(d, before=NOT_UTF8, after=NOT_UTF8),
                'before missing': lambda d: os.unlink(os.path.join(d.k, 'remote-dremote.before')),
                'after missing': lambda d: os.unlink(os.path.join(d.k, 'remote-dremote.after')),
        }.items():
            self.assertEqual(errs(change), {'here_dremote': 'ERROR'}, how)

    def test_a_remote_file_the_rig_cannot_read_is_the_rigs(self):
        for text in ('skyzfs-remote 2\nendpoint E\nbucket B\nvolume v\nid I\n',
                     'skyzfs-remote 1\nendpoint E\nbucket B\nvolume v\n'):
            with self.assertRaises(kc.RigError):
                kc.remote_place(text)
        self.assertEqual(kc.remote_place(REMOTE), 'volume clr-mb-clrefuse (ID) in bucket B at E')
        self.assertEqual(kc.remote_place(REMOTE.encode()), 'volume clr-mb-clrefuse (ID) in bucket B at E')
        with self.assertRaises(kc.RigError):
            kc.remote_place(b'skyzfs-remote 1\n\xff\n')

    def test_the_file_remote_as_skyzfsd_writes_it_each_version(self):
        # M4.5f step f5: the fixtures in tests/fixtures/remote, which
        # skyzfsd's test the_readers_of_the_file_take_what_this_daemon_writes
        # holds to its writer: version 1, and version 2 plain and
        # encrypted, each read as its place. Version 2 is six lines, the
        # last `encryption` and a value.
        want = 'volume pg-data (0XX0D00GKE92KSGBWBYKVXBQ25) in bucket volumes at http://127.0.0.1:9000'
        for name in ('v1', 'v2-plain', 'v2-encrypted'):
            with open(os.path.join(REMOTE_FIXTURES, name), 'rb') as f:
                data = f.read()
            self.assertEqual(kc.remote_place(data), want, name)
            self.assertEqual(kc.remote_place(data.decode()), want, name)
        with open(os.path.join(REMOTE_FIXTURES, 'v2-encrypted')) as f:
            v2 = f.read()
        line = v2.splitlines()[-1]
        for bad in (v2.replace(line + '\n', ''), v2.replace(line, 'encryption'), v2.replace(line, 'encryption '),
                    v2.replace('skyzfs-remote 2', 'skyzfs-remote 3'), v2 + 'extra\n'):
            with self.assertRaises(kc.RigError, msg=bad):
                kc.remote_place(bad)

    def test_kept_said_is_the_daemons_sentence(self):
        # #225's review, B2: the pattern must match what the daemon writes.
        for s in KEPT:
            self.assertIsNotNone(kc.KEPT_SAID.search(s), s)
        self.assertIsNone(kc.KEPT_SAID.search(REMOTE_WHY))
        for why, _ in HERE.values():
            self.assertIsNone(kc.KEPT_SAID.search(why))

    def test_the_same_command_into_a_good_directory_makes_it(self):
        # Found would mean the refused command had placed the clone.
        self.assertEqual(self.here_failed(lambda d: d.run('wunitok', 'clr-wunit-clrefuse', 0,
                                                          out='cloned ... (found as a clone left it)\n')),
                         ['wunit_made_after'])
        self.assertEqual(self.here_failed(lambda d: d.run('wunitok', 'clr-wunit-clrefuse', 1, err='no')),
                         ['wunit_made_after'])

    def test_each_refusal_for_its_own_reason(self):
        # Exit 1, nothing made and no pin, but for another case's reason
        # or a store that did not answer: the case shows nothing.
        timeout = 'reading the manifest of the snapshot ct of cut-clrefuse: a request to http://127.0.0.1:9000 ' \
                  'timed out after 30 s'
        for label in kc.REFUSED:
            for why in [timeout] + [WHY[x] for x in kc.REFUSED if x != label]:
                d = refuse()
                try:
                    d.run(label, f'clr-{label}', 1, err=refused_err(label, why))
                    v = d.judge()
                    self.assertEqual([k for k, x in v.items() if x == 'FAILED'], [f'refused_{label}'], (label, why))
                finally:
                    d.close()

    def test_a_length_refusal_names_two_lengths(self):
        d = refuse()
        try:
            d.run('manlen', 'clr-manlen', 1, err=refused_err('manlen', WHY['manlen'].replace('832', '831')))
            self.assertEqual(d.judge()['refused_manlen'], 'FAILED')
        finally:
            d.close()

    def test_a_pin_of_another_snapshot_is_not_othersnaps(self):
        d = refuse()
        try:
            # clr-a pins ct (made first); othersnap asks ct2 under that name.
            d.run('othersnap', 'clr-a-clrefuse', 1, err=refused_err('othersnap', WHY['othersnap']))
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

    def test_no_clone_command_waits_only_for_daemon_ref(self):
        for may_wait, rc, want in (('yes', 0, 'WAITING'), ('no', 1, 'FAILED'), (None, 1, 'FAILED')):
            d = Dir('clkill')
            try:
                d.put('clone-cmd.txt', 'no\n')
                if may_wait is not None:
                    d.put('may-wait.txt', may_wait + '\n')
                self.assertEqual(self.main(d, 'clkill'), rc)
                self.assertEqual(self.lines(d), {'clone_command': want, 'time': 'INFO'})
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
        d = kill()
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


class FakeSeen:
    """nodeb_check.Seen as node_b_lines reads it: the stages that passed, the one that hung."""

    def __init__(self, passed, hung=None):
        self.passed, self.hung = passed, hung

    def ok(self, stage):
        return stage in self.passed

    def failed(self):
        return next((s for s in STAGES if s not in self.passed), None)

    def text(self):
        return ' '.join(f'{s}={"ok" if s in self.passed else "no"}' for s in STAGES)


STAGES = ('refs', 'content', 'import', 'snapshot', 'mount', 'files', 'copies')


class NodeBLines(unittest.TestCase):
    """node_b_lines with a stand-in nodeb_check (S6 of the review of #219): nodeb_head is judged on node B's
    stages, not always ok, and a hung stage is the rig's error before the control."""

    def run_lines(self, head, first, hung=None):
        seen = {'head': FakeSeen(head, hung), 'rig-first': FakeSeen(first)}
        fake = type(sys)('nodeb_check')
        fake.STAGES = STAGES

        class NodeB:
            def __init__(self, rdir, _):
                pass

            def verify(self, vol, ref, snap, want, damaged, userland_first):
                return seen[ref]
        fake.NodeB = NodeB
        saved = sys.modules.get('nodeb_check')
        sys.modules['nodeb_check'] = fake
        try:
            rep = cc.Report('clplain')
            rep.lines = []
            kc.node_b_lines('/r')({'name': 'clplain', 'clend': {}}, rep)
            return {ln.split('\t')[0]: ln.split('\t')[1] for ln in rep.lines}
        finally:
            if saved is None:
                del sys.modules['nodeb_check']
            else:
                sys.modules['nodeb_check'] = saved

    def test_head_whole_and_the_control_caught(self):
        no_snap = set(STAGES) - {'snapshot', 'mount', 'files'}
        self.assertEqual(self.run_lines(set(STAGES), no_snap), {'nodeb_head': 'ok', 'ctl_first': 'CAUGHT'})

    def test_head_not_whole(self):
        for missing in STAGES:
            v = self.run_lines(set(STAGES) - {missing}, set(STAGES) - {'snapshot'})
            self.assertEqual(v['nodeb_head'], 'FAILED', missing)

    def test_a_hung_stage_is_the_rigs(self):
        with self.assertRaises(kc.RigError):
            self.run_lines(set(STAGES) - {'copies'}, set(), hung='copies')


class HandOver(unittest.TestCase):
    def test_cache_check_main_runs_the_clone_check(self):
        # S6 of the review of #219: cache_check.main hands a clone course to clone_check.main.
        called = []
        saved, argv = kc.main, sys.argv
        kc.main = lambda: called.append(sys.argv[1]) or 7
        sys.argv = ['cache_check.py', 'clkill', '/r', '-', '-', '1']
        try:
            self.assertEqual(cc.main(lambda rdir: None), 7)
        finally:
            kc.main, sys.argv = saved, argv
        self.assertEqual(called, ['clkill'])


class FirstControl(unittest.TestCase):
    def test_caught_only_at_the_snapshot_of_a_whole_pool(self):
        self.assertEqual(kc.judge_first('snapshot', True, True)[0], 'CAUGHT')
        for args in ((None, True, True), ('snapshot', False, True), ('snapshot', True, False), ('import', False, True)):
            self.assertEqual(kc.judge_first(*args)[0], 'FAILED', args)


if __name__ == '__main__':
    unittest.main()
