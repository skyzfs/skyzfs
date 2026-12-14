#!/usr/bin/env python3
"""Tests of the keep courses' check (cache_keep_check.py, M3.10): a
course directory made here as cache-keep-record.sh is to leave it, from a
daemon and an agent whose `rebase --keep-local` works as the plan says,
reads every line as the course's expected() says, with the section FILL
IN LATER as the check has it (filled from #285: class Fixed pins each
value against the daemon's own words and formats) and with a filled copy
of other forms (FILLED below); each pin is then shown to catch a fault
planted in what the daemon or the agent did, each premise not met is
ERROR and not a verdict, each control reads CAUGHT only by its own rule,
and, with the section emptied (UNFIXED), a build that does not offer a
hook, a plant or `--keep-local`, or a format not fixed, reads WAITING and
never ok. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_keep_check.py
"""
import io
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_keep_check as ck  # noqa: E402
import nodeb_check  # noqa: E402
import test_cache_rebase_check as trc  # noqa: E402

SIZE = trc.SIZE
BLOCKS = SIZE // ck.BLOCK
PRESENT = 512
B0, H, C1, H2, D1 = (trc.h(0x400 + i) for i in range(5))
status, read_of, log = trc.status, trc.read_of, trc.log


def header(**kv):
    return trc.header(**{k: v for k, v in kv.items()})


def sha(n):
    return f'{n:064x}'


def dry_run(head, absent, upload, needed, found):
    """A keep's dry run as rebase.rs prints it (REAL's form), with FILLED's form after it."""
    return (f'head {head}\nhead_parent {B0}\nbase {B0}\npending none\nrow none\nlease none\n'
            f'held_copies_bytes 8192\npresent_bytes {SIZE - absent}\nabsent_bytes {absent}\n'
            f'first_cut_upload_bytes {upload}\nfree_needed_bytes {needed}\nfree_found_bytes {found}\n'
            f'chain_to_ancestor none\nhistory none\nliveness_warning the first cut is whole\n'
            f'other_writer none\napprove skyzfsd rebase --keep-local --onto {head} --yes\n'
            f'upload_bytes {upload}\nspace_needed {needed}\nspace_found {found}\n')


FILLED_WORDS = {k: (v if v is not None else f'refused for {k}') for k, v in ck.WORDS.items()}
FILLED = ck.Spec(
    dry_run={'head': r'^head (\S+)$', 'absent_bytes': r'^absent_bytes (\d+)$', 'upload_bytes': r'^upload_bytes (\d+)$',
             'space_needed': r'^space_needed (\d+)$', 'space_found': r'^space_found (\d+)$'},
    batch_line=r'^skyzfsd: test hook: batch \d+ firmed$',
    kills=(('record', 'before_r3'), ('begun', 'before_r3'), ('fetch:1', 'before_r3'), ('firm', 'before_r3'),
           ('copies', 'r3_on'), ('rebased', 'r3_on'), ('removed', 'done'), ('abort', 'abort')),
    plants={'base_early': ('keep-base-early', 'keep-k3-unchecked'), 'evict_early': ('keep-evict-early',),
            'copies_first': ('keep-copies-first',), 'refuse': ('keep-refuse-unchecked',)},
    words=FILLED_WORDS)
REAL = ck.Spec()


def unfixed():
    """The section FILL IN LATER with nothing fixed."""
    spec = ck.Spec()
    spec.dry_run = spec.batch_line = spec.kills = None
    spec.plants = {k: None for k in ck.PLANTS}
    spec.words = {k: None for k in ck.WORDS}
    spec.new_keys = {}
    return spec


NOTHING_FIXED = unfixed()
FILES = {'home.img': 'a1', 'present.map': 'b2', 'remote': 'c3', 'lock': 'd4', 'volume.start': 'e5',
         'copies.img': 'f6', 'intent.map': '17', 'volume': '28', 'rebase.record': None}
BLOCK_TABLE = {'h_only': (40960, sha(1), sha(2)), 'both': (81920, sha(3), sha(4)),
               'hole': (122880, ck.ZERO_SHA, sha(5))}


class NodeB:
    """node_b's stand-in: every stage passes, or FAIL's fails."""

    def __init__(self, fail=None):
        self.fail, self.calls = fail, []

    def __call__(self, rdir):
        return self

    def verify(self, volume, ref, snap, want, damaged, userland_first=False):
        self.calls.append((volume, ref, snap, len(want)))
        seen = nodeb_check.Seen()
        for st in nodeb_check.STAGES:
            seen.put(st, st != self.fail, f'{st} said')
        return seen


def features(*specs):
    names = list(ck.GATE) + ['agent:keep-local', 'abort', 'kill:fetch']
    for spec in specs:
        names += [ck.kill_feature(p) for p, _ in spec.kills or ()]
        names += [f'plant:{n}' for v in spec.plants.values() for n in v or ()]
    return ''.join(f'offered {n}\n' for n in dict.fromkeys(names))


