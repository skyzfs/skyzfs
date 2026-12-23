#!/usr/bin/env python3
"""The cut rig's watcher (cut_watch.py) with no object store: node B is a
stand-in script that prints what files in a directory say."""
import os
import shutil
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cut_watch as cw  # noqa: E402

STATE = 'ab' * 16
HEAD = 'cd' * 32

# node B's stand-in: `row` prints DIR/row.txt; `get` copies DIR/head.img
# to --out and, where DIR/move exists, puts its text in row.txt first
# (head moved under the read); DIR/get-rc is get's exit, and DIR/row-rc
# row's; where DIR/get-once exists, get removes it and ends with 2. Each
# call is a line in DIR/calls.
NODEB = textwrap.dedent('''\
    #!/usr/bin/env python3
    import os, shutil, sys
    d = os.environ['FAKE_NODEB']
    cmd, args = sys.argv[1], sys.argv[2:]
    with open(os.path.join(d, 'calls'), 'a') as f:
        f.write(cmd + '\\n')
    def rc(name):
        p = os.path.join(d, name)
        if not os.path.exists(p):
            return 0
        with open(p) as f:
            return int(f.read())
    if cmd == 'row':
        if rc('row-rc'):
            sys.exit(rc('row-rc'))
        with open(os.path.join(d, 'row.txt')) as f:
            sys.stdout.write(f.read())
    elif cmd == 'get':
        once = os.path.join(d, 'get-once')
        if os.path.exists(once):
            os.remove(once)
            sys.exit(2)
        if rc('get-rc'):
            sys.stderr.write('no such object\\n')
            sys.exit(rc('get-rc'))
        mv = os.path.join(d, 'move')
        if os.path.exists(mv):
            shutil.copy(mv, os.path.join(d, 'row.txt'))
            os.remove(mv)
        out = args[args.index('--out') + 1]
        shutil.copy(os.path.join(d, 'head.img'), out)
        print('read\\thead\\t' + 'cd' * 32 + '\\t0')
''')


def row_text(number, group, head=HEAD, state=STATE, gen=None, commit=None, token=None):
    """node B's `row`: head's commit and its generation (the number unless
    GEN), the row, the row's commit where COMMIT (row version 2, F1;
    'none' for version 1), its token where TOKEN (row version 3, a cache
    volume's; 'none' for the others), the lease."""
    return (f'head\t{head}\t{number if gen is None else gen}\nrow\t{state}\t{number}\t{group}\n'
            + ('' if commit is None else f'row_commit\t{commit}\n')
            + ('' if token is None else f'row_token\t{token}\n') + 'lease\trunner\t1\t99\n')


class Pure(unittest.TestCase):
    def test_hash_and_changed(self):
        d = tempfile.mkdtemp(prefix='cw-')
        try:
            p = os.path.join(d, 'img')
            with open(p, 'wb') as f:
                f.write(bytes(4096) + b'\1' * 4096 + bytes(4096) + b'\2' + bytes(100))
            h = cw.hash_image(p)
            self.assertEqual(sorted(h), [1, 3])
            self.assertEqual(h[3], cw.hashlib.sha256(b'\2' + bytes(4095)).digest()[:8].hex())
            self.assertEqual(cw.changed({1: 'a', 2: 'b'}, {1: 'a', 3: 'c'}), {3: 'c', 2: cw.ZERO})
        finally:
            shutil.rmtree(d)

    def test_rows(self):
        got = cw.parse_row(row_text(4, 17))
        self.assertEqual(cw.row_cut(got['row']), (STATE, 4, 17))
        # The row's commit (version 2, F1); none for version 1, and for a
        # node B from before F1 that prints no such line.
        self.assertEqual(got['commit'], 'none')
        self.assertEqual(cw.parse_row(row_text(4, 17, commit='none'))['commit'], 'none')
        got = cw.parse_row(row_text(4, 17, commit=HEAD))
        self.assertEqual((cw.row_cut(got['row']), got['commit']), ((STATE, 4, 17), HEAD))
        # Version 3 (a cache volume's head swap): the commit and the
        # pending cut's token; the others read token none, as does a node
        # B from before that prints no such line.
        got = cw.parse_row(row_text(4, 17, commit=HEAD, token='0f' * 16))
        self.assertEqual((cw.row_cut(got['row']), got['commit'], got['token']), ((STATE, 4, 17), HEAD, '0f' * 16))
        self.assertEqual(cw.parse_row(row_text(4, 17, commit=HEAD, token='none'))['token'], 'none')
        self.assertEqual(cw.parse_row(row_text(4, 17, commit=HEAD))['token'], 'none')
        self.assertIsNone(cw.row_cut('none'))
        self.assertIsNone(cw.row_cut('unreadable 0200'))
        with self.assertRaises(cw.RigError):
            cw.parse_row('head\tnone\n')


class HowNodeBReads(unittest.TestCase):
    """--plain, or the passphrase file SKZ_NODEB_PASSPHRASE_FILE names, never both."""

    def base(self, env):
        with mock.patch.dict(os.environ, env):
            if not env:
                os.environ.pop('SKZ_NODEB_PASSPHRASE_FILE', None)
            return cw.Watcher('/out', 'nb', 'http://x', 'b', 'v').base

    def test_a_plain_volume(self):
        want = ['--plain', '--endpoint', 'http://x', '--bucket', 'b', '--volume', 'v']
        self.assertEqual(self.base({}), want)
        self.assertEqual(self.base({'SKZ_NODEB_PASSPHRASE_FILE': ''}), want)

    def test_an_encrypted_volume(self):
        self.assertEqual(self.base({'SKZ_NODEB_PASSPHRASE_FILE': '/p'}),
                         ['--passphrase-file', '/p', '--endpoint', 'http://x', '--bucket', 'b', '--volume', 'v'])


class Fake(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix='cw-')
        self.out = os.path.join(self.d, 'out')
        self.fake = os.path.join(self.d, 'fake')
        os.makedirs(self.out)
        os.makedirs(self.fake)
        self.nodeb = os.path.join(self.d, 'nodeb')
        with open(self.nodeb, 'w') as f:
            f.write(NODEB)
        os.chmod(self.nodeb, 0o755)
        os.environ['FAKE_NODEB'] = self.fake
        self.w = cw.Watcher(self.out, self.nodeb, 'http://x', 'b', 'v')

    def tearDown(self):
        shutil.rmtree(self.d)
        os.environ.pop('FAKE_NODEB', None)

    def put(self, name, text):
        with open(os.path.join(self.fake, name), 'w' if isinstance(text, str) else 'wb') as f:
            f.write(text)

    def read(self, name, where=None):
        p = os.path.join(where or self.out, name)
        if not os.path.exists(p):
            return ''
        with open(p) as f:
            return f.read()