class Course:
    """A course's DIR as cache-keep-record.sh is to leave it after a daemon and an agent whose keep works."""

    def __init__(self, name, spec=FILLED):
        self.name, self.spec = name, spec
        self.rdir = tempfile.mkdtemp()
        self.k = os.path.join(self.rdir, 'k')
        os.makedirs(self.k)
        self.w('course.txt', name + '\n')
        self.w('verdicts.tsv', '')
        self.w('features.txt', features(FILLED, REAL))
        getattr(self, name.replace('-', '_'))()

    def w(self, fn, text):
        with open(os.path.join(self.k, fn), 'w') as fh:
            fh.write(text)

    def drop(self, fn):
        os.remove(os.path.join(self.k, fn))

    def sums(self, label, **changed):
        files = dict(FILES)
        files.update(changed)
        self.w(f'{label}.sha256', ''.join(f'{(v * 32)[:64]}  {k}\n' for k, v in sorted(files.items()) if v))

    def refusal(self, label, code, words, start=False):
        self.w(f'{label}.rc', f'{code}\n')
        self.w(f'{label}.err', f'skyzfsd: rebase: {words}\n')
        self.w(f'{label}.out', '')
        for k in ('pre0', 'pre', 'post'):
            self.sums(f'{label}-{k}')
        if start:
            self.w(f'{label}-dev-pre.txt', 'ublkb0\n')
            self.w(f'{label}-dev-post.txt', 'ublkb0\n')

    def wait(self, label, seconds, **st):
        self.w(f'{label}-wait.tsv', f'seconds\t{seconds}\nlimit\t90\n')
        self.w(f'{label}-status.txt', status(**st))

    def read(self, label, seed):
        self.w(f'{label}.tsv', read_of(seed))
        self.w(f'{label}.rc', '0\n')

    def stop_and_move(self, prefix='kk'):
        self.wait(f'{prefix}-stop', 4, upload_state='no_descent', upload_eviction='stopped', cuts_held=1,
                  upload_why=f'cut 3 waits: head {H[:16]} not from base {B0[:16]}')
        self.w('header-stop.tsv', header(base=B0, slots=8, slots_used=8, present_blocks=PRESENT))
        self.w('h-moved.rc', '0\n')
        self.w('h-moved.txt', f'head\t{H}\n')

    def keep(self, label='keep'):
        self.w(f'{label}.rc', '0\n')
        self.w(f'{label}.out', f'kept onto {H}\n')
        self.w(f'{label}.err', f'skyzfs-agent: rebase: {ck.AGENT_OK}\n')

    def kkeep(self):
        w = self.w
        self.stop_and_move()
        self.refusal('kk_dry_run', 2, FILLED_WORDS['kk_dry_run'])
        w('kk_dry_run.out', dry_run(H, SIZE - PRESENT * 4096, SIZE, 3 * SIZE, 9 * SIZE))
        self.keep()
        w('header-kept.tsv', header(version=4, mark='rebased', base=H, approved_head=H, slots=8, slots_used=8,
                                    present_blocks=BLOCKS, firm_blocks=BLOCKS, tentative_blocks=0))
        w('files-kept.txt', 'home.img\nintent.map\nlock\npresent.map\nremote\nvolume\nvolume.start\n')
        self.read('kk-stop-read', 1)
        self.read('kk-read', 1)
        self.read('kk-head', 2)
        for label in ('pool-before', 'pool-after'):
            w(f'{label}.sha256', f'{sha(7)}  a\n{sha(8)}  b\n')
        for label in ('snap-before', 'snap-after'):
            w(f'{label}.sha256', f'{sha(9)}  a\n')
        w('scrub.rc', '0\n')
        w('scrub-status.txt', '  pool: skzcut\n  scan: scrub repaired 0B in 00:00:01 with 0 errors on Mon\n'
                              'errors: No known data errors\n')
        self.wait('kk-first', 6, uploaded=1, uploaded_whole=1, upload_rule='whole', upload_mismatches=0,
                  upload_state='idle')
        w('log.txt', log((C1, H), (H, B0)))
        w('log.txt.rc', '0\n')
        w('h-log.txt', log((H, B0), (B0, None)))
        w('h-log.txt.rc', '0\n')
        w('volume-name.txt', 'cut-kkeep\n')
        w('snap.txt', 'kk1\n')
        w('ctl-base-early-keep.rc', '0\n')
        self.read('ctl-base-early-stop-read', 1)
        self.read('ctl-base-early-read', 3)

    def blocks_read(self, label, **reads):
        rows = {n: (off, want) for n, (off, want, _) in BLOCK_TABLE.items()}
        rows.update(reads)
        self.w(f'{label}.tsv', ''.join(f'{n}\t{o}\t{s}\n' for n, (o, s) in rows.items()))

    def kkeep_blocks(self):
        w = self.w
        w('kb-serve-status.txt', status(cache_bound=4 * trc.MIB, cache_used_image=4 * trc.MIB))
        self.stop_and_move('kb')
        for prefix in ('', 'ctl-evict-early-', 'ctl-base-early-'):
            self.wait(f'{prefix}kb0-cut', 20, uploaded=1, upload_checked='matched')
        w('blocks.tsv', ''.join(f'{n}\t{o}\t{a}\t{b}\n' for n, (o, a, b) in BLOCK_TABLE.items()))
        self.keep()
        self.blocks_read('blocks-read')
        self.read('kb-read', 5)
        self.read('kb-want', 5)
        evict = status(uploaded_whole=0, cache_used_image=SIZE, cache_bound=4 * trc.MIB, cache_evicted=0)
        w('kb-evict-status.txt', evict)
        self.blocks_read('blocks-evict-read')
        self.blocks_read('ctl-base-early-blocks-read', h_only=(40960, sha(2)))
        w('ctl-evict-early-evict-status.txt', evict)
        self.blocks_read('ctl-evict-early-blocks-read', hole=(122880, sha(5)))

    def kkeep_kills(self):
        w = self.w
        w('kills.txt', ''.join(f'{p}\n' for p, _ in self.spec.kills or ()))
        for point, phase in self.spec.kills or ():
            self.kill_row(point, phase)
        self.k2('')
        self.k2('ctl-copies-first-', copies=False)

    def kill_row(self, point, phase):
        w, s = self.w, f'kx_{ck.slug(point)}'
        w(f'header-{s}-stop.tsv', header(base=B0, present_blocks=PRESENT))
        w(f'{s}_kill.rc', '137\n')
        w(f'{s}_kill.err', f'skyzfsd: test hook --kill-at-rebase: killed {point}\n')
        w(f'{s}_kill.out', '')
        if phase != 'done':
            self.refusal(f'{s}_start', 13, FILLED_WORDS['kx_start'], start=True)
        if phase in ('before_r3', 'abort'):
            w(f'{s}_abort.rc', '0\n')
            w(f'header-{s}-abort.tsv', header(base=B0, versions='3,4,4'))
            w(f'files-{s}-abort.txt', 'copies.img\nhome.img\nintent.map\npresent.map\nvolume.start\n')
            self.wait(f'{s}-abort', 3, upload_state='no_descent', upload_eviction='stopped', upload_why='no cut held')
            w(f'{s}-copyout.rc', '0\n')
            for label in (f'{s}-pool', f'{s}-copyout'):
                w(f'{label}.sha256', f'{sha(7)}  a\n')
        elif phase == 'r3_on':
            self.refusal(f'{s}_abort', 2, FILLED_WORDS['kx_abort_past'])
        if phase == 'abort':
            return
        if phase == 'before_r3':
            w(f'{s}_kill2.rc', '137\n')
            w(f'{s}_kill2.err', f'skyzfsd: test hook --kill-at-rebase: killed {point}\n')
            w(f'{s}_kill2.out', '')
            w(f'files-{s}-resume.txt', 'home.img\npresent.map\nrebase.record\nvolume.start\n')
            self.refusal(f'{s}_other_onto', 2, FILLED_WORDS['kx_other_onto'])
            self.read(f'{s}-r-stop-read', 6)
        if phase == 'done':
            self.refusal(f'{s}_rerun', 12, FILLED_WORDS['kx_again'])
        else:
            w(f'{s}_rerun.rc', '0\n')
            w(f'{s}_rerun.err', '')
        self.read(f'{s}-read', 6)
        self.read(f'{s}-stop-read', 6)

    def k2(self, prefix, copies=True):
        w, lab = self.w, f'{prefix}k2'
        w(f'{lab}_kill.rc', '137\n')
        w(f'{lab}_kill.err', 'skyzfsd: test hook --kill-at-rebase: killed fetch:1\n')
        w(f'{lab}-removed.rc', '0\n')
        w(f'{lab}_rerun.rc', '17\n')
        w(f'files-{lab}.txt', 'home.img\npresent.map\nrebase.record\nvolume.start\n'
                              + ('copies.img\n' if copies else ''))
        w(f'header-{lab}.tsv', header(version=4, mark='begun', base=B0, approved_head=H))

    def kkeep_refuse(self):
        w = self.w
        for label, (code, _) in ck.REFUSALS.items():
            self.refusal(label, code, FILLED_WORDS[label])
        w('ag2-publish.rc', '7\n')
        w('ag2-record.txt', 'enrolled skzcut pool_guid=1 leaf_guid=987\npublish crb2 phase=begun\n')
        w('kr-lock-held.txt', 'held\n')
        w('ka-lock-held.txt', 'held\n')
        w('kr_abort_under_way.rc', '0\n')
        w('kr_abort_under_way.err', f'skyzfs-agent: rebase: {ck.AGENT_OK}\n')
        w('header-kr_abort_under_way.tsv', header(base=B0))
        w('files-kr_abort_under_way.txt', 'home.img\nintent.map\npresent.map\nvolume.start\n')
        w('kr_no_space-fs.tsv', f'free\t{SIZE}\n')
        w('kr_no_space-dry.out', dry_run(H, SIZE - PRESENT * 4096, SIZE, 3 * SIZE, SIZE))
        w('kr_enospc-fs.tsv', f'free\t{PRESENT * 4096}\n')
        w('kr_enospc-dry.out', dry_run(H, SIZE - PRESENT * 4096, SIZE, 3 * SIZE, 9 * SIZE))
        w('kr_enospc.rc', '18\n')
        w('files-kr_enospc.txt', 'copies.img\nhome.img\npresent.map\nrebase.record\n')
        w('header-kr_enospc.tsv', header(version=4, mark='begun', base=B0, approved_head=H))
        self.sums('ctl-refuse-pre0')
        self.sums('ctl-refuse-pre')
        self.sums('ctl-refuse-post', **{'present.map': '99', 'rebase.record': '0d'})

    def kkeep_rule(self):
        w = self.w
        w('h-moved.txt', f'head\t{H}\n')
        self.keep('ru_keep')
        w('ru-moved.rc', '0\n')
        w('ru-moved.txt', f'head\t{H2}\n')
        self.wait('ru', 3, upload_state='no_descent', upload_eviction='stopped', uploaded=0,
                  upload_why=f'no cut held: head {H2[:16]} not from base {H[:16]}')
        w('ru2_keep.rc', '0\n')
        w('ru-kill.tsv', 'status\t137\nhow\thook\n')
        w('serve-ru.log', f'{trc.rc.HOOK_LINE} swap:1\n')
        w('ru-killed-row.txt', f'head\t{D1}\n')
        w('ru-rolled.txt', f'head\t{H2}\n')
        self.wait('ru2', 5, upload_checked='head_moved', uploaded=0, upload_state='idle')
        w('ru2-end-status.txt', status(uploaded=0, upload_checked='head_moved'))
        w('ru2-row-after.txt', f'head\t{H2}\n')

    def kkeep_cost(self):
        for row in ck.COST_ROWS:
            size = ck.COST_SIZE[row.split('_')[1]]
            self.w(f'{row}-time.tsv', f'stop_s\t{ck.COST_STOP_S}\nsize_bytes\t{size}\n')
            self.w(f'{row}-status.txt', status(cuts=5, uploaded=1, uploaded_whole=1, upload_found_committed=0,
                                               upload_committed_gone=0, upload_committed_kept=0, cuts_replaced=2,
                                               cuts_abandoned=1, cuts_held=1, upload_state='idle'))
            self.w(f'{row}_keep.err', 'skyzfsd: test hook: batch 1 firmed\nother\nskyzfsd: test hook: batch 2 firmed\n'
                                      'keep: batch 1 firm\nkeep: batch 2 firm\nskyzfsd: rebase: kept\n')

    def lines(self, spec=None, node_b=None):
        rep = cc.Report(self.name)
        try:
            with redirect_stdout(io.StringIO()):
                ck.judge(self.name, self.rdir, SIZE, rep, node_b or NodeB(), spec or self.spec)
        except cc.RigError as e:
            return {'rig_error': ('ERROR', str(e))}, 2
        out = {}
        for ln in rep.lines:
            k, v, d = ln.split('\t', 2)
            out[k] = (v, d)
        return out, rep.rc

    def done(self):
        shutil.rmtree(self.rdir)


class Base(unittest.TestCase):
    name = 'kkeep'

    def setUp(self):
        self.c = Course(self.name)

    def tearDown(self):
        self.c.done()

    def got(self, spec=None, node_b=None):
        lines, r = self.c.lines(spec, node_b)
        return {k: v for k, (v, _) in lines.items()}, r, lines

    def assertPin(self, key, want, code=None, spec=None, node_b=None):
        got, r, lines = self.got(spec, node_b)
        self.assertEqual(got.get(key), want, f'{key}: {lines.get(key)}')
        if code is not None:
            self.assertEqual(r, code, lines)
        return lines