class Steps(Fake):
    def test_the_row_alone_keeps_heads_generation(self):
        """W02a's case moves the row and not head's line."""
        self.assertEqual(row_text(2, 11, gen=1).splitlines()[0], row_text(1, 10).splitlines()[0])

    def test_each_cut_once_with_what_changed(self):
        self.put('row.txt', 'head\tnone\nrow\tnone\nlease\tnone\n')
        self.assertFalse(self.w.step())
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096 + b'\2' * 4096)
        self.assertTrue(self.w.step())
        self.assertFalse(self.w.step())         # the same cut
        self.put('row.txt', row_text(2, 11, head='ef' * 32))
        self.put('head.img', bytes(4096) + b'\3' * 4096)
        self.assertTrue(self.w.step())
        lines = [ln.split('\t') for ln in self.read('uploaded.tsv').splitlines()]
        self.assertEqual([(ln[0], ln[1], ln[2], ln[4]) for ln in lines],
                         [('1', '10', STATE, '2'), ('2', '11', STATE, '1')])
        blocks = [ln.split('\t') for ln in self.read('uploaded-blocks.tsv').splitlines()]
        self.assertEqual([(k, n, b) for k, n, b, _ in blocks],
                         [('0', '1', '0'), ('0', '1', '1'), ('1', '2', '0'), ('1', '2', '1')])
        self.assertEqual(blocks[2][3], cw.ZERO)
        self.assertEqual(len(self.read('rows.tsv').splitlines()), 6)

    def test_the_rows_commit_is_written_with_its_cut(self):
        """uploaded.tsv's last field is the commit the row names (F1), or
        none; a row whose commit alone moved under the read drops the
        fetch, as one whose cut moved does."""
        self.put('row.txt', row_text(1, 10, commit='none'))
        self.put('head.img', b'\1' * 4096)
        self.assertTrue(self.w.step())
        self.put('row.txt', row_text(2, 11, head='ef' * 32, commit='ef' * 32))
        self.assertTrue(self.w.step())
        self.assertEqual([ln.split('\t')[7] for ln in self.read('uploaded.tsv').splitlines()], ['none', 'ef' * 32])
        self.put('row.txt', row_text(3, 12, head='aa' * 32, commit='aa' * 32))
        self.put('move', row_text(3, 12, head='aa' * 32, commit='bb' * 32))
        self.assertFalse(self.w.step())
        self.assertEqual(len(self.read('uploaded.tsv').splitlines()), 2)

    def test_a_rows_token_that_moved_drops_the_fetch(self):
        """A row of version 3 (a cache volume's) whose token alone moved
        under the read drops the fetch; uploaded.tsv keeps its eight
        fields, and the log names the token of the cut fetched."""
        self.put('row.txt', row_text(1, 10, commit=HEAD, token='0f' * 16))
        self.put('head.img', b'\1' * 4096)
        self.assertTrue(self.w.step())
        self.assertEqual([len(ln.split('\t')) for ln in self.read('uploaded.tsv').splitlines()], [8])
        self.assertIn('token ' + '0f' * 16, self.read('watch.log'))
        self.put('row.txt', row_text(2, 11, head='aa' * 32, commit='aa' * 32, token='01' * 16))
        self.put('move', row_text(2, 11, head='aa' * 32, commit='aa' * 32, token='02' * 16))
        self.assertFalse(self.w.step())
        self.assertEqual(len(self.read('uploaded.tsv').splitlines()), 1)

    def test_a_row_of_a_version_node_b_does_not_read_is_not_fetched(self):
        """A row of version 4, which node B prints unreadable, names no
        cut: the watcher fetches nothing for it, and a readable row after
        it is fetched as before."""
        v4 = '0400' + 'ab' * 80
        self.put('row.txt', f'head\t{HEAD}\t1\nrow\tunreadable\t{v4}\nrow_commit\tnone\nrow_token\tnone\n'
                 'lease\trunner\t1\t99\n')
        self.put('head.img', b'\1' * 4096)
        self.assertFalse(self.w.step())
        self.assertFalse(os.path.exists(os.path.join(self.out, 'uploaded.tsv')))
        self.put('row.txt', row_text(1, 10, commit=HEAD, token='0f' * 16))
        self.assertTrue(self.w.step())
        self.assertEqual(len(self.read('uploaded.tsv').splitlines()), 1)

    def test_a_token_alone_that_moved_after_a_fetch_fetches_again(self):
        """#214's review, S-2: a row rewritten under the same head, cut and
        commit with another token is not the row fetched before: it is
        fetched again, and the cut shows twice in uploaded.tsv."""
        self.put('row.txt', row_text(1, 10, commit=HEAD, token='0f' * 16))
        self.put('head.img', b'\1' * 4096)
        self.assertTrue(self.w.step())
        self.assertFalse(self.w.step())         # the same row
        self.put('row.txt', row_text(1, 10, commit=HEAD, token='10' * 16))
        self.assertTrue(self.w.step())
        self.assertEqual([ln.split('\t')[0] for ln in self.read('uploaded.tsv').splitlines()], ['1', '1'])

    def test_a_commit_alone_that_moved_after_a_fetch_fetches_again(self):
        """#216's review, N1: as a token alone, a row rewritten under the
        same head and cut with another commit is fetched again."""
        self.put('row.txt', row_text(1, 10, commit=HEAD))
        self.put('head.img', b'\1' * 4096)
        self.assertTrue(self.w.step())
        self.assertFalse(self.w.step())         # the same row
        self.put('row.txt', row_text(1, 10, commit='ab' * 32))
        self.assertTrue(self.w.step())
        self.assertEqual([ln.split('\t')[0] for ln in self.read('uploaded.tsv').splitlines()], ['1', '1'])

    def test_head_moved_under_the_read(self):
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096)
        self.put('move', row_text(2, 11, head='ef' * 32))
        self.assertFalse(self.w.step())
        self.assertEqual(self.read('uploaded.tsv'), '')
        self.assertIn('head moved under the read', self.read('watch.log'))
        self.assertTrue(self.w.step())          # the next look takes cut 2
        self.assertTrue(self.read('uploaded.tsv').startswith('2\t11\t'))

    def test_head_or_the_row_alone_moved(self):
        """The courses move them apart: move-head moves head and not the
        row, set-row the row and not head. Either alone drops the fetch
        (review of #119, W02a and W02b)."""
        for why, moved in (('head alone', row_text(1, 10, head='ef' * 32)), ('the row alone', row_text(2, 11, gen=1))):
            with self.subTest(why):
                self.w.last = None
                self.put('row.txt', row_text(1, 10))
                self.put('head.img', b'\1' * 4096)
                self.put('move', moved)
                self.assertFalse(self.w.step())
                self.assertEqual(self.read('uploaded.tsv'), '')

    def test_what_ends_the_watcher(self):
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096)
        self.put('get-rc', '4')
        with self.assertRaises(cw.Verdict):
            self.w.step()
        self.put('get-rc', '0')
        self.put('row-rc', '2')
        self.assertFalse(self.w.step())
        self.assertFalse(self.w.step())
        with self.assertRaises(cw.RigError):
            self.w.step()

    def test_a_fetch_that_keeps_failing(self):
        """A get that fails each time is the rig's error at the third,
        though the row read before each works (review of #119)."""
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096)
        self.put('get-rc', '2')
        self.assertFalse(self.w.step())
        self.assertFalse(self.w.step())
        with self.assertRaises(cw.RigError):
            self.w.step()

    def test_the_last_look(self):
        """At STOP: a cut already fetched, or no cut named, ends it; a
        fetch that fails three times is the rig's error."""
        self.put('row.txt', 'head\tnone\nrow\tnone\nlease\tnone\n')
        self.w.finish()
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096)
        self.w.finish()
        self.assertTrue(self.read('uploaded.tsv').startswith('1\t10\t'))
        self.w.finish()                         # the same cut: nothing to fetch
        self.assertEqual(len(self.read('uploaded.tsv').splitlines()), 1)
        self.put('row.txt', row_text(2, 11, head='ef' * 32))
        self.put('get-rc', '2')
        with self.assertRaises(cw.RigError):
            self.w.finish()
        self.assertEqual(len(self.read('uploaded.tsv').splitlines()), 1)
        # Looks that never settle (head moved under each read): the
        # rig's error after three, not a quiet end.
        looks = []

        def moving():
            looks.append(1)
            self.w.settled = False
            return False
        self.w.step = moving
        with self.assertRaises(cw.RigError):
            self.w.finish()
        self.assertEqual(len(looks), cw.TRIES)