class Good(unittest.TestCase):
    """Every course, from a daemon whose keep works, with the section filled: every line as expected()."""

    def test_every_course_reads_as_expected_in_order(self):
        for spec_name, spec in (('FILLED', FILLED), ('the check\'s own', REAL)):
            for name in ck.COURSES:
                with self.subTest(name, spec=spec_name):
                    c = Course(name, spec)
                    try:
                        lines, r = c.lines()
                        want = list(ck.expected(name, spec))
                        self.assertEqual([(k, lines[k][0]) for k in lines], want, lines)
                        self.assertEqual(r, 0)
                    finally:
                        c.done()

    def test_the_kills_have_their_rows(self):
        keys = [k for k, _ in ck.expected('kkeep-kills', FILLED)]
        self.assertIn('kx_fetch_1_abort_serves', keys)
        self.assertIn('kx_copies_abort', keys)
        self.assertNotIn('kx_copies_copyout', keys)
        self.assertNotIn('kx_removed_start', keys)
        self.assertIn('kx_abort_abort_serves', keys)
        self.assertNotIn('kx_abort_rerun', keys)
        self.assertNotIn('kx_abort_bytes', keys)
        self.assertIn('kx_firm_killed_again', keys)
        self.assertIn('kx_firm_resumed', keys)
        self.assertNotIn('kx_copies_killed_again', keys)
        self.assertEqual(len(keys), 1 + 4 * 10 + 2 * 5 + 3 + 5 + 2)
        self.assertEqual(len(ck.expected('kkeep-kills', REAL)), 1 + 5 * 10 + 3 * 5 + 3 + 5 + 2)

    def test_the_zero_block(self):
        import hashlib
        self.assertEqual(ck.ZERO_SHA, hashlib.sha256(bytes(ck.BLOCK)).hexdigest())

    def test_the_courses_are_handed_over_by_cache_check(self):
        self.assertEqual(cc.KEEP_COURSES, ck.COURSES)

    def test_cache_check_hands_a_course_over(self):
        c = Course('kkeep')
        try:
            c.w('features.txt', ''.join(f'missing {n}\n' for n in ck.GATE))
            p = subprocess.run([sys.executable, os.path.join(HERE, 'cache_check.py'), 'kkeep', c.rdir, 'log', 'b',
                                str(SIZE)], capture_output=True, text=True, timeout=60)
            self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
            with open(os.path.join(c.rdir, 'results.tsv')) as fh:
                got = [ln.split('\t')[:2] for ln in fh.read().splitlines()]
            self.assertEqual([k for k, _ in got[:-1]], [k for k, _ in ck.expected('kkeep', NOTHING_FIXED)])
            self.assertEqual({v for _, v in got[:-1]}, {'WAITING'})
        finally:
            c.done()


class Kkeep(Base):
    def test_not_in_the_stop_is_not_reached(self):
        for kv in ({'upload_eviction': 'allowed'}, {'cuts_held': 0}):
            with self.subTest(kv):
                st = dict(upload_state='no_descent', upload_eviction='stopped', cuts_held=1)
                st.update(kv)
                self.c.w('kk-stop-status.txt', status(**st))
                self.assertPin('kk_stop', 'ERROR', 2)
        self.c.w('kk-stop-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.assertPin('kk_stop', 'ERROR', 2)

    def test_node_bs_commit_not_landed_is_not_reached(self):
        self.c.w('h-moved.rc', '1\n')
        got, r, _ = self.got()
        self.assertEqual((got['kk_moved'], got['kk_keep'], got['kk_nodeb'], r), ('ERROR', 'ERROR', 'ERROR', 2))

    def test_the_dry_run_must_exit_2(self):
        self.c.w('kk_dry_run.rc', '0\n')
        self.assertPin('kk_dry_run', 'FAILED', 1)

    def test_the_dry_run_must_change_nothing(self):
        self.c.sums('kk_dry_run-post', **{'rebase.record': '0d'})
        self.assertPin('kk_dry_run', 'FAILED', 1)

    def test_the_dry_run_figures(self):
        for line in (f'absent_bytes {SIZE}', 'upload_bytes 4096', f'head {C1}'):
            with self.subTest(line):
                k = line.split()[0]
                good = {'head': H, 'absent_bytes': SIZE - PRESENT * 4096, 'upload_bytes': SIZE}
                good[k] = line.split()[1]
                self.c.w('kk_dry_run.out', ''.join(f'{a} {b}\n' for a, b in good.items()))
                self.assertPin('kk_dry_run', 'FAILED', 1)

    def test_a_figure_not_said_fails(self):
        self.c.w('kk_dry_run.out', f'head {H}\nupload_bytes {SIZE}\n')
        self.assertPin('kk_dry_run', 'FAILED', 1)

    def test_the_keep_must_end_0_and_the_agent_say_so(self):
        self.c.w('keep.rc', '1\n')
        self.assertPin('kk_keep', 'FAILED', 1)
        self.c.keep()
        self.c.w('keep.err', 'skyzfs-agent: rebase: done\n')
        self.assertPin('kk_keep', 'FAILED', 1)

    def test_the_header_after_the_keep(self):
        for kv in ({'mark': 'begun'}, {'base': B0}, {'tentative_blocks': 3}, {'firm_blocks': BLOCKS - 1},
                   {'present_blocks': BLOCKS - 1}, {'pending': 'yes'}, {'approved_head': B0}):
            with self.subTest(kv):
                want = dict(version=4, mark='rebased', base=H, approved_head=H, present_blocks=BLOCKS,
                            firm_blocks=BLOCKS, tentative_blocks=0)
                want.update(kv)
                self.c.w('header-kept.tsv', header(**want))
                self.assertPin('kk_header', 'FAILED', 1)

    def test_a_record_or_copies_left_fails(self):
        for left in ck.KEPT_OUT:
            with self.subTest(left):
                self.c.w('files-kept.txt', f'home.img\n{left}\n')
                self.assertPin('kk_dropped', 'FAILED', 1)

    def test_a_chunk_of_head_after_the_keep_fails(self):
        t = read_of(1).splitlines()
        t[3] = read_of(2).splitlines()[3]
        self.c.w('kk-read.tsv', '\n'.join(t) + '\n')
        self.assertPin('kk_read', 'FAILED', 1)

    def test_a_read_not_whole_fails(self):
        self.c.w('kk-read.rc', '1\n')
        self.assertPin('kk_read', 'FAILED', 1)

    def test_head_as_the_stop_cannot_tell(self):
        self.c.read('kk-head', 1)
        self.assertPin('ctl_kk_head_differs', 'FAILED', 1)

    def test_the_pools_files_and_the_snapshots(self):
        for label, key in (('pool-after', 'kk_files'), ('snap-after', 'kk_snapshot')):
            with self.subTest(key):
                self.c.w(f'{label}.sha256', f'{sha(99)}  a\n')
                self.assertPin(key, 'FAILED', 1)
                self.c.w(f'{label}.sha256', '')
                self.assertPin(key, 'FAILED', 1)
                self.c.drop(f'{label}.sha256')
                self.assertPin(key, 'ERROR', 2)
        self.c.w('pool-after.sha256', f'{sha(7)}  a\n')
        self.c.w('pool-before.sha256', '')
        self.assertPin('kk_files', 'ERROR', 2)

    def test_a_scrub_with_errors_fails(self):
        self.c.w('scrub-status.txt', '  scan: scrub repaired 4K in 00:00:01 with 2 errors on Mon\n')
        self.assertPin('kk_scrub', 'FAILED', 1)

    def test_the_first_cut_must_be_whole(self):
        for kv in ({'upload_rule': 'delta'}, {'upload_mismatches': 1}, {'uploaded_whole': 0}):
            with self.subTest(kv):
                st = dict(uploaded=1, uploaded_whole=1, upload_rule='whole', upload_mismatches=0)
                st.update(kv)
                self.c.wait('kk-first', 6, **st)
                self.assertPin('kk_first_whole', 'FAILED', 1)
        self.c.wait('kk-first', 6, uploaded=1, uploaded_whole=1, upload_rule='whole', upload_mismatches=0)
        self.c.w('kk-first-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.assertPin('kk_first_whole', 'FAILED', 1)

    def test_no_cut_taken_is_not_reached(self):
        self.c.wait('kk-first', '', uploaded=0, uploaded_whole=0, cuts=0)
        self.assertPin('kk_first_whole', 'ERROR', 2)
        self.c.wait('kk-first', '', uploaded=0, uploaded_whole=0, cuts=3)
        self.assertPin('kk_first_whole', 'FAILED', 1)

    def test_the_first_upload_deduced_from_the_keys(self):
        # Which upload was first, from uploaded, uploaded_whole and the last rule (runs 49314467810,
        # 49323605367 and 49336762397: a whole and a delta before the first read).
        for (up, whole, rule, mism), want in (
                ((1, 1, 'whole', 0), 'ok'),            # the delta not yet taken
                ((2, 1, 'delta', 0), 'ok'),            # the second a delta: the first whole
                ((2, 2, 'whole', 0), 'ok'),            # both whole
                ((2, 1, 'whole', 0), 'FAILED'),        # the second whole: the first a delta
                ((1, 0, 'delta', 0), 'FAILED'),        # the one upload a delta
                ((2, 0, 'delta', 0), 'FAILED'),        # no upload whole
                ((1, 1, 'delta', 0), 'FAILED'),        # keys that disagree
                ((2, 1, 'delta', 1), 'FAILED'),        # a mismatch
                ((3, 1, 'delta', 0), 'ERROR'),         # the first two's order open: not reached
                ((3, 0, 'delta', 0), 'FAILED'),        # none whole: the first a delta, however many
                ((5, 2, 'delta', 0), 'ERROR')):
            with self.subTest(up=up, whole=whole, rule=rule, mismatches=mism):
                self.c.wait('kk-first', 3, uploaded=up, uploaded_whole=whole, upload_rule=rule,
                            upload_mismatches=mism)
                self.assertPin('kk_first_whole', want, {'ok': 0, 'FAILED': 1, 'ERROR': 2}[want])

    def test_no_uploaded_key(self):
        st = dict(uploaded_whole=1, upload_rule='whole', upload_mismatches=0)
        self.c.wait('kk-first', 3, **st)
        self.assertPin('kk_first_whole', 'FAILED', 1)

    def test_the_first_cut_onto_h(self):
        self.c.w('log.txt', log((C1, B0), (B0, None)))
        self.assertPin('kk_parent', 'FAILED', 1)

    def test_h_by_its_hash(self):
        self.c.w('h-log.txt.rc', '4\n')
        self.assertPin('kk_h_reachable', 'FAILED', 1)
        self.c.w('h-log.txt.rc', '0\n')
        self.c.w('h-log.txt', log((B0, None)))
        self.assertPin('kk_h_reachable', 'FAILED', 1)

    def test_node_b(self):
        nb = NodeB()
        self.assertPin('kk_nodeb', 'ok', 0, node_b=nb)
        self.assertEqual(nb.calls, [('cut-kkeep', 'head', 'kk1', 1)])
        for stage in ('import', 'files', 'copies'):
            with self.subTest(stage):
                self.assertPin('kk_nodeb', 'FAILED', 1, node_b=NodeB(stage))

    def test_node_b_not_run_where_the_keep_failed(self):
        nb = NodeB()
        self.c.w('keep.rc', '1\n')
        self.assertPin('kk_nodeb', 'ERROR', 1, node_b=nb)
        self.assertEqual(nb.calls, [])

    def test_control_base_early_missed(self):
        self.c.read('ctl-base-early-read', 1)
        self.assertPin('ctl_kk_base_early', 'FAILED', 1)

    def test_control_base_early_refused_by_k3_is_not_reached(self):
        self.c.w('ctl-base-early-keep.rc', '1\n')
        self.assertPin('ctl_kk_base_early', 'ERROR', 2)

    def test_the_course_said_and_the_rigs_error(self):
        self.c.w('verdicts.tsv', 'files\tdiffer\n')
        self.c.w('rig-error.txt', 'the pool did not import\n')
        got, r, _ = self.got()
        self.assertEqual((got['course_files'], got['rig_error'], r), ('FAILED', 'ERROR', 1))

    def test_another_course_or_none(self):
        self.c.w('course.txt', 'kkeep-rule\n')
        self.assertPin('rig_error', 'ERROR', 2)
        shutil.rmtree(self.c.k)
        self.assertPin('rig_error', 'ERROR', 2)


class Blocks(Base):
    name = 'kkeep-blocks'

    def test_a_bound_not_below_the_size_is_not_reached(self):
        self.c.w('kb-serve-status.txt', status(cache_bound=SIZE))
        self.assertPin('kb_bound', 'ERROR', 2)

    def test_a_first_cut_that_did_not_commit_is_not_reached(self):
        # Run 49288173105: kb0-cut waited out its limit (upload_checked head_moved), and the keep ran anyway.
        self.c.wait('kb0-cut', '', uploaded=0, upload_checked='head_moved', upload_mismatches=2)
        got, r, lines = self.got()
        self.assertEqual((got['kb_first_cut'], got['kb_keep'], r), ('ERROR', 'ERROR', 2))
        self.assertIn('head_moved', lines['kb_first_cut'][1])
        self.c.drop('kb0-cut-wait.tsv')
        self.assertPin('kb_first_cut', 'ERROR', 2)

    def test_the_control_needs_its_own_first_cut(self):
        self.c.wait('ctl-evict-early-kb0-cut', 200, uploaded=0)
        got, r, _ = self.got()
        self.assertEqual((got['kb_first_cut'], got['ctl_kb_evict_early'], r), ('ok', 'ERROR', 2))

    def test_the_base_early_control_needs_its_own_first_cut(self):
        # The review of #287: the rig's fault in that cycle must not read FAILED ("plant not seen").
        self.c.blocks_read('ctl-base-early-blocks-read')
        self.c.wait('ctl-base-early-kb0-cut', 200, uploaded=0)
        got, r, lines = self.got()
        self.assertEqual((got['kb_first_cut'], got['ctl_kb_base_early'], r), ('ok', 'ERROR', 2), lines)
        self.c.drop('ctl-base-early-kb0-cut-wait.tsv')
        self.assertPin('ctl_kb_base_early', 'ERROR', 2)

    def test_a_table_that_cannot_tell_is_not_reached(self):
        for n, (o, want, _) in BLOCK_TABLE.items():
            with self.subTest(n):
                rows = dict(BLOCK_TABLE)
                rows[n] = (o, want, want)
                self.c.w('blocks.tsv', ''.join(f'{a}\t{b}\t{c}\t{d}\n' for a, (b, c, d) in rows.items()))
                got, r, _ = self.got()
                self.assertEqual((got['kb_blocks'], got[f'kb_{n}'], r), ('ERROR', 'ERROR', 2))

    def test_the_hole_must_want_zeros(self):
        rows = dict(BLOCK_TABLE)
        rows['hole'] = (122880, sha(6), sha(5))
        self.c.w('blocks.tsv', ''.join(f'{a}\t{b}\t{c}\t{d}\n' for a, (b, c, d) in rows.items()))
        self.assertPin('kb_blocks', 'ERROR', 2)

    def test_each_block_read_as_head_or_otherwise_fails(self):
        for n, (o, _, head) in BLOCK_TABLE.items():
            for got in (head, sha(77)):
                with self.subTest(n, got=got):
                    self.c.blocks_read('blocks-read', **{n: (o, got)})
                    lines = self.assertPin(f'kb_{n}', 'FAILED', 1)
                    self.assertEqual('reads as head' in lines[f'kb_{n}'][1], got == head)
        self.c.blocks_read('blocks-read')
        self.assertPin('kb_hole', 'ok', 0)

    def test_a_block_read_elsewhere_or_not_read_fails(self):
        self.c.blocks_read('blocks-read', both=(4096, sha(3)))
        self.assertPin('kb_both', 'FAILED', 1)
        self.c.w('blocks-read.tsv', f'h_only\t40960\t{sha(1)}\n')
        self.assertPin('kb_hole', 'FAILED', 1)

    def test_the_rest_of_the_device(self):
        self.c.read('kb-read', 6)
        self.assertPin('kb_rest', 'FAILED', 1)

    def test_after_eviction(self):
        self.c.blocks_read('blocks-evict-read', h_only=(40960, sha(2)))
        self.assertPin('kb_after_evict', 'FAILED', 1)

    def test_eviction_with_a_whole_cut_or_under_the_bound_is_not_reached(self):
        for kv in ({'uploaded_whole': 1}, {'cache_used_image': 1024}):
            with self.subTest(kv):
                st = dict(uploaded_whole=0, cache_used_image=SIZE, cache_bound=4 * trc.MIB)
                st.update(kv)
                self.c.w('kb-evict-status.txt', status(**st))
                self.assertPin('kb_after_evict', 'ERROR', 2)

    def test_controls_missed(self):
        self.c.blocks_read('ctl-base-early-blocks-read')
        self.assertPin('ctl_kb_base_early', 'FAILED', 1)
        self.c.blocks_read('ctl-evict-early-blocks-read')
        self.assertPin('ctl_kb_evict_early', 'FAILED', 1)

    def test_eviction_that_brought_the_image_under_the_bound_is_reached(self):
        self.c.w('ctl-evict-early-evict-status.txt',
                 status(uploaded_whole=0, cache_used_image=1024, cache_bound=4 * trc.MIB, cache_evicted=454))
        self.c.blocks_read('ctl-evict-early-blocks-read', h_only=(40960, sha(2)))
        self.assertPin('ctl_kb_evict_early', 'CAUGHT', 0)
        self.c.w('ctl-evict-early-evict-status.txt',
                 status(uploaded_whole=0, cache_used_image=1024, cache_bound=4 * trc.MIB, cache_evicted=0))
        self.assertPin('ctl_kb_evict_early', 'ERROR', 2)

    def test_control_evict_early_needs_its_premise(self):
        self.c.w('ctl-evict-early-evict-status.txt', status(uploaded_whole=1, cache_used_image=SIZE, cache_bound=1))
        self.assertPin('ctl_kb_evict_early', 'ERROR', 2)


class Kills(Base):
    name = 'kkeep-kills'

    def test_killed_elsewhere_fails_and_no_hook_is_not_reached(self):
        self.c.w('kx_firm_kill.err', 'skyzfsd: test hook --kill-at-rebase: killed fetch:1\n')
        self.assertPin('kx_firm_killed', 'FAILED', 1)
        # Ended before its point with a refusal: a verdict on the daemon (the review of #287).
        for rc in ('1', '17', '18'):
            with self.subTest(rc):
                self.c.w('kx_firm_kill.rc', f'{rc}\n')
                self.c.w('kx_firm_kill.err', 'skyzfsd: rebase: refused\n')
                got, r, _ = self.got()
                self.assertEqual((got['kx_firm_killed'], got['kx_firm_start'], r), ('FAILED', 'ERROR', 1))
        # Ended 0 with no hook: the point was never reached, the rig's.
        self.c.w('kx_firm_kill.rc', '0\n')
        self.c.w('kx_firm_kill.err', 'skyzfsd: rebase: done\n')
        got, r, _ = self.got()
        self.assertEqual((got['kx_firm_killed'], got['kx_firm_start'], got['kx_firm_abort'], r),
                         ('ERROR', 'ERROR', 'ERROR', 2))

    def test_each_point_before_r3_is_killed_again_and_resumed(self):
        for point, phase in FILLED.kills:
            if phase != 'before_r3':
                continue
            s = f'kx_{ck.slug(point)}'
            with self.subTest(point):
                lines = self.assertPin(f'{s}_resumed', 'ok', 0)
                self.assertEqual(lines[f'{s}_killed_again'][0], 'ok')
                self.c.drop(f'{s}_kill2.rc')
                got, r, _ = self.got()
                self.assertEqual((got[f'{s}_killed_again'], got[f'{s}_resumed'], got[f'{s}_rerun'],
                                  got[f'{s}_bytes'], r), ('ERROR',) * 4 + (2,))
                self.c.kkeep_kills()
                self.c.w(f'{s}_kill2.err', 'skyzfsd: test hook --kill-at-rebase: killed copies\n')
                self.assertPin(f'{s}_killed_again', 'FAILED', 1)
                self.c.kkeep_kills()

    def test_the_rerun_must_take_up_the_record(self):
        # Killed at its point and no record left: the daemon's state, FAILED (the review of #287).
        self.c.w('files-kx_begun-resume.txt', 'home.img\npresent.map\n')
        got, r, _ = self.got()
        self.assertEqual((got['kx_begun_resumed'], got['kx_begun_rerun'], r), ('FAILED', 'ERROR', 1))
        self.c.drop('files-kx_begun-resume.txt')
        self.assertPin('kx_begun_resumed', 'ERROR', 2)

    def test_a_rerun_onto_another_head_is_refused(self):
        self.c.w('kx_firm_other_onto.rc', '0\n')
        self.assertPin('kx_firm_other_onto', 'FAILED', 1)
        self.c.refusal('kx_firm_other_onto', 2, FILLED_WORDS['kx_other_onto'])
        self.c.sums('kx_firm_other_onto-post', **{'rebase.record': '0e'})
        self.assertPin('kx_firm_other_onto', 'FAILED', 1)
        self.c.refusal('kx_firm_other_onto', 2, FILLED_WORDS['kx_other_onto'])
        self.c.w('files-kx_firm-resume.txt', 'home.img\n')
        self.assertPin('kx_firm_other_onto', 'ERROR', 1)  # not reached; kx_firm_resumed reads FAILED

    def test_before_r3_the_bytes_are_the_fresh_volumes(self):
        # The re-run's arm runs on S-r: its bytes against S-r's stop, not the abort arm's volume's.
        self.c.read('kx_begun-stop-read', 3)
        self.assertPin('kx_begun_bytes', 'ok', 0)
        self.c.read('kx_begun-r-stop-read', 3)
        self.assertPin('kx_begun_bytes', 'FAILED', 1)
        self.c.drop('kx_begun-r-stop-read.tsv')
        self.assertPin('kx_begun_bytes', 'ERROR', 2)
        # Past R3 the row has one volume.
        self.c.read('kx_copies-stop-read', 3)
        self.assertPin('kx_copies_bytes', 'FAILED', 1)

    def test_the_rerun_says_what_it_fetched(self):
        self.c.w('kx_begun_rerun.out', f"kept the volume's content onto {H}: fetched 4096 bytes of the old base {B0} "
                                       'in this run, made firm in 1 batches\n')
        lines = self.assertPin('kx_begun_rerun', 'ok', 0)
        self.assertIn('fetched 4096 bytes in this run', lines['kx_begun_rerun'][1])

    def test_a_kill_with_another_exit_fails(self):
        self.c.w('kx_begun_kill.rc', '0\n')
        self.assertPin('kx_begun_killed', 'FAILED', 1)

    def test_the_start_must_refuse_13_and_add_nothing(self):
        self.c.w('kx_record_start.rc', '0\n')
        self.assertPin('kx_record_start', 'FAILED', 1)
        self.c.refusal('kx_record_start', 13, FILLED_WORDS['kx_start'], start=True)
        self.c.w('kx_record_start-dev-post.txt', 'ublkb0\nublkb1\n')
        self.assertPin('kx_record_start', 'FAILED', 1)
        self.c.w('kx_record_start-dev-post.txt', 'ublkb0\n')
        self.c.sums('kx_record_start-post', **{'volume.start': '01'})
        self.assertPin('kx_record_start', 'FAILED', 1)

    def test_the_abort(self):
        for fn, text in (('kx_begun_abort.rc', '1\n'),
                         ('header-kx_begun-abort.tsv', header(version=4, mark='begun', base=B0)),
                         ('header-kx_begun-abort.tsv', header(base=H)),
                         ('header-kx_begun-abort.tsv', header(version=4, base=B0)),
                         ('files-kx_begun-abort.txt', 'copies.img\nrebase.record\n'),
                         ('files-kx_begun-abort.txt', 'home.img\n')):
            with self.subTest(fn, text=text):
                self.c.kill_row('begun', 'before_r3')
                self.c.w(fn, text)
                self.assertPin('kx_begun_abort', 'FAILED', 1)

    def test_each_row_holds_the_abort_to_its_own_old_base(self):
        self.c.w('header-kx_firm-stop.tsv', header(base=C1, present_blocks=PRESENT))
        self.assertPin('kx_firm_abort', 'FAILED', 1)
        self.c.w('header-kx_firm-abort.tsv', header(base=C1, versions='3,4,4'))
        got, r, _ = self.got()
        self.assertEqual((got['kx_firm_abort'], got['kx_record_abort'], r), ('ok', 'ok', 0))
        self.c.drop('header-kx_firm-stop.tsv')
        self.assertPin('kx_firm_abort', 'ERROR', 2)

    def test_the_aborts_own_point(self):
        self.c.w('kx_abort_kill.err', 'skyzfsd: test hook --kill-at-rebase: killed removed\n')
        self.assertPin('kx_abort_killed', 'FAILED', 1)
        self.c.kill_row('abort', 'abort')
        self.c.w('kx_abort_start.rc', '0\n')
        self.assertPin('kx_abort_start', 'FAILED', 1)
        self.c.kill_row('abort', 'abort')
        self.c.w('files-kx_abort-abort.txt', 'copies.img\nrebase.record\n')
        self.assertPin('kx_abort_abort', 'FAILED', 1)

    def test_after_the_abort_it_serves_stopped_and_copies_out(self):
        self.c.wait('kx_fetch_1-abort', 3, upload_state='idle', upload_eviction='allowed')
        self.assertPin('kx_fetch_1_abort_serves', 'FAILED', 1)
        self.c.kill_row('fetch:1', 'before_r3')
        self.c.w('kx_fetch_1-copyout.rc', '1\n')
        self.assertPin('kx_fetch_1_copyout', 'FAILED', 1)
        self.c.w('kx_fetch_1-copyout.rc', '0\n')
        self.c.w('kx_fetch_1-copyout.sha256', f'{sha(1)}  a\n')
        self.assertPin('kx_fetch_1_copyout', 'FAILED', 1)

    def test_an_abort_at_or_past_r3_is_refused_with_nothing_changed(self):
        self.c.w('kx_copies_abort.rc', '0\n')
        self.assertPin('kx_copies_abort', 'FAILED', 1)
        self.c.refusal('kx_copies_abort', 2, FILLED_WORDS['kx_abort_past'])
        self.c.sums('kx_copies_abort-post', **{'present.map': '33'})
        self.assertPin('kx_copies_abort', 'FAILED', 1)

    def test_the_rerun(self):
        self.c.w('kx_rebased_rerun.rc', '1\n')
        got, r, _ = self.got()
        self.assertEqual((got['kx_rebased_rerun'], got['kx_rebased_bytes'], r), ('FAILED', 'ERROR', 1))

    def test_a_rerun_after_the_records_removal_is_refused_12(self):
        self.c.w('kx_removed_rerun.rc', '0\n')
        self.assertPin('kx_removed_rerun', 'FAILED', 1)

    def test_the_rerun_converges_to_the_bytes(self):
        self.c.read('kx_firm-read', 7)
        self.assertPin('kx_firm_bytes', 'FAILED', 1)

    def test_the_course_ran_another_matrix(self):
        self.c.w('kills.txt', 'record\nbegun\n')
        self.assertPin('kx_matrix', 'ERROR', 2)

    def test_k2_failing_on_demand(self):
        for fn, text in (('k2_rerun.rc', '1\n'), ('files-k2.txt', 'copies.img\nhome.img\n'),
                         ('files-k2.txt', 'rebase.record\n'),
                         ('header-k2.tsv', header(base=B0))):
            with self.subTest(fn, text=text):
                self.c.k2('')
                self.c.w(fn, text)
                self.assertPin('kx_k2_old_base', 'FAILED', 1)

    def test_k2_not_reached(self):
        for fn, text in (('k2_kill.err', 'skyzfsd: test hook --kill-at-rebase: killed firm\n'),
                         ('k2-removed.rc', '1\n'), ('k2_kill.rc', '0\n')):
            with self.subTest(fn):
                self.c.k2('')
                self.c.w(fn, text)
                self.assertPin('kx_k2_old_base', 'ERROR', 2)

    def test_control_copies_first(self):
        self.c.k2('ctl-copies-first-')
        self.assertPin('ctl_kx_copies_first', 'FAILED', 1)
        self.c.k2('ctl-copies-first-', copies=False)
        self.c.w('ctl-copies-first-k2_rerun.rc', '1\n')
        lines = self.assertPin('ctl_kx_copies_first', 'CAUGHT', 0)
        self.assertIn('copies.img gone', lines['ctl_kx_copies_first'][1])
        self.c.k2('ctl-copies-first-')
        self.c.w('ctl-copies-first-k2_rerun.rc', '1\n')
        self.assertPin('ctl_kx_copies_first', 'ERROR', 2)


class Refuse(Base):
    name = 'kkeep-refuse'

    def test_a_wrong_exit_fails_each(self):
        for label, (code, _) in ck.REFUSALS.items():
            with self.subTest(label):
                self.c.w(f'{label}.rc', '0\n')
                self.assertPin(label, 'FAILED', 1)
                self.c.w(f'{label}.rc', f'{code}\n')

    def test_a_changed_file_fails_each(self):
        for label in ck.REFUSALS:
            with self.subTest(label):
                self.c.sums(f'{label}-post', **{'home.img': '44'})
                self.assertPin(label, 'FAILED', 1)
                self.c.sums(f'{label}-post')

    def test_other_words_fail_each(self):
        for label in ck.REFUSALS:
            with self.subTest(label):
                self.c.w(f'{label}.err', 'skyzfsd: rebase: something else\n')
                self.assertPin(label, 'FAILED', 1)
                self.c.refusal(label, ck.REFUSALS[label][0], FILLED_WORDS[label])

    def test_the_agent_must_refuse_before_skyzfsd(self):
        for label in ('kr_imported', 'kr_under_way', 'ka_order_under_way', 'ka_order_corrupt', 'ka_order_held'):
            with self.subTest(label):
                self.c.w(f'{label}.err', f'{FILLED_WORDS[label]}\n{rb_ran()}\n')
                self.assertPin(label, 'FAILED', 1)
                self.c.refusal(label, ck.REFUSALS[label][0], FILLED_WORDS[label])

    def test_the_table_is_the_codes(self):
        # skyzfsd's lock 5; the agent's (program.rs's exit): HELD 8, RECORD 6, ERROR 1, IMPORTED 14,
        # DAEMON_HELD 15 with skyzfsd run; each other refusal before skyzfsd.
        labels = ('kr_lock', 'ka_held', 'ka_order_held', 'ka_order_corrupt', 'ka_order_under_way', 'kr_under_way',
                  'kr_imported')
        self.assertEqual({k: ck.REFUSALS[k] for k in labels},
                         {'kr_lock': (5, None), 'ka_held': (15, True), 'ka_order_held': (8, False),
                          'ka_order_corrupt': (6, False), 'ka_order_under_way': (1, False),
                          'kr_under_way': (1, False), 'kr_imported': (14, False)})

    def test_a_held_lock_through_the_agent_is_15_and_runs_skyzfsd(self):
        self.c.w('ka_held.rc', '5\n')
        self.assertPin('ka_held', 'FAILED', 1)
        self.c.w('ka_held.rc', '15\n')
        self.c.w('ka_held.err', 'skyzfsd: rebase: a daemon holds this volume\n')
        self.assertPin('ka_held', 'FAILED', 1)

    def test_the_agent_checks_in_the_order_8_6_1_14(self):
        # Each label holds two checks at once: the one before must be shown, not the one after.
        for label, later in (('ka_order_held', 'ka_order_corrupt'), ('ka_order_corrupt', 'ka_order_under_way'),
                             ('ka_order_under_way', 'kr_imported')):
            with self.subTest(label):
                self.c.refusal(label, ck.REFUSALS[later][0], FILLED_WORDS[later])
                self.assertPin(label, 'FAILED', 1)
                self.c.refusal(label, ck.REFUSALS[label][0], FILLED_WORDS[label])
                self.assertPin(label, 'ok', 0)

    def test_a_lock_not_held_is_not_reached(self):
        for label, fn in ck.LOCK_PREMISE.items():
            for text in (None, 'free\n'):
                with self.subTest((label, text)):
                    if text is None:
                        self.c.drop(fn)
                    else:
                        self.c.w(fn, text)
                    self.assertPin(label, 'ERROR', 2)
                    self.c.w(fn, 'held\n')

    def test_no_publish_under_way_is_not_reached(self):
        for edit in (lambda: self.c.drop('ag2-publish.rc'), lambda: self.c.w('ag2-record.txt', 'enrolled -\n')):
            with self.subTest(edit):
                self.c.kkeep_refuse()
                edit()
                got, r, _ = self.got()
                self.assertEqual({k: got[k] for k in ('kr_under_way', 'ka_order_under_way', 'kr_abort_under_way')},
                                 dict.fromkeys(('kr_under_way', 'ka_order_under_way', 'kr_abort_under_way'), 'ERROR'))
                self.assertEqual(r, 2)

    def test_the_abort_is_not_refused_for_a_publish_under_way(self):
        self.assertPin('kr_abort_under_way', 'ok', 0)
        for fn, text in (('kr_abort_under_way.rc', '1\n'),
                         ('kr_abort_under_way.err', 'skyzfs-agent: rebase: a publish is under way\n'),
                         ('header-kr_abort_under_way.tsv', header(version=4, mark='begun', base=B0)),
                         ('files-kr_abort_under_way.txt', 'home.img\nrebase.record\n')):
            with self.subTest(fn):
                self.c.kkeep_refuse()
                self.c.w(fn, text)
                self.assertPin('kr_abort_under_way', 'FAILED', 1)
        self.c.kkeep_refuse()
        self.c.drop('files-kr_abort_under_way.txt')
        self.assertPin('kr_abort_under_way', 'ERROR', 2)

    def test_the_abort_waits_for_the_agent(self):
        self.c.w('features.txt', features(FILLED, REAL).replace('offered agent:keep-local', 'missing agent:keep-local'))
        self.assertPin('kr_abort_under_way', 'WAITING')

    def test_enospc_needs_the_filler_to_leave_the_keep_short(self):
        self.c.w('kr_enospc-fs.tsv', f'free\t{SIZE}\n')
        self.assertPin('kr_enospc', 'ERROR', 2)
        self.c.w('kr_enospc-fs.tsv', f'free\t{SIZE - PRESENT * 4096}\n')
        self.assertPin('kr_enospc', 'ERROR', 2)
        self.c.w('kr_enospc-fs.tsv', f'free\t{SIZE - PRESENT * 4096 - 1}\n')
        self.assertPin('kr_enospc', 'ok', 0)
        for fn in ('kr_enospc-fs.tsv', 'kr_enospc-dry.out'):
            with self.subTest(fn):
                self.c.kkeep_refuse()
                self.c.drop(fn)
                self.assertPin('kr_enospc', 'ERROR', 2)

    def test_no_space_needs_less_free_than_needed(self):
        self.c.w('kr_no_space-fs.tsv', f'free\t{4 * SIZE}\n')
        self.assertPin('kr_no_space', 'ERROR', 2)
        self.c.drop('kr_no_space-fs.tsv')
        self.assertPin('kr_no_space', 'ERROR', 2)

    def test_enospc_inside_k2(self):
        for fn, text in (('kr_enospc.rc', '1\n'), ('files-kr_enospc.txt', 'home.img\n'),
                         ('header-kr_enospc.tsv', header(base=B0))):
            with self.subTest(fn):
                self.c.kkeep_refuse()
                self.c.w(fn, text)
                self.assertPin('kr_enospc', 'FAILED', 1)

    def test_control_refusal(self):
        self.c.sums('ctl-refuse-post')
        self.assertPin('ctl_kr_refusal', 'FAILED', 1)
        self.c.sums('ctl-refuse-pre0', **{'lock': '00'})
        self.assertPin('ctl_kr_refusal', 'ERROR', 2)


def rb_ran():
    return 'skyzfs-agent: rebase: skyzfsd rebase exited with status 2 (agent exit 2)'


class Rule(Base):
    name = 'kkeep-rule'

    def test_stops_again(self):
        for kv in ({'uploaded': 1}, {'upload_eviction': 'allowed'}, {'upload_why': 'no cut held'},
                   {'upload_why': f'cut 2 waits: head {H2[:16]} not from base {H[:16]}'}):
            with self.subTest(kv):
                st = dict(upload_state='no_descent', upload_eviction='stopped', uploaded=0,
                          upload_why=f'no cut held: head {H2[:16]} not from base {H[:16]}')
                st.update(kv)
                self.c.wait('ru', 3, **st)
                self.assertPin('ru_stops_again', 'FAILED', 1)

    def test_head_moved_and_kept(self):
        for kv in ({'upload_checked': 'matched'}, {'uploaded': 1}):
            with self.subTest(kv):
                st = dict(upload_checked='head_moved', uploaded=0)
                st.update(kv)
                self.c.wait('ru2', 5, **st)
                self.assertPin('ru_head_moved', 'FAILED', 1)
        self.c.w('ru2-end-status.txt', status(uploaded=1))
        self.assertPin('ru_head_kept', 'FAILED', 1)
        self.c.w('ru2-end-status.txt', status(uploaded=0))
        self.c.w('ru2-row-after.txt', f'head\t{D1}\n')
        self.assertPin('ru_head_kept', 'FAILED', 1)

    def test_not_ready_is_not_reached(self):
        for fn, text in (('ru-kill.tsv', 'status\t0\nhow\trig\n'), ('ru-rolled.txt', f'head\t{D1}\n'),
                         ('ru2_keep.rc', '1\n')):
            with self.subTest(fn):
                self.c.kkeep_rule()
                self.c.w(fn, text)
                got, r, _ = self.got()
                self.assertEqual((got['ru_ready'], got['ru_head_moved'], got['ru_head_kept'], r),
                                 ('ERROR', 'ERROR', 'ERROR', 2))

    def test_no_control(self):
        # The widened rule is a unit test's defect only (check.rs): no line waits for a plant that cannot come.
        self.assertEqual([k for k, _ in ck.expected('kkeep-rule', REAL) if k.startswith('ctl_')], [])


class Cost(Base):
    name = 'kkeep-cost'

    def test_info_only(self):
        got, r, lines = self.got()
        self.assertEqual(set(got.values()), {'INFO'})
        self.assertIn('landed', lines['kc_8g_load'][1])
        self.assertIn('balances', lines['kc_8g_load'][1])
        self.assertIn('2 batches', lines['kc_1g_idle_batches'][1])

    def test_not_landed_and_not_balanced_are_info(self):
        self.c.w('kc_8g_load-status.txt', status(cuts=9, uploaded=0, uploaded_whole=0, upload_found_committed=0,
                                                 upload_committed_gone=0, upload_committed_kept=0, cuts_replaced=0,
                                                 cuts_abandoned=6, cuts_held=1, upload_state='reading'))
        lines = self.assertPin('kc_8g_load', 'INFO', 0)
        self.assertIn('not landed', lines['kc_8g_load'][1])
        self.assertIn('does not balance (7 accounted', lines['kc_8g_load'][1])

    def test_the_balance(self):
        st = {k: '0' for k in ck.COST_KEYS}
        st.update(cuts='9', uploaded='2', upload_found_committed='1', upload_committed_gone='1',
                  cuts_replaced='3', cuts_abandoned='3', cuts_held='1')
        self.assertEqual(ck.balance(st), (9, 9))
        st['upload_committed_kept'] = '1'
        self.assertEqual(ck.balance(st), (9, 8))
        del st['cuts_held']
        self.assertIsNone(ck.balance(st))

    def test_a_row_not_run_or_another_stop_is_the_rigs(self):
        self.c.w('kc_1g_load-time.tsv', 'stop_s\t60\nsize_bytes\t1073741824\n')
        self.assertPin('kc_1g_load', 'ERROR', 2)
        self.c.drop('kc_1g_idle-status.txt')
        self.assertPin('kc_1g_idle', 'ERROR', 2)
        self.c.w('kc_8g_idle-status.txt', status(cuts=1))
        self.assertPin('kc_8g_idle', 'ERROR', 2)


class Fixed(unittest.TestCase):
    """The section FILL IN LATER as filled from #285: each value against the daemon's own formats and words
    (rebase.rs, keep.rs, cli.rs and rebase.rs's Step and Point in skyzfs-local), copied here as the daemon
    prints them."""

    def test_the_dry_run(self):
        out = ''.join(ln + '\n' for ln in dry_run(H, 7 * 4096, SIZE, 3 * SIZE, 9 * SIZE).splitlines()
                      if ln.split()[0] not in ('upload_bytes', 'space_needed', 'space_found'))
        self.assertEqual(len(out.splitlines()), 17)
        self.assertEqual(ck.dry_run_figures(REAL, out),
                         {'head': H, 'absent_bytes': str(7 * 4096), 'upload_bytes': str(SIZE),
                          'space_needed': str(3 * SIZE), 'space_found': str(9 * SIZE)})
        unknown = out.replace(f'free_found_bytes {9 * SIZE}', 'free_found_bytes unknown')
        self.assertEqual(ck.dry_run_figures(REAL, unknown)['space_found'], 'unknown')
        # Another key that ends the same does not stand in for one.
        self.assertEqual(ck.dry_run_figures(REAL, f'present_bytes 4096\nxhead {H}\n'), {})

    def test_the_batch_line(self):
        err = 'keep: batch 1 firm\nkeep: batch 12 firm\nkeep: batch 3 firmed\nskyzfsd: keep: batch 4 firm\n'
        self.assertEqual(len(re.findall(ck.BATCH_LINE, err, re.M)), 2)

    def test_the_kill_points_in_the_keeps_order(self):
        self.assertEqual([p for p, _ in ck.KILLS],
                         ['record', 'begun', 'fetch:1', 'firm', 'batch:1', 'copies', 'token', 'rebased', 'removed',
                          'abort'])
        phases = [ph for _, ph in ck.KILLS]
        self.assertEqual(phases, ['before_r3'] * 5 + ['r3_on'] * 3 + ['done', 'abort'])
        self.assertTrue(set(phases) <= set(ck.PHASES))

    def test_the_kill_points_are_the_hooks(self):
        # skyzfsd's help (cli.rs) and the hook's line (kill.rs).
        help_ = ('  skyzfsd rebase ... [--kill-at-rebase record|begun|fetch:N|firm|batch:N|copies|token]\n'
                 '                 [--kill-at-rebase rebased|removed] (with --keep-local)\n'
                 '                 [--kill-at-rebase abort|removed] (with --keep-local --abort)\n')
        for p, _ in ck.KILLS:
            with self.subTest(p):
                word = ck.kill_feature(p).split(':', 1)[1]
                self.assertRegex(help_, rf'(\[--kill-at-rebase |\|){re.escape(word)}(:N)?(\||\])')
                m = ck.rb.KILL_HOOK.search(f'skyzfsd: test hook --kill-at-rebase: killed {p}\n')
                self.assertEqual(m.group(1), p)

    def test_the_plants(self):
        self.assertEqual(ck.PLANTS, {'base_early': ('keep-base-early',), 'evict_early': ('keep-evict-early',),
                                     'copies_first': ('keep-copies-first',), 'refuse': ('keep-no-refusal',)})

    def test_no_new_status_key(self):
        self.assertEqual(ck.NEW_STATUS_KEYS, {})

    def test_every_word_is_fixed_and_in_the_daemons_text(self):
        old, hd = 'ab' * 32, 'cd' * 32
        said = {
            'kr_old_base': f"skyzfsd: rebase: the old base {old} cannot be read (not found): collected, or not this "
                           "volume's. Nothing was done: discard instead (--discard-local)",
            'kr_no_space': 'skyzfsd: rebase: the file system has 100 free bytes, and the keep needs 200: the volume '
                           'with every block present',
            'kr_head_moved': f'skyzfsd: rebase: head is {hd} now, not the --onto given ({old}): it moved since. '
                             'Nothing was done',
            'kr_not_cache': 'skyzfsd: rebase: /v: not a cache volume: only a cache volume stops for want of a '
                            'descent. Nothing was done',
            'kr_both': 'skyzfsd: --discard-local and --keep-local: one or the other, not both',
            'kr_other_mode': f'skyzfsd: rebase: a rebase onto {hd} (--keep-local) has begun and not ended: only '
                             '--keep-local ends it, or --keep-local --abort --yes before it gave the held cuts up. '
                             'Nothing was done',
            'kr_abort_past': 'skyzfsd: rebase: the keep has passed step R3 (a new start token, the held cuts given '
                             'up): it cannot be rolled back; run it again to end it. Nothing was done',
            'kk_dry_run': 'skyzfsd: rebase: a dry run: nothing was changed. --yes with --onto head keeps the '
                          "volume's content, onto head",
            'kx_abort_past': 'skyzfsd: rebase: the keep has passed step R3 (a new start token, the held cuts given '
                             'up): it cannot be rolled back; run it again to end it. Nothing was done',
            'kx_again': f'skyzfsd: rebase: head {hd} descends from the base, or is its pending cut\'s commit, which '
                        'the next start advances to: nothing to rebase. Nothing was done',
        }
        for k, v in ck.WORDS.items():
            with self.subTest(k):
                self.assertIsNotNone(v)
                if k in said:
                    self.assertIn(v, said[k])
        # The discard's own other-mode words are not the keep's.
        self.assertNotIn(ck.WORDS['kr_other_mode'], said['kr_other_mode'].replace('--keep-local', '--discard-local'))
        # K2's 17 (the record kept) is not K0's.
        self.assertNotIn(ck.WORDS['kr_old_base'], 'skyzfsd: rebase: the old base cannot be read: not found; the '
                                                  'record is kept: run the keep again')

    def test_the_kept_line(self):
        self.assertIn(ck.KEPT_WORDS, f"kept the volume's content onto {H}: fetched 4096 bytes of the old base {B0} "
                                     "in this run, made firm in 1 batches\n")


class Pending(unittest.TestCase):
    """The section FILL IN LATER emptied (UNFIXED): each pin that needs what is not fixed reads WAITING."""

    WAITS = {
        'kkeep': {'kk_dry_run', 'ctl_kk_base_early'},
        'kkeep-blocks': {'ctl_kb_base_early', 'ctl_kb_evict_early'},
        'kkeep-kills': {'kx_matrix', 'kx_k2_old_base', 'ctl_kx_copies_first'},
        'kkeep-refuse': set(ck.REFUSALS) | {'kr_enospc', 'ctl_kr_refusal'},
        'kkeep-rule': set(),
        'kkeep-cost': {f'{r}_batches' for r in ck.COST_ROWS},
    }

    def lines(self, name, spec=NOTHING_FIXED, edit=None):
        c = Course(name)
        try:
            if edit:
                edit(c)
            return c.lines(spec)
        finally:
            c.done()

    def test_nothing_is_fixed_in_the_copy(self):
        self.assertIsNone(NOTHING_FIXED.dry_run)
        self.assertIsNone(NOTHING_FIXED.batch_line)
        self.assertIsNone(NOTHING_FIXED.kills)
        self.assertEqual(set(NOTHING_FIXED.plants.values()), {None})
        self.assertEqual(set(NOTHING_FIXED.words.values()), {None})

    def test_what_is_not_fixed_waits_and_nothing_else_does(self):
        for name, waits in self.WAITS.items():
            with self.subTest(name):
                lines, r = self.lines(name)
                got = {k for k, (v, _) in lines.items() if v == 'WAITING'}
                self.assertEqual(got, waits, lines)
                self.assertEqual(r, 0, lines)
                self.assertEqual(list(lines), [k for k, _ in ck.expected(name, NOTHING_FIXED)])

    def test_a_build_without_keep_local_waits_everywhere(self):
        for name in ck.COURSES:
            for gate in ck.GATE:
                with self.subTest(name, gate=gate):
                    lines, r = self.lines(name, FILLED, lambda c, g=gate: c.w(
                        'features.txt', features(FILLED).replace(f'offered {g}\n', f'missing {g}\n')))
                    self.assertEqual({v for v, _ in lines.values()}, {'WAITING'}, lines)
                    self.assertEqual(r, 0)

    def test_a_feature_not_said_is_the_rigs(self):
        lines, r = self.lines('kkeep', FILLED, lambda c: c.w('features.txt', 'offered agent:keep-local\n'))
        self.assertEqual({v for v, _ in lines.values()}, {'ERROR'})
        lines, r = self.lines('kkeep', FILLED, lambda c: c.w('features.txt', 'offered skyzfsd:keep-local\n'))
        self.assertEqual(lines['ctl_kk_base_early'][0], 'ERROR')
        self.assertEqual((lines['kk_keep'][0], r), ('ok', 2))
        lines, r = self.lines('kkeep', FILLED, lambda c: c.drop('features.txt'))
        self.assertEqual(lines['rig_error'][0], 'ERROR')

    def test_an_agent_without_keep_local_waits_its_own_refusals_only(self):
        for name in ck.COURSES:
            with self.subTest(name):
                lines, r = self.lines(name, FILLED, lambda c: c.w(
                    'features.txt', features(FILLED).replace('offered agent:keep-local\n',
                                                             'missing agent:keep-local\n')))
                got = {k for k, (v, _) in lines.items() if v == 'WAITING'}
                self.assertEqual(got, set(ck.AGENT_GATED) if name == 'kkeep-refuse' else set(), lines)
                self.assertEqual(r, 0)

    def test_the_keep_by_skyzfsd_itself(self):
        def edit(c):
            c.w('keep.err', 'skyzfsd: test hook --plant x\n')
            c.w('keep.out', f"kept the volume's content onto {H}: fetched 4096 bytes of the old base {B0} in this "
                            "run, made firm in 1 batches\n")
        lines, r = self.lines('kkeep', FILLED, edit)
        self.assertEqual((lines['kk_keep'][0], r), ('ok', 0))

    def test_a_plant_not_offered_waits(self):
        drop = 'plant:keep-k3-unchecked'
        lines, r = self.lines('kkeep', FILLED, lambda c: c.w(
            'features.txt', features(FILLED).replace(f'offered {drop}\n', f'missing {drop}\n')))
        self.assertEqual(lines['ctl_kk_base_early'][0], 'WAITING')
        self.assertIn(drop, lines['ctl_kk_base_early'][1])

    def test_a_kill_point_not_offered_waits_its_row(self):
        lines, r = self.lines('kkeep-kills', FILLED, lambda c: c.w(
            'features.txt', features(FILLED).replace('offered kill:firm\n', 'missing kill:firm\n')))
        for k in ck.kill_keys('firm', 'before_r3'):
            self.assertEqual(lines[k][0], 'WAITING', k)
        self.assertEqual(lines['kx_begun_killed'][0], 'ok')

    def test_no_abort_waits_the_aborts(self):
        lines, r = self.lines('kkeep-kills', FILLED, lambda c: c.w(
            'features.txt', features(FILLED).replace('offered abort\n', 'missing abort\n')))
        for k in ('kx_record_abort', 'kx_record_abort_serves', 'kx_record_copyout', 'kx_copies_abort'):
            self.assertEqual(lines[k][0], 'WAITING', k)
        self.assertEqual(lines['kx_record_rerun'][0], 'ok')
        lines, _ = self.lines('kkeep-refuse', FILLED, lambda c: c.w(
            'features.txt', features(FILLED).replace('offered abort\n', 'missing abort\n')))
        self.assertEqual(lines['kr_abort_past'][0], 'WAITING')

    def test_words_not_fixed_never_pass_but_a_wrong_exit_still_fails(self):
        words = dict(FILLED_WORDS, kr_both=None)
        spec = ck.Spec(FILLED.dry_run, FILLED.batch_line, FILLED.kills, FILLED.plants, words)
        lines, _ = self.lines('kkeep-refuse', spec)
        self.assertEqual(lines['kr_both'][0], 'WAITING')
        lines, r = self.lines('kkeep-refuse', spec, lambda c: c.w('kr_both.rc', '0\n'))
        self.assertEqual((lines['kr_both'][0], r), ('FAILED', 1))

    def test_a_dry_run_figure_wrong_fails_while_its_words_wait(self):
        words = dict(FILLED_WORDS, kk_dry_run=None)
        spec = ck.Spec(FILLED.dry_run, FILLED.batch_line, FILLED.kills, FILLED.plants, words)
        lines, _ = self.lines('kkeep', spec)
        self.assertEqual(lines['kk_dry_run'][0], 'WAITING')
        lines, r = self.lines('kkeep', spec, lambda c: c.w('kk_dry_run.out', f'head {C1}\n'))
        self.assertEqual((lines['kk_dry_run'][0], r), ('FAILED', 1))

    def test_a_new_status_key_waits_where_the_status_lacks_it(self):
        spec = ck.Spec(FILLED.dry_run, FILLED.batch_line, FILLED.kills, FILLED.plants, FILLED_WORDS,
                       {'cache_kept': {'kk_first_whole': 'kk-first-status.txt'}})
        lines, r = self.lines('kkeep', spec)
        self.assertEqual((lines['kk_first_whole'][0], r), ('WAITING', 0))
        lines, r = self.lines('kkeep', spec, lambda c: c.w(
            'kk-first-status.txt', status(cache_kept=1, uploaded=1, uploaded_whole=1, upload_rule='whole',
                                          upload_mismatches=0)))
        self.assertEqual((lines['kk_first_whole'][0], r), ('ok', 0))
        lines, r = self.lines('kkeep', spec, lambda c: c.drop('kk-first-wait.tsv'))
        self.assertEqual(lines['kk_first_whole'][0], 'ERROR')


class Header(unittest.TestCase):
    """--header: the map's header and slots as cache_rebase_check.py reads them, with the marks' kinds."""

    def test_firm_and_tentative(self):
        used = {0: (3, (1, 0, 0, 0), (2, 0, 0, 0)), 51: (7, (0xff,) * 4, (0,) * 4),
                59: (9, (0,) * 4, (1 << 63,) + (0,) * 3), 2: (4, (5, 0, 0, 0), (4, 0, 0, 0))}
        got = ck.read_marks(trc.table(60, used))
        self.assertEqual(got, {'firm_blocks': str(1 + 32 + 2), 'tentative_blocks': str(1 + 1)})

    def test_free_slots_count_nothing(self):
        self.assertEqual(ck.read_marks(trc.table(60, {})), {'firm_blocks': '0', 'tentative_blocks': '0'})
        marked = trc.table(8, {1: (ck.rb.FREE, (1, 0, 0, 0), (2, 0, 0, 0))})
        self.assertEqual(ck.read_marks(marked), {'firm_blocks': '0', 'tentative_blocks': '0'})

    def test_the_command(self):
        d = tempfile.mkdtemp()
        try:
            pm, out = os.path.join(d, 'present.map'), os.path.join(d, 'h.tsv')
            with open(pm, 'wb') as fh:
                fh.write(trc.table(8, {1: (2, (1, 0, 0, 0), (2, 0, 0, 0))}))
            p = subprocess.run([sys.executable, os.path.join(HERE, 'cache_keep_check.py'), '--header', pm, out],
                               capture_output=True, text=True, timeout=60)
            self.assertEqual(p.returncode, 0, p.stderr)
            with open(out) as fh:
                got = cc.read_status(fh.read())
            self.assertEqual((got['slots_used'], got['present_blocks'], got['firm_blocks'], got['tentative_blocks']),
                             ('1', '2', '1', '1'))
            with open(pm, 'wb') as fh:
                fh.write(b'short')
            subprocess.run([sys.executable, os.path.join(HERE, 'cache_keep_check.py'), '--header', pm, out],
                           check=True, timeout=60)
            with open(out) as fh:
                self.assertTrue(fh.read().startswith('error '))
        finally:
            shutil.rmtree(d)


if __name__ == '__main__':
    unittest.main()