class Main(Fake):
    """The watcher as the rig runs it (review of #119, F5): the command,
    its pause, its last look at STOP and its exits."""

    def run_watch(self, env=None, until=None):
        stop = os.path.join(self.d, 'stop')
        p = subprocess.Popen([sys.executable, os.path.join(HERE, 'cut_watch.py'), self.out, self.nodeb,
                              'http://x', 'b', 'v', stop], env={**os.environ, **(env or {})},
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            if until:
                until()
            open(stop, 'w').close()
            return p.wait(timeout=60)
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()

    def test_the_last_look_retries(self):
        """At STOP the last look fetches though the first get fails."""
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096)
        self.put('get-once', '')
        open(os.path.join(self.d, 'stop'), 'w').close()
        self.assertEqual(self.run_watch(), 0)
        self.assertTrue(self.read('uploaded.tsv').startswith('1\t10\t'))
        self.assertIn('stopped', self.read('watch.log'))

    def test_the_pause(self):
        """While the pause file exists nothing is called; the last look
        at STOP still is."""
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096)
        pause = os.path.join(self.d, 'pause')
        open(pause, 'w').close()
        seen = []

        def paused():
            time.sleep(1.6)
            seen.append(self.read('calls', self.fake))
        self.assertEqual(self.run_watch({'CUT_WATCH_PAUSE': pause}, paused), 0)
        self.assertEqual(seen, [''])
        self.assertTrue(self.read('uploaded.tsv').startswith('1\t10\t'))

    def test_the_exits(self):
        self.put('row.txt', row_text(1, 10))
        self.put('head.img', b'\1' * 4096)
        self.put('get-rc', '4')
        self.assertEqual(self.run_watch(), 1)
        self.assertIn('VERDICT', self.read('watch.log'))
        self.put('get-rc', '2')
        self.assertEqual(self.run_watch(), 2)
        self.assertIn('ERROR', self.read('watch.log'))


if __name__ == '__main__':
    unittest.main()
